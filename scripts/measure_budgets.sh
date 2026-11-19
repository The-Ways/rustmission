#!/usr/bin/env bash
#
# T091 - measure the release performance budgets (FR-132 - FR-136,
# SC-004 - SC-006). Authority: docs/acceptance.md section M8 and
# specs/001-rustmission-desktop-client/plan.md's Performance Goals.
#
# What it does, in order:
#   1. cargo build --release, then measure target/release/rustmission's size;
#   2. build the fixtures offline (scripts/mock_daemon.py --check-only) and
#      assert a slim 2,000-torrent response carries no pieces/peers keys;
#   3. launch the release app twice against an isolated HOME. On macOS
#      persist::settings::config_dir() is $HOME/Library/Application Support/
#      info.theways.rustmission (directories 6.0.0 reads HOME through
#      dirs-sys), so HOME is the whole isolation, and the script proves the app
#      used it by checking the rewritten settings.json afterwards. The first
#      launch meets a daemon with 0 torrents (cold), the second one with 2,000
#      (warm). Each run waits for the first full torrent-get, then samples
#      ps -o rss= for 10 seconds;
#   4. runs the snapshot-application test in release
#      (cargo test --release --test budgets -- --nocapture);
#   5. prints one results table with the measured number and PASS/FAIL.
#
# Conventions and honesty notes:
#   * MB means MiB (1,048,576 bytes) below, matching the memory budgets;
#     exact byte counts are printed too.
#   * "First painted frame" is NOT measured: the app exposes no paint
#     timestamp. Two proxies are recorded instead, both clearly labelled:
#     process start to the first RPC the mock daemon receives (the app mounts
#     and connects there, after the webview has loaded), and process start to
#     the first full torrent-get (useful content cannot be painted before its
#     data arrives, but the poll loop waits one refresh interval first, so
#     that number is not a paint time).
#   * This script opens two real app windows, about 15 seconds each.
#   * Everything created lives under one mktemp -d directory; the trap kills
#     the app and the daemon and removes the directory, including on Ctrl-C.
#
# Usage:
#   scripts/measure_budgets.sh
#       Measure and print PASS/FAIL against the aspirational constitution
#       limits (25 MiB binary, 80 MiB idle, 150 MiB loaded, 2 MiB payload,
#       16 ms snapshot frame).
#   scripts/measure_budgets.sh --compare docs/budget-baseline.json
#       Measure the same way, then compare the OS-level numbers against the
#       committed honest baseline (docs/budget-baseline.json). A current
#       measurement above baseline * 1.10 is a regression. The constitution
#       verdicts are still printed for context, but in --compare mode the
#       baseline regression budget alone decides the exit code, because the
#       app is already known to exceed the aspirational limits. Run this on
#       the release cadence, on the same OS family as the baseline; it is
#       deliberately NOT part of CI or scripts/gate.sh.
#
# Exit code: 0 when every budget passes (or, with --compare, when no
# measurement regressed), 1 when any fails/regresses or cannot be measured,
# 2 on a setup error (including an unreadable or incomplete baseline).

set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2

BIN="target/release/rustmission"
MOCK="scripts/mock_daemon.py"

BINARY_BUDGET=$((25 * 1024 * 1024))
IDLE_BUDGET=$((80 * 1024 * 1024))
LOADED_BUDGET=$((150 * 1024 * 1024))
PAYLOAD_BUDGET=$((2 * 1024 * 1024))
FRAME_BUDGET_MS=16.0
PAINT_BUDGET_S=1.0

# Where persist::settings::config_dir() lands on macOS.
CONFIG_SUBPATH="Library/Application Support/info.theways.rustmission"

usage() {
    cat <<'USAGE'
usage: scripts/measure_budgets.sh [--compare BASELINE]
  no arguments                 measure, then PASS/FAIL against the constitution limits
  --compare BASELINE           also fail when a measurement exceeds baseline * 1.10
                               (e.g. --compare docs/budget-baseline.json)
USAGE
}

