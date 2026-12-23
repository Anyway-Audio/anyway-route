#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Tests scripts/page-rustc.sh with a stand-in for rustc: what cargo hashes from the build
# machine does not reach it, two crates (or one with other features) stay apart, and arguments
# are passed on whole. Needs no Rust.
set -euo pipefail
cd "$(dirname "$0")"
work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT
printf '#!/bin/sh\nfor a in "$@"; do printf "%%s\\n" "$a"; done\n' >"$work/rustc"
chmod +x "$work/rustc"
fail() { echo "test-page-rustc: FAIL: $1" >&2; exit 1; }
# run VERSION CARGO-HASH [ARG ...]
run() {
    local version="$1" hash="$2"
    shift 2
    CARGO_PKG_NAME=some-crate CARGO_PKG_VERSION="$version" OUT_DIR="/t/build/some-crate-$hash/out" \
        ./page-rustc.sh "$work/rustc" --crate-name some_crate "a b" -C "metadata=$hash" "$@" |
        sed "s,/t/build/some-crate-$hash/out,OUT,"
}
linux="$(run 1.0.0 1111)"
[ "$linux" = "$(run 1.0.0 2222)" ] || fail "one crate differs by the build machine's hash"
grep -qx "a b" <<<"$linux" || fail "an argument was not passed on whole"
grep -q "^metadata=[0-9a-f]\{16\}$" <<<"$linux" || fail "no metadata"
grep -qx -- "--remap-path-prefix=OUT=/out/some-crate-1.0.0" <<<"$linux" || fail "OUT_DIR is not renamed"
meta() { grep "^metadata=" <<<"$1"; }
[ "$(meta "$linux")" != "$(meta "$(run 1.0.1 1111)")" ] || fail "two versions are not told apart"
[ "$(meta "$linux")" != "$(meta "$(run 1.0.0 1111 --cfg 'feature="x"')")" ] || fail "features are not told apart"
[ "$(./page-rustc.sh "$work/rustc" -vV)" = -vV ] || fail "a question to rustc was changed"
echo "test-page-rustc: all passed"
