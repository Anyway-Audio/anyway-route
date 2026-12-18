#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# Builds the routing page into one directory, for
#   anyway-route run --interface <address> --web <port> --page DIR
# The page's own index.html, page.css and page.mjs (page/), and beside them
# anyway-control-web's WebAssembly module and its wasm-bindgen glue
# (anyway_control_web_bg.wasm, anyway_control_web.js; --target web), built
# from tools/anyway-route-page; and a gzip -9 copy of each (name.gz), which
# the engine sends to a browser that takes gzip. Prints each file's size.
#
#   scripts/page.sh [DIR]    (default: target/page)
#
# Only the ten names it writes are removed and written in DIR; a DIR holding
# anything else is refused, and so is a symbolic link. Needs the target
# wasm32-unknown-unknown (rustup target add wasm32-unknown-unknown) and the
# wasm-bindgen CLI of the version in Cargo.lock
# (cargo install --locked wasm-bindgen-cli --version <that version>), on the
# PATH or named by WASM_BINDGEN. Plain bash 3.2 and POSIX tools (macOS).
set -euo pipefail
here="$PWD"
cd "$(dirname "${BASH_SOURCE[0]}")/.."
root="$PWD"
NAMES=(index.html page.css page.mjs anyway_control_web.js anyway_control_web_bg.wasm)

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
targets="$(rustup target list --installed 2>/dev/null || true)"
if ! grep -qx 'wasm32-unknown-unknown' <<<"$targets"; then
    echo "error: the target wasm32-unknown-unknown is not installed (rustup target add wasm32-unknown-unknown)" >&2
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
cargo build -q --locked -p anyway-route-page --profile wasm-release --target wasm32-unknown-unknown
pkg="$target_dir/anyway-route-page-pkg"
rm -rf -- "$pkg"
"$bindgen" --target web --out-name anyway_control_web --no-typescript \
    --remove-name-section --remove-producers-section \
    --out-dir "$pkg" "$target_dir/wasm32-unknown-unknown/wasm-release/anyway_route_page.wasm"

mkdir -p -- "$out"
for n in "${NAMES[@]}"; do rm -f -- "$out/$n" "$out/$n.gz"; done
cp -- page/index.html page/page.css page/page.mjs "$out/"
cp -- "$pkg/anyway_control_web.js" "$pkg/anyway_control_web_bg.wasm" "$out/"
size() { stat -c %s "$1" 2>/dev/null || stat -f %z "$1"; }
printf '%-28s %10s %10s\n' file raw gzip-9
for n in "${NAMES[@]}"; do
    # -n: no name or time in the header, so the same input gives the same bytes.
    gzip -9 -n -c "$out/$n" >"$out/$n.gz"
    printf '%-28s %10d %10d\n' "$n" "$(size "$out/$n")" "$(size "$out/$n.gz")"
done
echo "page built in $out (wasm-bindgen $have); serve it with"
echo "  anyway-route run --interface <address> --web <port> --page $out"
