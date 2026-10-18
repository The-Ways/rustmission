# Implementation Plan: rustmission — Lightweight Desktop Transmission Client

**Branch**: `001-rustmission-desktop-client` | **Date**: 2026-10-14 | **Spec**: [spec.md](./spec.md)

**Input**: Feature specification from `/specs/001-rustmission-desktop-client/spec.md`

**Note**: This template is filled in by the `/speckit-plan` command; its definition describes the execution workflow.

## Summary

Build rustmission: a single-binary desktop remote for a Transmission daemon, written in Rust with a Dioxus 0.7 UI rendered in the operating system's webview. The app connects to one Transmission RPC endpoint at a time, lists and controls torrents, adds torrents from files, magnets, the clipboard, drag-and-drop, and a watched folder, and exposes the full information architecture of the reference implementation (welcome/connect, torrent table with sidebar filters and details panel, settings overlay) without reusing any of its source or assets.

The technical approach is deliberately narrow. One process, one window, an optional tray. A single background worker owns the HTTP client, the CSRF session id, and the request generation; the UI sends commands and renders compact snapshots, never raw RPC documents. Routine list polls carry a fixed 41-field subset and never request file, peer, or piece arrays; deletions are caught by a 30-second full reconcile. Passwords live only in the OS keychain. The table is windowed to the viewport plus 8 overscan rows. The webview is the one already on the machine, so the binary stays small.

The implementation is ordered by the eight milestones in `docs/milestones.md` (M0 shell through M8 budget pass); the milestones are the dependency order, and `docs/acceptance.md` is the per-milestone gate.

## Technical Context

**Language/Version**: Rust 1.99.0 installed (edition 2021; minimum 1.75 required by Dioxus 0.7)

**Primary Dependencies**: dioxus 0.7.10 with the `desktop` feature (OS-webview renderer built on wry 0.53; brings muda menus, tray-icon 0.21, global-hotkey, rfd dialogs transitively); reqwest 0.13.5 with `rustls-tls` and `json`; tokio 1.53.3 (`rt-multi-thread`, `macros`, `sync`, `time`); serde 1.0.229 / serde_json 1.0.154; keyring 4.2.0; directories 6.0.0; thiserror 2.0.21; uuid 1.28.0 (v4 server ids); base64 0.23.1 (metainfo upload); url 2.5.8 and percent-encoding 2.3.2 (magnet and URL handling); semver 1.0.28 (update check); tracing 0.1.44 / tracing-subscriber 0.3.23; open 5.4.4; arboard 3.6.1 (clipboard) or the clipboard API Dioxus 0.7 documents; single-instance 0.3.3; auto-launch 0.6.0; notify-rust 4.18.2; bendy 0.6.1 (bencode parsing of `.torrent` files); fuzzy-matcher 0.3.7 (name search). Dev-dependencies: wiremock 0.6.5 (mock RPC server), tempfile, rustls-pemfile 2.2.0 (certificate inspection tests). tray-icon 0.26.1, rfd 0.17.2, and lava_torrent 0.11.1 are held as fallbacks only if the Dioxus desktop API proves insufficient — any such substitution is recorded in `docs/DECISIONS.md` per the constitution.

**Storage**: Plain files and the OS credential store — no database. `<config dir>/settings.json` (application id `info.theways.rustmission`) holds global settings, the server profiles, the trusted-certificate list, and window bounds; `<config dir>/settings.json.bak` preserves a corrupt document; `<config dir>/certs/<sha256>.pem` holds each trusted certificate; `<config dir>/logs/rustmission.log` is the rotated release log (1 MB, two files). Passwords live only in the OS keychain (service `rustmission`, account `server:<server-id>`).

