#!/usr/bin/env bash
#
# Run the opt-in live-daemon conformance tests against a real Transmission
# daemon. The default `cargo test` stays hermetic; these tests are all
# `#[ignore]` and only run through this script.
#
# Credentials come from the environment or from a gitignored .env at the
# repository root (TRANSMISSION_HOST, TRANSMISSION_PORT, TRANSMISSION_USERNAME,
# TRANSMISSION_PASSWORD). Nothing here is ever committed.
#
# The tests add nothing that outlives them: the ones that could add a torrent
# add it paused, and remove everything that appeared before they finish.
#
# Usage:  scripts/live_tests.sh [extra cargo test args...]
#
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo_root"

env_file="${TRANSMISSION_ENV_FILE:-$repo_root/.env}"
if [ -f "$env_file" ]; then
    set -a
    # shellcheck disable=SC1090
    . "$env_file"
    set +a
fi

if [ -z "${TRANSMISSION_HOST:-}" ]; then
    echo "TRANSMISSION_HOST is not set: export the credentials or place a" >&2
    echo "gitignored .env at $repo_root/.env (see the project's test notes)." >&2
    exit 2
fi

echo "Running live-daemon tests against ${TRANSMISSION_HOST}:${TRANSMISSION_PORT:-9091}"
cargo test --test live_daemon -- --ignored --test-threads=1 "$@"
