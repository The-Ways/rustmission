#!/usr/bin/env python3
"""A dependency-free Transmission RPC stand-in for the performance budgets (T091).

It implements the subset of the Transmission RPC the client uses while list
polling:

* the 409 CSRF handshake - any POST without the current
  ``X-Transmission-Session-Id`` is answered 409 with the header set;
* ``session-get`` - answers with a ``version`` the client accepts;
* ``torrent-get`` - answers a full slim poll (``fields`` present, no ``ids``),
  a ``"ids": "recently-active"`` poll, and an explicit id list. The fixture
  rows carry exactly the 41 names in ``SLIM_FIELDS``
  (``src/transmission/map.rs``); a request that names ``fields`` gets only
  those keys back, like a real daemon.

Everything is generated deterministically from ``--torrents``, so a payload
size measured here is the payload the client would receive from a daemon with
that many torrents. Each torrent object carries exactly the 41 ``SLIM_FIELDS``
names and nothing else; each tracker entry carries the five keys Transmission
4.0.6 writes for the ``trackers`` field (announce, id, scrape, sitename, tier,
verified against ``addTrackers`` in ``libtransmission/rpcimpl.cc`` at tag
4.0.6), with one tracker on every third torrent and two on the rest (an
average of 1.67 - private torrents have one, public ones several).

Output contract (stdout, line-buffered, JSON on one line after the marker):

    PORT <port>                  the bound port, printed once at startup
    REQUEST {...}                one line per HTTP request, with
                                 ``epoch`` (float seconds), ``kind``
                                 (``challenge``, ``session-get``,
                                 ``torrent-get:full``,
                                 ``torrent-get:recently-active``,
                                 ``torrent-get:ids``, or another method),
                                 ``torrents`` and ``bytes`` (the exact
                                 response body length) and
                                 ``forbidden_keys`` (``pieces`` or ``peers``
                                 keys found in the bytes just written - always
                                 empty for a slim response, per FR-136)
    STOPPING                     printed when SIGTERM/SIGINT shuts it down

``--check-only`` builds the fixture, serializes one full slim response and
prints its size and the forbidden-key scan without starting a server; it exits
non-zero if a heavyweight field is present.

Exit code 2 on a usage error, 1 when ``--check-only`` finds a forbidden key.
"""

import argparse
import hashlib
import json
import signal
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SESSION_ID = "rustmission-budget-fixture"
DAEMON_VERSION = "4.0.6"
DOWNLOAD_DIR = "/Users/fixture/Downloads"

# The 41 names src/transmission/map.rs::SLIM_FIELDS sends, in that order.
SLIM_FIELDS = [
    "activityDate",
    "addedDate",
    "bandwidthPriority",
    "corruptEver",
    "doneDate",
    "downloadDir",
    "downloadedEver",
    "downloadLimit",
    "downloadLimited",
    "error",
    "errorString",
    "eta",
    "file-count",
    "group",
    "hashString",
    "id",
    "isPrivate",
    "isStalled",
    "labels",
    "leftUntilDone",
    "name",
    "peersConnected",
    "peersGettingFromUs",
    "peersSendingToUs",
    "percentDone",
    "queuePosition",
    "rateDownload",
    "rateUpload",
    "recheckProgress",
    "secondsDownloading",
    "secondsSeeding",
    "seedRatioLimit",
    "seedRatioMode",
    "startDate",
    "status",
    "totalSize",
    "trackers",
    "uploadedEver",
    "uploadLimit",
    "uploadLimited",
    "uploadRatio",
]

# The keys a slim list response may never carry (FR-024, FR-136).
FORBIDDEN_KEYS = ("pieces", "peers")

# Base dates: a fixed epoch so the fixture is stable across runs.
ADDED_BASE = 1_690_000_000
ACTIVITY_BASE = 1_760_000_000

_LOCK = threading.Lock()


def emit(message):
    """Print one protocol line, flushed, never interleaved with another."""
    with _LOCK:
        sys.stdout.write(message + "\n")
        sys.stdout.flush()


def emit_request(record):
    emit("REQUEST " + json.dumps(record, separators=(",", ":")))