COMPARE_FILE=""
while [ "$#" -gt 0 ]; do
    case "$1" in
    --compare)
        if [ "$#" -lt 2 ] || [ -z "${2:-}" ]; then
            echo "--compare needs a baseline path, e.g. --compare docs/budget-baseline.json" >&2
            usage >&2
            exit 2
        fi
        COMPARE_FILE="$2"
        shift 2
        ;;
    --compare=*)
        COMPARE_FILE="${1#--compare=}"
        if [ -z "$COMPARE_FILE" ]; then
            echo "--compare= needs a baseline path, e.g. --compare=docs/budget-baseline.json" >&2
            usage >&2
            exit 2
        fi
        shift
        ;;
    -h | --help)
        usage
        exit 0
        ;;
    *)
        echo "unknown argument: $1" >&2
        usage >&2
        exit 2
        ;;
    esac
done

TMP_BASE="${TMPDIR:-/tmp}"
TMP_BASE="${TMP_BASE%/}"
[ -n "$TMP_BASE" ] || TMP_BASE=/tmp
TMP="$(mktemp -d "$TMP_BASE/rustmission-budgets.XXXXXX")"
APP_PID=""
DAEMON_PID=""
DAEMON_PORT=""
APP_STARTED_AT=""

cleanup() {
    if [ -n "$APP_PID" ]; then
        kill "$APP_PID" 2>/dev/null
        sleep 0.3
        kill -9 "$APP_PID" 2>/dev/null
        APP_PID=""
    fi
    if [ -n "$DAEMON_PID" ]; then
        kill "$DAEMON_PID" 2>/dev/null
        DAEMON_PID=""
    fi
    wait 2>/dev/null
    if [ -n "${KEEP_TMP:-}" ]; then
        echo "kept the scratch directory at $TMP"
    else
        rm -rf "$TMP"
    fi
}
trap cleanup EXIT INT TERM

section() { printf '\n== %s ==\n' "$1"; }

now() { python3 -c 'import time; print("%.6f" % time.time())'; }

stat_size() { stat -f %z "$1" 2>/dev/null || stat -c %s "$1"; }

to_mib() { python3 -c 'import sys; print("%.2f" % (float(sys.argv[1]) / 1048576.0))' "$1"; }

verdict_le() {
    python3 -c '
import re
import sys
clean = re.sub(r"[^0-9.+-]", "", sys.argv[1])
value, budget = float(clean), float(sys.argv[2])
print("PASS" if value <= budget else "FAIL")' "$1" "$2"
}

field() { sed -n "s/^$2=//p" "$1" 2>/dev/null | head -1; }

start_daemon() { # torrents logfile
    : > "$2"
    python3 "$MOCK" --torrents "$1" --port 0 > "$2" 2>"$2.err" &
    DAEMON_PID=$!
    local i=0
    while [ "$i" -lt 100 ]; do
        grep -q '^PORT ' "$2" 2>/dev/null && break
        sleep 0.1
        i=$((i + 1))
    done
    DAEMON_PORT="$(awk '/^PORT /{print $2; exit}' "$2" 2>/dev/null)"
    if [ -z "$DAEMON_PORT" ]; then
        echo "the mock daemon did not report a port" >&2
        cat "$2.err" >&2 2>/dev/null
        return 1
    fi
    return 0
}

stop_daemon() {
    if [ -n "$DAEMON_PID" ]; then
        kill "$DAEMON_PID" 2>/dev/null
        wait "$DAEMON_PID" 2>/dev/null
        DAEMON_PID=""
    fi
}

stop_app() {
    if [ -n "$APP_PID" ]; then
        kill "$APP_PID" 2>/dev/null
        local i=0
        while [ "$i" -lt 30 ]; do
            kill -0 "$APP_PID" 2>/dev/null || break
            sleep 0.1
            i=$((i + 1))
        done
        kill -9 "$APP_PID" 2>/dev/null
        wait "$APP_PID" 2>/dev/null
        APP_PID=""
    fi
}

seed_settings() { # home port
    local dir="$1/$CONFIG_SUBPATH"
    mkdir -p "$dir"
    cat > "$dir/settings.json" <<JSON
{
  "startup": "default",
  "refresh_rate_ms": 2000,
  "automatic_updates": false,
  "servers": [
    {
      "id": "0f9b3a5e-6c1d-4a2b-9e3f-7d5c1a2b3c4d",
      "name": "budget fixture",
      "host": "127.0.0.1",
      "protocol": "http",
      "port": $2,
      "path": "/transmission/rpc",
      "username": "",
      "default": true,
      "last_used_unix_ms": 0,
      "tls_security": "default"
    }
  ]
}
JSON
}

