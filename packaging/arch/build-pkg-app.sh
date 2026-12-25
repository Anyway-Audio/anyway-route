#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Builds the pacman package of the Anyway desktop app (docs/packaging/desktop-linux.md) from its
# prebuilt Linux archives, for x86_64 and aarch64: anyway-<pkgver>-<pkgrel>-<arch>.pkg.tar.zst.
# Nothing is compiled. Both architectures are packed on any machine (makepkg's CARCH); only the
# host's can be installed there.
#
# Run as root in an Arch Linux container (makepkg itself runs as the user "builder", made
# here). Usage: sh packaging/arch/build-pkg-app.sh VERSION ARCHIVEDIR OUTDIR
#   ARCHIVEDIR holds anyway-desktop-VERSION-{x86_64,aarch64}-unknown-linux-gnu.tar.gz, each
#   with a folder of that name holding anyway-desktop, LICENSE, README.md, CHANGELOG.md,
#   COMMERCIAL.md, TRADEMARKS.md and THIRD-PARTY-NOTICES.txt.
# Checks each package with namcap, and that it holds what it should (its arch, the program's
# machine, no install script).

set -eu
version=$1 archives=$2 out=$3
pkgrel=1
case "$version" in
  [0-9]*.[0-9]*.[0-9]*) ;;
  *) echo "build-pkg-app.sh: '$version' is not a version" >&2; exit 1 ;;
esac
fail() { echo "build-pkg-app.sh: $*" >&2; exit 1; }
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
pkgver=$(printf '%s' "$version" | tr -d -)
pacman -Syu --noconfirm --needed base-devel namcap file >/dev/null
id builder >/dev/null 2>&1 || useradd -m builder
mkdir -p "$out"
out=$(cd "$out" && pwd)

sum() { sha256sum "$1" | cut -d' ' -f1; }
work=$(mktemp -d)
chmod 755 "$work"
for a in x86_64 aarch64; do
  f="anyway-desktop-$version-$a-unknown-linux-gnu.tar.gz"
  [ -f "$archives/$f" ] || fail "no $archives/$f"
  cp "$archives/$f" "$work/"
done
SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git -C "$repo" log -1 --format=%ct 2>/dev/null || true)} \
  sh "$repo/packaging/desktop/stage-data.sh" "$version" "$work/data"
sed -e "s/@VERSION@/$version/" -e "s/@PKGVER@/$pkgver/" -e "s/@PKGREL@/$pkgrel/" \
  -e "s/@SUM_X86_64@/$(sum "$work/anyway-desktop-$version-x86_64-unknown-linux-gnu.tar.gz")/" \
  -e "s/@SUM_AARCH64@/$(sum "$work/anyway-desktop-$version-aarch64-unknown-linux-gnu.tar.gz")/" \
  "$here/PKGBUILD-app.in" >"$work/PKGBUILD"
if grep -n '@[A-Z0-9_]*@' "$work/PKGBUILD"; then fail "a placeholder is left in the PKGBUILD"; fi
chown -R builder "$work"
cd "$work"
namcap PKGBUILD

for a in x86_64 aarch64; do
  conf="$work/makepkg-$a.conf"
  { cat /etc/makepkg.conf; printf 'CARCH="%s"\nCHOST="%s-pc-linux-gnu"\nPKGDEST="%s"\n' "$a" "$a" "$work/pkg-$a"; } >"$conf"
  mkdir -p "$work/pkg-$a" && chown builder "$work/pkg-$a"
  runuser -u builder -- makepkg --config "$conf" -f --noconfirm --nodeps
  p="$work/pkg-$a/anyway-$pkgver-$pkgrel-$a.pkg.tar.zst"
  [ -f "$p" ] || fail "makepkg made no $p"
  namcap "$p"
  bsdtar -xOf "$p" .PKGINFO | grep -qx "arch = $a" || fail "$p is not for $a"
  tmp=$(mktemp -d)
  bsdtar -xf "$p" -C "$tmp" usr/bin/anyway-desktop
  case "$a" in x86_64) m='x86-64' ;; aarch64) m='ARM aarch64' ;; esac
  file "$tmp/usr/bin/anyway-desktop" | grep -q "$m" || fail "$p's program is not for $a: $(file "$tmp/usr/bin/anyway-desktop")"
  rm -rf "$tmp"
  # No scriptlets: nothing of the app may touch the engine.
  if bsdtar -tf "$p" | grep -qx '.INSTALL'; then fail "$p has an install script"; fi
  bsdtar -tf "$p" | grep -q 'usr/share/applications/audio.anyway.desktop.desktop' || fail "$p has no menu entry"
  cp "$p" "$out/"
done
rm -rf "$work"
echo "build-pkg-app.sh: the app's packages of $version ($pkgver-$pkgrel):"
ls -l "$out"/anyway-*.pkg.tar.zst
