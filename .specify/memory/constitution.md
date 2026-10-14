# rustmission Constitution

<!--
SYNC IMPACT REPORT
==================
Version change: (unversioned template scaffold) -> 1.0.0
Bump rationale: Initial ratification. The file was an unmodified Spec Kit scaffold, so
  adopting the project's first binding principles starts semantic versioning at 1.0.0.

Modified principles (placeholder -> adopted name):
  - [PRINCIPLE_1_NAME] -> I. Transmission-Only, Protocol-Faithful
  - [PRINCIPLE_2_NAME] -> II. Lightweight by Design
  - [PRINCIPLE_3_NAME] -> III. Secrets and Transport Safety
  - [PRINCIPLE_4_NAME] -> IV. Strict Layer Boundaries, One Process
  - [PRINCIPLE_5_NAME] -> V. Independent Reimplementation

Added sections:
  - Technology and Platform Constraints (was [SECTION_2_NAME])
  - Development Workflow and Quality Gates (was [SECTION_3_NAME])

Removed sections: none

Deferred TODOs: none

Source material: SPEC.md ("Non-negotiable constraints", "Stack", "Out of scope",
  "Defaults that differ from Electorrent on purpose"), docs/architecture.md,
  docs/acceptance.md, docs/desktop.md, docs/milestones.md, docs/settings.md,
  docs/transmission.md, docs/ui.md.

NOTE: This report is temporary review material. Remove it before committing the
amended constitution.
-->

## Core Principles

### I. Transmission-Only, Protocol-Faithful

Transmission is the only supported server, and its RPC specification is the only protocol.

- Transmission is the only server. rustmission MUST NOT add µTorrent, qBittorrent,
  rTorrent, Deluge, Synology Download Station, aria2, or a mock client, and the UI MUST
  NOT offer a client picker. A client-plugin interface MUST NOT be left "for later"
  unless a milestone explicitly asks for an internal trait.
- RPC method names, argument names, and field units MUST follow the Transmission RPC
  specification. `docs/transmission.md` selects which calls rustmission makes and how the
  UI maps them; where it is silent the RPC specification wins, and where it disagrees
  about a call it defines, `docs/transmission.md` wins.
- Field names MUST be matched exactly, including hyphenated and snake_case variants
  (`file-count`, `peer-limit`, `sequential_download`, `download-dir-free-space`).
- A call succeeds only when `result == "success"`. Any other result string is an error
  and MUST be surfaced.
- HTTP 409 is the CSRF handshake, never a user error: store the returned
  `X-Transmission-Session-Id` and retry the identical body once.
- The deliberate divergences from Electorrent in SPEC.md MUST stay in force: slim list
  fields, `ids: "recently-active"` with a periodic full reconcile, keychain passwords,
  and a fixed Transmission endpoint (path `/transmission/rpc`, port `9091`).

Rationale: one protocol keeps behavior testable directly against the RPC specification,
and refusing a client picker removes an entire axis of untestable surface area.

### II. Lightweight by Design

Lightness is a product requirement measured in release builds, not an aspiration.

- Release builds MUST meet the budgets in `docs/architecture.md`: stripped binary under
  25 MB, idle RSS under 80 MB, RSS under 150 MB at 2,000 torrents, first painted frame
  under 1.0 s warm, under 16 ms of main-thread work to apply a 2,000-row snapshot, and a
  slim list payload preferring under 2 MB.
- Recurring list polls MUST use the slim field list and MUST NOT request `files`,
  `fileStats`, `peers`, `pieces`, `priorities`, or `wanted`. Those are detail-panel or
  enabled-column requests only.
- The UI MUST NOT receive raw RPC documents. The worker emits a compact `TorrentRow`
  snapshot, and the UI MUST NOT clone the raw payload on each keystroke.
- The torrent table MUST be windowed: viewport rows plus 8 rows of overscan.
- At most one list request may be in flight; a missed tick is skipped, never queued.
- When a budget fails, the fix is to remove work. Adding threads or retaining whole RPC
  payloads in a cache MUST NOT be the remedy.

Rationale: the app exists because the reference implementation ships Chromium and pulls
piece and peer arrays on every poll; eroding these budgets erases the reason to build it.

### III. Secrets and Transport Safety

Credentials and trust decisions are explicit, user-visible, and out of the settings document.

- Passwords MUST live in the OS keychain (service `rustmission`, account
  `server:<server-id>`). They MUST NOT be written to `settings.json` or any log.
- TLS MUST be verified unless the server's `tls_security` is explicitly `insecure`. A
  trusted certificate is an additional root for that client only, with verification on.
- A certificate MUST NOT be trusted automatically. Trusting is an explicit user action
  that stores the SHA-256 fingerprint and PEM path and retries the connection once.
- Trusting a certificate MUST NOT flip `tls_security` to `insecure`; insecure TLS is a
  separate explicit action.
- Corrupt settings JSON MUST be moved to `settings.json.bak`, replaced with defaults, and
  reported with a single toast.
- Removing a server MUST delete its keychain item and its trusted-certificate reference.

Rationale: the reference implementation keeps passwords in a plain settings document; the
keychain plus explicit certificate trust is the safety improvement that justifies the fork.

### IV. Strict Layer Boundaries, One Process

One process, one window, and module boundaries that do not blur.

- rustmission MUST be one OS process with one window and an optional tray. There MUST be
  no Electron main/renderer split and no Node sidecar.
- RPC types MUST stay out of `ui/`. UI components MUST NOT call `reqwest`. Settings
  serialization MUST stay in `persist/`. Platform-specific calls MUST stay in `platform/`.
