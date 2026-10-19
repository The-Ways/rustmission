#!/usr/bin/env bash
#
# Record the protocol-critical Transmission replies from a live daemon and
# rewrite tests/fixtures/ with sanitised copies.
#
# The fixtures are the point: a test that claims a body is "what the daemon
# sends" must be able to show it was recorded, not written by hand. This script
# is the only thing that writes them. Re-run it and diff tests/fixtures/ to see
# protocol drift.
#
# Credentials come from the environment or from a gitignored .env at the
# repository root (TRANSMISSION_HOST, TRANSMISSION_PORT, TRANSMISSION_USERNAME,
# TRANSMISSION_PASSWORD). Nothing here prints them, and nothing derived from
# them is written to disk.
#
# The daemon holds the user's real torrents, so the two captures that must add
# something do so paused and remove it again; the script snapshots the torrent
# list first and removes anything new in a finally block.
#
# Usage:  scripts/capture_fixtures.sh
#
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
fixtures="$repo_root/tests/fixtures"

env_file="${TRANSMISSION_ENV_FILE:-$repo_root/.env}"
if [ -f "$env_file" ]; then
    set -a
    # shellcheck disable=SC1090
    . "$env_file"
    set +a
fi

mkdir -p "$fixtures"

exec python3 - "$fixtures" <<'PY'
import base64
import datetime
import hashlib
import json
import os
import sys
import urllib.error
import urllib.request

FIXDIR = sys.argv[1]
SLIM_FIELDS = [
    "activityDate", "addedDate", "bandwidthPriority", "corruptEver", "doneDate",
    "downloadDir", "downloadedEver", "downloadLimit", "downloadLimited", "error",
    "errorString", "eta", "group", "hashString", "id",
    "isPrivate", "isStalled", "labels", "leftUntilDone", "name",
    "peersConnected", "peersGettingFromUs", "peersSendingToUs", "percentDone",
    "queuePosition", "rateDownload", "rateUpload", "recheckProgress",
    "secondsDownloading", "secondsSeeding", "seedRatioLimit", "seedRatioMode",
    "startDate", "status", "totalSize", "trackers", "uploadedEver",
    "uploadLimit", "uploadLimited", "uploadRatio",
]
SALT = b"rustmission-fixture:"
SYNTH_NAME = "[Example] Synthetic Sample [01][1080p].mkv"
URL_THAT_CANNOT_BE_FETCHED = "http://this-host-does-not-exist.invalid/a.torrent"


def required(name):
    value = os.environ.get(name, "").strip()
    if not value:
        sys.exit(
            f"{name} is not set; export it or source the gitignored .env first"
        )
    return value


HOST = required("TRANSMISSION_HOST")
PORT = required("TRANSMISSION_PORT")
USERNAME = os.environ.get("TRANSMISSION_USERNAME", "")
PASSWORD = os.environ.get("TRANSMISSION_PASSWORD", "")
ENDPOINT = f"http://{HOST}:{PORT}/transmission/rpc"
SESSION = {"id": None}


def call(method, arguments):
    """One RPC call, completing the 409 session-id handshake when needed."""
    body = json.dumps({"method": method, "arguments": arguments}).encode("utf-8")
    for attempt in range(2):
        request = urllib.request.Request(ENDPOINT, data=body, method="POST")
        request.add_header("Content-Type", "application/json")
        if SESSION["id"]:
            request.add_header("X-Transmission-Session-Id", SESSION["id"])
        if USERNAME or PASSWORD:
            token = base64.b64encode(f"{USERNAME}:{PASSWORD}".encode()).decode()
            request.add_header("Authorization", f"Basic {token}")
        try:
            with urllib.request.urlopen(request, timeout=30) as response:
                return json.loads(response.read().decode("utf-8"))
        except urllib.error.HTTPError as error:
            if error.code == 409 and attempt == 0:
                SESSION["id"] = error.headers.get("X-Transmission-Session-Id")
                if not SESSION["id"]:
                    sys.exit("the daemon challenged without sending a session id")
                continue
            raise
    raise RuntimeError("the session-id handshake did not finish")


