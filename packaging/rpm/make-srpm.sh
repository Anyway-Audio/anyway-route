#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Makes the source RPM of Anyway Route (docs/packaging/rpm.md) from this checkout's HEAD:
# anyway-route-<version>.tar.gz (git archive) and packaging/rpm/anyway-route.spec with the
# release (Cargo.toml's [workspace.package] version) written into it, so that
# `rpmbuild --rebuild` and COPR need no --define. With `desktop`, the source package of
# anyway-route-desktop from the same spec (built --with desktop: the program with the virtual
# sound card), anyway-route-desktop-<version>.src.rpm.
# Usage: sh packaging/rpm/make-srpm.sh OUTDIR [desktop]
# Needs git and rpmbuild (rpm-build). Run from anywhere in the checkout. .copr/Makefile runs it.

set -eu
out=$1 variant=${2:-}
case "$variant" in
  "") name=anyway-route with="" ;;
  desktop) name=anyway-route-desktop with="%global _with_desktop --with-desktop" ;;
  *) echo "make-srpm.sh: '$variant' is not desktop" >&2; exit 1 ;;
esac
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\([^"]*\)"/\1/p' "$repo/Cargo.toml")
case "$version" in
  [0-9]*.[0-9]*.[0-9]*) ;;
  *) echo "make-srpm.sh: no [workspace.package] version in Cargo.toml (got '$version')" >&2; exit 1 ;;
esac
top=$(mktemp -d)
trap 'rm -rf "$top"' EXIT
mkdir -p "$top/SOURCES" "$top/SPECS" "$out"
git -C "$repo" archive --format=tar.gz --prefix="anyway-route-$version/" \
  -o "$top/SOURCES/anyway-route-$version.tar.gz" HEAD
# The %changelog entry names this release (the spec's own names the one it was written for).
rpm_version=$(printf '%s' "$version" | tr - '~')
spec="$top/SPECS/$name.spec"
{
  echo "%global upstream_version $version"
  [ -n "$with" ] && echo "$with"
  sed "s/^\(\* .* - \)[^ ]*-1\$/\1$rpm_version-1/" "$here/anyway-route.spec"
} >"$spec"
grep -q "^\* .* - $rpm_version-1\$" "$spec"
out=$(cd "$out" && pwd)
rpmbuild -bs --define "_topdir $top" --define "_srcrpmdir $out" "$spec"
ls -l "$out/$name-$rpm_version"-*.src.rpm
