#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Makes the app's three Linux packages for one architecture from a program built by
# packaging/desktop/stub (or, later, the app's own), for packaging/desktop/test-linux.sh:
#   OUTDIR/anyway_VERSION_ARCH.deb       nfpm (on PATH), on this machine
#   OUTDIR/anyway-RPMVERSION-1.*.ARCH.rpm   rpmbuild --with stub, in a Fedora container of ARCH
#   OUTDIR/anyway-PKGVER-1-ARCH.pkg.tar.zst  build-pkg-app.sh, in an Arch container (x86-64 only
#                                            image; both programs are packed: give both)
# Usage: sh packaging/desktop/make-test-packages.sh VERSION OUTDIR BIN-amd64 BIN-arm64 amd64|arm64
# The repository must be committed: the .rpm is built from `git archive HEAD`.
set -eu
version=$1 out=$2 bin_amd64=$3 bin_arm64=$4 arch=$5
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
case "$arch" in amd64) bin=$bin_amd64 march=x86_64 ;; arm64) bin=$bin_arm64 march=aarch64 ;; *) echo "arch?" >&2; exit 1 ;; esac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/docs"
for f in LICENSE README.md CHANGELOG.md COMMERCIAL.md TRADEMARKS.md; do cp "$repo/$f" "$work/docs/"; done
cp "${NOTICES:?NOTICES: the app's real THIRD-PARTY-NOTICES.txt (scripts/third-party-notices.py --manifest-path apps/desktop/Cargo.toml --package anyway-desktop)}" "$work/docs/THIRD-PARTY-NOTICES.txt"

# deb
sh "$repo/packaging/debian/build-deb-app.sh" "$version" "$arch" "$bin" "$work/docs" "$out"

# rpm: from the source package, in Fedora (SKIP_RPM=1: not now)
# REAL_RPM=1: the rpm builds the app from this tree (apps/desktop, cargo, in the container), as a
# release does; RPM_DIST=.fc45b gives it another release number, for a test of an update.
if [ -z "${SKIP_RPM:-}" ]; then
variant=app-stub; [ -n "${REAL_RPM:-}" ] && variant=app
ANYWAY_TEST_VERSION="$version" sh "$repo/packaging/rpm/make-srpm.sh" "$work/srpm" "$variant" >/dev/null
podman run --rm --arch "$arch" -e RPM_DIST="${RPM_DIST:-}" -v "$work:/w:Z" -v "$out:/out:Z" registry.fedoraproject.org/fedora:45 sh -c '
  set -eu
  dnf -y -q install rpm-build dnf-plugins-core >/dev/null
  srpm=$(ls /w/srpm/anyway-[0-9]*.src.rpm)
  dnf -y -q builddep "$srpm" >/dev/null
  rpmbuild --rebuild --define "_rpmdir /w/rpms" ${RPM_DIST:+--define "dist $RPM_DIST"} "$srpm" >/w/rpmbuild.log 2>&1 || { tail -30 /w/rpmbuild.log; exit 1; }
  cp /w/rpms/*/anyway-[0-9]*.rpm /out/
'
fi

# pacman: from archives of the programs (the release's layout), both architectures
for a in amd64 arm64; do
  case "$a" in amd64) b=$bin_amd64 m=x86_64 ;; arm64) b=$bin_arm64 m=aarch64 ;; esac
  d="anyway-desktop-$version-$m-unknown-linux-gnu"
  mkdir -p "$work/arc/$d"
  cp "$b" "$work/arc/$d/anyway-desktop"
  cp "$work/docs/"* "$work/arc/$d/"
  tar -czf "$work/arc/$d.tar.gz" -C "$work/arc" "$d"
done
podman run --rm -v "$repo:/repo:ro,Z" -v "$work/arc:/arc:ro,Z" -v "$out:/out:Z" docker.io/library/archlinux:latest \
  sh -c 'cp -r /repo /r && cd /r && SOURCE_DATE_EPOCH='"$(git -C "$repo" log -1 --format=%ct)"' sh packaging/arch/build-pkg-app.sh '"$version"' /arc /out'
ls -l "$out"
