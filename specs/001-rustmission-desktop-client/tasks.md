---

description: "Task list for rustmission — Lightweight Desktop Transmission Client"
---

# Tasks: rustmission — Lightweight Desktop Transmission Client

**Input**: Design documents from `/specs/001-rustmission-desktop-client/`

**Prerequisites**: [plan.md](./plan.md) (required), [spec.md](./spec.md) (required for user stories), [research.md](./research.md), [data-model.md](./data-model.md), [contracts/](./contracts/), [quickstart.md](./quickstart.md)

**Tests**: INCLUDED. They are not optional here — [plan.md](./plan.md) §Testing fixes the test surface (`cargo test`, wiremock/httpmock RPC tests, daemon tests gated by `TRANSMISSION_RPC_URL`) and `docs/milestones.md` §Agent rules states "Write the mapping tests before the UI for that mapping." Test tasks therefore come first inside each user story and MUST fail before their implementation tasks.

**Organization**: Tasks are grouped by user story so each story is independently implementable and testable. Story priorities are exactly those in [spec.md](./spec.md): US1 P1 → US8 P8.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel — different file, no dependency on another incomplete task at the same level
- **[Story]**: Which user story this task belongs to (US1…US8)
- Every task names its exact file path

## Path Conventions

Single binary crate at the repository root: `src/`, `tests/`, `assets/`, `docs/`. All paths below are relative to `/Users/cham/repo/make-transmission-gui-great-again/rustmission`.

## Milestone Cross-Reference

`docs/milestones.md` is the implementation order and `docs/acceptance.md` is the per-milestone gate. The phases below map onto it one-to-one:

| Phase | Milestone | Gate |
| --- | --- | --- |
| Phase 1–2 | M0 App shell | window opens to welcome, survives restart, under idle RSS budget with no RPC |
| Phase 3 (US1) | M1 RPC and connect | connect shows version in footer; URL/409/error-mapping tests pass |
| Phase 4 (US2) | M2 Torrent list | slim poll, reconcile, banner, filters, search, sort, virtual table |
| Phase 5 (US3) | M3 Mutations | actions, menus, shortcuts, modals, pause/resume all |
| Phase 6 (US4) | M4 Add torrents | every add entry point, add dialog, duplicate, auto-remove |
| Phase 7 (US5) | M5 Details | info/files/peers/trackers, priorities, panel persistence |
| Phase 8 (US6) | M6 Settings completeness | every control in `docs/settings.md` |
| Phase 9 (US7) | M7 Desktop integration | tray, single instance, magnet, login item, cert modal, update check, bundles |
| Phase 10 (US8) | M8 Budget pass | budgets measured and recorded in `docs/DECISIONS.md` |
| Phase 11 | Full pass | `SPEC.md` "Definition of done" walked on macOS; misses filed as bugs against the spec section |

---

## Phase 1: Setup (Shared Infrastructure)

**Purpose**: Project initialization and the repository layout fixed by `SPEC.md` and plan.md §Project Structure.

- [X] T001 Create the repository scaffolding: `Cargo.toml` (single binary crate named `rustmission`), `Dioxus.toml` (desktop platform, bundle ids, assets), `LICENSE` (MIT, this repository only), `.gitignore`, `README.md`
- [X] T002 [P] Declare pinned dependencies in `Cargo.toml`: dioxus 0.7.10 `desktop`, reqwest 0.13.5 `rustls-tls`+`json`, tokio 1.53.3, serde/serde_json, keyring 4.2.0, directories 6.0.0, thiserror, uuid 1.28.0 (v4), base64, url, percent-encoding, semver, tracing/tracing-subscriber, open, arboard, single-instance, auto-launch, notify-rust, bendy, fuzzy-matcher; dev-dependencies wiremock or httpmock, tempfile, rustls-pemfile
- [X] T003 [P] Author the single stylesheet `assets/app.css` with light/dark custom properties and a `data-theme` root attribute (no runtime CSS-in-JS)
- [X] T004 [P] Author the single icon source `assets/icon.svg`
- [X] T005 [P] Create `docs/DECISIONS.md` containing only a heading (M0 requirement)
- [X] T006 [P] Configure the quality gates in `rustfmt.toml` and `.github/workflows/ci.yml`: the `rustfmt` settings and the `cargo clippy --all-targets -- -D warnings` invocation for the library and bins
- [X] T007 Create the module skeleton with stub items so the layer boundaries are enforceable by module path: `src/main.rs`, `src/app.rs`, `src/route.rs`, `src/state.rs`, `src/format.rs`, `src/transmission/{mod,client,session,types,map,error}.rs`, `src/persist/{settings,secrets,window}.rs`, `src/platform/{mod,files,magnet,notify,tray,startup}.rs`, `src/ui/{welcome,torrents,table,sidebar,menu}.rs`, `src/ui/details/{mod,info,files,peers,trackers}.rs`, `src/ui/modals/{mod,add,location,label,limits,confirm}.rs`, `src/ui/settings/{mod,general,connection,layout,servers,advanced,about}.rs`

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: M0 app shell plus the shared types, persistence, and worker skeleton every user story builds on.

**⚠️ CRITICAL**: No user story work can begin until this phase is complete.