launch_app() { # home tag
    APP_STARTED_AT="$(now)"
    HOME="$1" "$BIN" >"$TMP/app-$2.out" 2>&1 &
    APP_PID=$!
    sleep 1
    kill -0 "$APP_PID" 2>/dev/null
}

wait_for_full_poll() { # logfile quarter-second ticks
    local log="$1" ticks="$2" i=0
    while [ "$i" -lt "$ticks" ]; do
        grep -q '"kind":"torrent-get:full"' "$log" 2>/dev/null && return 0
        sleep 0.25
        i=$((i + 1))
    done
    return 1
}

sample_rss_max() { # pid samples interval -> the max RSS in KiB
    local pid="$1" count="$2" interval="$3" i=0 max=0 value=""
    while [ "$i" -lt "$count" ]; do
        value="$(ps -o rss= -p "$pid" 2>/dev/null | tr -d ' ')"
        if [ -n "$value" ] && [ "$value" -gt "$max" ]; then
            max="$value"
        fi
        sleep "$interval"
        i=$((i + 1))
    done
    printf '%s' "$max"
}

analyze_log() { # logfile app-start-epoch -> key=value lines on stdout
    python3 - "$1" "$2" <<'PY'
import json
import sys

log_path, start = sys.argv[1], float(sys.argv[2])
requests = []
for line in open(log_path, encoding="utf-8", errors="replace"):
    if line.startswith("REQUEST "):
        try:
            requests.append(json.loads(line[len("REQUEST "):]))
        except ValueError:
            pass

first_request = requests[0]["epoch"] if requests else None
fulls = [r for r in requests if r.get("kind") == "torrent-get:full"]
recent = [r for r in requests if r.get("kind") == "torrent-get:recently-active"]
forbidden = sorted({key for r in requests for key in r.get("forbidden_keys", [])})

print("requests=%d" % len(requests))
print("challenges=%d" % sum(1 for r in requests if r.get("kind") == "challenge"))
print("first_request_s=%.6f" % ((first_request - start) if first_request else -1.0))
print("first_list_s=%.6f" % ((fulls[0]["epoch"] - start) if fulls else -1.0))
print("full_bytes=%d" % (fulls[0]["bytes"] if fulls else -1))
print("full_rows=%d" % (fulls[0]["torrents"] if fulls else -1))
print("recent_bytes_max=%d" % (max([r["bytes"] for r in recent]) if recent else 0))
print("forbidden=%s" % (",".join(forbidden) if forbidden else "-"))
PY
}

read_run() { # analysis file -> RUN_* variables
    RUN_REQUESTS="$(field "$1" requests)"
    RUN_CHALLENGES="$(field "$1" challenges)"
    RUN_FIRST_REQUEST_S="$(field "$1" first_request_s)"
    RUN_FIRST_LIST_S="$(field "$1" first_list_s)"
    RUN_FULL_BYTES="$(field "$1" full_bytes)"
    RUN_FULL_ROWS="$(field "$1" full_rows)"
    RUN_RECENT_BYTES_MAX="$(field "$1" recent_bytes_max)"
    RUN_FORBIDDEN="$(field "$1" forbidden)"
}

reset_run() {
    RUN_REQUESTS=0
    RUN_CHALLENGES=0
    RUN_FIRST_REQUEST_S=-1
    RUN_FIRST_LIST_S=-1
    RUN_FULL_BYTES=0
    RUN_FULL_ROWS=0
    RUN_RECENT_BYTES_MAX=0
    RUN_FORBIDDEN=""
}

