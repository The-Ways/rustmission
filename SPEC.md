# rustmission implementation spec

This document is the contract for a coding agent building rustmission. Follow it in order. When a later document conflicts with this file, this file wins.

## Product

rustmission is a desktop remote-control app for a Transmission daemon. The user connects to one or more Transmission RPC endpoints (NAS, seedbox, VPS, or localhost), then adds, monitors, and manages torrents.

Functional source of truth: every user-visible Transmission behavior in Electorrent. Protocol source of truth: the [Transmission RPC specification](https://github.com/transmission/transmission/blob/main/docs/rpc-spec.md). The reference implementation is Electorrent’s Transmission client:

- `Electorrent/src/main/lib/bittorrent/clients/transmission.ts`
- `Electorrent/src/renderer/app/bittorrent/transmission/`
- the shared torrent page, settings, menus, and modals those files drive

Transmission is the only torrent client. Do not add µTorrent, qBittorrent, rTorrent, Deluge, Synology Download Station, aria2, or a mock client. Do not leave a client-plugin interface “for later” unless a milestone explicitly asks for an internal trait. The UI must not offer a client picker.

A Torznab tracker is not a client and does not change that sentence. rustmission may query a tracker for release metadata (Indexers and tracker search, below), but every torrent still enters the daemon through Transmission, and rustmission never downloads a piece itself.

## Indexers and tracker search

rustmission manages its own list of Torznab indexers and searches them from the app. This is Prowlarr’s indexer management and in-app search, implemented against the public Torznab protocol rather than by talking to a Prowlarr server.

- **Indexer management** is a page of its own (`/indexers`): add, edit, enable or disable, reorder by priority, test, and delete a Torznab indexer. A test asks the tracker for its capabilities and shows the title, the limits, and the categories it advertises.
- **Tracker search** is an overlay on top of whichever screen is open: a query, a search type, an optional Torznab category, and one row per release. A row is added to the connected Transmission server through the ordinary add path, so the add dialog, the default upload options, the duplicate warning, and the “queued while disconnected” behaviour all apply unchanged.
- The action header’s “Search torrents…” field keeps filtering the local list only. It never reaches the network.
- Indexer keys live in the OS keychain under the account `indexer:<indexer-id>`, never in the settings document.
- The protocol surface is `t=caps` and `t=search|movie|tvsearch|music|book` with `extended=1`. Cardigann-style per-site scrapers, RSS-per-site feeds, Prowlarr’s own trailer/`newznab` variants, download-client proxying, per-indexer statistics history, and any rate-limit scheduler are out of scope.

## Stack

- Language: Rust, edition 2021 or newer.
- UI: Dioxus **0.7**, desktop target. Tutorial and API baseline: https://dioxuslabs.com/learn/0.7/tutorial/
- Window: the OS webview that Dioxus desktop uses (WKWebView on macOS, WebView2 on Windows, WebKitGTK on Linux). Do not bundle Chromium.
- HTTP: `reqwest` with `rustls`. Do not pull a second HTTP stack.
- Async runtime: `tokio`, owned by a background service. The Dioxus UI reads snapshots; it does not perform RPC on the render path.
- Serialization: `serde` / `serde_json`.
- Secrets: OS keychain via the `keyring` crate. Settings JSON stores a keychain account id, not the password.
- Config directory: the platform config dir (`directories` crate), application id `info.theways.rustmission` or the bundle id chosen in milestone 0.

Pin `dioxus` to the 0.7 line. Use the 0.7 component model:

- `fn main() { dioxus::launch(App); }`
- `#[component] fn Name() -> Element`
- `rsx! { ... }`
- `use_signal`, `use_memo`, `use_resource`, `use_effect`, `spawn`
- `use_context` / `use_context_provider`
- the 0.7 router (`#[derive(Routable, Clone, PartialEq)]`)

Do not use Dioxus 0.4–0.6 patterns (`cx: Scope`, `use_state`, `dioxus_desktop::launch` as the app entry, Fermion-only APIs). If a 0.7 API this spec names has moved, follow the 0.7 desktop guide and record the substitution in `docs/DECISIONS.md`.

## Reading order

1. This file.
2. The [Transmission RPC specification](https://github.com/transmission/transmission/blob/main/docs/rpc-spec.md). Use it for method names, argument types, units, and any field this spec does not redefine.
3. [`docs/architecture.md`](docs/architecture.md)
4. [`docs/transmission.md`](docs/transmission.md)
5. [`docs/ui.md`](docs/ui.md)
6. [`docs/settings.md`](docs/settings.md)
7. [`docs/desktop.md`](docs/desktop.md)
8. [`docs/milestones.md`](docs/milestones.md)
9. [`docs/acceptance.md`](docs/acceptance.md)

When `docs/transmission.md` and the RPC specification disagree, follow `docs/transmission.md` for which calls rustmission makes and how it maps them. Follow the RPC specification for the shape of a call this spec does not spell out. Electorrent is the behavior reference for the UI, not a second protocol.

Implement milestone 0 before feature work. Each milestone ends with its acceptance checks green.

## Non-negotiable constraints

1. **Transmission only.** RPC method names, field names, and units follow the [Transmission RPC specification](https://github.com/transmission/transmission/blob/main/docs/rpc-spec.md). `docs/transmission.md` selects which of those calls rustmission uses and how the UI maps them. A Torznab tracker is a read-only search source; it is not a torrent client and it never receives torrents.
2. **Lightweight.** Release builds must meet the budgets in `docs/architecture.md`. Meet them by doing less work, not by adding caches that retain whole RPC payloads.
3. **Slim list polls.** The recurring torrent list request must not ask for `files`, `fileStats`, `peers`, `pieces`, `priorities`, or `wanted`. Those are detail-panel requests.
4. **Passwords stay in the keychain.**
5. **One process, one window, optional tray.** No Electron main/renderer split, no Node sidecar.
6. **Functional parity, not a Fomantic clone.** Match behavior, shortcuts, and information architecture. Draw a dense custom UI. Do not vendor Fomantic, Semantic UI, Bootstrap, or AngularJS.
7. **No copied Electorrent source.** Reimplement behavior. Electorrent is MIT; rustmission is a separate program. Do not paste TypeScript, HTML, or LESS into this repo.

## Out of scope

- Any torrent daemon other than Transmission.
- A built-in torrent engine. rustmission never downloads pieces itself. It only calls Transmission RPC.
- Cardigann-style per-site scrapers, RSS-per-site feeds, and Prowlarr’s 500-entry tracker catalogue. rustmission implements the Torznab protocol only; a tracker it cannot reach over Torznab is not a supported indexer.
- Electorrent’s Squirrel installer and `electron-updater` pipeline. Updates, if implemented, use the mechanism in `docs/desktop.md`.
- Pixel-matching Electorrent screenshots.
- Plugins, themes beyond light / dark / system, or a web-hosted mode in v1.
- Upload options Transmission’s Electorrent feature flags do not enable: rename-on-add, skip hash check, first-and-last piece priority.

## Defaults that differ from Electorrent on purpose

These are required. They are speed or safety choices, not missing features.

| Topic | Electorrent Transmission behavior | rustmission requirement |
| --- | --- | --- |
| List poll fields | Requests files, peers, pieces, and availability on every poll | Slim list fields. Fetch heavy fields only when a panel or an enabled column needs them |
| Incremental updates | Always full `torrent-get` | Full poll on connect and on demand; between polls use `ids: "recently-active"` plus a periodic full reconcile |
| Password storage | Stored in the settings document | OS keychain |
| Client field | User picks among many clients | Fixed to Transmission. Default path `/transmission/rpc`, default port `9091` |
| UI toolkit | AngularJS + Fomantic, full Chromium | Dioxus 0.7 + OS webview, custom CSS |
| About screen | Shows Node, Chrome, and Electron versions | Shows rustmission version, Rust target, and the connected Transmission version |

## Repository layout the agent must create

```
rustmission/
  Cargo.toml
  Dioxus.toml
  README.md
  SPEC.md
  docs/
  src/
    main.rs
    app.rs
    route.rs
    state.rs
    format.rs
    runtime.rs
    transmission/
      mod.rs
      client.rs
      session.rs
      types.rs
      map.rs
      error.rs
    indexer/
      mod.rs
      client.rs
      session.rs
      types.rs
      map.rs
      error.rs
      catalog.rs
    persist/
      settings.rs
      secrets.rs
      window.rs
    platform/
      mod.rs
      files.rs
      magnet.rs
      notify.rs
      tray.rs
      startup.rs
    ui/
      welcome.rs
      torrents.rs
      table.rs
      sidebar.rs
      details/
      modals/
      settings/
      menu.rs
  assets/
    app.css
  tests/
    transmission_map.rs
    format.rs
    settings.rs
```

Names may move if a module grows, but the boundaries may not: RPC types stay out of `ui/`, UI components do not call `reqwest`, and settings serialization stays in `persist/`.

## Definition of done for the whole app

A user on macOS can:

1. Add a Transmission server and connect with basic auth over HTTP and HTTPS.
2. Trust or reject a self-signed certificate.
3. See the torrent list update on the chosen interval.
4. Search, filter, sort, select, and keyboard-navigate torrents.
5. Start, stop, verify, queue, label, move, limit speed, limit ratio, remove, and delete data.
6. Add a `.torrent` file or magnet, including from drag-and-drop, the file dialog, the clipboard, and the OS magnet protocol.
7. Open details and edit files, peers, and trackers.
8. Change every setting in `docs/settings.md`, quit, relaunch, and see the same settings and window bounds.
9. Stay under the performance budgets with 2,000 torrents.
10. Add a Torznab indexer, test it, search it from the app, and add a release it returns to the connected server.

Windows and Linux must pass the same functional checks, with the platform exceptions in `docs/desktop.md`.