- [X] T008 [P] Implement `ErrorKind` and its user-facing sentences in `src/transmission/error.rs` — Authentication, Timeout, Unreachable, Address, Tls, Server, Response, Cancelled (no UI surface), Unknown (FR-019)
- [X] T009 [P] Define the boundary data types in `src/transmission/types.rs`: `TorrentId`, `TorrentRow`, `ListSnapshot`, `DetailsPayload`, `TorrentFileEntry`, `Peer`, `Tracker`, `UploadOptions`, `TorrentSource`, `MetainfoView`, `AddOutcome`, `ActionResult` (data-model.md §2)
- [X] T010 Define the worker protocol enums in `src/transmission/types.rs`: `Command`, `Event`, `RefreshTarget`, `DetailsView`, `TorrentAction` (worker-protocol.md §2–§3); `TorrentAction` carries `TorrentId` (info hashes) only — the numeric id never leaves the worker
- [X] T011 [P] Implement the `Settings`/`ServerProfile`/`TrustedCertificate`/`WindowBounds`/`Column`/`SavedLocation` schema with defaults merge in `src/persist/settings.rs` — missing key takes the default, unknown key is ignored, window bounds live in the same document (FR-100, FR-101, FR-103). Serialize no password field at all (FR-008)
- [X] T012 Implement atomic save plus corrupt-document recovery in `src/persist/settings.rs`: preserve the unparsable document as `settings.json.bak`, start from defaults, notify once (FR-102)
- [X] T013 [P] Implement `src/persist/secrets.rs` as the only keychain accessor: get/set/delete for service `rustmission`, account `server:<server-id>`, behind a trait so tests use a fake (FR-008)
- [X] T014 [P] Implement `src/persist/window.rs`: capture and restore position, size, maximized, and fullscreen; clamp off-screen bounds by centering; enforce the documented default and minimum size (FR-112, FR-113)
- [X] T015 Implement `src/state.rs`: `AppState` with `ConnectionState`, `Filters`, `Sort`, `DetailsState`, `Notice`, and the selection operations
- [X] T016 [P] Define the router in `src/route.rs`: `#[derive(Routable, Clone, PartialEq)]` enum with `/` → `Welcome` and `/torrents` → `Torrents` (ui-contract.md §1)
- [X] T017 Implement `src/app.rs`: root component, `AppState` context provider, router outlet, the settings layer over either route, and the `data-theme` root attribute (FR-105, FR-115, FR-116); and the notices host — in-app toasts stacked top-right that dismiss on click or automatically after 6 seconds (FR-058)
- [X] T018 Implement `src/main.rs`: single-instance check, logging init (stderr in debug; warnings/errors to `<config dir>/logs/rustmission.log` rotated at 1 MB, two files in release), worker spawn, dioxus launch (FR-120)
- [X] T019 Implement the worker skeleton in `src/transmission/session.rs`: `Command` intake loop, generation counter bumped on `Connect` **before** the first request, `Event` emission channel, stale-generation events dropped (FR-014, worker-protocol.md §4)
- [X] T020 [P] Implement the platform facade in `src/platform/mod.rs` selected by `cfg`, with the `files`/`magnet`/`notify`/`tray`/`startup` submodules stubbed behind it so no `cfg` leaks into `src/ui/`
- [X] T021 Write `tests/settings.rs`: defaults merge, unknown-key ignore, corrupt backup, column-layout persistence, and keychain isolation (no password in the serialized document)

**Checkpoint**: The window opens to the welcome screen, survives a restart with restored bounds, and stays under the idle RSS budget with no RPC issued.

---

## Phase 3: User Story 1 - Connect to a Transmission daemon (Priority: P1) 🎯 MVP

**Goal**: A user enters connection details (or pastes a URL) on the welcome form, connects to exactly one Transmission daemon, sees the daemon version, and gets the server, password, theme, and window bounds remembered across restarts.

**Independent Test**: With a reachable Transmission daemon (or a stand-in RPC endpoint), complete the welcome form, connect, and confirm the connected daemon version appears in the status footer; then quit, relaunch, and confirm the app returns to the same server with the same theme and window bounds. Inspect the settings document and confirm no password is present.

### Tests for User Story 1 ⚠️

> **NOTE: Write these tests FIRST, ensure they FAIL before implementation**

- [X] T022 [P] [US1] Write `tests/rpc_client.rs`: URL building (IPv6 host bracketing, duplicate-slash stripping, pasted `https://host:9091/transmission/rpc` split into protocol/host/port), 409 CSRF replay of the **identical** body **once**, 401 → `Authentication`, a daemon reply whose `result` is anything other than `success` is an error and is surfaced (FR-005), and the timeout/unreachable/address/5xx/malformed mappings — against wiremock or httpmock (FR-002, FR-004, FR-019)
- [X] T023 [P] [US1] Extend `tests/settings.rs`: server profile create/rename/reorder/remove, exactly one profile marked default (marking a new one clears the previous), `last_used_unix_ms` recorded, removing the active profile deletes its keychain item and trusted-certificate reference (FR-007, FR-009, FR-010, FR-011)

### Implementation for User Story 1

