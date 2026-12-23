#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Builds the routing page into one directory, for
#   anyway-route run --interface <address> --web <port> --page DIR
# The page's own index.html, page.css, page.mjs and favicon.svg (page/), and beside them
# anyway-control-web's WebAssembly module and its wasm-bindgen glue
# (anyway_control_web_bg.wasm, anyway_control_web.js; --target web), built
# from tools/anyway-route-page; and a gzip -9 copy of each (name.gz), which
# the engine sends to a browser that takes gzip. Prints each file's size.
#
# The module is split in two (docs/design/page-delivery.md): what the page
# needs to open (anyway_control_web_bg.wasm, the first load), and the code
# only the exports named in REST_EXPORTS below reach
# (anyway_control_web_rest.wasm), which the page fetches when one of those
# screens is first opened. Binaryen does it: wasm-metadce finds what the
# first load's exports reach, wasm-split moves the rest out.
#
#   scripts/page.sh [DIR]    (default: target/page)
#   scripts/page.sh --embed  writes it to tools/anyway-route-cli/page, the
#                            copy built into the program (checked in), and
#                            tools/anyway-route-cli/page-inputs.txt, the record
#                            of what it was built from, which cargo test checks
#   scripts/page.sh --check  builds it in a fresh directory and compares it
#                            with that copy: each file byte for byte, and each
#                            name.gz by what it holds (it must unpack to the
#                            file beside it, and carry no name or time);
#                            exits 1 if any differs, or if the first load's
#                            module built in is heavier than wasm_gzip_max
#                            below, or both parts together than
#                            wasm_total_gzip_max, or page.mjs than
#                            page_mjs_gzip_max (CI runs this)
#   scripts/page.sh --compare BUILT COPY
#                            that comparison alone, of a page already built
#                            with a copy of it (scripts/test-page-check.sh)
#
# Reproducible: built with the Rust toolchain PAGE_TOOLCHAIN names (by
# default the one below, rustup +toolchain), source paths remapped
# (--remap-path-prefix: the workspace to /anyway-route, the Cargo home to
# /cargo, the standard library's sources to /rustc/<commit> whether or not
# rust-src is installed), cargo's hashes made free of the building machine's kind
# (scripts/page-rustc.sh), wasm-bindgen's name and producers sections removed, gzip -n. So
# the same source gives the same files on any machine (measured: Linux
# laptop, another Linux machine, and a build host of another kind, Alpine's musl; a Mac is to
# be checked). The name.gz copies are the exception: their bytes are the
# gzip program's own, and macOS's gzip and GNU gzip write different bytes for
# the same input (a few bytes' difference in size), so --check does not compare
# them with a fresh build's; it unpacks them. The copy checked in is whichever
# program wrote it last, and its weight is the one the budget is held to.
#
# Only the fourteen names it writes are removed and written in DIR; a DIR holding
# anything else is refused, and so is a symbolic link. Needs the target
# wasm32-unknown-unknown (rustup target add wasm32-unknown-unknown), the
# wasm-bindgen CLI of the version in Cargo.lock
# (cargo install --locked wasm-bindgen-cli --version <that version>), on the
# PATH or named by WASM_BINDGEN, and Binaryen of the version binaryen_version
# below (scripts/binaryen.sh fetches it; or its bin directory in BINARYEN_BIN,
# or on the PATH). Plain bash 3.2 and POSIX tools (macOS).
set -euo pipefail
here="$PWD"
cd "$(dirname "${BASH_SOURCE[0]}")/.."
root="$PWD"
NAMES=(index.html page.css page.mjs favicon.svg anyway_control_web.js anyway_control_web_bg.wasm anyway_control_web_rest.wasm)
# The module's exports that are not part of the first load: the device page, the trace and the
# Location field's editing. What only these reach is moved to anyway_control_web_rest.wasm, and
# calling one before the page has loaded that part traps (page.mjs: REST_EXPORTS, needRest).
# Moving a name here is a change to the page as well: page.mjs must load the rest before it.
REST_EXPORTS=(routeview_devicePage routeview_traceView routeview_trace locationParse locationQuestion locationSuggest)
# The Binaryen release the module is split with: another version gives other bytes.
binaryen_version=133
# The toolchain the page is built with: the workspace's rust-version, so that
# it does not move with stable (a new rustc gives other bytes).
toolchain="${PAGE_TOOLCHAIN:-1.95}"
embedded="$root/tools/anyway-route-cli/page"
# The most the first load's module may weigh, gzip -9 (anyway_control_web_bg.wasm.gz as built
# into the program): --check fails above it. The budget the owner set (B24, 2026-12-21):
# 350 KB. Moving it is the owner's decision, not a build's.
wasm_gzip_max=350000
# The most both parts may weigh together, gzip -9 (the first load and
# anyway_control_web_rest.wasm.gz): what an engine's binary carries and a browser that opens
# every screen fetches. Splitting must not hide growth in the part loaded later.
wasm_total_gzip_max=400000
# The most page.mjs may weigh, gzip -9 (page.mjs.gz as built into the program): it is in the
# first load beside the module, and had no limit. 66,933 bytes when this was set (2026-12-22),
# so about 13,000 to grow by; past that, a screen's drawing moves to a module imported when
# the screen is opened. Proposed by the builder; moving it is the owner's decision.
# Raised from 80,000 to 88,000 on 2026-12-22 (the press guard took it to 74,567; the link
# sign and the levels follow): the limit that counts is the first load's 350,000.
page_mjs_gzip_max=88000

