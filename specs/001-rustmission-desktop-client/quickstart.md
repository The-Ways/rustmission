# Quickstart Validation Guide: rustmission

**Feature**: rustmission — Lightweight Desktop Transmission Client | **Branch**: `001-rustmission-desktop-client` | **Date**: 2026-10-14

This guide proves the feature works end to end. It is a validation/run guide only — implementation detail lives in `plan.md`, `data-model.md`, and `contracts/`. Every check below is drawn from `docs/acceptance.md`, which is the authority if the two ever disagree.

## 1. Prerequisites

| Requirement | Notes |
| --- | --- |
| Rust 1.99.0 (edition 2021, minimum 1.75) | `rustc --version`, `cargo --version` |
| The Dioxus CLI `dx` ^0.7 | **Not installed on this machine.** Install with `cargo install dioxus-cli --version ^0.7` or `curl https://dioxus.dev/install.sh \| sh`. `dx serve` and `dx bundle` both need it |
| A Transmission daemon | Optional. Only the gated integration tests and the manual end-to-end walk need one. A local daemon on `127.0.0.1:9091` with path `/transmission/rpc` is the documented default |
| A mock RPC server | Provided in-process by `wiremock` for the RPC tests — no external service |
| Platform | macOS primary; Windows and Linux for the platform-exception checks |

Environment variables:

| Variable | Effect |
| --- | --- |
| `TRANSMISSION_RPC_URL` | When set, the optional daemon integration tests run against it. Unset means they are skipped |
| `RUST_LOG` | `tracing` filter for debug runs |

## 2. Setup and build

