# Transmission RPC

Protocol reference: [Transmission RPC specification](https://github.com/transmission/transmission/blob/main/docs/rpc-spec.md) (`transmission/transmission` `docs/rpc-spec.md` on `main`). Read it before implementing a method. It defines the request envelope, the `X-Transmission-Session-Id` handshake, `409` retry, `result`, method names, argument types, and field units.

This file is the rustmission subset of that spec. It lists the methods and fields the app calls, and the UI mapping taken from Electorrent’s `TransmissionRuntime`. When this file and the RPC specification disagree about a call this file does define, this file wins. When this file is silent, the RPC specification wins.

POST JSON to the server URL. Default URL is `http://host:9091/transmission/rpc`.

## HTTP

- Method: `POST`
- Content-Type: `application/json`
- Auth: HTTP Basic, username and password from the server config. Empty username and password are allowed when the daemon has no auth.
- Header `X-Transmission-Session-Id`: send the last seen value.
- On HTTP 409, read `X-Transmission-Session-Id` from the response, store it, and retry the same body once.
- Login timeout: 10 seconds. Other requests: 30 seconds.
- TLS: verify the certificate unless this server’s `tls_security` is `insecure`. When the user has trusted a certificate for this server, use that PEM as an additional root for this client only.
- A successful RPC has `"result": "success"`. Any other `result` string is an error. Surface it.

Build the URL the way Electorrent’s `serverUrl` does:

- Protocol `http` or `https` only.
- If the host contains `:` and is not already bracketed, wrap it in `[]` (IPv6).
- Join `path` with any extra endpoint, stripping duplicate slashes.
- If the user pastes `https://host:9091/transmission/rpc` into the host field, split it into host, protocol, and port. Supported schemes are `http` and `https`.

## Connect

Request:

```json
{ "method": "session-get" }
```

Read `arguments.version`. If it is missing or blank, fail with `response` and “Transmission did not return its version”. Show that string in the status bar as `Transmission <version>`.

Enabled capabilities (hard-coded, all true for every successful connect):

- magnet links
- labels
- upload-time file selection
- file priorities: Skip, Low, Normal, High
- set location
- torrent details, peers, trackers, tracker add/edit/remove
- tracker sidebar filter
- per-torrent speed limits
- per-torrent ratio limit
- free disk space (`arguments["download-dir-free-space"]` from `session-get`)

Leave these off. Electorrent’s Transmission client does not enable them, and the upload form must hide them:

- alternative speed toggle
- rename torrent on add
- skip hash check
- first and last piece priority

## Slim list fields

Send these `fields` for list polls and for `recently-active`:

```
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

`trackers` on the list is only for sidebar host filters and the Tracker column. Ask for the field; keep `announce` and `sitename` from each tracker and drop the rest.

Do not request on the list poll: `files`, `fileStats`, `peers`, `pieces`, `availability`, `priorities`, `wanted`, `trackerStats`, `magnetLink`, `comment`, `webseeds`.

There is deliberately no `file-count`: Transmission has no such field, and it silently zero-fills an unknown name, so the count is derived from a real `files` array instead (see below).

Free space comes from a parallel `session-get`. Read `download-dir-free-space`. Display it in the footer when the number is present. Bytes, binary prefixes.

### Availability column

`availability` is an array with one entry per piece. Request it only when the Availability column is enabled, and only for the visible page of rows (the virtual window), not for every torrent. Cache the computed percent on the row until the next full reconcile. Percent = count of entries whose numeric value is not 0, divided by the array length. Empty or missing array displays blank.

### Files column

The file count is the length of the torrent's `files` array. Request `files` only when the Files column is enabled, and only for the visible page of rows (the virtual window), not for every torrent; it is the same lazy, once-per-reconcile shape as `availability`. Cache the count on the row until the next full reconcile. Until the count is known, the cell renders blank rather than `0`, and sorting treats it as blank. The Content section of the Info view asks for `files` too, for the same reason.

## Row mapping

Transmission status integers:

| Value | Name |
| --- | --- |
| 0 | stopped |
| 1 | check wait |
| 2 | check (verifying) |
| 3 | download wait |
| 4 | download |
| 5 | seed wait |
| 6 | seed |

`error`: 0 ok, 1 tracker warning, 2 tracker error, 3 local error. Any non-zero value means the error filter matches.

Derived flags, evaluated in this order for `status_text`:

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

“Queued to Verify” wins over “Queued” because it is checked first. Verifying uses `recheckProgress` (0..1) as the displayed percent instead of `percentDone`.

Complete means `percentDone == 1` (Electorrent stores `percentDone * 1000` and treats 1000 as complete). Compare in floating point with a small epsilon: `percent_done >= 0.999`.

Sidebar buckets:

| Filter id | Label | Matches |
| --- | --- | --- |
| all | All | every torrent |
| downloading | Downloading | status download, or verifying |
| finished | Finished | completed predicate above |
| seeding | Seeding | status seed |
| stopped | Stopped | status stopped and not complete |
| error | Failed | error != 0 |

A torrent can appear in both Failed and another bucket when Transmission reports both. Electorrent’s status text prefers verifying / queued / seeding / downloading before error, but the Failed filter uses `error != 0` regardless of status text. Match that split.

Field conversions:

| UI field | RPC | Conversion |
| --- | --- | --- |
| id, hash | `hashString` | string |
| name | `name` | string |
| display name | `name` | if clean names is on: replace `.` and `_` with spaces, then move a trailing `[...]` group to the front (`[group] rest` becomes `rest [group]`), then trim. This is Electorrent’s `decodeName`. Do not apply the separate lowercasing release-tag scrubber; Electorrent’s table uses `decodedName` when clean names is on |
| size | `totalSize` | bytes |
| percent | `percentDone` | 0..1. While verifying, use `recheckProgress` |
| downloaded | `downloadedEver` | bytes |
| uploaded | `uploadedEver` | bytes |
| ratio | `uploadRatio` | already a ratio (1.5 means 1.50), not per-mille. Display two decimals when `>= 0` |
| ratio limit | `seedRatioLimit` when `seedRatioMode > 0` | otherwise blank |
| upload speed | `rateUpload` | bytes per second |
| download speed | `rateDownload` | bytes per second |
| upload limit | `uploadLimit` when `uploadLimited` | RPC unit is KB/s. Store and display as bytes/s (`* 1024`). 0 or not limited displays as blank / unlimited |
| download limit | `downloadLimit` when `downloadLimited` | same KB/s to bytes/s rule |
| eta | `eta` | seconds. Blank when missing, `< 1`, or `> 30 days` |
| label | `labels[0]` | string. Sidebar lists the unique set of all labels on all torrents, including labels beyond the first |
| peers | `peersSendingToUs` of `peersConnected` | “N of M” when both are integers |
| seeds | `peersGettingFromUs` of `peersConnected` | same shape. Electorrent maps seeds this way for Transmission |
| queue | `queuePosition` | integer, blank when negative |
| added | `addedDate` | unix seconds to local date-time |
| completed | `doneDate` | unix seconds; blank when missing or `<= 0` |
| save path | `downloadDir` | string |
| trackers | each `trackers[].announce` | list of announce URLs |
| tracker column | `trackers[0].sitename` or else the first announce URL | string |
| activity | `activityDate` | unix seconds to ms; blank when `<= 0` |
| active time | `secondsDownloading + secondsSeeding` | format as a duration |
| seeding time | `secondsSeeding` | duration |
| started | `startDate` | unix seconds; blank when `<= 0` |
| group | `group` | bandwidth group |
| wasted | `corruptEver` | bytes |
| bandwidth priority | `bandwidthPriority` | -1 Low, 0 Normal, 1 High |
| private | `isPrivate` | Yes / No |
| stalled | `isStalled` | Yes / No |
| files | `files` array length | integer; blank until the visible-rows request answers |
| remaining | `leftUntilDone` | bytes |

Date columns show a short absolute local timestamp (same idea as Electorrent’s `<span time>`), for example `14 Oct 2026 16:30`. Duration columns show a compact relative phrase (`2 hours`, `5 minutes`). Blank when the value is missing.

Speed display:

- `bytes`: binary prefixes of the byte/s value, `B/s`, `KB/s`, `MB/s`, …
- `bits`: multiply bytes by 8, decimal prefixes, `b/s`, `kb/s`, `Mb/s`, …
- Zero is `0 B/s` or `0 b/s`. Negative or non-finite is blank.
- Download speed in the table is blank when the torrent is not downloading and not verifying. Footer totals still sum raw byte rates of the filtered rows, including zeros.

Footer totals are over the **filtered** rows, matching Electorrent’s `refreshTorrents`: sum of download speed, upload speed, downloaded bytes, uploaded bytes.

## Actions

All actions POST `torrent-*` or `queue-*` methods. `ids` is the list of info-hash strings. An empty `ids` means every torrent (pause all / resume all). That matches Electorrent’s `doAction`.

| UI action | Method | Arguments |
| --- | --- | --- |
| Start | `torrent-start` | `ids` |
| Pause (stop) | `torrent-stop` | `ids` |
| Verify | `torrent-verify` | `ids` |
| Pause all | `torrent-stop` | `ids` omitted or null |
| Resume all | `torrent-start` | `ids` omitted or null |
| Queue up | `queue-move-up` | `ids` |
| Queue down | `queue-move-down` | `ids` |
| Remove torrent | `torrent-remove` | `ids`, do not set `delete-local-data` |
| Remove torrent and data | `torrent-remove` | `ids`, `"delete-local-data": true` |
| Set location | `torrent-set-location` | `ids`, `location`, `"move": true` |
| Set label | `torrent-set` | `ids`, `labels`: `[label]` or `[]` when clearing |
| Set speed limits | `torrent-set` | see below |
| Set ratio | `torrent-set` | `seedRatioMode: 1`, `seedRatioLimit: <number>` |
| File priority | `torrent-set` | see below |

Speed limits from the modal are KB/s, the same unit Transmission stores. If the user enters a download value `d`:

- `downloadLimit = d` when `d > 0`
- `downloadLimited = d > 0`

Same for upload. Electorrent sets `downloadLimited` false when the value is 0, which clears the limit. Sending a blank field leaves that direction unchanged. Apply only the directions the user filled.

File priorities:

| id | label | wanted | priority value | RPC |
| --- | --- | --- | --- | --- |
| skip | Skip | false | 0 | `files-unwanted`: indexes |
| low | Low | true | -1 | `files-wanted` and `priority-low` |
| normal | Normal | true | 0 | `files-wanted` and `priority-normal` |
| high | High | true | 1 | `files-wanted` and `priority-high` |

Empty index list is a no-op.

## Add torrent

`torrent-add`.

Magnet or URL:

```json
{ "method": "torrent-add", "arguments": { "filename": "<magnet or http url>" } }
```

File:

```json
{ "method": "torrent-add", "arguments": { "metainfo": "<base64 of the .torrent bytes>" } }
```

Optional arguments included only when set:

| Upload option | RPC argument |
| --- | --- |
| save location | `download-dir` |
| label | `labels: [label]` |
| start torrent off | `paused: true` |
| start torrent on | `paused: false` |
| file selection | `files-unwanted`: indexes the user unchecked |

A duplicate is a `torrent-duplicate` object in the reply arguments (Transmission 4 reports it with `"result": "success"`) or a `duplicate` / `torrent-duplicate` result. Tell the user, naming the torrent the object carries, that it is already in Transmission; the notice is a warning, not an error, and no follow-up is sent.

An HTTP(S) torrent URL is resolved in the application first (bounded redirects, timeout, and size):

- A `3xx` redirect whose `Location` header is a `magnet:?` URI — or a plain-text `magnet:?` body — is sent to the daemon as `filename: "<magnet>"`.
- A bencoded `.torrent` body is sent to the daemon as base64 `metainfo`.
- Any other body (such as an HTML page) shows a message that the link is a web page and to use the page's magnet or `.torrent` link, without calling RPC.
- Only when this machine cannot reach the host or receives HTTP `401` / `403` does the application fall back to offering `filename: "<url>"` to the daemon; if the daemon also refuses with `gotMetadataFromURL: ...`, the application surfaces its own redacted fetch error.

Query strings, fragments, and embedded URL credentials are stripped from fetch error messages so API keys and passkeys never appear in notices. Any other non-`success` RPC result is shown as an error carrying the daemon's own `result` string.

If any of these are set, send a follow-up `torrent-set` on the numeric id from `arguments["torrent-added"].id` (also accept `torrent_added`):

| Upload option | Follow-up fields |
| --- | --- |
| peer limit | `peer-limit` |
| sequential download | `sequentialDownload` and `sequential_download` (send both; daemons differ by version) |
| download speed KB/s | `downloadLimit`, `downloadLimited: true` |
| upload speed KB/s | `uploadLimit`, `uploadLimited: true` |

If the follow-up is needed and the id is missing, error with “Transmission did not return the added torrent id”.

When `auto_remove_torrents` is on, delete the local `.torrent` file after a successful file upload. Never delete a magnet. Never delete the file if the RPC failed.

## Details panel RPC

Call these only for the open torrent.

### Info tab

`torrent-get` with the slim fields plus:

```
comment, creator, dateCreated, desiredAvailable, editDate, etaIdle, files,
haveUnchecked, haveValid, honorsSessionLimits, isFinished,
magnetLink, manualAnnounceTime, maxConnectedPeers, metadataPercentComplete,
peer-limit, peersFrom, percentComplete, pieceCount, pieceSize,
primary-mime-type, seedIdleLimit, seedIdleMode, sizeWhenDone,
torrentFile, webseeds, webseedsSendingToUs, availability
```

`files` is requested only so the Content section can derive the real file count, which is the length of that array. Still omit `fileStats`, `peers`, `priorities`, `wanted` here. Map into the sections below. Hide a row when the value is null. Speed limits on this tab: RPC KB/s times 1024, then the speed formatter. `-1` in Electorrent means unlimited; display blank.

Availability percent: same piece-array formula as the column.

`peersFrom` object keys: `fromCache`, `fromDht`, `fromIncoming`, `fromLpd`, `fromLtep`, `fromPex`, `fromTracker`.

Seed idle mode: 0 Global, 1 Torrent, 2 Unlimited.

Sections and rows, in order:

**Overview** — Name, Hash, Status, Label, Save Path, Total Size, Size When Done, Queue Position, Bandwidth Group, Torrent File.

**Transfer** — Downloaded, Uploaded, Share Ratio, Ratio Limit, Download Speed, Upload Speed, Download Limit, Upload Limit, ETA, Seeding ETA, Active Time, Downloading Time, Seeding Time, Remaining, Available To Download, Verified Data, Unchecked Data, Wasted, Bandwidth Priority, Honor Session Limits, Seed Idle Limit, Seed Idle Mode.

**Content** — Piece Size, Pieces, Files, Metadata Complete, Content Complete, Availability, Sequential Download, Private Torrent, Finished, Stalled, Content Type, Magnet Link, Created By, Comment.

**Swarm** — Connected Peers, Peer Limit, Peers Sending To Us, Peers Getting From Us, Web Seeds, Active Web Seeds, Peers From Tracker, Peers From DHT, Peers From PEX, Peers From LPD, Peers From LTEP, Incoming Peers, Peers From Cache, Error.

**Dates** — Added On, Completed On, Created On, Started On, Last Activity, Last Edited. Format unix seconds as local date-time.

Content’s Files row is the length of the `files` array. Bandwidth Group is blank when `group` is not a string (RPC 16 answers the integer `0`), and the Group column is blank for the same reply.

Magnet link and comment are multiline. Paths stay on one line with ellipsis and a tooltip of the full string.

### Files tab

`torrent-get` fields: `files`, `fileStats`, `priorities`, `wanted`.

Each file:

- `index` — array index
- `path` — `files[i].name`
- `name` — last path segment
- `size` — `files[i].length`
- `progress` — `fileStats[i].bytesCompleted / size`, clamped 0..1. Fall back to `files[i].bytesCompleted`
- `priority` — `fileStats[i].priority`, else `priorities[i]`
- `wanted` — `fileStats[i].wanted`, else `wanted[i]`, else true

Build a tree on `/` or `\`. Folders roll up size, progress (size-weighted), and wanted (checked / unchecked / mixed).

Columns: checkbox, Name, Size, Progress, Priority. Sortable. Default sort name ascending.

Checkbox writes `files-wanted` or `files-unwanted` for the file indexes in that row. Priority dropdown writes the priority RPC from the table above. Selecting Skip sets unwanted and does not send a priority field.

### Peers tab

`torrent-get` fields: `peers`.

| UI | RPC |
| --- | --- |
| ip | `address` |
| port | `port` |
| client | `clientName` |
| progress | `progress` (0..1) |
| download speed | `rateToClient` bytes/s |
| upload speed | `rateToPeer` bytes/s |
| connection | `Incoming` if `isIncoming`, else `Outgoing` |
| flags | `flagStr` |

Columns: Country, IP, Port, Client, Progress, Down, Up, Flags. Electorrent also shows a country from GeoIP. Transmission’s peer objects in this client do not include a country code. Leave Country blank unless you add a local GeoIP database. Do not call a network geo service.

### Trackers tab

`torrent-get` fields: `trackerStats`.

| UI | RPC | Notes |
| --- | --- | --- |
| url | `announce`, else `host` | drop rows with an empty url |
| status | `lastAnnounceResult`, else `lastScrapeResult` | |
| tier | `tier` | omit when missing or negative |
| peers | `lastAnnouncePeerCount` | |
| seeds | `seederCount` | |
| leeches | `leecherCount` | |
| downloaded | `downloadCount` | |
| last announce | `lastAnnounceTime` | unix seconds, omit when negative |
| next announce | `nextAnnounceTime` | |
| message | unused by Electorrent’s mapper | leave blank |

Columns: URL, Status, Tier, Peers, Seeds, Leeches, Downloaded, Last Announce, Next Announce, Message, Actions.

Add: `torrent-set` with `trackerAdd: [url]`.

Edit: `torrent-get` field `trackers`, find the object whose `announce` equals the current url, read integer `id`, then `torrent-set` with `trackerReplace: [id, newUrl]`.

Remove: same id lookup, `trackerRemove: [id]`.

If the announce URL is not found, error “Transmission tracker was not found”.

## Session snapshot shape the worker emits

The UI never sees raw RPC. The worker emits:

```rust
struct ListSnapshot {
    generation: u64,
    full: bool,                 // true = replace the map; false = merge recently-active
    rows: Vec<TorrentRow>,
    removed: Vec<TorrentId>,    // only on full reconcile
    free_disk_space: Option<u64>,
    version: String,
}
```