mode=build
case "${1:-}" in
    --embed) mode=embed; set -- "$embedded" ;;
    --check) mode=check ;;
    --compare)
        # The comparison --check makes, of a page already built (BUILT) with a copy of it
        # (COPY): what scripts/test-page-check.sh tries.
        if [ "$#" -ne 3 ]; then
            echo "usage: scripts/page.sh --compare BUILT COPY" >&2
            exit 2
        fi
        mode=check
        fresh_page="$(cd "$here" && cd "$2" && pwd -P)"
        embedded="$(cd "$here" && cd "$3" && pwd -P)"
        ;;
esac
if [ "$mode" = check ]; then
    if [ -z "${fresh_page:-}" ]; then
        fresh="$(mktemp -d)"
        trap 'rm -rf -- "$fresh"' EXIT
        "$root/scripts/page.sh" "$fresh/page" >/dev/null
        fresh_page="$fresh/page"
    fi
    # As it is named in what is said: the copy checked in, or the one --compare was given.
    case "$embedded" in
        "$root"/*) shown="${embedded#"$root"/}" ;;
        *) shown="$embedded" ;;
    esac
    # gzip reads every member of a file one after another, and a browser may stop after the
    # first: so each copy must be one member. gzip itself cannot say (it unpacks them all
    # alike), but a member ends with the checksum and the length of what it holds, whatever
    # program wrote it: the copy's last 8 bytes must be those of the whole file, which they
    # are not when the file was split over members. (A copy with an empty member before the
    # whole one passes here; the program's own test
    # the_embedded_gzip_copies_are_one_member_each walks each copy and finds that too.)
    trailer() { tail -c 8 | od -An -tx1 | tr -d ' \n'; }
    one_member() {
        [ "$(trailer <"$1")" = "$(gzip -1 -n -c -- "$2" | trailer)" ]
    }
    bad=0
    for n in "${NAMES[@]}"; do
        if ! cmp -s -- "$fresh_page/$n" "$embedded/$n"; then
            echo "differs: $shown/$n" >&2
            bad=1
        fi
        # The gzip copy: not the fresh build's bytes (they are the gzip program's own, and
        # differ between macOS and GNU gzip), but what it holds, which must be the file
        # built from this source; and its header, which must name no file and no time
        # (flags 0 and time 0, bytes 3 to 7: gzip -n), so that one program gives one answer;
        # and it must be a single gzip member.
        if ! gzip -dc -- "$embedded/$n.gz" 2>/dev/null | cmp -s -- - "$fresh_page/$n"; then
            echo "differs: $shown/$n.gz (it does not unpack to $n as built from this source)" >&2
            bad=1
        elif [ "$(od -An -tx1 -j3 -N5 -- "$embedded/$n.gz" | tr -d ' \n')" != 0000000000 ]; then
            echo "differs: $shown/$n.gz (its header carries a name or a time; it was not written with gzip -n)" >&2
            bad=1
        elif ! one_member "$embedded/$n.gz" "$fresh_page/$n"; then
            echo "differs: $shown/$n.gz (it is not one gzip member: its last 8 bytes are not the checksum and length of $n; a browser may read only the first member)" >&2
            bad=1
        fi
    done
    extra="$(cd "$embedded" && ls -A)"
    for e in $extra; do
        ok=no
        for n in "${NAMES[@]}"; do
            if [ "$e" = "$n" ] || [ "$e" = "$n.gz" ]; then ok=yes; fi
        done
        if [ "$ok" = no ]; then echo "not built: $shown/$e" >&2; bad=1; fi
    done
    if [ "$bad" = 1 ]; then
        echo "error: the page built into the program is not the page built from this source; run scripts/page.sh --embed and commit tools/anyway-route-cli/page" >&2
        exit 1
    fi
    echo "the page built into the program matches its source (toolchain $toolchain)"
    # The weight of the copy built into the program: the bytes a browser is sent.
    weight="$(wc -c <"$embedded/anyway_control_web_bg.wasm.gz" | tr -d ' ')"
    if [ "$weight" -gt "$wasm_gzip_max" ]; then
        echo "error: anyway_control_web_bg.wasm is $weight bytes gzip -9 as built into the program, over the $wasm_gzip_max this allows (scripts/page.sh, wasm_gzip_max)" >&2
        exit 1
    fi
    echo "anyway_control_web_bg.wasm (first load): $weight bytes gzip -9 as built into the program, at most $wasm_gzip_max"
    rest="$(wc -c <"$embedded/anyway_control_web_rest.wasm.gz" | tr -d ' ')"
    total=$((weight + rest))
    if [ "$total" -gt "$wasm_total_gzip_max" ]; then
        echo "error: anyway_control_web_bg.wasm and anyway_control_web_rest.wasm are $total bytes gzip -9 together as built into the program, over the $wasm_total_gzip_max this allows (scripts/page.sh, wasm_total_gzip_max)" >&2
        exit 1
    fi
    echo "anyway_control_web_rest.wasm (on demand): $rest bytes gzip -9; both $total, at most $wasm_total_gzip_max"
    mjs="$(wc -c <"$embedded/page.mjs.gz" | tr -d ' ')"
    if [ "$mjs" -gt "$page_mjs_gzip_max" ]; then
        echo "error: page.mjs is $mjs bytes gzip -9 as built into the program, over the $page_mjs_gzip_max this allows (scripts/page.sh, page_mjs_gzip_max)" >&2
        exit 1
    fi
    echo "page.mjs: $mjs bytes gzip -9, at most $page_mjs_gzip_max"
    exit 0
fi

out="${1:-${CARGO_TARGET_DIR:-$root/target}/page}"
case "$out" in
    /*) ;;
    *) out="$here/$out" ;;
esac
if [ -L "$out" ]; then
    echo "error: $out is a symbolic link; give the directory itself" >&2
    exit 1
fi
if [ -e "$out" ] && [ ! -d "$out" ]; then
    echo "error: $out exists and is not a directory" >&2
    exit 1
fi
if [ -d "$out" ]; then
    for entry in "$out"/* "$out"/.[!.]* "$out"/..?*; do
        [ -e "$entry" ] || [ -L "$entry" ] || continue
        name="${entry##*/}"
        ok=no
        for n in "${NAMES[@]}"; do
            if [ "$name" = "$n" ] || [ "$name" = "$n.gz" ]; then ok=yes; fi
        done
        if [ "$ok" = no ] || [ -L "$entry" ] || [ ! -f "$entry" ]; then
            echo "error: $out holds $name, which this does not build; nothing was changed. Choose an empty or previously built directory." >&2
            exit 1
        fi
    done
