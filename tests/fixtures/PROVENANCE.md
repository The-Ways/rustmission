# Fixture provenance

Every body in this directory was recorded from a live Transmission daemon by
`scripts/capture_fixtures.sh`. They are the daemon's own bytes, not bodies
written by hand to match what the implementation believes.

- **Daemon version**: `3.00 (bb6b5a062e)`
- **RPC version**: `16`
- **Capture date**: 2026-10-18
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
| torrent `name` | `[Example] Synthetic Sample [01][1080p].mkv` |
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
- Method `session-get`, arguments `{}`.
- Carries the real `version` and `rpc-version`; the read path (`RpcClient::connect`)
  needs `version` non-empty and the poll loop reads `download-dir-free-space`.

### `torrent-get.json`
- Method `torrent-get`, arguments
  `{"ids": [1, 13, 121], "fields": [<the 41 slim fields>]}`.
- Slim fields: `activityDate`, `addedDate`, `bandwidthPriority`, `corruptEver`, `doneDate`, `downloadDir`, `downloadedEver`, `downloadLimit`, `downloadLimited`, `error`, `errorString`, `eta`, `file-count`, `group`, `hashString`, `id`, `isPrivate`, `isStalled`, `labels`, `leftUntilDone`, `name`, `peersConnected`, `peersGettingFromUs`, `peersSendingToUs`, `percentDone`, `queuePosition`, `rateDownload`, `rateUpload`, `recheckProgress`, `secondsDownloading`, `secondsSeeding`, `seedRatioLimit`, `seedRatioMode`, `startDate`, `status`, `totalSize`, `trackers`, `uploadedEver`, `uploadLimit`, `uploadLimited`, `uploadRatio`.
- Represents a completed torrent with trackers as well as an incomplete one.
  Note: the RPC 16 daemon answers `file-count` and `group` with `0` for every
  torrent (unknown fields are zero-filled); the real files live in the `files`
  array, which the slim poll never requests.
- The recording predates 2026-10-19 and still carries the zero-filled
  `file-count` key: it is the evidence that the field is not real and that the
  mapper ignores it. The application's slim set has since dropped `file-count`
  (40 names), and `scripts/capture_fixtures.sh` no longer requests it, so a
  future re-capture will drop the key and show a diff.

### `torrent-add-duplicate.json`
- Method `torrent-add`, arguments
  `{"filename": "magnet:?xt=urn:btih:<an existing hash>", "paused": true}`.
- What Transmission 3.00 actually sends for a duplicate: `"result": "success"`
  with the existing torrent under `arguments.torrent-duplicate`
  (`{id, name, hashString}`). Side-effect free: re-adding an existing magnet
  changes nothing.

### `torrent-add-url-failure.json`
- Method `torrent-add`, arguments
  `{"filename": "http://this-host-does-not-exist.invalid/a.torrent", "paused": true}`.
- The `gotMetadataFromURL: ...` result is the one refusal the app answers by
  downloading the URL itself. No torrent is created.

### `torrent-add-refused.json`
- Method `torrent-add`, arguments `{"metainfo": "<base64 of garbage>"}`.
- A real non-`success` result, used to pin that the daemon's own result string
  reaches the user.

### `torrent-add-added.json`
- Method `torrent-add`, arguments
  `{"metainfo": "<base64 of a 1 KiB single-file torrent>", "paused": true}`.
- The torrent was added **paused** (so it can never download) and removed in the
  same run with `torrent-remove` + `delete-local-data: false`. The script
  snapshots the torrent list before and after and removes anything new.
