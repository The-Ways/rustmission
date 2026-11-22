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

## Layer matrix

The source of truth is `tests/architecture_guard.rs` (`LAYERS`, `ALLOWED_EDGES`,
`RULES`, `MAX_PRODUCTION_COMMENTS`). This section transcribes those constants; if
the two ever disagree, the test file wins and this section is corrected to match it.

The shipping tree is partitioned into six layers: the five product layers and the
process wrapper that starts them. Every top-level module under `src/` must be
classified in `LAYERS`; an unclassified module fails `R-LAYER-UNKNOWN`, and a layer
that owns no file fails too, so a typo cannot make a rule pass vacuously.

| layer | modules | responsibility |
| --- | --- | --- |
| view | `ui`, `state`, `app`, `route` | renders and routes; owns no socket, no disk handle and no subprocess |
| pure | `format`, `domain` | deterministic data work: parsing, metainfo, file trees, formatting |
| transport | `transmission`, `indexer` | the only network layer: RPC, HTTP indexers, poll cadence |
| disk | `persist` | the only disk layer: settings, secrets, certificates, log paths |
| os | `platform` | the only OS layer: dialogs, clipboard, tray, subprocesses, notifications |
| wrapper | `main`, `lib`, `runtime` | the process wrapper: entry point, module wiring, shared async runtime |

Crate ownership is part of the same constants. `reqwest` may be named by the
transport layer alone (`NETWORK_CRATES`). The platform crates `rfd`, `arboard`,
`notify_rust`, `single_instance`, `auto_launch` and `open` may be named by the os
layer and by the process wrapper (`PLATFORM_CRATES`; `src/main.rs` is the process
wrapper). `keyring` and `directories` belong to the disk layer (`DISK_CRATES`).
The pure layer additionally refuses `reqwest`, `tokio`, `dioxus`, `keyring` and
`directories` (`PURE_FORBIDDEN_CRATES`) and the `std` modules `fs`, `env`,
`process`, `net`, `io` and `thread` (`PURE_FORBIDDEN_STD`); `std::sync`,
`std::collections`, `bendy`, `sha1`, `base64` and `serde` remain legal there.
Only the os layer may spawn a subprocess (`std::process::Command`,
`R-SUBPROCESS-OS`); the process wrapper is not exempt from that rule.

### Sanctioned cross-layer edges

The allowlist is default-closed: a cross-layer reference that no hard never-edge
already forbids still fails `R-EDGE-UNLISTED` until a human adds an `AllowedEdge`
with a `from`, a `to` and a one-line `why`. The reverse check,
`every_sanctioned_edge_is_still_observed`, fails an entry that no longer matches a
real production edge, so the allowlist cannot rot. A new entry also needs a
`docs/DECISIONS.md` record. The test file is authoritative; this table is a
transcription of it.

| from layer | to layer | target | why |
| --- | --- | --- | --- |
| view | pure | `domain::magnet` | the add dialog parses a magnet link with the pure parser |
| view | pure | `domain::metainfo` | the add dialog renders the metainfo view model |
| view | pure | `domain::tree` | the Files tab renders the pure file tree |
| view | pure | `format` | dates, sizes and speeds are formatted by the pure formatter |
| view | transport | `indexer::catalog` | the add-indexer form lists the built-in presets |
| view | transport | `indexer::session` | the indexer tab sends commands and subscribes to events |
| view | transport | `indexer::types` | indexer view models and commands |
| view | disk | `persist::settings` | the settings store is the sanctioned disk API |
| view | os | `platform` | the OS wrapper layer: dialogs, clipboard, tray, notifications |
| view | transport | `transmission::session` | the UI sends commands and subscribes to events |
| view | transport | `transmission::types` | view models only |
| transport | pure | `domain::metainfo` | transport maps RPC documents onto the pure metainfo view |
| transport | pure | `format` | transport formats dates and reads SpeedUnit from the pure formatter |
| transport | disk | `persist::secrets` | the worker loads the profile secret from the keyring store |
| transport | disk | `persist::settings` | the worker reads profiles, certificate directories and settings |
| transport | os | `platform::notify` | the worker raises the completion notification through the OS wrapper |
| transport | wrapper | `runtime` | the workers spawn on the shared runtime and initialise the crypto provider once |
| disk | pure | `format` | settings persist the speed unit and the row sizes owned by the pure formatter |
| os | pure | `domain::magnet` | the platform layer parses a magnet with the pure parser before handing it over |
| os | pure | `domain::metainfo` | the clipboard and torrent hand-off encode metainfo with the pure codec |
| os | disk | `persist::settings` | the OS layer mirrors the persisted startup setting |
| os | transport | `transmission::types` | TorrentSource is a plain data carrier the OS marshaller must build |
| wrapper | view | `app` | the process wrapper starts the app |
| wrapper | transport | `indexer::session` | the wrapper starts the indexer worker |
| wrapper | disk | `persist::log_dir` | the wrapper owns the log file location |
| wrapper | disk | `persist::settings` | the wrapper loads settings and certificates before any UI exists |
| wrapper | os | `platform` | the wrapper parses startup arguments and magnet hand-offs through the OS layer |
| wrapper | transport | `transmission::session` | the wrapper starts the transmission worker |
| wrapper | view | `ui::menu` | the wrapper builds the native menu from settings before any window exists |