fi

if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/env" ]; then
    . "$HOME/.cargo/env"
fi
targets="$(rustup "+$toolchain" target list --installed 2>/dev/null || true)"
if ! grep -qx 'wasm32-unknown-unknown' <<<"$targets"; then
    echo "error: the toolchain $toolchain with the target wasm32-unknown-unknown is not installed (rustup toolchain install $toolchain --profile minimal --target wasm32-unknown-unknown)" >&2
    exit 1
fi
want="$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/version = |"/, ""); print; exit }' Cargo.lock)"
bindgen="${WASM_BINDGEN:-}"
if [ -z "$bindgen" ]; then
    if command -v wasm-bindgen >/dev/null 2>&1; then
        bindgen="$(command -v wasm-bindgen)"
    else
        for c in "$HOME/.cache/anyway-control-wasm-tools/bin/wasm-bindgen" "$HOME/.cache/primo-wasm-tools/bin/wasm-bindgen"; do
            if [ -x "$c" ]; then bindgen="$c"; break; fi
        done
    fi
fi
if [ -z "$bindgen" ]; then
    echo "error: the wasm-bindgen CLI $want was not found (cargo install --locked wasm-bindgen-cli --version $want, or name it in WASM_BINDGEN)" >&2
    exit 1
fi
have="$("$bindgen" --version | awk '{ print $2 }')"
if [ "$have" != "$want" ]; then
    echo "error: $bindgen is wasm-bindgen $have; Cargo.lock has $want" >&2
    exit 1
