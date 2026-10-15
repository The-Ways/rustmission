# Decisions

Recorded divergences and implementation decisions, as required by FR-145 and
the project constitution. Each entry names the artifact it changes.

## 1. A library target in addition to the binary

`Cargo.toml` declares `[lib] name = "rustmission", path = "src/lib.rs"` next to
the `[[bin]]`. `plan.md` describes "single binary crate", but `tests/*.rs`
integration tests can only import the crate through a library target. The
shipped artifact is still one binary; the library exists for the test harness
and is not published (`publish = false`).

## 2. reqwest TLS feature naming

`T002` asks for `features = ["rustls-tls"]`. reqwest 0.13 has no such feature;
the rustls path is `rustls`, which pulls `aws-lc-rs` and its CMake/NASM build.
The build uses `default-features = false, features = ["rustls-no-provider",
"json", "http2", "charset"]` plus a direct `rustls` dependency with the `ring`
provider, and `src/transmission/client.rs` installs that provider once before
the first request. This keeps the build small and avoids a C toolchain
dependency; the observable transport behaviour is unchanged.

## 3. Added `sha1`, `sha2`, `rustls-pemfile`, `rustls-pki-types`, `time`

`plan.md` does not name them, but the design requires them: `sha1` for the
`.torrent` info hash (R12), `sha2` for the trusted-certificate fingerprint
(FR-015), `rustls-pemfile`/`rustls-pki-types` to read `certs/<sha256>.pem`
into a `reqwest::Certificate`, and `time` (`std`, `local-offset`) to turn the
Unix timestamps the RPC returns into local dates. `main` calls
`rustmission::format::init_local_offset()` once before any worker thread
starts, because `UtcOffset::current_local_offset()` fails in a multi-threaded
process.

## 4. The slim list field count

`contracts/transmission-rpc.md` says "39 fields" but the list it enumerates
holds 41 names. The names win: `src/transmission/map.rs` sends all 41
(`activityDate` through `uploadRatio`, including `downloadLimit`,
`downloadLimited`, `uploadLimit`, and `uploadLimited`). No heavyweight field
(`files`, `fileStats`, `peers`, `pieces`, `availability`, `priorities`,
`wanted`, `trackerStats`, `magnetLink`, `comment`, `webseeds`) is ever added
to a list poll (FR-024).

## 5. The stylesheet is embedded, not resolved through `asset!`

`dioxus::prelude::asset!` needs the asset manifest the Dioxus CLI generates.
The project must build with plain `cargo build`/`cargo test` (the CLI is not a
build prerequisite), so `src/app.rs` embeds `assets/app.css` with
`include_str!` and renders it in a `style` element. The file remains the only
stylesheet and the theme mechanism is unchanged.

## 6. Slow-synchronization feedback is drawn by the interface

The frozen worker protocol has no event for FR-029. `AppState::syncing` is set
while a list request is outstanding and cleared when the snapshot arrives, and
`src/ui/torrents.rs` shows the `.torrents__banner--syncing` strip from it. No
new event was added to the protocol.

## 7. Availability caching

The availability percent is cached on the row until the next full reconcile
(FR-026): the worker keeps the set of info hashes already requested and clears
it when it emits a full snapshot, and the table asks only for visible rows whose
value is still missing while the Availability column is enabled.

## 8. Completion notifications are raised by the poll loop

The protocol carries no "torrent completed" event, so the poll loop keeps the
previous list and raises the operating-system notification itself when a torrent
it already knew about crosses from incomplete to complete. An empty previous
list means torrents that were already complete at connect never notify (FR-039).

## 2026-02-14 - Drag-and-drop rides the webview's native drop event (T065)

`src/ui/torrents.rs` handles `ondrop` on the torrents route and reads the
paths from `dioxus::html::HasFileData::files()` - each `FileData` carries the
native path through `FileData::path()`, because dioxus-desktop replaces the
webview's file list with the operating system's real paths before the event
reaches Rust. The platform's advanced modifier (Alt on macOS, Shift elsewhere)
is read from the same event's `modifiers()`, which is what FR-078 asks for.

The alternative - disabling the webview drop handler and reading tao's
`WindowEvent::DroppedFile` - was rejected: tao reports no modifier state with
the drop, and the webview path is the one dioxus-desktop itself maintains.

## 2026-02-14 - The watched folder is polled, not notified (T066)

`src/platform/startup.rs`'s `watch` module reads the configured folder every
100 ms on its own thread instead of taking a platform file-notification
dependency. A `.torrent` file is uploaded once its size has held still for
400 ms, and a path is only uploaded once per size - deleting and recreating
the file makes it a fresh upload again (FR-085, FR-086). Polling keeps one
implementation for macOS, Windows, and Linux, and the listing cost is
irrelevant next to the download traffic.

## 2026-02-14 - Every add entry point funnels through `state::begin_add` (T065)

`begin_add` is the single decision point for the dialog rules, so the file
picker, the clipboard, drag-and-drop, the operating system's launch argument,
and the watched folder cannot drift apart (FR-074, FR-078, FR-084). When no
session is up yet the request waits in `AppState::pending_magnet` and is
replayed on connect (FR-126).

## 2026-02-14 - Tracker commands always name their torrent (T068)

`contracts/transmission-rpc.md:263-265` writes the three tracker commands as a
bare `torrent-set` with `trackerAdd` / `trackerReplace` / `trackerRemove` and no
`ids`. The daemon applies a `torrent-set` without `ids` to *every* torrent it
holds, so following the contract literally would add, rewrite, or drop a
tracker on the whole session. `Command::TrackerAdd`, `TrackerEdit`, and
`TrackerRemove` all carry the torrent's hash already, so
`map::tracker_add_request`, `map::tracker_replace_request`,
`map::tracker_remove_request`, and `map::tracker_edit_request` all take the
`TorrentId` and send `"ids": [hash]` alongside the tracker payload.

The tracker id inside `trackerReplace` / `trackerRemove` stays the *tracker's*
own `id` from `trackers[]`, read by matching the announce URL - that part
follows the contract exactly, as does the `TRACKER_NOT_FOUND` message when no
tracker matches.

## 2026-10-16 - Minimum supported Rust version is 1.76, not 1.75

`plan.md` records "edition 2021; minimum 1.75 required by Dioxus 0.7". The
`#[component]` expansion in the pinned Dioxus 0.7 line uses an item that
stabilized in 1.76, so `cargo clippy --all-targets -- -D warnings` reports
`clippy::incompatible_msrv` against `Cargo.toml`'s `rust-version = "1.75"`.
The declared `rust-version` is raised to `1.76` to match what the pinned
Dioxus 0.7 line actually compiles against; the language edition stays 2021.

## 2026-10-16 - Two targeted `clippy` allows

`Command` in `src/transmission/types.rs` is annotated
`#[allow(clippy::large_enum_variant)]`: its `Connect` variant carries a whole
`ServerProfile`, but the enum is built once per user action and sent
fire-and-forget, so boxing would only add indirection on a path that is never
hot. `poll_loop` in `src/transmission/session.rs` is annotated
`#[allow(clippy::too_many_arguments)]` for its eight explicit inputs; grouping
them into a struct would move the same fields behind one name without changing
the loop. Both keeps `cargo clippy -D warnings` green. The `const fn`
`*_from(&str)` helpers in `src/ui/settings/general.rs` were made plain `fn`
because matching on `&str` is not allowed in a `const fn` on stable.