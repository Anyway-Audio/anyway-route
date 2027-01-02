#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds the Anyway installer for macOS (docs/packaging/macos.md): a product archive with three
# choices, all on by default, with the Customize button (packaging/macos/product/Distribution.in).
# Each choice is a package of its own:
#   app     audio.anyway.desktop.pkg  /Applications/Anyway.app
#   engine  audio.anyway.route.pkg    /usr/local/bin/anyway-route, the launchd agent's templates
#                                     (plain, and for the card), start-agent.sh, uninstall.sh, the
#                                     documents; postinstall starts the agent
#   card    audio.anyway.card.pkg     /Library/Audio/Plug-Ins/HAL/Anyway.driver; preinstall removes
#                                     the driver in place, postinstall restarts Core Audio
# The engine keeps the identifier of the single package of the releases before it
# (packaging/macos/build-pkg.sh), so that an update over that one replaces its receipt and files in
# place; the driver moves to the card's package, the way an update replaces it either way.
#
# Usage: sh packaging/macos/build-product.sh VERSION BINARY APP DOCDIR OUT.pkg [INSTALLER-IDENTITY]
#   BINARY: anyway-route, signed before by the caller. APP: Anyway.app (packaging/macos/
#   make-stub-app.sh makes a stand-in), signed before. DOCDIR: LICENSE, README.md, CHANGELOG.md,
#   COMMERCIAL.md, TRADEMARKS.md, THIRD-PARTY-NOTICES.txt. With INSTALLER-IDENTITY
#   ("Developer ID Installer: ..."), the product archive is signed with it (productbuild --sign,
#   with a timestamp); the component packages inside are not (the archive's signature covers
#   them, and notarization takes the archive).
# DRIVER (environment): the Anyway.driver bundle, built by Anyway Stream's macos-driver/build.sh
# at the release of anyway-card-bridge BINARY is built on, and signed before, by the caller.
# Without it there is no card package and no choice for it.
#
# KIT (environment): a folder. With it no package is built (OUT.pkg is not read; give -): what
# the packages are made from is left in KIT: root-app, root-engine, root-card, scripts-engine,
# scripts-card, card.plist, app.plist and Distribution.xml, for the pkgbuild and productbuild
# lines at the end of this file to be run later by the caller (release.yml's job that holds the
# keys, as for the single package). It needs no Mac tool: the component lists are written here.
# Keep those lines and the ones in the workflow in step.
# Runs on macOS (pkgbuild, productbuild); with KIT, on anything with a POSIX shell.

set -eu
version=$1 bin=$2 app=$3 docdir=$4 out=$5 identity=${6:-}
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
driver=${DRIVER:-}
# The app's own licence notices (scripts/third-party-notices.py --manifest-path apps/desktop/Cargo.toml
# --package anyway-desktop --target <the Mac triple>), carried by the app's package: never a placeholder.
app_notices=${APP_NOTICES:?APP_NOTICES: the THIRD-PARTY-NOTICES.txt of the app}
[ -s "$app_notices" ] || { echo "APP_NOTICES=$app_notices is empty or missing" >&2; exit 1; }
kit=${KIT:-}
if [ -n "$kit" ]; then
  mkdir -p "$kit"
  w=$(cd "$kit" && pwd)
  [ -z "$(ls -A "$w")" ] || { echo "KIT=$w is not empty" >&2; exit 1; }
else
  w=$(mktemp -d)
  trap 'rm -rf "$w"' EXIT
fi
[ -f "$bin" ] || { echo "no program at $bin" >&2; exit 1; }
[ -f "$app/Contents/Info.plist" ] || { echo "APP=$app is not an app bundle" >&2; exit 1; }
if [ -n "$driver" ]; then
  [ -f "$driver/Contents/MacOS/Anyway" ] || { echo "DRIVER=$driver is not an Anyway.driver bundle" >&2; exit 1; }
fi

# --- The engine.
root=$w/root-engine
install -d "$root/usr/local/bin" "$root/usr/local/share/anyway-route/launchd" "$root/usr/local/share/doc/anyway-route"
install -m 0755 "$bin" "$root/usr/local/bin/anyway-route"
launchd=$root/usr/local/share/anyway-route/launchd
install -m 0644 "$repo/dist/launchd/audio.anyway.route.plist" "$launchd/audio.anyway.route.plist"
# The agent's template for a Mac that has the Anyway Card: `run --card virtual` (the packaging's
# choice, as Linux's service.env; the engine's own default stays device). start-agent.sh takes
# this one when the driver is there, whichever package put it there.
awk '{ print } /^[[:space:]]*<string>run<\/string>[[:space:]]*$/ {
    match($0, /^[[:space:]]*/); pad = substr($0, 1, RLENGTH)
    print pad "<string>--card</string>"; print pad "<string>virtual</string>"; n++ }
  END { exit n == 1 ? 0 : 1 }' "$launchd/audio.anyway.route.plist" >"$launchd/audio.anyway.route.card.plist" ||
  { echo "dist/launchd/audio.anyway.route.plist: no single <string>run</string> to add --card virtual after" >&2; exit 1; }