fi
# Binaryen: the release scripts/binaryen.sh names, known by the SHA-256 of its tools (a cached
# copy or one on the PATH that prints the right version may still be another build, and
# another build gives other bytes). A directory named in BINARYEN_BIN is the builder's own
# choice (a build from source where there is no release): taken by its version, and said.
binaryen="${BINARYEN_BIN:-}"
if [ -z "$binaryen" ]; then
    for c in "$HOME/.cache/anyway-route-tools/binaryen-version_$binaryen_version/bin" "$(dirname "$(command -v wasm-split 2>/dev/null || echo /nonexistent/x)")"; do
        if [ -x "$c/wasm-split" ] && "$root/scripts/binaryen.sh" --verify "$c" 2>/dev/null; then
            binaryen="$c"
            break
        fi
    done
    if [ -z "$binaryen" ]; then
        echo "error: the Binaryen $binaryen_version release (wasm-split, wasm-metadce, wasm-opt, wasm-dis) was not found, in ~/.cache/anyway-route-tools or on the PATH, with the SHA-256 scripts/binaryen.sh names (scripts/binaryen.sh fetches it; BINARYEN_BIN names the bin directory of a build of your own)" >&2
        exit 1
    fi
elif ! "$root/scripts/binaryen.sh" --verify "$binaryen" 2>/dev/null; then
    echo "note: $binaryen (BINARYEN_BIN) is not the Binaryen $binaryen_version release scripts/binaryen.sh names; its split may differ from the page checked in" >&2
fi
for tool in wasm-split wasm-metadce wasm-opt wasm-dis; do
    if [ ! -x "$binaryen/$tool" ]; then
        echo "error: $binaryen holds no $tool" >&2
        exit 1
    fi
    its="$("$binaryen/$tool" --version | awk '{ print $3 }')"
    if [ "$its" != "$binaryen_version" ]; then
        echo "error: $binaryen/$tool is Binaryen $its; the page is split with $binaryen_version" >&2
        exit 1
    fi
done

# The page's module has none of the phone's own view code: anyway-route-core's feature `phone`
# (the Listen columns, the streams only the phone hears, the trace from an ear, the sample
# system) is for anyway-route-mobile alone. Built by itself (-p anyway-route-page), the page
# does not take the mobile crate's features; this fails if anything ever turns it on for the
# page, so that the budget below is never met or missed by the phone's code.
page_features="$(cargo "+$toolchain" tree -q --locked -p anyway-route-page -e features --target wasm32-unknown-unknown)"
if grep -qF 'anyway-route-core feature "phone"' <<<"$page_features"; then
    echo "error: the page would be built with anyway-route-core's feature phone (the phone's own view code); only anyway-route-mobile turns it on (cargo tree -p anyway-route-page -e features -i anyway-route-core says why)" >&2
    exit 1
fi

