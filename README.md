# rustmission

A lightweight desktop remote for [Transmission](https://transmissionbt.com). It is a native Rust program with a [Dioxus 0.7](https://dioxuslabs.com/learn/0.7/tutorial/) interface rendered by the operating system's webview: no bundled Chromium, no Node, no Electron, and no daemon other than Transmission.

## What it does

- **Connect** to a Transmission daemon over HTTP or HTTPS with basic auth. Several profiles can be saved; one daemon is monitored at a time. A self-signed certificate can be trusted from the connection-failure prompt and is then used as an additional root for that server only.
- **List and find torrents** in a windowed table (only the visible rows exist in the DOM): fuzzy name search plus info-hash substring matching, status/label/tracker filters, sortable columns, per-server column layout, keyboard navigation, and multi-selection.
- **Search trackers and manage indexers**: add Torznab indexers by preset or by hand, test one to see its name, limits and categories, and search every enabled indexer at once from an overlay — the results dedupe, a tracker that fails is named beside the ones that answered, and Add sends a release through the same add path a magnet does. Indexer keys live in the operating system keychain, never in the settings document.
- **Manage torrents**: start, pause, verify, move in the queue, set location, set label, set speed limits, set ratio limits, pause all / resume all, and remove with or without local data.
- **Inspect a torrent** in the details panel: Info, Files (with per-file priorities and wanted state), Peers, and Trackers (add, edit, remove). Detail fields such as `files` and `peers` are only requested for the open torrent, never on a routine list poll.
- **Add torrents** from `.torrent` files, magnet links, the clipboard, drag-and-drop, and a watched folder, with the documented upload options.
- **Desktop integration**: tray icon with Show/Quit and close-to-tray, single instance (a second launch forwards its magnet or `.torrent` and exits), login item on macOS and Windows, `magnet:` registration for the packaged macOS `.app` and the Windows registry, completion notifications, and an update check that only notifies and opens the release page.
- **Settings** in one JSON document that saves on change: light/dark/system themes, three display sizes, compact rows, fixed header, refresh interval, and more. Passwords are never written to that document; they live in the operating system keychain.

macOS is the primary target. Windows and Linux pass the same functional checks with documented exceptions; per-capability differences are recorded in [`docs/platform-parity.md`](docs/platform-parity.md).

## Requirements

- **Rust 1.89 or newer (edition 2021).** `Cargo.toml` declares
  `rust-version = "1.76"` for the crate's own code, but the pinned
  dependencies in `Cargo.lock` declare higher floors (`notify-rust` 4.18.2 and
  `uuid` 1.28.0 require 1.89; the `dioxus` 0.7.10 crate requires 1.83), so
  build with a current stable toolchain. There is no `rust-toolchain.toml`;
  CI builds with stable.
- **A Transmission daemon with RPC enabled.** The documented default endpoint is
  `http://127.0.0.1:9091/transmission/rpc`.
- **The Dioxus CLI `dx` 0.7 — optional.** `cargo build` and `cargo test` do not
  need it; `dx serve` and `dx bundle` do. Install with
  `cargo install dioxus-cli --version ^0.7`.
- On Linux, the WebKitGTK/GTK development packages the Dioxus desktop shell
  uses; the exact list is in [`.github/workflows/ci.yml`](.github/workflows/ci.yml).

## Build and run

```bash
cargo fetch                            # resolve the pinned dependency set
cargo build                            # debug build
cargo test                             # unit, mock-RPC, TLS, and scope tests (no daemon needed)
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
```

Development window (Dioxus CLI):

```bash
dx serve
```

Packages:

```bash
dx bundle --release                    # current platform, dx defaults
bash scripts/bundle.sh macos|windows|linux|all
```

`scripts/bundle.sh` is the documented packaging path: it always builds with
`--release`, spells out each platform's formats (`.app` + `.dmg`, one 64-bit
NSIS `.exe`, `.deb` + AppImage), installs the `.icns` derived from
`assets/icon.svg` (rasterized with `rsvg-convert`, `magick`, or `sips`), patches
the macOS `.app`'s Info.plist with the `magnet:` and `.torrent` declarations,
ad-hoc signs the `.app` (without which a downloaded copy is refused as damaged),
and rebuilds the `.dmg` from the patched `.app`. It then copies the packages
into `dist/` under the names the release carries, which say which OS and
architecture each one is for - `Rustmission_<version>_macos-arm64.dmg`,
`..._macos-x64.dmg`, `..._windows-x64-setup.exe`. `DRY_RUN=1 bash
scripts/bundle.sh <platform>` prints the plan without running anything, and a
bundle for a platform other than the host is refused on purpose.

