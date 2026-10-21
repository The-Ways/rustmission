# Architecture

## Process model

One OS process.

```
Dioxus UI (signals, virtualized table)
        │  snapshot + commands
        ▼
AppState  ──commands──►  TransmissionWorker (tokio)  ──►  reqwest JSON-RPC  ──►  Transmission daemon
          ──commands──►  IndexerWorker (tokio)       ──►  reqwest Torznab    ──►  Torznab trackers
```

`TransmissionWorker` and `IndexerWorker` are tokio tasks started once at launch. The UI sends `Command` values over an `mpsc` channel and receives `Event` values, one channel pair per worker. Each worker is the only owner of its HTTP client and of its in-flight request generation; the transmission worker alone owns the CSRF session id.

The two workers share one runtime (`src/runtime.rs`, two worker threads) but no state (`docs/DECISIONS.md`, 2026-10-20). They are separate because they speak different protocols and fail differently: a server that is down must not slow a tracker search, and a tracker's 20-second timeout must not hold up a list poll. Neither UI component names `reqwest`; both reach the network only through their worker's commands.

Drop responses whose generation does not match the current connection. Electorrent calls this a stale connection (`cancelled`). Show nothing when that happens during a server switch.

## Why this is lighter than Electorrent

Electorrent ships Chromium, Node, and AngularJS, and it pulls file lists, peer lists, and piece maps for every torrent on every poll. rustmission:

- uses the OS webview already on the machine
- parses JSON on the tokio runtime, then sends the UI a compact `TorrentRow` vec
- virtualizes the table so the DOM holds visible rows plus a small overscan
- never clones the raw RPC document into the UI

## Performance budgets

Measure a release build (`--release`), window visible, on a laptop class machine.

| Budget | Target |
| --- | --- |
| Release binary size, stripped, before OS webview | under 25 MB |
| Idle RSS, connected, 0 torrents, window focused | under 80 MB |
| RSS with 2,000 torrents, details panel closed | under 150 MB |
| Time from process start to first painted frame | under 1.0 s warm |
| Main-thread work to apply a list snapshot of 2,000 rows | under 16 ms |
| List RPC payload, 2,000 torrents, slim fields, no tracker bloat | prefer under 2 MB; do not request piece or peer arrays |

If a budget fails, remove work before adding threads. The usual failures are rendering every row, storing `availability` arrays, and cloning the torrent vec on each keystroke.

## State

Keep one `AppState` behind a Dioxus context.

```rust
struct AppState {
    settings: Settings,
    connection: ConnectionState,
    torrents: HashMap<TorrentId, TorrentRow>,
    order: Vec<TorrentId>,          // stable id order from the latest full poll
    selected: Vec<TorrentId>,
    filters: Filters,
    sort: Sort,
    details: DetailsState,
    notices: Vec<Notice>,
}
```

`TorrentId` is Transmission’s `hashString` (info hash). Use the numeric `id` only inside the RPC layer when an RPC reply returns it (torrent-add). Actions the user triggers send hashes, which Transmission accepts in `ids`.

Selection survives a poll when the hash is still present. Drop selection for hashes that disappeared.

## Poll loop

Settings `refresh_rate` is `1000`, `2000`, or `4000` milliseconds. Default `2000`.

1. On connect, `session-get` and a full slim `torrent-get`.
2. Every `refresh_rate`, `torrent-get` with `"ids": "recently-active"` and the slim field list, in parallel with a light `session-get` for free space only.
3. Every 30 seconds, or when the user changes sort/filter in a way that needs accurate sidebar counts after a missed delete, run a full slim `torrent-get` and reconcile: rows absent from the full response are removed.
4. Opening the details panel starts a separate 2-second refresh for that hash only, requesting the fields that tab needs. Pause it when the panel closes.
5. After a mutation (start, stop, add, remove), request one immediate slim refresh for the affected ids. Do not wait for the interval.

`recently-active` does not report deletions. The 30-second full reconcile is what removes torrents another client deleted. Also remove a torrent immediately when this app’s own remove call succeeds.

If a poll exceeds the interval, skip the missed tick. Never queue overlapping polls. One list request in flight.

Show “Connection lost” when a poll fails for a reason other than a stale generation. Keep the last good rows on screen. Retry on the same interval. Clear the banner on the next success.

If a single poll takes longer than `max(refresh_rate * 2, 3000)` ms, mark the sync as slow in the status bar until it finishes. Electorrent does this with a slow-sync threshold.

## UI rendering rules

- The torrent table is windowed. Render only rows intersecting the viewport, plus 8 rows of overscan. Row height is constant per density (compact vs normal, and small/normal/large text).
- Search, status, label, and tracker filters run on the row structs in Rust (`use_memo`). Do not filter in the DOM.
- Sorting is a memo over the filtered id list. Default sort is queue position ascending when the user has not chosen a column; after they click a header, persist the key and direction per server.
- Column resize writes widths into that server’s settings, debounced 300 ms.
- Theme is a `data-theme="light|dark"` attribute on the root. `system` follows the OS and updates live.

## CSS

One stylesheet, `assets/app.css`. System UI font. No runtime CSS-in-JS. Two themes via custom properties.

Density:

- `display_size`: `small` | `normal` | `large` changes root font size (12 / 13 / 15 px).
- `display_compact`: tighter row padding.
- `fixed_header`: the header row sticks while the body scrolls.
- `sidebar_collapsed`: icon rail; labels and trackers open as flyouts.

Colors for status text and the progress bar:

| Status | Color |
| --- | --- |
| Downloading, verifying | blue |
| Seeding | orange |
| Queued (download, seed, or verify wait) | yellow |
| Error (`error != 0`) | red |
| Completed and stopped | green |
| Stopped and incomplete | gray |

## Error surface

Connection failures use these kinds and the user-facing sentences:

| Kind | Message |
| --- | --- |
| `authentication` | Incorrect username or password. |
| `timeout` | Connection timed out. |
| `unreachable` | Client is unreachable. |
| `address` | Check the client address and path. |
| `tls` | Secure connection failed. |
| `server` | Client is unavailable. |
| `response` | Client returned an invalid response. |
| `cancelled` | Connection cancelled. |
| `unknown` | Could not connect to client. |

Map HTTP 401 and Transmission `401` to `authentication`. Map 409 only as the CSRF retry, never as a user error. Map TLS hostname mismatch, expired cert, and unknown issuer to `tls`, then offer the certificate prompt from `docs/desktop.md`.

Action failures toast: title “Invalid action”, body “The action could not be performed because the server responded with a faulty reply”. Include the Transmission `result` string in the log, not in the toast, unless it is the duplicate-torrent message.

Duplicate add: a warning naming the torrent, “«name» is already in Transmission”, never an error. A refused add’s notice carries the daemon’s own `result` string.

## Logging

`tracing` to stderr in debug builds. Release builds log warnings and errors to a file in the config dir, rotated at 1 MB, two files. Settings `debug_mode` enables the Dioxus / webview devtools shortcut and info-level logs. It does not change RPC behavior.

## Tests

Unit-test parsing and mapping without a daemon. See `docs/acceptance.md`.