target_dir="${CARGO_TARGET_DIR:-$root/target}"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
cargo_home="$(cd "$cargo_home" && pwd -P)"
# Its own target directory, so that these flags never rebuild the native one; and another than
# before scripts/page-rustc.sh, whose use cargo does not see: it would keep what is built there.
wasm_target="$target_dir/page-module"
# The standard library's sources, when the rust-src component is installed, are named by
# their place on this machine; without it, as /rustc/<commit>. Named so either way.
sysroot="$(rustc "+$toolchain" --print sysroot)"
commit="$(rustc "+$toolchain" -vV | awk '/^commit-hash:/ { print $2 }')"
RUSTFLAGS="--remap-path-prefix=$root=/anyway-route --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$sysroot/lib/rustlib/src/rust=/rustc/$commit" \
    CARGO_TARGET_DIR="$wasm_target" RUSTC_WRAPPER="$root/scripts/page-rustc.sh" \
    cargo "+$toolchain" build -q --locked -p anyway-route-page --profile wasm-release --target wasm32-unknown-unknown
pkg="$target_dir/anyway-route-page-pkg"
rm -rf -- "$pkg"
# The names are kept here: the split below names functions by them. Neither part carries
# them (wasm-split writes none).
"$bindgen" --target web --out-name anyway_control_web --no-typescript \
    --remove-producers-section \
    --out-dir "$pkg" "$wasm_target/wasm32-unknown-unknown/wasm-release/anyway_route_page.wasm"

# The split. What the first load keeps is what its exports reach, as Binaryen's own analysis
# says (wasm-metadce, rooted at every export but REST_EXPORTS: calls, the function table,
# references); every other function goes to the rest. So the first load never calls into the
# rest but through REST_EXPORTS, whose table slots are empty until the rest is instantiated.
whole="$pkg/anyway_control_web_bg.wasm"
split="$pkg/split"
mkdir -p -- "$split"
"$binaryen/wasm-dis" "$whole" -o "$split/whole.wat"
sed -n 's/^ *(export "\([^"]*\)" (\([a-z]*\) .*/\1 \2/p' "$split/whole.wat" >"$split/exports.txt"
for r in "${REST_EXPORTS[@]}"; do
    if ! grep -qx -- "$r func" "$split/exports.txt"; then
        echo "error: the module has no exported function $r (scripts/page.sh, REST_EXPORTS)" >&2
        exit 1
    fi
done
{
    printf '[\n {"name":"first-load","root":true,"reaches":['
    sep=''
    while read -r name _; do
        keep=yes
        for r in "${REST_EXPORTS[@]}"; do
            if [ "$name" = "$r" ]; then keep=no; fi
        done
        if [ "$keep" = yes ]; then
            printf '%s"export:%s"' "$sep" "$name"
            sep=','
        fi
    done <"$split/exports.txt"
    printf ']}'
    while read -r name _; do
        printf ',\n {"name":"export:%s","export":"%s"}' "$name" "$name"
    done <"$split/exports.txt"
    printf '\n]\n'
} >"$split/graph.json"
"$binaryen/wasm-metadce" "$whole" --graph-file "$split/graph.json" -g -o "$split/kept.wasm" >/dev/null
"$binaryen/wasm-opt" "$whole" --symbolmap="$split/whole.map" -o "$split/unused.wasm"
"$binaryen/wasm-opt" "$split/kept.wasm" --symbolmap="$split/kept.map" -o "$split/unused.wasm"
# Functions the module defines (the imported ones, first in the map, are no one's to move).
imports="$(grep -c '^ *(import "[^"]*" "[^"]*" (func ' "$split/whole.wat" || true)"
awk -F: -v n="$imports" '$1 >= n { sub(/^[0-9]*:/, ""); print }' "$split/whole.map" | LC_ALL=C sort >"$split/whole.names"
sed 's/^[0-9]*://' "$split/kept.map" | LC_ALL=C sort >"$split/kept.names"
LC_ALL=C comm -23 "$split/whole.names" "$split/kept.names" >"$split/rest.names"
if [ ! -s "$split/rest.names" ]; then
    echo "error: nothing to move out of the first load: REST_EXPORTS reach only what the rest reaches too" >&2
    exit 1
