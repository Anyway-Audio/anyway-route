#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Makes the source RPM of Anyway Route (docs/packaging/rpm.md) from this checkout's HEAD:
# anyway-route-<version>.tar.gz (git archive) and packaging/rpm/anyway-route.spec with the
# release (Cargo.toml's [workspace.package] version) written into it, so that
# `rpmbuild --rebuild` and COPR need no --define.
# Usage: sh packaging/rpm/make-srpm.sh OUTDIR
# Needs git and rpmbuild (rpm-build). Run from anywhere in the checkout. .copr/Makefile runs it.

set -eu
out=$1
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
{
  echo "%global upstream_version $version"
  sed "s/^\(\* .* - \)[^ ]*-1\$/\1$rpm_version-1/" "$here/anyway-route.spec"
} >"$top/SPECS/anyway-route.spec"
grep -q "^\* .* - $rpm_version-1\$" "$top/SPECS/anyway-route.spec"
out=$(cd "$out" && pwd)
rpmbuild -bs --define "_topdir $top" --define "_srcrpmdir $out" "$top/SPECS/anyway-route.spec"
ls -l "$out"/anyway-route-*.src.rpm
