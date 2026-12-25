#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds the real app (apps/desktop, program anyway-desktop) in a Debian or Ubuntu container, so
# that its glibc is that system's: the oldest one that is to run it (ubuntu:22.04, glibc 2.35, as
# the engine's Linux archives). The Rust toolchain is rustup's, at the version the repository
# names (1.95); rustup-init is pinned by checksum.
# Usage: sh packaging/desktop/build-app-in-container.sh IMAGE ARCH SRCDIR OUTFILE CACHEDIR
#   SRCDIR: a checkout that has apps/desktop (the build writes into it: a copy). CACHEDIR: where cargo's target and registry are kept
#   between runs (not in /tmp).
set -eu
image=$1 arch=$2 src=$(cd "$3" && pwd) out=$4 cache=$5
mkdir -p "$cache/cargo" "$cache/target-$arch"
cache=$(cd "$cache" && pwd)
podman run --rm --arch "$arch" -v "$src:/src:Z" -v "$cache/cargo:/cargo:Z" -v "$cache/target-$arch:/target:Z" "$image" sh -c '
  set -eu
  export DEBIAN_FRONTEND=noninteractive CARGO_HOME=/cargo RUSTUP_HOME=/cargo/rustup CARGO_TARGET_DIR=/target
  apt-get -qq update
  apt-get -qq install -y --no-install-recommends ca-certificates curl gcc g++ make pkg-config libc6-dev libgtk-3-dev libwebkit2gtk-4.1-dev libssl-dev libdbus-1-dev libxdo-dev binutils >/dev/null
  # rustup-init, pinned by checksum (packaging/musl/build-musl.sh does the same).
  case "$(uname -m)" in
    x86_64) rtarget=x86_64-unknown-linux-gnu rsum=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13 ;;
    aarch64) rtarget=aarch64-unknown-linux-gnu rsum=62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125 ;;
  esac
  if [ ! -x /cargo/bin/cargo ]; then
    curl --proto "=https" --tlsv1.2 -fsSL -o /tmp/rustup-init "https://static.rust-lang.org/rustup/archive/1.29.4/$rtarget/rustup-init"
    echo "$rsum  /tmp/rustup-init" | sha256sum -c -
    chmod +x /tmp/rustup-init
    /tmp/rustup-init -y -q --profile minimal --default-toolchain 1.95 >/dev/null
  fi
  export PATH=/cargo/bin:$PATH
  cd /src/apps/desktop
  cargo build --release --locked
  ldd --version | head -n 1
'
cp "$cache/target-$arch/release/anyway-desktop" "$out"