# The isolated config directory, verified after a run: settings.json must have
# been rewritten with a connect timestamp and instance.port must exist.
config_was_used() { # home -> 0 when the app wrote to the temp HOME
    python3 - "$1" <<'PY'
import json
import os
import sys

home = sys.argv[1]
config = os.path.join(home, "Library", "Application Support", "info.theways.rustmission")
settings = os.path.join(config, "settings.json")
port_file = os.path.join(config, "instance.port")
try:
    with open(settings, encoding="utf-8") as handle:
        document = json.load(handle)
    used = any(server.get("last_used_unix_ms", 0) > 0 for server in document.get("servers", []))
except (OSError, ValueError):
    used = False
ok = used and os.path.exists(port_file)
print("yes" if ok else "no")
sys.exit(0 if ok else 1)
PY
}

BUDGETS=()
MEASURED=()
LIMITS=()
VERDICTS=()
add_result() { BUDGETS+=("$1"); MEASURED+=("$2"); LIMITS+=("$3"); VERDICTS+=("$4"); }

FAILURES=0
gui_ok() { [ "$GUI_OK" = "1" ]; }

section "machine"
SW_VERS="$(sw_vers 2>/dev/null | tr '\n' ' ')"
CPU="$(sysctl -n machdep.cpu.brand_string 2>/dev/null || echo unknown)"
MODEL="$(sysctl -n hw.model 2>/dev/null || echo unknown)"
MEM="$(sysctl -n hw.memsize 2>/dev/null || echo 0)"
echo "macOS: ${SW_VERS:-unknown}"
echo "CPU:   $CPU"
echo "model: $MODEL"
echo "RAM:   $MEM bytes ($(to_mib "$MEM") MiB)"
echo "The 2,000-torrent fixture comes from scripts/mock_daemon.py; its tracker"
echo "objects carry Transmission 4.0.6's five keys and it averages 1.67"
echo "trackers per torrent."

section "release build and binary size"
BUILD_STARTED_AT="$(now)"
if ! cargo build --release; then
    echo "cargo build --release failed; nothing can be measured" >&2
    exit 2
fi
BUILD_SECONDS="$(python3 -c 'import sys; print("%.1f" % (float(sys.argv[2]) - float(sys.argv[1])))' "$BUILD_STARTED_AT" "$(now)")"
if [ ! -f "$BIN" ]; then
    echo "$BIN is missing after the build" >&2
    exit 2
fi
BINARY_BYTES="$(stat_size "$BIN")"
echo "built in ${BUILD_SECONDS}s; $BIN is $BINARY_BYTES bytes ($(to_mib "$BINARY_BYTES") MiB)"
BINARY_VERDICT="$(verdict_le "$BINARY_BYTES" "$BINARY_BUDGET")"
add_result "release binary before the OS webview" \
    "$BINARY_BYTES B ($(to_mib "$BINARY_BYTES") MiB)" "25 MiB" "$BINARY_VERDICT"
[ "$BINARY_VERDICT" = "FAIL" ] && FAILURES=$((FAILURES + 1))

section "offline fixture checks (FR-136)"
python3 -m py_compile "$MOCK" || exit 2
FIXTURE_SMALL="$(python3 "$MOCK" --torrents 0 --check-only)" || exit 2
FIXTURE_FULL="$(python3 "$MOCK" --torrents 2000 --check-only)" || exit 2
FIXTURE_BYTES="$(python3 -c 'import json, sys; print(json.loads(sys.argv[1])["bytes"])' "$FIXTURE_FULL")"
FIXTURE_KEYS="$(python3 -c 'import json, sys; print(",".join(json.loads(sys.argv[1])["forbidden_keys"]) or "none")' "$FIXTURE_FULL")"
FIXTURE_PER_TORRENT="$(python3 -c 'import sys; print("%.1f" % (float(sys.argv[1]) / float(sys.argv[2])))' "$FIXTURE_BYTES" 2000)"
echo "0-torrent slim response:     $FIXTURE_SMALL"
echo "2,000-torrent slim response: $FIXTURE_FULL"
echo "per-torrent payload:         $FIXTURE_PER_TORRENT B"
PAYLOAD_VERDICT="$(verdict_le "$FIXTURE_BYTES" "$PAYLOAD_BUDGET")"
add_result "full list response (connect + reconcile), 2,000 torrents" \
    "$FIXTURE_BYTES B ($(to_mib "$FIXTURE_BYTES") MiB)" "2 MiB" "$PAYLOAD_VERDICT"
