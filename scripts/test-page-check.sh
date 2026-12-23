#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Tries the comparison scripts/page.sh --check makes (page.sh --compare BUILT COPY), with the
# page checked in as the page built and copies of it changed one way each: a file or a name.gz of
# other bytes (another gzip's copy of the same content too), a file page.sh does not build, and a
# module, both its parts together or page.mjs over its limit each fail. Builds nothing.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
page="tools/anyway-route-cli/page"
work="$(cd "$(mktemp -d)" && pwd -P)"
trap 'rm -rf -- "$work"' EXIT
failed=0

# try NAME WANT [WORDS [BUILT]]: page.sh --compare of the copy $work/NAME exits WANT (0 or 1),
# and says WORDS when given. The page built is the one checked in, or BUILT.
try() {
    local name="$1" want="$2" words="${3:-}" built="${4:-$page}" got=0 said
    said="$(scripts/page.sh --compare "$built" "$work/$name" 2>&1)" || got=$?
    if [ "$got" != "$want" ]; then
        echo "FAIL $name: exit $got, expected $want" >&2
        echo "$said" >&2
        failed=1
    elif [ -n "$words" ] && ! grep -qF -- "$words" <<<"$said"; then
        echo "FAIL $name: did not say '$words'" >&2
        echo "$said" >&2
        failed=1
    else
        echo "ok   $name"
    fi
}
copy() { cp -R -- "$page" "$work/$1"; }

copy same
try same 0 "matches its source"

# Another gzip's bytes, of the same content or of another.
copy other-gzip
gzip -9 -n -c -- "$page/page.mjs" >"$work/other-gzip/page.mjs.gz"
try other-gzip 1 "page.mjs.gz"

# The limit is held to the copy's own weight.
copy heavy
gzip -1 -n -c -- "$page/anyway_control_web_bg.wasm" >"$work/heavy/anyway_control_web_bg.wasm.gz"
cp -R -- "$work/heavy" "$work/heavy-built"
try heavy 1 "as built into the program, over the" "$work/heavy-built"

# Both parts together have their own limit, so that growth cannot hide in the part loaded
# later: a second part that does not compress (the same in the page built and in the copy, so
# only its weight is at fault) with a first load within its own limit.
copy heavy-rest
head -c 100000 /dev/urandom | od -An -tx1 | tr -d ' \n' >"$work/heavy-rest/anyway_control_web_rest.wasm"
gzip -9 -n -c -- "$work/heavy-rest/anyway_control_web_rest.wasm" >"$work/heavy-rest/anyway_control_web_rest.wasm.gz"
cp -R -- "$work/heavy-rest" "$work/heavy-rest-built"
try heavy-rest 1 "together as built into the program, over the" "$work/heavy-rest-built"

# page.mjs has its limit too.
copy heavy-mjs
{
    printf '\n// '
    head -c 30000 /dev/urandom | od -An -tx1 | tr -d ' \n'
    printf '\n'
} >>"$work/heavy-mjs/page.mjs"
gzip -9 -n -c -- "$work/heavy-mjs/page.mjs" >"$work/heavy-mjs/page.mjs.gz"
cp -R -- "$work/heavy-mjs" "$work/heavy-mjs-built"
try heavy-mjs 1 "page.mjs is" "$work/heavy-mjs-built"

copy changed
printf '\n' >>"$work/changed/page.mjs"
try changed 1 "differs: $work/changed/page.mjs"

copy extra
: >"$work/extra/left-behind.txt"
try extra 1 "not built: $work/extra/left-behind.txt"

if [ "$failed" = 1 ]; then
    exit 1
fi
echo "scripts/page.sh --compare: all as expected"
