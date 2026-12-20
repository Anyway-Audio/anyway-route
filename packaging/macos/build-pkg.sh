#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds the macOS installer package for Anyway Route (docs/packaging/macos.md):
#   /usr/local/bin/anyway-route
#   /usr/local/share/anyway-route/launchd/audio.anyway.route.plist  (dist/launchd)
#   /usr/local/share/anyway-route/start-agent.sh, uninstall.sh
#   /usr/local/share/doc/anyway-route/  LICENSE, README.md, CHANGELOG.md, COMMERCIAL.md,
#                                       TRADEMARKS.md, THIRD-PARTY-NOTICES.txt
# and a postinstall that starts the launchd agent for the user at the screen.
#
# Usage: sh packaging/macos/build-pkg.sh VERSION BINARY DOCDIR OUT.pkg [INSTALLER-IDENTITY]
# With INSTALLER-IDENTITY ("Developer ID Installer: ..."), the package is signed with it
# (pkgbuild --sign, with a timestamp). The binary is signed before, by the caller.
# Runs on macOS (pkgbuild).

set -eu
version=$1 bin=$2 docdir=$3 out=$4 identity=${5:-}
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT

install -d "$root/usr/local/bin" "$root/usr/local/share/anyway-route/launchd" "$root/usr/local/share/doc/anyway-route"
install -m 0755 "$bin" "$root/usr/local/bin/anyway-route"
install -m 0644 "$repo/dist/launchd/audio.anyway.route.plist" "$root/usr/local/share/anyway-route/launchd/"
install -m 0755 "$here/start-agent.sh" "$here/uninstall.sh" "$root/usr/local/share/anyway-route/"
for f in LICENSE README.md CHANGELOG.md COMMERCIAL.md TRADEMARKS.md THIRD-PARTY-NOTICES.txt; do
  install -m 0644 "$docdir/$f" "$root/usr/local/share/doc/anyway-route/"
done

set -- --root "$root" --scripts "$here/scripts" --identifier audio.anyway.route.pkg \
  --version "$version" --install-location / --ownership recommended
if [ -n "$identity" ]; then
  set -- "$@" --sign "$identity" --timestamp
fi
COPYFILE_DISABLE=1 pkgbuild "$@" "$out"
echo "Built $out"