[ "$PAYLOAD_VERDICT" = "FAIL" ] && FAILURES=$((FAILURES + 1))
if [ "$FIXTURE_KEYS" = "none" ]; then
    add_result "payload carries no pieces/peers keys" "none" "never" "PASS"
else
    add_result "payload carries no pieces/peers keys" "$FIXTURE_KEYS" "never" "FAIL"
    FAILURES=$((FAILURES + 1))
fi

TMPHOME="$TMP/home"
GUI_OK=1

run_measured_app() { # label torrents
    local label="$1" torrents="$2"
    local log="$TMP/daemon-$label.log"
    reset_run
    RSS_KB=0
    rm -rf "$TMPHOME"
    if ! start_daemon "$torrents" "$log"; then
        echo "[run $label] the daemon did not start" >&2
        GUI_OK=0
        return 1
    fi
    echo "[run $label] daemon on 127.0.0.1:$DAEMON_PORT, $torrents torrents, log $log"
    seed_settings "$TMPHOME" "$DAEMON_PORT"
    if ! launch_app "$TMPHOME" "$label"; then
        echo "[run $label] the app exited within a second; tail of its output:"
        tail -20 "$TMP/app-$label.out" 2>/dev/null
        stop_daemon
        GUI_OK=0
        return 1
    fi
    if ! wait_for_full_poll "$log" 160; then
        echo "[run $label] the app never reached the first full torrent-get; tail of the app log:"
        tail -20 "$TMPHOME/$CONFIG_SUBPATH/logs/rustmission.log" 2>/dev/null
        tail -20 "$log" 2>/dev/null
        stop_app
        stop_daemon
        GUI_OK=0
        return 1
    fi
    sleep 0.5
    if ! kill -0 "$APP_PID" 2>/dev/null; then
        echo "[run $label] the app died before the RSS sampling" >&2
        stop_daemon
        GUI_OK=0
        return 1
    fi
    RSS_KB="$(sample_rss_max "$APP_PID" 20 0.5)"
    echo "[run $label] RSS max over 10 s: $RSS_KB KiB ($(to_mib "$((RSS_KB * 1024))") MiB)"
    stop_app
    stop_daemon
    analyze_log "$log" "$APP_STARTED_AT" > "$TMP/analysis-$label"
    read_run "$TMP/analysis-$label"
    if [ "$(config_was_used "$TMPHOME")" = "yes" ]; then
        echo "[run $label] isolated HOME verified: the app used $TMPHOME/$CONFIG_SUBPATH"
    else
        echo "[run $label] WARNING: could not prove the app used the isolated HOME" >&2
        GUI_OK=0
    fi
    echo "[run $label] requests=$RUN_REQUESTS (challenges=$RUN_CHALLENGES) first_request=${RUN_FIRST_REQUEST_S}s first_list=${RUN_FIRST_LIST_S}s full_response=${RUN_FULL_BYTES} B rows=$RUN_FULL_ROWS recently_active_max=${RUN_RECENT_BYTES_MAX} B"
    return 0
}

section "run 1: 0 torrents (cold launch)"
run_measured_app "0" 0
IDLE_KB="$RSS_KB"
IDLE_BYTES=$((IDLE_KB * 1024))
RUN1_FIRST_REQUEST_S="$RUN_FIRST_REQUEST_S"

section "run 2: 2,000 torrents (warm launch)"
WARM_OK=0
if gui_ok; then
    run_measured_app "2000" 2000
    LOADED_KB="$RSS_KB"
    if [ "$GUI_OK" = "1" ]; then
        WARM_OK=1
    fi
else
    LOADED_KB=0
    reset_run
    echo "skipped: run 1 did not succeed"
fi
LOADED_BYTES=$((LOADED_KB * 1024))
RUN2_FIRST_REQUEST_S="$RUN_FIRST_REQUEST_S"
RUN2_FIRST_LIST_S="$RUN_FIRST_LIST_S"
PAYLOAD_LIVE_BYTES="${RUN_FULL_BYTES:-0}"
PAYLOAD_FORBIDDEN="${RUN_FORBIDDEN:--}"
RECENT_LIVE_BYTES="${RUN_RECENT_BYTES_MAX:-0}"

