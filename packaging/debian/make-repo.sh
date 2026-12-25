#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Makes a signed apt repository from a folder of anyway-route .deb files (any names)
# (docs/packaging/apt.md): pool/main/a/anyway-route/*.deb, and for the suite "stable",
# component "main", architectures amd64 and arm64: Packages, Packages.gz, Release,
# InRelease and Release.gpg. Signed with the GPG key KEYID from the keyring in $GNUPGHOME;
# with KEYID "-", not signed (the caller signs dists/stable/Release itself, so that no key is
# in reach while this script runs: the apt repository's workflow does so).
#
# Usage: sh packaging/debian/make-repo.sh DEBDIR OUTDIR KEYID
# Needs: apt-ftparchive (apt-utils), dpkg-deb, gpg, gzip. OUTDIR is made afresh.

set -eu
debdir=$1 out=$2 key=$3
rm -rf "$out"
mkdir -p "$out/pool/main/a/anyway-route"
found=no
for f in "$debdir"/*.deb; do
  [ -f "$f" ] || continue
  # Named in the pool as Debian names it, whatever the download was called.
  name=$(dpkg-deb -f "$f" Package)_$(dpkg-deb -f "$f" Version)_$(dpkg-deb -f "$f" Architecture).deb
  case "$name" in anyway-route_*_amd64.deb | anyway-route_*_arm64.deb | anyway-route-desktop_*_amd64.deb | anyway-route-desktop_*_arm64.deb | anyway_*_amd64.deb | anyway_*_arm64.deb) ;; *) continue ;; esac
  cp "$f" "$out/pool/main/a/anyway-route/$name"
  found=yes
done
[ "$found" = yes ] || { echo "make-repo.sh: no anyway-route .deb in $debdir" >&2; exit 1; }

cd "$out"
for arch in amd64 arm64; do
  d="dists/stable/main/binary-$arch"
  mkdir -p "$d"
  apt-ftparchive --arch "$arch" packages pool >"$d/Packages"
  gzip -9n <"$d/Packages" >"$d/Packages.gz"
done
apt-ftparchive \
  -o APT::FTPArchive::Release::Origin="Anyway Audio" \
  -o APT::FTPArchive::Release::Label="Anyway Audio" \
  -o APT::FTPArchive::Release::Suite=stable \
  -o APT::FTPArchive::Release::Codename=stable \
  -o APT::FTPArchive::Release::Architectures="amd64 arm64" \
  -o APT::FTPArchive::Release::Components=main \
  -o APT::FTPArchive::Release::Description="Anyway Audio's programs (Anyway Route)" \
  release dists/stable >Release.new
# Written outside dists/ first: otherwise the Release being written lists itself.
mv Release.new dists/stable/Release
if [ "$key" = - ]; then
  echo "made the repository in $out, not signed:"
  find . -type f | sort
  exit 0
fi
gpg --batch --yes --local-user "$key" --clearsign -o dists/stable/InRelease dists/stable/Release
gpg --batch --yes --local-user "$key" --armor --detach-sign -o dists/stable/Release.gpg dists/stable/Release
gpg --batch --yes --armor --export "$key" >anyway-archive-keyring.asc
gpg --batch --yes --export "$key" >anyway-archive-keyring.gpg
echo "made the repository in $out:"
find . -type f | sort