One entry is newer than PLAN §4 WP2.3: `disk -> format`, because the settings
document persists the speed unit and the row sizes that the pure formatter owns.
It arrived with the two fixes that made the guard green: `SpeedUnit` moved into
`src/format.rs` with a public re-export from the settings module, and
`MISSING_TORRENT_ID` moved into `crate::transmission::types`.

### Hard never-edges: no allowlist escape

`ALLOWED_EDGES` cannot suppress these rules; the checks that emit them run before
the allowlist and every hit is fatal on its own.

- `R-VIEW-NET` — the view may not name `reqwest`, `tokio::sync`, `keyring`,
  `directories`, a platform crate, `std::process::Command`,
  `crate::transmission::map`, `crate::transmission::client`,
  `crate::transmission::fetch` or `crate::persist::secrets`.
- `R-NET-TRANSPORT` — only the transport layer names `reqwest`; every other layer
  that names it fails.
- `R-PLATFORM-OS` — only the os layer (and the process wrapper) names a platform
  crate; every other layer that names one fails.
- `R-SUBPROCESS-OS` — only the os layer spawns `std::process::Command`; the process
  wrapper is not exempt.
- `R-DISK-UP` — the disk layer may not name the transport, view or os layers.
- `R-TRANSPORT-VIEW` — the transport layer may not name the view layer.
- `R-PURE-LEAK` — the pure layer names nothing outside `crate::domain` and
  `crate::format`, and names no impure extern crate or `std` module.

### The rule catalogue

Every rule id the guard can emit is in `RULES`, and the guard refuses to report an
undocumented id, so a new check cannot exist without a catalogue entry. A failure
names the rule id and the `file:line` of the offending reference.

| rule id | gate | what it forbids | sanctioned fix |
| --- | --- | --- | --- |
| `R-ALLOW` | G4 | no `#[allow(...)]` anywhere under src/ | fix the lint, or use `#[expect(lint, reason = "...")]` so the suppression is re-checked |
| `R-EXPECT-REASON` | G4 | every `#[expect(...)]` under src/ carries a non-empty `reason = "..."` | add `reason = "why the lint is wrong here"` to the attribute |
| `R-COMMENT-SLIP` | G5 | production comments contain no permission-slip phrase (for now, temporarily, workaround, hack, should be fine, in practice, TODO, FIXME, XXX, probably, hopefully, at some point) | say what the code does and why it stops there; a permission slip is not a reason |
| `R-COMMENT-BUDGET` | G5 | the number of production `//` comments stays at or below MAX_PRODUCTION_COMMENTS | delete or merge a comment; lowering the ratchet is always allowed, raising it needs a docs/DECISIONS.md entry |
| `R-COMMENT-BLOCK` | G5 | production comments are `//` lines, never slash-star blocks, so the phrase scan can see all of them | rewrite the block comment as `//` lines |
| `R-IGNORE-REASON` | G5 | every `#[ignore]` under src/ or tests/ carries a non-empty `= "..."` reason | add `#[ignore = "what has to be true before this runs"]` |
| `R-VIEW-NET` | G6 | the view may not name reqwest, tokio::sync, keyring, directories, a platform crate, std::process::Command, crate::transmission::{map, client, fetch} or crate::persist::secrets | use crate::transmission::types for view models, crate::transmission::session::CommandSender for commands, and the wrappers in crate::platform for the OS |
| `R-NET-TRANSPORT` | G6 | only the transport layer names reqwest | move the HTTP call into crate::transmission or crate::indexer |
| `R-PLATFORM-OS` | G6 | only the os layer (and the process wrapper) names a platform crate | call the wrapper in crate::platform instead of the platform crate directly |
| `R-SUBPROCESS-OS` | G6 | only the os layer spawns subprocesses (std::process::Command) | put the spawn behind the crate::platform modules |
| `R-DISK-UP` | G6 | the disk layer may not name the transport, view or os layers | take the value as a parameter, or publish it through crate::persist::settings |
| `R-TRANSPORT-VIEW` | G6 | the transport layer may not name the view layer | publish an event through crate::transmission::session and let the view subscribe |
| `R-PURE-LEAK` | G6 | the pure layer names nothing outside crate::domain and crate::format | move the shared type into crate::domain, or invert the dependency |
| `R-EDGE-UNLISTED` | G6 | a cross-layer edge must be listed in ALLOWED_EDGES with a justification | remove the edge, or add an AllowedEdge with a one-line why and a docs/DECISIONS.md entry |
| `R-LAYER-UNKNOWN` | G6 | every top-level src/ module is classified in LAYERS | add the module to LAYERS with its layer and responsibility |