section "snapshot application (release test)"
SNAP_OUT="$TMP/snapshot.log"
CARGO_TERM_COLOR=never cargo test --release --test budgets -- --nocapture 2>&1 | tee "$SNAP_OUT"
SNAP_STATUS="${PIPESTATUS[0]}"
echo "cargo test exit status: $SNAP_STATUS"
# The numbers are read in Python, stripping terminal escapes first: this
# machine's grep colors its matches even through a pipe, which would leak
# invisible bytes into anything parsed with grep -o.
snap_field() { # key -> the number after "budget:<key>=" on the first match
    python3 - "$SNAP_OUT" "budget:$1=" <<'PY'
import re
import sys

text = open(sys.argv[1], encoding="utf-8", errors="replace").read()
text = re.sub("\x1b\\[[0-9;]*[A-Za-z]", "", text)
match = re.search(re.escape(sys.argv[2]) + r"([0-9.]+)", text)
print(match.group(1) if match else "")
PY
}
SNAP_MS="$(snap_field snapshot_frame_ms_median)"
SNAP_APPLY_MS="$(snap_field snapshot_full_apply_ms_median)"
SNAP_DELTA_MS="$(snap_field snapshot_delta_apply_ms_median)"

section "results"
IDLE_VERDICT="BLOCKED"
if gui_ok && [ "$IDLE_KB" -gt 0 ]; then
    IDLE_VERDICT="$(verdict_le "$IDLE_BYTES" "$IDLE_BUDGET")"
fi
add_result "idle RSS, connected, 0 torrents" \
    "$IDLE_BYTES B ($(to_mib "$IDLE_BYTES") MiB)" "80 MiB" "$IDLE_VERDICT"
[ "$IDLE_VERDICT" = "FAIL" ] && FAILURES=$((FAILURES + 1))

LOADED_VERDICT="BLOCKED"
if [ "$WARM_OK" = "1" ] && [ "$LOADED_KB" -gt 0 ]; then
    LOADED_VERDICT="$(verdict_le "$LOADED_BYTES" "$LOADED_BUDGET")"
fi
add_result "RSS, 2,000 torrents, details closed" \
    "$LOADED_BYTES B ($(to_mib "$LOADED_BYTES") MiB)" "150 MiB" "$LOADED_VERDICT"
[ "$LOADED_VERDICT" = "FAIL" ] && FAILURES=$((FAILURES + 1))

LIVE_PAYLOAD_VERDICT="BLOCKED"
if [ "$WARM_OK" = "1" ] && [ "${PAYLOAD_LIVE_BYTES:-0}" -gt 0 ]; then
    LIVE_PAYLOAD_VERDICT="$(verdict_le "$PAYLOAD_LIVE_BYTES" "$PAYLOAD_BUDGET")"
fi
add_result "live 2,000-torrent list response bytes" \
    "${PAYLOAD_LIVE_BYTES} B ($(to_mib "${PAYLOAD_LIVE_BYTES:-0}") MiB)" "2 MiB" "$LIVE_PAYLOAD_VERDICT"
[ "$LIVE_PAYLOAD_VERDICT" = "FAIL" ] && FAILURES=$((FAILURES + 1))

FORBIDDEN_VERDICT="BLOCKED"
if [ "$WARM_OK" = "1" ]; then
    if [ "$PAYLOAD_FORBIDDEN" = "-" ]; then
        FORBIDDEN_VERDICT="PASS"
    else
        FORBIDDEN_VERDICT="FAIL"
        FAILURES=$((FAILURES + 1))
    fi
fi
add_result "live payload has no pieces/peers keys" "$PAYLOAD_FORBIDDEN" "never" "$FORBIDDEN_VERDICT"

RECENT_LIVE_VERDICT="BLOCKED"
if [ "$WARM_OK" = "1" ] && [ "${RECENT_LIVE_BYTES:-0}" -gt 0 ]; then
    RECENT_LIVE_VERDICT="info"
fi
add_result "live recently-active response bytes, 2,000 torrents" \
    "${RECENT_LIVE_BYTES} B ($(to_mib "${RECENT_LIVE_BYTES:-0}") MiB)" "not a budget" "$RECENT_LIVE_VERDICT"