**Testing**: `cargo test`. Unit tests cover RPC field parsing, the status/percent/name/limit/speed/duration mapping tables, settings merge and corrupt-recovery, URL building, magnet and bencode parsing, filter and sort predicates, and column-layout persistence — all without a daemon. RPC behaviour (409 retry, 401 mapping, action bodies, add/duplicate/follow-up) is tested against wiremock/httpmock, and the protocol-critical bodies are recorded daemon replies in `tests/fixtures/` (provenance in `tests/fixtures/PROVENANCE.md`) that a test may transform but not retype. Daemon-dependent integration tests are opt-in: they live in `tests/live_daemon.rs`, are all `#[ignore]`d so the default `cargo test` stays hermetic, and run against a real daemon through `scripts/live_tests.sh` (`cargo test --test live_daemon -- --ignored --test-threads=1`, credentials from the gitignored `.env`). `rustfmt` and `cargo clippy -- -D warnings` gate the build.

**Target Platform**: Desktop — macOS (primary), Windows, and Linux, rendering through the OS webview (WKWebView, WebView2, WebKitGTK). No bundled Chromium, no Node runtime, no second process. Linux hides the system-startup and magnet-registration controls (and writes no desktop autostart file).

**Project Type**: desktop-app — one binary crate with internal library modules.

**Performance Goals**: release build, window visible, laptop-class machine — stripped binary under 25 MB before the OS webview; idle RSS connected with 0 torrents under 80 MB; RSS with 2,000 torrents and details closed under 150 MB; first painted frame under 1.0 s warm; applying a 2,000-row snapshot under 16 ms of main-thread work with no dropped frame; routine list payload for 2,000 torrents under 2 MB.

**Constraints**: Transmission is the only supported daemon and there is no client picker; recurring list polls must never request `files`, `fileStats`, `peers`, `pieces`, `priorities`, or `wanted`; the UI must never hold a raw RPC document; passwords only in the keychain; TLS verified unless a server explicitly opts into insecure mode; Dioxus pinned to the 0.7 line with the 0.7 component model only; one stylesheet with no runtime CSS-in-JS; one process and one window; `rustfmt` plus `clippy -D warnings` clean; no feature outside `SPEC.md` and `docs/`.

**Scale/Scope**: up to 2,000 torrents in one list; 30 selectable columns; 2 routes plus a settings overlay; 146 functional requirements; roughly 35 source modules across `src/`; 8 milestones; 3 target platforms.

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

| Constitution requirement | How this plan satisfies it | Verdict |
| --- | --- | --- |
| I. Transmission-Only, Protocol-Faithful | Single `src/transmission/` module with one client; no client enum, no client picker, no unused plugin trait. Method names, argument names, and units are taken verbatim from `docs/transmission.md` (including `file-count`, `peer-limit`, `sequential_download`, `download-dir-free-space`); success is only `result == "success"`; HTTP 409 is handled as the CSRF handshake with one retry of the identical body. The four deliberate divergences (slim fields, `recently-active` plus periodic reconcile, keychain passwords, fixed `/transmission/rpc` on port 9091) are implemented as specified. | PASS |
| II. Lightweight by Design | The slim 41-field list is a single constant in `src/transmission/map.rs`; no code path can add heavyweight fields to a list poll. The worker emits `ListSnapshot` with `Vec<TorrentRow>`, so no raw payload crosses the boundary. The table renders viewport plus 8 overscan rows. The poll loop keeps at most one request in flight and skips missed ticks. M8 measures each budget and records the numbers in `docs/DECISIONS.md`; remedies are work removal, not threads or payload caches. | PASS |
| III. Secrets and Transport Safety | `src/persist/secrets.rs` is the only keychain accessor; the settings serializer has no password field, so a password cannot be written. TLS is verified unless `tls_security == "insecure"`; a trusted certificate is added as an extra root for that client only, keeps verification on, and is never implied by insecure mode. Corrupt settings are backed up and reported once. Removing a server deletes the keychain item and the certificate reference. | PASS |
| IV. Strict Layer Boundaries, One Process | `src/ui/` depends on `src/state.rs` and the command channel, never on `reqwest`; `src/transmission/` owns the HTTP client, the CSRF id, and the generation counter; `src/persist/` owns serialization; `src/platform/` owns every OS-specific call. Responses whose generation is stale are dropped before they reach state. One process, one window, optional tray. | PASS |
| V. Independent Reimplementation | No reference source, markup, styles, or artwork is copied; `assets/app.css` and the single icon SVG are authored for this repository. Parity is behavioural (status text, filters, shortcuts, copy). `LICENSE` (MIT) covers this repository only. | PASS |
| Technology and Platform Constraints | Rust edition 2021; Dioxus 0.7.10 desktop with the 0.7 component model (`launch`, `#[component] fn Name() -> Element`, `rsx!`, `use_signal`/`use_memo`/`use_resource`/`use_effect`/`spawn`, `use_context_provider`, `#[derive(Routable, Clone, PartialEq)]`) and no 0.4–0.6 patterns; reqwest + rustls only; tokio owned by the worker; keyring; directories with app id `info.theways.rustmission`; settings merged with defaults; one `assets/app.css` with custom properties and a `data-theme` root attribute; `dx bundle` packaging for the three platforms. | PASS |
| Development Workflow and Quality Gates | Milestones M0–M8 are the implementation order and each milestone's `docs/acceptance.md` checks gate the next. Mapping tests precede the UI that consumes them. Unit tests run without a daemon; daemon integration is optional via `TRANSMISSION_RPC_URL`. `cargo test`, `rustfmt`, and `clippy -D warnings` are required. New ideas go to `docs/DECISIONS.md` and stop. | PASS |

