#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds the pacman packages of a release (docs/packaging/pacman.md) from its prebuilt Linux
# archives, for x86_64 and aarch64: anyway-route-<pkgver>-<pkgrel>-<arch>.pkg.tar.zst (the
# plain program) and anyway-route-desktop-... (the -pipewire program, the virtual sound card).
# Nothing is compiled: the programs are the archives', as in the .deb files. Both
# architectures are packed on any machine (makepkg's CARCH); only the host's can be installed
# there.
#
# Run as root in an Arch Linux container (makepkg itself runs as the user "builder", made
# here: it refuses root). Usage: sh packaging/arch/build-pkgs.sh VERSION ARCHIVEDIR OUTDIR
#   ARCHIVEDIR holds anyway-route-VERSION-{x86_64,aarch64}-unknown-linux-gnu{,-pipewire}.tar.gz.
# Checks each package with namcap, and that it holds what it should (its arch, the program's
# machine, libpipewire for the desktop one only).

set -eu
version=$1 archives=$2 out=$3
pkgrel=1
case "$version" in
  [0-9]*.[0-9]*.[0-9]*) ;;
  *) echo "build-pkgs.sh: '$version' is not a version" >&2; exit 1 ;;
esac
fail() { echo "build-pkgs.sh: $*" >&2; exit 1; }
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
# pacman's version: no '-' (0.1.0-beta.2 is 0.1.0beta.2, which vercmp puts before 0.1.0).
pkgver=$(printf '%s' "$version" | tr -d -)
pacman -Syu --noconfirm --needed base-devel namcap file >/dev/null
id builder >/dev/null 2>&1 || useradd -m builder
mkdir -p "$out"
out=$(cd "$out" && pwd)

sum() { sha256sum "$1" | cut -d' ' -f1; }
work=$(mktemp -d)
chmod 755 "$work"
for a in x86_64 aarch64; do
  for v in "" -pipewire; do
    f="anyway-route-$version-$a-unknown-linux-gnu$v.tar.gz"
    [ -f "$archives/$f" ] || fail "no $archives/$f"
    cp "$archives/$f" "$work/"
  done
done
cp "$here/README.Arch" "$repo/packaging/linux/package-setup" "$work/"
for n in anyway-route anyway-route-desktop; do
  sed "s/@NAME@/$n/g" "$here/package.install.in" >"$work/$n.install"
done
sed -e "s/@VERSION@/$version/" -e "s/@PKGVER@/$pkgver/" -e "s/@PKGREL@/$pkgrel/" \
  -e "s/@SUM_X86_64@/$(sum "$work/anyway-route-$version-x86_64-unknown-linux-gnu.tar.gz")/" \
  -e "s/@SUM_X86_64_PW@/$(sum "$work/anyway-route-$version-x86_64-unknown-linux-gnu-pipewire.tar.gz")/" \
  -e "s/@SUM_AARCH64@/$(sum "$work/anyway-route-$version-aarch64-unknown-linux-gnu.tar.gz")/" \
  -e "s/@SUM_AARCH64_PW@/$(sum "$work/anyway-route-$version-aarch64-unknown-linux-gnu-pipewire.tar.gz")/" \
  -e "s/@SUM_README@/$(sum "$work/README.Arch")/g" -e "s/@SUM_SETUP@/$(sum "$work/package-setup")/g" \
  "$here/PKGBUILD.in" >"$work/PKGBUILD"
if grep -n '@[A-Z0-9_]*@' "$work/PKGBUILD"; then fail "a placeholder is left in the PKGBUILD"; fi
chown -R builder "$work"
cd "$work"
namcap PKGBUILD

for a in x86_64 aarch64; do
  # makepkg's own configuration, with the architecture to pack for.
  conf="$work/makepkg-$a.conf"
  { cat /etc/makepkg.conf; printf 'CARCH="%s"\nCHOST="%s-pc-linux-gnu"\nPKGDEST="%s"\n' "$a" "$a" "$work/pkg-$a"; } >"$conf"
  mkdir -p "$work/pkg-$a" && chown builder "$work/pkg-$a"
  runuser -u builder -- makepkg --config "$conf" -f --noconfirm --nodeps
  for n in anyway-route anyway-route-desktop; do
    p="$work/pkg-$a/$n-$pkgver-$pkgrel-$a.pkg.tar.zst"
    [ -f "$p" ] || fail "makepkg made no $p"
    namcap "$p"
    bsdtar -xOf "$p" .PKGINFO | grep -qx "arch = $a" || fail "$p is not for $a"
    tmp=$(mktemp -d)
    bsdtar -xf "$p" -C "$tmp" usr/bin/anyway-route usr/lib/anyway-route
    case "$a" in x86_64) m='x86-64' ;; aarch64) m='ARM aarch64' ;; esac
    file "$tmp/usr/bin/anyway-route" | grep -q "$m" || fail "$p's program is not for $a: $(file "$tmp/usr/bin/anyway-route")"
    test -f "$tmp/usr/lib/anyway-route/package.$n" || fail "$p has no marker package.$n"
    if [ "$n" = anyway-route-desktop ]; then
      bsdtar -xOf "$p" .PKGINFO | grep -qx 'depend = libpipewire' || fail "$p does not depend on libpipewire"
    elif bsdtar -xOf "$p" .PKGINFO | grep -q 'libpipewire'; then
      fail "$p depends on libpipewire"
    fi
    rm -rf "$tmp"
    cp "$p" "$out/"
  done
done
rm -rf "$work"
echo "build-pkgs.sh: the packages of $version ($pkgver-$pkgrel):"
ls -l "$out"/*.pkg.tar.zst
