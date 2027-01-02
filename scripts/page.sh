#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Builds the routing page into one directory, for
#   anyway-route run --interface <address> --web <port> --page DIR
# The page's own index.html, page.css, page.mjs, replace.mjs, networks.mjs, report.mjs, words.mjs and favicon.svg (page/), the languages (words-<tag>.json, from words/), and beside them
# anyway-control-web's WebAssembly module and its wasm-bindgen glue
# (anyway_control_web_bg.wasm, anyway_control_web.js; --target web), built
# from tools/anyway-route-page; and a gzipped copy of each (name.gz,
# tools/page-gzip), which the engine sends to a browser that takes gzip. page.mjs is written
# without its comments (tools/page-gzip). Prints each file's size.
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
#                            with that copy, byte for byte, the name.gz too;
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
# (scripts/page-rustc.sh), wasm-bindgen's name and producers sections removed, and
# gzipped with the zopfli that Cargo.lock names (tools/page-gzip), not with a gzip program,
# whose bytes differ between macOS and GNU. So
# the same source gives the same files on any machine (measured: Linux
# laptop, another Linux machine, and a build host of another kind, Alpine's musl; a Mac is to
# be checked).
#
# Only the names it writes are removed and written in DIR; a DIR holding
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
NAMES=(index.html page.css page.mjs replace.mjs networks.mjs report.mjs favicon.svg anyway_control_web.js anyway_control_web_bg.wasm anyway_control_web_rest.wasm words.mjs words-en-x-pirate.json)
# The module's exports that are not part of the first load: the device page, the trace, the signal
# tree, the Dante output blocks (the list, one opened, a new order), the
# list of what waits for TAKE, a take as one call and its answer, and the Location field's editing. What only these reach is moved to anyway_control_web_rest.wasm, and
# calling one before the page has loaded that part traps (page.mjs: REST_EXPORTS, needRest).
# Moving a name here is a change to the page as well: page.mjs must load the rest before it.
REST_EXPORTS=(lock_list lock_ready lock_sets lock_setsBytes lock_call lock_answer routeview_devicePage routeview_danteOut routeview_danteSource routeview_blockView routeview_blockOrder routeview_traceView routeview_tree routeview_updates locationParse locationQuestion locationSuggest pastePlan pickPlan freeSetId missingInputs wordsTake wordsSay)
# The Binaryen release the module is split with: another version gives other bytes.
binaryen_version=133
# The toolchain the page is built with: the workspace's rust-version, so that
# it does not move with stable (a new rustc gives other bytes).
toolchain="${PAGE_TOOLCHAIN:-1.95}"
embedded="$root/tools/anyway-route-cli/page"
# The most the first load's module may weigh, gzipped (anyway_control_web_bg.wasm.gz as built
# into the program): --check fails above it. Two limits, and two who move them:
# - 350,000 is the owner's (B24, 2026-12-21). This number never goes over it but by their word.
# - The number below it is the maintainers' tripwire, so that room that was won is not used up
#   unseen: the size when it was set, and 12,000. It moves with a feature that needs the room, by
#   the project manager's word, and the commit says how much. 327,000 since 2026-12-23, when the
#   first load went from 347,566 to 314,964. 331,000 since 2026-12-25: the lock's Edit, TAKE and
#   Direct, and the phone's short header (317,659 before, 329,232 with them). 340,000 since
#   2026-12-25: the reading of the device core's answers moved here from page.mjs (330,767 before,
#   332,838 with it), and room for the next. 346,000 since 2026-12-26: a computer's sound outputs
#   in the matrix (339,166 before, 342,647 with them). 348,500 since 2027-01-01: "Ready check"
#   (345,708 before, 346,545 with it). 349,300 since 2027-01-01: Dante source, SDP and the newest
#   version (348,527 with them). The owner's limit is 350,000: the next one moves something out first.
wasm_gzip_max=349300
# The most both parts may weigh together, gzipped (the first load and
# anyway_control_web_rest.wasm.gz): what an engine's binary carries and a browser that opens
# every screen fetches. Splitting must not hide growth in the part loaded later.
# Lowered from 400,000 with the first load's (341,428 then, and 12,000); 359,000 since 2026-12-25,
# as above (344,536 before, 357,147 with them). 368,000 since 2026-12-25, as above (358,830 before,
# 360,908 with it). 376,000 since 2026-12-26, as above (367,605 before, 371,770 with them). 388,000
# since 2026-12-26: the Dante lines (372,215 before, 381,388 with them). 391,000 since 2026-12-27: a
# Dante device's row that says who does what (387,417 before, 389,523 with it, after 223 saved).
# 400,000 since 2026-12-29: Dante output blocks (390,860 before, 391,227 with them); set to the
# measured total when the page task ends. 432,000 since 2026-12-31: the saved sets, and a take as one
# call (396,474 before the sets, 427,457 with them, all of it in the part loaded later). 440,000 since
# 2027-01-01: "Ready check" (429,036 before, 434,730 with it). 446,000 since 2027-01-01: a Dante
# source in steps, and a stream's description pasted, whose reader comes along (442,843 with them).
# 452,000 since 2027-01-01: the newest version and the order of updating (446,832 with them).
wasm_total_gzip_max=452000
# The most page.mjs may weigh, gzipped (page.mjs.gz as built into the program): it is in the
# first load beside the module, and had no limit. 66,933 bytes when this was set (2026-12-22),
# so about 13,000 to grow by; past that, a screen's drawing moves to a module imported when
# the screen is opened. Proposed by the builder; moving it is the owner's decision.
# Raised from 80,000 to 88,000 on 2026-12-22 (the press guard took it to 74,567; the link
# sign and the levels follow): the limit that counts is the first load's. 83,211 since 2026-12-23
# (zopfli). 84,611 since 2026-12-25, when the module took over the reading of answers (87,157 before).
# Since 2026-12-26 the page is built without its comments.
page_mjs_gzip_max=88000
# The most one language may weigh, gzipped: fetched only by who chose it, but built into the program.
# 40,000 since 2027-01-01 (30,000 before): every sentence of the engine is in it, 826 (Pirate: 32,589).
language_gzip_max=40000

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
    bad=0
    for n in "${NAMES[@]}"; do
        if ! cmp -s -- "$fresh_page/$n" "$embedded/$n"; then
            echo "differs: $shown/$n" >&2
            bad=1
        fi
        # The gzip copy too: tools/page-gzip writes the same bytes on every Linux machine (one member,
        # with no name and no time in its header).
        if ! cmp -s -- "$fresh_page/$n.gz" "$embedded/$n.gz"; then
            echo "differs: $shown/$n.gz" >&2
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
        echo "error: anyway_control_web_bg.wasm is $weight bytes gzipped as built into the program, over the $wasm_gzip_max this allows (scripts/page.sh, wasm_gzip_max)" >&2
        exit 1
    fi
    echo "anyway_control_web_bg.wasm (first load): $weight bytes gzipped as built into the program, at most $wasm_gzip_max"
    rest="$(wc -c <"$embedded/anyway_control_web_rest.wasm.gz" | tr -d ' ')"
    total=$((weight + rest))
    if [ "$total" -gt "$wasm_total_gzip_max" ]; then
        echo "error: anyway_control_web_bg.wasm and anyway_control_web_rest.wasm are $total bytes gzipped together as built into the program, over the $wasm_total_gzip_max this allows (scripts/page.sh, wasm_total_gzip_max)" >&2
        exit 1
    fi
    echo "anyway_control_web_rest.wasm (on demand): $rest bytes gzipped; both $total, at most $wasm_total_gzip_max"
    mjs="$(wc -c <"$embedded/page.mjs.gz" | tr -d ' ')"
    if [ "$mjs" -gt "$page_mjs_gzip_max" ]; then
        echo "error: page.mjs is $mjs bytes gzipped as built into the program, over the $page_mjs_gzip_max this allows (scripts/page.sh, page_mjs_gzip_max)" >&2
        exit 1
    fi
    echo "page.mjs: $mjs bytes gzipped, at most $page_mjs_gzip_max"
    for n in "${NAMES[@]}"; do
        case "$n" in words-*) ;; *) continue ;; esac
        its="$(wc -c <"$embedded/$n.gz" | tr -d ' ')"
        if [ "$its" -gt "$language_gzip_max" ]; then
            echo "error: $n is $its bytes gzipped, over the $language_gzip_max this allows (scripts/page.sh, language_gzip_max)" >&2
            exit 1
        fi
        echo "$n (on demand): $its bytes gzipped, at most $language_gzip_max"
    done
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

