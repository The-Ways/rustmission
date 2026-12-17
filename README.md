# rustmission

A lightweight desktop remote for [Transmission](https://transmissionbt.com). It is a native Rust program with a [Dioxus 0.7](https://dioxuslabs.com/learn/0.7/tutorial/) interface rendered by the operating system's webview: no bundled Chromium, no Node, no Electron, and no daemon other than Transmission.

![rustmission showing the torrents page with sidebar filters, action header, and torrent table](docs/images/main-window.png)

*The torrents page: sidebar filters, action header, and torrent table.*

## Features

### Connect

Connect to a Transmission daemon over HTTP or HTTPS with basic auth. Several profiles can be saved; one daemon is monitored at a time. A self-signed certificate can be trusted from the connection-failure prompt and is then used as an additional root for that server only.

### Browse and control

- List torrents in a windowed table (only the visible rows exist in the DOM): status/label/tracker filters, sortable columns, per-server column layout, keyboard navigation, and multi-selection.
- Manage torrents: start, pause, verify, move in the queue, set location, set label, set speed limits, set ratio limits, pause all / resume all, and remove with or without local data.

### Inspect

Inspect a torrent in the details panel: Info, Files (with per-file priorities and wanted state), Peers, and Trackers (add, edit, remove). Detail fields such as `files` and `peers` are only requested for the open torrent, never on a routine list poll.

### Add and find

- Add torrents from `.torrent` files, magnet links, the clipboard, drag-and-drop, and a watched folder, with the documented upload options.
- Find torrents with fuzzy name search plus info-hash substring matching.

### Tracker search and indexers

Add Torznab indexers by preset or by hand, test one to see its name, limits and categories, and search every enabled indexer at once from an overlay — the results dedupe, a tracker that fails is named beside the ones that answered, and Add sends a release through the same add path a magnet does. Indexer keys live in the operating system keychain, never in the settings document.

### Desktop integration

Tray icon with Show/Quit and close-to-tray on macOS and Windows; single instance (a second launch forwards its magnet or `.torrent` and exits); login item on macOS and Windows; `magnet:` registration for the packaged macOS `.app` and the Windows registry; completion notifications; and an update check that only notifies and opens the release page.

### Settings and privacy

Settings in one JSON document that saves on change: light/dark/system themes, three display sizes, compact rows, fixed header, refresh interval, and more. Passwords are never written to that document; they live in the operating system keychain. The schema and the files on disk are documented in [`docs/settings.md`](docs/settings.md).

macOS is the primary target. Windows and Linux pass the same functional checks with documented exceptions; per-capability differences are recorded in [`docs/platform-parity.md`](docs/platform-parity.md).

## Install

Download the macOS or Windows build from the [releases page](https://github.com/The-Ways/rustmission/releases). Windows and Linux differences are in [`docs/platform-parity.md`](docs/platform-parity.md), and Linux packages are not part of the release workflow.

To build from source, see [`docs/development.md`](docs/development.md).

## Documentation

Product and user guides:

- [`SPEC.md`](SPEC.md) — the product contract; the document to read first.
- [`docs/ui.md`](docs/ui.md) — screens and interactions.
- [`docs/settings.md`](docs/settings.md) — settings, persistence, and files on disk.
- [`docs/desktop.md`](docs/desktop.md) — desktop integration.
- [`docs/platform-parity.md`](docs/platform-parity.md) — per-capability platform differences.

Technical and developer references:

- [`specs/001-rustmission-desktop-client/quickstart.md`](specs/001-rustmission-desktop-client/quickstart.md) — the end-to-end validation guide.
- [`docs/architecture.md`](docs/architecture.md) — architecture and performance budgets.
- [`docs/development.md`](docs/development.md) — requirements, build and run, packaging, releasing, and performance-budget measurement.
- [`docs/transmission.md`](docs/transmission.md) — the RPC subset.
- [`docs/design.md`](docs/design.md) — visual design.
- [`docs/milestones.md`](docs/milestones.md) and [`docs/acceptance.md`](docs/acceptance.md) — milestones and acceptance checks.
- [`docs/DECISIONS.md`](docs/DECISIONS.md) — API substitutions, added platform dependencies, and measured performance results.

## License

MIT — see [`LICENSE`](LICENSE). The license covers this repository only;
rustmission is an independent implementation, and no source, markup, styles, or
artwork from any other project is included.
