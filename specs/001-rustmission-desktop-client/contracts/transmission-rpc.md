# Contract: Transmission RPC (outbound daemon interface)

**Feature**: rustmission — Lightweight Desktop Transmission Client | **Date**: 2026-10-14

This is the contract `src/transmission/` must satisfy. It is the rustmission subset of the Transmission RPC specification. Where this file defines a call, it wins over the upstream specification; where it is silent, the upstream specification wins. `docs/transmission.md` is the source of this contract.

## 1. Transport

| Aspect | Requirement |
| --- | --- |
| Method | `POST` |
| Content-Type | `application/json` |
| URL | `<protocol>://<host>:<port><path>`, default `http://<host>:9091/transmission/rpc` |
| Auth | HTTP Basic; empty username and password allowed for an unauthenticated daemon |
| Session header | `X-Transmission-Session-Id`: send the last seen value |
| CSRF | On HTTP 409, read `X-Transmission-Session-Id` from the response, store it, and retry the **identical** body **once** |
| Timeouts | Connect/login 10 s; other requests 30 s |
| TLS | Verify unless the server's `tls_security` is `insecure`; a trusted certificate is added as an extra root for that client only, with verification still on |
| Success | Only `"result": "success"`. Any other `result` string is an error and is surfaced |

### URL building

1. Protocol is `http` or `https` only.
2. If the host contains `:` and is not already bracketed, wrap it in `[]` (IPv6).
3. Join `path` with any extra endpoint, stripping duplicate slashes.
4. A pasted `https://host:9091/transmission/rpc` in the host field is split into protocol, host, and port.

## 2. Connect

Request: `{ "method": "session-get" }`

Read `arguments.version`. If missing or blank, fail with `ErrorKind::Response` and "Transmission did not return its version". Display as `Transmission <version>` in the status footer.

**Capabilities hard-coded true for every successful connect**: magnet links, labels, upload-time file selection, file priorities (Skip/Low/Normal/High), set location, torrent details, peers, trackers, tracker add/edit/remove, tracker sidebar filter, per-torrent speed limits, per-torrent ratio limit, free disk space (`arguments["download-dir-free-space"]`).

**Never enabled** (the upload form must hide them): alternative speed toggle, rename torrent on add, skip hash check, first and last piece priority.

## 3. Slim list fields

The exact `fields` array for list polls and for `recently-active` (40 fields):

```text
activityDate, addedDate, bandwidthPriority, corruptEver, doneDate,
downloadDir, downloadedEver, downloadLimit, downloadLimited,
error, errorString, eta, group, hashString, id,
isPrivate, isStalled, labels, leftUntilDone, name,
peersConnected, peersGettingFromUs, peersSendingToUs,
percentDone, queuePosition, rateDownload, rateUpload, recheckProgress,
secondsDownloading, secondsSeeding, seedRatioLimit, seedRatioMode,
startDate, status, totalSize, trackers, uploadedEver,
uploadLimit, uploadLimited, uploadRatio
```

`trackers` is requested only for the sidebar host filter and the Tracker column: keep `announce` and `sitename` per tracker and drop the rest.

**Never requested on a list poll**: `files`, `fileStats`, `peers`, `pieces`, `availability`, `priorities`, `wanted`, `trackerStats`, `magnetLink`, `comment`, `webseeds`.

There is no `file-count` field: Transmission has none and silently zero-fills an unknown name, so the file count is the length of a real `files` array instead.

Free space comes from a **parallel** `session-get` reading `download-dir-free-space`; display it in the footer when present.

**Availability column**: `availability` is a per-piece array. Request it only when the column is enabled and only for the visible page of rows. Cache the computed percent on the row until the next full reconcile. Percent = (count of entries whose numeric value is not 0) / array length. Empty or missing array displays blank.

**Files column**: the count is a `files` array length. Request `files` only when the column is enabled and only for the visible page of rows, with the same once-per-reconcile cache as availability. Until the count is known the cell renders blank, never `0`, and sorting treats it as blank.

