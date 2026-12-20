#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Writes the winget manifests for Anyway Route VERSION (Anyway.AnywayRoute), from the
# release's SHA256SUMS on GitHub, into manifests/a/Anyway/AnywayRoute/VERSION/ beside this
# script: the layout of github.com/microsoft/winget-pkgs. Submitting them there is a pull
# request to Microsoft's repository, made by hand (docs/packaging/windows.md, "winget").
#
# Usage: sh docs/packaging/winget/make-manifest.sh 0.1.0-alpha.3
# Needs: curl, sed, awk.

set -eu
version="${1:?usage: make-manifest.sh VERSION}"
repo="Anyway-Audio/anyway-route"
here=$(cd "$(dirname "$0")" && pwd)
msi="anyway-route-$version-x86_64-pc-windows-msvc.msi"
url="https://github.com/$repo/releases/download/v$version/$msi"

sha=$(curl -fsSL "https://github.com/$repo/releases/download/v$version/SHA256SUMS" |
  awk -v f="$msi" '$2 == f || $2 == "*" f { print toupper($1) }')
[ -n "$sha" ] || { echo "make-manifest.sh: SHA256SUMS of v$version has no line for $msi" >&2; exit 1; }

# The MSI's version, as packaging/windows/build-msi.ps1 makes it (Settings, Apps shows it).
msi_version=$(printf '%s\n' "$version" | awk -F'[.-]' '
  function out(base) {
    if ($1 > 255 || $2 > 255 || $3 > 64) exit 1
    printf "%d.%d.%d\n", $1, $2, $3 * 1000 + base; exit 0
  }
  $0 !~ /^[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?$/ { exit 1 }
  NF == 3 { out(900) }
  $5 > 99 { exit 1 }
  $4 == "alpha" { out(100 + $5) }
  $4 == "beta" { out(300 + $5) }
  $4 == "rc" { out(500 + $5) }
  { exit 1 }') || { echo "make-manifest.sh: '$version' has no MSI version" >&2; exit 1; }

out="$here/manifests/a/Anyway/AnywayRoute/$version"
mkdir -p "$out"
for t in "$here"/templates/*.yaml; do
  name=$(basename "$t")
  sed -e "s|@VERSION@|$version|g" -e "s|@URL@|$url|g" -e "s|@SHA256@|$sha|g" \
    -e "s|@MSI_VERSION@|$msi_version|g" "$t" >"$out/$name"
done
echo "Wrote $out:"
ls "$out"
echo "Check them with: winget validate --manifest $out   (on Windows)"
