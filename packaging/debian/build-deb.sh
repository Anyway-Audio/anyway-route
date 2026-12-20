#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds anyway-route_<debian version>_<arch>.deb with nfpm (packaging/debian/nfpm.yaml).
# Usage: sh packaging/debian/build-deb.sh VERSION ARCH BINARY DOCDIR OUTDIR
#   ARCH: amd64 or arm64. DOCDIR holds LICENSE, README.md, CHANGELOG.md, COMMERCIAL.md,
#   TRADEMARKS.md and THIRD-PARTY-NOTICES.txt. Needs nfpm on PATH. Run from the repository.

set -eu
version=$1 arch=$2 bin=$3 docdir=$4 outdir=$5
case "$arch" in amd64 | arm64) ;; *) echo "build-deb.sh: arch '$arch' is not amd64 or arm64" >&2; exit 1 ;; esac
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/user" "$stage/system" "$stage/doc" "$outdir"

# The units of dist/, with the program at /usr/bin; the system unit with no --interface by
# default (the program chooses, as everywhere else), its arguments from /etc/default.
sed 's|^ExecStart=%h/.local/bin/anyway-route |ExecStart=/usr/bin/anyway-route |' \
  "$repo/dist/systemd/user/anyway-route.service" >"$stage/user/anyway-route.service"
sed -e 's|/usr/local/bin/anyway-route|/usr/bin/anyway-route|g' \
  -e 's|^Environment="ANYWAY_ROUTE_ARGS=--interface eth0"$|Environment=ANYWAY_ROUTE_ARGS=|' \
  "$repo/dist/systemd/anyway-route.service" >"$stage/system/anyway-route.service"
grep -q '^ExecStart=/usr/bin/anyway-route ' "$stage/user/anyway-route.service"
grep -q '^ExecStart=/usr/bin/anyway-route ' "$stage/system/anyway-route.service"
grep -q '^Environment=ANYWAY_ROUTE_ARGS=$' "$stage/system/anyway-route.service"

for f in README.md CHANGELOG.md COMMERCIAL.md TRADEMARKS.md THIRD-PARTY-NOTICES.txt; do
  cp "$docdir/$f" "$stage/doc/"
done
cp "$here/README.Debian" "$stage/doc/"
{
  echo "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/"
  echo "Upstream-Name: anyway-route"
  echo "Source: https://github.com/Anyway-Audio/anyway-route"
  echo ""
  echo "Files: *"
  echo "Copyright: 2026 Chase Fiore"
  echo "License: AGPL-3.0-or-later"
  echo " The full text follows. The licences of the libraries built into the program are in"
  echo " /usr/share/doc/anyway-route/THIRD-PARTY-NOTICES.txt."
  echo " ."
  sed -e 's/^$/./' -e 's/^/ /' "$docdir/LICENSE"
} >"$stage/doc/copyright"

bin_abs=$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")
esc() { printf '%s' "$1" | sed 's/[&|\\]/\\&/g'; }
sed -e "s|@VERSION@|$(esc "$version")|g" -e "s|@DEB_ARCH@|$arch|g" -e "s|@BIN@|$(esc "$bin_abs")|g" \
  -e "s|@STAGE@|$(esc "$stage")|g" -e "s|@REPO@|$(esc "$repo")|g" "$here/nfpm.yaml" >"$stage/nfpm.yaml"
mkdir -p "$outdir"
outdir=$(cd "$outdir" && pwd)
nfpm package --config "$stage/nfpm.yaml" --packager deb --target "$outdir/"
ls -l "$outdir"/*.deb
