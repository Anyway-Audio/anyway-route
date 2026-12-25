#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Makes the source RPM of Anyway Route (docs/packaging/rpm.md) from this checkout's HEAD:
# anyway-route-<version>.tar.gz (git archive) and packaging/rpm/anyway-route.spec with the
# release (Cargo.toml's [workspace.package] version) written into it, so that
# `rpmbuild --rebuild` and COPR need no --define. With `desktop`, the source package of
# anyway-route-desktop from the same spec (built --with desktop: the program with the virtual
# sound card), anyway-route-desktop-<version>.src.rpm.
# With `app`, the source package of the Anyway desktop app, anyway-<version>.src.rpm, from
# packaging/rpm/anyway.spec (`app-stub` builds the stand-in of packaging/desktop/stub, until
# apps/desktop is in the tree).
# Usage: sh packaging/rpm/make-srpm.sh OUTDIR [desktop|app|app-stub]
# Needs git and rpmbuild (rpm-build). Run from anywhere in the checkout. .copr/Makefile runs it.

set -eu
out=$1 variant=${2:-}
case "$variant" in
  "") name=anyway-route with="" ;;
  desktop) name=anyway-route-desktop with="%global _with_desktop --with-desktop" ;;
  app) name=anyway with="" ;;
  app-stub) name=anyway with="%global _with_stub --with-stub" ;;
  *) echo "make-srpm.sh: '$variant' is not desktop, app or app-stub" >&2; exit 1 ;;
esac
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\([^"]*\)"/\1/p' "$repo/Cargo.toml")
# ANYWAY_TEST_VERSION: for the tests of updates (packaging/desktop/test-linux.sh), which need two
# versions of the app's package from one tree; never set by a release.
version=${ANYWAY_TEST_VERSION:-$version}
case "$version" in
  [0-9]*.[0-9]*.[0-9]*) ;;
  *) echo "make-srpm.sh: no [workspace.package] version in Cargo.toml (got '$version')" >&2; exit 1 ;;
esac
top=$(mktemp -d)
trap 'rm -rf "$top"' EXIT
mkdir -p "$top/SOURCES" "$top/SPECS" "$out"
git -C "$repo" archive --format=tar.gz --prefix="anyway-route-$version/" \
  -o "$top/SOURCES/anyway-route-$version.tar.gz" HEAD
# A stand-in build (tests only) takes the app's real notices file, which is not in git
if [ "$variant" = app-stub ] && [ -n "${NOTICES:-}" ]; then
  t=$(mktemp -d); gunzip -c "$top/SOURCES/anyway-route-$version.tar.gz" > "$t/s.tar"
  mkdir "$t/anyway-route-$version"; cp "$NOTICES" "$t/anyway-route-$version/THIRD-PARTY-NOTICES.txt"
  tar -rf "$t/s.tar" -C "$t" "anyway-route-$version/THIRD-PARTY-NOTICES.txt"
  gzip -n -c "$t/s.tar" > "$top/SOURCES/anyway-route-$version.tar.gz"; rm -rf "$t"
fi
# The %changelog entry names this release (the spec's own names the one it was written for).
rpm_version=$(printf '%s' "$version" | tr - '~')
spec="$top/SPECS/$name.spec"
case "$name" in anyway) base=anyway.spec ;; *) base=anyway-route.spec ;; esac
{
  echo "%global upstream_version $version"
  echo "%global release_date $(git -C "$repo" log -1 --format=%cs HEAD)"
  [ -n "$with" ] && echo "$with"
  sed "s/^\(\* .* - \)[^ ]*-1\$/\1$rpm_version-1/" "$here/$base"
} >"$spec"
grep -q "^\* .* - $rpm_version-1\$" "$spec"
out=$(cd "$out" && pwd)
rpmbuild -bs --define "_topdir $top" --define "_srcrpmdir $out" "$spec"
ls -l "$out/$name-$rpm_version"-*.src.rpm