- [X] T024 [US1] Implement `src/transmission/client.rs`: reqwest client over rustls, URL building per transmission-rpc.md §1, HTTP Basic auth (empty username and password allowed), the `X-Transmission-Session-Id` header, the one-shot 409 retry, connect/login timeout 10 s vs other requests 30 s, TLS verification on by default with `tls_security == "insecure"` as an explicit per-server opt-in, and response handling that treats **only** `"result": "success"` as success — any other `result` string becomes `ErrorKind::Response` and is surfaced (FR-002, FR-003, FR-004, FR-005, FR-015, FR-016)
- [X] T025 [US1] Implement the connect call in `src/transmission/client.rs`: `session-get`, read `arguments.version`, and fail with `ErrorKind::Response` and "Transmission did not return its version" when it is missing or blank (FR-006)
- [X] T026 [US1] Implement `Connect`/`Disconnect` handling in `src/transmission/session.rs`: bump the generation before the first request, drop responses whose generation is stale, and emit `Event::ConnectionStateChanged` (FR-014)
- [X] T027 [US1] Implement `src/ui/welcome.rs`: one form with Host, Protocol (`http`/`https`), Username, Password, Port (default `9091`), Path (default `/transmission/rpc` with a reset control), and Connect — and no server-type or client-type picker anywhere; a pasted full URL fills Protocol/Host/Port and locks those controls until Host is edited again; failure stays on the form with the mapped message; with `startup: "ask"` the saved servers are listed above the form; a first-time user with a reachable daemon reaches the torrent list in under 60 seconds from launch (FR-001, FR-012, FR-119, SC-001)
- [X] T028 [US1] Implement `src/ui/settings/connection.rs`: the Connection tab editing the active profile or a new unsaved profile, with the same fields as the welcome form, no client picker, and a Connect action that sets `last_used_unix_ms` (FR-106)
- [X] T029 [US1] Implement server profile operations in `src/state.rs`: add, rename, reorder, remove, the default toggle that clears the previous default, the active-profile switch, and the ordered profile list plus accelerator shortcut assignments for the first ten profiles that the application menu renders in T056 (FR-009, FR-011, FR-013)
- [X] T030 [US1] Implement startup preference resolution in `src/state.rs`: `default` connects to the profile flagged default (welcome when none), `ask` always opens the welcome screen with saved servers listed, `latest` connects to the greatest `last_used_unix_ms` (FR-012)
- [X] T031 [US1] Implement the status footer's version readout in `src/ui/torrents.rs`, showing `Transmission <version>` for the connected daemon; the footer's speed, byte, and free-space fields are filled in by T045 (FR-006, FR-059)
- [X] T032 [US1] Wire connect persistence across `src/persist/settings.rs` and `src/persist/secrets.rs`: the password is written only to the keychain and never to the settings document, logs, or diagnostics (FR-008, SC-008)

**Checkpoint**: User Story 1 is fully functional and testable independently — the MVP.

---

## Phase 4: User Story 2 - Monitor, filter, and navigate the torrent list (Priority: P2)

**Goal**: The connected user watches the list update on the chosen interval, narrows it with status/label/tracker filters, finds a torrent by name or info hash, sorts by any column, and moves through the list with mouse and keyboard while the footer summarizes the filtered set.

**Independent Test**: Connect with a fixture of torrents or a live daemon and confirm rows appear and update on the chosen interval, sidebar counts match the filters, search and info-hash matching narrow the list, header clicks sort, and mouse and keyboard selection behave as documented.

### Tests for User Story 2 ⚠️

- [X] T033 [P] [US2] Write `tests/transmission_map.rs`: `status_text` precedence (Verifying → Queued to Verify → Queued → Seeding → Downloading → Error → Stopped → Completed → Unknown), `recheckProgress` substitution while verifying, the sidebar bucket predicates including Failed overlapping another bucket, KB/s ↔ bytes/s conversion in both directions, the availability percent formula, and the blank rules (FR-030–FR-036)
- [X] T034 [P] [US2] Write `tests/format.rs`: speeds in binary byte units vs decimal bit units (zero renders as zero, negative or non-finite renders blank), sizes, durations, dates, ratio (two decimals, blank when negative), ETA blank when missing/below 1 s/beyond 30 days, and the clean-name transformation (FR-035, FR-036, FR-037)

### Implementation for User Story 2

- [X] T035 [US2] Implement `src/format.rs`: bytes/bits speed, sizes, durations, dates, ratio, ETA, and clean-name formatting per transmission-rpc.md §5
- [X] T036 [US2] Implement `src/transmission/map.rs`: the single 39-field slim list constant, the RPC → `TorrentRow` mapping, and the status/bucket predicates — no code path may add a heavyweight field to a list poll (FR-024, FR-030, FR-033)
- [X] T037 [US2] Implement the poll shapes in `src/transmission/session.rs`: full slim `torrent-get` on connect, `"ids": "recently-active"` every `refresh_rate_ms` (1000/2000/4000), a full slim poll plus reconcile every 30 s that removes rows absent from the response, at most one list request in flight, and a skipped tick instead of a queued overlapping poll, such that a change made on the daemon appears within one interval for each of the three choices (FR-020, FR-021, FR-022, FR-023, FR-027, SC-002)
- [X] T038 [US2] Implement the parallel light `session-get` in `src/transmission/session.rs` reading `download-dir-free-space` and emitting `Event::FreeSpace` for the footer (FR-038)
- [X] T039 [US2] Implement failure handling in `src/transmission/session.rs`: a "Connection lost" banner state for a refresh failure that is not a stale connection, retain the last known rows, retry on the same interval, clear on the next success, and indicate slow synchronization in the status area without blocking the interface (FR-028, FR-029)
- [X] T040 [US2] Implement filtering and search in `src/state.rs`: predicates applied in the application layer, search as fuzzy display-name matches **unioned** with case-insensitive info-hash substring matches, debounced 150 ms with results settled within a quarter second of typing stopping, and clearing the current selection when the status/label/tracker filter changes (FR-047, FR-048, FR-052, SC-011)
- [X] T041 [US2] Implement `src/ui/sidebar.rs`: status filters with live counts; a Labels section only when the daemon reports at least one label ("No label" plus each label, chips using a stable hue from the label string unless overridden); a Trackers section using the registrable-host reduction regex; and a collapse control persisting `ui.sidebar_collapsed` with the label and tracker lists still reachable when collapsed (FR-050, FR-051, FR-053)
- [X] T042 [US2] Implement `src/ui/table.rs`: windowed rendering of only the rows intersecting the viewport plus 8 overscan rows; the 30-column table with documented default visibility; header-click sort with direction toggle and an active-column marker; per-server column order, visibility, and width persistence; and the `overflow`/`fixed`/`relative` resize modes (FR-040, FR-041, FR-042, FR-043, FR-044)
- [X] T043 [US2] Implement the selection model in `src/ui/table.rs`: click selects one row, modifier-click toggles, shift-click selects the inclusive range from the anchor, select-all selects the filtered set, and arrow keys move or extend the selection while scrolling the target row into view; selection survives refreshes while the torrent exists and is dropped when it disappears; actions apply to the whole selection even when a filter hides some of it (FR-045, FR-046, FR-049)
- [X] T044 [US2] Implement the Availability column in `src/ui/table.rs`: request `availability` only when the column is enabled and only for the visible page of rows, cache the computed percent on the row until the next full reconcile, and display blank for an empty or missing array (FR-025, FR-026); and handle `Command::Availability` in `src/transmission/session.rs`, emitting `Event::Availability` with the generation it was produced under
- [X] T045 [US2] Implement the torrent page layout in `src/ui/torrents.rs`: sidebar, action header, table, docked details slot, and status footer with totals over the filtered rows (download speed, upload speed, downloaded bytes, uploaded bytes) plus `Free: <bytes>` when the session returned free space; empty table with zeroed counts when connected to a daemon with no torrents (FR-038, FR-059)
- [X] T046 [US2] Implement `src/platform/notify.rs`: an operating-system completion notification with title "Torrent Completed!" and the display name, only when `ui.notifications` is on and a poll observes the torrent crossing from incomplete to complete; torrents already complete at connect never notify (FR-039)

