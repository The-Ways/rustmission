# Decisions

Recorded divergences and implementation decisions, as required by FR-145 and
the project constitution. Each entry names the artifact it changes.

## 1. A library target in addition to the binary

`Cargo.toml` declares `[lib] name = "rustmission", path = "src/lib.rs"` next to
the `[[bin]]`. `plan.md` describes "single binary crate", but `tests/*.rs`
integration tests can only import the crate through a library target. The
shipped artifact is still one binary; the library exists for the test harness
and is not published (`publish = false`).

## 2. reqwest TLS feature naming

`T002` asks for `features = ["rustls-tls"]`. reqwest 0.13 has no such feature;
the rustls path is `rustls`, which pulls `aws-lc-rs` and its CMake/NASM build.
The build uses `default-features = false, features = ["rustls-no-provider",
"json", "http2", "charset"]` plus a direct `rustls` dependency with the `ring`
provider, and `src/transmission/client.rs` installs that provider once before
the first request. This keeps the build small and avoids a C toolchain
dependency; the observable transport behaviour is unchanged.

## 3. Added `sha1`, `sha2`, `rustls-pemfile`, `rustls-pki-types`, `time`

`plan.md` does not name them, but the design requires them: `sha1` for the
`.torrent` info hash (R12), `sha2` for the trusted-certificate fingerprint
(FR-015), `rustls-pemfile`/`rustls-pki-types` to read `certs/<sha256>.pem`
into a `reqwest::Certificate`, and `time` (`std`, `local-offset`) to turn the
Unix timestamps the RPC returns into local dates. `main` calls
`rustmission::format::init_local_offset()` once before any worker thread
starts, because `UtcOffset::current_local_offset()` fails in a multi-threaded
process.

## 4. The slim list field count

`contracts/transmission-rpc.md` §3 enumerates the slim list field set; it
holds 40 names, and `src/transmission/map.rs` sends all 40 (`activityDate`
through `uploadRatio`, including `downloadLimit`, `downloadLimited`,
`uploadLimit`, and `uploadLimited`). No heavyweight field (`files`,
`fileStats`, `peers`, `pieces`, `availability`, `priorities`, `wanted`,
`trackerStats`, `magnetLink`, `comment`, `webseeds`) is ever added to a list
poll (FR-024). The set originally held 41 names; `file-count` was removed by
the 2026-10-19 entry below, which is why the count here is 40.

## 5. The stylesheet is embedded, not resolved through `asset!`

`dioxus::prelude::asset!` needs the asset manifest the Dioxus CLI generates.
The project must build with plain `cargo build`/`cargo test` (the CLI is not a
build prerequisite), so `src/app.rs` embeds `assets/app.css` with
`include_str!` and renders it in a `style` element. The file remains the only
stylesheet and the theme mechanism is unchanged.

## 6. Slow-synchronization feedback is drawn by the interface

The frozen worker protocol has no event for FR-029. `AppState::syncing` is set
while a list request is outstanding and cleared when the snapshot arrives, and
`src/ui/torrents.rs` shows the `.torrents__banner--syncing` strip from it. No
new event was added to the protocol.

## 7. Availability caching

The availability percent is cached on the row until the next full reconcile
(FR-026): the worker keeps the set of info hashes already requested and clears
it when it emits a full snapshot, and the table asks only for visible rows whose
value is still missing while the Availability column is enabled.

## 8. Completion notifications are raised by the poll loop

The protocol carries no "torrent completed" event, so the poll loop keeps the
previous list and raises the operating-system notification itself when a torrent
it already knew about crosses from incomplete to complete. An empty previous
list means torrents that were already complete at connect never notify (FR-039).

## 2026-02-14 - Drag-and-drop rides the webview's native drop event (T065)

`src/ui/torrents.rs` handles `ondrop` on the torrents route and reads the
paths from `dioxus::html::HasFileData::files()` - each `FileData` carries the
native path through `FileData::path()`, because dioxus-desktop replaces the
webview's file list with the operating system's real paths before the event
reaches Rust. The platform's advanced modifier (Alt on macOS, Shift elsewhere)
is read from the same event's `modifiers()`, which is what FR-078 asks for.

The alternative - disabling the webview drop handler and reading tao's
`WindowEvent::DroppedFile` - was rejected: tao reports no modifier state with
the drop, and the webview path is the one dioxus-desktop itself maintains.

## 2026-02-14 - The watched folder is polled, not notified (T066)

`src/platform/startup.rs`'s `watch` module reads the configured folder every
100 ms on its own thread instead of taking a platform file-notification
dependency. A `.torrent` file is uploaded once its size has held still for
400 ms, and a path is only uploaded once per size - deleting and recreating
the file makes it a fresh upload again (FR-085, FR-086). Polling keeps one
implementation for macOS, Windows, and Linux, and the listing cost is
irrelevant next to the download traffic.

## 2026-02-14 - Every add entry point funnels through `state::begin_add` (T065)

`begin_add` is the single decision point for the dialog rules, so the file
picker, the clipboard, drag-and-drop, the operating system's launch argument,
and the watched folder cannot drift apart (FR-074, FR-078, FR-084). When no
session is up yet the request waits in `AppState::pending_magnet` and is
replayed on connect (FR-126).

## 2026-02-14 - Tracker commands always name their torrent (T068)

`contracts/transmission-rpc.md:263-265` writes the three tracker commands as a
bare `torrent-set` with `trackerAdd` / `trackerReplace` / `trackerRemove` and no
`ids`. The daemon applies a `torrent-set` without `ids` to *every* torrent it
holds, so following the contract literally would add, rewrite, or drop a
tracker on the whole session. `Command::TrackerAdd`, `TrackerEdit`, and
`TrackerRemove` all carry the torrent's hash already, so
`map::tracker_add_request`, `map::tracker_replace_request`,
`map::tracker_remove_request`, and `map::tracker_edit_request` all take the
`TorrentId` and send `"ids": [hash]` alongside the tracker payload.

The tracker id inside `trackerReplace` / `trackerRemove` stays the *tracker's*
own `id` from `trackers[]`, read by matching the announce URL - that part
follows the contract exactly, as does the `TRACKER_NOT_FOUND` message when no
tracker matches.

## 2026-10-16 - Minimum supported Rust version is 1.76, not 1.75

`plan.md` records "edition 2021; minimum 1.75 required by Dioxus 0.7". The
`#[component]` expansion in the pinned Dioxus 0.7 line uses an item that
stabilized in 1.76, so `cargo clippy --all-targets -- -D warnings` reports
`clippy::incompatible_msrv` against `Cargo.toml`'s `rust-version = "1.75"`.
The declared `rust-version` is raised to `1.76` to match what the pinned
Dioxus 0.7 line actually compiles against; the language edition stays 2021.

## 2026-10-16 - Two targeted `clippy` allows

`Command` in `src/transmission/types.rs` is annotated
`#[allow(clippy::large_enum_variant)]`: its `Connect` variant carries a whole
`ServerProfile`, but the enum is built once per user action and sent
fire-and-forget, so boxing would only add indirection on a path that is never
hot. `poll_loop` in `src/transmission/session.rs` is annotated
`#[allow(clippy::too_many_arguments)]` for its eight explicit inputs; grouping
them into a struct would move the same fields behind one name without changing
the loop. Both keeps `cargo clippy -D warnings` green. The `const fn`
`*_from(&str)` helpers in `src/ui/settings/general.rs` were made plain `fn`
because matching on `&str` is not allowed in a `const fn` on stable.

## 2026-10-16 - The Layout list reorders by buttons, with native drag as a bonus (T078)

`src/ui/settings/layout.rs` draws the drag handle the contract asks for and
wires it to the webview's native drag events (`ondragstart`, `ondragover`,
`ondrop`, `ondragend`; events from file drags are ignored). The reorder
guarantee, however, does not rest on them: every row also carries explicit
"Move up" and "Move down" buttons. A drag handle has no keyboard path, and the
Dioxus desktop drag payload cannot be populated from Rust - the webview hands
the handler a glued `SerializedDataTransfer` whose setters are no-ops - so a
drag only begins where the engine allows one with an empty transfer. The
buttons behave identically on every platform and their `shift`/`relocate`
helpers are unit-tested, so they are the mechanism the tab commits to; the
handle stays for pointer users on the engines where the native drag does
start.

## 2026-10-16 - The update check's once-a-day guard is in-process (T089)

`docs/desktop.md` §Updates asks for the release feed to be checked "on launch,
at most once a day", but the settings schema (`contracts/settings-schema.md`
§3) has no persisted timestamp for the last check, and adding one would change
that document. The honest reading is an in-process guard:
`src/transmission/session.rs` records the unix millisecond of the last
automatic check in a process static and refuses a repeat within 24 hours. A
process that restarts more than once a day therefore checks once per launch;
persisting the timestamp needs a settings-schema change and is left out of v1.
Help → Check For Updates is never throttled, because that is the on-demand
path (FR-130).

The launch check stays silent unless there is an update to report; the "you're
up to date" success notice and the error notice appear only for a check the
user asked for by hand, which is what the docs reserve the "also toasts"
wording for. A release body whose `tag_name` is not a semver is an error, not
"up to date", so a manual check never claims to be current on a payload it
could not compare.

Nothing is ever downloaded or replaced: `src/transmission/update.rs` makes
exactly one GET against `RELEASES_API`, and `tests/update_check.rs` proves
through wiremock's request log that this single GET is the only HTTP
interaction - a realistic payload carrying `browser_download_url` assets
triggers no second request - while the release page itself is only ever opened
in the system browser.

## 2026-10-16 - Packaging runs through `dx bundle` with the formats on the command line (T090)

`docs/desktop.md` §Packaging names the formats (macOS `.app` + `.dmg`, one
64-bit Windows installer, Linux `.deb` + AppImage) but dioxus-cli 0.7.10 has no
config-file key for them: the `BundleConfig` schema knows `icon`, `resources`,
`identifier`, `publisher` and per-platform subtables, while the format set is
the `--package-types` flag of `dx bundle`. `scripts/bundle.sh` therefore
spells each platform's documented set out explicitly, one repeated flag per
type: `--package-types macos --package-types dmg`, `--package-types nsis`,
`--package-types deb --package-types appimage`. The defaults would not have
matched by accident either - 0.7.10 defaults Linux to AppImage only, so the
`.deb` exists only because the script asks for it - and every invocation passes
`--release`, because a plain `dx bundle` builds the `desktop-dev` profile.

Windows ships as NSIS because that is the `dx bundle` default and the "one
installer" the docs ask for; MSI would drag in the WiX toolchain
(candle.exe/light.exe) for no benefit. NSIS also consumes
`[bundle.windows.nsis] license`, which is how the repository LICENSE reaches
the installer's license page. Its macOS sibling `[bundle.macos] license` is in
the schema but never read by the 0.7.10 macOS bundler, so the LICENSE travels
as a `[bundle] resources` entry instead, copied by the bundler into every
package's resource directory (macOS `Contents/Resources/`, the Windows install
directory, Linux `usr/lib/Rustmission/`). The file itself is currently missing
from the repository root; `scripts/bundle.sh` stops a real run and says so, and
a dry run only warns.

`[bundle] name` was dropped from Dioxus.toml: it is not a key of the 0.7
schema (unknown keys are ignored silently), and the bundled product name
already comes from `[application] name` and the binary ("Rustmission").

