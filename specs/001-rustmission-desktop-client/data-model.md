# Phase 1 Data Model: rustmission

**Feature**: rustmission — Lightweight Desktop Transmission Client | **Branch**: `001-rustmission-desktop-client` | **Date**: 2026-10-14

This document defines the entities the application persists, the types that cross the worker/UI boundary, and the state transitions the interface depends on. Field names here are the serialized names for persisted entities and the Rust field names for in-memory types. Requirement references (`FR-###`) point back to `spec.md`.

---

## 1. Persisted entities

### 1.1 Settings

The single persisted document at `<config dir>/settings.json`. Every field is optional on load and falls back to its documented default, so a missing key never fails (FR-101). There is deliberately **no credential field** (FR-008).

The authoritative serialized schema — exact key names, nesting, and defaults — is `contracts/settings-schema.md`. Fields below are listed with their serialized path; the interface preferences live under the nested `ui` object.

| Field | Type | Default | Meaning | Rules |
| --- | --- | --- | --- | --- |
| `startup` | `"default" \| "ask" \| "latest"` | `"default"` | What happens at launch | `default` connects to the server flagged `default`; `ask` shows welcome and lists saved servers above the form; `latest` connects to the greatest `last_used_unix_ms` (FR-012) |
| `system_startup` | `"disabled" \| "open" \| "background"` | `"disabled"` | Launch-at-login mode | Control hidden on Linux (FR-124) |
| `refresh_rate_ms` | `1000 \| 2000 \| 4000` | `2000` | List poll interval in ms | Any other value is coerced to the nearest allowed value (FR-020) |
| `close_to_tray` | `bool` | `true` | Window close hides instead of quitting | `false` means close quits (FR-122) |
| `debug_mode` | `bool` | `false` | Devtools shortcut and info-level logs | Must not change RPC behaviour (FR-120) |
| `auto_remove_torrents` | `bool` | `false` | Delete the local `.torrent` after a successful file upload | Never deletes a magnet; never deletes after a failure (FR-082) |
| `always_prompt_upload_options` | `bool` | `false` | Always open the add dialog | (FR-078) |
| `confirm_torrent_deletion` | `bool` | `true` | Ask before removing a torrent with its data | Removing the torrent alone never asks (FR-067) |
| `watch_directory` | `String` | `""` | Folder polled for new `.torrent` files | Non-recursive; empty disables; a file is uploaded once its size is stable for 400 ms, using the same rules as a manual add (FR-085, FR-086) |
| `magnet_protocol` | `bool` | `false` | Registered as the OS magnet handler | Control hidden on Linux; the app still accepts a magnet argument (FR-125) |
| `automatic_updates` | `bool` | `true` | Check the release feed at most once a day on launch | The Help menu checks on demand regardless; never downloads or replaces the binary (FR-130) |
| `ui.resize_mode` | `"fixed" \| "overflow" \| "relative"` | `"overflow"` | How column widths react to window resize | (FR-042) |
| `ui.notifications` | `bool` | `true` | OS notification on completion | Only on an observed incomplete→complete transition (FR-039) |
| `ui.display_size` | `"small" \| "normal" \| "large"` | `"normal"` | Root font size 12/13/15 px | (FR-117) |
| `ui.display_compact` | `bool` | `false` | Tighter row padding | (FR-117) |
| `ui.clean_names` | `bool` | `true` | Apply `decodeName` to the displayed name | Never lowercases or otherwise rewrites the name (FR-037) |
| `ui.fixed_header` | `bool` | `false` | Header sticks while the body scrolls | (FR-117) |
| `ui.theme` | `"system" \| "light" \| "dark"` | `"system"` | Root `data-theme` | `system` follows the OS live (FR-115) |
| `ui.sidebar_collapsed` | `bool` | `false` | Icon rail instead of the full sidebar | Labels and trackers stay reachable as flyouts (FR-053) |
| `ui.speed_unit` | `"bytes" \| "bits"` | `"bytes"` | Speed display unit | Bytes use binary prefixes, bits use decimal (FR-035) |
| `ui.details_height_px` | `u32` (px) | `280` | Details panel height | Clamped to the documented bounds (FR-088) |
| `ui.details_tab` | `"info" \| "files" \| "peers" \| "trackers"` | `"info"` | Last open details view | Session-scoped in practice; persisted harmlessly (FR-118) |
| `window` | `WindowBounds` | see 1.4 | Last window geometry | Restored and clamped (FR-112) |
| `servers` | `Vec<ServerProfile>` | `[]` | Saved connection profiles | (FR-007) |
| `certificates` | `Vec<TrustedCertificate>` | `[]` | Trust decisions | (FR-018) |