## 4. Poll shapes

| # | When | Request |
| --- | --- | --- |
| 1 | On connect | `session-get` + full slim `torrent-get` |
| 2 | Every `refresh_rate` (1000/2000/4000 ms) | `torrent-get` with `"ids": "recently-active"` and the slim fields, in parallel with a light `session-get` for free space only |
| 3 | Every 30 s, or when sort/filter changes need accurate counts | Full slim `torrent-get` + reconcile (rows absent from the full response are removed) |
| 4 | While the details panel is open | A separate 2 s `torrent-get` for that hash only, with the fields the active view needs; paused when the panel closes |
| 5 | After a mutation (start, stop, add, remove) | One immediate slim refresh for the affected ids |

`recently-active` does not report deletions; the 30 s reconcile is what removes torrents deleted by another client. A torrent removed by this app is also removed from the list immediately on success. If a poll exceeds the interval, skip the missed tick — never queue overlapping polls; one list request in flight.

## 5. Row mapping

### Status integers

| Value | Name |
| --- | --- |
| 0 | stopped |
| 1 | check wait |
| 2 | check (verifying) |
| 3 | download wait |
| 4 | download |
| 5 | seed wait |
| 6 | seed |

`error`: 0 ok, 1 tracker warning, 2 tracker error, 3 local error. Any non-zero value matches the error filter.

### `status_text` precedence (evaluated in this order)

| Predicate | Text |
| --- | --- |
| status is 2 | Verifying |
| status is 1 | Queued to Verify |
| status is 1, 3, or 5 | Queued |
| status is 6 | Seeding |
| status is 4, or status is 2 | Downloading |
| error is not 0 | Error |
| status is 0 and percent is not complete | Stopped |
| status is 0, percent is complete, error is 0 | Completed |
| anything else | Unknown |

"Queued to Verify" wins over "Queued" because it is checked first. While verifying, display `recheckProgress` (0..1) instead of `percentDone`. Complete means `percent_done >= 0.999`.

### Sidebar buckets

| Filter id | Label | Matches |
| --- | --- | --- |
| all | All | every torrent |
| downloading | Downloading | status download, or verifying |
| finished | Finished | the complete predicate |
| seeding | Seeding | status seed |
| stopped | Stopped | status stopped and not complete |
| error | Failed | `error != 0` |

A torrent can appear in Failed and another bucket at once. The status text prefers verifying/queued/seeding/downloading before error, but the Failed filter uses `error != 0` regardless of status text.

### Field conversions

| UI field | RPC | Conversion |
| --- | --- | --- |
| id, hash | `hashString` | string |
| name | `name` | string |
| display name | `name` | When clean names is on: replace `.` and `_` with spaces, move a trailing `[...]` group to the front (`[group] rest` → `rest [group]`), then trim. No lowercasing, no release-tag scrubber |
| size | `totalSize` | bytes |
| percent | `percentDone` | 0..1; `recheckProgress` while verifying |
| downloaded | `downloadedEver` | bytes |
| uploaded | `uploadedEver` | bytes |
| ratio | `uploadRatio` | already a ratio (1.5 = 1.50), not per-mille; two decimals when `>= 0` |
| ratio limit | `seedRatioLimit` when `seedRatioMode > 0` | otherwise blank |
| upload speed | `rateUpload` | bytes/s |
| download speed | `rateDownload` | bytes/s |
| upload limit | `uploadLimit` when `uploadLimited` | RPC is KB/s; store and display as bytes/s (`* 1024`); 0 or not limited displays blank/unlimited |
| download limit | `downloadLimit` when `downloadLimited` | same KB/s → bytes/s rule |
| eta | `eta` | seconds; blank when missing, `< 1`, or `> 30 days` |
| label | `labels[0]` | the sidebar lists the unique set of all labels on all torrents |
| peers | `peersSendingToUs` of `peersConnected` | "N of M" when both are integers |
| seeds | `peersGettingFromUs` of `peersConnected` | same shape |
| queue | `queuePosition` | integer; blank when negative |
| added | `addedDate` | unix seconds → local date-time |
| completed | `doneDate` | unix seconds; blank when missing or `<= 0` |
| save path | `downloadDir` | string |
| trackers | each `trackers[].announce` | list of announce URLs |
| tracker column | `trackers[0].sitename` else first announce | string |
| activity | `activityDate` | unix seconds → ms; blank when `<= 0` |
| active time | `secondsDownloading + secondsSeeding` | duration |
| seeding time | `secondsSeeding` | duration |
| started | `startDate` | unix seconds; blank when `<= 0` |
| group | `group` | bandwidth group; blank when not a string (RPC 16 answers the integer `0`) |
| wasted | `corruptEver` | bytes |
| bandwidth priority | `bandwidthPriority` | -1 Low, 0 Normal, 1 High |
| private | `isPrivate` | Yes/No |
| stalled | `isStalled` | Yes/No |
| files | `files` array length | integer; blank until the visible-rows request answers |
| remaining | `leftUntilDone` | bytes |

