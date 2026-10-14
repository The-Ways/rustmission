# Contract: Worker Protocol (UI ↔ TransmissionWorker)

**Feature**: rustmission — Lightweight Desktop Transmission Client | **Date**: 2026-10-14

The worker is the only owner of the HTTP client, the CSRF session id, and the in-flight connection generation (constitution principle IV). The UI never names `reqwest` and never sees a raw RPC document (principle II). This contract is the whole surface between them.

## 1. Topology

```text
Dioxus UI  --Command (mpsc, unbounded)-->  TransmissionWorker (one tokio task)
Dioxus UI  <--Event (mpsc, bounded)------  TransmissionWorker
```

- The worker task is started once from `src/main.rs` and lives for the process lifetime.
- `Command` values are fire-and-forget: the UI never blocks on the worker.
- The UI reads `Event` values from a `use_resource` that loops on the receiver and writes into `AppState` signals.
- A single `generation: u64` is owned by the worker and incremented on every connect, disconnect, and server switch.

## 2. Command

```rust
pub enum Command {
    /// Connect (or reconnect) to a server. The password is passed in, never stored here.
    Connect { server: ServerProfile, password: Option<String> },

    /// Drop the connection, bump the generation, and stop all polling.
    Disconnect,

    /// One immediate refresh, bypassing the interval.
    Refresh { target: RefreshTarget },

    /// Change the list poll interval (1000 | 2000 | 4000 ms).
    SetRefreshRate { millis: u64 },

    /// A torrent mutation applied to a set of info hashes.
    TorrentAction { action: TorrentAction, ids: Vec<TorrentId> },

    /// Upload a magnet, URL, or .torrent file.
    AddTorrent { source: TorrentSource, options: UploadOptions },

    /// Tracker edits, which need the tracker id looked up from the current list.
    TrackerAdd { id: TorrentId, url: String },
    TrackerEdit { id: TorrentId, url: String, new_url: String },
    TrackerRemove { id: TorrentId, url: String },

    /// Details subscription: starts the 2 s loop for exactly this hash.
    DetailsOpen { id: TorrentId, view: DetailsView },
    DetailsViewChanged { view: DetailsView },
    DetailsClose,

    /// Availability for the visible page only, when the column is enabled.
    Availability { ids: Vec<TorrentId> },

    /// Update check, on demand from Help.
    CheckForUpdates,
}

pub enum RefreshTarget {
    /// One hash, after a mutation.
    Ids(Vec<TorrentId>),
    /// The recently-active slim poll.
    RecentlyActive,
    /// A full slim poll plus reconcile.
    Full,
}

pub enum DetailsView { Info, Files, Peers, Trackers }

pub enum TorrentAction {
    Start,
    Stop,
    Verify,
    QueueUp,
    QueueDown,
    Remove,
    RemoveWithData,
    SetLocation { location: String },
    SetLabel { label: String },
    SetSpeedLimits { download_kbps: Option<u32>, upload_kbps: Option<u32> },
    SetRatio { limit: f64 },
    SetFilePriorities { wanted: Vec<usize>, unwanted: Vec<usize>,
                        low: Vec<usize>, normal: Vec<usize>, high: Vec<usize> },
}

pub enum TorrentSource {
    Magnet(String),
    Url(String),
    File { path: PathBuf, metainfo_base64: String },
}
```

**Rules**

1. `TorrentAction` carries `TorrentId` values (info hashes) only; the numeric id never leaves the worker (FR-063).
2. `Start` and `Stop` with an empty `ids` vector mean "all torrents" and are sent without an `ids` argument (FR-064).
3. `SetSpeedLimits` with `None` for a direction leaves that direction unchanged; `Some(0)` clears it (FR-065).
4. `RemoveWithData` is only ever sent after the UI has confirmed, and only when `confirm_torrent_deletion` is on (FR-067).
5. `SetFilePriorities` sends `files-unwanted` for `unwanted`, and `files-wanted` plus the matching `priority-*` array for `low`/`normal`/`high`; empty arrays are no-ops (FR-093).
6. `Connect` bumps the generation **before** the first request is issued.
7. `DetailsOpen` replaces any previous details subscription; `DetailsClose` cancels it.

## 3. Event

