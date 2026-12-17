# Development

This is the developer home for building, packaging, and releasing rustmission.
The product contract is [`SPEC.md`](../SPEC.md); the feature overview is in the
[README](../README.md).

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
  uses; the exact list is in [`.github/workflows/ci.yml`](../.github/workflows/ci.yml).

## Build and run

This checkout is used offline: run Cargo with `--offline` and do not add
dependencies.

```bash
cargo fetch --offline                    # resolve the pinned dependency set
cargo build --offline                    # debug build
cargo test --offline                     # unit, mock-RPC, TLS, and scope tests (no daemon needed)
cargo clippy --offline --all-targets -- -D warnings
cargo fmt --all -- --check
```

Development window (Dioxus CLI):

```bash
dx serve
```

## Packaging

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

Platform packaging policy lives in
[`docs/desktop.md` §Packaging](desktop.md#packaging).

## Releasing

Releases are packaged by GitHub Actions, not on a developer machine, because
each documented format needs its own host and `scripts/bundle.sh` refuses a
foreign one. Pushing a tag that matches `v*` runs
[`.github/workflows/release.yml`](../.github/workflows/release.yml), which builds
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

## Performance budgets

Optional — measure the performance budgets (release build; opens two real
windows for about a minute):

```bash
bash scripts/measure_budgets.sh
```

The budget targets are in
[`docs/architecture.md` §Performance budgets](architecture.md#performance-budgets).
The measured numbers and the three standing budget misses (routine payload
bytes, idle RSS, loaded RSS) are recorded in
[`docs/DECISIONS.md`](DECISIONS.md).
