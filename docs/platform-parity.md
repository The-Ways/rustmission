# Platform parity

SC-012 asks the same functional checks to pass on macOS, Windows, and Linux,
with the documented Linux exceptions (system startup and magnet
registration) and notify-only updates. This file records, per capability, what
each platform does and where the three diverge.

Sources: `docs/desktop.md`, `docs/acceptance.md` (M7), FR-121…FR-131, and the
platform gates in `src/platform/*` and `src/ui/settings/general.rs`. A
capability is identical on all three targets unless a divergence is named.

## Linux exceptions

- System startup is hidden (FR-124; `platform::system_startup_supported()` is
  false). No login item is created, and no desktop autostart file is written
  in v1; a distribution package owns autostart.
- Magnet registration is hidden (FR-125;
  `platform::magnet_registration_supported()` is false). No runtime handler
  is registered, but a `magnet:` argument is still accepted if the user
  registers the scheme themselves.
- Updates only notify, on every platform (FR-130); nothing is downloaded or
  replaced.

## Window, tray, and startup

| Capability | macOS | Windows | Linux |
| --- | --- | --- | --- |
| Window | one window; 1100×720 default, 800×500 minimum; restores size, position, maximized, and fullscreen | same | same |
| Close to tray | closing hides the window while `close_to_tray` is on, otherwise it quits | same | same window behaviour; the setting is not platform-gated, but the tray icon it leaves behind is not offered (next row) |
| Tray | offered (`platform::tray::supported()` is true): `platform::tray::use_tray` installs the dioxus-desktop icon with a Show/Quit menu on the secondary button, and a left click shows the window | same | not offered (`platform::tray::supported()` is false): the window is the only surface, and a second launch's `show` handoff is the way back to a hidden one |
| System startup | control shown; login item through `auto-launch`; modes Disabled / Open the window / Run in the background; the background mode passes `--background`, so the window starts hidden with the tray present | control shown; per-user startup entry through `auto-launch`; same modes, and the background mode passes the same `--background` | control hidden; `platform::startup::apply` is a no-op |

## Desktop integration

| Capability | macOS | Windows | Linux |
| --- | --- | --- | --- |
| File pickers | `rfd` native panels: multi-select `.torrent` open, folder pick for the watch folder | native dialogs | `rfd` with the `xdg-portal` backend: dialogs run through the XDG desktop portal |
| Reveal in file manager | `open -R` selects the item in Finder | `explorer /select,` selects the item | opens the containing folder; the item itself is not selected |
| Open links and files | `open` crate → default handler / system browser | same | same |
| Clipboard | `arboard`; paste reads plain text, info copy writes the field value | same | same |
| Notifications | `notify-rust`; torrent completion only, when notifications are enabled; a delivery failure is ignored, never surfaced | same | same |
| Magnet registration | control shown; macOS has no runtime registration, so the packaged `.app` declares the `magnet:` scheme through `CFBundleURLTypes`, injected by `scripts/bundle.sh` after `dx bundle`; the toggle itself is a no-op, and a `cargo run`/unbundled binary is never registered | control shown; registers or removes `HKCU\Software\Classes\magnet` (`URL:magnet protocol`, `shell\open\command` = `"<exe>" "%1"`) with `reg` at runtime | control hidden; no runtime registration and no bundle declaration; a `magnet:` argument still enters the add path if the user registers the scheme |
| `.torrent` documents | the packaged `.app` declares the `torrent` extension through `CFBundleDocumentTypes`, injected by `scripts/bundle.sh`, so a file opened in Finder arrives as an Apple Event and enters the add path; a `cargo run`/unbundled binary is not registered | no association is written; a `.torrent` path passed as a launch argument enters the add path | no association is written; a `.torrent` path passed as a launch argument enters the add path |
| Single instance | `single-instance` guard named `info.theways.rustmission`; the first process listens on loopback and writes its port to `<config>/instance.port`; a second launch forwards one line — its magnet/URL/`.torrent` path, or the `show` sentinel when it carries nothing — and exits | same | same |
| Certificate trust | trust modal on TLS failure; trusting writes `certs/<sha256>.pem`, keeps verification on, and retries once; insecure TLS is a separate choice | same | same |
| Watched folder | one thread polls the folder every 100 ms; a `.torrent` uploads once its size holds still for 400 ms; subfolders are not followed | same | same |

