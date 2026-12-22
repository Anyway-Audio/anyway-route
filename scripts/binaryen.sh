#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Fetches Binaryen (Apache-2.0), the tools scripts/page.sh splits the page's module with
# (wasm-metadce, wasm-opt, wasm-split), of the one version page.sh takes: the release archive
# for this machine from github.com/WebAssembly/binaryen, checked against the SHA-256 below, and
# unpacked under ~/.cache/anyway-route-tools (or the directory given). Prints the directory of
# the tools; scripts/page.sh looks there by itself. Needs curl, tar and sha256sum or shasum.
#
#   scripts/binaryen.sh [DIR]
set -euo pipefail
version=133
case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) plat=x86_64-linux; sum=2dc9c7813f5375db93d96ead4b78222fcc3e2677bbb832297af4797782a37489 ;;
    Linux-aarch64) plat=aarch64-linux; sum=89c07ea56faf38d0fbecf36ca8ec0721756716185f265b568e133d427f299bf8 ;;
    Darwin-arm64) plat=arm64-macos; sum=ad66da82ac13f163e424b1643f16c6dfcccc98b5966296b43e52d3cab04f84a8 ;;
    Darwin-x86_64) plat=x86_64-macos; sum=13a9b90be775c6389ce3d1f879cb8627bea56708ba8c122983941d53a8199b95 ;;
    *)
        echo "error: no Binaryen release is named here for $(uname -s) $(uname -m); build version_$version and name its bin directory in BINARYEN_BIN" >&2
        exit 1
        ;;
esac
dir="${1:-$HOME/.cache/anyway-route-tools}"
bin="$dir/binaryen-version_$version/bin"
if [ -x "$bin/wasm-split" ]; then
    echo "$bin"
    exit 0
fi
mkdir -p -- "$dir"
archive="binaryen-version_$version-$plat.tar.gz"
tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
curl -fsSL -o "$tmp/$archive" "https://github.com/WebAssembly/binaryen/releases/download/version_$version/$archive"
if command -v sha256sum >/dev/null 2>&1; then
    have="$(sha256sum "$tmp/$archive" | awk '{ print $1 }')"
else
    have="$(shasum -a 256 "$tmp/$archive" | awk '{ print $1 }')"
fi
if [ "$have" != "$sum" ]; then
    echo "error: $archive has SHA-256 $have, not $sum; nothing was unpacked" >&2
    exit 1
fi
tar -xzf "$tmp/$archive" -C "$dir"
if [ ! -x "$bin/wasm-split" ]; then
    echo "error: $archive did not hold binaryen-version_$version/bin/wasm-split" >&2
    exit 1
fi
echo "$bin"