Date columns show a short absolute local timestamp (`14 Oct 2026 16:30`); duration columns show a compact relative phrase (`2 hours`, `5 minutes`); blank when missing.

**Speed display**: `bytes` uses binary prefixes of the byte/s value (`B/s`, `KB/s`, `MB/s`); `bits` multiplies bytes by 8 and uses decimal prefixes (`b/s`, `kb/s`, `Mb/s`). Zero is `0 B/s` / `0 b/s`. Negative or non-finite is blank. The table's download speed is blank when the torrent is neither downloading nor verifying; footer totals still sum raw byte rates of the filtered rows, including zeros.

**Footer totals** are over the filtered rows: sum of download speed, upload speed, downloaded bytes, uploaded bytes.

## 6. Actions

All actions POST `torrent-*` or `queue-*`. `ids` is the list of info-hash strings. An empty `ids` means every torrent (pause all / resume all).

| UI action | Method | Arguments |
| --- | --- | --- |
| Start | `torrent-start` | `ids` |
| Pause (stop) | `torrent-stop` | `ids` |
| Verify | `torrent-verify` | `ids` |
| Pause all | `torrent-stop` | `ids` omitted or null |
| Resume all | `torrent-start` | `ids` omitted or null |
| Queue up | `queue-move-up` | `ids` |
| Queue down | `queue-move-down` | `ids` |
| Remove torrent | `torrent-remove` | `ids`; do **not** set `delete-local-data` |
| Remove torrent and data | `torrent-remove` | `ids`, `"delete-local-data": true` |
| Set location | `torrent-set-location` | `ids`, `location`, `"move": true` |
| Set label | `torrent-set` | `ids`, `labels`: `[label]` or `[]` when clearing |
| Set speed limits | `torrent-set` | see below |
| Set ratio | `torrent-set` | `seedRatioMode: 1`, `seedRatioLimit: <number>` |
| File priority | `torrent-set` | see below |

**Speed limits**: the modal is in KB/s, the unit Transmission stores. For a download value `d`: `downloadLimit = d` when `d > 0`, and `downloadLimited = d > 0`. Same for upload. `downloadLimited: false` when the value is 0 clears the limit. A blank field leaves that direction unchanged; apply only the directions the user filled.

**File priorities**:

| id | label | wanted | priority value | RPC |
| --- | --- | --- | --- | --- |
| skip | Skip | false | 0 | `files-unwanted`: indexes |
| low | Low | true | -1 | `files-wanted` **and** `priority-low` |
| normal | Normal | true | 0 | `files-wanted` **and** `priority-normal` |
| high | High | true | 1 | `files-wanted` **and** `priority-high` |

An empty index list is a no-op. Selecting Skip sends unwanted and no priority field.

## 7. Add torrent

`torrent-add`.

- Magnet or URL: `{ "method": "torrent-add", "arguments": { "filename": "<magnet or http url>" } }`
- File: `{ "method": "torrent-add", "arguments": { "metainfo": "<base64 of the .torrent bytes>" } }`

