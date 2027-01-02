#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds the macOS installer package for Anyway Route (docs/packaging/macos.md):
#   /usr/local/bin/anyway-route
#   /usr/local/share/anyway-route/launchd/audio.anyway.route.plist  (dist/launchd; with
#                                       DRIVER it runs `anyway-route run --card virtual`)
#   /usr/local/share/anyway-route/start-agent.sh, uninstall.sh
#   /usr/local/share/doc/anyway-route/  LICENSE, README.md, CHANGELOG.md, COMMERCIAL.md,
#                                       TRADEMARKS.md, THIRD-PARTY-NOTICES.txt
#   /Library/Audio/Plug-Ins/HAL/Anyway.driver  (with DRIVER: the Anyway Card, the system's
#                                       virtual sound card that --card virtual drives)
# and a postinstall that starts the launchd agent for the user at the screen.
#
# DRIVER (environment): the Anyway.driver bundle to ship, built by Anyway Stream's
# macos-driver/build.sh at the release of anyway-card-bridge this program is built on
# (release.yml), and signed before, by the caller. With it, the preinstall removes the driver
# in place and a legacy Paradiso.driver, and the postinstall restarts Core Audio so that it
# loads the new one. Without it the package carries no driver and touches none.
#
# Usage: sh packaging/macos/build-pkg.sh VERSION BINARY DOCDIR OUT.pkg [INSTALLER-IDENTITY]
# With INSTALLER-IDENTITY ("Developer ID Installer: ..."), the package is signed with it
# (pkgbuild --sign, with a timestamp). The binary is signed before, by the caller.
#
# KIT (environment): a folder. With it no package is built (OUT.pkg is not read; give -): the
# package's payload is left in KIT/root, its scripts in KIT/scripts and, with DRIVER, the
# component list in KIT/components.plist, for a `pkgbuild` run later by the caller. This is how
# release.yml keeps the signing keys away from this script: its build job makes the kit, and
# its job "mac-sign", which holds the keys and runs nothing from the repository, signs the
# two programs in KIT/root and runs the pkgbuild line at the end of this file (as its unsigned
# twin "mac-unsigned" does, with no keys). Keep the three lines in step.
# Runs on macOS (pkgbuild).

set -eu
version=$1 bin=$2 docdir=$3 out=$4 identity=${5:-}
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
kit=${KIT:-}
if [ -n "$kit" ]; then
  mkdir -p "$kit"
  kit=$(cd "$kit" && pwd)
  root="$kit/root" scripts="$kit/scripts" components="$kit/components.plist"
  [ ! -e "$root" ] && [ ! -e "$scripts" ] || { echo "KIT=$kit already holds a payload" >&2; exit 1; }
  mkdir "$root" "$scripts"
else
  root=$(mktemp -d)
  scripts=$(mktemp -d)
  components="$root.components.plist"
  trap 'rm -rf "$root" "$components" "$scripts"' EXIT
fi

install -d "$root/usr/local/bin" "$root/usr/local/share/anyway-route/launchd" "$root/usr/local/share/doc/anyway-route"
install -m 0755 "$bin" "$root/usr/local/bin/anyway-route"
install -m 0644 "$repo/dist/launchd/audio.anyway.route.plist" "$root/usr/local/share/anyway-route/launchd/"
install -m 0755 "$here/start-agent.sh" "$here/uninstall.sh" "$root/usr/local/share/anyway-route/"
for f in LICENSE README.md CHANGELOG.md COMMERCIAL.md TRADEMARKS.md THIRD-PARTY-NOTICES.txt; do
  install -m 0644 "$docdir/$f" "$root/usr/local/share/doc/anyway-route/"
done

driver=${DRIVER:-}
cp "$here/scripts/"* "$scripts/"
# Run as root by the postinstall from the package's own scripts (Installer's root-owned copy),
# never from /usr/local, which a user may be able to write.
install -m 0755 "$here/restart-core-audio.sh" "$here/put-back-driver.sh" "$here/start-console-agent.sh" "$scripts/"
set -- --root "$root" --scripts "$scripts" --identifier audio.anyway.route.pkg \
  --version "$version" --install-location / --ownership recommended
if [ -n "$driver" ]; then
  [ -f "$driver/Contents/MacOS/Anyway" ] || { echo "DRIVER=$driver is not an Anyway.driver bundle" >&2; exit 1; }
  hal="$root/Library/Audio/Plug-Ins/HAL"
  install -d "$hal"
  # -RX: no extended attributes (COPYFILE_DISABLE keeps pkgbuild from adding ._ files too).
  cp -RX "$driver" "$hal/Anyway.driver"
  # The scripts' sign that this package carries the driver.
  : >"$scripts/with-driver"
  # A package with the card runs the engine on it: the agent's template gets --card virtual
  # (the packaging's choice, as Linux's service.env; the engine's own default stays device).
  template="$root/usr/local/share/anyway-route/launchd/audio.anyway.route.plist"
  awk '{ print } /^[[:space:]]*<string>run<\/string>[[:space:]]*$/ {
      match($0, /^[[:space:]]*/); pad = substr($0, 1, RLENGTH)
      print pad "<string>--card</string>"; print pad "<string>virtual</string>"; n++ }
    END { exit n == 1 ? 0 : 1 }' "$template" >"$template.new" ||
    { echo "dist/launchd/audio.anyway.route.plist: no single <string>run</string> to add --card virtual after" >&2; exit 1; }
  mv -f "$template.new" "$template"
  chmod 0644 "$template"
  args=$(plutil -extract ProgramArguments json -o - "$template")
  [ "$args" = '["PROGRAM_PATH","run","--card","virtual","--wait-for-ports"]' ] ||
    { echo "the agent's template runs $args, not run --card virtual" >&2; exit 1; }
  # Installed where it is, never "relocated" to a copy of the bundle found elsewhere.
  # And always: a driver of the same version number already there (one built by hand, of
  # another shared-memory layout) is no reason to skip it.
  pkgbuild --analyze --root "$root" "$components" >/dev/null
  i=0
  while /usr/libexec/PlistBuddy -c "Print :$i" "$components" >/dev/null 2>&1; do
    for key in BundleIsRelocatable BundleIsVersionChecked; do
      /usr/libexec/PlistBuddy -c "Set :$i:$key false" "$components" 2>/dev/null ||
        /usr/libexec/PlistBuddy -c "Add :$i:$key bool false" "$components"
    done
    i=$((i + 1))
  done
  set -- "$@" --component-plist "$components"
fi
if [ -n "$kit" ]; then
  echo "Left the package's payload in $kit (root, scripts$([ -n "$driver" ] && echo ', components.plist')): no package built"
  exit 0
fi
if [ -n "$identity" ]; then
  set -- "$@" --sign "$identity" --timestamp
fi
COPYFILE_DISABLE=1 pkgbuild "$@" "$out"
echo "Built $out"
