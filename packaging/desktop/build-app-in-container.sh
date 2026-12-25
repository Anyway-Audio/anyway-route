#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds the real app (apps/desktop, program anyway-desktop) in a Debian or Ubuntu container, so
# that its glibc is that system's: the oldest one that is to run it (ubuntu:22.04, glibc 2.35, as
# the engine's Linux archives). The Rust toolchain is rustup's, at the version the repository
# names; the cargo and rustup downloads are not pinned by checksum here (a release job would).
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
  [ -x /cargo/bin/cargo ] || curl --proto "=https" --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.95 >/dev/null
  export PATH=/cargo/bin:$PATH
  cd /src/apps/desktop
  cargo build --release --locked
  ldd --version | head -n 1
'
cp "$cache/target-$arch/release/anyway-desktop" "$out"