**Checkpoint**: User Stories 1 and 2 both work independently.

---

## Phase 5: User Story 3 - Control torrents (Priority: P3)

**Goal**: The user acts on the selection — start, pause, verify, move in the queue, set location, label, speed limits, ratio limit, remove, or remove with data — and pause-all/resume-all act on everything.

**Independent Test**: With a fixture or live daemon and a known selection, trigger each action and confirm the daemon receives the documented instruction, the confirmation rules hold, and the affected rows refresh immediately.

### Tests for User Story 3 ⚠️

- [X] T047 [P] [US3] Extend `tests/rpc_client.rs`: exact action bodies — `torrent-start`, `torrent-stop`, `torrent-verify`, `queue-move-up`, `queue-move-down`, `torrent-remove` **without** `delete-local-data`, `torrent-remove` **with** `"delete-local-data": true`, `torrent-set-location` with `"move": true`, `torrent-set` with `labels`, the speed-limit rules (`downloadLimit`/`downloadLimited`), `seedRatioMode: 1` + `seedRatioLimit`, and the file-priority RPCs; plus pause-all/resume-all omitting `ids` (FR-063, FR-064, FR-065, FR-066, FR-093)

### Implementation for User Story 3

- [X] T048 [US3] Implement action dispatch in `src/transmission/session.rs`: map `TorrentAction` to the documented method and arguments with `ids` as info-hash strings, send one immediate slim refresh for the affected ids after success, and emit `Event::ActionFinished`; an action failure surfaces the notice "Invalid action" / "The action could not be performed because the server responded with a faulty reply" with the raw `result` string going to the log only (FR-063, FR-071, FR-072, SC-003)
- [X] T049 [US3] Implement the action header in `src/ui/torrents.rs`: Start (green), Pause (red), a More menu with Pause All and Resume All that ignore the selection, and a Labels menu (existing labels, a text field for a new label, Clear); every selection-dependent control is disabled when nothing is selected (FR-060, FR-061, FR-062)
- [X] T050 [P] [US3] Implement `src/ui/modals/location.rs`: a path text field plus the server's saved locations, submitting `torrent-set-location` with `move: true` (FR-070)
- [X] T051 [P] [US3] Implement `src/ui/modals/label.rs`: existing labels plus a free-text field, where an empty string clears the labels (FR-073)
- [X] T052 [P] [US3] Implement `src/ui/modals/limits.rs` for speed limits: download and upload fields in KB/s, where zero clears that direction's limit and a blank field leaves it unchanged, sending only the directions the user filled (FR-065)
- [X] T053 [US3] Implement the Set Ratio modal in `src/ui/modals/limits.rs`: a number field (`min=0`, `step=0.01`) that sets `seedRatioMode` to 1 with `seedRatioLimit` (FR-066)
- [X] T054 [P] [US3] Implement `src/ui/modals/confirm.rs`: the delete-with-data confirmation naming one torrent in quotes or "these N torrents", required only when `confirm_torrent_deletion` is on; removing the torrent alone never confirms (FR-067, FR-068)
- [X] T055 [US3] Implement the shared-current-value computation in `src/state.rs` so the location, label, speed-limit, and ratio dialogs show the common value when every selected torrent agrees (FR-069)
- [X] T056 [US3] Implement the modal host in `src/ui/modals/mod.rs` and the menu in `src/ui/menu.rs`: the application menu with macOS app menu, File, Edit, Actions, View, Servers, Window, and Help items and their global shortcuts; when disconnected the action menus are disabled and labelled "No actions available" (FR-055, FR-056, FR-057)
- [X] T057 [US3] Implement the row context menu in `src/ui/table.rs`: right-click selects the row when it is not already selected and then opens the documented menu with its shortcuts (FR-054)

