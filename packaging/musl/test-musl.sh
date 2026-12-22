#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Run as root in a clean Alpine container, from the repository, with a release's download
# folder at RELEASES/v<VERSION> (the -musl archive and SHA256SUMS): scripts/install.sh picks
# the -musl archive, checks and installs it; the program says its version, runs for a few
# seconds on loopback with --card null and serves its page there; --uninstall removes it.
# Nothing but the program and BusyBox: no alsa-lib, no glibc (gcompat), no systemd.
# Usage: sh packaging/musl/test-musl.sh RELEASES VERSION

set -eu
releases=$1 version=$2
fail() { echo "test-musl.sh: $*" >&2; exit 1; }
apk add --no-cache curl >/dev/null
for p in alsa-lib gcompat libc6-compat; do
  if apk info -e "$p" >/dev/null 2>&1; then fail "$p is installed: not a clean container"; fi
done

out=$(ANYWAY_ROUTE_RELEASES_URL="file://$releases" \
  sh scripts/install.sh --version "$version" --prefix /tmp/prefix --no-sudo --no-attestation 2>&1) || { echo "$out"; fail "install.sh failed"; }
echo "$out"
echo "$out" | grep -q -- "-unknown-linux-musl" || fail "install.sh did not pick the musl program"
echo "$out" | grep -q -- "--card null" || fail "install.sh did not choose --card null"
bin=/tmp/prefix/bin/anyway-route
[ "$("$bin" --version)" = "anyway-route $version" ] || fail "the program says '$("$bin" --version)'"
test -s /tmp/prefix/share/doc/anyway-route/THIRD-PARTY-NOTICES.txt
grep -q 'alsa-lib' /tmp/prefix/share/doc/anyway-route/THIRD-PARTY-NOTICES.txt || fail "the notices leave out alsa-lib"
ls -l "$bin"

# On loopback, the null card: the engine starts, serves its page, and stops on SIGINT.
state=$(mktemp -d)
"$bin" run --card null --interface 127.0.0.1 --state-dir "$state" --no-announce >"$state/out" 2>&1 &
pid=$!
i=0
until curl -fsS -o "$state/page.html" http://127.0.0.1:8080/ 2>/dev/null; do
  i=$((i + 1))
  if [ "$i" -ge 30 ] || ! kill -0 "$pid" 2>/dev/null; then cat "$state/out"; fail "no page on 127.0.0.1:8080"; fi
  sleep 1
done
grep -q 'data-page="routing"' "$state/page.html" || fail "the page is not the routing page"
kill -INT "$pid"
wait "$pid" || fail "the engine did not end cleanly on SIGINT"
cat "$state/out"
grep -q 'null virtual card' "$state/out" || fail "the engine did not run the null card"
test -s "$state/patch.toml"

sh scripts/install.sh --uninstall --prefix /tmp/prefix
[ ! -e "$bin" ] || fail "$bin is still there after --uninstall"
echo "test-musl.sh: installed (musl), ran on loopback with the null card, served the page, removed"