# Functions of one body kept once, and all written in the order of their names. gzip looks back
# 32 KB: functions of one kind side by side weigh 5 % less (2026-12-23). No -O or -Oz: they
# inline, which makes the module smaller and its gzip copy 38,000 bytes heavier.
whole="$pkg/whole.wasm"
mv -- "$pkg/anyway_control_web_bg.wasm" "$whole"
"$binaryen/wasm-opt" "$whole" -g --enable-bulk-memory --enable-reference-types \
    --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals \
    --enable-multivalue --duplicate-function-elimination --reorder-functions-by-name \
    -o "$pkg/anyway_control_web_bg.wasm"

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
page_id="$( (cd page && sha index.html page.css page.mjs replace.mjs networks.mjs report.mjs favicon.svg words.mjs ../words/en.json ../words/en-x-pirate.json) | cat - <(cd "$pkg" && sha anyway_control_web.js anyway_control_web_bg.wasm) <(printf 'binaryen %s\n' "$binaryen_version") <(cd "$split" && sha rest.names) | sha | cut -c1-16)"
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
# The workspace's own tool: page.mjs without its comments (31,000 bytes of its gzip copy), and the
# gzip copies below.
CARGO_TARGET_DIR="$target_dir" cargo "+$toolchain" build -q --locked --release -p page-gzip
"$target_dir/release/page-gzip" --no-comments page/page.mjs |
    sed "s/^export const PAGE_ID = \"\";\$/export const PAGE_ID = \"$page_id\";/" >"$out/page.mjs"
# Screens of their own, each fetched when it is opened: not in the first load.
for n in replace networks report words; do "$target_dir/release/page-gzip" --no-comments "page/$n.mjs" >"$out/$n.mjs"; done
sed "s/^<meta name=\"anyway-page\" content=\"\">\$/<meta name=\"anyway-page\" content=\"$page_id\">/" page/index.html >"$out/index.html"
# The languages (words/*.json), each fetched when it is chosen.
CARGO_TARGET_DIR="$target_dir" cargo "+$toolchain" run -q --locked --release -p words -- page "$out"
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
# The gzip copies: the workspace's own tool, so that they are the same bytes on every Linux
# machine (tried with glibc and musl). Not tried on a Mac: zopfli weighs with the system's own
# log2, which may differ in its last bit; --check on Linux is the reference.
"$target_dir/release/page-gzip" "${NAMES[@]/#/$out/}"
printf '%-28s %10s %10s\n' file raw gzip
for n in "${NAMES[@]}"; do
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
