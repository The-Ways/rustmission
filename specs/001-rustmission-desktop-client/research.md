# Phase 0 Research: rustmission

**Feature**: rustmission — Lightweight Desktop Transmission Client | **Branch**: `001-rustmission-desktop-client` | **Date**: 2026-10-14

Every entry resolves a Technical Context unknown or a dependency/integration choice. There are no remaining `NEEDS CLARIFICATION` items: the specification, the constitution, and `docs/` fix the behaviour, so research only had to settle how to build it with the pinned stack.

## R1. UI framework and component model

- **Decision**: Dioxus **0.7.10** with the `desktop` feature, using only the 0.7 API surface — `dioxus::launch(App)`, `#[component] fn Name() -> Element`, `rsx!`, `use_signal` / `use_memo` / `use_resource` / `use_effect` / `spawn`, `use_context_provider` / `use_context`, and the 0.7 router via `#[derive(Routable, Clone, PartialEq)]`.
- **Rationale**: The constitution pins the 0.7 line and forbids 0.4–0.6 patterns. 0.7.10 is the current 0.7 patch on crates.io (docs.rs crate page dated 07 October 2026), so it is the stable line to target; the crate's overall latest is `0.8.0-alpha.1`, which is a pre-release and therefore out of bounds. Dioxus desktop renders through the OS webview via wry 0.53, which is exactly the "no bundled Chromium" requirement.
- **Alternatives considered**: Dioxus 0.8 alpha (rejected — pre-release, and the constitution pins 0.7); Dioxus Native/Blitz (rejected — the constitution requires the OS webview); a plain `wry` or `tao` app without Dioxus (rejected — the constitution names Dioxus 0.7).

## R2. Router

- **Decision**: `dioxus-router` 0.7 with a two-variant `Routable` enum — `#[route("/")]` welcome and `#[route("/torrents")]` main window. The settings screen is **not** a route; it is an overlay layer rendered above whichever route is active.
- **Rationale**: The constitution mandates the 0.7 router and `#[derive(Routable, Clone, PartialEq)]`; `docs/ui.md` states settings is a layer over either route, and keeping it out of the route table is what makes "return to the previous screen" trivial (drop the layer).
- **Alternatives considered**: Conditional rendering without a router (rejected — constitution requires the router); settings as a third route (rejected — breaks the documented back behaviour and the "overlay" requirement).

## R3. Window configuration and bounds

- **Decision**: Configure the window through `dioxus::desktop::Config` (window title, initial size 1100×720, minimum 800×500, icon) and drive runtime changes through the `use_window` hook. Persist bounds through `src/persist/window.rs`: capture on resize/move, debounce 400 ms, and also capture on close; on restore, clamp to a visible display and centre when the saved position falls outside every monitor.
- **Rationale**: `Config` plus `use_window` is the documented 0.7 low-level path for wry control, so no extra windowing crate is needed. Clamping must be explicit because a saved position can reference a monitor that is no longer attached.
- **Alternatives considered**: `tao` directly (rejected — dioxus-desktop already owns the event loop); skipping clamping (rejected — an off-screen window is unrecoverable for the user).

## R4. Menus, tray, dialogs, and notifications

- **Decision**: Use the Dioxus desktop stack first. `dioxus-desktop` 0.7.10 already depends on `muda` 0.17 (menus), `tray-icon` 0.21 (system tray), `global-hotkey` 0.7, and `rfd` 0.17.2 (file/folder dialogs), and `Config` exposes menubar configuration, so the native menu bar, the tray with Show/Quit, and the file/folder pickers are configured through Dioxus itself. Add `notify-rust` 4.18.2 for **OS** completion notifications only, because Dioxus 0.7's toast capability is in-app and does not produce system notifications. If any of these proves insufficient during M7, add `tray-icon` 0.26.1 or `rfd` 0.17.2 directly and record the substitution in `docs/DECISIONS.md`.
- **Rationale**: The constitution requires recording any added platform crate or API substitution; starting with the transitively available APIs minimises both the dependency surface and the number of decisions to record. `docs/desktop.md` itself says to use a dedicated crate only if Dioxus 0.7 lacks the API.
- **Alternatives considered**: Adding `tray-icon`, `muda`, and `rfd` as direct dependencies up front (rejected — duplicates versions Dioxus already links and risks two tray/menu owners); `notify-rust` avoided entirely (rejected — the spec requires an OS notification on completion).