Optional — measure the performance budgets (release build; opens two real
windows for about a minute):

```bash
bash scripts/measure_budgets.sh
```

The measured numbers and the three standing budget misses (routine payload
bytes, idle RSS, loaded RSS) are recorded in
[`docs/DECISIONS.md`](docs/DECISIONS.md).

## Releasing

Releases are packaged by GitHub Actions, not on a developer machine, because
each documented format needs its own host and `scripts/bundle.sh` refuses a
foreign one. Pushing a tag that matches `v*` runs
[`.github/workflows/release.yml`](.github/workflows/release.yml), which builds
in parallel:

| Runner | Artefact |
| --- | --- |
| `macos-15` (Apple Silicon) | `Rustmission_<version>_macos-arm64.dmg` |
| `macos-15-intel` (Intel) | `Rustmission_<version>_macos-x64.dmg` |
| `windows-latest` (64-bit) | `Rustmission_<version>_windows-x64-setup.exe` |

Every job installs the prebuilt dioxus-cli `dx` 0.7.10 and then runs
`bash scripts/bundle.sh <platform>`, so a release and a local bundle share one
packaging path. A final job uploads the `.dmg` and `.exe` files plus
`SHA256SUMS.txt` to the GitHub Release and generates its notes.

The workflow can also be run by hand, which creates the tag from the commit it
builds:

```bash
gh workflow run release.yml -f tag=v0.1.0
```

Use a tag that matches `Cargo.toml`: the update check
(`src/transmission/update.rs`) only points at a release whose tag is a semver
greater than the running build. The macOS bundles are ad-hoc signed but not
notarized, so Gatekeeper blocks the first launch and the user opens the app
through the right-click → **Open** path (or System Settings → Privacy &
Security). Linux (`.deb` + AppImage) is not part of the release workflow.

## Where settings and data live

Everything sits under the platform config directory for the application id
`info.theways.rustmission` (see
[`contracts/settings-schema.md`](specs/001-rustmission-desktop-client/contracts/settings-schema.md)):

| OS | Directory |
| --- | --- |
| macOS | `~/Library/Application Support/info.theways.rustmission/` |
| Windows | `%APPDATA%\theways\rustmission\config\` |
| Linux | `$XDG_CONFIG_HOME/rustmission/` (default `~/.config/rustmission/`) |

Inside it: `settings.json` (the document), `settings.json.bak` after a corrupt
load, `certs/<fingerprint>.pem` for trusted certificates,
`logs/rustmission.log` in release builds, and `instance.port` for the
single-instance handoff. Passwords are not in the document; they are in the OS
keychain, service `rustmission`, account `server:<server-id>`.

## Documentation map

- [`SPEC.md`](SPEC.md) — the product contract; the document to read first.
- [`specs/001-rustmission-desktop-client/quickstart.md`](specs/001-rustmission-desktop-client/quickstart.md) — the end-to-end validation guide.
- [`docs/`](docs/) — architecture and budgets (`architecture.md`), the RPC
  subset (`transmission.md`), screens and interactions (`ui.md`), settings
  (`settings.md`), desktop integration (`desktop.md`), visual design
  (`design.md`), milestones and acceptance checks, platform parity, and
  `DECISIONS.md` (API substitutions, added platform dependencies, and measured
  performance results).

## License

MIT — see [`LICENSE`](LICENSE). The license covers this repository only;
rustmission is an independent implementation, and no source, markup, styles, or
artwork from any other project is included.