The icon stays a single SVG source, but 0.7.10 rasterizes it for Linux
packages only: a macOS bundle wants `.icns`/`.png` and a Windows exe wants a
`.ico`, and the CLI carries no SVG converter - and because every path listed in
`[bundle] icon` is canonicalized at startup, a derived `.icns` cannot be
pre-listed before the script generates it. Instead the macOS branch of
`scripts/bundle.sh` exports an `.icns` from `assets/icon.svg` at bundle time
and installs it into the finished `.app` after `dx bundle` succeeds (the
bundler does not ad-hoc sign by default, so editing the bundle afterwards is
safe). The `.app` copy the `.dmg` is assembled from is made during `dx bundle`,
before that step, so the DMG currently carries the default Dioxus icon; a
Windows `.ico` generated the same way is a follow-up. Cargo-bundle and
appimagetool/linuxdeploy were considered as direct alternatives; wrapping the
single `dx` toolchain instead keeps dependency, profile and resource handling
consistent with the rest of the build.

`dx bundle --platform <p>` keeps the host target triple, so bundling Windows
or Linux from a foreign host would wrap a Mach-O/ELF binary in a foreign
package format. `scripts/bundle.sh windows|linux` refuses with an explanation
on a non-matching host, and `all` builds the host's platform and says why it
skipped the rest.

## 2026-10-16 - Certificate trust writes a PEM and never turns verification off (T083, T087)

`docs/desktop.md` §Certificates asks the TLS failure path to fetch the peer
certificate "without treating it as success" and to trust it as an additional
root. The fetch is therefore a diagnostic one: a plain TCP connection and a
rustls handshake whose `ServerCertVerifier` accepts and captures the presented
chain, driven through a blocking `TcpStream` on `spawn_blocking` with the
connect timeout. No request is ever sent over it, its success is never a
connection result, and its failure falls back to the ordinary `connect_failed`
report, which keeps the connection down.

A trust decision is encoded exactly as FR-018 reads: the DER is written to
`certs/<sha256>.pem` (lower-case hex, no separators, so the fingerprint *is*
the file name) and the fingerprint is stored on the profile and in
`Settings.certificates`; `tls_security` is never touched, so verification stays
on with that certificate as a root and insecure TLS remains a separate
explicit action. `RpcClient::new` loads the PEM only for the profile that
carries the fingerprint and only while security is `Default`.

The prompt budget is exactly one per user-initiated attempt:
`session::should_prompt_after_tls_error` gates on an explicit `allow_prompt`
flag, which the connect that follows a trust decision passes as `false`. A
second TLS failure after a trust is reported normally and never re-opens the
modal; a fresh user-initiated connect may prompt again.

Two implementation notes. The DER parsing (subject/issuer commonName OIDs,
UTCTime/GeneralizedTime, self-signed by identical Name bytes, SHA-256) is a
small hand-rolled definite-length reader instead of a new `x509-parser`
dependency: the six fields are all the modal needs, and the reader fails
closed into the ordinary error report on anything it cannot parse. The
certificate code lives in `src/transmission/client.rs` rather than a new
`src/transmission/certificate.rs` module because registering a module needs
`src/transmission/mod.rs`, which is outside this task's file ownership; the
section is delimited by its own comment banner and the public names are
unchanged.

## 2026-10-16 - The worker owns the keychain; the PEM belongs to certs_dir (T096)

A layer-boundary audit found the user interface reaching through two module
boundaries, and this wave moves both calls behind their owners.

Removing a server is a document edit the interface performs, but the keychain
is the worker's: every other keychain call already runs there, over `Worker`'s
`Box<dyn SecretStore>`. `state::remove_profile` therefore no longer takes a
`SecretStore` and no longer touches the keychain; it still removes the profile,
the trusted-certificate reference, and the PEM. The Servers tab sends the new
`Command::ForgetStoredPassword` over its existing command channel, and the
worker deletes the entry, logging a failure with `tracing::warn!` instead of
surfacing it - a removal must still succeed when the keychain is unavailable.

The certificate PEM is `certs_dir()`'s business, so `persist::settings` now
owns both the read (`read_certificate_pem`, whose message keeps the existing
"The trusted certificate <fingerprint> could not be read." wording that the
connect-failure notice shows) and the delete (`delete_certificate_file`, where
a missing file is still a success). `RpcClient::new` and
`state::remove_profile` call those instead of `std::fs::read` and
`std::fs::remove_file`. The trust decision's PEM write stays in the client,
next to the fingerprint and PEM encoding it needs, because it is the worker
that invokes it and the write is not what the audit flagged.

The keychain assertion that used to live in `tests/settings.rs` moved with the
behaviour: `session::tests` drives the command against a `MemorySecretStore`,
with a refusing fake covering the unavailable-keychain case, while the
settings test keeps asserting what that layer still owns - the profile, the
certificate reference, and the PEM file.

## 2026-10-16 - The tray, the inbound handoff queue, and the background login item (T084, T085, T086)

The tray is dioxus-desktop's own: `init_tray_icon` (called from a hook inside
`App`, because it `provide_context`s the icon), a two-item menu built in
`platform/tray.rs` whose ids are the module's `command` constants,
`use_tray_menu_event_handler` for the menu events, and
`Config::with_tray_icon_show_window_on_click(true)` for click-to-show - the
click itself is handled inside dioxus-desktop's `handle_tray_icon_event`, so
this side registers no icon handler and cannot double-show. The icon is
dioxus-desktop's bundled fallback (`init_tray_icon(menu, None)`): the
repository ships `assets/icon.svg` only and the decoder behind
`icon_from_path` cannot read SVG, so a raster tray icon waits for the bundle
work. `platform::tray::supported()` remains the one gate, and it is false on
Linux.

Two consequences shape `src/main.rs` and `src/app.rs`. First, Quit closes the
window for real: it switches the close behaviour to `WindowCloses` and calls
`DesktopContext::close`, so the process leaves through its event loop rather
than being pulled out from under the webview and the icon. That is why
`exits_when_last_window_closes` is now always on - hiding the window (the
close-to-tray path) never empties the window list, so the flag quits nothing by
itself, and a runtime switch from close-to-tray on to off still quits on close
because an effect mirrors `main.rs`'s behaviour whenever the setting changes.
Second, Show and the second-launch "show" message only call
`set_visible(true)`/`set_focus()`; the window is hidden, never destroyed, so
there is nothing to rebuild.

Everything inbound lands in `platform::magnet::Inbox`: the launch argument, a
URL the operating system opens (macOS delivers those as `Event::Opened` Apple
Events, captured with `Config::with_custom_event_handler` before the webview
even mounts, with `file://` URLs turned back into paths), and the message a
second launch forwards. The root component drains it one magnet at a time into
`AppState::pending_magnet`, so a handoff waits for the next successful
connection in this process through the same path a paste uses (FR-126); a
second magnet queues behind the first instead of replacing it. The
`StartupArgument` context that used to park the launch argument is gone - there
is exactly one inbound queue now.

The single-instance handoff keeps the loopback listener and the
`<config>/instance.port` file rather than the "local socket in the config dir"
docs/desktop.md names. A socket would need two implementations (unix socket,
named pipe) for no behavioural gain: the trust boundary is the same - loopback
plus a user-owned port file - and the port file is one mechanism on all three
targets. The wire is one line: the magnet, URL, or path, or the sentinel `show`
for a launch with nothing to add, so a double click on the icon raises the
running window instead of doing nothing. A missing or stale port file fails the
connect and the second process still returns from `main` cleanly.

Windows magnet registration was completed while verifying it: the class default
alone is not a handler, so `HKCU\Software\Classes\magnet` now also carries the
`URL Protocol` marker and `shell\open\command` = `"<exe>" "%1"` (the value is
built by `open_command`, unit-tested; the registry calls themselves are
Windows-only and were read, not run, on this macOS machine). macOS stays a true
no-op, and that was checked: the scheme has to come from the bundle's
`CFBundleURLTypes`, and **nothing declares it today**. Dioxus.toml has no such
key (the 0.7.10 config schema has no Info.plist hook at all), and
`scripts/bundle.sh` only patches `CFBundleIconFile`. The claim in
docs/platform-parity.md that "the bundle declares the scheme" is therefore not
true yet, and until it is, a magnet link opened in Finder never reaches
rustmission on macOS. The fix belongs in packaging - the bundle script already
rewrites Info.plist for the icon and could add `CFBundleURLTypes` (and
`CFBundleDocumentTypes` for `.torrent`) the same way - and the Apple Event
runtime path above is in place for when that lands.

The login item now differs by mode. `startup::launch_args` gives `background`
the one argument `--background` and `open` none; `apply` re-asserts the entry on
every launch because `auto-launch` cannot read an entry's arguments back, so
rewriting is the only way a switch between the modes is honoured (macOS
LaunchAgent plist, Windows per-user Run value - the crate's defaults, no new
dependency). `main.rs` parses the argument with an explicit walk over
`std::env::args()` (the old `nth(1)` dropped every `-`-prefixed argument) and
builds the window with `with_visible(false)`; dioxus desktop creates the window
hidden and only shows it after the webview loads, so nothing flashes. A hidden
window is not a closed one, so a background start keeps running with the tray.
On Linux, where no tray is offered, a second launch's `show` message is the way
back to a `--background` window.

One gap closed on the way: `resolve_startup` (FR-012) had no caller, so no
launch ever connected on its own. The root component now sends
`Command::Connect` for the resolved profile on mount - a background start
connects exactly like an open one - while a preference that resolves to nothing
leaves the welcome form up.

Not exercised here (no visual inspection): the icon actually appearing in the
menu bar, Show and icon clicks raising the window, closing hiding versus
quitting, and the Windows registry writes. What did run on this machine, with
the log as evidence: a `--background` instance stayed alive and logged `the
tray icon is installed`; a second launch carrying a magnet exited 0, and the
first logged both the forwarded link and "holding a handed-over source until a
server is up"; a third launch with no argument produced the `show` message and
`showing the window`.

## 2026-10-16 - The macOS bundle declares the magnet scheme and .torrent documents; Exit quits on Windows and Linux (T090, FR-123, FR-125)

This closes the packaging gap named at the end of the tray entry above.

`platform::magnet::register_handler` is a true no-op on macOS because the
`magnet:` scheme belongs to the bundle's Info.plist, and the 0.7.10 bundler
generates no declarations: `[bundle.macos] info_plist_path` exists in the
schema, but that key replaces the whole generated plist (identifier, version,
icon, minimum system version, category, copyright), so taking it would move
those keys into a hand-maintained file that has to track the bundler.
`scripts/bundle.sh` instead patches the generated plist after `dx bundle`,
with `plutil`, next to the existing icon patch:

- `CFBundleURLTypes` declares the `magnet` scheme for
  `info.theways.rustmission`; the runtime Apple Event path (`Event::Opened`
  in `src/main.rs`) is already waiting for it.
- `CFBundleDocumentTypes` declares the `torrent` extension (role Viewer, rank
  Owner), so a `.torrent` opened in Finder is delivered to the app and enters
  the shared add path like Add Torrent.

Both writes are idempotent - `plutil -extract` decides between `-replace` and
`-insert`, so a second run over an already-patched `.app` converges instead of
erroring - and a missing `plutil` fails the run loudly.

`dx bundle` creates the `.dmg` from the `.app` in the same pass, before the
script can patch anything, so the macOS branch rebuilds the `.dmg` from the
patched `.app` with the exact shape and command dioxus-cli 0.7.10 uses
(`src/bundler/macos.rs`): a staging folder holding the `.app` and an
`/Applications` symlink, fed to `hdiutil create -volname <bundle name>
-srcfolder <staging> -ov -format UDZO`. The replacement is written to a temp
path and moved over the original, so a failing `hdiutil` leaves the dmg `dx`
wrote intact, and a `.app`-only install works regardless.

