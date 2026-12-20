#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds anyway-route_<debian version>_<arch>.deb, or anyway-route-desktop_..., with nfpm
# (packaging/debian/nfpm.yaml).
# Usage: sh packaging/debian/build-deb.sh VERSION ARCH BINARY DOCDIR OUTDIR [NAME]
#   ARCH: amd64 or arm64. DOCDIR holds LICENSE, README.md, CHANGELOG.md, COMMERCIAL.md,
#   TRADEMARKS.md and THIRD-PARTY-NOTICES.txt (the notices of BINARY's build). NAME:
#   anyway-route (the default: BINARY is the plain program) or anyway-route-desktop (BINARY is
#   built with the feature pipewire, the -pipewire archive's: it depends on libpipewire).
#   Needs nfpm on PATH. Run from the repository.

set -eu
version=$1 arch=$2 bin=$3 docdir=$4 outdir=$5 name=${6:-anyway-route}
case "$arch" in amd64 | arm64) ;; *) echo "build-deb.sh: arch '$arch' is not amd64 or arm64" >&2; exit 1 ;; esac
case "$name" in
  anyway-route) other=anyway-route-desktop pipewire="" suffix="" ;;
  # The -pipewire program's least libpipewire (docs/virtual-card.md); Ubuntu 24.04 renamed
  # the library's package (the 64-bit time_t transition).
  anyway-route-desktop) other=anyway-route suffix=", and its PipeWire sound card" pipewire="  - libpipewire-0.3-0t64 (>= 0.3.49) | libpipewire-0.3-0 (>= 0.3.49)" ;;
  *) echo "build-deb.sh: NAME '$name' is not anyway-route or anyway-route-desktop" >&2; exit 1 ;;
esac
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
echo "$name" >"$stage/marker"
{
  echo "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/"
  echo "Upstream-Name: anyway-route"
  echo "Source: https://github.com/Anyway-Audio/anyway-route"
  echo ""
  echo "Files: *"
  echo "Copyright: 2026 Chase Fiore"
  echo "License: AGPL-3.0-or-later"
  echo " The full text follows. The licences of the libraries built into the program are in"
  echo " /usr/share/doc/$name/THIRD-PARTY-NOTICES.txt."
  echo " ."
  sed -e 's/^$/./' -e 's/^/ /' "$docdir/LICENSE"
} >"$stage/doc/copyright"

bin_abs=$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")
esc() { printf '%s' "$1" | sed 's/[&|\\]/\\&/g'; }
sed -e "s|@NAME@|$name|g" -e "s|@OTHER@|$other|g" -e "s|@SUFFIX@|$suffix|" -e "s|^@PIPEWIRE@\$|$(esc "$pipewire")|" -e '/^$/d' \
  -e "s|@VERSION@|$(esc "$version")|g" -e "s|@DEB_ARCH@|$arch|g" -e "s|@BIN@|$(esc "$bin_abs")|g" \
  -e "s|@STAGE@|$(esc "$stage")|g" -e "s|@REPO@|$(esc "$repo")|g" "$here/nfpm.yaml" >"$stage/nfpm.yaml"
mkdir -p "$outdir"
outdir=$(cd "$outdir" && pwd)
nfpm package --config "$stage/nfpm.yaml" --packager deb --target "$outdir/"
ls -l "$outdir"/*.deb