def synth_hash(value):
    return hashlib.sha1(SALT + value.encode("utf-8")).hexdigest()


def synth_tracker(index, kind):
    return f"http://tracker{index}.example/{kind}"


def sanitize_add_reply(reply):
    arguments = reply.get("arguments") or {}
    for key in ("torrent-duplicate", "torrent_duplicate", "torrent-added", "torrent_added"):
        torrent = arguments.get(key)
        if isinstance(torrent, dict):
            if "hashString" in torrent:
                torrent["hashString"] = synth_hash(torrent["hashString"])
            if "name" in torrent:
                torrent["name"] = SYNTH_NAME
    return reply


def sanitize_torrent(torrent):
    if "hashString" in torrent:
        torrent["hashString"] = synth_hash(torrent["hashString"])
    if "name" in torrent:
        torrent["name"] = SYNTH_NAME
    torrent.pop("downloadDir", None)
    torrent["downloadDir"] = "/downloads"
    if "labels" in torrent:
        torrent["labels"] = []
    for index, tracker in enumerate(torrent.get("trackers", []) or []):
        if "announce" in tracker:
            tracker["announce"] = synth_tracker(index, "announce")
        if "scrape" in tracker:
            tracker["scrape"] = synth_tracker(index, "scrape")
    for index, tracker in enumerate(torrent.get("trackerStats", []) or []):
        for field in ("announce", "scrape", "host"):
            if field in tracker:
                tracker[field] = synth_tracker(index, "announce")
        tracker.pop("lastAnnounceResult", None)
        tracker.pop("lastScrapeResult", None)
    for index, entry in enumerate(torrent.get("files", []) or []):
        name = entry.get("name")
        if isinstance(name, str):
            entry["name"] = f"sample/directory/file{index}.bin"
    return torrent


def sanitize_session_get(reply):
    arguments = reply["arguments"]
    # The CSRF token and the daemon's own paths are the only user-specific
    # values here; the version strings are the provenance and stay untouched.
    arguments["session-id"] = "0" * 48
    arguments["config-dir"] = "/config"
    arguments["download-dir"] = "/downloads"
    arguments["incomplete-dir"] = "/downloads/incomplete"
    arguments["script-torrent-done-filename"] = ""
    return reply


def write_fixture(name, reply):
    path = os.path.join(FIXDIR, name)
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(reply, handle, indent=2, ensure_ascii=False)
        handle.write("\n")
    print(f"wrote {name}")


def hash_set():
    reply = call("torrent-get", {"fields": ["hashString"]})
    return {torrent["hashString"] for torrent in reply["arguments"]["torrents"]}


def remove_hashes(hashes):
    if not hashes:
        return
    call("torrent-remove", {"ids": list(hashes), "delete-local-data": False})
    print(f"removed {len(hashes)} capture torrent(s)")


def synthetic_torrent_base64():
    """A structurally valid 1 KiB single-file torrent, used once, paused."""
    pieces = hashlib.sha1(b"\x00" * 1024).digest()
    info = (
        b"d6:lengthi1024e4:name4:test12:piece lengthi16384e6:pieces20:"
        + pieces
        + b"e"
    )
    torrent = b"d8:announce13:http://t.co/a4:info" + info + b"e"
    return base64.b64encode(torrent).decode("ascii")


