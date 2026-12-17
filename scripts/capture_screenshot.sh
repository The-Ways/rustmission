#!/usr/bin/env bash
#
# Capture the README screenshot of the running rustmission window.
#
# macOS only. The application is launched from a temporary minimal .app bundle
# against a synthetic demo daemon on 127.0.0.1, with a throwaway HOME and no
# credentials, so no real daemon, settings profile, or credential is used. The
# demo rows come from scripts/mock_daemon.py with renamed rows; the budget
# fixture defaults are untouched.
#
# Requirements: macOS, Screen Recording permission for the terminal, python3,
# swift, screencapture, sips, and a built binary (cargo build --offline).
#
# Usage: scripts/capture_screenshot.sh [output.png]
#        Default output: docs/images/main-window.png
#
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-$ROOT/docs/images/main-window.png}"
BIN="${RUSTMISSION_BIN:-$ROOT/target/debug/rustmission}"

if [ "$(uname -s)" != "Darwin" ]; then
    echo "capture_screenshot.sh captures a macOS window; use it on macOS." >&2
    exit 2
fi
for tool in python3 swift screencapture sips; do
    command -v "$tool" >/dev/null 2>&1 || {
        echo "capture_screenshot.sh needs $tool on PATH" >&2
        exit 2
    }
done

if [ ! -x "$BIN" ]; then
    echo "building $BIN with cargo build --offline" >&2
    (cd "$ROOT" && cargo build --offline --bin rustmission)
fi

TMP="$(mktemp -d "${TMPDIR:-/tmp}/rustmission-screenshot.XXXXXX")"
DAEMON_PID=""
APP_PID=""
cleanup() {
    if [ -n "$APP_PID" ]; then
        kill "$APP_PID" 2>/dev/null || true
        wait "$APP_PID" 2>/dev/null || true
    fi
    if [ -n "$DAEMON_PID" ]; then
        kill "$DAEMON_PID" 2>/dev/null || true
        wait "$DAEMON_PID" 2>/dev/null || true
    fi
    rm -rf "$TMP"
}
trap cleanup EXIT

mkdir -p "$(dirname "$OUT")"

# A bare Mach-O binary opens a window whose webview stays blank; the same
# binary inside a minimal .app bundle renders, so the capture uses a temporary
# bundle with its own identifier instead of the installed application's.
APP="$TMP/Rustmission.app"
mkdir -p "$APP/Contents/MacOS"
cp "$BIN" "$APP/Contents/MacOS/rustmission"
cat >"$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>rustmission</string>
<key>CFBundleIdentifier</key><string>info.theways.rustmission.capture</string>
<key>CFBundleName</key><string>rustmission</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundleShortVersionString</key><string>0.0.0</string>
<key>CFBundleVersion</key><string>0.0.0</string>
<key>LSMinimumSystemVersion</key><string>10.15</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST

# Demo daemon: the budget mock's server and row generator, with readable names
# and labels so the README shows a plausible library instead of test data.
python3 - "$ROOT" >"$TMP/daemon.log" 2>"$TMP/daemon.err" <<'PY' &
import importlib.util
import os
import sys

root = sys.argv[1]
spec = importlib.util.spec_from_file_location(
    "mock_daemon", os.path.join(root, "scripts/mock_daemon.py")
)
mock = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mock)

NAMES = [
    "Debian 12.8 amd64 netinst ISO",
    "Ubuntu 24.04.2 LTS Desktop amd64",
    "Fedora Workstation Live 41",
    "Arch Linux 2026.12.01 x86_64",
    "Linux Mint 22.1 Cinnamon 64-bit",
    "Rust Programming Language Documentation",
    "Blender Open Movies - Sintel 4K",
    "Big Buck Bunny - Open Movie 2160p",
    "NASA Artemis II Launch Highlights",
    "Wikipedia English Dump 2026-11",
    "LibreOffice 25.2 Community",
    "Creative Commons Music Pack 2026",
]
LABELS = [
    ["linux", "iso"],
    ["linux"],
    ["linux"],
    ["docs"],
    ["media", "4k"],
    [],
]

torrents = mock.build_torrents(len(NAMES))
for index, row in enumerate(torrents):
    row["name"] = NAMES[index]
    row["labels"] = LABELS[index % len(LABELS)]

server = mock.Server(("127.0.0.1", 0), torrents, 4)
print("PORT %d" % server.server_address[1], flush=True)
try:
    server.serve_forever(poll_interval=0.05)
except KeyboardInterrupt:
    pass
