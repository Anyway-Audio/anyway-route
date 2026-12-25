#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Makes Anyway Audio's pacman repository (docs/packaging/pacman.md), named "anyway", from a
# folder of anyway-route pacman packages (*.pkg.tar.zst, any number of versions: the newest of
# each package and architecture is taken, as pacman holds one): OUTDIR/x86_64/ and
# OUTDIR/aarch64/, each with its packages and the databases anyway.db and anyway.files (and
# their .tar.gz, of which they are copies, not links: GitHub Pages serves no links).
# Signed with the GPG key KEYID from the keyring in $GNUPGHOME: a detached signature (.sig)
# for each package and database, and the public key as OUTDIR/anyway-pacman-key.asc. With
# KEYID "-", not signed (the caller signs, so that no key is in reach while this script runs:
# the pacman repository's workflow does so, with the same gpg lines as here).
#
# Usage: sh packaging/arch/make-repo.sh PKGDIR OUTDIR KEYID
# Needs: repo-add and vercmp (pacman), bsdtar, gpg. OUTDIR is made afresh.

set -eu
pkgdir=$1 out=$2 key=$3
rm -rf "$out"
mkdir -p "$out"
found=no
for a in x86_64 aarch64; do
  mkdir -p "$out/$a"
  for n in anyway-route anyway-route-desktop anyway; do
    best="" bestver=""
    for f in "$pkgdir"/*.pkg.tar.zst; do
      [ -f "$f" ] || continue
      info=$(bsdtar -xOf "$f" .PKGINFO)
      [ "$(printf '%s\n' "$info" | sed -n 's/^pkgname = //p')" = "$n" ] || continue
      [ "$(printf '%s\n' "$info" | sed -n 's/^arch = //p')" = "$a" ] || continue
      v=$(printf '%s\n' "$info" | sed -n 's/^pkgver = //p')
      if [ -z "$best" ] || [ "$(vercmp "$v" "$bestver")" -gt 0 ]; then best=$f bestver=$v; fi
    done
    [ -n "$best" ] || continue
    # Named as makepkg names it, whatever the download was called.
    cp "$best" "$out/$a/$n-$bestver-$a.pkg.tar.zst"
    found=yes
  done
  set -- "$out/$a"/*.pkg.tar.zst
  [ -f "$1" ] || continue
  repo-add --quiet --new "$out/$a/anyway.db.tar.gz" "$@"
  for d in db files; do
    rm -f "$out/$a/anyway.$d" "$out/$a/anyway.$d.tar.gz.old"
    cp "$out/$a/anyway.$d.tar.gz" "$out/$a/anyway.$d"
  done
done
[ "$found" = yes ] || { echo "make-repo.sh: no anyway-route package in $pkgdir" >&2; exit 1; }
if [ "$key" = - ]; then
  echo "made the repository in $out, not signed:"
  (cd "$out" && find . -type f | sort)
  exit 0
fi
for f in "$out"/*/*.pkg.tar.zst "$out"/*/anyway.db "$out"/*/anyway.db.tar.gz "$out"/*/anyway.files "$out"/*/anyway.files.tar.gz; do
  [ -f "$f" ] || continue
  gpg --batch --yes --local-user "$key" --no-armor --detach-sign -o "$f.sig" "$f"
done
gpg --batch --yes --armor --export "$key" >"$out/anyway-pacman-key.asc"
echo "made the repository in $out:"
(cd "$out" && find . -type f | sort)