### 1.2 ServerProfile

One saved Transmission endpoint. Identified by a v4 UUID so a rename never breaks the keychain account or the certificate reference (FR-007, FR-011).

| Field | Type | Default | Rules |
| --- | --- | --- | --- |
| `id` | `String` (UUID v4) | generated | Immutable; keys the keychain entry and per-server settings |
| `name` | `Option<String>` | `None` | Display name; falls back to `host` for the window title and server list (FR-114) |
| `host` | `String` | — | Host or IP; IPv6 is stored unbracketed and bracketed only when the URL is built |
| `protocol` | `"http" \| "https"` | `"http"` | Only these two schemes exist (FR-002) |
| `port` | `u16` | `9091` | — |
| `path` | `String` | `"/transmission/rpc"` | Reset control restores the default (FR-119) |
| `username` | `String` | `""` | Empty is valid for an unauthenticated daemon (FR-003) |
| `tls_security` | `"default" \| "insecure"` | `"default"` | `insecure` disables certificate verification for this server only (FR-016) |
| `certificate_fingerprint` | `Option<String>` | `None` | Selects the PEM loaded as an additional root (FR-018) |
| `default` | `bool` | `false` | At most one server is `true`; toggling one on clears the others (FR-009) |
| `last_used_unix_ms` | `i64` | `0` | Updated on connect; drives `latest` startup (FR-010) |
| `sort_key` | `Option<String>` | `None` | Persisted sort column; `None` means queue position ascending (FR-043) |
| `sort_desc` | `bool` | `true` | Descending when true (FR-043) |
| `columns` | `Vec<Column>` | `[]` | Ordered `{ name, enabled }`; empty means the documented defaults; unknown names are dropped; new columns append as disabled (FR-041) |
| `column_widths` | `HashMap<String, u32>` | `{}` | Column name → pixels (FR-042, FR-043) |
| `saved_locations` | `Vec<SavedLocation>` | `[]` | Offered in add and set-location (FR-070) |
| `default_upload_options_enabled` | `bool` | `false` | Per-server toggle for silent-add options (FR-079) |
| `default_upload_options` | `UploadOptions` | `{ start_torrent: true }` | Prefills the add dialog and is used for silent adds (FR-079) |
| `label_colors` | `HashMap<String, u16>` | `{}` | Label text → hue override (FR-110) |

**Validation**: `host` must be non-empty to connect; `protocol` must be one of the two schemes; `port` must be 1–65535; `path` must start with `/`. A pasted full URL in the host field is decomposed into `protocol`, `host`, and `port` and the three fields lock until the host is edited again (FR-002).

### 1.3 TrustedCertificate

An explicit trust decision for one server (FR-017, FR-018).

| Field | Type | Rules |
| --- | --- | --- |
| `fingerprint_sha256` | `String` | Hex, colon-separated; the file name under `certs/` |
| `subject` | `String` | Shown in the trust modal |
| `issuer` | `String` | Shown in the trust modal |
| `not_before` / `not_after` | `i64` | Validity window shown in the modal |
| `self_signed` | `bool` | Shown in the modal |
| `pem_path` | `String` | `certs/<fingerprint>.pem`, loaded as an additional root for this server |