PY
DAEMON_PID=$!

PORT=""
for _ in $(seq 1 100); do
    PORT="$(awk '/^PORT /{print $2; exit}' "$TMP/daemon.log" 2>/dev/null || true)"
    [ -n "$PORT" ] && break
    kill -0 "$DAEMON_PID" 2>/dev/null || break
    sleep 0.1
done
if [ -z "$PORT" ]; then
    echo "the demo daemon did not start:" >&2
    cat "$TMP/daemon.err" >&2 || true
    exit 1
fi

CONFIG="$TMP/home/Library/Application Support/info.theways.rustmission"
mkdir -p "$CONFIG"
cat >"$CONFIG/settings.json" <<JSON
{
  "startup": "default",
  "automatic_updates": false,
  "refresh_rate_ms": 1000,
  "ui": { "theme": "light" },
  "servers": [
    {
      "id": "0f9b3a5e-6c1d-4a2b-9e3f-7d5c1a2b3c4d",
      "name": "Demo server",
      "host": "127.0.0.1",
      "protocol": "http",
      "port": $PORT,
      "path": "/transmission/rpc",
      "username": "",
      "default": true,
      "last_used_unix_ms": 0,
      "tls_security": "default"
    }
  ],
  "window": {
    "x": 80,
    "y": 80,
    "width": 1280,
    "height": 820,
    "maximized": false,
    "fullscreen": false
  }
}
JSON

HOME="$TMP/home" "$APP/Contents/MacOS/rustmission" >"$TMP/app.log" 2>&1 &
APP_PID=$!

# The app has connected and fetched the list once the daemon logs the full poll.
READY=""
for _ in $(seq 1 150); do
    if grep -q '"kind":"torrent-get:full"' "$TMP/daemon.log" 2>/dev/null; then
        READY=1
        break
    fi
    kill -0 "$APP_PID" 2>/dev/null || break
    sleep 0.2
done
if [ -z "$READY" ]; then
    echo "the app did not complete a full torrent poll:" >&2
    cat "$TMP/app.log" >&2 || true
    cat "$TMP/daemon.err" >&2 || true
    exit 1
fi

cat >"$TMP/window.swift" <<'SWIFT'
import AppKit
import CoreGraphics
import Foundation

let pid = Int32(ProcessInfo.processInfo.environment["RUSTMISSION_PID"] ?? "") ?? 0
if let app = NSRunningApplication(processIdentifier: pid) {
    app.activate(options: [.activateAllWindows])
}
let deadline = Date().addingTimeInterval(20)
repeat {
    let list = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] ?? []
    for entry in list {
        let owner = entry[kCGWindowOwnerPID as String] as? Int32 ?? 0
        let layer = entry[kCGWindowLayer as String] as? Int ?? -1
        let bounds = entry[kCGWindowBounds as String] as? [String: Any] ?? [:]
        let width = bounds["Width"] as? Double ?? 0
        let height = bounds["Height"] as? Double ?? 0
        if owner == pid && layer == 0 && width >= 400 && height >= 300 {
            if let number = entry[kCGWindowNumber as String] as? Int {
                print(number)
                exit(0)
            }
        }
    }
    Thread.sleep(forTimeInterval: 0.2)
} while Date() < deadline
exit(1)
SWIFT

RUSTMISSION_PID="$APP_PID" swift "$TMP/window.swift" >"$TMP/window.id" 2>"$TMP/window.err" &
WINDOW_LOOKUP=$!
WID=""
for _ in $(seq 1 150); do
    if ! kill -0 "$WINDOW_LOOKUP" 2>/dev/null; then
        WID="$(head -n 1 "$TMP/window.id" 2>/dev/null || true)"
        break
    fi
    sleep 0.2
done
wait "$WINDOW_LOOKUP" 2>/dev/null || true
if [ -z "$WID" ]; then
    echo "could not find the rustmission window:" >&2
    cat "$TMP/window.err" >&2 || true
    cat "$TMP/app.log" >&2 || true
    exit 1
fi

# Give the webview time to paint the list after the poll was logged.
sleep 2

screencapture -x -o -l"$WID" "$TMP/raw.png"
[ -s "$TMP/raw.png" ] || {
    echo "screencapture produced no image; is Screen Recording allowed for this terminal?" >&2
    exit 1
}

sips -Z 1600 -s format png "$TMP/raw.png" --out "$OUT" >/dev/null
echo "captured window $WID to $OUT"
sips -g pixelWidth -g pixelHeight "$OUT" | tail -2
