#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds the static musl program (docs/packaging/musl.md), run as root in a clean Alpine
# container of the machine's own architecture, from the repository:
#   docker run --rm -v "$PWD:/src" -w /src alpine:3.23 sh packaging/musl/build-musl.sh OUTDIR
# Makes alsa-lib as a static library (Alpine has no static one), then
# `cargo build --release --locked -p anyway-route-cli --target <arch>-unknown-linux-musl`
# with no `pipewire` feature, and writes OUTDIR/anyway-route (static, no interpreter) and
# OUTDIR/ALSA-LIB-COPYING (alsa-lib's licence, LGPL-2.1-or-later, for the notices).
# CARGO_TARGET_DIR is honoured; RUST_TOOLCHAIN (default stable) is what rustup installs.

set -eu
out=$1
alsa_version=1.2.16.1
alsa_sum=f740db7f488255944ffd4428416ee3390a96742856916433df468c281436480e
case "$(uname -m)" in
  x86_64) target=x86_64-unknown-linux-musl ;;
  aarch64) target=aarch64-unknown-linux-musl ;;
  *) echo "build-musl.sh: no musl build for $(uname -m)" >&2; exit 1 ;;
esac
[ -f /etc/alpine-release ] || { echo "build-musl.sh: run in an Alpine container" >&2; exit 1; }

apk add --no-cache build-base pkgconf curl git linux-headers python3 >/dev/null

# alsa-lib, static, into /opt/alsa. Its configuration files are read at run time from
# /usr/share/alsa (Alpine's alsa-lib package has them); the plugins are built in (a static
# program loads none).
work=$(mktemp -d)
curl -fsSL -o "$work/alsa.tar.bz2" "https://www.alsa-project.org/files/pub/lib/alsa-lib-$alsa_version.tar.bz2"
echo "$alsa_sum  $work/alsa.tar.bz2" | sha256sum -c -
tar -xjf "$work/alsa.tar.bz2" -C "$work"
(
  cd "$work/alsa-lib-$alsa_version"
  ./configure --quiet --prefix=/usr --libdir=/opt/alsa/lib --includedir=/opt/alsa/include \
    --enable-static --disable-shared --disable-python --disable-topology --without-debug \
    --with-configdir=/usr/share/alsa --with-plugindir=/usr/lib/alsa-lib
  make -j"$(nproc)" -s >/dev/null
  make -s install-exec >/dev/null
  make -s -C include install >/dev/null
  mkdir -p /opt/alsa/lib/pkgconfig
  cp utils/alsa.pc /opt/alsa/lib/pkgconfig/alsa.pc
)
mkdir -p "$out"
cp "$work/alsa-lib-$alsa_version/COPYING" "$out/ALSA-LIB-COPYING"
test -f /opt/alsa/lib/libasound.a

if ! command -v cargo >/dev/null 2>&1; then
  curl -fsSL https://sh.rustup.rs | sh -s -- -y -q --profile minimal --default-toolchain "${RUST_TOOLCHAIN:-stable}"
  . "$HOME/.cargo/env"
fi
rustup target add "$target" >/dev/null 2>&1 || true
rustc --version

# pkg-config finds the static alsa-lib only; with the musl target's crt-static default the
# program is linked statically.
PKG_CONFIG_PATH=/opt/alsa/lib/pkgconfig PKG_CONFIG_ALL_STATIC=1 \
  cargo build --release --locked -p anyway-route-cli --target "$target"
bin="${CARGO_TARGET_DIR:-target}/$target/release/anyway-route"
cp "$bin" "$out/anyway-route"
rm -rf "$work"
# No interpreter, no shared library: a static program.
if readelf -l "$out/anyway-route" | grep -q 'INTERP'; then
  echo "build-musl.sh: the program has an interpreter (not static)" >&2; exit 1
fi
if readelf -d "$out/anyway-route" 2>/dev/null | grep -q 'NEEDED'; then
  echo "build-musl.sh: the program needs a shared library (not static)" >&2; exit 1
fi
ls -l "$out/anyway-route"
"$out/anyway-route" --version