**Checkpoint**: All three stories work independently.

---

## Phase 6: User Story 4 - Add torrents (Priority: P4)

**Goal**: The user adds torrents by drag-and-drop, file picker, pasted magnet or URL, OS magnet link, or watched folder, and can review and adjust the upload before it starts.

**Independent Test**: Add one torrent by each supported entry point and confirm the daemon receives the correct upload (magnet vs. file), that the advanced-options rules decide when the dialog appears, that file selection and per-upload options reach the daemon, and that the source file is removed only when the preference is on and the upload succeeded.

### Tests for User Story 4 ⚠️

- [X] T058 [P] [US4] Write `tests/add_parse.rs`: magnet parsing, bencode `.torrent` parsing via `bendy`, extraction of display name / info hash / total size / announce URLs / file tree, the unchecked-file → index mapping, and the duplicate case (FR-075, FR-077)
- [X] T059 [P] [US4] Extend `tests/rpc_client.rs`: `torrent-add` with `filename` for a magnet or URL and `metainfo` base64 for a file; optional `download-dir`, `labels`, `paused`, `files-unwanted`; `torrent-duplicate` → "Could not add duplicate torrent to transmission" with no follow-up sent; the follow-up `torrent-set` with `peer-limit`, `sequentialDownload` **and** `sequential_download`, `downloadLimit`+`downloadLimited: true`, `uploadLimit`+`uploadLimited: true`; and a missing id → "Transmission did not return the added torrent id" (FR-077, FR-080, FR-081)

### Implementation for User Story 4

- [X] T060 [US4] Implement local metainfo parsing in `src/transmission/map.rs` producing a `MetainfoView` (display name, info hash, total size, announce URLs, file tree) for both magnets and `.torrent` bytes (FR-075)
- [X] T061 [US4] Implement add handling in `src/transmission/session.rs`: send `filename` for a link and `metainfo` base64 for a file; include only the optional arguments that are set; reject duplicates without a follow-up; send the follow-up `torrent-set` and error with "Transmission did not return the added torrent id" when the id is missing; emit `Event::AddFinished`; delete the local `.torrent` file only after a successful file upload and only when `auto_remove_torrents` is on — never a magnet, never after a failure (FR-079, FR-080, FR-081, FR-082)
- [X] T062 [P] [US4] Implement `src/ui/modals/add.rs`: the parsed summary (display name, info hash, total size, announce URLs, file tree); a save-location dropdown ("Default location" plus saved locations plus saving the current path as a location with a path and an icon name); a label dropdown of known labels with Clear; a Start torrent toggle defaulting on; a Sequential download toggle; download and upload limits in KB/s; a peer limit; and a file tree with per-file checkboxes where unchecked files become `files-unwanted`. The dialog must NOT offer rename-on-add, skip-hash-check, or first/last-piece priority (FR-076, FR-141)
- [X] T063 [US4] Implement the dialog-appearance rules in `src/state.rs`: open the dialog when `always_prompt_upload_options` is on, when the user invoked the Advanced command, or when the platform's advanced modifier (Alt on macOS, Shift on Windows/Linux) was held during a drop; otherwise start the upload immediately using the per-server default upload options when enabled, else with start-torrent on and no other overrides (FR-078, FR-079)
- [X] T064 [P] [US4] Implement `src/platform/files.rs`: the operating-system file and folder pickers for `.torrent` files and for the watch folder (FR-128)
- [X] T065 [US4] Implement the add entry points in `src/ui/torrents.rs`: drag-and-drop of `.torrent` files onto the window, the Add Torrent and Add Torrent (Advanced) commands, Paste Torrent URL and Paste Torrent URL (Advanced), and `.torrent` files opened by the operating system through the same path as Add Torrent including the advanced-options rules; clipboard content that is not a `magnet:`/`http:`/`https:` string shows a warning notice and makes no RPC call (FR-074, FR-083, FR-084)
- [X] T066 [US4] Implement the watched-folder watcher in `src/platform/startup.rs`: watch non-recursively for new `*.torrent` files, wait until the file's size is stable for 400 ms, upload once using the same rules as a manual add, ignore files still being written, and never upload the same path twice in one process unless the file was deleted and recreated (FR-085, FR-086)

**Checkpoint**: All four stories work independently.

---

## Phase 7: User Story 5 - Inspect and edit torrent details (Priority: P5)

**Goal**: The user opens the details panel and reads information, inspects and reprioritizes files, watches the swarm, and manages trackers.

**Independent Test**: Open details on a torrent and confirm each view requests only the data it shows, the Info view omits file and peer data, file priority and selection changes reach the daemon, tracker add/edit/remove work, and the panel height survives a restart.

### Tests for User Story 5 ⚠️

- [X] T067 [P] [US5] Extend `tests/rpc_client.rs`: the Info request fields (slim plus the documented additions) and the assertion that it omits `files`, `fileStats`, `peers`, `priorities`, and `wanted`; the Files request (`files`, `fileStats`, `priorities`, `wanted`); the Peers request (`peers`); the Trackers request (`trackerStats`); `trackerAdd`, `trackerReplace: [tracker-id, newUrl]`, and `trackerRemove: [tracker-id]`; and an announce-URL lookup miss → "Transmission tracker was not found" (FR-090, FR-093, FR-096)

### Implementation for User Story 5