Removing a server removes its certificate entries and their PEM files (FR-011).

### 1.4 WindowBounds

| Field | Type | Default | Rules |
| --- | --- | --- | --- |
| `x` / `y` | `Option<i32>` | `None` | `None` means let the platform place the window; the serializer writes `0` for `None`, per `contracts/settings-schema.md` §5 |
| `width` / `height` | `u32` | `1100` / `720` | Clamped to the minimum 800×500 (FR-113) |
| `maximized` | `bool` | `false` | — |
| `fullscreen` | `bool` | `false` | — |

Restore rule: if the saved `x`/`y` is not inside any attached display's work area, the window is centred instead (FR-112). Captured on move/resize with a 400 ms debounce and again on close.

### 1.5 Column

Serialized per `contracts/settings-schema.md` §4 as `{ "name": "<column name>", "enabled": <bool> }`; the Rust field names are `key` and `visible`, and the JSON keys are `name` and `enabled`. There is no serialized `width`; widths live in the sibling `column_widths` map.

| Field | Type | Rules |
| --- | --- | --- |
| `key` | `ColumnKey` | One of the 30 documented column keys in `contracts/ui-contract.md` §4 |
| `visible` | `bool` | Default visibility comes from the documented column table |

### 1.6 SavedLocation

| Field | Type | Rules |
| --- | --- | --- |
| `path` | `String` | Absolute path |
| `icon` | `String` | One of the small built-in icon keys |

### 1.7 UploadOptions

Reused by `auto_upload_options`, `watch_folder_upload_options`, and the add dialog (FR-076, FR-079).

| Field | Type | Default | RPC effect |
| --- | --- | --- | --- |
| `location` | `Option<String>` | `None` | `download-dir` on add |
| `label` | `Option<String>` | `None` | `labels: [label]` on add |
| `start_torrent` | `bool` | `true` | `paused: false` when true, `paused: true` when false |
| `sequential` | `bool` | `false` | Follow-up `torrent-set` with both `sequentialDownload` and `sequential_download` |
| `download_limit_kbps` | `Option<u32>` | `None` | Follow-up `downloadLimit` + `downloadLimited: true` |
| `upload_limit_kbps` | `Option<u32>` | `None` | Follow-up `uploadLimit` + `uploadLimited: true` |
| `peer_limit` | `Option<u32>` | `None` | Follow-up `peer-limit` |
| `unwanted_indexes` | `Vec<usize>` | `[]` | `files-unwanted` on add |

The rename-on-add, skip-hash-check, and first/last-piece priority options are **absent from this struct by design** — they cannot be sent because they do not exist (FR-141).

---

## 2. Worker/UI boundary types

### 2.1 TorrentId

`String` holding the Transmission `hashString` (info hash). It is the only identifier the UI uses for selection, filtering, actions, and details. The numeric `id` is used **only** inside `src/transmission/` when an RPC reply returns it (`torrent-add`) (FR-063).

### 2.2 TorrentRow

The compact per-torrent record the worker emits and the UI renders. One row is built from the 41 slim list fields; it holds no arrays and no raw RPC values (FR-024, FR-033).