```bash
# from the repository root
cargo fetch                 # resolve the pinned dependency set
cargo build                 # debug build
cargo test                  # unit + mock-RPC tests, no daemon required
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

Run the app:

```bash
dx serve                    # dev window with hot patching
dx bundle --release         # platform package (.app/.dmg, NSIS/MSI, .deb/AppImage)
```

Expected: a window titled **rustmission** opens on the welcome screen. No Chromium, no Node, and no second process appears in the process list.

## 3. Validation scenarios

Run these in milestone order. Each milestone's checks gate the next (`docs/milestones.md`).

### M0 — App shell

| Check | Expected |
| --- | --- |
| `cargo test` | passes |
| `dx serve` | opens a window titled rustmission |
| Quit and relaunch | theme and window size match the previous session |
| Delete `settings.json` and relaunch | defaults are in effect: `refresh_rate_ms` 2000, clean names on, close to tray on |
| Activity Monitor / Task Manager | idle RSS under 80 MB — record the number |
| `docs/DECISIONS.md` | exists with a heading and no entries yet |

### M1 — RPC and connect

| Check | Expected |
| --- | --- |
| Mock: 409 with `X-Transmission-Session-Id` | one retry sends that header; `session-get` version is returned |
| Mock: HTTP 401 | maps to "Incorrect username or password." |
| Mock: a `result` other than `success` | treated as an error and surfaced |
| Welcome form with host `127.0.0.1`, port `9091`, path `/transmission/rpc` | connects; the footer shows `Transmission <version>` |
| `settings.json` after connecting | no password present; the keychain holds `server:<id>` |

### M2 — Torrent list

Unit tests, no daemon (the mapping table is in `contracts/transmission-rpc.md` §5):

| Input | Expected |
| --- | --- |
| status 4 | text Downloading, sidebar downloading |
| status 6 | Seeding |
| status 0, `percentDone` 1, error 0 | Completed, sidebar finished, **not** stopped |
| status 0, `percentDone` 0.5 | Stopped |
| status 2 | Verifying; displayed percent is `recheckProgress`; sidebar downloading |
| status 1 | Queued to Verify |
| `error` 2 with status 4 | status text Downloading, and the Failed filter includes it |
| `uploadLimit` 100 with `uploadLimited` true | 102400 bytes/s |
| `rateDownload` 1048576, unit bytes | `1 MB/s`; same value in bits → the exact `formatBits` result (`8 × 1048576`, decimal prefixes, one fraction digit) |
| name `Foo.Bar_[GRP]`, clean names on | `Foo Bar [GRP]` |
| ETA 0, and ETA beyond 30 days | both render blank |
| ratio 1.5 | `1.50`; a negative ratio renders blank |

UI, with a 50-row fixture:

| Check | Expected |
| --- | --- |
| Search `abc` | hides non-matching names and still matches an info-hash substring |
| Shift-click and Cmd/Ctrl-click | match `contracts/ui-contract.md` §4 |
| Arrow keys | move the selection and scroll the target into view |
| 2,000-row fixture, inspect the DOM | row node count is well under 100 (viewport plus 8 overscan) |

### M3 — Mutations

| Check | Expected |
| --- | --- |
| Mock body for every row of the actions table | matches `contracts/transmission-rpc.md` §6 exactly; pause-all sends no `ids`; remove-with-data sets `delete-local-data: true` and plain remove omits it |
| Delete | asks for confirmation only for the data-deleting command and only when `confirm_torrent_deletion` is on |

### M4 — Add torrents

| Check | Expected |
| --- | --- |
| Magnet add | sends `filename` |
| File add | sends base64 `metainfo` |
| Duplicate reply | surfaces the duplicate sentence and sends no `torrent-set` |
| Unchecked files | indexes appear in `files-unwanted` |
| Peer limit and speed limits | go out in the follow-up `torrent-set`, not in `torrent-add` |
| `auto_remove_torrents` | deletes the source `.torrent` after success, leaves it after failure |
| Advanced modifier held | opens the dialog even when the always-prompt setting is off |
| Clipboard holding non-torrent text | warning toast, no RPC |

### M5 — Details

| Check | Expected |
| --- | --- |
| Info tab request body | contains no `files` and no `peers` |
| Files tab | maps `fileStats` progress and the wanted fallback chain |
| Priority High | sends `files-wanted` **and** `priority-high` |
| Skip | sends `files-unwanted` only |
| Tracker edit | resolves `trackers[].id` by announce URL, then sends `trackerReplace` |
| Unknown tracker | errors with "Transmission tracker was not found" |

### M6 — Settings completeness

| Check | Expected |
| --- | --- |
| Every general-setting control | round-trips through `settings.json` |
| Watch folder | uploads a newly created stable `.torrent` exactly once |
| Label hue override | survives restart |
| Column reorder | changes the header order |
| Corrupt `settings.json` | preserved as `settings.json.bak`, defaults load, one toast |

### M7 — Desktop integration

| Check | Expected |
| --- | --- |
| Second process with a magnet argument | exits; the first process receives the magnet |
| Close with close-to-tray on | hides the window; Quit exits |
| Certificate modal Trust | retries once and persists the fingerprint |
| Check For Updates against a stub server | shows the higher tag |

### M8 — Budget pass

Release build, 2,000-row fixture, details closed:

| Check | Expected |
| --- | --- |
| RSS | under 150 MB |
| Applying a snapshot | does not stall the UI long enough to drop a frame |
| `docs/DECISIONS.md` | records RSS, stripped binary size, first-paint time, list-apply time, and the machine used |

## 4. End-to-end walk (the SPEC.md definition of done)

On macOS, against a real daemon:

1. Add a server and connect with basic auth over HTTP **and** HTTPS.
2. Trust a self-signed certificate, and separately reject one.
3. Confirm the list updates on each of the three intervals.
4. Search, filter, sort, select, and keyboard-navigate.
5. Run start, stop, verify, queue up/down, label, move, limit speed, limit ratio, remove, and remove-with-data.
6. Add a `.torrent` and a magnet via drag-and-drop, the file dialog, the clipboard, and the OS magnet protocol.
7. Open details and edit files, peers, and trackers.
8. Change every setting, quit, relaunch, and confirm the same settings and window bounds.
9. With 2,000 torrents, confirm the budgets hold.
10. Repeat the functional checks on Windows and Linux, expecting only the documented exceptions: system startup, magnet registration, and autostart are hidden on Linux, and updates only notify.

Any miss is filed as a bug against the relevant `SPEC.md` or `docs/` section — not as a new feature. A new idea goes into `docs/DECISIONS.md` and stops.

## 5. Where the detail lives

| Question | Document |
| --- | --- |
| What must the app do? | `spec.md` |
| How is it built, and why these dependencies? | `plan.md`, `research.md` |
| What are the entities and their fields? | `data-model.md` |
| What exactly goes to the daemon? | `contracts/transmission-rpc.md` |
| What crosses between the UI and the worker? | `contracts/worker-protocol.md` |
| What is on disk? | `contracts/settings-schema.md` |
| What does the user see and press? | `contracts/ui-contract.md` |
| In what order is it built, and what gates each step? | `docs/milestones.md`, `docs/acceptance.md` |