## Trackers

| Capability | macOS | Windows | Linux |
| --- | --- | --- | --- |
| Indexer manager and tracker search | `/indexers`, its add/edit form, the tracker search overlay, the Trackers menu and the two action-header buttons; no platform gate anywhere | same | same |
| Tracker keys | keychain account `indexer:<id>`, or the shared `indexer-group:<base_url>` for Prowlarr peers, through the same `keyring` build the server passwords use | same | same |
| Tracker HTTP | the shared reqwest/rustls client on the worker runtime; a per-indexer “Allow insecure TLS” choice, and no certificate-trust modal (a tracker's certificate is either accepted by the roots or refused) | same | same |

No row here diverges: the tracker feature is protocol work above the platform layer, and the one
capability it does not have — a pinned certificate for a tracker — is a deliberate limit recorded in
`docs/DECISIONS.md` (2026-10-20) rather than a platform gate.

## Updates

Notify-only on every platform (FR-130): a check runs at most once a day while
`automatic_updates` is on, and on demand from Help → Check For Updates. A
newer release raises an “Update available” notice with its version and release
page; the page opens in the system browser. Nothing is downloaded, and no
platform has an install step in the application — opening the release page is
the install.

## Handoff paths (all platforms)

- A `magnet:` or `.torrent` argument the operating system hands to a launch
  enters the same add path as Paste Torrent URL / Add Torrent, including the
  advanced-options rules.
- While disconnected the source is held and added after the next successful
  connection in the same process (FR-126).
- A second launch opens nothing: it forwards its argument to the running
  instance and exits; with nothing to add it forwards the `show` sentinel,
  which raises the running window (FR-127).

## Menu and modifier divergences

- macOS gets the application submenu (About, Preferences… `Cmd+,`, Services,
  Hide, Quit) and the Window menu’s Zoom / Bring All to Front; Windows and
  Linux put Settings… and Exit in the File menu instead.
- Exit (`Ctrl+Q`, Windows/Linux) is a real item that closes the window through
  the same path the tray’s Quit uses; the macOS application-menu Quit (`Cmd+Q`)
  is the native predefined item. Both leave the process for real, even while
  close-to-tray is on (the predefined Quit item is unsupported on Linux).
- Add Torrent (Advanced) is `Cmd+Alt+O` on macOS and `CmdOrCtrl+Shift+O`
  elsewhere; full screen is `Ctrl+Cmd+F` on macOS and `F11` elsewhere.
- The advanced-options modifier during drag-and-drop or paste is Alt on macOS
  and Shift on Windows and Linux.

## Packaging

| macOS | Windows | Linux |
| --- | --- | --- |
| `.app` and `.dmg`, bundle id `info.theways.rustmission`; after `dx bundle`, `scripts/bundle.sh` installs the `.icns` and injects the `magnet:` and `.torrent` declarations into the `.app`'s Info.plist, then rebuilds the `.dmg` from the patched `.app` | NSIS or MSI, 64-bit | `.deb` and AppImage |

All bundles use the single source icon `assets/icon.svg` (FR-131); the macOS
`.icns` is exported from it by `scripts/bundle.sh` at packaging time.

## Platform dependencies

| Dependency | Role | Targets |
| --- | --- | --- |
| `rfd` (`xdg-portal`) | file and folder pickers | all; the portal backend applies on Linux |
| `auto-launch` | login item | macOS and Windows (gated by `startup::supported()`) |
| `notify-rust` | OS notifications | all |
| `single-instance` | one running process | all |
| `arboard` | clipboard | all |
| `open` | default handler and browser links | all |

## Verification

Run the M7 checks in `docs/acceptance.md` on each target. The Linux run
expects the tray, login item, and magnet registration to be absent instead:
the System Startup and Magnet Links controls are hidden, no autostart file
appears, and updates still only notify. On macOS, a check that opens a
`magnet:` link or a `.torrent` from the OS must run against the packaged
`.app` (`scripts/bundle.sh`), because the declarations live in the bundle’s
Info.plist; a `cargo run`/unbundled binary is not registered as a handler.