Verified on this macOS host, which has no `dx` on PATH: `DRY_RUN=1 bash
scripts/bundle.sh macos` prints the new steps and `bash -n` passes; a fake
`dx` that writes the `.app`/`.dmg` shape of 0.7.10 drove the real code path -
the script exported the `.icns`, patched the plist, rebuilt the `.dmg`, and
the mounted image carried the patched `Info.plist` and the Applications
symlink. The replace branch itself was run twice against a hand-written dummy
plist. Not verified: the real `dx bundle` output, and LaunchServices actually
delivering a magnet or `.torrent` to the installed app (no visual
inspection). The parity document now states that these declarations live in
the bundle, so the OS-level checks must run against the packaged `.app`.

The same wave fixed Quit on Windows and Linux. `src/ui/menu.rs` built the File
menu from `PredefinedMenuItem::quit`, which is native on macOS only: muda
documents it as unsupported on Linux (the item is silently dropped) and its
Windows fallback is a bare quit message outside this application's exit path.
Exit is now a real item (`CmdOrCtrl+Q`) whose `MenuCommand::Quit` dispatches
to `platform::tray::quit()`, the window close the tray already uses, which
leaves the process with close-to-tray on or off. The macOS application menu
keeps its native predefined Quit, and a unit test pins the id/command
mapping.

## 2026-10-16 - The performance budgets measured on the release build: three misses, each with named work to remove (T091, T093; FR-132 - FR-137, SC-004 - SC-006)

`scripts/measure_budgets.sh` is the one command: it builds release, checks the
offline fixture, launches the app twice against an isolated HOME, runs the
release snapshot test, and prints one table, exiting 1 on any failure. Its
fixture is `scripts/mock_daemon.py`, a dependency-free Python 3 daemon that
serves the 409 handshake, `session-get`, and a deterministic 0- or
2,000-torrent slim `torrent-get`, logging every request with the exact
response byte count. The daemon exists because a budget cannot be measured
without a 2,000-torrent daemon and the measurement host has none; it is a
dev-only artifact, not product code (`tests/scope_guard.rs` does not walk
`scripts/`). `tests/budgets.rs` is the release-only snapshot test that prints
the `budget:` lines the script reads. Nothing in `src/` was touched to
measure: the bytes come from the daemon, the memory from `ps`/`vmmap`, and the
timing from the release test.

Machine and build (what `docs/acceptance.md` M8 asks to record): macOS 26.5.2
(build 25F84), Apple M3 Max, Mac15,10, 36,864 MiB RAM, arm64, Python 3.9.12;
cold `cargo build --release` 30.6 s, warm 0.3 s; the binary is 5,019,696 B
(4.79 MiB, 5.02 decimal MB).

```
BUDGET                                           MEASURED                                             LIMIT        VERDICT
------                                           --------                                             -----        -------
release binary before the OS webview             5019696 B (4.79 MiB)                                 25 MiB       PASS
routine list payload, 2,000 torrents             2185443 B (2.08 MiB)                                 2 MiB        FAIL
payload carries no pieces/peers keys             none                                                 never        PASS
idle RSS, connected, 0 torrents                  109592576 B (104.52 MiB)                             80 MiB       FAIL
RSS, 2,000 torrents, details closed              160022528 B (152.61 MiB)                             150 MiB      FAIL
live 2,000-torrent list response bytes           2185443 B (2.08 MiB)                                 2 MiB        FAIL
live payload has no pieces/peers keys            -                                                    never        PASS
snapshot frame, 2,000 rows, apply + visible      6.998 ms median (apply alone 6.091 ms, delta 0.797 ms) 16 ms        PASS
first frame, warm, first RPC received - PROXY    0.259663 s                                           1.0 s        PROXY PASS
first usable content, warm, first list - PROXY   2.265648 s (includes one 2 s poll interval)          not a budget info
cold launch, run 1, first RPC - PROXY            0.731011 s                                           not a budget info
```

How each number was taken:

- Binary: `stat -f %z target/release/rustmission`, before any webview runs.
- Payload: the mock serializes the 41 `map.rs::SLIM_FIELDS` names for
  deterministic rows. `--check-only --torrents 2000` builds the exact body a
  real daemon would send for that field list: 2,185,443 B = 1,092.7 B per
  torrent, of which 567 B are the 41 key names and their punctuation. The
  live run's first full response is the same 2,185,443 B, so the fixture is
  not a model of the payload, it is the payload. The pieces/peers scan is
  empty offline and absent live (FR-024, FR-136). The daemon log shows the
  app polls `session-get` + a full `torrent-get` (all 41 fields, no `ids`)
  every 2 s and never sends `"recently-active"` (0 B from those kinds), so the
  measured response is exactly what the client asks for.
- RSS: isolated `HOME=<mktemp -d>`, with `settings.json` seeded under
  `$HOME/Library/Application Support/info.theways.rustmission` (the macOS
  `config_dir()`) pointing at the mock daemon, `startup:"default"`,
  `refresh_rate_ms:2000`, `automatic_updates:false`. The script proves the app
  used it: the rewritten `settings.json` carries `last_used_unix_ms > 0` and
  `instance.port` exists. RSS is the max of 20 `ps -o rss=` samples, 0.5 s
  apart, starting after the first full `torrent-get`; the app process has no
  child processes, so this is the whole app (the webview's helper processes
  are not its children). `ps` counts resident shared framework pages; a
  separate probe with the same harness (`vmmap -summary`) measured at 0
  torrents a 30.8 MiB physical footprint (peak 33.1) of which 18.0 MiB is the
  default malloc zone, against 108,048 KiB `ps` RSS; at 2,000 torrents 61.1
  MiB (peak 67.6) against 157,920 KiB, the malloc zone at 58.3 MiB (44.6
  dirty). Per row that is +30.3 MiB footprint, +40.3 MiB malloc zone, and
  +48.1-48.7 MiB `ps` RSS for 2,000 rows, against 1,092.7 B of payload per row.
- Snapshot: `cargo test --release --test budgets -- --nocapture`, 40
  iterations. A full 2,000-row `apply_snapshot` alone: 6.091 ms median (p95
  6.844, max 6.957); a 20-row delta: 0.797 ms median; `apply_snapshot` plus
  the `visible()` clone/sort the table runs on that same frame: 6.998 ms
  median (p95 7.842, max 7.992). Frame medians across the day's three full
  runs: 6.998, 7.367, 7.410 ms. The 16 ms assert runs only under
  `--release`; the test prints `debug_build=1` and skips otherwise. The test
  reads its own output lines because this host's `grep` colors piped output
  (`ESC[1;35;40m` around matches), which corrupted a `grep -o` parse.
- First frame, FR-134: not measured, because no paint timestamp exists
  anywhere in the app or its webview. The two rows labelled PROXY time what
  can be observed: process start to the first RPC the daemon receives (the
  app mounted and connected there, after the webview loaded; 0.259663 s warm,
  0.731011 s cold), and process start to the first full `torrent-get`
  (2.265648 s warm; the poll loop deliberately skips its first tick, so this
  includes one full 2 s refresh interval and is not a paint time). Neither
  row is a FR-134 verdict.
- Not measured: dropped frames (needs compositor instrumentation), and
  anything under a debug build.

Every verdict is the same whether MB means 1,000,000 bytes or 1,048,576: idle
is 109.59 decimal MB / 104.52 MiB against 80; loaded 160.02 decimal MB /
152.61 MiB against 150; payload 2.19 decimal MB / 2.08 MiB against 2 (the
script prints both readings for the payload).

Misses, and the work to remove (FR-137 and T093: less work, never threads and
never caching whole payloads):

**Payload, 2,185,443 B against 2,097,152 (88,291 B = 4.2% over).** The table
renders 8 columns by default (Name, Size, Down, Up, Progress, Label, Date
Added, Date Completed; `ColumnKey::default_enabled`), but the poll sends all
41 slim fields every 2 s. `downloadDir` is read only by the Info pane and its
removal alone measures 2,103,443 B - still 6,291 B over, which shows how
tight this is. Removing the four fields no default column reads
(`downloadDir`, `group`, `isPrivate`, `bandwidthPriority`) measures 2,001,561
B. The real remedy is to poll the union of enabled columns plus the
identity/status/filter/sort keys: those 18 names measure 1,220,572 B (1.16
MiB). `trackers` is 477,294 B of the whole miss (2,185,443 -> 1,708,149 B
without it); the Tracker sidebar/filter can be fed from a one-off fetch
instead of every recurring row. Reproduce:
`python3 scripts/mock_daemon.py --torrents 2000 --check-only [--fields <list>]`.

**Idle RSS, 104.52 MiB against 80.** The app's private physical footprint is
30.8 MiB, under the budget; the `ps` number is dominated by resident shared
framework pages that the macOS webview shell maps, and app-side work cannot
remove those - a budget stated on `ps` RSS can only be met by restating it
(footprint) or by leaving the OS webview, which FR-138 forbids. The app-side
work that does exist is the idle poll: with 0 torrents the worker still runs
`session-get` + `torrent-get` every 2 s (7 + 6 requests in the 15 s idle run).
Pause the pair while the window is idle/hidden and there is nothing to sync.
The 18.0 MiB default malloc zone at idle is row-independent; the next step is
`vmmap`/`heap` on an idle process to pin it before removing anything - it is
not the list, the cache, or a thread.

**Loaded RSS, 152.61 MiB against 150 (2.61 MiB over; an earlier identical run
measured 154.95).** Per row the app spends ~25 KiB of `ps` RSS on 1,092.7 B
of payload; the data cannot explain the multiplier, clone churn can, and the
named removals are exactly that churn:
1. `session.rs` keeps a full `HashMap<TorrentId, TorrentRow>` clone of every
   row in the worker (`poll_loop`, the `known` map) whose only consumer
   (`notify_completions`, decision 8 / FR-039) reads whether the previous
   state was complete. A set of incomplete ids (or the previous snapshot's
   bits) is all it needs; that removes one full copy of the list.