Optional arguments, included only when set:

| Upload option | RPC argument |
| --- | --- |
| save location | `download-dir` |
| label | `labels: [label]` |
| start torrent off | `paused: true` |
| start torrent on | `paused: false` |
| file selection | `files-unwanted`: indexes the user unchecked |

- A duplicate is either a `torrent-duplicate` object in the reply (Transmission 4 reports it with `"result": "success"`) or a `duplicate` / `torrent-duplicate` result. It is never a follow-up: tell the user, naming the torrent the object carries, that it is already in Transmission, and do not style the notice as an error.
- When a `filename` URL add fails with `gotMetadataFromURL: ...`, the daemon could not fetch the URL. Download the URL in the application and retry with `metainfo` (base64 of the bytes) plus the same options. If the downloaded body is not a bencoded torrent, show a message that the link is a web page and that the page's magnet or `.torrent` link should be used, and send nothing further. Only this fetch failure retries; a success or a duplicate never does.
- Any other non-`success` result is surfaced as an error containing the daemon's own `result` string.
- If any of peer limit, sequential download, download speed, or upload speed are set, send a follow-up `torrent-set` on the numeric id from `arguments["torrent-added"].id` (also accept `torrent_added`): `peer-limit`; `sequentialDownload` **and** `sequential_download` (both, daemons differ by version); `downloadLimit` + `downloadLimited: true`; `uploadLimit` + `uploadLimited: true`.
- If the follow-up is needed and the id is missing, error with "Transmission did not return the added torrent id".
- When `auto_remove_torrents` is on, delete the local `.torrent` file after a **successful** file upload. Never delete a magnet. Never delete after a failure.

## 8. Details panel RPC

Call these only for the open torrent.

### Info tab

`torrent-get` with the slim fields **plus**:

```text
comment, creator, dateCreated, desiredAvailable, editDate, etaIdle, files,
haveUnchecked, haveValid, honorsSessionLimits, isFinished,
magnetLink, manualAnnounceTime, maxConnectedPeers, metadataPercentComplete,
peer-limit, peersFrom, percentComplete, pieceCount, pieceSize,
primary-mime-type, seedIdleLimit, seedIdleMode, sizeWhenDone,
torrentFile, webseeds, webseedsSendingToUs, availability
```

`files` is requested only so the Content section can derive the real file count, which is the length of that array (a recorded divergence from FR-090; see docs/DECISIONS.md). Still omit `fileStats`, `peers`, `priorities`, `wanted`. Hide a row when its value is null. Speed limits on this tab: RPC KB/s × 1024, then the speed formatter; `-1` means unlimited and displays blank. Availability percent uses the same piece-array formula as the column.

`peersFrom` keys: `fromCache`, `fromDht`, `fromIncoming`, `fromLpd`, `fromLtep`, `fromPex`, `fromTracker`. Seed idle mode: 0 Global, 1 Torrent, 2 Unlimited.

Sections and rows, in order:

- **Overview** — Name, Hash, Status, Label, Save Path, Total Size, Size When Done, Queue Position, Bandwidth Group, Torrent File.
- **Transfer** — Downloaded, Uploaded, Share Ratio, Ratio Limit, Download Speed, Upload Speed, Download Limit, Upload Limit, ETA, Seeding ETA, Active Time, Downloading Time, Seeding Time, Remaining, Available To Download, Verified Data, Unchecked Data, Wasted, Bandwidth Priority, Honor Session Limits, Seed Idle Limit, Seed Idle Mode.
- **Content** — Piece Size, Pieces, Files, Metadata Complete, Content Complete, Availability, Sequential Download, Private Torrent, Finished, Stalled, Content Type, Magnet Link, Created By, Comment.
- **Swarm** — Connected Peers, Peer Limit, Peers Sending To Us, Peers Getting From Us, Web Seeds, Active Web Seeds, Peers From Tracker, Peers From DHT, Peers From PEX, Peers From LPD, Peers From LTEP, Incoming Peers, Peers From Cache, Error.
- **Dates** — Added On, Completed On, Created On, Started On, Last Activity, Last Edited.