class RecentState:
    """Serves the ``recently-active`` poll from a small, moving slice."""

    def __init__(self, active):
        self.active = active
        self.polls = 0

    def select(self, torrents):
        self.polls += 1
        if not torrents or self.active <= 0:
            return []
        stride = max(1, len(torrents) // self.active)
        chosen = torrents[::stride][: self.active]
        changed = []
        for index, row in enumerate(chosen):
            copy = dict(row)
            copy["rateDownload"] += (self.polls + index) * 4096
            copy["rateUpload"] += (self.polls * 3 + index) * 1024
            copy["activityDate"] = ACTIVITY_BASE + self.polls
            changed.append(copy)
        return changed


def trackers_for(index):
    """The ``trackers`` array: 1 entry on every third torrent, 2 otherwise."""
    entries = [
        {
            "announce": "https://tracker.example.org/announce",
            "id": 0,
            "scrape": "https://tracker.example.org/scrape",
            "sitename": "tracker.example.org",
            "tier": 0,
        },
    ]
    if index % 3 != 0:
        entries.append({
            "announce": "udp://tracker2.example.org:6969/announce",
            "id": 1,
            "scrape": "",
            "sitename": "tracker2.example.org",
            "tier": 0,
        })
    return entries


def torrent(index):
    """One realistic slim fixture row; every SLIM_FIELDS key is present."""
    status = (4, 6, 0)[index % 3]
    downloading = status == 4
    seeding = status == 6
    total_size = 700_000_000 + index * 13_000_000
    percent_done = 1.0
    if downloading:
        percent_done = round(0.05 + (index % 80) * 0.01, 2)
    elif not seeding:
        percent_done = 0.4 if index % 4 else 1.0
    downloaded = int(total_size * percent_done)
    uploaded = int(downloaded * (1.0 + (index % 5) * 0.5)) if seeding else index * 7919
    added = ADDED_BASE + index * 3600
    completed = added + 86_400
    eta = -1
    if downloading:
        eta = 900 + (index % 50) * 600
    labels = (["linux"], ["linux", "iso"], [], ["fixtures"])[index % 4]
    trackers = trackers_for(index)
    return {
        "activityDate": ACTIVITY_BASE - index * 60,
        "addedDate": added,
        "bandwidthPriority": 0,
        "corruptEver": 0,
        "doneDate": completed if (seeding or percent_done >= 1.0) else 0,
        "downloadDir": DOWNLOAD_DIR,
        "downloadedEver": downloaded,
        "downloadLimit": 100,
        "downloadLimited": False,
        "error": 0,
        "errorString": "",
        "eta": eta,
        "file-count": 1 + index % 40,
        "group": "",
        "hashString": hashlib.sha1(
            ("rustmission-fixture-%d" % index).encode("utf-8")
        ).hexdigest(),
        "id": index,
        "isPrivate": index % 17 == 0,
        "isStalled": False,
        "labels": labels,
        "leftUntilDone": max(0, total_size - downloaded),
        "name": "Fixture Torrent %04d [budget]" % index,
        "peersConnected": index % 23,
        "peersGettingFromUs": index % 5,
        "peersSendingToUs": index % 7,
        "percentDone": percent_done,
        "queuePosition": index,
        "rateDownload": (index % 9) * 131_072 if downloading else 0,
        "rateUpload": (index % 7) * 65_536,
        "recheckProgress": 0.0,
        "secondsDownloading": index * 137,
        "secondsSeeding": index * 911 if seeding else 0,
        "seedRatioLimit": 2.0,
        "seedRatioMode": 0,
        "startDate": added + 60,
        "status": status,
        "totalSize": total_size,
        "trackers": trackers,
        "uploadedEver": uploaded,
        "uploadLimit": 50,
        "uploadLimited": False,
        "uploadRatio": (1.0 + (index % 5) * 0.5) if seeding else 0.0,
    }


def slim_view(row, fields):
    """The row reduced to the requested field names, like a real daemon."""
    if fields is None:
        return dict(row)
    return {name: row[name] for name in fields if name in row}


def full_payload(torrents, fields):
    return {"torrents": [slim_view(row, fields) for row in torrents]}


def scan_forbidden(payload):
    """The forbidden keys present anywhere in a serialized response object."""
    found = set()
    rows = payload.get("torrents")
    if isinstance(rows, list):
        for row in rows:
            if isinstance(row, dict):
                for key in FORBIDDEN_KEYS:
                    if key in row:
                        found.add(key)
    return sorted(found)


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "rustmission-mock-daemon/1.0"

    def log_message(self, fmt, *args):  # silence the default stderr noise
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(length)
        epoch = round(time.time(), 6)
        session = self.headers.get("X-Transmission-Session-Id")

        if session != SESSION_ID:
            self.send_response(409)
            self.send_header("X-Transmission-Session-Id", SESSION_ID)
            self.send_header("Content-Length", "0")
            self.end_headers()
            emit_request({
                "epoch": epoch,
                "kind": "challenge",
                "method": "",
                "torrents": 0,
                "bytes": 0,
                "forbidden_keys": [],
            })
            return

        try:
            request = json.loads(body.decode("utf-8"))
        except ValueError:
            self.send_response(400)
            self.send_header("Content-Length", "0")
            self.end_headers()
            emit_request({
                "epoch": epoch,
                "kind": "bad-json",
                "method": "",
                "torrents": 0,
                "bytes": 0,
                "forbidden_keys": [],
            })
            return

        method = request.get("method") or ""
        arguments = request.get("arguments") or {}
        server = self.server
        payload = None
        kind = method or "empty"
        count = 0
        forbidden = []

        if method == "session-get":
            kind = "session-get"
            payload = {
                "arguments": {
                    "version": DAEMON_VERSION,
                    "rpc-version": 17,
                    "rpc-version-minimum": 14,
                    "download-dir": DOWNLOAD_DIR,
                    "download-dir-free-space": 123_456_789_012,
                },
                "result": "success",
            }
        elif method == "torrent-get":
            fields = arguments.get("fields")
            ids = arguments.get("ids")
            if ids == "recently-active":
                kind = "torrent-get:recently-active"
                rows = server.recent.select(server.torrents)
                arguments_out = full_payload(rows, fields)
                arguments_out["removed"] = []
            elif ids is not None:
                kind = "torrent-get:ids"
                wanted = ids if isinstance(ids, list) else [ids]
                wanted_set = set(str(value) for value in wanted)
                rows = [
                    row for row in server.torrents
                    if row["hashString"] in wanted_set or str(row["id"]) in wanted_set
                ]
                arguments_out = full_payload(rows, fields)
            else:
                kind = "torrent-get:full"
                arguments_out = full_payload(server.torrents, fields)
            count = len(arguments_out["torrents"])
            payload = {"arguments": arguments_out, "result": "success"}
            forbidden = scan_forbidden(arguments_out)
        else:
            payload = {"arguments": {}, "result": "success"}

        body_out = json.dumps(payload, separators=(",", ":")).encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body_out)))
        self.end_headers()
        self.wfile.write(body_out)
        emit_request({
            "epoch": epoch,
            "kind": kind,
            "method": method,
            "torrents": count,
            "bytes": len(body_out),
            "forbidden_keys": forbidden,
        })