```rust
pub enum Event {
    ConnectionStateChanged(ConnectionState),
    ListSnapshot(ListSnapshot),
    DetailsPayload { id: TorrentId, payload: DetailsPayload },
    Availability { generation: u64, values: Vec<(TorrentId, Option<f64>)> },
    ActionFinished { action: TorrentAction, ids: Vec<TorrentId>, outcome: ActionResult },
    AddFinished { outcome: AddOutcome, source_path: Option<PathBuf> },
    FreeSpace { bytes: u64 },
    UpdateAvailable { version: String, url: String },
    Notice(Notice),
}

pub enum ActionResult { Ok, Failed(ErrorKind) }
```

**Rules**

1. `ListSnapshot` and `DetailsPayload` carry the generation they were produced under; the UI drops any event whose generation is not current (FR-014).
2. `ListSnapshot.full == true` replaces the torrent map and applies `removed`; `full == false` merges `rows` and ignores `removed` (FR-021, FR-022).
3. `ActionFinished` and `AddFinished` are the only events that correspond to a user-initiated command; everything else is poll output.
4. `Notice` is emitted for action failures, add failures, and the settings-reset message. The worker never emits a notice for HTTP 409 (FR-004).
5. `AddFinished { outcome: AddOutcome::Added { .. }, source_path: Some(p) }` is what authorises deleting the local `.torrent` file when `auto_remove_torrents` is on (FR-082).
6. The worker emits nothing at all for a stale generation — not an error, not a notice.

## 4. Worker invariants

| # | Invariant | Requirement |
| --- | --- | --- |
| I1 | At most one list request is in flight. | FR-023 |
| I2 | A poll that would overlap an in-flight request is skipped, never queued. | FR-023 |
| I3 | The generation is bumped before any request for a new connection is issued. | FR-014 |
| I4 | No raw RPC document is ever placed in an `Event`. | FR-024, FR-136 |
| I5 | A list request never includes `files`, `fileStats`, `peers`, `pieces`, `availability`, `priorities`, `wanted`, `trackerStats`, `magnetLink`, `comment`, or `webseeds`. | FR-024 |
| I6 | The details loop requests only the fields the active view renders and stops on `DetailsClose`. | FR-089, FR-090 |
| I7 | A full reconcile runs at least every 30 s while connected. | FR-022 |
| I8 | The HTTP client, the session id, and the generation are never shared with the UI thread. | FR-014 |
| I9 | A failed poll transitions `Connected` to `Lost` and keeps the last rows; the next success clears it. | FR-028 |
| I10 | A mutation success triggers one immediate targeted refresh. | FR-071 |

## 5. Sequence: connect

```text
UI      Command::Connect { server, password }
Worker  generation += 1; build reqwest client (per-server TLS); store password only for this client
Worker  session-get  --409-->  store session id, retry once  --> version
Worker  full slim torrent-get + parallel session-get (free space)
Worker  Event::ConnectionStateChanged(Connected { version, .. })
Worker  Event::ListSnapshot { generation, full: true, .. }
Worker  Event::FreeSpace { .. }
Worker  start interval(1000|2000|4000) and the 30 s reconcile timer
```

## 6. Sequence: server switch

```text
UI      Command::Connect { server_b, password_b }
Worker  generation += 1
Worker  any in-flight response for the old generation is dropped on arrival (no Event emitted)
Worker  Event::ConnectionStateChanged(Disconnected)   // clear the table
Worker  ... as in section 5 ...
```

## 7. Sequence: mutation

```text
UI      Command::TorrentAction { action: Stop, ids }
Worker  POST torrent-stop
Worker  Event::ActionFinished { outcome: Ok }
Worker  Event::ListSnapshot (targeted refresh of ids, full: false)
```

## 8. Sequence: add with follow-up

```text
UI      Command::AddTorrent { source, options }
Worker  POST torrent-add
        duplicate? -> Event::AddFinished { Duplicate }
        options need follow-up and id present -> POST torrent-set on the numeric id
        options need follow-up and id missing -> Event::AddFinished { MissingId }
        otherwise -> Event::AddFinished { Added { numeric_id }, source_path }
UI      deletes the local .torrent file when auto_remove_torrents is on and source_path is Some
Worker  Event::ListSnapshot (targeted refresh)
```

## 9. Error surface

The worker maps every failure to `ErrorKind` (see `contracts/transmission-rpc.md` §9). `Cancelled` is produced when a response is superseded by a generation bump and is **never** turned into a notice or a `Lost` transition. All other kinds produce the documented sentence through the UI.
