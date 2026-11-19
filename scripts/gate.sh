#!/usr/bin/env bash
#
# The single definition of done for rustmission.
#
# Runs the gates that CI runs, in order, and writes target/gate-report.md even
# when a gate fails. Exit code: 0 when every gate passes, non-zero on the first
# failing gate (the report names it). Unknown arguments exit 2.
#
# Usage:
#   scripts/gate.sh          # fmt + clippy + tests + release budget test
#   scripts/gate.sh --fast   # fmt + clippy + tests (no release build, no budgets)
#
# Gate ids are the ones in PLAN.md section 6 and docs/gates.md: G1 fmt, G2 clippy
# (which also enforces G3's deny-lints), G13 budgets. The test step runs the
# guard suites that implement G10, G11, G12 and G14, so it is labelled with
# those ids rather than a number of its own.
#
# The OS-level budgets (RSS, payload) open a real window and are measured by
# scripts/measure_budgets.sh on the release cadence, never here. This script
# reports the age of docs/budget-baseline.json instead.

set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2

REPORT="target/gate-report.md"
FAST=0
for argument in "$@"; do
    case "$argument" in
        --fast) FAST=1 ;;
        *)
            echo "unknown argument: $argument" >&2
            echo "usage: scripts/gate.sh [--fast]" >&2
            exit 2
            ;;
    esac
done

mkdir -p target
: > "$REPORT"

GIT_SHA="$(git rev-parse --short=12 HEAD 2>/dev/null || echo unknown)"
GIT_BRANCH="$(git rev-parse --abbrev-ref HEAD 2>/dev/null || echo unknown)"
GIT_DIRTY="$(git status --porcelain 2>/dev/null | wc -l | tr -d ' ')"
RUSTC_VERSION="$(rustc --version 2>/dev/null || echo unknown)"
CARGO_VERSION="$(cargo --version 2>/dev/null || echo unknown)"
STARTED_AT="$(date -u '+%Y-%m-%dT%H:%M:%SZ')"
MODE="fast"
[ "$FAST" = "1" ] || MODE="full"

{
    echo "# Gate report"
    echo
    echo "- started: $STARTED_AT"
    echo "- mode: $MODE"
    echo "- commit: $GIT_SHA ($GIT_BRANCH)"
    echo "- working tree: $GIT_DIRTY changed-path(s)"
    echo "- rustc: $RUSTC_VERSION"
    echo "- cargo: $CARGO_VERSION"
    echo
    echo "| gate | status | command |"
    echo "| --- | --- | --- |"
} >> "$REPORT"

FAILED_GATE=""

# run_gate <gate-id> <command...>
# Runs a command, records PASS/FAIL in the report, and sets GATE_FAILED.
run_gate() {
    local gate="$1"
    shift
    local log="target/gate-$gate.log"
    local shown
    shown="$*"
    echo "==> [$gate] $shown"
    if "$@" > "$log" 2>&1; then
        echo "    PASS"
        printf '| %s | PASS | `%s` |\n' "$gate" "$shown" >> "$REPORT"
        return 0
    fi
    echo "    FAIL"
    printf '| %s | FAIL | `%s` |\n' "$gate" "$shown" >> "$REPORT"
    FAILED_GATE="$gate"
    return 1
}

# finish_on_failure <gate> — flush the failing log tail to the report and exit.
finish_on_failure() {
    local gate="$1"
    local log="target/gate-$gate.log"
    {
        echo
        echo "## FAIL: $gate"
        echo
        echo '```'
        tail -60 "$log" 2>/dev/null || true
        echo '```'
        echo
        echo "The full output is in \`$log\`."
    } >> "$REPORT"
    echo "gate $gate FAILED; see $REPORT" >&2
    exit 1
}

run_gate G1-fmt cargo fmt --all -- --check || finish_on_failure G1-fmt
run_gate G2-G3-clippy cargo clippy --all-targets --offline -- -D warnings || finish_on_failure G2-G3-clippy
if ! run_gate tests-G10-G14 cargo test --all-targets --offline; then
    finish_on_failure tests-G10-G14
fi

TEST_LOG="target/gate-tests-G10-G14.log"
TEST_SUMMARY="$(python3 - "$TEST_LOG" <<'PY'
import re
import sys

try:
    with open(sys.argv[1], encoding="utf-8", errors="replace") as handle:
        text = handle.read()
except OSError:
    text = ""
rows = re.findall(r"^test result: .*?(\d+) passed; (\d+) failed; (\d+) ignored", text, re.M)
if not rows:
    print("no test result line found")
else:
    passed = sum(int(row[0]) for row in rows)
    failed = sum(int(row[1]) for row in rows)
    ignored = sum(int(row[2]) for row in rows)
    binaries = f"{len(rows)} test binaries" if len(rows) != 1 else "1 test binary"
    print(f"{passed} passed; {failed} failed; {ignored} ignored across {binaries}")
PY
)"
TEST_LINES="$(grep -cE '^test .* \.\.\. (ok|FAILED|ignored)' "$TEST_LOG" 2>/dev/null || true)"
TEST_LINES="${TEST_LINES:-0}"
IGNORED_LIST="$(grep -hE '^test .* \.\.\. ignored' "$TEST_LOG" 2>/dev/null || true)"

if [ "$FAST" = "0" ]; then
    run_gate release-build cargo build --release --offline || finish_on_failure release-build
    run_gate G13-budgets cargo test --release --offline --test budgets -- --nocapture || finish_on_failure G13-budgets
fi

BASELINE_AGE="absent (docs/budget-baseline.json not found)"
if [ -f docs/budget-baseline.json ]; then
    BASELINE_AGE="$(python3 - docs/budget-baseline.json <<'PY'
import datetime
import json
import sys

try:
    with open(sys.argv[1], encoding="utf-8") as handle:
        measured = json.load(handle).get("measured")
except (OSError, ValueError):
    measured = None
if not measured:
    print("unknown (no measured date)")
else:
    try:
        then = datetime.date.fromisoformat(measured)
        days = (datetime.date.today() - then).days
        print(f"{measured} ({days} day(s) old; compare on the release cadence)")
    except ValueError:
        print(f"{measured} (unparsable date)")
PY
)"
fi

{
    echo
    echo "## Test summary"
    echo
    echo '```'
    echo "${TEST_SUMMARY:-no test result line found}"
    echo "reported test lines: $TEST_LINES"
    echo '```'
    echo
    echo "Ignored (compile-time opt-in) tests:"
    echo
    if [ -n "$IGNORED_LIST" ]; then
        echo '```'
        printf '%s\n' "$IGNORED_LIST"
        echo '```'
    else
        echo "none"
    fi
    echo
    echo "## Budget baseline"
    echo
    echo "docs/budget-baseline.json: $BASELINE_AGE"
    echo
    echo "## Result"
    echo
    echo "PASS — every gate in this mode exited 0."
    echo
    echo "finished: $(date -u '+%Y-%m-%dT%H:%M:%SZ')"
} >> "$REPORT"

echo "gate report: $REPORT"
exit 0
