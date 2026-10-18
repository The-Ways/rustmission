#!/usr/bin/env bash
#
# T090 / FR-131 - build the distributable bundles with the Dioxus 0.7 bundler
# (docs/desktop.md section "Packaging").
#
# Usage:
#   scripts/bundle.sh macos|windows|linux|all
#
# Environment:
#   DRY_RUN=1   print the commands that would run; nothing is executed and a
#               missing `dx` is only a warning (the plan can be inspected on a
#               machine without the CLI).
#
# Formats: `dx bundle` selects package formats with `--package-types`, not via
# Dioxus.toml - the 0.7.10 config schema has no format key. This script
# spells out the documented sets and always builds with `--release` (without
# it `dx bundle` produces a dev-profile bundle):
#   macOS   -> macos (.app) + dmg (.dmg)             (dx default)
#   Windows -> nsis (single 64-bit .exe)             (dx default)
#   Linux   -> deb (.deb) + appimage (.AppImage)     (dx defaults to
#                                                     AppImage only)
#
# Hosts: `dx bundle --platform <p>` keeps the *host* target triple, so on a
# non-Windows host a "windows" bundle would try to wrap a Mach-O/ELF binary
# into a .exe. The script refuses such a platform instead of emitting a broken
# artefact; `all` builds what this host can build and reports the rest.
#
# Icons: `[bundle] icon = ["assets/icon.svg"]` is the single source. The
# 0.7.10 bundler consumes SVG natively for Linux packages only; macOS needs
# .icns/.png and Windows needs a .ico, and the bundler cannot rasterize SVG
# (see docs/DECISIONS.md, 2026-10-16). The macOS branch exports a .icns from
# the SVG and installs it into the finished .app. On Windows the exe icon is
# compiled in from the first `.ico` in `[bundle] icon`; with only the SVG
# present the exe keeps the Dioxus default.
#
# macOS declarations: the 0.7.10 bundler generates the .app's Info.plist from
# Dioxus.toml and has no key for individual entries (`[bundle.macos]
# info_plist_path` replaces the generated file wholesale), so `CFBundleURLTypes`
# (the `magnet:` scheme, FR-125) and `CFBundleDocumentTypes` (`.torrent`
# documents, opened from the OS like Add Torrent) are patched into the finished
# .app with `plutil`, right after the icon. Without them LaunchServices never
# hands a magnet link or a .torrent to rustmission on macOS
# (`src/platform/magnet.rs::register_handler` is a true no-op there).
# `dx` assembles the .dmg from the .app inside the same run, before this
# script can patch it, so the branch rebuilds the .dmg from the patched .app
# with the same `hdiutil create` invocation `dx` uses for it (dioxus-cli
# 0.7.10 `src/bundler/macos.rs`), and the disk image carries the patch too.
#
# macOS signing: `dx` leaves the .app unsigned - the Mach-O keeps the linker's
# ad-hoc signature, but the bundle carries no `_CodeSignature`, which macOS
# reports as `code has no resources but signature indicates they must be
# present`. On the machine that built it that is invisible; on a downloaded
# copy it fails the same check under Gatekeeper and the app is refused with
# "is damaged and can't be opened", which right-click -> Open cannot override
# the way it overrides the "unverified developer" prompt. The branch therefore
# re-signs the bundle ad-hoc, last, once the icon and the plist declarations
# are in place so the seal covers them, and asserts the signature validates.
#
# LICENSE (FR-131) ships through `[bundle] resources`; a real run stops before
# building if the file is missing.

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ICON_SRC="assets/icon.svg"
ICON_WORK_DIR="target/bundle-icons"

# The Info.plist declarations injected into the macOS .app (see the header).
# `magnet` is the scheme the General settings toggle advertises on macOS;
# `torrent` documents are the launched-from-the-OS variant of Add Torrent.
MAGNET_URL_TYPES_JSON='[{"CFBundleURLName":"info.theways.rustmission","CFBundleURLSchemes":["magnet"]}]'
TORRENT_DOCUMENT_TYPES_JSON='[{"CFBundleTypeExtensions":["torrent"],"CFBundleTypeName":"BitTorrent Metainfo File","CFBundleTypeRole":"Viewer","LSHandlerRank":"Owner"}]'