- `TransmissionWorker` is the only owner of the HTTP client, the CSRF session id, and the
  in-flight request generation. The UI exchanges `Command` and `Event` values with it and
  renders snapshots; the render path MUST NOT perform RPC.
- Responses whose generation does not match the current connection MUST be dropped, and a
  server switch MUST show nothing from the stale connection.
- Module names may move as code grows; these boundaries MUST NOT.

Rationale: the boundaries keep the render path free of I/O and let parsing and mapping be
unit-tested without a daemon.

### V. Independent Reimplementation

rustmission reimplements behavior. It is not a port, a skin, or a vendored subset.

- No Electorrent source may be copied. TypeScript, HTML, or LESS MUST NOT be pasted into
  this repository, and Fomantic, Semantic UI, Bootstrap, and AngularJS MUST NOT be vendored.
- Parity is behavioral: status text, filters, shortcuts, information architecture, and
  user-facing copy. Pixel-matching Electorrent screenshots is not a goal.
- Electorrent is the behavior reference for Transmission and the UI. It is not a second
  protocol, and it does not override the RPC specification.
- Electorrent artwork MUST NOT be copied. Icons come from a single source SVG in `assets/`.
- The repository MUST include a `LICENSE` file (MIT unless the owner says otherwise)
  covering this repository only.

Rationale: the reference implementation is MIT, but rustmission is a separate program;
copying its code would make the license and the maintenance story ambiguous.

## Technology and Platform Constraints

- Language: Rust, edition 2021 or newer.
- UI: Dioxus pinned to the 0.7 line, desktop target, using the 0.7 component model
  (`dioxus::launch`, `#[component] fn Name() -> Element`, `rsx!`, `use_signal`/`use_memo`/
  `use_resource`/`use_effect`/`spawn`, `use_context`/`use_context_provider`, and the
  0.7 router via `#[derive(Routable, Clone, PartialEq)]`). Dioxus 0.4-0.6 patterns
  (`cx: Scope`, `use_state`, `dioxus_desktop::launch` as the app entry, Fermion-only APIs)
  MUST NOT be used.
- Window: the OS webview (WKWebView, WebView2, WebKitGTK). Chromium MUST NOT be bundled.
- HTTP: `reqwest` with `rustls`. A second HTTP stack MUST NOT be introduced.
- Async runtime: `tokio`, owned by the background worker. Serialization: `serde` and
  `serde_json`. Secrets: the `keyring` crate. Config directory: the platform config dir
  via the `directories` crate, application id `info.theways.rustmission`.
- Settings live at `<config dir>/settings.json`, merged with defaults on load: missing keys
  take the default, unknown keys are ignored, and window bounds live under `window`.
- CSS: one stylesheet, `assets/app.css`, with light and dark themes via custom properties
  and a `data-theme` root attribute. Runtime CSS-in-JS MUST NOT be used.
- Out of scope for v1: any torrent daemon other than Transmission, a built-in torrent
  engine, the Squirrel/electron-updater pipeline, pixel-matching screenshots, plugins,
  themes beyond light/dark/system, a web-hosted mode, rename-on-add, skip-hash-check,
  first-and-last-piece priority, and the alternative speed toggle.
- Platform exceptions: Linux hides system startup, magnet registration, and desktop
  autostart (it still accepts a `magnet:` argument). Updates only notify and open the
  release page; the binary MUST NOT be downloaded or replaced in v1.
- Packaging uses `dx bundle`: macOS `.app` and `.dmg`, Windows NSIS or MSI (64-bit,
  one installer), Linux `.deb` and AppImage.

## Development Workflow and Quality Gates

- Implement milestones in order, M0 through M8. A milestone MUST NOT start before the
  previous milestone's checks in `docs/acceptance.md` pass, and each milestone's diff
  MUST stay reviewable.
- Every milestone ends with its acceptance checks green. Unit tests for parsing and mapping
  MUST run without a daemon. Daemon-dependent integration tests are optional and gated by
  `TRANSMISSION_RPC_URL`.
- Mapping tests MUST be written before the UI that consumes the mapping.
- `cargo test` MUST pass. Code MUST be formatted with `rustfmt` and MUST pass
  `clippy -D warnings` on the library and binaries.
- No feature outside `SPEC.md` and `docs/` may be added. New ideas are recorded in
  `docs/DECISIONS.md` and stopped, not implemented.
- Any Dioxus 0.7 API substitution, added platform crate, or measured performance budget
  MUST be recorded in `docs/DECISIONS.md`.
- Reviews MUST verify these principles and the milestone acceptance checks. A principle
  violation is a blocking finding, and complexity beyond the spec MUST be justified.

## Governance

- This constitution supersedes other practices for how work is done. `SPEC.md` remains the
  functional contract for what is built; where this constitution and `SPEC.md` or `docs/`
  conflict, this constitution wins and the conflicting document MUST be amended.
- Amendments are made with `/speckit-constitution`, which resolves the active template,
  writes a Sync Impact Report at the top of this file, and increments the version. The
  Sync Impact Report is temporary review material and MUST be removed before the amended
  constitution is committed.
- Versioning policy: MAJOR for backward-incompatible governance changes or principle
  removal/redefinition; MINOR for a new principle or section, or materially expanded
  guidance; PATCH for clarifications, wording, and non-semantic refinements.
- Compliance review: every change MUST confirm the principles and the milestone acceptance
  checks. Deviations MUST be recorded in `docs/DECISIONS.md` and justified in review.
- Runtime development guidance lives in `SPEC.md` and `docs/`, notably
  `docs/architecture.md`, `docs/acceptance.md`, and `docs/DECISIONS.md`.

**Version**: 1.0.0 | **Ratified**: 2026-10-14 | **Last Amended**: 2026-10-14