**Initial gate result: PASS — no violations, no complexity to justify.** The Complexity Tracking table is therefore empty by design.

**Post-design re-check (after Phase 1): PASS.** The design artifacts introduce no new process, no new runtime, no heavyweight field on a list poll, no password in a serialized structure, and no copied asset. `data-model.md` keeps `TorrentRow` as the only list-crossing type; `contracts/worker-protocol.md` keeps `reqwest` behind the worker; `contracts/settings-schema.md` contains no credential field; `contracts/ui-contract.md` exposes no client picker and no unsupported upload option. Nothing to justify.

## Project Structure

### Documentation (this feature)

```text
specs/001-rustmission-desktop-client/
├── plan.md              # This file (/speckit-plan command output)
├── research.md          # Phase 0 output (/speckit-plan command)
├── data-model.md        # Phase 1 output (/speckit-plan command)
├── quickstart.md        # Phase 1 output (/speckit-plan command)
├── contracts/           # Phase 1 output (/speckit-plan command)
│   ├── transmission-rpc.md   # Outbound daemon contract (methods, args, fields, errors)
│   ├── worker-protocol.md    # UI <-> TransmissionWorker Command/Event/ListSnapshot contract
│   ├── settings-schema.md    # Persisted settings.json, keychain keys, certificate files
│   └── ui-contract.md        # Routes, screens, columns, shortcuts, notices, states
├── checklists/
│   └── requirements.md  # /speckit-specify output
└── tasks.md             # Phase 2 output (/speckit-tasks command - NOT created by /speckit-plan)
```

### Source Code (repository root)