| Field | Type | Source | Notes |
| --- | --- | --- | --- |
| `id` | `TorrentId` | `hashString` | Identity |
| `name` | `String` | `name` | Raw daemon name |
| `display_name` | `String` | derived | `decodeName` applied when `clean_names` is on (FR-037) |
| `status` | `TorrentStatus` | `status` | 0–6 enum |
| `error` | `u8` | `error` | 0 ok, 1 tracker warning, 2 tracker error, 3 local error |
| `error_string` | `String` | `errorString` | Shown in the details Error row |
| `status_text` | `StatusText` | derived | The documented precedence table, including Queued to Verify before Queued (FR-030) |
| `percent_done` | `f64` | `percentDone`, or `recheckProgress` while verifying | 0..1; complete means `>= 0.999` (FR-031) |
| `total_size` | `u64` | `totalSize` | bytes |
| `downloaded_ever` / `uploaded_ever` | `u64` | `downloadedEver` / `uploadedEver` | bytes |
| `left_until_done` | `u64` | `leftUntilDone` | bytes |
| `corrupt_ever` | `u64` | `corruptEver` | Wasted bytes |
| `upload_ratio` | `f64` | `uploadRatio` | Already a ratio, not per-mille; blank when negative (FR-036) |
| `rate_download` / `rate_upload` | `u64` | `rateDownload` / `rateUpload` | bytes/s; download rate is blank in the table when not downloading or verifying (FR-035) |
| `download_limit` / `upload_limit` | `Option<u64>` | `downloadLimit`/`downloadLimited`, `uploadLimit`/`uploadLimited` | Stored as bytes/s after `* 1024`; `None` when not limited or zero (FR-034) |
| `seed_ratio_limit` | `Option<f64>` | `seedRatioLimit` when `seedRatioMode > 0` | `None` otherwise |
| `eta` | `Option<u64>` | `eta` | `None` when missing, `< 1`, or `> 30 days` (FR-036) |
| `labels` | `Vec<String>` | `labels` | The first label is the row's label; the full set feeds the sidebar (FR-050) |
| `peers_connected` | `u32` | `peersConnected` | — |
| `peers_sending_to_us` | `u32` | `peersSendingToUs` | Rendered as "N of M" with `peers_connected` |
| `peers_getting_from_us` | `u32` | `peersGettingFromUs` | Rendered as seeds "N of M" |
| `queue_position` | `i64` | `queuePosition` | Blank when negative |
| `added_date` / `done_date` / `start_date` / `activity_date` | `i64` | `addedDate`, `doneDate`, `startDate`, `activityDate` | unix seconds; `done_date` and `start_date` blank when `<= 0` |
| `seconds_downloading` / `seconds_seeding` | `u64` | same names | Active time is their sum |
| `download_dir` | `String` | `downloadDir` | Save path |
| `trackers` | `Vec<TrackerSummary>` | `trackers` | Only `announce` and `sitename` are kept; the rest is dropped (FR-024) |
| `file_count` | `u32` | `file-count` | Note the hyphenated RPC key |
| `group` | `String` | `group` | Bandwidth group |
| `bandwidth_priority` | `i8` | `bandwidthPriority` | -1 Low, 0 Normal, 1 High |
| `is_private` | `bool` | `isPrivate` | Yes/No |
| `is_stalled` | `bool` | `isStalled` | Yes/No |
| `availability_percent` | `Option<f64>` | `availability` | Cached until the next full reconcile; only requested for visible rows when the column is enabled (FR-026) |

**Derived predicates** (used by filters and the sidebar, FR-032):

| Predicate | Definition |
| --- | --- |
| `is_complete` | `percent_done >= 0.999` |
| `is_verifying` | `status == 2` |
| `is_failed` | `error != 0` |
| bucket `downloading` | `status == 4` or `is_verifying` |
| bucket `finished` | `is_complete` |
| bucket `seeding` | `status == 6` |
| bucket `stopped` | `status == 0` and not `is_complete` |
| bucket `error` | `is_failed` (independent of `status_text`, so a row can appear in two buckets) |

### 2.3 ListSnapshot

The only list-shaped value that crosses from the worker to the UI (FR-021, FR-022, FR-027).

| Field | Type | Meaning |
| --- | --- | --- |
| `generation` | `u64` | Connection generation the response was issued under; a mismatch is dropped (FR-014) |
| `full` | `bool` | `true` replaces the map and applies `removed`; `false` merges the recent rows |
| `rows` | `Vec<TorrentRow>` | Compact rows |
| `removed` | `Vec<TorrentId>` | Present only on a full reconcile; absent ids are dropped |
| `free_disk_space` | `Option<u64>` | From the parallel `session-get`; shown in the footer when present (FR-038) |
| `version` | `String` | Daemon version; empty only before the first successful connect |