chmod 0644 "$launchd/audio.anyway.route.card.plist"
install -m 0755 "$here/start-agent.sh" "$here/product/uninstall.sh" "$root/usr/local/share/anyway-route/"
for f in LICENSE README.md CHANGELOG.md COMMERCIAL.md TRADEMARKS.md THIRD-PARTY-NOTICES.txt; do
  install -m 0644 "$docdir/$f" "$root/usr/local/share/doc/anyway-route/"
done
mkdir "$w/scripts-engine"
cp "$here/product/engine/"* "$w/scripts-engine/"
install -m 0755 "$here/start-console-agent.sh" "$w/scripts-engine/"

# --- The app.
mkdir -p "$w/root-app/Applications" "$w/root-app/usr/local/share/doc/anyway"
install -m 0644 "$docdir/LICENSE" "$w/root-app/usr/local/share/doc/anyway/"
install -m 0644 "$app_notices" "$w/root-app/usr/local/share/doc/anyway/THIRD-PARTY-NOTICES.txt"
# -RX: no extended attributes (COPYFILE_DISABLE keeps pkgbuild from adding ._ files too).
cp -RX "$app" "$w/root-app/Applications/Anyway.app" 2>/dev/null || cp -R "$app" "$w/root-app/Applications/Anyway.app"
# Installed where it is, never "relocated" to a copy of the app found elsewhere (in Downloads,
# say), always replaced (no version check), and replaced whole (nothing of the old one stays
# inside the bundle). The settings of the app are not in the bundle.
component_plist() {
  cat <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<array>
  <dict>
    <key>BundleHasStrictIdentifier</key>
    <true/>
    <key>BundleIsRelocatable</key>
    <false/>
    <key>BundleIsVersionChecked</key>
    <false/>
    <key>BundleOverwriteAction</key>
    <string>upgrade</string>
    <key>RootRelativeBundlePath</key>
    <string>$1</string>
  </dict>
</array>
</plist>
PLIST
}
component_plist Applications/Anyway.app >"$w/app.plist"

# --- The card.
if [ -n "$driver" ]; then
  hal=$w/root-card/Library/Audio/Plug-Ins/HAL
  install -d "$hal"
  cp -RX "$driver" "$hal/Anyway.driver" 2>/dev/null || cp -R "$driver" "$hal/Anyway.driver"
  component_plist Library/Audio/Plug-Ins/HAL/Anyway.driver >"$w/card.plist"
  mkdir "$w/scripts-card"
  cp "$here/product/card/"* "$w/scripts-card/"
  # The card is put in as the single package puts it: the same files, never copies in the
  # source. Its preinstall removes a driver only when told the package carries one.
  install -m 0755 "$here/scripts/preinstall" "$here/put-back-driver.sh" "$here/restart-core-audio.sh" \
    "$here/start-console-agent.sh" "$w/scripts-card/"
  : >"$w/scripts-card/with-driver"
fi

# --- The Distribution file: without a driver, no choice for the card.
sed "s|@VERSION@|$version|g" "$here/product/Distribution.in" >"$w/Distribution.xml"
if [ -z "$driver" ]; then
  awk '/<line choice="card"\/>/ { next }
    /<choice id="card"/ { skip = 1 }
    skip { if (/<\/choice>/) skip = 0; next }
    /<pkg-ref id="audio.anyway.card.pkg"/ { next }
    { print }' "$w/Distribution.xml" >"$w/Distribution.new"
  mv "$w/Distribution.new" "$w/Distribution.xml"
  sed 's/ || choices.card.selected//' "$w/Distribution.xml" >"$w/Distribution.new"
  mv "$w/Distribution.new" "$w/Distribution.xml"
fi

if [ -n "$kit" ]; then
  echo "Left what the packages are made from in $w: no package built"
  exit 0
fi

# --- The packages, then the product archive. (The lines of release.yml's signing job are these.)
mkdir "$w/packages"
set -- --identifier audio.anyway.route.pkg --version "$version" --install-location / --ownership recommended
COPYFILE_DISABLE=1 pkgbuild --root "$w/root-engine" --scripts "$w/scripts-engine" "$@" "$w/packages/anyway-engine.pkg"
COPYFILE_DISABLE=1 pkgbuild --root "$w/root-app" --identifier audio.anyway.desktop.pkg --version "$version" \
  --install-location / --ownership recommended --component-plist "$w/app.plist" "$w/packages/anyway-app.pkg"
if [ -n "$driver" ]; then
  COPYFILE_DISABLE=1 pkgbuild --root "$w/root-card" --scripts "$w/scripts-card" --identifier audio.anyway.card.pkg \
    --version "$version" --install-location / --ownership recommended --component-plist "$w/card.plist" \
    "$w/packages/anyway-card.pkg"
fi
set -- --distribution "$w/Distribution.xml" --package-path "$w/packages" --version "$version"
if [ -n "$identity" ]; then
  set -- "$@" --sign "$identity" --timestamp
fi
COPYFILE_DISABLE=1 productbuild "$@" "$out"
echo "Built $out"