```text
Cargo.toml                 # single binary crate "rustmission"
Dioxus.toml                # dx configuration: desktop platform, bundle ids, assets
README.md
SPEC.md
LICENSE
docs/                      # architecture, transmission, ui, settings, desktop, milestones, acceptance, DECISIONS
assets/
├── app.css                # the one stylesheet (light/dark custom properties)
└── icon.svg               # single icon source for all platform bundles
src/
├── main.rs                # process entry: single-instance check, logging, worker spawn, dioxus launch
├── app.rs                 # root component, AppState provider, router outlet, notices host
├── route.rs               # #[derive(Routable)] enum: "/" welcome, "/torrents" main window
├── state.rs               # AppState, ConnectionState, Filters, Sort, DetailsState, Notice, selection ops
├── format.rs              # bytes/bits speed, sizes, durations, dates, ratio, ETA, clean-name formatting
├── transmission/
│   ├── mod.rs             # module surface; worker task entry
│   ├── client.rs          # reqwest client, URL building, basic auth, CSRF 409 retry, timeouts, TLS roots
│   ├── session.rs         # worker loop: Command intake, poll scheduling, generation guard, Event emission
│   ├── types.rs           # RPC request/response structs; TorrentRow; ListSnapshot; DetailsPayloads
│   ├── map.rs             # RPC -> TorrentRow mapping, slim field constant, status/bucket predicates
│   └── error.rs           # ErrorKind enum and its user-facing sentences
├── persist/
│   ├── settings.rs        # Settings/Server schema, defaults merge, atomic save, corrupt backup
│   ├── secrets.rs         # keychain get/set/delete for server:<id>
│   └── window.rs          # window bounds capture/restore, off-screen clamping
├── platform/
│   ├── mod.rs             # platform facade selected by cfg
│   ├── files.rs           # file and folder pickers (rfd)
│   ├── magnet.rs          # magnet registration, argument handoff, single-instance forwarding
│   ├── notify.rs          # OS completion notifications
│   ├── tray.rs            # tray icon, Show/Quit, close-to-tray
│   └── startup.rs         # login item (macOS/Windows), watch-folder watcher
└── ui/
    ├── welcome.rs         # connect form
    ├── torrents.rs        # page layout: sidebar, header, table, details, footer
    ├── table.rs           # windowed table, columns, selection, resize, sort, search
    ├── sidebar.rs         # status/label/tracker filters with counts
    ├── details/
    │   ├── mod.rs         # panel shell, tabs, height persistence
    │   ├── info.rs        # sectioned info rows
    │   ├── files.rs       # file tree, selection, priorities
    │   ├── peers.rs       # peer table
    │   └── trackers.rs    # tracker table, add/edit/remove
    ├── modals/
    │   ├── mod.rs         # modal host
    │   ├── add.rs         # add-torrent dialog with file tree
    │   ├── location.rs    # set location
    │   ├── label.rs       # set label
    │   ├── limits.rs      # speed and ratio limits
    │   └── confirm.rs     # delete-with-data confirmation
    ├── settings/
    │   ├── mod.rs         # overlay shell and tab routing
    │   ├── general.rs     # general settings controls
    │   ├── connection.rs  # active/new server form
    │   ├── layout.rs      # column order/visibility editor
    │   ├── servers.rs     # server list and per-row actions
    │   ├── advanced.rs    # watch folder, default upload options, label colors, saved locations
    │   └── about.rs       # versions and target
    └── menu.rs            # native menu bar and keyboard shortcuts
tests/
├── transmission_map.rs    # field mapping, status/bucket predicates, name/limit/speed conversions
├── format.rs              # speed, size, duration, date, ratio, ETA formatting
├── settings.rs            # defaults merge, corrupt backup, column layout, keychain isolation
├── rpc_client.rs          # wiremock: 409 retry, 401 mapping, action bodies, add/follow-up/duplicate
└── add_parse.rs           # magnet and bencode parsing, file selection indexes
```

**Structure Decision**: A single binary crate with an internal library layout, matching the repository layout fixed by `SPEC.md`. One crate keeps the process model honest (one process, one window) and keeps the layer boundaries enforceable by module path rather than by workspace crate boundaries: `transmission/` may not be reached from `ui/`, and `ui/` may not name `reqwest`. `assets/app.css` is the only stylesheet, and `assets/icon.svg` is the single icon source. Tests live in `tests/` as integration tests so they link the crate the way an external consumer would and cannot reach private internals.

## Complexity Tracking

> **Fill ONLY if Constitution Check has violations that must be justified**

| Violation | Why Needed | Simpler Alternative Rejected Because |
|-----------|------------|-------------------------------------|
| _(none)_ | The Constitution Check passes on every principle, so there is nothing to justify. | — |