def main():
    before = hash_set()
    captured_ids = []
    try:
        # 1. session-get: the version and rpc-version are the provenance; the
        #    session id and paths are replaced.
        session = sanitize_session_get(call("session-get", {}))
        write_fixture("session-get.json", session)

        # 2. Pick a small representative set: the first torrent, one with
        #    trackers, and one still incomplete.
        listing = call(
            "torrent-get",
            {"fields": ["id", "hashString", "name", "percentDone", "trackers"]},
        )["arguments"]["torrents"]
        if not listing:
            sys.exit("the daemon holds no torrents; nothing to sample")
        chosen = {listing[0]["id"]}
        with_trackers = next((t for t in listing if t.get("trackers")), None)
        if with_trackers:
            chosen.add(with_trackers["id"])
        incomplete = min(listing, key=lambda t: t.get("percentDone", 1.0))
        if incomplete.get("percentDone", 1.0) < 0.999:
            chosen.add(incomplete["id"])
        captured_ids = sorted(chosen)

        # 3. A representative torrent-get payload with the slim field set.
        payload = call(
            "torrent-get", {"ids": captured_ids, "fields": SLIM_FIELDS}
        )
        for torrent in payload["arguments"]["torrents"]:
            sanitize_torrent(torrent)
        write_fixture("torrent-get.json", payload)

        # 4. Re-add an existing torrent by magnet: side-effect free, and the
        #    only way to see the real duplicate shape.
        original = listing[0]
        magnet = f"magnet:?xt=urn:btih:{original['hashString']}"
        duplicate = call(
            "torrent-add", {"filename": magnet, "paused": True}
        )
        if duplicate.get("result") != "success" or not any(
            key in (duplicate.get("arguments") or {})
            for key in ("torrent-duplicate", "torrent_duplicate")
        ):
            sys.exit(f"the duplicate add did not produce the expected shape: {duplicate}")
        write_fixture("torrent-add-duplicate.json", sanitize_add_reply(duplicate))

        # 5. A URL the daemon cannot fetch: the app-side fetch fallback keys off
        #    this exact result prefix. It creates no torrent.
        url_failure = call(
            "torrent-add", {"filename": URL_THAT_CANNOT_BE_FETCHED, "paused": True}
        )
        if str(url_failure.get("result", "")).startswith("success"):
            sys.exit(f"the unfetchable URL unexpectedly succeeded: {url_failure}")
        write_fixture("torrent-add-url-failure.json", url_failure)

        # 6. A real refusal: structurally invalid metainfo. It creates nothing.
        garbage = base64.b64encode(b"this is not a bencoded torrent").decode("ascii")
        refused = call("torrent-add", {"metainfo": garbage, "paused": True})
        if str(refused.get("result", "")).startswith("success"):
            sys.exit(f"the invalid metainfo unexpectedly succeeded: {refused}")
        write_fixture("torrent-add-refused.json", refused)

        # 7. A successful add, paused so nothing downloads, removed immediately.
        added = call(
            "torrent-add",
            {"metainfo": synthetic_torrent_base64(), "paused": True},
        )
        torrent_added = (added.get("arguments") or {}).get("torrent-added") or (
            added.get("arguments") or {}
        ).get("torrent_added")
        if added.get("result") != "success" or not torrent_added:
            sys.exit(f"the successful add did not produce torrent-added: {added}")
        # The reply is sanitised in place, so the real hash has to be read for
        # the removal before sanitising replaces it with the synthetic one.
        added_hash = torrent_added["hashString"]
        write_fixture("torrent-add-added.json", sanitize_add_reply(added))
        remove_hashes([added_hash])

        after = hash_set()
        print(f"torrent count: {len(before)} before, {len(after)} after")

        version = session["arguments"].get("version", "unknown")
        rpc_version = session["arguments"].get("rpc-version", "unknown")
        capture_date = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d")
        write_provenance(
            version, rpc_version, capture_date, captured_ids
        )
    finally:
        leftovers = hash_set() - before
        remove_hashes(leftovers)
        if leftovers:
            raise SystemExit(
                f"{len(leftovers)} torrent(s) were left behind and have been removed"
            )