case "${DRY_RUN:-0}" in
  1|true|yes|on) DRY_RUN=1 ;;
  *) DRY_RUN=0 ;;
esac

say()  { printf '%s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die()  { printf 'error: %s\n' "$*" >&2; exit 1; }

# run: execute a command, or print it when DRY_RUN=1.
run() {
  if [ "$DRY_RUN" = "1" ]; then
    printf 'would run:'
    printf ' %s' "$@"
    printf '\n'
  else
    "$@"
  fi
}

usage() {
  cat <<'EOF'
usage: scripts/bundle.sh macos|windows|linux|all

  macos    macOS .app and .dmg          (requires a macOS host)
  windows  single 64-bit NSIS installer (requires a Windows host)
  linux    .deb and AppImage            (requires a Linux host)
  all      every platform this host can build, skipping the rest

DRY_RUN=1 prints the commands instead of running them.
EOF
}

host_platform() {
  case "$(uname -s)" in
    Darwin) echo macos ;;
    Linux)  echo linux ;;
    MINGW*|MSYS*|CYGWIN*) echo windows ;;
    *) echo unknown ;;
  esac
}

# refuse_reason <platform>: the reason that platform cannot be built on this
# host, or the empty string when it can.
refuse_reason() {
  case "$1" in
    macos)
      if [ "$HOST" != "macos" ]; then
        echo "the macOS bundle (.app/.dmg) needs the Apple toolchain (hdiutil, codesign, iconutil), which only exists on macOS"
      fi
      ;;
    windows)
      if [ "$HOST" != "windows" ]; then
        echo "a Windows installer needs a Windows .exe built by the Windows toolchain; dx keeps the host triple, so this host would package the wrong binary format"
      fi
      ;;
    linux)
      if [ "$HOST" != "linux" ]; then
        echo "the Linux bundles need an ELF binary and linuxdeploy (an ELF tool) for the AppImage; this host cannot produce them"
      fi
      ;;
  esac
}

# ---- preflight -------------------------------------------------------------

if [ "$#" -gt 1 ]; then
  usage >&2
  die "expected exactly one platform argument, got $#"
fi

REQUEST="${1:-}"
case "$REQUEST" in
  macos|windows|linux|all) ;;
  -h|--help) usage; exit 0 ;;
  "") usage >&2; die "missing platform argument" ;;
  *) usage >&2; die "unknown platform '$REQUEST'" ;;
esac

cd "$ROOT_DIR"
HOST="$(host_platform)"
if [ "$HOST" = "unknown" ]; then
  die "unsupported host '$(uname -s)'"
fi

if ! command -v dx >/dev/null 2>&1; then
  if [ "$DRY_RUN" = "1" ]; then
    warn "dx is not on PATH; printing the commands a real run would execute"
  else
    die "dx is not on PATH. Install the Dioxus 0.7 CLI that matches Cargo.lock (dioxus 0.7.10): cargo install dioxus-cli --version 0.7.10 --locked"
  fi
fi

if [ ! -f LICENSE ]; then
  if [ "$DRY_RUN" = "1" ]; then
    warn "LICENSE is missing from the repository root; a real bundle would stop here (FR-131)"
  else
    die "LICENSE is missing from the repository root. FR-131 requires it in every bundle; Dioxus.toml already lists it in [bundle].resources."
  fi
fi

if [ "$REQUEST" != "all" ]; then
  reason="$(refuse_reason "$REQUEST")"
  if [ -n "$reason" ]; then
    die "cannot bundle '$REQUEST' on this $(uname -s) host: $reason"
  fi
else
  for platform in macos windows linux; do
    if [ "$platform" != "$HOST" ]; then
      say "skipping $platform: $(refuse_reason "$platform")"
    fi
  done
fi

# ---- artefact reporting ----------------------------------------------------

