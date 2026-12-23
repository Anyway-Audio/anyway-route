#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Tries the comparison scripts/page.sh --check makes (page.sh --compare BUILT COPY), with the
# page checked in as the page built and copies of it changed one way each: a name.gz written
# by another gzip (other bytes, the same content) passes, as a copy embedded on macOS must
# pass on Linux; a name.gz that holds something else, carries a name and a time, or is more than one gzip member, a changed
# file, a file page.sh does not build, and a module, both its parts together or page.mjs over the budget each fail. Builds nothing: needs only gzip, cmp, od and tail.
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

# Another gzip's bytes for the same content: level 6 stands in for another program (level 1
# would put page.mjs over its own budget).
copy other-gzip
# The module keeps its own copy: at level 1 it is over the budget (tried below).
for f in "$work"/other-gzip/*.gz; do
    plain="${f%.gz}"
    case "$f" in
        *.wasm.gz) ;;
        *) gzip -6 -n -c -- "$plain" >"$f" ;;
    esac
done
if cmp -s -- "$page/page.mjs.gz" "$work/other-gzip/page.mjs.gz"; then
    echo "FAIL other-gzip: the copy's page.mjs.gz has the same bytes, so this tries nothing" >&2
    failed=1
fi
try other-gzip 0 "matches its source"

# The budget is held to the copy's own weight.
copy heavy
gzip -1 -n -c -- "$page/anyway_control_web_bg.wasm" >"$work/heavy/anyway_control_web_bg.wasm.gz"
try heavy 1 "as built into the program, over the"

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

copy other-content
printf 'something else\n' | gzip -9 -n -c >"$work/other-content/page.css.gz"
try other-content 1 "page.css.gz (it does not unpack"

copy not-gzip
printf 'not gzip at all\n' >"$work/not-gzip/index.html.gz"
try not-gzip 1 "index.html.gz (it does not unpack"

# Without -n gzip writes the file's name and time into the header.
copy named
cp -- "$page/favicon.svg" "$work/favicon.svg"
gzip -9 -c -- "$work/favicon.svg" >"$work/named/favicon.svg.gz"
try named 1 "favicon.svg.gz (its header carries"

# One gzip member only: a browser may stop at the end of the first, where gzip reads on.
copy two-members
half=$(($(wc -c <"$page/page.mjs") / 2))
{
    head -c "$half" -- "$page/page.mjs" | gzip -9 -n -c
    tail -c +"$((half + 1))" -- "$page/page.mjs" | gzip -9 -n -c
} >"$work/two-members/page.mjs.gz"
try two-members 1 "page.mjs.gz (it is not one gzip member"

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
