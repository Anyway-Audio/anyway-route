#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds anyway_<debian version>_<arch>.deb, the Anyway desktop app, with nfpm
# (packaging/debian/nfpm-app.yaml).
# Usage: sh packaging/debian/build-deb-app.sh VERSION ARCH BINARY DOCDIR OUTDIR
#   ARCH: amd64 or arm64. BINARY: anyway-desktop built for it (the stub of packaging/desktop/stub
#   until the app is released with it). DOCDIR holds LICENSE, README.md, CHANGELOG.md,
#   COMMERCIAL.md, TRADEMARKS.md and THIRD-PARTY-NOTICES.txt (the notices of BINARY's build).
#   Needs nfpm and objdump (binutils) on PATH. Run from the repository.

set -eu
version=$1 arch=$2 bin=$3 docdir=$4 outdir=$5
case "$arch" in amd64 | arm64) ;; *) echo "build-deb-app.sh: arch '$arch' is not amd64 or arm64" >&2; exit 1 ;; esac
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/doc" "$stage/data" "$outdir"

# The least glibc the program needs: the newest GLIBC_x.y it asks for.
libc=$(objdump -T "$bin" | grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1)
[ -n "$libc" ] || { echo "build-deb-app.sh: no glibc symbols in $bin" >&2; exit 1; }

for f in README.md CHANGELOG.md COMMERCIAL.md TRADEMARKS.md THIRD-PARTY-NOTICES.txt; do
  cp "$docdir/$f" "$stage/doc/"
done
sh "$repo/packaging/desktop/stage-data.sh" "$version" "$stage/data"
{
  echo "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/"
  echo "Upstream-Name: anyway-route"
  echo "Source: https://github.com/Anyway-Audio/anyway-route"
  echo ""
  echo "Files: *"
  echo "Copyright: 2026 Chase Fiore"
  echo "License: AGPL-3.0-or-later"
  echo " The full text follows. The licences of the libraries built into the program are in"
  echo " /usr/share/doc/anyway/THIRD-PARTY-NOTICES.txt."
  echo " ."
  sed -e 's/^$/./' -e 's/^/ /' "$docdir/LICENSE"
} >"$stage/doc/copyright"

bin_abs=$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")
esc() { printf '%s' "$1" | sed 's/[&|\\]/\\&/g'; }
sed -e "s|@VERSION@|$(esc "$version")|g" -e "s|@DEB_ARCH@|$arch|g" -e "s|@BIN@|$(esc "$bin_abs")|g" \
  -e "s|@LIBC@|$libc|g" -e "s|@DATA@|$(esc "$stage/data")|g" -e "s|@STAGE@|$(esc "$stage")|g" \
  "$here/nfpm-app.yaml" >"$stage/nfpm.yaml"
outdir=$(cd "$outdir" && pwd)
nfpm package --config "$stage/nfpm.yaml" --packager deb --target "$outdir/"
ls -l "$outdir"/anyway_*.deb