- [X] T068 [US5] Implement the details subscription and the tracker commands in `src/transmission/session.rs` and `src/transmission/types.rs`: `DetailsOpen` replaces any previous subscription and starts a dedicated 2 s poll for exactly that hash with only the active view's fields, `DetailsViewChanged` switches the field set, `DetailsClose` cancels it, and `Event::DetailsPayload` carries the generation; plus the `TrackerAdd`/`TrackerEdit`/`TrackerRemove` dispatch, resolving `trackers[].id` by matching the announce URL and reporting "Transmission tracker was not found" when nothing matches (FR-089, FR-090, FR-096)
- [X] T069 [US5] Implement `src/ui/details/mod.rs`: the docked, resizable panel shell (drag the top edge; minimum 160 px, maximum 70% of the window), the Info/Files/Peers/Trackers tabs, the last tab remembered for the session, a Close button, height persisted as `ui.details_height_px`, and "Select a torrent to view its details." when the open torrent disappears (FR-087, FR-088, FR-098, FR-118)
- [X] T070 [P] [US5] Implement `src/ui/details/info.rs`: the five sections (Overview, Transfer, Content, Swarm, Dates) with the documented rows in order, hiding any row whose value is null, multiline magnet link and comment, paths on one line with ellipsis plus a full-string tooltip, and copy-to-clipboard for a field value (FR-091, FR-099)
- [X] T071 [P] [US5] Implement `src/ui/details/files.rs`: the folder tree with size, size-weighted progress, and rolled-up wanted state (checked/unchecked/mixed); the Skip/Low/Normal/High priority control per file, where Skip sends the unwanted-file instruction and no priority value (FR-092, FR-093)
- [X] T072 [P] [US5] Implement `src/ui/details/peers.rs`: address, port, client, progress, speeds, connection direction (Incoming when `isIncoming`, else Outgoing), and flags; the Country column stays blank with no GeoIP database and no network geo service (FR-094)
- [X] T073 [P] [US5] Implement `src/ui/details/trackers.rs`: the documented columns, Add tracker, and per-row edit and remove with removal confirmed; identity is resolved by announce URL and a missing match reports "Transmission tracker was not found" and changes nothing (FR-095, FR-096)
- [X] T074 [US5] Implement the loading and error states in `src/ui/details/mod.rs`: a spinner on the first load of the Files, Peers, and Trackers views, and an inline error carrying the daemon's message when the request fails (FR-097)

**Checkpoint**: All five stories work independently.

---

## Phase 8: User Story 6 - Configure the app (Priority: P6)

**Goal**: Every preference is adjustable and persists — startup behavior, theme, refresh speed, display size, speed units, resize style, compact rows, notifications, close-to-tray, clean names, fixed header, debug mode, updates, source-file removal, upload prompts, deletion confirmation, column layout, label colors, saved locations, and the watch folder.

**Independent Test**: Change each setting, quit, relaunch, and confirm the setting and its visible effect are unchanged, including window bounds and the column layout.

### Tests for User Story 6 ⚠️

- [X] T075 [P] [US6] Extend `tests/settings.rs`: every documented setting round-trips through save and reload, a change applies immediately with the 200 ms text debounce and no save action, the theme resolves for system/light/dark, and per-server column layout plus window bounds survive a restart (FR-103, FR-104, SC-007)

### Implementation for User Story 6

- [X] T076 [US6] Implement `src/ui/settings/mod.rs`: the overlay shell with the sidebar tabs General Settings, Connection, Layout, Servers, Advanced, and About, a footer control that returns to the previous screen, and immediate persistence with no Save button (FR-104, FR-105)
- [ ] T077 [US6] Implement `src/ui/settings/general.rs`: Startup Connection, Theme, System Startup (hidden on Linux), Display Size, Speed Units, Table Resize Style, Synchronization Speed, Magnet Links (hidden on Linux), Compact Listings, Notifications, Run in Background, Clean Names, Fixed Header, Debug Mode, Automatic Updates (`automatic_updates`, default on, persisted per settings-schema.md §3), Delete Torrent Files, Always prompt for upload options, and Confirm torrent data deletion (FR-103)
- [ ] T078 [US6] Implement `src/ui/settings/layout.rs`: a reorderable column list with enable toggles whose order is the table column order, and the explanation that a server is required when none is connected (FR-107)
- [ ] T079 [US6] Implement `src/ui/settings/servers.rs`: the Default toggle, Host, Protocol (lock icon for `https`, open lock for `http`), TLS (showing "Insecure TLS" only when the flag is set), Port, Username, and Actions — Move up (disabled for the first row; the order is the menu radio order), Rename, Disable insecure TLS (shown only when `tls_security` is `insecure`), and Remove (confirms, disconnects if it was active, and deletes the keychain item and the trusted-certificate reference) (FR-108, FR-011)
- [ ] T080 [US6] Implement `src/ui/settings/advanced.rs`: the watch folder (path field, Browse, Clear; empty disables), per-server default upload options (the add-dialog fields minus the file tree), label colors (one row per known label with a chip, Change opening a hue slider 0–359, Reset deleting the override, the empty state "No labels found for this server yet.", and "Connect to a server to manage label colors." with no server), and saved locations (list with remove, Add asking for a path and an icon) (FR-109, FR-110)
- [ ] T081 [US6] Implement `src/ui/settings/about.rs`: the application version from `CARGO_PKG_VERSION`, the build target triple, the Dioxus version compiled in, and the connected Transmission version or "Not connected" (FR-111)
- [ ] T082 [US6] Apply the interface preferences in `src/app.rs` and `src/ui/torrents.rs`: the theme (with `system` following the operating system live), display size, compact rows, and fixed header on the torrent table; and the window title as the application name plus the active profile's name or host when connected (FR-114, FR-115, FR-117)

