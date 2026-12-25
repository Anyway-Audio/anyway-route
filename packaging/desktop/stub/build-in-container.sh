#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds the stand-in program (anyway-desktop-stub.c) in a Debian or Ubuntu container, so that
# its glibc is that system's: the oldest one that is to run it (ubuntu:22.04, glibc 2.35, as
# the Linux archives of the engine). Runs podman; --arch makes it an arm64 program on an x86-64
# machine when qemu-user-static is there.
# Usage: sh packaging/desktop/stub/build-in-container.sh IMAGE ARCH VERSION OUTFILE
#   ARCH: amd64 or arm64. OUTFILE: where the program is written.
set -eu
image=$1 arch=$2 version=$3 out=$4
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp "$here/anyway-desktop-stub.c" "$here/build.sh" "$work/"
podman run --rm --arch "$arch" -v "$work:/w:Z" "$image" sh -c "
  set -eu
  export DEBIAN_FRONTEND=noninteractive
  apt-get -qq update
  apt-get -qq install -y --no-install-recommends gcc libc6-dev pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev >/dev/null
  sh /w/build.sh '$version' /w/anyway-desktop
  ldd --version | head -n 1
"
cp "$work/anyway-desktop" "$out"
