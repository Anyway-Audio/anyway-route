#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Writes packaging/aur/PKGBUILD and packaging/aur/.SRCINFO of the AUR package anyway-route-bin
# (packaging/aur/PUBLISHING.md) for a release: its version, and the sha256 of its two Linux
# archives (x86_64, aarch64) as the release's SHA256SUMS gives them. The archives are the
# `-pipewire` ones (the virtual sound card; Arch has libpipewire) where the release has them,
# else the plain ones (releases before 0.1.0-alpha.3).
#
# Usage: sh packaging/aur/bump.sh VERSION [SHA256SUMS] [BASE_URL]
#   SHA256SUMS: a file; by default downloaded from the release.
#   BASE_URL: where the archives are, default the release's download folder
#     (https://github.com/Anyway-Audio/anyway-route/releases/download/v<VERSION>); the CI job
#     gives a file:// folder of the run's own archives.
# Needs sh, sed, awk; curl when SHA256SUMS is not given.

set -eu
version=$1
case "$version" in
  [0-9]*.[0-9]*.[0-9]* ) ;;
  *) echo "bump.sh: '$version' is not a version" >&2; exit 1 ;;
esac
here=$(cd "$(dirname "$0")" && pwd)
release="https://github.com/Anyway-Audio/anyway-route/releases/download/v$version"
base=${3:-$release}
sums=${2:-}
tmp=""
if [ -z "$sums" ]; then
  tmp=$(mktemp)
  trap 'rm -f "$tmp"' EXIT
  curl -fsSL -o "$tmp" "$release/SHA256SUMS"
  sums=$tmp
fi
# pacman's version: no '-' (0.1.0-alpha.3 is 0.1.0alpha.3, which vercmp puts before 0.1.0).
pkgver=$(printf '%s' "$version" | tr -d -)

sum_of() { awk -v f="$1" '$2 == f || $2 == "*" f { print $1; exit }' "$sums"; }
variant=-pipewire
if [ -z "$(sum_of "anyway-route-$version-x86_64-unknown-linux-gnu-pipewire.tar.gz")" ]; then
  variant=""
fi
for arch in x86_64 aarch64; do
  s=$(sum_of "anyway-route-$version-$arch-unknown-linux-gnu$variant.tar.gz")
  case "$s" in
    [0-9a-f]*) [ "${#s}" -eq 64 ] || { echo "bump.sh: a bad sum for $arch" >&2; exit 1; } ;;
    *) echo "bump.sh: SHA256SUMS has no anyway-route-$version-$arch-unknown-linux-gnu$variant.tar.gz" >&2; exit 1 ;;
  esac
  eval "sum_$arch=\$s"
done
if [ -n "$variant" ]; then
  depends="'glibc' 'gcc-libs' 'alsa-lib' 'libpipewire' 'libcap'"
  depends_srcinfo="glibc gcc-libs alsa-lib libpipewire libcap"
else
  depends="'glibc' 'gcc-libs' 'alsa-lib' 'libcap'"
  depends_srcinfo="glibc gcc-libs alsa-lib libcap"
fi

cat >"$here/PKGBUILD" <<EOF
# Maintainer: Anyway Audio <chase@anyway.audio>
# Written by packaging/aur/bump.sh in github.com/Anyway-Audio/anyway-route: change it there.

pkgname=anyway-route-bin
_upver=$version
pkgver=$pkgver
pkgrel=1
pkgdesc='AES67 audio engine with a web routing page (prebuilt)'
arch=('x86_64' 'aarch64')
url='https://github.com/Anyway-Audio/anyway-route'
license=('AGPL-3.0-or-later')
depends=($depends)
provides=('anyway-route')
conflicts=('anyway-route')
options=('!strip' '!debug')
install=anyway-route.install
source_x86_64=("$base/anyway-route-\${_upver}-x86_64-unknown-linux-gnu$variant.tar.gz")
source_aarch64=("$base/anyway-route-\${_upver}-aarch64-unknown-linux-gnu$variant.tar.gz")
sha256sums_x86_64=('$sum_x86_64')
sha256sums_aarch64=('$sum_aarch64')

package() {
  cd "anyway-route-\${_upver}-\${CARCH}-unknown-linux-gnu$variant"
  install -Dm755 anyway-route "\$pkgdir/usr/bin/anyway-route"
  # The units of dist/, with the program at /usr/bin, as the Debian and RPM packages.
  install -d "\$pkgdir/usr/lib/systemd/user" "\$pkgdir/usr/lib/systemd/system"
  sed 's|^ExecStart=%h/.local/bin/anyway-route |ExecStart=/usr/bin/anyway-route |' \\
    dist/systemd/user/anyway-route.service >"\$pkgdir/usr/lib/systemd/user/anyway-route.service"
  sed -e 's|/usr/local/bin/anyway-route|/usr/bin/anyway-route|g' \\
    -e 's|^Environment="ANYWAY_ROUTE_ARGS=--interface eth0"\$|Environment=ANYWAY_ROUTE_ARGS=|' \\
    dist/systemd/anyway-route.service >"\$pkgdir/usr/lib/systemd/system/anyway-route.service"
  grep -q '^ExecStart=/usr/bin/anyway-route ' "\$pkgdir/usr/lib/systemd/user/anyway-route.service"
  grep -q '^Environment=ANYWAY_ROUTE_ARGS=\$' "\$pkgdir/usr/lib/systemd/system/anyway-route.service"
  install -Dm644 LICENSE "\$pkgdir/usr/share/licenses/\$pkgname/LICENSE"
  install -Dm644 THIRD-PARTY-NOTICES.txt "\$pkgdir/usr/share/licenses/\$pkgname/THIRD-PARTY-NOTICES.txt"
  install -d "\$pkgdir/usr/share/doc/\$pkgname"
  install -m644 README.md CHANGELOG.md COMMERCIAL.md TRADEMARKS.md "\$pkgdir/usr/share/doc/\$pkgname/"
}
EOF

# What `makepkg --printsrcinfo` writes for that PKGBUILD (the CI job checks they agree).
{
  printf 'pkgbase = anyway-route-bin\n'
  printf '\tpkgdesc = AES67 audio engine with a web routing page (prebuilt)\n'
  printf '\tpkgver = %s\n' "$pkgver"
  printf '\tpkgrel = 1\n'
  printf '\turl = https://github.com/Anyway-Audio/anyway-route\n'
  printf '\tinstall = anyway-route.install\n'
  printf '\tarch = x86_64\n'
  printf '\tarch = aarch64\n'
  printf '\tlicense = AGPL-3.0-or-later\n'
  for d in $depends_srcinfo; do printf '\tdepends = %s\n' "$d"; done
  printf '\tprovides = anyway-route\n'
  printf '\tconflicts = anyway-route\n'
  printf '\toptions = !strip\n'
  printf '\toptions = !debug\n'
  for arch in x86_64 aarch64; do
    eval "s=\$sum_$arch"
    printf '\tsource_%s = %s/anyway-route-%s-%s-unknown-linux-gnu%s.tar.gz\n' "$arch" "$base" "$version" "$arch" "$variant"
    printf '\tsha256sums_%s = %s\n' "$arch" "$s"
  done
  printf '\npkgname = anyway-route-bin\n'
} >"$here/.SRCINFO"
echo "bump.sh: PKGBUILD and .SRCINFO for $version ($pkgver), archives${variant:+ $variant}:"
echo "  x86_64  $sum_x86_64"
echo "  aarch64 $sum_aarch64"