**Checkpoint**: All six stories work independently.

---

## Phase 9: User Story 7 - Desktop integration (Priority: P7)

**Goal**: rustmission lives as a desktop application — starts at login, hides to the tray, handles magnet links, keeps a single instance, offers certificate trust, checks for updates, and installs from a native package.

**Independent Test**: On macOS and Windows, verify tray behavior, login item, magnet registration and handoff, single-instance forwarding, certificate trust, and the update check; verify the documented Linux exceptions and that packages build.

### Tests for User Story 7 ⚠️

- [ ] T083 [P] [US7] Write `tests/tls.rs` and `tests/update_check.rs`: a trusted certificate is added as an extra root for that server only with verification still on and is never implied by insecure mode, the fingerprint is recorded and the connection is retried once (FR-018); and Check For Updates against a stub HTTP server reports the higher tag while never downloading or replacing the application binary (FR-130)

### Implementation for User Story 7

- [ ] T084 [P] [US7] Implement `src/platform/tray.rs`: the tray icon offering Show and Quit, hiding the window instead of quitting on close when `close_to_tray` is on, quitting on close when it is off, showing the window on icon click, and always exiting on Quit even when close-to-tray is enabled (FR-121, FR-122, FR-123)
- [ ] T085 [US7] Implement `src/platform/magnet.rs`: register and unregister as the operating-system magnet handler on macOS and Windows (control hidden on Linux while still accepting a magnet argument), hold a magnet received while disconnected and add it after the next successful connection in the same process, and forward a magnet or torrent argument from a second instance to the running instance before exiting, so that a magnet opened from the operating system adds a torrent in the running app and the second launch exits (FR-125, FR-126, FR-127, SC-010)
- [ ] T086 [US7] Implement `src/platform/startup.rs`: the login item in "open" or "background" mode on macOS and Windows, with the control hidden on Linux; a background start launches hidden with the tray present and connects per the startup preference (FR-124)
- [ ] T087 [US7] Implement `src/ui/modals/confirm.rs` certificate trust (or a dedicated `src/ui/modals/certificate.rs`): a modal showing the peer certificate's subject, issuer, SHA-256 fingerprint, validity window, and self-signed status, with Cancel and Trust-and-connect; Trust records the fingerprint, adds the certificate as an extra root for that server with verification still on, and retries the connection once without switching the server to insecure TLS (FR-017, FR-018)
- [ ] T088 [US7] Implement `src/platform/mod.rs` browser opening: the project web page for "Learn More" and a release page for the update notice, both in the system browser (FR-129)
- [ ] T089 [US7] Implement the update check in `src/transmission/session.rs` and `src/ui/menu.rs`: `Command::CheckForUpdates` at most once a day when automatic updates are on and on demand from the Help menu, notifying the user of the newer version with a link to its release page and never downloading or replacing the application binary (FR-130)
- [ ] T090 [US7] Configure packaging in `Dioxus.toml` and the bundle scripts: `dx bundle` for macOS, Windows, and Linux in the documented formats, with one application icon derived from `assets/icon.svg` and the repository `LICENSE` (FR-131)

**Checkpoint**: All seven stories work independently.

---

## Phase 10: User Story 8 - Stay light with a large collection (Priority: P8)

**Goal**: With around two thousand torrents, memory stays low, the list stays smooth, and refreshes stay small.

**Independent Test**: Load a fixture of two thousand torrents through the normal path, confirm memory, first-paint, and refresh-application budgets, confirm the list payload stays small and carries no piece or peer data, and confirm only the visible rows exist in the rendered document.

- [ ] T091 [US8] Write `scripts/measure_budgets.sh` and load a 2,000-torrent fixture through the worker to measure, recording every number in `docs/DECISIONS.md`: the release binary under 25 MB before the OS webview, idle RSS connected with 0 torrents under 80 MB, RSS with 2,000 torrents and details closed under 150 MB, first painted frame under 1.0 s warm, snapshot application under 16 ms of main-thread work with no dropped frame, and a routine list payload under 2 MB (FR-132, FR-133, FR-134, FR-135, FR-136, SC-004, SC-005, SC-006)
- [ ] T092 [US8] Write `tests/row_window.rs` asserting the windowing math yields only the viewport rows plus the 8 overscan rows at any list size and scroll offset, and assert in `tests/rpc_client.rs` that a routine list response never contains `pieces` or `peers` (FR-040, FR-136)
- [ ] T093 [US8] Record every measured number in `docs/DECISIONS.md`; where a budget is missed, remove work rather than adding threads or retaining whole response payloads in a cache (FR-137, FR-145)

**Checkpoint**: All eight stories work independently and the budgets are measured and recorded.

---

## Phase 11: Polish & Cross-Cutting Concerns

**Purpose**: Repository-wide verification that spans multiple stories.

