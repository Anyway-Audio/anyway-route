#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Fetches Binaryen (Apache-2.0), the tools scripts/page.sh splits the page's module with
# (wasm-metadce, wasm-opt, wasm-split, wasm-dis), of the one release page.sh takes: the archive
# for this machine from github.com/WebAssembly/binaryen, checked against the SHA-256 below, and
# unpacked under ~/.cache/anyway-route-tools (or the directory given). Prints the directory of
# the tools; scripts/page.sh looks there by itself. Needs curl, tar and sha256sum or shasum.
#
#   scripts/binaryen.sh [DIR]         fetch it (a copy already there is kept only when its
#                                     tools are the release's, byte for byte)
#   scripts/binaryen.sh --verify BIN  whether the tools in BIN are the release's: by their
#                                     SHA-256, not by the version they print
#
# A copy is unpacked under a temporary name and moved into place whole, so one that was cut
# short is never taken for the release.
#
# If the release is no longer there to fetch: the page built into the program
# (tools/anyway-route-cli/page) is checked in, so building the engine needs none of this. To
# build the page, build Binaryen from its source at the tag version_133 and name its bin
# directory in BINARYEN_BIN. A build of your own gives the same split only if it is the same
# code, so compare its page with the one checked in (scripts/page.sh --check) before any
# --embed.
set -euo pipefail
version=133
# The archive's SHA-256, then the SHA-256 of each file of it the split runs (the tools, and on
# macOS the library they load).
case "$(uname -s)-$(uname -m)" in
    Linux-x86_64)
        plat=x86_64-linux
        sum=2dc9c7813f5375db93d96ead4b78222fcc3e2677bbb832297af4797782a37489
        files="4bf081365684646acef187628ff26669b409e4291765a97e8cfd006e823d4758 bin/wasm-split
1a47c3bb9e82fc0b49ab6a394eb76ac6470611764878a026d2ad5838d16b67a8 bin/wasm-metadce
8f25e9fd5db0fc5f210003aaa432922feb2e52d309e430def2f929e34da9466b bin/wasm-opt
6471fa3f7906edff1fabceef9130f617a222bd12bbef488d9301d06cfd021875 bin/wasm-dis"
        ;;
    Linux-aarch64)
        plat=aarch64-linux
        sum=89c07ea56faf38d0fbecf36ca8ec0721756716185f265b568e133d427f299bf8
        files="5bbac653b02ea6437d4cd7a4578d5530ef616e43291a42dc9b0057f32e77f3f8 bin/wasm-split
45c2dc610a5590724b43a5e7cbbfbd36d79037f2792caf84a0446650211159d2 bin/wasm-metadce
e5a823487bb83ed522625cc5d9c383e94e0479bfdb1ba387a387505df27daa6a bin/wasm-opt
9cfdf6c45f4668783ac44b07b3aba22664a250914a3e9e1fd11bb1f1c763d8a8 bin/wasm-dis"
        ;;
    Darwin-arm64)
        plat=arm64-macos
        sum=ad66da82ac13f163e424b1643f16c6dfcccc98b5966296b43e52d3cab04f84a8
        files="8738a2272cc9b3accf86c9e2a836c0de8f34b141dd0df6f05cb7a5c9d04c53bf bin/wasm-split
61c8497824813e6d7631c52c5c9e57a71f8528863397fa7781f7a0c8c65b08f4 bin/wasm-metadce
81041e09f332df94db1c2009a64d8f3b85f0431a2c920ccd014d3ceebb343402 bin/wasm-opt
5be72355404cb0332d74bc9a84384a52371696c599c54909baaa8d377f27665c bin/wasm-dis
61055e190d84d5db6d1dec63456e0c24dad324ecfd4d2e23740dca217ed89e5a lib/libbinaryen.dylib"
        ;;
    Darwin-x86_64)
        plat=x86_64-macos
        sum=13a9b90be775c6389ce3d1f879cb8627bea56708ba8c122983941d53a8199b95
        files="286ab34daeb4b5e7e9faf8348f2b2a6bc75260797939490f3232582c4a19fc60 bin/wasm-split
d4fb48c633e0eceacba9d28c96ce778f7f6cd5f52710e5fc2faec9bb5ee5f411 bin/wasm-metadce
e26344b1d0d0986ac4a1090f58e478470eb2a52ba0625ae9a0f880511bb31d51 bin/wasm-opt
68dae8fa907067d94f1c072040e419db55880585d6c86aca792ead9789e7c0f9 bin/wasm-dis
26388343133e968f58c18807552b83c43944d11cf512e3920798890adc554f38 lib/libbinaryen.dylib"
        ;;
    *)
        echo "error: no Binaryen release is named here for $(uname -s) $(uname -m); build version_$version from its source and name its bin directory in BINARYEN_BIN" >&2
        exit 1
        ;;
esac
sha() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{ print $1 }'
    else
        shasum -a 256 "$1" | awk '{ print $1 }'
    fi
}
# Whether the release's files are under $1 (the directory that holds bin), each by its hash.
# Says the first that is not on stderr when $2 is "say".
verified() {
    local want rel have
    while read -r want rel; do
        if [ ! -f "$1/$rel" ]; then
            if [ "${2:-}" = say ]; then echo "$1/$rel is not there" >&2; fi
            return 1
        fi
        have="$(sha "$1/$rel")"
        if [ "$have" != "$want" ]; then
            if [ "${2:-}" = say ]; then echo "$1/$rel has SHA-256 $have, not the release's $want" >&2; fi
            return 1
        fi
    done <<<"$files"
}
if [ "${1:-}" = --verify ]; then
    if [ $# -ne 2 ] || [ ! -d "$2" ]; then
        echo "usage: scripts/binaryen.sh --verify BIN" >&2
        exit 2
    fi
    verified "$(cd "$2/.." && pwd -P)" say
    exit
fi
dir="${1:-$HOME/.cache/anyway-route-tools}"
home="$dir/binaryen-version_$version"
if verified "$home"; then
    echo "$home/bin"
    exit 0
fi
mkdir -p -- "$dir"
archive="binaryen-version_$version-$plat.tar.gz"
url="https://github.com/WebAssembly/binaryen/releases/download/version_$version/$archive"
# Beside its place, so that the move into it is a rename.
tmp="$(mktemp -d "$dir/.binaryen-fetch.XXXXXX")"
trap 'rm -rf -- "$tmp"' EXIT
if ! curl -fsSL -o "$tmp/$archive" "$url"; then
    echo "error: $url could not be fetched. If the release is gone: the page built into the program is checked in and needs none of this; to build the page, build Binaryen from its source at the tag version_$version, name its bin directory in BINARYEN_BIN, and compare with scripts/page.sh --check (scripts/binaryen.sh says more at its head)" >&2
    exit 1
fi
have="$(sha "$tmp/$archive")"
if [ "$have" != "$sum" ]; then
    echo "error: $archive has SHA-256 $have, not $sum; nothing was unpacked" >&2
    exit 1
fi
tar -xzf "$tmp/$archive" -C "$tmp"
if ! verified "$tmp/binaryen-version_$version" say; then
    echo "error: $archive did not hold the tools this names; nothing was put in place" >&2
    exit 1
fi
# A copy there that is not the release's (cut short, or changed) gives way.
if [ -e "$home" ]; then
    mv -- "$home" "$tmp/replaced"
fi
if ! mv -- "$tmp/binaryen-version_$version" "$home" 2>/dev/null && ! verified "$home"; then
    echo "error: $home could not be put in place" >&2
    exit 1
fi
echo "$home/bin"