Content's Files row is the length of the `files` array. Bandwidth Group is blank when `group` is not a string (RPC 16 answers the integer `0`).

Magnet link and comment are multiline. Paths stay on one line with ellipsis and a full-string tooltip.

### Files tab

`torrent-get` fields: `files`, `fileStats`, `priorities`, `wanted`. Per file: `index` = array index; `path` = `files[i].name`; `name` = last path segment; `size` = `files[i].length`; `progress` = `fileStats[i].bytesCompleted / size` clamped 0..1, falling back to `files[i].bytesCompleted`; `priority` = `fileStats[i].priority` else `priorities[i]`; `wanted` = `fileStats[i].wanted` else `wanted[i]` else `true`. Build a tree on `/` or `\`; folders roll up size, size-weighted progress, and wanted (checked/unchecked/mixed). Columns: checkbox, Name, Size, Progress, Priority; sortable, default name ascending. The checkbox writes `files-wanted`/`files-unwanted` for that row's indexes; the priority dropdown writes the priority RPC above; Skip sends unwanted and no priority field.

### Peers tab

`torrent-get` field: `peers`. ip=`address`, port=`port`, client=`clientName`, progress=`progress`, download speed=`rateToClient`, upload speed=`rateToPeer`, connection=Incoming if `isIncoming` else Outgoing, flags=`flagStr`. Columns: Country, IP, Port, Client, Progress, Down, Up, Flags. Country stays blank — no local GeoIP database and no network geo service.

### Trackers tab

`torrent-get` field: `trackerStats`. url=`announce` else `host` (drop rows with an empty url), status=`lastAnnounceResult` else `lastScrapeResult`, tier=`tier` (omit when missing or negative), peers=`lastAnnouncePeerCount`, seeds=`seederCount`, leeches=`leecherCount`, downloaded=`downloadCount`, last announce=`lastAnnounceTime` (omit when negative), next announce=`nextAnnounceTime`, message left blank. Columns: URL, Status, Tier, Peers, Seeds, Leeches, Downloaded, Last Announce, Next Announce, Message, Actions.

- **Add**: `torrent-set` with `trackerAdd: [url]`.
- **Edit**: `torrent-get` field `trackers`, find the object whose `announce` equals the current url, read integer `id`, then `torrent-set` with `trackerReplace: [id, newUrl]`.
- **Remove**: same id lookup, `trackerRemove: [id]`.
- If the announce URL is not found: error "Transmission tracker was not found".

## 9. Error mapping

| Condition | Result |
| --- | --- |
| HTTP 401, or daemon `401` result | `ErrorKind::Authentication` |
| HTTP 409 | Never a user error; CSRF retry only |
| TLS hostname mismatch, expired certificate, unknown issuer | `ErrorKind::Tls` + the certificate trust prompt |
| Connect timeout | `ErrorKind::Timeout` |
| DNS/socket failure | `ErrorKind::Unreachable` |
| Malformed URL or path | `ErrorKind::Address` |
| 5xx from the daemon | `ErrorKind::Server` |
| Unparsable or non-`success` result | `ErrorKind::Response` |
| Superseded by a newer connection | `ErrorKind::Cancelled` (no UI surface) |
| Anything else | `ErrorKind::Unknown` |
| Action failure | Toast title "Invalid action", body "The action could not be performed because the server responded with a faulty reply"; the `result` string goes to the log, not the toast, unless it is the duplicate-torrent message |

## 10. Logging

`tracing` to stderr in debug builds. Release builds log warnings and errors to a file in the config dir, rotated at 1 MB, two files. `debug_mode` enables the webview devtools shortcut and info-level logs; it does not change RPC behaviour.

## 11. Tests

Unit-test parsing and mapping without a daemon. Integration tests that need a daemon are optional and gated by `TRANSMISSION_RPC_URL`.