SNAP_VERDICT="BLOCKED"
if [ -n "$SNAP_MS" ]; then
    SNAP_VERDICT="$(verdict_le "$SNAP_MS" "$FRAME_BUDGET_MS")"
    [ "$SNAP_VERDICT" = "FAIL" ] && FAILURES=$((FAILURES + 1))
else
    SNAP_VERDICT="FAIL"
    FAILURES=$((FAILURES + 1))
fi
add_result "snapshot frame, 2,000 rows, apply + visible" \
    "${SNAP_MS:-na} ms median (apply alone ${SNAP_APPLY_MS:-na} ms, delta ${SNAP_DELTA_MS:-na} ms)" \
    "16 ms" "$SNAP_VERDICT"

PAINT_VERDICT="BLOCKED"
if [ "$WARM_OK" = "1" ] && [ "${RUN2_FIRST_REQUEST_S:--1}" != "-1" ]; then
    if [ "$(verdict_le "$RUN2_FIRST_REQUEST_S" "$PAINT_BUDGET_S")" = "PASS" ]; then
        PAINT_VERDICT="PROXY PASS"
    else
        PAINT_VERDICT="PROXY FAIL"
        FAILURES=$((FAILURES + 1))
    fi
fi
add_result "first frame, warm, first RPC received - PROXY" \
    "${RUN2_FIRST_REQUEST_S:-na} s" "1.0 s" "$PAINT_VERDICT"
add_result "first usable content, warm, first list - PROXY" \
    "${RUN2_FIRST_LIST_S:-na} s (includes one 2 s poll interval)" "not a budget" "info"
add_result "cold launch, run 1, first RPC - PROXY" \
    "${RUN1_FIRST_REQUEST_S:-na} s" "not a budget" "info"

printf '\n'
printf '%-48s %-52s %-12s %s\n' "BUDGET" "MEASURED" "LIMIT" "VERDICT"
printf '%-48s %-52s %-12s %s\n' "------" "--------" "-----" "-------"
index=0
while [ "$index" -lt "${#BUDGETS[@]}" ]; do
    printf '%-48s %-52s %-12s %s\n' \
        "${BUDGETS[$index]}" "${MEASURED[$index]}" "${LIMITS[$index]}" "${VERDICTS[$index]}"
    index=$((index + 1))
done

printf '\nLimits are MiB (1,048,576 bytes). The payload is %s bytes = %s MiB = %s decimal MB;\n' \
    "$FIXTURE_BYTES" "$(to_mib "$FIXTURE_BYTES")" \
    "$(python3 -c 'import sys; print("%.2f" % (float(sys.argv[1]) / 1000000.0))' "$FIXTURE_BYTES")"
printf 'the verdict uses the MiB limit, matching the memory budgets. RSS is ps -o rss= on macOS (KiB).\n'
printf 'The PROXY rows are not paint measurements; see the header comment for what they time.\n'

