#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds apps/desktop for arm64 Linux (aarch64-unknown-linux-gnu) on an x86-64 machine, with no
# emulation of the compiler: Ubuntu 22.04's x86-64 container, the arm64 libraries of its multiarch
# (ports.ubuntu.com) and gcc-aarch64-linux-gnu to link, so that the program needs glibc 2.35 or
# newer as the x86-64 one does. rustup-init is pinned as in build-app-in-container.sh.
# Usage: sh packaging/desktop/build-app-cross-arm64.sh SRCDIR OUTFILE CACHEDIR
#   (SRCDIR: a writable copy of the tree, as there; CACHEDIR: cargo's registry and target.)
set -eu
src=$(cd "$1" && pwd) out=$2 cache=$3
mkdir -p "$cache/cargo" "$cache/target-cross-arm64"
cache=$(cd "$cache" && pwd)
podman run --rm --arch amd64 -v "$src:/src:Z" -v "$cache/cargo:/cargo:Z" -v "$cache/target-cross-arm64:/target:Z" ubuntu:22.04 sh -c '
  set -eu
  export DEBIAN_FRONTEND=noninteractive CARGO_HOME=/cargo RUSTUP_HOME=/cargo/rustup CARGO_TARGET_DIR=/target
  sed -i "s/^deb /deb [arch=amd64] /" /etc/apt/sources.list
  dpkg --add-architecture arm64
  cat >/etc/apt/sources.list.d/arm64.list <<LIST
deb [arch=arm64] http://ports.ubuntu.com/ubuntu-ports jammy main universe
deb [arch=arm64] http://ports.ubuntu.com/ubuntu-ports jammy-updates main universe
deb [arch=arm64] http://ports.ubuntu.com/ubuntu-ports jammy-security main universe
LIST
  apt-get -qq update
  apt-get -qq install -y --no-install-recommends ca-certificates curl gcc g++ make pkg-config libc6-dev binutils-aarch64-linux-gnu gcc-aarch64-linux-gnu libc6-dev-arm64-cross \
    libgtk-3-dev:arm64 libwebkit2gtk-4.1-dev:arm64 libssl-dev:arm64 libdbus-1-dev:arm64 libxdo-dev:arm64 >/dev/null
  if [ ! -x /cargo/bin/cargo ]; then
    curl --proto "=https" --tlsv1.2 -fsSL -o /tmp/rustup-init "https://static.rust-lang.org/rustup/archive/1.29.4/x86_64-unknown-linux-gnu/rustup-init"
    echo "dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13  /tmp/rustup-init" | sha256sum -c -
    chmod +x /tmp/rustup-init
    /tmp/rustup-init -y -q --profile minimal --default-toolchain 1.95 >/dev/null
  fi
  export PATH=/cargo/bin:$PATH
  rustup target add aarch64-unknown-linux-gnu >/dev/null 2>&1
  export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_PATH=/usr/lib/aarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig PKG_CONFIG_LIBDIR=/usr/lib/aarch64-linux-gnu/pkgconfig:/usr/share/pkgconfig PKG_CONFIG_SYSROOT_DIR=/
  export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc CXX_aarch64_unknown_linux_gnu=aarch64-linux-gnu-g++
  cd /src/apps/desktop
  cargo build --release --locked --target aarch64-unknown-linux-gnu
'
cp "$cache/target-cross-arm64/aarch64-unknown-linux-gnu/release/anyway-desktop" "$out"
aarch64-linux-gnu-readelf -h "$out" 2>/dev/null | grep -i machine || file "$out" 2>/dev/null || true
