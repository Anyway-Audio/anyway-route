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
#   scripts/page.sh [DIR]    (default: target/page)
#   scripts/page.sh --embed  writes it to tools/anyway-route-cli/page, the
#                            copy built into the program (checked in), and
#                            tools/anyway-route-cli/page-inputs.txt, the record
#                            of what it was built from, which cargo test checks
#   scripts/page.sh --check  builds it in a fresh directory and compares it
#                            with that copy: each file byte for byte, and each
#                            name.gz by what it holds (it must unpack to the
#                            file beside it, and carry no name or time);
#                            exits 1 if any differs, or if the module built in
#                            is heavier than wasm_gzip_max below (CI runs this)
#   scripts/page.sh --compare BUILT COPY
#                            that comparison alone, of a page already built
#                            with a copy of it (scripts/test-page-check.sh)
#
# Reproducible: built with the Rust toolchain PAGE_TOOLCHAIN names (by
# default the one below, rustup +toolchain), source paths remapped
# (--remap-path-prefix: the workspace to /anyway-route, the Cargo home to
# /cargo, the standard library's sources to /rustc/<commit> whether or not
# rust-src is installed), wasm-bindgen's name and producers sections removed, gzip -n. So
# the same source gives the same files on any machine (measured: Linux
# laptop and CI). The name.gz copies are the exception: their bytes are the
# gzip program's own, and macOS's gzip and GNU gzip write different bytes for
# the same input (a few bytes' difference in size), so --check does not compare
# them with a fresh build's; it unpacks them. The copy checked in is whichever
# program wrote it last, and its weight is the one the budget is held to.
#
# Only the twelve names it writes are removed and written in DIR; a DIR holding
# anything else is refused, and so is a symbolic link. Needs the target
# wasm32-unknown-unknown (rustup target add wasm32-unknown-unknown) and the
# wasm-bindgen CLI of the version in Cargo.lock
# (cargo install --locked wasm-bindgen-cli --version <that version>), on the
# PATH or named by WASM_BINDGEN. Plain bash 3.2 and POSIX tools (macOS).
set -euo pipefail
here="$PWD"
cd "$(dirname "${BASH_SOURCE[0]}")/.."
root="$PWD"
NAMES=(index.html page.css page.mjs favicon.svg anyway_control_web.js anyway_control_web_bg.wasm)
# The toolchain the page is built with: the workspace's rust-version, so that
# it does not move with stable (a new rustc gives other bytes).
toolchain="${PAGE_TOOLCHAIN:-1.95}"
embedded="$root/tools/anyway-route-cli/page"
# The most the module may weigh, gzip -9 (anyway_control_web_bg.wasm.gz as built into the
# program): --check fails above it. The budget the owner set (B24, 2026-12-21): 350 KB. Moving it is the owner's decision,
# not a build's.
wasm_gzip_max=350000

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
    echo "anyway_control_web_bg.wasm: $weight bytes gzip -9 as built into the program, at most $wasm_gzip_max"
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

target_dir="${CARGO_TARGET_DIR:-$root/target}"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
cargo_home="$(cd "$cargo_home" && pwd -P)"
# Its own target directory, so that these flags never rebuild the native one.
wasm_target="$target_dir/page-wasm"
# The standard library's sources, when the rust-src component is installed, are named by
# their place on this machine; without it, as /rustc/<commit>. Named so either way.
sysroot="$(rustc "+$toolchain" --print sysroot)"
commit="$(rustc "+$toolchain" -vV | awk '/^commit-hash:/ { print $2 }')"
RUSTFLAGS="--remap-path-prefix=$root=/anyway-route --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$sysroot/lib/rustlib/src/rust=/rustc/$commit" \
    CARGO_TARGET_DIR="$wasm_target" \
    cargo "+$toolchain" build -q --locked -p anyway-route-page --profile wasm-release --target wasm32-unknown-unknown
pkg="$target_dir/anyway-route-page-pkg"
rm -rf -- "$pkg"
"$bindgen" --target web --out-name anyway_control_web --no-typescript \
    --remove-name-section --remove-producers-section \
    --out-dir "$pkg" "$wasm_target/wasm32-unknown-unknown/wasm-release/anyway_route_page.wasm"

mkdir -p -- "$out"
for n in "${NAMES[@]}"; do rm -f -- "$out/$n" "$out/$n.gz"; done
cp -- page/index.html page/page.css page/page.mjs page/favicon.svg "$out/"
cp -- "$pkg/anyway_control_web_bg.wasm" "$out/"
# The glue is generated from anyway-control-web (AGPL-3.0-or-later), which wasm-bindgen
# writes without a header; scripts/check-licence-notice.sh asks for one in every .js file.
{
    printf '%s\n' '// SPDX-License-Identifier: AGPL-3.0-or-later' \
        '// Copyright (C) 2026 Chase Fiore' \
        '// Generated by wasm-bindgen from anyway-control-web and anyway-route-page (scripts/page.sh).' ''
    cat -- "$pkg/anyway_control_web.js"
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
echo "page built in $out (wasm-bindgen $have); serve it with"
echo "  anyway-route run --interface <address> --web <port> --page $out"
