# Desktop integration

Use Dioxus 0.7 desktop APIs first. Where 0.7 does not wrap a platform feature, call a small Rust crate from `platform/` and document it in `docs/DECISIONS.md`.

## Window

Default size 1100×720, minimum 800×500. Restore `window` from settings, including maximized and fullscreen. Clamp restored bounds to a visible display; if the saved origin is off-screen, center the window. Save bounds on move and resize, debounced 400 ms, and on close.

Title: `rustmission` when disconnected, `rustmission — <server name or host>` when connected.

On macOS the title bar is transparent and its text is hidden, and the web view fills the frame: the traffic lights float over the interface's own top row, which reserves their corner. `docs/ui.md` §Window chrome fixes the row; `docs/DECISIONS.md` (2026-10-19) records why the drag and the double click are a JavaScript bridge rather than a window option. The other platforms keep the system title bar.

## Tray

When `close_to_tray` is on, closing the window hides it and leaves a tray icon. Tray menu: Show, Quit. Clicking the icon shows the window. When `close_to_tray` is off, close quits.

`system_startup = background` launches with the window hidden and the tray present, then connects if startup mode says to.

## Login item

macOS: SMAppService or a login item that launches the same binary. `open` shows the window. `background` launches hidden.

Windows: a Run key or a startup shortcut for the current user. Same open vs background behavior.

Linux: hide the control. Do not write a desktop autostart file in v1.

Quitting from the tray or the Quit menu always exits, even if close-to-tray is on.

## Magnet protocol

macOS and Windows: the General settings toggle registers and unregisters rustmission as the handler for `magnet` URLs.

Linux: hide the toggle. The app still accepts a `magnet:?…` argument if the user registers it themselves.

When the OS opens a magnet:

- If a server is connected, run the same add path as Paste Torrent URL.
- If not connected, hold the magnet and add it after the next successful connect in this process.
- A second instance must forward the magnet to the running instance and exit. Use a local socket in the config dir. Electorrent is single-instance; rustmission is too.

`.torrent` files opened from the OS follow the same path as Add Torrent, including the advanced-options rules.

## File dialogs

Add Torrent uses an open panel filtered to `.torrent`, multiple selection allowed. Watch folder uses a directory panel. Implement with `rfd` if Dioxus 0.7 has no dialog API.

## Clipboard

Paste Torrent URL reads plain text. Copy from the info tab copies the field value. Use the crate Dioxus 0.7 documents for clipboard, or `arboard`.

## Notifications

OS notifications for torrent completion only. Request permission on macOS the first time notifications are enabled. In-app toasts are separate and do not depend on OS permission.

## Certificates

On a TLS failure for a server:

1. Fetch the peer certificate without treating it as success.
2. Show a modal: subject common name, issuer common name, SHA-256 fingerprint, valid from, valid to, and whether it is self-signed.
3. Buttons: Cancel, Trust and connect.
4. Trust writes the PEM, stores the fingerprint on the server, and retries connect once.
5. Insecure TLS is a separate explicit action. The certificate modal does not flip `tls_security` to `insecure`. Trusting a cert keeps verification on, with that cert as a root.

Do not trust a certificate automatically.

## Updates

Setting `automatic_updates` defaults to true. On launch, at most once a day, GET the GitHub releases API for `The-Ways/rustmission`. If `tag_name` is a semver greater than `CARGO_PKG_VERSION`, toast “Update available” with the tag and a button that opens the release page. Help → Check For Updates does the same and also toasts “You’re up to date” or the error.

Do not download or replace the binary in v1. Opening the release page is the install step. This avoids an unsigned auto-updater.

## Shell

Learn More and update links open the system browser. Use `open` crate.

## Packaging

Use the Dioxus 0.7 bundler (`dx bundle`).

- macOS: `.app` and `.dmg`. Bundle id `info.theways.rustmission`.
- Windows: NSIS or MSI, one installer, 64-bit.
- Linux: `.deb` and AppImage.

Icons: a single source SVG in `assets/`, exported by the bundler. macOS needs it
rasterized (`rsvg-convert`, `magick`, or `sips`; never `qlmanage`, which renders
a padded thumbnail rather than the image). Do not copy Electorrent's artwork.

`scripts/bundle.sh` stages each package into `dist/` under its release name,
which carries the OS and the architecture:
`Rustmission_<version>_macos-arm64.dmg`, `..._macos-x64.dmg`,
`..._windows-x64-setup.exe`.

Include a `LICENSE` file. Use MIT unless the repository owner says otherwise. Rustmission is an independent implementation; the LICENSE covers this repo only.