## R5. Virtualized torrent table

- **Decision**: Hand-roll the window rather than add a virtualization crate. Structure: a scroll container holding a top spacer of `first_visible_row × row_height`, the rendered rows, and a bottom spacer for the remainder. Row height is a constant derived from the density setting (compact/normal and small/normal/large text). The visible range is tracked from `onvisible` on the rendered rows (each row reports when it crosses the container's clip rect), with a `document::eval` scroll listener as the fallback if row-level visibility proves unreliable. Render viewport rows plus 8 rows of overscan.
- **Rationale**: The constitution fixes the requirement (viewport plus 8 overscan) and nothing more, so a dependency is not justified. A reported 0.7 constraint — element-level scroll events are unreliable in the webview renderer, so windowing should be driven from `onvisible` on rendered rows rather than `onscroll` — shapes the choice of mechanism; M2 verifies it against the real renderer and records the outcome.
- **Alternatives considered**: `dioxus-lazy` (community virtualized components; rejected — extra dependency for a well-bounded 40-line algorithm, and its maintenance lags the 0.7 line); rendering all rows (rejected — violates the budget and the constitution).

## R6. HTTP client, TLS, and the CSRF handshake

- **Decision**: One `reqwest::Client` built inside the worker with `rustls-tls` and `json`. Basic auth is attached per request from the keychain value. The `X-Transmission-Session-Id` header is held in worker state; a 409 response stores the returned header and retries the identical body **once**. Connect timeout 10 s, other requests 30 s. TLS is verified by default; `tls_security: "insecure"` sets `danger_accept_invalid_certs` for that server's client. A trusted certificate is loaded from `certs/<sha256>.pem` and installed as an **additional root** for that server's client via a custom rustls `ClientConfig` with a root store that contains the platform roots plus that PEM, keeping verification on.
- **Rationale**: reqwest + rustls is mandated and is the only HTTP stack in the process. "Extra root, verification still on" is precisely what principle III requires and is what distinguishes trusting a certificate from disabling verification; building the client per server also gives the correct lifetime for a per-server trust decision.
- **Alternatives considered**: Disabling verification when a certificate is trusted (rejected — forbidden by principle III); a second HTTP stack for certificate fetching (rejected — forbidden); a global client with a mutable root store (rejected — trust decisions are per server).

## R7. Worker/UI boundary

- **Decision**: A tokio multi-thread runtime owned by `TransmissionWorker`, started once from `main`. The UI holds a `Command` sender and a `use_resource`-driven `Event` receiver; the worker holds the HTTP client, the session id, and a monotonically increasing connection generation. Every response is stamped with the generation it was issued under; responses whose generation no longer matches are dropped before reaching state. The worker emits `ListSnapshot { generation, full, rows, removed, free_disk_space, version }` and `DetailsPayload` values; raw RPC documents never leave `src/transmission/`.
- **Rationale**: Principle IV makes the worker the sole owner of the client, the CSRF id, and the in-flight generation, and makes the snapshot the only list-crossing type — both are structural decisions, not optimisations. The generation guard is also how a server switch produces "show nothing stale".
- **Alternatives considered**: RPC calls from `use_resource` inside components (rejected — forbidden by principle IV); sending `serde_json::Value` to the UI (rejected — forbidden by principle II); one worker task per request (rejected — loses the single-in-flight-list invariant).

## R8. Poll scheduling

- **Decision**: A single `tokio::select!` loop with a `tokio::time::interval` at `refresh_rate_ms` and a second timer for the 30-second full reconcile. The loop awaits the in-flight list request before taking the next tick, so a missed tick is dropped rather than queued; at most one list request is ever in flight. A details subscription (2 s, one hash) is a separate command-driven loop that is cancelled when the panel closes. Mutations trigger an immediate targeted refresh.
- **Rationale**: This is the only shape that satisfies "at most one in flight, skip missed ticks" without a queue that can grow unboundedly. Separating the details loop keeps the heavy fields off the list path.
- **Alternatives considered**: `spawn` per tick with a semaphore (rejected — permits overlap and makes skip semantics implicit); a channel of ticks (rejected — a queue is exactly the overlap the spec forbids).

## R9. Settings storage, merge, and corrupt recovery

- **Decision**: `src/persist/settings.rs` owns a `Settings` struct whose every field is `#[serde(default = "...")]`; deserialisation therefore merges with defaults and `#[serde(deny_unknown_fields)]` is **not** used, so unknown keys are ignored. Saves are atomic: write `settings.json.tmp`, then rename over `settings.json`. A parse failure moves the file to `settings.json.bak`, loads defaults, and raises one toast. There is no password field anywhere in the schema.
- **Rationale**: `serde(default)` gives the documented merge semantics for free and keeps forward compatibility with settings written by a newer build. Atomic rename avoids a truncated file if the process dies mid-write. Omitting a password field is the structural half of principle III — a value that has no field cannot be serialized by accident.
- **Alternatives considered**: A hand-written merge over `serde_json::Value` (rejected — more code, same result); `deny_unknown_fields` (rejected — breaks the "ignore unknown keys" rule); `confy`/`figment` (rejected — extra dependency for a 200-line module).

## R10. Passwords in the keychain

- **Decision**: `keyring` 4.2.0 with service `rustmission` and account `server:<server-id>`. `src/persist/secrets.rs` exposes `get/set/delete` and is the only module that names `keyring`. Removing a server deletes its entry; the "remove" path also drops the trusted-certificate reference. A keychain failure surfaces as a connection error, never as a settings write.
- **Rationale**: Mandated by principle III, and the account format is fixed by `docs/settings.md`. Isolating the crate in one module is what makes the rule reviewable.
- **Alternatives considered**: An encrypted file (rejected — the OS store is mandated); storing the password in memory only (rejected — the spec requires reconnect after relaunch).

## R11. Configuration directory

- **Decision**: `directories` 6.0.0 `ProjectDirs::from("info", "theways", "rustmission")` for `settings.json`, `certs/`, and `logs/`; the application id `info.theways.rustmission` is also used as the macOS bundle identifier in `Dioxus.toml`.
- **Rationale**: Mandated, and one identifier for both the config directory and the bundle keeps the app's on-disk identity consistent.
- **Alternatives considered**: `dirs` (rejected — the constitution names `directories`); a directory beside the executable (rejected — not per-user and not writable on macOS/Windows in the standard install location).

## R12. Bencode, magnet, and clipboard parsing

- **Decision**: Parse `.torrent` files with `bendy` 0.6.1 into a small local view (name, info hash, total size, announce URLs, file list with lengths) — enough for the add dialog and nothing more. Parse magnets with `url` 2.5.8 by reading the `xt` (info hash, hex or base32), `dn` (display name), and repeated `tr` (announce) parameters. Compute the info hash by SHA-1 over the bencoded `info` dictionary. Accept clipboard text only when it starts with `magnet:`, `http:`, or `https:`; otherwise warn and send no RPC. Copy/paste of torrent URLs uses `arboard` 3.6.1 (or the clipboard API Dioxus 0.7 documents).
- **Rationale**: The add dialog needs only a summary, so a full torrent model (`lava_torrent`) is unnecessary weight and an extra dependency; `bendy` is a small, focused bencode parser. Magnet parameters are plain URL query parsing, so a dedicated magnet crate adds nothing. The clipboard prefix check is the guard that keeps a stray paste from reaching the daemon.
- **Alternatives considered**: `lava_torrent` 0.11.1 (rejected as the primary path — larger model than the dialog needs; retained as a fallback if `bendy` cannot expose the raw `info` dictionary for hashing); `magnet-url` (rejected — trivial to do with `url`); shelling out to the platform clipboard tool (rejected — no process spawning, and `arboard` is cross-platform).

## R13. Search matching

- **Decision**: `fuzzy-matcher` 0.3.7 `SkimMatcherV2` over the display name, unioned with a case-insensitive `contains` on the info-hash string, evaluated in Rust inside a `use_memo`, with a 150 ms debounce on the search signal.
- **Rationale**: The spec asks for fuzzy name matching plus info-hash substring matching as a union, computed in the application layer, not in the DOM. `fuzzy-matcher` is small and dependency-light, and a memo over the filtered id list keeps it off the render path.
- **Alternatives considered**: `nucleo-matcher` 0.3.1 (rejected — built for interactive multi-threaded streaming; more machinery than a 2,000-row filter needs); a hand-written subsequence matcher (rejected — `fuzzy-matcher` is battle-tested and the scoring quality matters for perceived search); filtering in the DOM (rejected — forbidden by the spec).

## R14. Single instance and magnet handoff

- **Decision**: `single-instance` 0.3.3, initialised before the UI starts. A second launch forwards its `magnet:` or `.torrent` argument to the running instance and exits. A magnet received while disconnected is held in memory and added after the next successful connect in the same process.
- **Rationale**: The spec requires exactly this forward-and-exit behaviour, and the crate implements the local-socket mechanism `docs/desktop.md` describes without hand-rolling IPC. Holding a disconnected magnet in memory (rather than queueing it on disk) matches the documented "same process" lifetime.
- **Alternatives considered**: A hand-rolled Unix domain socket / named pipe in the config directory (rejected — platform-specific code and error handling for no benefit); `tauri-plugin-single-instance` (rejected — Tauri-specific); persisting the pending magnet to disk (rejected — the spec scopes the hold to the process).

## R15. Login item and OS integration

- **Decision**: `auto-launch` 0.6.0 for the login item on macOS and Windows, with the `background` mode implemented by passing a launch argument that starts hidden with the tray and then connects. The control is hidden on Linux. Magnet protocol registration is implemented per platform (LaunchServices on macOS, the registry on Windows) and hidden on Linux, which still accepts a `magnet:` argument if the user registers it themselves. Links open through `open` 5.4.4.
- **Rationale**: `auto-launch` covers the two supported platforms with one API and the "open" vs "background" distinction is a launch argument rather than a different mechanism, which keeps `src/platform/startup.rs` small. Hiding the controls on Linux is a spec requirement, not a limitation to work around.
- **Alternatives considered**: `SMAppService` plus a Windows Run-key write by hand (rejected — more platform code than the crate, and `auto-launch` already wraps both); `auto-launch` on Linux too (rejected — the spec hides the control).

## R16. Logging and rotation

- **Decision**: `tracing` 0.1.44 with `tracing-subscriber` 0.3.23. Debug builds log to stderr. Release builds log warnings and errors to `<config dir>/logs/rustmission.log` through a small custom rotating writer that checks the file size on write and rotates at 1 MB, keeping two files. `debug_mode` raises the level to info and enables the webview devtools shortcut; it changes nothing about RPC behaviour.
- **Rationale**: `tracing-appender` rotates by time (daily/hourly), not by size, so it cannot express "1 MB, two files"; a ~60-line writer behind `tracing_subscriber::fmt::MakeWriter` expresses it exactly and avoids a dependency that does not fit. Keeping `debug_mode` away from RPC paths is a spec requirement.
- **Alternatives considered**: `tracing-appender` with daily rotation (rejected — wrong rotation axis); `log` + `env_logger` (rejected — `tracing` is already in the tree via Dioxus); no rotation (rejected — the spec requires it).

## R17. Testing RPC behaviour without a daemon

- **Decision**: `wiremock` 0.6.5 as the dev-dependency for RPC tests: assert the exact method and argument bodies for every action, the 409-then-retry sequence, the 401 mapping, the duplicate-torrent path, and the add follow-up. Mapping and formatting tests are pure functions with no server. Daemon-dependent tests are gated by `TRANSMISSION_RPC_URL` and are not part of the default `cargo test` run.
- **Rationale**: The constitution requires mapping tests to run without a daemon and to precede the UI that consumes them, and it makes daemon integration optional. `wiremock` gives request-body assertions, which is what "the daemon received the documented instruction" means in test form.
- **Alternatives considered**: `httpmock` 0.8.3 (rejected — equivalent, but `wiremock`'s matcher API reads better for body assertions); a hand-written `TcpListener` fixture (rejected — reimplements HTTP for no gain); a real daemon in CI (rejected — optional per the constitution).

## R18. Building and packaging

- **Decision**: The Dioxus CLI (`dx`) is **not installed** on this machine and must be installed before any `dx serve` or `dx bundle` step (`cargo install dioxus-cli --version ^0.7`, or the one-line installer `curl https://dioxus.dev/install.sh | sh`). `Dioxus.toml` declares the desktop platform, the bundle identifier `info.theways.rustmission`, the app name, and the asset directory. Packaging is `dx bundle`: macOS `.app` and `.dmg`; Windows NSIS or MSI (64-bit, one installer); Linux `.deb` and AppImage. `assets/icon.svg` is the single icon source and `assets/app.css` is linked with the `asset!` macro.
- **Rationale**: Recording the missing tool up front prevents a milestone from stalling on it. One icon source satisfies principle V and gives the bundler consistent inputs across platforms.
- **Alternatives considered**: `cargo-bundle` (rejected — no webview asset handling); hand-written installers (rejected — `dx bundle` is the documented path and is already required for `dx serve`).

## R19. Measuring the performance budgets

- **Decision**: M8 loads a 2,000-torrent fixture through the real worker path (a mock RPC endpoint serving a generated slim response) in a **release** build with the window visible, then records: RSS via the platform tool (`/usr/bin/time -l` on macOS, `Get-Process`/`tasklist` on Windows, `/proc/<pid>/status` on Linux), stripped binary size via `ls -l` on the release artifact before webview packaging, first-paint time from a process-start timestamp to the first painted frame, and list-apply time from an in-app `Instant` around the snapshot application. All numbers, with the machine description, go into `docs/DECISIONS.md`.
- **Rationale**: The constitution requires measured results in `docs/DECISIONS.md`, and each budget needs a concrete, repeatable measurement rather than an impression. Measuring the binary before webview packaging matches the budget's wording.
- **Alternatives considered**: A benchmark harness crate (rejected — the budgets are process-level, not function-level); estimating from debug builds (rejected — the budgets are explicitly release-only).

## R20. Recorded divergences and substitutions

- **Decision**: Four divergences from the reference implementation are implemented as specified and documented in `docs/DECISIONS.md`: the slim 39-field list, `recently-active` polling with a 30-second full reconcile, keychain password storage, and the fixed `/transmission/rpc` endpoint on port 9091. Any substitution found during implementation (for example a Dioxus API that proves insufficient, or a direct `tray-icon`/`rfd` dependency) is appended there with its rationale, and the work continues rather than expanding scope.
- **Rationale**: The constitution makes `docs/DECISIONS.md` the single place where divergence is legal, and requires that a new idea be recorded and stopped rather than implemented. Fixing the initial four entries now means later readers can distinguish intended divergence from accidental drift.
- **Alternatives considered**: A comment in the code (rejected — not reviewable); a separate divergence document (rejected — the constitution names one file).

## Resolved unknowns

All Technical Context fields are now concrete: language and version (Rust 1.99.0, edition 2021), dependencies with resolved versions (R1–R17), storage (R9–R11), testing (R17), target platform (R3, R4, R15, R18), project type (single desktop binary crate), performance goals (R19), constraints (R1, R6, R7, R12, R20), and scale/scope (spec). No `NEEDS CLARIFICATION` markers remain.