def write_provenance(version, rpc_version, capture_date, captured_ids):
    slim = ", ".join(f"`{field}`" for field in SLIM_FIELDS)
    text = f"""# Fixture provenance

Every body in this directory was recorded from a live Transmission daemon by
`scripts/capture_fixtures.sh`. They are the daemon's own bytes, not bodies
written by hand to match what the implementation believes.

- **Daemon version**: `{version}`
- **RPC version**: `{rpc_version}`
- **Capture date**: {capture_date}
- **Capture command**: `scripts/capture_fixtures.sh` (reads
  `TRANSMISSION_HOST`, `TRANSMISSION_PORT`, `TRANSMISSION_USERNAME`,
  `TRANSMISSION_PASSWORD` from the environment or a gitignored `.env`)
- **Re-capture and diff**: run the command again and `git diff tests/fixtures/`
  to see protocol drift.

## Substitutions

The daemon belongs to a person, so the capture replaces the user's library
data with synthetic values of the same type while keeping the wire shape
intact. This table is the whole list of substitutions:

| Field | Replacement |
| --- | --- |
| info hash (`hashString`, magnet `xt=urn:btih:`) | SHA-1 of `rustmission-fixture:<original>`, 40 lower-case hex |
| torrent `name` | `{SYNTH_NAME}` |
| torrent `downloadDir` | `/downloads` |
| torrent file paths in a `files` array | `sample/directory/fileN.bin` |
| `trackers[].announce` / `scrape` / `host` | `http://trackerN.example/announce` |
| `trackerStats[].lastAnnounceResult` / `lastScrapeResult` | removed |
| `labels` | `[]` |
| session-get `session-id` | 48 zero characters |
| session-get `config-dir` / `download-dir` / `incomplete-dir` | `/config`, `/downloads`, `/downloads/incomplete` |

No host, username, password, or private-tracker passkey is present in any
fixture. The `version` and `rpc-version` fields are deliberately **not**
substituted: they are the provenance.

## The fixtures

### `session-get.json`
- Method `session-get`, arguments `{{}}`.
- Carries the real `version` and `rpc-version`; the read path (`RpcClient::connect`)
  needs `version` non-empty and the poll loop reads `download-dir-free-space`.

### `torrent-get.json`
- Method `torrent-get`, arguments
  `{{"ids": {json.dumps(captured_ids)}, "fields": [<the 40 slim fields>]}}`.
- Slim fields: {slim}.
- Represents a completed torrent with trackers as well as an incomplete one.
  Note: there is no `file-count` field (Transmission silently zero-fills an
  unknown name); the real files live in the `files` array, which the slim poll
  never requests, and the file count is its length. `group` is still requested
  and the RPC 16 daemon answers it with the integer `0`, which the app renders
  as a blank group.

### `torrent-add-duplicate.json`
- Method `torrent-add`, arguments
  `{{"filename": "magnet:?xt=urn:btih:<an existing hash>", "paused": true}}`.
- What Transmission 3.00 actually sends for a duplicate: `"result": "success"`
  with the existing torrent under `arguments.torrent-duplicate`
  (`{{id, name, hashString}}`). Side-effect free: re-adding an existing magnet
  changes nothing.

### `torrent-add-url-failure.json`
- Method `torrent-add`, arguments
  `{{"filename": "{URL_THAT_CANNOT_BE_FETCHED}", "paused": true}}`.
- The `gotMetadataFromURL: ...` result is the one refusal the app answers by
  downloading the URL itself. No torrent is created.

### `torrent-add-refused.json`
- Method `torrent-add`, arguments `{{"metainfo": "<base64 of garbage>"}}`.
- A real non-`success` result, used to pin that the daemon's own result string
  reaches the user.

### `torrent-add-added.json`
- Method `torrent-add`, arguments
  `{{"metainfo": "<base64 of a 1 KiB single-file torrent>", "paused": true}}`.
- The torrent was added **paused** (so it can never download) and removed in the
  same run with `torrent-remove` + `delete-local-data: false`. The script
  snapshots the torrent list before and after and removes anything new.
"""
    with open(os.path.join(FIXDIR, "PROVENANCE.md"), "w", encoding="utf-8") as handle:
        handle.write(text)
    print("wrote PROVENANCE.md")


if __name__ == "__main__":
    main()
PY