### Gates G4, G5 and G6, and where each is enforced

All three gate groups are executable in `tests/architecture_guard.rs`;
`docs/gates.md` carries the catalogue and PLAN.md §6 defines the ids.

- **G4** (no `#[allow(...)]` under `src/`; every `#[expect(...)]` carries a
  non-empty `reason`) is enforced by `no_allow_attributes_in_src` and
  `every_expect_carries_a_reason`, with the negative self-test
  `an_allow_attribute_is_flagged`.
- **G5** (comment phrases, the comment-count ratchet, slash-star block comments
  and `#[ignore]` reasons) is enforced by `permission_slip_phrases_are_absent`,
  `production_comment_count_stays_within_ratchet` and `ignored_tests_carry_a_reason`.
  `guard_can_see_every_comment` in `tests/scope_guard.rs` fails if a slash-star
  block comment ever appears in `src/` or `tests/`, so the phrase scan cannot miss
  one; `a_permission_slip_comment_is_flagged` is the phrase checker's self-test.
  A production comment is a `//` line whose text does not start with `!`, `/`,
  `reason:` or `SAFETY:`; doc comments are free. The ratchet is
  `MAX_PRODUCTION_COMMENTS = 366`, and the measured count is 366 (2026-11-19),
  so the ratchet sits at the measurement rather than above it. Lowering the
  constant is always allowed; raising it needs a `docs/DECISIONS.md` entry. The rejected phrases
  (`SLIP_PHRASES`, matched case-insensitively at an identifier boundary) are:
  `for now`, `temporar`, `workaround`, `hack`, `should be fine`, `in practice`, `todo`, `fixme`, `xxx`, `probably`, `hopefully`, `at some point`.
- **G6** (layer never-edges, the edge allowlist and its staleness check) is
  enforced by `the_guard_sees_the_real_tree`, `layer_never_edges_hold`,
  `only_sanctioned_cross_layer_edges_exist` and
  `every_sanctioned_edge_is_still_observed`, with the negative self-tests
  `a_network_import_in_the_view_is_flagged`, `an_unlisted_edge_is_flagged` and
  `the_rules_flag_the_pure_leak_and_the_view_map_shape`.

### How to change the architecture

1. Make the change. A cross-layer reference fails `R-EDGE-UNLISTED` with its
   `file:line`; a hard never-edge fails with its own rule id.
2. Prefer inverting the dependency or moving the shared type:
   `crate::transmission::types` for shared shapes,
   `crate::transmission::session::CommandSender` for view-to-worker commands,
   and `crate::platform` for OS effects.
3. If the edge is genuinely needed and is not a hard never-edge, add an
   `AllowedEdge { from, to, why }` to `ALLOWED_EDGES` and a `docs/DECISIONS.md`
   entry. A hard never-edge has no allowlist escape; route it through the
   sanctioned seam instead.
4. Update this section to match the constant, then run `scripts/gate.sh`.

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

At launch, a startup preference that resolves to a server renders `/torrents` before the first worker answer and sends the connect command. If that first attempt fails, the worker reports `Disconnected`; the page stays up with a connection-problem banner and a Retry action for the last server. `Disconnected` is not a command to show the welcome form. Only `StartupDecision::Welcome` does that.

The indexer worker wraps the keychain in a process-scoped `CachedSecretStore`: a successful read is reused until this process writes or deletes that account, so one refresh cannot raise one access dialog per indexer. Prowlarr proxy paths (`/<numeric-id>/api`) that share a `base_url` also share the account `indexer-group:<base_url>`; the first legacy `indexer:<id>` read seeds it. Clearing the shared key deletes the group and every peer's legacy item, so the next refresh cannot re-seed it from a peer. A refused read is remembered per host for the session and reported on the affected rows instead of being retried for every peer.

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