- [ ] T094 [P] Run the `specs/001-rustmission-desktop-client/quickstart.md` validation scenarios end to end against a live daemon
- [ ] T095 [P] Make the gate defined in `.github/workflows/ci.yml` green: `cargo test`, `rustfmt`, and `cargo clippy --all-targets -- -D warnings` clean on the library and bins
- [ ] T096 [P] Audit the layer boundaries: `src/ui/` never names `reqwest`, no raw RPC document is held in UI state, `src/persist/` owns all serialization, and `src/platform/` owns every OS-specific call (FR-144)
- [ ] T097 [P] Write `tests/scope_guard.rs` asserting the scope exclusions hold across the tree: no server-type or client-type picker, no built-in torrent engine, no mock or dormant client-plugin abstraction, no rename-on-add / skip-hash-check / first-and-last-piece priority / alternative speed toggle, and no bundled browser engine, Node runtime, or separate renderer process (FR-138, FR-139, FR-140, FR-141, FR-142)
- [ ] T098 [P] Verify the repository contains no copied source, markup, styles, or artwork from the reference implementation, and that `LICENSE` covers this repository only (FR-143, SC-009)
- [ ] T099 [P] Update `README.md` and `docs/`, and confirm every API substitution, added platform dependency, and measured performance result is recorded in `docs/DECISIONS.md` (FR-145, FR-146)
- [ ] T100 [P] Record functional parity for macOS, Windows, and Linux in `docs/platform-parity.md`, listing the documented Linux exceptions (system startup, magnet registration, autostart) and notify-only updates (SC-012)

---

## Dependencies & Execution Order

### Phase Dependencies

- **Setup (Phase 1)**: No dependencies — can start immediately.
- **Foundational (Phase 2)**: Depends on Setup — **BLOCKS all user stories**.
- **User Stories (Phases 3–10)**: All depend on Foundational. They may then proceed in parallel if staffed, or sequentially in priority order P1 → P8.
- **Polish (Phase 11)**: Depends on all desired user stories being complete.

### User Story Dependencies

- **US1 (P1)**: Starts after Foundational. No dependency on other stories. This is the MVP.
- **US2 (P2)**: Starts after Foundational. Consumes the `TorrentRow`/`ListSnapshot` boundary and the footer from US1, but is independently testable against a fixture.
- **US3 (P3)**: Starts after Foundational. Depends on US2 only for the selection model it acts on.
- **US4 (P4)**: Starts after Foundational. Independent of US2/US3 apart from the table it drops onto.
- **US5 (P5)**: Starts after Foundational. Independent of US3/US4 apart from the row it is opened from.
- **US6 (P6)**: Starts after Foundational. The Connection tab shares fields with US1 and the Layout tab needs US2's column table.
- **US7 (P7)**: Starts after Foundational. Independent; the certificate modal is reachable from the US1 connect path.
- **US8 (P8)**: Runs last — it verifies budgets that the earlier stories must already respect.

### Within Each User Story

- Tests (T022/T023, T033/T034, T047, T058/T059, T067, T075, T083) MUST be written and FAIL before their implementation tasks.
- Mapping and formatting before the UI that consumes them (`docs/milestones.md` §Agent rules).
- Models and pure functions before services, services before UI.
- Core implementation before integration.
- Story complete and independently validated before moving to the next priority.

### Parallel Opportunities

- All Setup tasks marked [P] can run in parallel (T002–T006).
- All Foundational tasks marked [P] can run in parallel (T008, T009, T011, T013, T014, T016, T020).
- Once Foundational completes, all eight user stories can start in parallel if capacity allows.
- Test tasks marked [P] within a story can run in parallel.
- Different user stories can be worked on by different developers.

---

## Parallel Example: User Story 1

```bash
# Launch both US1 test tasks together (they must fail first):
Task: "Write tests/rpc_client.rs — URL building, 409 replay, error mapping"
Task: "Extend tests/settings.rs — profile CRUD, single default, keychain cleanup"

# The RPC client and the welcome form are separate files and can proceed together:
Task: "Implement src/transmission/client.rs — reqwest, auth, CSRF, timeouts, TLS"
Task: "Implement src/ui/welcome.rs — the connect form"
```

## Parallel Example: User Story 5

```bash
# The four details views are separate files:
Task: "Implement src/ui/details/info.rs"
Task: "Implement src/ui/details/files.rs"
Task: "Implement src/ui/details/peers.rs"
Task: "Implement src/ui/details/trackers.rs"
```

---

## Implementation Strategy

### MVP First (User Story 1 Only)

1. Complete Phase 1: Setup
2. Complete Phase 2: Foundational (CRITICAL — blocks all stories)
3. Complete Phase 3: User Story 1
4. **STOP and VALIDATE**: run the US1 independent test — connect, read `Transmission <version>` in the footer, relaunch to the same server, and confirm no password in the settings document
5. Demo if ready

### Incremental Delivery

1. Setup + Foundational → the window opens to welcome and survives a restart (M0)
2. US1 → connect works (MVP, M1)
3. US2 → the list monitors and navigates (M2)
4. US3 → control works (M3)
5. US4 → adding works (M4)
6. US5 → details work (M5)
7. US6 → settings are complete (M6)
8. US7 → desktop integration works (M7)
9. US8 → budgets measured and recorded (M8)
10. Each step is gated by the matching section of `docs/acceptance.md` before the next begins.

### Parallel Team Strategy

1. The team completes Setup + Foundational together.
2. Once Foundational is done, and after US1 establishes the worker and footer:
   - Developer A: US2 → US3 (list, then control)
   - Developer B: US4 → US5 (add, then details)
   - Developer C: US6 → US7 (settings, then desktop)
3. US8 is a single shared pass at the end.

---

## Notes

- [P] tasks are different files with no dependency on another incomplete task at the same level.
- The [Story] label maps every task to a user story for traceability.
- Each user story is independently completable and testable.
- Verify the tests fail before implementing.
- Commit after each task or logical group; keep each milestone's diff reviewable.
- Match RPC field names exactly, including `file-count`, `peer-limit`, `sequential_download`, and `download-dir-free-space`.
- Do not add a feature outside `SPEC.md` and `docs/`; write new ideas in `docs/DECISIONS.md` and stop.
- Stop at any checkpoint to validate a story independently.
