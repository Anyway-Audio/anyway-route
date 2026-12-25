#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds the static musl program (docs/packaging/musl.md), run as root in a clean Alpine
# container of the machine's own architecture, from the repository:
#   docker run --rm -v "$PWD:/src" -w /src alpine:3.23 sh packaging/musl/build-musl.sh OUTDIR
# Makes alsa-lib as a static library (Alpine has no static one), then
# `cargo build --release --locked -p anyway-route-cli --target <arch>-unknown-linux-musl`
# with no `pipewire` feature, and writes OUTDIR/anyway-route (static, no interpreter) and
# OUTDIR/THIRD-PARTY-NOTICES.txt (the crates' notices, musl's and alsa-lib's licences).
# CARGO_TARGET_DIR is honoured; RUST_TOOLCHAIN (default stable; release.yml gives the
# release's pinned version) is what rustup installs. alsa-lib's source and rustup's installer
# are each downloaded by version and refused unless they have the SHA-256 written here.

set -eu
out=$1
alsa_version=1.2.16.1
alsa_sum=f740db7f488255944ffd4428416ee3390a96742856916433df468c281436480e
# rustup-init, from https://static.rust-lang.org/rustup/archive/<version>/<target>/ (each
# file's .sha256 is beside it).
rustup_version=1.29.4
case "$(uname -m)" in
  x86_64) target=x86_64-unknown-linux-musl rustup_sum=a397e77f0ad7c5238e11a33ac1b3dfe93afe226fe58eea5193b137046c9e1fce ;;
  aarch64) target=aarch64-unknown-linux-musl rustup_sum=d1a89ace81f633bc00a712e34a95fb4131609ac7f1f1719657742709b18116c7 ;;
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
  curl -fsSL -o "$work/rustup-init" "https://static.rust-lang.org/rustup/archive/$rustup_version/$target/rustup-init"
  echo "$rustup_sum  $work/rustup-init" | sha256sum -c -
  chmod +x "$work/rustup-init"
  "$work/rustup-init" -y -q --profile minimal --default-toolchain "${RUST_TOOLCHAIN:-stable}"
  . "$HOME/.cargo/env"
fi
rustup target add "$target" >/dev/null 2>&1 || true
rustc --version

# anyway-stream 0.1.0-beta.5 and earlier name only `sched_priority` when making a
# libc::sched_param, which on musl has four more fields, so it does not build for musl. Until
# a release of it does, the build uses a copy of its source with that one line changed (the
# struct zeroed, then its priority set), and says so. Removed once anyway-stream is fixed: the
# copy is made only while the line is there.
cargo fetch --locked --target "$target" >/dev/null
locked=--locked
patch_args=""
stream_version=$(awk '/^name = "anyway-stream"$/ { getline; gsub(/"/, "", $3); print $3; exit }' Cargo.lock)
stream_src=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/"anyway-stream-$stream_version" 2>/dev/null | head -n 1)
if [ -n "$stream_src" ] && grep -q 'libc::sched_param { sched_priority: 50 }' "$stream_src/src/realtime.rs"; then
  echo "build-musl.sh: anyway-stream $stream_version does not build for musl; building with a copy whose realtime.rs zeroes the libc::sched_param first"
  [ -n "${GITHUB_ACTIONS:-}" ] && echo "::warning::anyway-stream $stream_version: sched_param patched for musl (packaging/musl/build-musl.sh)"
  cp -R "$stream_src" "$work/anyway-stream"
  sed -i 's/let param = libc::sched_param { sched_priority: 50 };/let mut param: libc::sched_param = std::mem::zeroed(); param.sched_priority = 50;/' \
    "$work/anyway-stream/src/realtime.rs"
  grep -q 'param.sched_priority = 50;' "$work/anyway-stream/src/realtime.rs"
  # A path dependency in place of the registry's: Cargo.lock changes for it alone, and is put
  # back after the build.
  cp Cargo.lock "$work/Cargo.lock"
  locked=""
  patch_args="patch.crates-io.anyway-stream.path=\"$work/anyway-stream\""
fi

# pkg-config finds the static alsa-lib only; with the musl target's crt-static default the
# program is linked statically.
# shellcheck disable=SC2086
PKG_CONFIG_PATH=/opt/alsa/lib/pkgconfig PKG_CONFIG_ALL_STATIC=1 \
  cargo build --release $locked -p anyway-route-cli --target "$target" ${patch_args:+--config "$patch_args"}
[ -f "$work/Cargo.lock" ] && cp "$work/Cargo.lock" Cargo.lock
bin="${CARGO_TARGET_DIR:-target}/$target/release/anyway-route"
# Stripped (a small board's storage): 12.4 MB as built, 9.8 MB stripped (x86_64, 0.1.0-alpha.2).
strip -o "$out/anyway-route" "$bin"
# The crates' notices, and alsa-lib's licence: it is linked into the program (LGPL-2.1-or-later;
# the program's source, which rebuilds it with another alsa-lib, is at the address it prints).
musl_version=$(apk list -I musl | head -n 1 | cut -d' ' -f1 | sed 's/^musl-//; s/-r[0-9]*$//')
python3 -I scripts/third-party-notices.py --target "$target" --musl-version "$musl_version" -o "$out/THIRD-PARTY-NOTICES.txt"
{
  echo ""
  echo "================================================================================"
  echo "alsa-lib $alsa_version (https://www.alsa-project.org/), linked into this program"
  echo "statically. License: LGPL-2.1-or-later. Its source:"
  echo "https://www.alsa-project.org/files/pub/lib/alsa-lib-$alsa_version.tar.bz2"
  echo "================================================================================"
  echo ""
  cat "$out/ALSA-LIB-COPYING"
} >>"$out/THIRD-PARTY-NOTICES.txt"
rm -f "$out/ALSA-LIB-COPYING"
rm -rf "$work"
# No interpreter, no shared library: a static program.
if readelf -l "$out/anyway-route" | grep -q 'INTERP'; then
  echo "build-musl.sh: the program has an interpreter (not static)" >&2; exit 1
fi
if readelf -d "$out/anyway-route" 2>/dev/null | grep -q 'NEEDED'; then
  echo "build-musl.sh: the program needs a shared library (not static)" >&2; exit 1
fi
ls -l "$bin" "$out/anyway-route"
"$out/anyway-route" --version