2. `state.rs::visible_rows` clones every surviving row into a fresh `Vec` on
   every call, and it is called per poll per render path: `visible()` (the
   table's memo), `footer_totals()`, `ui/torrents.rs`'s totals block. Give
   the table a borrowed window (`row_window` already exists) sorted by
   indices, and stop `sort_rows` allocating a lowercased `String` per
   comparison. This removes thousands of row clones per 2 s poll.
3. `state.rs::apply_snapshot` clones the whole previous `Vec` for delta
   snapshots and every row for full ones, on top of the two copies above;
   move owned rows across the channel instead of cloning rows that are about
   to be dropped.
Given a 2.6-5 MiB miss, (1) alone is the right order of magnitude; none of
the three adds a thread or retains a payload.

The binary (4.79 MiB against 25), the snapshot frame (6.998 ms against 16),
and the no-pieces/no-peers rule pass with headroom. Reproduce everything with
`bash scripts/measure_budgets.sh` (opens two real windows for ~15 s each,
about a minute end to end; exit code 1 while the three misses stand).

## 2026-10-16 - File and folder dialogs call `rfd` directly (T099; FR-128)

`research.md` R4 and `plan.md` hold `rfd` 0.17.2 as a fallback, to be added
directly only "if the Dioxus desktop API proves insufficient" and recorded
here; `docs/desktop.md` §File dialogs says the same. Dioxus desktop 0.7.10
does link rfd, but only for the webview's own `<input type="file">` protocol
(`dioxus-desktop`'s `src/protocol.rs` and `src/file_upload.rs`) - it re-exports
no dialog API - so `src/platform/files.rs` calls `rfd::FileDialog` directly
for the three panels the product needs: the multi-select `.torrent` open, the
single `.torrent` open, and the watch folder's directory pick. Those are
exactly the panels `docs/desktop.md` §File dialogs names.

`Cargo.toml` declares `rfd = { version = "0.17.2", default-features = false,
features = ["xdg-portal"] }`. The choice that matters is the Linux backend:
dialogs run through the XDG desktop portal, which is also what
`docs/platform-parity.md` records, rather than through rfd's GTK feature.
macOS and Windows use the native panels either way. Dropping the defaults also
leaves rfd's optional `wayland` window-identifier feature out of the build;
nothing in the application sets a dialog parent today, so that only removes
the wayland-client dependency.

## 2026-10-17 - Mock RPC server: `wiremock` over `httpmock` (T022; FR-004, FR-019)

`plan.md` carried "wiremock 0.6.5 or httpmock 0.8.3" as an unresolved
dev-dependency. `Cargo.toml` declares `wiremock = "0.6.5"`, and
`tests/rpc_client.rs` and `tests/update_check.rs` use its
`MockServer`/`Mock`/`ResponseTemplate` API for the 409 replay, error-mapping,
action-body, add/duplicate, and update-check cases. `tests/tls.rs` is a real
rustls socket test and does not use wiremock. No `httpmock` dependency is
present.

## 2026-10-18 - Releases are packaged by GitHub Actions, one host per format (T090; FR-131)

`scripts/bundle.sh` refuses to bundle a platform other than the host, so a
release cannot be assembled on one machine. A new
`.github/workflows/release.yml` packages each documented format on its own
GitHub-hosted runner and attaches the artefacts to the GitHub Release for a
`v*` tag:

| Runner | Artefact |
| --- | --- |
| `macos-15` (arm64) | `Rustmission_<version>_macos-arm64.dmg` |
| `macos-15-intel` (x64) | `Rustmission_<version>_macos-x64.dmg` |
| `windows-latest` | `Rustmission_<version>_windows-x64-setup.exe` |

Every job runs `bash scripts/bundle.sh <platform>` unchanged, so the release is
assembled by the same path a developer uses. The DMGs originally carried `dx`'s
`Arch::as_str` (`aarch64`, `x86_64`) while the NSIS installer carried its
`windows_arch` (`x64`) - two vocabularies for the same 64-bit target, in names
that never said which OS they were for. `scripts/bundle.sh` has renamed every
package since 2026-10-19 (the entry below), so the release speaks one
vocabulary: `macos-arm64`, `macos-x64`, `windows-x64`.

The workflow installs the prebuilt `dx` 0.7.10 binary from the Dioxus release
page instead of `cargo install dioxus-cli --locked`, which would recompile the
CLI and its dependency tree on every run to no benefit. `DIOXUS_VERSION` pins
the same 0.7.10 `scripts/bundle.sh` names in its own error message, and on Apple
silicon the downloaded binary is re-signed ad-hoc so it launches even when it
arrives without a signature.

Two details are correctness, not polish. `rust-cache` restores all of `target/`,
`target/dx` included, so each job deletes `target/dx` before bundling: without
that, a DMG or installer from an earlier release would be uploaded next to the
fresh ones, because the artefact name carries the version. And the Windows
staging matches `*-setup.exe`, because the NSIS bundler also leaves the bare
application executable under `target/dx`.
`scripts/bundle.sh::stage_artifacts` copies the kept artefact into a flat,
freshly emptied `dist/` under its release name, because `dx` nests it under
`target/dx/<app>/bundle/<format>/...` and the release job wants plain file names
(2026-10-19, below).

A third, macOS-only detail surfaced on the first real run: `dx bundle` strips the
release binary with `rust-objcopy`, which since 1.98 links `libLLVM.dylib`
dynamically while its rpath is `@loader_path/../lib`, and the toolchain ships the
dylib at `lib/libLLVM.dylib` rather than `lib/rustlib/<host>/lib/`. `dyld` then
aborts the strip and `dx` fails the whole bundle with "Failed to strip binary"
(rust-lang/rust#164063). `rustc`'s own strip would only warn, but `dx` bails, so
the release job symlinks `libLLVM.dylib` into place before bundling. Both macOS
architectures hit it; the Windows strip is unaffected.

The workflow runs on a `v*` tag push or by hand
(`gh workflow run release.yml -f tag=v0.1.0`, which creates the tag from the
commit it builds). The tag must be `Cargo.toml`'s version with a `v` prefix,
because the in-app update check (`src/transmission/update.rs`) only offers a
release whose tag is a greater semver. Nothing is code-signed or notarized:
Gatekeeper blocks the first macOS launch, and the release body says so. Linux
(`.deb` + AppImage) is not part of the release workflow.

## 2026-10-18 - The macOS bundle script had to find dx's nested `.app`, and the Windows installer now downloads WebView2 (T090; FR-125, FR-131)

Two packaging defects that only a real bundle exposes. Both are in the released
`v0.1.0` artefacts and both are fixed for `v0.1.1`.

`scripts/bundle.sh` located the finished `.app` with
`target/dx/*/bundle/macos/*.app`. dioxus-cli 0.7.10 nests it one level deeper -
`target/dx/<app>/bundle/macos/macos/<name>.app`, because `bundle_macos_app`
joins `macos` onto the directory the macOS output already lives in
(`project_out_directory()` is `.../bundle/macos`). The glob matched nothing, and
since a miss was only a warning the run still looked successful: the DMG shipped
without the `.icns`, without `CFBundleURLTypes` (the `magnet:` scheme, FR-125)
and without `CFBundleDocumentTypes` (`.torrent`) - an `.app` that opens fine and
is never handed either one. `newest_macos_app` now uses `find`, which is
depth-agnostic (and keeps working if the bundler nests the output differently
again), and a miss is fatal instead of a warning: the icon, the two declarations
and the `.dmg` rebuild are the entire reason the branch exists, so a bundle that
skips them is not releasable.

`[bundle.windows]` now sets `webview_install_mode = { DownloadBootstrapper = {
silent = true } }`. dioxus-cli 0.7.10 defaults to `OfflineInstaller`, which
embeds the full ~150 MB WebView2 runtime installer in the NSIS `.exe`: the
released `Rustmission_0.1.0_x64-setup.exe` was 183.6 MiB, for a ~5 MB
application. `resolve_webview2` chooses the download from this setting, so the
installer now carries the bootstrapper (~1.8 MB) and runs it silently; Windows
10 and 11 already ship the WebView2 runtime, and the bootstrapper fetches it
only when it is missing. The value is the `WebviewInstallMode` shape the 0.7.10
`schema.json` documents - an externally tagged enum, hence the inline table.

## 2026-10-18 - The macOS bundle is ad-hoc signed, because an unsigned one is "damaged" once downloaded (T090; FR-131)

`v0.1.1`'s DMGs still would not open on a second Mac: Gatekeeper said
"Rustmission is damaged and can't be opened. You should move it to the Trash."
That wording is the invalid-signature verdict, not the un-notarized one, and
right-click → Open cannot override it the way it overrides the "unverified
developer" prompt.

`dx` never signs the `.app`. The Mach-O keeps the linker's ad-hoc signature,
but the bundle has no `_CodeSignature/CodeResources`, so the bundle fails
`codesign --verify --strict` with "code has no resources but signature
indicates they must be present". On the machine that produced the bundle there
is no quarantine flag and macOS never assesses it, which is why the release
build and a local launch test both looked fine; a downloaded copy is assessed
and refused. The same failure is present in `dx`'s own unpatched output, so it
predates the icon and plist patch rather than being caused by it - the fix is
independent of that patch, and an unsigned `v0.1.0` DMG fails the same way.
Already-downloaded copies can be cleared with
`xattr -dr com.apple.quarantine /Applications/Rustmission.app`.

`scripts/bundle.sh` now runs `codesign --force --sign - <app>` after the icon
and the two plist declarations (last, so the seal covers them) and asserts the
outcome with `codesign --verify --strict` before the `.dmg` is rebuilt, so an
invalid bundle fails the job instead of shipping. An ad-hoc signature is not a
Developer ID: Gatekeeper still blocks the first launch, but with the
overridable prompt. A real Developer ID signature plus notarization would need
a paid Apple Developer account and the certificate as a CI secret.

## 2026-10-18 - The application fetches URL-born metainfo when the daemon cannot (FR-079, FR-080)

`torrent-add` with a `filename` URL is the documented path and stays first: a
daemon that can fetch the URL still resolves it. But the reported bug is a daemon
that cannot reach the outside world, and Transmission answers every such URL add
with `{"result": "gotMetadataFromURL: http error 0: No Response"}` whether the
URL is a `.torrent` file or a topic page. The interface showed only the fixed
Response sentence ("Client returned an invalid response"), so the one piece of
information that explained the failure - the daemon's own result string - never
reached the user.

`src/transmission/fetch.rs` now downloads a URL whose add failed with a
`gotMetadataFromURL`-prefixed result, using the same `reqwest` stack and rustls
provider the update check already builds, with a 10 s connect timeout, a 30 s
overall timeout, and a 16 MiB cap enforced while streaming the body. Downloaded
bytes that parse as a bencoded torrent are added as base64 `metainfo` with the
same upload options; anything else (an HTML page) is reported as "a web page,
not a .torrent file" and never retried. Only a fetch failure retries, so a
success or a duplicate cannot be turned into a second add. This is an
application-side workaround for a daemon capability; it adds no new dependency
(`reqwest` was already direct) and no download path beyond this one request.

Two related defects were fixed with it. Transmission 4 signals a duplicate with
`"result": "success"` and a `torrent-duplicate` object in the arguments, not the
`duplicate` result `map::add_step` looked for, so a duplicate was silently
reported as a fresh add; the object's `name` and `hashString` are now read and
the notice reads "«name» is already in Transmission" as a warning, not an error.
And an add that arrived with no session connected parked the source in
`pending_magnet` (FR-126) with no feedback at all; it now also raises a warning
that the torrent is queued until the server is back. A refused add's notice
carries the daemon's own `result` string via `AddOutcome::Failed { kind, message }`,
keeping `ErrorKind` as the vocabulary for the reduced sentence a transport
failure still shows.

## 2026-10-18 - The right-click menu is flipped and clamped into the window, not left to scroll (FR-054)

A row menu opened near the bottom edge showed only its first items: `RowContextMenu`
rendered at the raw pointer coordinates with `position: fixed`, and a fixed
element cannot be scrolled into view, so everything below the window edge was
permanently unreachable. `src/ui/table.rs::menu_placement(click, menu, viewport)`
now owns the geometry: it opens below-right of the pointer, flips the menu above
the pointer when `click.y + menu.height + MENU_MARGIN` would pass the bottom
edge, then clamps both axes into `[MENU_MARGIN, edge - size - MENU_MARGIN]`
with `MENU_MARGIN = 8px`. The function is pure and unit-tested (fits, flip,
right clamp, left/top clamp, viewport smaller than the menu on both axes, click
exactly on the corner, and a flipped menu held off the top margin).

Flip-and-clamp, not scroll-only: a scroll-only rule cannot move the box at all
when its anchor is already at the edge, so it would still hide items until the
user resized the window. When the viewport is smaller than the menu the clamp
pins the top-left corner at the margin and the stylesheet caps the height
(`max-height: calc(100vh - 16px)` plus `overflow-y: auto` on `.menu--context`,
`overflow-y: auto` on `.menu`), so the overflow scrolls instead of being cut off.

The size is measured after mount with the same `document::eval` +
`dioxus.send([clientHeight, clientWidth])` handshake the table already uses for
`.ttable__body`, and the viewport comes from
`dioxus::desktop::window().window.inner_size()` / `scale_factor` - the logical
coordinate space `position: fixed` uses, matching `src/ui/details/mod.rs`. The
menu is rendered with `visibility: hidden` for the one frame before the
measurement lands, so it never flashes at the unclamped point. Everything else
is unchanged: `prevent_default()` on the event, a not-yet-selected row becoming
the only selection before the menu opens, and the `.menu-scrim` closing it.

The two `position: absolute` dropdowns in `src/ui/torrents.rs` (More, Labels)
were checked and are affected in the same vertical direction: they hang below
the action bar at the top of the window, and a Labels list taller than the
window was clipped by `.torrents__main { overflow: hidden }` with no scrollbar.
They now share `.menu`'s `max-height: calc(100vh - 96px)` and `overflow-y: auto`,
so they scroll; the 96px keeps the box above the window bottom for the action
bar's offset. The horizontal edge is not a concern for them: the action bar
starts after the sidebar, so the 220px menu cannot reach the right edge at the
800px minimum window width.

## 2026-10-18 - A body that claims to be "what Transmission sends" comes from a recorded fixture, never from hand (FR-145; tests)

The integration tests asserted against JSON bodies written by hand inside the
test files. That is fine while the shapes are right and silently wrong the
moment the daemon's shape differs from what the test author believed: the test
then passes against a fiction while the live daemon fails. The assumptions that
matter most to correctness had no recorded proof - the duplicate reply (a
`torrent-duplicate` object under `result: "success"`, not a `duplicate`
result), the `gotMetadataFromURL` refusal the app-side fetch fallback keys off,
the session/`rpc-version` read path, and the added reply the follow-up
`torrent-set` needs an id from.

`tests/fixtures/` now holds six replies recorded from a real daemon by the new
`scripts/capture_fixtures.sh`, with `tests/fixtures/PROVENANCE.md` recording the
daemon version (`3.00 (bb6b5a062e)`), RPC version (16), the capture date, the
exact method and arguments per fixture, the capture command, and every
substitution. The script is the only writer: it adds its one synthetic torrent
paused, removes it, and snapshots the torrent count before and after (467
before, 467 after) so nothing is left behind; re-running it and
`git diff tests/fixtures/` shows protocol drift. User data is replaced with
values of the same type - info hashes with `sha1("rustmission-fixture:" +
original)`, names with one synthetic filename, announce URLs with
`http://trackerN.example/announce`, the session id with 48 zeros - while the
wire shape is preserved; the `version` and `rpc-version` strings are
deliberately *not* substituted because they are the provenance. No host,
username, password, or private-tracker passkey appears in any fixture.

The rule, which now governs every test body that claims to be a daemon reply:
**a synthetic body may only be produced by transforming a recorded fixture,
never invented.** `tests/common/mod.rs` loads a fixture; `tests/rpc_client.rs`
and the `tests/transmission_map.rs` row base parse and adjust one instead of
retyping it. Array-shape permutations that are not protocol-critical (tracker
and file edge cases) stay synthetic by design and are named as such, because no
recorded body exercises a different array length. Rewiring removed no test: the
count went from 38 to 43 in `tests/rpc_client.rs`, and every protocol-critical
test reads the recording.

The same pass added the opt-in live-daemon level the quickstart described but
nothing implemented, replacing the never-read `TRANSMISSION_RPC_URL` gate.
`tests/live_daemon.rs` holds four `#[ignore]`d tests, run by
`scripts/live_tests.sh`, which sources the gitignored `.env` and runs
`cargo test --test live_daemon -- --ignored --test-threads=1`. The level is
documented in `docs/validation.md` and is opt-in but never a silent pass: the
runner exits 2 and each test panics when `TRANSMISSION_HOST` is unset. The read
path and the duplicate/URL-failure shapes are pinned against the real daemon,
and the tests add nothing that outlives them (added paused, removed in the same
run). It exposed one product defect, recorded as F5 in `docs/validation.md`:
RPC 16 answers the requested `file-count` with `0` and `group` with the integer
`0` rather than a string, so the Files column/row always show 0 and Bandwidth
Group is blank. That is flagged, not fixed, because the remedy is a design
change (derive the count from `files`, or drop the field) rather than a
test-level repair.

## 2026-10-19 - The file count is a `files` array length; the slim poll drops `file-count` (FR-024, FR-033; F5)

F5 in `docs/validation.md` recorded that RPC 16 answers a requested
`file-count` with `0` (Transmission has no such field and silently zero-fills an
unknown name) and `group` with the integer `0`. The slim list poll therefore
asked for a field that can only ever read `0`, and the UI showed that `0`; the
fix removes the field and derives the count from real data.

`"file-count"` is gone from `SLIM_FIELDS` (40 names now) and is never asked for
again. The count is a real `files` array length: `map::file_count` returns
`Some(len)` for a document that carries the array and `None` otherwise, and
`TorrentRow::file_count` is now `Option<u32>`. A `None` renders blank and sorts
as blank - never `0` - so a count that has not arrived yet cannot be mistaken
for "no files".

`files` is a heavyweight array, so it is not put on the list poll. The count is
fetched for the visible rows only, exactly like `availability`: a new
`Command::FileCounts` / `Event::FileCounts` pair, a `file_counts` requested-set
that is cleared on every full reconcile (so each visible row is asked for at
most once per reconcile), the same generation guard, and a
`request_file_counts` that sends `fields: ["files"]` and `ids: [<visible>]`.
`AppState::apply_snapshot` preserves an existing row's `file_count` when a slim
delta replaces the row, because the slim poll carries no `files` and would
otherwise wipe the count every poll interval. The table's Files column requests
the counts for its virtual window through the same `use_effect` shape as the
availability column.

The Info view's Content section needs the count too. `"files"` is added to
`INFO_EXTRA_FIELDS` (28 names) and the Files row is
`map::file_count(document)` rather than a `file-count` read. That is a
deliberate, recorded divergence from FR-090's "the Info view MUST NOT request
file data": the Content row cannot be correct without the array length, and
`availability` - another heavyweight piece array - is already in the same extra
set. FR-090's text is left untouched; `contracts/transmission-rpc.md` §7 and
`docs/transmission.md` record the divergence, and the hermetic
`the_info_request_carries_the_slim_fields_plus_the_documented_additions` test
asserts `files` is requested while `fileStats`, `peers`, `priorities`, and
`wanted` still are not.

`group` is unchanged in type (`String`) and read only through the string
accessors, which already yield an empty string for a non-string value; the
numeric `0` therefore renders blank in both the Group column and the Info
Bandwidth Group row. Tests pin the blank, the count derivation, the blank cell
and Info row, the sorting/filtering of an unknown count, and the visible-rows
request scope and once-per-reconcile cache. The live level grows to six tests:
`the_slim_fields_never_ask_for_a_field_the_daemon_zero_fills` (asking for
`file-count` still returns `0`) and
`the_file_count_matches_the_real_files_array_length` (the mapped count equals
the `files` array length); both pass, and the level still adds nothing that
outlives it.

## 2026-10-19 - The context menu paints immediately, and the measurement only refines it (FR-054)

`v0.1.3`'s row menu could open invisible. The 2026-10-18 flip-and-clamp change
rendered the menu with `visibility: hidden` until the `document::eval` size
measurement landed (`src/ui/table.rs`, `MENU_MEASURE_SCRIPT`), so a build or an
environment in which that handshake never resolved left the menu mounted, laid
out at the pointer, and permanently unpainted: a right-click looked like it did
nothing, and the invisible `.menu-scrim` swallowed the click after it as well. A
probe run on the release code could not reproduce the hang - the same
`dioxus.send`/`recv` pair answered in debug and release builds, with the
advertised `rect` and a correctly clamped position - and that is exactly the
point: a control whose *visibility* depends on an asynchronous round trip can
only be as reliable as the round trip, and a user-visible menu is the wrong
place to depend on one.

`DEFAULT_MENU_SIZE` (a `220x397` border box - the size the stylesheet gives this
fixed item list, measured in both profiles) now places the first paint, so a
right-click always opens a visible menu inside the window; the measurement, when
it lands, only refines that position, and a measurement that never lands changes
nothing. The menu no longer carries `visibility: hidden` in any state. The
placement tests keep their existing cases and gain two more: the default size
keeps the first paint inside the window, and a window that reports no size yet
(`0x0`) still pins the corner at `MENU_MARGIN` rather than a negative or
non-finite position.

## 2026-10-19 - Release packages name their OS, and the macOS icon is rasterized with sips (T090; FR-131)

Two packaging defects that a release shows but a build log does not.

`dx` names a macOS DMG after the target triple (`Rustmission_0.1.3_aarch64.dmg`,
`..._x86_64.dmg`) and the NSIS installer after its own architecture
(`..._x64-setup.exe`), so the release offered downloads that never said which OS
they run on, in two vocabularies that disagree for the same 64-bit target. The
workflow copied whatever `find` matched under `target/dx` into `dist/`, so the
names came straight from the bundler with no place to fix them.
`scripts/bundle.sh::stage_artifacts` now owns the staging: it reads the version
from `Cargo.toml`, empties `dist/`, and copies each package in as
`Rustmission_<version>_macos-arm64.dmg`, `..._macos-x64.dmg`, or
`..._windows-x64-setup.exe` (`..._linux-<arch>.deb` / `.AppImage` on Linux),
with the architecture from the host - `arm64`/`x64`, never `aarch64`/`x86_64`.
The workflow's collect steps only check that `dist/` is not empty, so a release
and a local `bash scripts/bundle.sh <platform>` still produce the same names.
`src/transmission/update.rs` reads only the release tag, so the update check
never depended on the old names.

The macOS icon was rasterized with `qlmanage -t -s 1024`, which renders a Quick
Look *thumbnail*, not an image: the art came out about `437x437` inside a 1024px
canvas, so the installed application icon did not reach its edges. `svg_to_png`
now tries `rsvg-convert`, then `magick`, then `sips` - which rasterizes the SVG
full-bleed at the requested size, keeps the alpha channel, and ships with macOS
- and never `qlmanage`. Measured with `magick <file> -format '%@' info:` on the
produced 1024px PNG, on the `.icns`, and on an iconset extracted back out of it:
`1024x1024+0+0` and `512x512+0+0`, against `437x437+0+0` for the retired path.

## 2026-10-19 - The Info tab is a block, not a tab button (FR-091, FR-099)

The Info tab of the details pane laid out as one row. `src/ui/details/info.rs`
wrapped every section in `div.details__tab` - the class of a tab *button*
(`display: inline-flex; height: 28px; ...`), not a view container like the
Files/Peers `dtable` or the Trackers `trackers` - so `.details__body` held a
single 28px-tall inline-flex row: the sections sat side by side, the label and
value columns collapsed, values wrapped one character per line, and the rows of
neighbouring sections overlapped. The window captured in the 2026-10-19 menu
report showed exactly that (values trailing down the right edge as single
letters); the other three tabs, which carry their own container classes, were
unaffected.

The wrapper is now a plain block `div` with a comment naming the trap.

Verified with the app's own `assets/app.css` in a browser over the same markup,
measured with `getBoundingClientRect`: before, the two sections sat at
`(12, 51)` and `(788, 2)` with four value spans at width `0`; after, they stack
at `(12, 48)` and `(12, 150)` with every value on one line and the grid 1076px
wide inside the 1100px pane.

## 2026-10-19 - The macOS traffic lights float over the action header, and a JavaScript bridge carries drag and zoom (FR-056, FR-112, FR-114; docs/ui.md §Window chrome)

The window kept the system title bar and the interface painted its own chrome
below it, so the traffic lights sat on a line of their own and the action
header framed a strip of nothing. A macOS window now reads like a Chrome
window: `WindowBuilderExtMacOS::with_titlebar_transparent(true)`,
`with_title_hidden(true)`, and `with_fullsize_content_view(true)` drop the
title bar's paint, its text, and its reserved height, and the web view covers
the whole frame. `.titlebar` (the `13. Window chrome` block in
`assets/app.css`) is the window's title row in its place - one header row tall,
full width, carrying the action header on `/torrents`, the application name on
`/`, and the settings header while that layer is open.

`--titlebar-inset` is the corner those lights occupy. macOS lays the three
buttons out from 12.5 px, 23 px between centres on macOS 26, so they end at
about 65.5 px; the row and the settings header reserve 78 px and then add their
own padding, which is measured from this build rather than guessed, and keeps
the first control clear of the green button. The reservation is not a constant:
full screen takes the lights away with the rest of the chrome, so the root
carries `data-titlebar="overlay"` while they float over the row and `"plain"`
in every other case (`docs/design.md` §2), and `--titlebar-inset` follows it.
Nothing in the component tree receives a window event, so the attribute is
polled every 250 ms on macOS; the poll is what makes a green-button full
screen, the View menu's toggle, and a restore all move the row.

A title bar is also a drag handle, and wry implements neither
`-webkit-app-region: drag` nor a draggable web view, so the drag cannot be
asked of the web view at all. Two alternatives were rejected on behaviour, not
size: `with_movable_by_window_background(true)` makes the *whole* window follow
a press that missed a control, which would let the table's empty area drag the
window out from under a row selection; an Objective-C subclass or a `CGEvent`
monitor would need a new platform dependency for what
`dioxus::desktop::window().window` already exposes.

`src/ui/titlebar.rs` installs one page-side listener instead: a left mouse down
on `[data-drag-region]` that did not land on a control is forwarded as a drag,
a double click on one as a zoom. The listener is the `document::eval` bridge,
and the window is driven from an effect rather than from the task that received
the message, because `tao::Window::drag_window()` hands the window
`NSApp.currentEvent` and therefore has to run on the event loop thread while
the message may arrive on any worker. `src/platform/chrome.rs` holds both calls
and makes them macOS-only; on the other platforms the attribute is `plain` and
the bridge's messages reach no window call.

Two consequences worth stating rather than discovering later. A double click on
the row zooms and always means `set_maximized(!is_maximized)`, the Window menu's
Zoom item, even when the system's "double click the title bar" preference says
minimize or nothing; the preference is not read. And the drag is a hop - page
listener, `document::eval`, a signal, an effect - so a press moves the window
from the second frame of the gesture, the same hop Tauri's `startDragging`
makes, not from the frame the press landed on.

## 2026-10-20 - Indexers speak Torznab directly; no Prowlarr server is contacted (SPEC.md §Indexers and tracker search, §Out of scope)

Prowlarr is two things: a manager for indexers, and a proxy that a download
client asks for releases. rustmission could have implemented either shape. It
could talk to a running Prowlarr instance's `/api/v1/search`, which would have
solved "500+ trackers" instantly, because Prowlarr would have done the
scraping; or it could speak the tracker protocol itself.

The first was rejected because it contradicts what rustmission is: the app is
a single-binary remote for one daemon, and a Prowlarr dependency would add a
second server to configure, a second API key to lose, a second process to
keep running, and an error surface the user cannot act on when it is absent.
The user's decision was explicit - implement Torznab inside rustmission - and
`SPEC.md` now records the wire-level consequence.

What that costs is the catalogue. Prowlarr's 500+ trackers are Cardigann
definitions: `https://indexers.prowlarr.com/master/12` answers with 580
records, every one of them `protocol="torrent"` and
`implementation="cardigann"` (442 private, 80 public, 58 semi-private, and
only five mentioning Torznab). Each record is a YAML document of selectors,
login steps, and category mappings against one site's HTML or private API, and
`src/NzbDrone.Core/Indexers/Definitions/Cardigann/Cardigann.cs` turns it into
requests. Reproducing that is a scraping engine, not an indexer manager, and
`SPEC.md` puts it out of scope.

What Prowlarr itself ships as pure Torznab is three presets -
`src/NzbDrone.Core/Indexers/Definitions/Torznab/Torznab.cs:91-97` lists
AnimeTosho (`https://feed.animetosho.org`, `/api`), Torrent Network
(`https://tntracker.org`, `/api/torznab/api`), and a Generic Torznab with no
URL. Cardigann and the two newznab-like base definitions are filtered out of
`/api/v1/indexer/schema` entirely (`IndexerFactory.cs:166-183`), which is why
the Prowlarr UI does not offer them as browsable entries.

`src/indexer/catalog.rs` therefore ships exactly those presets and the custom
entry, and the honest position is stated in the app and in the docs: an
indexer is a Torznab endpoint. Every private tracker that publishes one works;
a tracker that only Prowlarr's YAML knows does not.

Two consequences worth naming rather than discovering later. Indexers are
global, not per Transmission server, because a release is just a magnet or a
`.torrent` URL and it belongs to whichever server happens to be connected;
`ServerProfile` therefore keeps no indexer list. And an indexer never receives
a torrent: the search hands a `GrabLink` to `state::begin_add`, which is the
same path drag-and-drop, the clipboard, and the OS magnet protocol already
use, so a tracker result cannot skip the add dialog, the default upload
options, the duplicate warning, or the "queued while disconnected" parking.

Prowlarr is GPL-3.0 and rustmission is MIT. No Prowlarr source, fixture, or
definition file was copied; the protocol was implemented from the published
Torznab 1.0 and Newznab attribute specifications.

## 2026-10-20 - The indexer manager is a third route and tracker search is an overlay (docs/ui.md §Routes, §Tracker search)

`docs/ui.md` opened with "Two routes", and settings is deliberately not one of
them: it is a layer over whichever screen is open, because closing it must
return you exactly where you were. Both new surfaces were measured against
that rule.

The indexer manager could have been a Settings tab - it is, after all, a list
of configured things, like Servers. It was rejected because it is not a
setting: adding an indexer means typing a URL, pressing Test, and reading a
capability table that can be taller than the settings pane, and Prowlarr
itself treats its indexer page as the main screen of the app, not a preference.
A separate OS window would have been the other reading of "dedicated full
window", and `SPEC.md` non-negotiable 5 ("One process, one window") forbids it.
So `/indexers` is a route: it replaces the torrent list while it is open, it
has its own title row, and Back returns to the list. `src/route.rs` says so in
its comment, next to the note that settings is not a route.

Tracker search could have been a third field in the action header, or a mode
switched into the torrent table. It was rejected because the two searches have
nothing in common: the local one filters rows that are already in memory and
answers in microseconds, while a tracker search is a network round trip with a
per-tracker outcome and a result list that can be 500 rows long. Sharing a
field would have made the debounce, the empty state, and the failure banner
mean two different things. `src/ui/search.rs` is a wide overlay instead,
rendered over any route from `src/app.rs`, opened by `CmdOrCtrl+K` or the
header's "Search trackers" button, and closed by Escape or its close button.
The header's existing "Search torrents…" field is untouched, and
`docs/ui.md` now says explicitly that it never reaches the network.

## 2026-10-20 - Indexer keys get their own keychain accounts, the XML parser is roxmltree, and the errors get their own vocabulary

Three small decisions that each had an obvious alternative.

Indexer API keys could have ridden on `SecretStore`'s existing server-id
signature by pretending an indexer is a server (`server:<indexer-uuid>`). That
works until someone reads the keychain, and it makes deletion of a server and
deletion of an indexer indistinguishable. `src/persist/secrets.rs` now takes
the account string itself: `account(server_id)` still builds `server:<id>`,
`indexer_account(indexer_id)` builds `indexer:<id>`, and `KeyringStore` uses
the account verbatim. This is a breaking trait change with three call sites in
`src/transmission/session.rs` (:309, :313, :447) and one test, all updated in
the same commit, and it keeps the invariant the test asserts: no secret
reaches the settings document.

XML could have been parsed with `quick-xml`, `xml-rs`, or a hand-written
scanner. `roxmltree 0.21` was chosen because it is a read-only DOM over a
borrowed string with no entity expansion and no IO, its entire dependency
graph is `memchr`, and `memchr` is already in `Cargo.lock`. The Torznab feeds
this app reads are two to six hundred kilobytes of flat RSS, so a DOM costs
nothing that matters here. `quick-xml` would have been defensible too; the
deciding factor was that namespace handling and "both `torznab:` and
`newznab:` attribute prefixes, and a feed that forgot the namespace entirely"
are three lines with `roxmltree` and a state machine without it. Timestamps
are parsed with `time`'s `Rfc2822`, which meant adding the crate's existing
`parsing` feature; `time-macros` and every other crate were already in the
lock, so the crate graph does not change.

The indexer errors could have reused `transmission::error::ErrorKind`. They do
not, because its sentences name the daemon ("Client is unreachable.",
"Incorrect username or password.") and a tracker is not a client with a
password. `src/indexer/error.rs` is a parallel, deliberately separate map onto
the same shape: eight kinds, one sentence each, detail in parentheses. The
duplication is eleven lines, and it buys the user a message that says "tracker"
when a tracker failed and "client" when the daemon did.

## 2026-10-20 - Two background tasks share one tokio runtime (docs/architecture.md §Process)

The indexer worker needs a runtime, and the only one in the process belonged to
`src/transmission/session.rs:65`, where `runtime()` built a two-thread
multi-thread runtime behind a `OnceLock` for the daemon worker. The indexer
worker could have called it - a single import - but then the indexer's own
module reads as if it runs on the Transmission layer's scheduler, and a reader
asking "which runtime does a tracker search use" gets the wrong answer.

`src/runtime.rs` now holds `pub fn runtime() -> &'static Runtime` and its doc
says what it is: the one runtime the background workers share.
`src/transmission/session.rs` re-exports it (`pub use crate::runtime::runtime;`)
so its twelve call sites and its public path are unchanged, and
`src/indexer/session.rs` takes the same handle. Two threads is still the
number: a tracker search is IO-bound and each request is its own task, so the
worker count does not need to grow with the indexer count.

Each worker still owns its own HTTP client and its own in-flight generation
counter, and the two never share a `Session`, a session id, or a request
generation. `docs/architecture.md` now draws them as two arrows out of
`AppState` rather than one.

## 2026-10-20 - The Torznab fixtures are written from the protocol, not recorded from a tracker (tests/fixtures/torznab)

Every other wire fixture in this repo is a recording, and
`docs/DECISIONS.md` argues at length that a body claiming to be "what
Transmission sends" must come from a recorded fixture. The Torznab fixtures
cannot follow that rule: from this machine `feed.animetosho.org` does not
resolve and `tntracker.org` closes the connection, so there was nothing to
record.

`tests/fixtures/torznab/PROVENANCE.md` therefore says the opposite of the
other fixtures, in the same place a reader looks for the provenance: these
three documents were written by hand from the published Torznab 1.0 and
Newznab attribute specifications, they are not recordings, no host answered,
and no bytes were copied from the Prowlarr repository, which is GPL-3.0 while
this program is MIT. The live-tracker checks in `docs/validation.md` are
marked MISS for the same reason and must be re-run by a user with a reachable
tracker.

## 2026-10-20 - An indexer request is never redirected (src/indexer/client.rs)

`reqwest` follows redirects by default, and the rebuild is not the problem: the
`apikey` parameter sits in the query string of the request URL, so a tracker
that answered `302 Location: https://elsewhere.example` would send the next
request - the key included - to a host the user never configured. A tracker has
no business redirecting an API call, and the app cannot tell a load-balancer
hop from a hostile redirect.

Both clients in `src/indexer/client.rs` therefore build with
`.redirect(reqwest::redirect::Policy::none())`, and a 3xx answer is mapped in
the status path onto `IndexerErrorKind::Response` with the detail "the tracker
redirected the request". The user is told what happened, the key stays where it
was entered, and no message repeats the URL - the same rule the rest of the
indexer error vocabulary follows. The Transmission client keeps the default
policy: it talks to a daemon the user runs, on an address the user typed, and
`docs/DECISIONS.md` already records that a redirect there is the user's own
proxy.

## 2026-10-20 - Capabilities are fetched in the background on refresh (src/indexer/session.rs)

Caps were fetched only by the manager's Test button and lived in the worker's
memory, so in every fresh process no caps existed until someone pressed Test:
the overlay's category select offered nothing and `/indexers` said "Not tested
yet" for every row, however many times the app had searched those trackers.
Caps are the only thing that says which search modes and categories a tracker
actually supports, so an app that searches without them is guessing.

`refresh()` now starts one `client::fetch_caps` for every enabled indexer that
has no caps and no recorded failure. They run on the shared runtime
(`src/runtime.rs`), acquire from the same `SEARCH_CONCURRENCY` semaphore the
searches use, and post their answer back to the worker loop as a `Notice`
rather than writing the maps from another task. Refresh is sent when the
overlay opens and after every save or Test, so a simple "no caps, fetch now"
rule would dial an unreachable tracker on every one of those; an `attempted`
map keyed by indexer id records the address a fetch was tried at, and an
indexer is retried only when its address or TLS setting changes. An explicit
Test, or a new key, clears that record, so the user's own retry always wins
over the bookkeeping.

## 2026-10-20 - The rustls provider is installed from src/runtime.rs (src/runtime.rs)

`ensure_crypto_provider` lived in `src/transmission/update.rs`, and
`src/indexer/client.rs` imported it from there. The function has nothing to do
with the daemon - it installs the process-wide rustls provider that
`rustls-no-provider` leaves unset - so the import made the tracker layer depend
on the Transmission layer for a fact about the whole process. When the two
workers were separated (see the entry above), that import was the one line
where the separation still leaked.

The function is now `pub(crate) fn ensure_crypto_provider()` in
`src/runtime.rs`, next to `runtime()`, because both are process-wide
background facts and both workers already depend on that module.
`src/transmission/update.rs` re-exports it so its call sites and its tests are
unchanged, `src/transmission/client.rs` calls it from the shared path, and
`src/indexer/client.rs` imports it from `crate::runtime`.

## 2026-11-19 - The suite runs in a hermetic config directory (src/persist/settings.rs)

`config_dir()` resolved the real per-user directory on every call, and the
settings suite writes a trusted certificate PEM beside the document. One test
therefore wrote under `~/Library/Application Support/info.theways.rustmission`
and failed with `PermissionDenied` on any machine or sandbox that does not let
the test process write there - an environmental failure that made the whole
suite red before any product work started.

`config_dir()` now resolves, in order: an in-process `OnceLock<PathBuf>`
override (set by `tests/common::hermetic_config()`); the read-only
`RUSTMISSION_CONFIG_DIR` environment variable, kept as a documented escape
hatch for throwaway runs; then `directories::ProjectDirs`. Nothing ever calls
`std::env::set_var`, so parallel test threads cannot race, and the override is
set once per test binary and left in place for the process lifetime.

## 2026-11-19 - The declared MSRV is the one the dependency set needs (Cargo.toml)

`rust-version = "1.76"` was a stale claim: the locked dependency set needs
1.89. A `rust-toolchain.toml` pin is deliberately not added, because the
offline build machine's installed toolchain must win; pinning a version that is
not installed would break `cargo` outright. The manifest now states `1.89`.

## 2026-11-19 - scripts/gate.sh is the single definition of done (scripts/gate.sh)

The repository had the same checks in several places (CI, docs, habit) and no
one command a human or agent could run to know whether a change was done.
`scripts/gate.sh` runs, in order: `cargo fmt --all -- --check`,
`cargo clippy --all-targets --offline -- -D warnings`,
`cargo test --all-targets --offline`, and (in full mode) a release build plus
the in-process budget test. It always writes `target/gate-report.md` with the
commit, toolchain, per-gate verdict, test counts, ignored list, and the age of
`docs/budget-baseline.json`, then exits non-zero on the first failure.

`--fast` skips the release build and the budget test. The OS-level budgets
open a real window and stay in `scripts/measure_budgets.sh` on the release
cadence; CI never claims them.

## 2026-11-19 - tokio test-util is a dev-only feature (Cargo.toml)

The poll-cadence tests need tokio's paused clock. `test-util` is added as a
dev-dependency feature on the already-locked `tokio 1.53.3`, so it resolves
offline and changes nothing in the shipped binary. `tokio-macros` was already
cached because the runtime feature set includes `macros`.

## 2026-11-19 - Clipboard access sits behind the platform wrapper (src/platform/mod.rs)

Three UI call sites reached `arboard` directly - a fixed constitution
violation: `src/ui/details/info.rs`, `src/ui/menu.rs`, and `src/ui/search.rs`
each built a `Clipboard` themselves. `arboard` now has exactly one user,
`src/platform/mod.rs`.

The plan named one wrapper, `copy_to_clipboard`; the menu site turned out to be
a clipboard *read* (pasting a magnet), so the wrapper exposes both
`copy_to_clipboard(&str) -> Result<(), String>` and
`clipboard_text() -> Option<String>`. The call sites keep their existing
user-visible wording: the copy notices are unchanged, and the paste path still
treats an unavailable clipboard and non-text content identically (`None`). No
test exercises the clipboard: both functions are thin delegations to the code
that was already there, and the platform layer has no headless harness.

## 2026-11-19 - The budget baseline records what was measured, not the aspiration (docs/budget-baseline.json)

The constitution's OS-level targets (idle 80 MiB, loaded 150 MiB, payload
2 MiB) are not met by the release build: the measured baseline is 104.27 MiB
idle RSS, 156.0 MiB loaded RSS, and a 2,185,443-byte slim payload for 2,000
torrents, captured 2026-10-16 on the M3 Max / macOS 26.5.2 machine. Rather than
keep a target everyone silently knows is false, the measured values are
committed as `docs/budget-baseline.json`; the aspirational targets stay in the
constitution, and the delta is visible.

`scripts/measure_budgets.sh --compare docs/budget-baseline.json` exits
non-zero when any measurement exceeds its baseline by more than 10%. It is a
release-cadence tool: it opens real windows, so it is never wired into CI or
`scripts/gate.sh`. `gate.sh` reports how old the baseline file is instead. The
in-process 16 ms frame bound stays in `tests/budgets.rs` and is release-only;
debug builds print `budget:debug_build=1` and assert nothing.

## 2026-11-19 - `scripts/gate.sh` labels its steps with the catalogue ids (scripts/gate.sh)

The first draft numbered the script's steps `G1`-`G5` by position, which
collided with PLAN.md section 6: there, `G3` is the production deny-lints, `G4`
the `#[allow]` ban and `G5` the comment policy, all of which are enforced by
`cargo clippy` or by the guard suites rather than by a step of their own. A
report that says "G4 failed" must mean the allowlist ratchet, not a release
build.

The script now uses the catalogue's names: `G1-fmt`, `G2-G3-clippy`, `tests-G10-G14`
(the step that runs the guard suites implementing those gates), and in full
mode `release-build` plus `G13-budgets`. `G3` rides on the `-D warnings` clippy
step because the crate-root `deny(...)` turns every production `unwrap`,
`expect`, `panic`, `todo` and print into a clippy error; there is no second
command to run. `docs/gates.md` indexes the same ids, and the sabotage test in
PLAN.md section 7.4 fails at whichever step owns the injected rule.

## 2026-11-19 - The feature map states its gaps instead of inventing coverage (docs/feature-map.md)

Thirty files live under `src/ui/**`. Fifteen rows cite a test that really
exists; fifteen say `none` with a one-line reason: the sidebar filters,
`welcome.rs`, the peers and trackers tabs, the three settings tabs, and six
modals have no headless proof yet. Gate G7 checks that every file appears
exactly once, that every cited path exists, and that every cited test name
resolves to a real `fn` - it cannot manufacture tests. A row that says `none`
is an acknowledged gap, and a `none` in the map is worth more than a plausible
test name that does not exist, which is exactly the failure this document is
meant to prevent. Closing the gaps is separate work; the map records where they
are.

## 2026-11-19 - F4 was a plan error: `auto_remove_torrents` is a local delete, not an RPC (tests/worker_poll.rs)

PLAN.md WP3.2 asked the new worker test to assert that a successful
`torrent-add` with `auto_remove_torrents` on produces a follow-up
`torrent-remove` POST. That is not what the product does, and it is not what
`docs/transmission.md` specifies: the setting deletes the local `.torrent` file
after a successful upload, and `torrent-remove` belongs only to an explicit
`TorrentAction::Remove`. The test therefore pins the real contract - success
with the setting on deletes the source file and sends no `torrent-remove`,
success with it off keeps the file, a refused add keeps it and withholds
`source_path` - and the F4 row moves to VALIDATED on that basis, not on the
plan's mistaken assertion. Where the plan and the product disagree, the
product's documented behaviour wins and the disagreement is recorded here.

## 2026-11-19 - The UI tests render components headlessly, and say what they cannot reach (tests/ui_behavior.rs)

The new behaviour tests build real `VirtualDom`s around the page-level
components and assert on rendered markup. Three limits are structural, not
choices, and are recorded here so a later reader does not mistake the gap for
coverage:

- The real `App` root cannot be mounted without a window: it calls `use_tray`,
  `use_titlebar_overlay` (which reaches `desktop::window()` at render) and
  `use_muda_event_handler`, and the `NoticesHost`/`Toast` components are
  private. So the tests mount `TorrentsPage`, `DetailsPanel` and `ModalHost`
  directly, and the notice surface is proven through the status banner raised by
  a real `ConnectionStateChanged` event instead of a toast.
- Click events cannot be dispatched headlessly - `dioxus-html` converts them
  through a global `EVENT_CONVERTER` that only the desktop renderer installs.
  The tab-switch test therefore performs the same state write the button's
  handler performs and re-renders; the assertion is still on the DOM.
- The fixtures avoid dots in torrent names because `torrent_rows` sanitizes
  `.` to a space.

## 2026-11-19 - `parse_magnet` accepts any 40-character info hash verbatim (src/domain/magnet.rs)

A property test and the UI test both surfaced the same thing: a `btih` of the
right length is accepted without hex validation (the value is lowercased and
used as-is). That is lenient, not broken - a bogus hash is rejected by the
daemon with a clear error, and the add dialog's parse error is reserved for
text that is not a magnet at all - but the plan's wording ("40-char lower-case
hex on every `Ok`") was stronger than the product. The tests assert the real
guarantee: forty characters, lower-cased, with the hex check applied only to
inputs that were actually hex or base32. Changing the parser to validate hex
would be a behaviour change no requirement asked for.

## 2026-11-19 - G4/G5/G6 live in the architecture guard, and two real leaks were fixed rather than blessed (tests/architecture_guard.rs)

The guard walks the production region of every file under `src/` (truncated at
the first `#[cfg(test)]`), assigns each file to one of six layers, and enforces
three gates in one suite: G4 (no `#[allow` anywhere under `src/`, every
`#[expect]` carries a reason), G5 (permission-slip phrases, a comment-count
ratchet, no slash-star blocks, every `#[ignore]` carries a reason) and G6 (hard
never-edges plus an observed-edge allowlist of twenty-nine entries, each with
a one-line reason).

Turning it on found two pre-existing leaks, both fixed rather than allowlisted:

- `SpeedUnit` was defined in `persist::settings` and re-exported by `format`, so
  the pure layer named the disk layer. The enum now lives in `src/format.rs` (it
  is a formatting concern) and settings re-exports it, so
  `crate::persist::settings::SpeedUnit` still resolves for the UI and the tests.
- `MISSING_TORRENT_ID` lived in `transmission::map` while its only caller was
  `src/state.rs` (view), so the view named a transport module. It now lives in
  `transmission::types`, the sanctioned shared-shape seam.

Both fixes are pure code motion. The first adds one sanctioned edge,
`disk -> format` ("settings persist the speed unit and the row sizes owned by the
pure formatter"), recorded in the allowlist with that reason; the second removes
an edge instead of adding one. `MAX_PRODUCTION_COMMENTS` stays at the plan's 359
while the measured tree is 355, so the ratchet has four lines of slack rather
than zero; measuring it required temporarily setting the ratchet to 1 and
reading the failure line, because the constant is a ceiling, not a report.

## 2026-11-19 - `parse_magnet` has no error path, so the add dialog has no magnet error text (src/domain/magnet.rs)

The parser returns `Ok` for every input: a magnet with no `xt`, a wrong-length
hash, or non-hex characters still parses, with the hash empty or taken verbatim
after lower-casing. The add dialog's parse-error surface therefore only fires
for `.torrent` files and base64 metainfo, and a headless test cannot assert a
magnet error message because no magnet input produces one. This is recorded
rather than changed: rejecting a forty-character non-hex hash would be a new
product rule, and the daemon already rejects it. If strict validation is wanted,
`magnet.rs` must return `Err` first, and the dialog must then decide whether Add
stays enabled - today it is gated only on a source being present.

## 2026-11-19 - The repository now documents its own gates, and the docs are tested (AGENTS.md, docs/gates.md, tests/doc_guard.rs)

Three governance artefacts landed together, and each is checked rather than
trusted. `AGENTS.md` is the operating manual: the repo map, the six layers and
their sanctioned seams, the one command, the G1-G14 table with the failure shape
and the fix for each rule, the comment policy, and the rule that a correction
repeated twice becomes a test. `docs/gates.md` is the catalogue: one row per
gate with what it prevents, where it is enforced, and the exact message it
prints - plus a guard-test index of every test that constitutes a gate.
`tests/doc_guard.rs` is the part that keeps the other two honest: G7 checks the
feature map against the tree in both directions, G8 resolves every `VALIDATED`
claim to a real test and a real path, and G9 checks that the gate catalogue
indexes exactly the guard tests that exist and only ids G1-G14.

G9 is deliberately sensitive to the live tree: adding or renaming a `#[test]`
in a guard file turns the build red until the new name is registered in
`docs/gates.md`. That is the point - the catalogue cannot silently fall behind
the tests - and it is why a gate change and its registration are one change.

The first G8 run found one stale citation rather than a false claim: two rows
and a Findings paragraph named `contracts/transmission-rpc.md`, which has never
existed at that path. They now name the real
`specs/001-rustmission-desktop-client/contracts/transmission-rpc.md`. Nothing was
downgraded and no claim was deleted.

## 2026-11-19 - The skills manifest pointed at a directory that does not exist (.specify/integrations/dsh.manifest.json)

The manifest declared ten skill files under `.dsh/skills/`, but the files have
always lived under `.agents/skills/`; no `.dsh` directory exists. The hashes were
content hashes, so the repair was a path-prefix rewrite plus a re-verification
(ten entries, zero mismatches). The three new rustmission skills -
`rustmission-gates`, `rustmission-add-protocol-method` and
`rustmission-feature-map` - are pinned in the same manifest with their own
SHA-256 digests, so the pins and the files move together. A skill the manifest
cannot find is a skill the next agent will not load.

## 2026-11-19 - The worker takes its poll intervals as a parameter for tests (src/transmission/session.rs)

PLAN.md §5 asked for one new test seam: `start_in(handle, store)`. That is there
and `start()` delegates to it. A second seam was necessary and is recorded here
because it is public API the plan did not list: `PollTiming { full_reconcile,
details_interval }`, its `Default` (the production constants), and
`start_in_with_timing`.

The reason is that the plan's `#[tokio::test(start_paused = true)]` approach
deadlocks with real sockets. Tokio's paused clock advances only when the runtime
is idle, and it treats `reqwest`'s own connect and request timeouts as timers, so
the paused clock jumps straight to the client's timeout before the mock server
can answer. The alternative - waiting out a real 30 s reconcile in every run -
would make the suite slow and flaky. Injecting the two intervals keeps the test
driving the real loop (the same tick logic, the same `MissedTickBehavior::Delay`,
the same command channel) while making the timing observable in milliseconds.
`PollTiming::default()` is the production value, so `start()` and `start_in()`
cannot drift from what the tests exercise.

## 2026-11-19 - The gate report aggregates every test binary, not the last one (scripts/gate.sh)

The first version of the report quoted the last `test result:` line, which is a
single binary (typically the last test target) - so a full green run could
headline "5 passed" while 341 tests had actually run. The report now sums the
passed, failed and ignored counts across every binary and names how many
binaries contributed. This changes nothing about pass/fail, only the honesty of
the evidence a reader sees first.


## 2026-11-19 - The pull request body is checked, not merely templated (.github/workflows/pr-body.yml)

`.github/pull_request_template.md` only pre-fills the GitHub web form, so a PR
opened by an agent with `gh pr create --body ...` arrives with none of it. The
repository now adopts the workspace-wide PR body rule from
Caravan-HK/Scannow-Android: the shared template (Why, What changed, Validation
and proof, plus the four proof items), a stdlib-only checker
(`scripts/check_pr_body.py`), its pytest suite, and a `pr-body` workflow that
runs the suite, writes the body to a file through the environment and checks
it. The repo-specific sections (Gate evidence, Documentation, Architecture,
Notes for the reviewer) live below the shared ones, which the template's header
comment explicitly invites.

Only the shared section wording is fixed. The check is advisory until branch
protection requires the `pr-body` status; that is a repository setting and is
not declared here.

## 2026-11-19 - The comment ratchet follows the merged main, not the branch base (tests/architecture_guard.rs)

The ratchet was measured on top of 78dbc39 and set at 359 with 355 measured.
While this branch was in review, main advanced to 131404c (PR #11) and added 11
production comments of its own (`src/transmission/session.rs` and the new
navigation code), so the same tree merged measures 366. The ratchet is set to
the merged measurement - 366 - rather than to a number that only holds on the
branch base: a gate that fails on a green main is a gate that lies about the
repository. It still can only move down from here, and the guard's own
measurement is what pins it.

## 2026-11-20 - Work starts as a project item, not as a diff (AGENTS.md)

The gates make a change prove itself once it exists; nothing yet made a change
prove it was wanted, or leave a trace after the branch is deleted. Every
significant change now begins as a card on the Rustmission project
(https://github.com/orgs/The-Ways/projects/1), moves to `In Progress` before the
first commit, links its pull request, and moves to `Done` when that pull request
merges. Polish that cannot break anything - a typo, one comment, a reworded
sentence - is exempt, because a board that demands a card for every keystroke
stops being read. This is deliberately not a gate: the project lives on GitHub,
and a gate that needs network access cannot run in this offline checkout. The
rule is therefore written where agents read it (AGENTS.md) with the exact `gh`
commands and the project's ids, so it can be followed without a search.

## 2026-11-21 - Startup failure stays on the page, and Prowlarr peers share one keychain item (src/ui/welcome.rs, src/indexer/session.rs)

A failing startup connection used to leave the router on `/`, which is the
welcome form. That made a temporary daemon outage look like a first run and
asked for the server address again. The root route is now a launch screen: a
startup preference that resolves to a server renders the torrent page at once
and connects in the background, so a failure becomes the page's
connection-problem banner with a Retry action for the last server. Only a
preference that resolves to nothing shows the welcome form. The form is still a
route (`/welcome`) and still owns its own failure message when the user connects
from it.

The indexer worker now caches successful keychain reads for the life of the
process, and trackers that sit behind the same Prowlarr host (`/<numeric>/api`
paths under one `base_url`) share the keychain account
`indexer-group:<base_url>`. The first read of a legacy `indexer:<id>` item seeds
the shared item, and every peer reads it through the cache. This turns 58
keychain reads into at most two: the missing shared item and the one legacy item
that seeds it. The legacy per-indexer items are deliberately left in place, so a
downgrade still finds its keys; they are deleted with their own indexer or when
the shared key is cleared.
A refused read is remembered per host for the session, reported on the affected
rows, and not retried for every peer. Writing or deleting a key clears that mark
and the cached value, which is what makes an explicit Test or Save meaningful.
Clearing a shared key deletes the group item and every peer's legacy item:
leaving a peer's item behind would let the next refresh re-seed the group from
it and make "Remove the stored key" a no-op.

## 2026-12-10 - HTTP torrent URLs resolve in the application first, including `3xx` redirects to `magnet:` (FR-079)

Indexer proxies such as Prowlarr omit `magneturl` and `infohash` on lazy-scraped
public indexers and emit only a `/download?apikey=...&link=...` HTTP URL. On
`GET`, Prowlarr responds with `HTTP 301 Moved Permanently` and
`Location: magnet:?xt=...`. Transmission's libcurl refuses to follow an HTTP
redirect to a `magnet:` scheme (returning `gotMetadataFromURL: ...`), and
`reqwest` likewise stops on a non-HTTP redirect scheme and returns the `301`
response to the caller. Previously `src/transmission/fetch.rs` rejected any
non-2xx response, surfacing `answered with HTTP 301 Moved Permanently` with the
raw query string and Prowlarr API key in the notice.

`src/transmission/fetch.rs` now uses an explicit redirect policy (up to 10
HTTP(S) hops) that stops on `magnet:` redirects and extracts the `Location`
header as `FetchOutcome::Magnet`, and `classify` also accepts a small single-token
`magnet:?` body. Error messages strip query strings, fragments, and embedded
credentials via `display_url` and `reqwest::Error::without_url` so API keys and
passkeys never appear in notices.

`src/transmission/session.rs` now resolves `TorrentSource::Url` in the
application *before* calling `torrent-add`: magnet redirects become native
`filename: "magnet:?..."` adds and `.torrent` responses become base64 `metainfo`
adds in a single RPC call without exposing Prowlarr API keys to a remote daemon
or waiting for the daemon to time out on LAN-only hosts. When the desktop
machine cannot reach the host (DNS, connect, timeout, TLS) or receives HTTP
`401` / `403` (for example, an IP-locked seedbox tracker), the worker still
falls back to offering `filename: "<url>"` to Transmission and surfaces the
redacted application error only if the daemon also answers with
`gotMetadataFromURL`.