### 2.4 DetailsPayload

One enum covering the four details views. Each variant carries only what its view renders (FR-090).

| Variant | Carries | Never carries |
| --- | --- | --- |
| `Info(InfoDetails)` | The documented Info rows: overview, transfer, content, swarm, dates | `files`, `fileStats`, `peers`, `priorities`, `wanted` |
| `Files(Vec<TorrentFileEntry>)` | File tree entries with size, progress, priority, wanted | Peer or tracker data |
| `Peers(Vec<Peer>)` | Swarm participants | File or tracker data |
| `Trackers(Vec<Tracker>)` | Announce rows | File or peer data |

### 2.5 TorrentFileEntry

| Field | Type | Source | Rules |
| --- | --- | --- | --- |
| `index` | `usize` | array index | Used verbatim in `files-wanted` / `files-unwanted` / priority arrays (FR-093) |
| `path` | `String` | `files[i].name` | Split on `/` or `\` to build the tree |
| `name` | `String` | derived | Last path segment |
| `size` | `u64` | `files[i].length` | bytes |
| `progress` | `f64` | `fileStats[i].bytesCompleted / size`, else `files[i].bytesCompleted` | Clamped 0..1 |
| `priority` | `FilePriority` | `fileStats[i].priority`, else `priorities[i]` | Skip / Low / Normal / High |
| `wanted` | `bool` | `fileStats[i].wanted`, else `wanted[i]`, else `true` | — |

Folder rows roll up size (sum), progress (size-weighted), and wanted state (checked / unchecked / mixed) (FR-092).

### 2.6 Peer

| Field | Type | Source |
| --- | --- | --- |
| `address` | `String` | `address` |
| `port` | `u16` | `port` |
| `client` | `String` | `clientName` |
| `progress` | `f64` | `progress` (0..1) |
| `rate_to_client` | `u64` | `rateToClient` bytes/s |
| `rate_to_peer` | `u64` | `rateToPeer` bytes/s |
| `incoming` | `bool` | `isIncoming` → connection column reads Incoming/Outgoing |
| `flags` | `String` | `flagStr` |
| `country` | `Option<String>` | Always `None` — no GeoIP and no network geo service (FR-094) |

### 2.7 Tracker

| Field | Type | Source | Rules |
| --- | --- | --- | --- |
| `id` | `Option<i64>` | `trackers[].id` | Required to edit or remove; resolved by matching `announce` (FR-096) |
| `url` | `String` | `announce`, else `host` | Rows with an empty URL are dropped |
| `status` | `String` | `lastAnnounceResult`, else `lastScrapeResult` | — |
| `tier` | `Option<i64>` | `tier` | Omitted when missing or negative |
| `peers` | `Option<i64>` | `lastAnnouncePeerCount` | — |
| `seeds` / `leeches` | `Option<i64>` | `seederCount` / `leecherCount` | — |
| `downloaded` | `Option<i64>` | `downloadCount` | — |
| `last_announce` | `Option<i64>` | `lastAnnounceTime` | Omitted when negative |
| `next_announce` | `Option<i64>` | `nextAnnounceTime` | — |
| `message` | `Option<String>` | — | Always blank; the reference mapper does not use it |

### 2.8 Worker protocol

`Command` (UI → worker) and `Event` (worker → UI) are enumerated in `contracts/worker-protocol.md`. Their data payloads are exactly the types in this section: a `Command` carries `TorrentId` values, an `Event` carries a `ListSnapshot`, a `DetailsPayload`, a `ConnectionState` change, or a `Notice`.

---

## 3. Interface state

### 3.1 ConnectionState

| Variant | Meaning | UI effect |
| --- | --- | --- |
| `Disconnected` | No active server | Welcome screen; action menus disabled and "No actions available" (FR-057) |
| `Connecting { server_id }` | Attempt in flight | Progress state on the welcome screen or a reconnect indicator |
| `Connected { server_id, version, free_disk_space }` | Polling | Torrent page; footer shows `Transmission <version>` (FR-006) |
| `Lost { server_id, since }` | Polls failing | Last known rows retained, "Connection lost" banner, retry on the same interval (FR-028) |

**Transitions**

```text
Disconnected --connect--> Connecting
Connecting --success--> Connected        (bumps generation)
Connecting --failure--> Disconnected     (surfaces ErrorKind message)
Connected  --poll failure--> Lost
Lost       --poll success--> Connected
Connected/Lost --switch or remove server--> Disconnected  (generation bumped; stale responses dropped)
```

Any transition to a different server bumps the generation, and every response carrying a stale generation is discarded before it reaches state (FR-014).

### 3.2 ErrorKind

Fixed set with fixed user-facing sentences (FR-019). Each variant maps to exactly one sentence; no other wording is used.

| Variant | Sentence |
| --- | --- |
| `Authentication` | Incorrect username or password. |
| `Timeout` | Connection timed out. |
| `Unreachable` | Client is unreachable. |
| `Address` | Check the client address and path. |
| `Tls` | Secure connection failed. |
| `Server` | Client is unavailable. |
| `Response` | Client returned an invalid response. |
| `Cancelled` | Connection cancelled. |
| `Unknown` | Could not connect to client. |

HTTP 401 and a daemon `401` result map to `Authentication`. HTTP 409 is never a user-visible error — it is only the session handshake (FR-004). TLS hostname mismatch, expired certificate, and unknown issuer map to `Tls` and additionally offer the certificate trust modal (FR-017).

### 3.3 Filters

| Field | Type | Rules |
| --- | --- | --- |
| `status` | `Bucket` | `all \| downloading \| finished \| seeding \| stopped \| error`; changing it clears the torrent selection (FR-052) |
| `label` | `Option<LabelFilter>` | `None` = no label filter; `Some(NoLabel)` matches an empty label; `Some(Named(s))` matches a torrent whose label set contains `s` (FR-050, FR-051) |
| `tracker` | `Option<String>` | Matches when any `announce` URL on the torrent contains the selected host |
| `search` | `String` | Fuzzy name match ∪ case-insensitive info-hash substring, 150 ms debounce (FR-048) |

Filtering happens in Rust over `TorrentRow` values inside a memo, never in the rendered document (FR-047). Footer totals are computed over the filtered set (FR-038), while actions apply to the full selection even when a filter hides some of it (FR-049).

### 3.4 Sort

| Field | Type | Rules |
| --- | --- | --- |
| `key` | `ColumnKey` | Default is queue position ascending when the user has not chosen (FR-044) |
| `direction` | `"asc" \| "desc"` | Toggled by repeat header clicks |

Persisted per server (`sort_key`, `sort_desc`).

### 3.5 DetailsState

| Field | Type | Rules |
| --- | --- | --- |
| `open` | `bool` | Opening starts the 2 s details loop; closing cancels it (FR-089) |
| `torrent_id` | `Option<TorrentId>` | `None` renders "Select a torrent to view its details." (FR-098) |
| `view` | `"info" \| "files" \| "peers" \| "trackers"` | Remembered for the session (FR-118) |
| `height` | `u32` | Clamped; persisted as `ui.details_height_px` (FR-088) |
| `loading` | `bool` | Shows the first-load indicator for Files, Peers, and Trackers (FR-097) |
| `error` | `Option<String>` | Inline error with the daemon's message (FR-097) |

### 3.6 Selection

`selected: Vec<TorrentId>` with `anchor: Option<TorrentId>` for shift-range. Rules: click replaces, modifier-click toggles, shift-click selects the inclusive range between the anchor and the clicked row, select-all selects the filtered set, arrow keys move or extend while scrolling the target into view (FR-045). Selection survives a refresh for ids still present and is pruned when ids disappear (FR-046).

### 3.7 Notice

| Field | Type | Rules |
| --- | --- | --- |
| `id` | `u64` | Stack key |
| `kind` | `"error" \| "success" \| "warning"` | Determines styling |
| `title` | `String` | e.g. "Invalid action" |
| `body` | `String` | e.g. "The action could not be performed because the server responded with a faulty reply" |

Notices stack, dismiss on click, and auto-dismiss after 6 seconds (FR-058). Raw daemon `result` strings go to the log, not the notice, except the duplicate-torrent message (FR-072).

---

## 4. Add-flow entities

### 4.1 TorrentSource

| Variant | Fields | Rules |
| --- | --- | --- |
| `Magnet(String)` | raw URI | Parsed for `xt` (hex or base32 info hash), `dn`, and repeated `tr`; sent as `filename` (FR-074, FR-075) |
| `Url(String)` | http/https URL | Sent as `filename`; rejected unless the scheme is http or https. When the daemon reports it cannot fetch the URL, the application downloads it and retries with the bytes as base64 `metainfo` (FR-079) |
| `File { path, metainfo }` | local path + parsed view + bytes | Sent as base64 `metainfo`; the local path is what `auto_remove_torrents` may delete (FR-082) |

`TorrentSource::parse_clipboard(text)` accepts only `magnet:`, `http:`, or `https:` prefixes; anything else produces a warning notice and no RPC (FR-083).

### 4.2 MetainfoView

What the add dialog shows before uploading: `display_name`, `info_hash`, `total_size`, `announce_urls`, and a `Vec<TorrentFileEntry>`-shaped file list with sizes (FR-075, FR-076). No other torrent metadata is retained.

### 4.3 AddOutcome

| Variant | Meaning | UI |
| --- | --- | --- |
| `Added { numeric_id }` | Daemon accepted | Follow-up `torrent-set` when options require it (FR-081) |
| `Duplicate { name, hash_string }` | Daemon already holds the torrent (a `torrent-duplicate` object, or a `duplicate` / `torrent-duplicate` result) | A warning naming the torrent: "«name» is already in Transmission"; no follow-up (FR-080) |
| `MissingId` | Options required a follow-up but no id came back | "Transmission did not return the added torrent id" (FR-081) |
| `NotATorrent` | A URL the daemon could not fetch downloaded a web page rather than a `.torrent` | A warning telling the user to use the page's magnet or `.torrent` link; nothing is retried (FR-079) |
| `Failed { kind, message }` | Transport or result failure; `message` is the daemon's own result string when it refused the add | The daemon's words as an error, or the documented sentence for a transport failure; the local file is not deleted (FR-082) |

---

## 5. Cross-entity rules

1. **Identity**: `TorrentId` (info hash) is the only torrent identifier outside the RPC layer; `ServerProfile::id` (UUID) is the only server identifier and is what the keychain account and certificate records key on (FR-063, FR-007).
2. **No credentials in persistence**: no entity in section 1 has a password field; the keychain is addressed only through `server:<id>` (FR-008).
3. **No heavyweight arrays in list types**: `TorrentRow` and `ListSnapshot` contain no file, peer, piece, or availability arrays; `availability_percent` is a single cached scalar (FR-024, FR-026).
4. **Defaults merge**: every persisted entity loads through `serde(default)`, and unknown keys are ignored rather than rejected (FR-101).
5. **Cascade on server removal**: deleting a `ServerProfile` deletes its keychain entry, its `TrustedCertificate` records, and their PEM files (FR-011).
6. **Single default**: at most one `ServerProfile` may have `is_default` (FR-009).
7. **Generation guard**: no `ListSnapshot` or `DetailsPayload` is applied unless its `generation` equals the current connection generation (FR-014).