# The honest baseline ratchet (PLAN Finding 3). Only the OS-level numbers the
# baseline records are compared; the in-process 16 ms bound stays in
# tests/budgets.rs and in the constitution table above. A missing measurement
# is a failure, not a pass: absence of evidence is not evidence of no
# regression.
compare_regression() { # baseline idle_bytes loaded_bytes payload_live_bytes fixture_bytes
    python3 - "$@" <<'PY'
import json
import math
import sys

path = sys.argv[1]
idle_bytes = int(sys.argv[2])
loaded_bytes = int(sys.argv[3])
payload_live = int(sys.argv[4])
payload_fixture = int(sys.argv[5])

MIB = 1048576.0
FACTOR = 1.10

try:
    with open(path, encoding="utf-8") as handle:
        baseline = json.load(handle)
except OSError as error:
    print(f"compare: cannot read the baseline {path}: {error}")
    sys.exit(2)
except ValueError as error:
    print(f"compare: the baseline {path} is not valid JSON: {error}")
    sys.exit(2)

if not isinstance(baseline, dict):
    print(f"compare: the baseline {path} must be a JSON object")
    sys.exit(2)

print(f"baseline: {path}")
print(f"measured: {baseline.get('measured', 'unknown')} on {baseline.get('machine', 'unknown')}")
print(f"rule: a current measurement above baseline * {FACTOR:.2f} is a regression")
print()

problems = []


def check(label, key, current, scale):
    base = baseline.get(key)
    if (
        not isinstance(base, (int, float))
        or isinstance(base, bool)
        or not math.isfinite(base)
        or base <= 0
    ):
        problems.append(f"the baseline {key} must be a positive number")
        return {
            "label": label,
            "base": None,
            "limit": None,
            "current": None,
            "current_bytes": None,
            "limit_bytes": None,
            "verdict": "BLOCKED",
            "note": f"baseline {key} missing or invalid",
        }
    limit = base * FACTOR
    if current <= 0:
        return {
            "label": label,
            "base": base,
            "limit": limit,
            "current": None,
            "current_bytes": None,
            "limit_bytes": limit * scale,
            "verdict": "BLOCKED",
            "note": "no current measurement",
        }
    value = current / scale
    verdict = "PASS" if value <= limit else "REGRESSION"
    return {
        "label": label,
        "base": base,
        "limit": limit,
        "current": value,
        "current_bytes": current,
        "limit_bytes": limit * scale,
        "verdict": verdict,
        "note": "",
    }


rows = [
    check("idle RSS, 0 torrents (MiB)", "idle_rss_mib", idle_bytes, MIB),
    check("RSS, 2,000 torrents (MiB)", "loaded_rss_mib", loaded_bytes, MIB),
]
if payload_live > 0:
    payload_source = "live served response, run 2"
    payload = payload_live
else:
    payload_source = "offline fixture (--check-only); no live run"
    payload = payload_fixture
rows.append(check("2,000-torrent slim payload (bytes)", "payload_bytes", payload, 1.0))
print(f"payload source: {payload_source}")
print()

width = max(len(row["label"]) for row in rows)
print(f"{'METRIC':<{width}}  {'BASELINE':>14}  {'LIMIT':>14}  {'CURRENT':>14}  VERDICT")
for row in rows:
    base = f"{row['base']:.2f}" if row["base"] is not None else "-"
    limit = f"{row['limit']:.2f}" if row["limit"] is not None else "-"
    current = f"{row['current']:.2f}" if row["current"] is not None else "-"
    print(f"{row['label']:<{width}}  {base:>14}  {limit:>14}  {current:>14}  {row['verdict']}")
print()

if problems:
    for problem in problems:
        print(f"compare: {problem}")
    print("compare: FAIL (the baseline is incomplete)")
    sys.exit(2)

regressions = [row for row in rows if row["verdict"] == "REGRESSION"]
blocked = [row for row in rows if row["verdict"] == "BLOCKED"]
if regressions:
    for row in regressions:
        print(
            f"compare: REGRESSION {row['label']}: {row['current']:.4f} > {row['limit']:.4f} "
            f"(current {row['current_bytes']} B, limit {row['limit_bytes']:.1f} B)"
        )
    print("compare: FAIL (a measurement exceeded baseline * 1.10)")
    sys.exit(1)
if blocked:
    for row in blocked:
        print(f"compare: BLOCKED {row['label']}: {row['note']}")
    print("compare: FAIL (a budget could not be measured, so no regression can be ruled out)")
    sys.exit(1)
print("compare: PASS (every measurement is within baseline * 1.10)")
sys.exit(0)
PY
}

if [ -n "$COMPARE_FILE" ]; then
    section "regression check against $COMPARE_FILE"
    compare_regression "$COMPARE_FILE" "$IDLE_BYTES" "$LOADED_BYTES" \
        "${PAYLOAD_LIVE_BYTES:-0}" "${FIXTURE_BYTES:-0}"
    COMPARE_STATUS=$?
    printf '\nThe constitution-limit verdicts above are context only in --compare mode:\n'
    printf 'the honest baseline regression budget (baseline * 1.10) decides the exit code.\n'
    if [ "$COMPARE_STATUS" -ne 0 ]; then
        exit "$COMPARE_STATUS"
    fi
    exit 0
fi

if [ "$FAILURES" -gt 0 ]; then
    exit 1
fi
exit 0