artifacts_marker=""
cleanup() {
  if [ -n "$artifacts_marker" ] && [ -f "$artifacts_marker" ]; then
    rm -f "$artifacts_marker"
  fi
}
trap cleanup EXIT

new_marker() {
  artifacts_marker="$(mktemp "${TMPDIR:-/tmp}/rustmission-bundle-XXXXXX")"
}

# Print the artefacts the run just produced (everything under target/dx that
# the bundler wrote after new_marker).
list_artifacts() {
  if [ ! -d target/dx ]; then
    warn "target/dx does not exist; no artefacts to list"
    return 0
  fi
  local found
  found="$(find target/dx \
      \( -name '*.app' -o -name '*.dmg' -o -name '*.deb' -o -name '*.AppImage' -o -name '*.exe' \) \
      -newer "$artifacts_marker" -print 2>/dev/null | sort || true)"
  if [ -z "$found" ]; then
    warn "no new artefacts found under target/dx"
  else
    say "artefacts:"
    printf '%s\n' "$found"
  fi
}

# ---- macOS icon export -----------------------------------------------------

# svg_to_png <src.svg> <dest.png>; returns non-zero when no converter exists.
svg_to_png() {
  if command -v rsvg-convert >/dev/null 2>&1; then
    rsvg-convert --width 1024 --height 1024 --output "$2" "$1"
  elif command -v magick >/dev/null 2>&1; then
    magick -background none -density 384 "$1" -resize 1024x1024 "$2"
  elif [ "$HOST" = "macos" ] && command -v qlmanage >/dev/null 2>&1; then
    local ql_dir
    ql_dir="$(dirname "$2")/.ql-thumbnails"
    rm -rf "$ql_dir"
    mkdir -p "$ql_dir"
    qlmanage -t -s 1024 -o "$ql_dir" "$1" >/dev/null 2>&1
    mv "$ql_dir"/*.png "$2"
    rm -rf "$ql_dir"
  else
    return 1
  fi
}

# Export target/bundle-icons/icon.icns from assets/icon.svg.
export_macos_icns() {
  if [ ! -f "$ICON_SRC" ]; then
    warn "$ICON_SRC is missing; the .app keeps the default icon"
    return 1
  fi
  mkdir -p "$ICON_WORK_DIR"
  local png iconset size doubled
  png="$ICON_WORK_DIR/icon-1024.png"
  if ! svg_to_png "$ICON_SRC" "$png"; then
    warn "no SVG rasterizer found (looked for rsvg-convert, magick, qlmanage); the .app keeps the default icon"
    return 1
  fi
  iconset="$ICON_WORK_DIR/icon.iconset"
  rm -rf "$iconset"
  mkdir -p "$iconset"
  for size in 16 32 128 256 512; do
    doubled=$((size * 2))
    sips -z "$size" "$size" "$png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$doubled" "$doubled" "$png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns "$iconset" -o "$ICON_WORK_DIR/icon.icns"
  say "exported $ICON_WORK_DIR/icon.icns from $ICON_SRC"
}

# Install the exported .icns into the .app.
#
# The filename matches what the bundler itself uses ("Rustmission", the
# PascalCase binary name).
install_macos_icns() {
  local app="$1" icns
  icns="$ICON_WORK_DIR/icon.icns"
  if [ ! -f "$icns" ]; then
    return 0
  fi
  require_plutil
  cp "$icns" "$app/Contents/Resources/Rustmission.icns"
  if plutil -extract CFBundleIconFile raw "$app/Contents/Info.plist" >/dev/null 2>&1; then
    plutil -replace CFBundleIconFile -string "Rustmission.icns" "$app/Contents/Info.plist"
  else
    plutil -insert CFBundleIconFile -string "Rustmission.icns" "$app/Contents/Info.plist"
  fi
  say "installed the icon into $app (Contents/Resources/Rustmission.icns)"
}

# The .app the most recent `dx bundle` wrote under target/dx, or empty when
# there is none.
#
# `dx` nests the packaged app as
# target/dx/<app>/bundle/<format>/<format>/<name>.app (dioxus-cli 0.7.10
# `bundle_macos_app` joins "macos" onto the directory the macOS output already
# lives in), so a fixed-depth glob matched nothing and the .app silently shipped
# without its icon or its registrations. `find` is depth-agnostic, and the
# `*/bundle/*` path keeps the intermediate app dx also writes under
# target/dx/<app>/release/macos/ out of the running: only the bundled .app is the
# one the .dmg is assembled from.
newest_macos_app() {
  local app="" candidate
  while IFS= read -r candidate; do
    if [ -z "$app" ] || [ "$candidate" -nt "$app" ]; then
      app="$candidate"
    fi
  done < <(find target/dx -type d -path '*/bundle/*' -name '*.app' -print 2>/dev/null || true)
  printf '%s' "$app"
}

# ---- macOS Info.plist declarations and .dmg rebuild ------------------------

# plutil ships with macOS. Without it the scheme and document declarations
# cannot be made, and a .app that silently lacks them would look fine and still
# never receive a magnet or a .torrent, so a missing tool fails the run.
require_plutil() {
  if ! command -v plutil >/dev/null 2>&1; then
    die "plutil is required to declare the magnet: URL scheme and the .torrent document type in the bundle, and it is not on PATH"
  fi
}

# set_plist_value <plist> <key> <json>: set <key> to the JSON fragment,
# replacing an existing value so repeated runs converge on the same result.
# The bundler writes neither key, so the first run inserts and a later run
# (over an .app that already carries the declaration) replaces.
set_plist_value() {
  local plist="$1" key="$2" json="$3"
  if plutil -extract "$key" xml1 -o /dev/null "$plist" >/dev/null 2>&1; then
    plutil -replace "$key" -json "$json" "$plist"
  else
    plutil -insert "$key" -json "$json" "$plist"
  fi
}

# Declare the magnet: URL scheme (FR-125) and the .torrent document type in
# the .app, which is the only registration macOS offers.
declare_macos_handlers() {
  local app="$1" plist="$app/Contents/Info.plist"
  if [ ! -f "$plist" ]; then
    die "the .app at $app has no Contents/Info.plist; cannot declare the magnet: URL scheme and the .torrent document type"
  fi
  require_plutil
  set_plist_value "$plist" CFBundleURLTypes "$MAGNET_URL_TYPES_JSON"
  set_plist_value "$plist" CFBundleDocumentTypes "$TORRENT_DOCUMENT_TYPES_JSON"
  say "declared the magnet: scheme and .torrent documents in $plist"
}

# Ad-hoc sign the patched .app.
#
# See the header: `dx` ships the bundle unsigned, and a downloaded copy of an
# unsigned bundle is reported as damaged rather than as an unidentified
# developer. Signing last means the icon and the two plist declarations are
# covered by the seal.
sign_macos_app() {
  local app="$1"
  if ! command -v codesign >/dev/null 2>&1; then
    die "codesign is required to ad-hoc sign the bundle and it is not on PATH; a downloaded .app would be refused as damaged"
  fi
  codesign --force --sign - "$app"
  if ! codesign --verify --strict "$app" >/dev/null 2>&1; then
    die "the ad-hoc signature on $app does not validate; Gatekeeper would refuse the downloaded .app as damaged"
  fi
  say "signed $app ad-hoc, and the signature validates"
}

# Rebuild the .dmg around the patched .app.
#
# dioxus-cli 0.7.10 bundles the .app and the .dmg in one pass and assembles
# the .dmg before this script can patch anything, so the archive is reproduced
# here with the same shape and command `dx` uses: a staging directory holding
# the .app and an /Applications symlink, fed to `hdiutil create -format UDZO`.
# The replacement is written to a temporary path first, so a failing hdiutil
# leaves the .dmg `dx` wrote in place.
repack_macos_dmg() {
  local app="$1" dir dmg candidate app_name work
  dir="$(dirname "$app")"
  dmg=""
  for candidate in "$dir"/*.dmg; do
    if [ -f "$candidate" ] && { [ -z "$dmg" ] || [ "$candidate" -nt "$dmg" ]; }; then
      dmg="$candidate"
    fi
  done
  if [ -z "$dmg" ]; then
    warn "no .dmg next to $app; the .dmg dx wrote, if any, still carries the unpatched .app"
    return 0
  fi
  app_name="$(basename "$app")"
  work="$(mktemp -d "${TMPDIR:-/tmp}/rustmission-dmg-XXXXXX")"
  mkdir -p "$work/staging" "$work/out"
  cp -R "$app" "$work/staging/$app_name"
  ln -s /Applications "$work/staging/Applications"
  if hdiutil create \
      -volname "$(basename "$app" .app)" \
      -srcfolder "$work/staging" \
      -ov \
      -format UDZO \
      "$work/out/$(basename "$dmg")"; then
    mv -f "$work/out/$(basename "$dmg")" "$dmg"
    rm -rf "$work"
    say "rebuilt $dmg from the patched $app"
  else
    rm -rf "$work"
    die "hdiutil could not rebuild $dmg from the patched .app; the .app itself is patched, but the .dmg still carries the unpatched bundle"
  fi
}

# ---- platform builds -------------------------------------------------------

build_platform() {
  local platform="$1" app
  say "== bundling $platform =="
  case "$platform" in
    macos)
      if [ "$DRY_RUN" = "1" ]; then
        say "would run: export a .icns from $ICON_SRC to $ICON_WORK_DIR/icon.icns (rsvg-convert or magick or qlmanage, then sips + iconutil)"
      else
        export_macos_icns || true
        new_marker
      fi
      run dx bundle --platform macos --release --package-types macos --package-types dmg
      if [ "$DRY_RUN" = "1" ]; then
        say "would run: cp $ICON_WORK_DIR/icon.icns <Rustmission.app>/Contents/Resources/Rustmission.icns"
        say "would run: plutil -replace/-insert CFBundleIconFile -string Rustmission.icns <Rustmission.app>/Contents/Info.plist"
        say "would run: plutil -replace/-insert CFBundleURLTypes -json '$MAGNET_URL_TYPES_JSON' <Rustmission.app>/Contents/Info.plist"
        say "would run: plutil -replace/-insert CFBundleDocumentTypes -json '$TORRENT_DOCUMENT_TYPES_JSON' <Rustmission.app>/Contents/Info.plist"
        say "would run: codesign --force --sign - <Rustmission.app> && codesign --verify --strict <Rustmission.app>"
        say "would run: hdiutil create -volname Rustmission -srcfolder <staging: the patched Rustmission.app plus an /Applications symlink> -ov -format UDZO <the .dmg dx wrote>"
      else
        app="$(newest_macos_app)"
        # A `.app` that exists but is not patched would look fine and still
        # never receive a magnet link or a .torrent, so a miss fails the run
        # instead of shipping an unregistered bundle.
        if [ -z "$app" ]; then
          die "no .app under target/dx after 'dx bundle'; the icon, the magnet:/.torrent declarations, and the .dmg rebuild would all be skipped, and the bundle is not releasable"
        fi
        install_macos_icns "$app"
        declare_macos_handlers "$app"
        sign_macos_app "$app"
        repack_macos_dmg "$app"
        list_artifacts
      fi
      ;;
    windows)
      if [ "$DRY_RUN" != "1" ]; then
        new_marker
      fi
      run dx bundle --platform windows --release --target x86_64-pc-windows-msvc --package-types nsis
      if [ "$DRY_RUN" != "1" ]; then
        list_artifacts
      fi
      ;;
    linux)
      if [ "$DRY_RUN" != "1" ]; then
        new_marker
      fi
      run dx bundle --platform linux --release --package-types deb --package-types appimage
      if [ "$DRY_RUN" != "1" ]; then
        list_artifacts
      fi
      ;;
  esac
}

if [ "$REQUEST" = "all" ]; then
  build_platform "$HOST"
else
  build_platform "$REQUEST"
fi