class Server(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True

    def __init__(self, address, torrents, active):
        self.torrents = torrents
        self.recent = RecentState(active)
        ThreadingHTTPServer.__init__(self, address, Handler)


def build_torrents(count):
    return [torrent(index) for index in range(count)]


def check_only(count, fields):
    """Serialize one full slim response, report its size, assert FR-136."""
    torrents = build_torrents(count)
    payload = full_payload(torrents, fields)
    body = json.dumps(
        {"arguments": payload, "result": "success"}, separators=(",", ":")
    ).encode("utf-8")
    forbidden = scan_forbidden(payload)
    emit(json.dumps({
        "torrents": len(torrents),
        "bytes": len(body),
        "fields": None if fields is None else len(fields),
        "forbidden_keys": forbidden,
    }, separators=(",", ":")))
    return 1 if forbidden else 0


def main():
    parser = argparse.ArgumentParser(
        description="A Transmission RPC stand-in for the rustmission budgets.")
    parser.add_argument("--port", type=int, default=0,
                        help="listen port; 0 lets the OS choose (default 0)")
    parser.add_argument("--torrents", type=int, default=0,
                        help="fixture size, e.g. 0 or 2000 (default 0)")
    parser.add_argument("--active", type=int, default=5,
                        help="rows the recently-active poll reports (default 5)")
    parser.add_argument("--check-only", action="store_true",
                        help="print one full slim response's size and exit")
    parser.add_argument("--fields", default=None,
                        help="comma-separated field list for --check-only; "
                             "the default is every SLIM_FIELDS name")
    args = parser.parse_args()

    if args.torrents < 0 or args.active < 0:
        parser.error("--torrents and --active must not be negative")

    if args.check_only:
        fields = None
        if args.fields is not None:
            fields = [name for name in args.fields.split(",") if name]
        sys.exit(check_only(args.torrents, fields))

    server = Server(("127.0.0.1", args.port), build_torrents(args.torrents),
                    args.active)

    def stop(_signum, _frame):
        threading.Thread(target=server.shutdown, daemon=True).start()

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)

    emit("PORT %d" % server.server_address[1])
    try:
        server.serve_forever(poll_interval=0.05)
    finally:
        server.server_close()
        emit("STOPPING")


if __name__ == "__main__":
    main()