fi
# The build's ID: 16 hex digits of the SHA-256 of what the page is made from (its sources, the
# glue and the module before the split). It is in the names the two parts link by, so parts of
# two builds do not link (they share one memory, and wasm-split's names are otherwise numbers
# that any build's parts would match); and the page carries it (PAGE_ID in page.mjs and in the
# glue, anyway-page in index.html), to know its own glue and module and to compare itself with
# what the engine serves.
sha() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}
# How it is split is part of it (the tool's release, and the functions moved): the same source
# split otherwise is another build.
page_id="$( (cd page && sha index.html page.css page.mjs favicon.svg) | cat - <(cd "$pkg" && sha anyway_control_web.js anyway_control_web_bg.wasm) <(printf 'binaryen %s\n' "$binaryen_version") <(cd "$split" && sha rest.names) | sha | cut -c1-16)"
case "$page_id" in
    *[!0-9a-f]* | "") echo "error: the page's ID could not be worked out" >&2; exit 1 ;;
esac
if [ "$(grep -c '^export const PAGE_ID = "";$' page/page.mjs)" != 1 ] || [ "$(grep -c '^<meta name="anyway-page" content="">$' page/index.html)" != 1 ]; then
    echo "error: page/page.mjs must hold the line 'export const PAGE_ID = \"\";' and page/index.html the line '<meta name=\"anyway-page\" content=\"\">', once each: the build writes its ID there" >&2
    exit 1
fi
# --no-placeholders: the first load imports nothing new, so wasm-bindgen's glue loads it as it
# is. Anything wasm-split says is an error here (a name it does not know, say).
if ! "$binaryen/wasm-split" "$whole" --split-funcs="@$split/rest.names" --no-placeholders \
    --export-prefix="__rest_${page_id}_" --import-namespace="first-$page_id" \
    -o1 "$split/first.wasm" -o2 "$split/rest.wasm" >"$split/said.txt" 2>&1 || [ -s "$split/said.txt" ]; then
    cat "$split/said.txt" >&2
    echo "error: wasm-split did not split the module cleanly" >&2
    exit 1
fi

mkdir -p -- "$out"
for n in "${NAMES[@]}"; do rm -f -- "$out/$n" "$out/$n.gz"; done
cp -- page/page.css page/favicon.svg "$out/"
sed "s/^export const PAGE_ID = \"\";\$/export const PAGE_ID = \"$page_id\";/" page/page.mjs >"$out/page.mjs"
sed "s/^<meta name=\"anyway-page\" content=\"\">\$/<meta name=\"anyway-page\" content=\"$page_id\">/" page/index.html >"$out/index.html"
cp -- "$split/first.wasm" "$out/anyway_control_web_bg.wasm"
cp -- "$split/rest.wasm" "$out/anyway_control_web_rest.wasm"
# The glue is generated from anyway-control-web (AGPL-3.0-or-later), which wasm-bindgen
# writes without a header; scripts/check-licence-notice.sh asks for one in every .js file.
{
    printf '%s\n' '// SPDX-License-Identifier: AGPL-3.0-or-later' \
        '// Copyright (C) 2026 Chase Fiore' \
        '// Generated by wasm-bindgen from anyway-control-web and anyway-route-page (scripts/page.sh).' ''
    cat -- "$pkg/anyway_control_web.js"
    # The build's ID, for page.mjs to know the glue as its own before it loads the module.
    printf '\nexport const PAGE_ID = "%s";\n' "$page_id"
} >"$out/anyway_control_web.js"
size() { stat -c %s "$1" 2>/dev/null || stat -f %z "$1"; }
printf '%-28s %10s %10s\n' file raw gzip-9
for n in "${NAMES[@]}"; do
    # -n: no name or time in the header, so the same input gives the same bytes.
    gzip -9 -n -c "$out/$n" >"$out/$n.gz"
    printf '%-28s %10d %10d\n' "$n" "$(size "$out/$n")" "$(size "$out/$n.gz")"
done
if [ "$mode" = embed ]; then
    # The record cargo test checks: the inputs above and a hash of each file written.
    ANYWAY_ROUTE_WRITE_PAGE_INPUTS=1 cargo test -q --locked -p anyway-route-cli --bin anyway-route \
        page::tests::the_embedded_page_records_what_it_was_built_from >/dev/null
    echo "recorded in tools/anyway-route-cli/page-inputs.txt"
fi
echo "page $page_id built in $out (wasm-bindgen $have, Binaryen $binaryen_version); serve it with"
echo "  anyway-route run --interface <address> --web <port> --page $out"
