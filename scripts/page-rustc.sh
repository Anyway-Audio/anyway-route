#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# rustc as scripts/page.sh calls it (RUSTC_WRAPPER), so that the page's module does not depend
# on the kind of machine that builds it. Cargo gives each crate a -C metadata hash, which goes
# into its symbols and so into the module's order and size. For a crate built for the build
# machine (a proc-macro, a build script) that hash takes in the machine's own target triple, and
# every crate that depends on one takes in its hash: so a Mac and a Linux machine built
# different modules from one source. Here the metadata is made from what the crate is instead:
# its names, version and features. The folder a build script writes to has cargo's hash in its
# name as well, and is named by the crate too.
rustc="$1"
shift
name=
features=
before=
for a in "$@"; do
    case "$before" in
        --crate-name) name="$a" ;;
        --cfg) features="$features $a" ;;
    esac
    before="$a"
done
# Not a crate: cargo asking rustc about itself.
[ -n "$name" ] && [ "$name" != ___ ] || exec "$rustc" "$@"
sha() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum; else shasum -a 256; fi
}
hash="$(printf '%s' "$name ${CARGO_PKG_NAME:-} ${CARGO_PKG_VERSION:-}$features" | sha | cut -c1-16)"
n=$#
while [ "$n" -gt 0 ]; do
    a="$1"
    shift
    case "$a" in metadata=*) a="metadata=$hash" ;; esac
    set -- "$@" "$a"
    n=$((n - 1))
done
if [ -n "${OUT_DIR:-}" ]; then
    set -- "$@" "--remap-path-prefix=$OUT_DIR=/out/$CARGO_PKG_NAME-$CARGO_PKG_VERSION"
fi
exec "$rustc" "$@"
