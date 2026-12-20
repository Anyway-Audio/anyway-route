#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Run as root in a clean Debian 12 or Raspberry Pi OS container, with the repository made by
# make-repo.sh at REPO (a folder): adds it the way docs/getting-started tells a user to (the
# key in /etc/apt/keyrings, a deb822 sources file with Signed-By), installs anyway-route,
# checks the files, the capabilities and the program, removes it and checks it is gone. Then
# anyway-route-desktop, here with no PipeWire running (a headless system): it brings
# libpipewire but not the PipeWire daemon, its program is linked to it, it writes --card null
# for the person who installed it, and runs on loopback and serves its page; each package
# replaces the other; removed.
# Usage: sh test-apt.sh REPO VERSION

set -eu
version=$2
# A copy: the last check changes it.
rm -rf /tmp/anyway-apt-repo && cp -R "$1" /tmp/anyway-apt-repo
repo=/tmp/anyway-apt-repo
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends ca-certificates >/dev/null
install -d -m 0755 /etc/apt/keyrings
cp "$repo/anyway-archive-keyring.gpg" /etc/apt/keyrings/anyway-archive-keyring.gpg
cat >/etc/apt/sources.list.d/anyway.sources <<SOURCES
Types: deb
URIs: file://$repo
Suites: stable
Components: main
Signed-By: /etc/apt/keyrings/anyway-archive-keyring.gpg
SOURCES
apt-get update -qq
apt-get install -y anyway-route
getcap /usr/bin/anyway-route | grep -q 'cap_net_bind_service,cap_sys_nice=ep'
# Run from a copy, which has no file capabilities: a container's bounding set may lack
# CAP_SYS_NICE, and then the kernel refuses to start a program that has it (EPERM).
cp /usr/bin/anyway-route /tmp/anyway-route-nocaps
test "$(/tmp/anyway-route-nocaps --version)" = "anyway-route $version"
test -s /usr/lib/systemd/user/anyway-route.service
test -s /usr/lib/systemd/system/anyway-route.service
grep -q '^ExecStart=/usr/bin/anyway-route run' /usr/lib/systemd/user/anyway-route.service
# Not in a minimized image (Ubuntu's), whose dpkg leaves /usr/share/doc out.
if [ ! -f /etc/dpkg/dpkg.cfg.d/excludes ]; then
  test -s /usr/share/doc/anyway-route/copyright
  test -s /usr/share/doc/anyway-route/THIRD-PARTY-NOTICES.txt
fi
dpkg -s anyway-route | grep -E '^(Version|Depends):'
if ldd /tmp/anyway-route-nocaps | grep -q libpipewire; then echo "test-apt.sh: the plain program is linked to libpipewire" >&2; exit 1; fi
apt-get remove -y anyway-route
if [ -e /usr/bin/anyway-route ]; then echo "test-apt.sh: /usr/bin/anyway-route is still there" >&2; exit 1; fi

# --- anyway-route-desktop, headless.
fail() { echo "test-apt.sh: $*" >&2; exit 1; }
apt-get install -y -qq --no-install-recommends curl passwd >/dev/null
id tester >/dev/null 2>&1 || useradd -m tester
home=$(getent passwd tester | cut -d: -f6)
out=$(SUDO_USER=tester apt-get install -y anyway-route-desktop 2>&1) || { echo "$out"; fail "apt install anyway-route-desktop failed"; }
echo "$out"
dpkg -s anyway-route-desktop | grep -E '^(Version|Depends):'
if dpkg-query -W -f '${Status}' pipewire 2>/dev/null | grep -q 'install ok installed'; then fail "the PipeWire daemon was installed"; fi
dpkg-query -W 'libpipewire-0.3-0*' | grep -q . || fail "libpipewire is not installed"
getcap /usr/bin/anyway-route | grep -q 'cap_net_bind_service,cap_sys_nice=ep' || fail "no file capabilities"
cp /usr/bin/anyway-route /tmp/anyway-route-nocaps
test "$(/tmp/anyway-route-nocaps --version)" = "anyway-route $version"
ldd /tmp/anyway-route-nocaps | grep -q 'libpipewire-0.3.so.0' || fail "the desktop program is not linked to libpipewire"
grep -qx 'ANYWAY_ROUTE_ARGS=--card null' "$home/.config/anyway-route/service.env" || fail "no --card null for tester"
echo "$out" | grep -q 'Sound card: --card null' || fail "the install did not say the card"
if [ ! -f /etc/dpkg/dpkg.cfg.d/excludes ]; then
  test -s /usr/share/doc/anyway-route-desktop/THIRD-PARTY-NOTICES.txt
fi
state=$(mktemp -d)
/tmp/anyway-route-nocaps run --card null --interface 127.0.0.1 --state-dir "$state" --no-announce >"$state/out" 2>&1 &
pid=$!
i=0
until curl -fsS -o "$state/page.html" http://127.0.0.1:8080/ 2>/dev/null; do
  i=$((i + 1))
  if [ "$i" -ge 30 ] || ! kill -0 "$pid" 2>/dev/null; then cat "$state/out"; fail "no page on 127.0.0.1:8080"; fi
  sleep 1
done
kill -INT "$pid"
wait "$pid" || { cat "$state/out"; fail "the engine did not end cleanly on SIGINT"; }
grep -q 'data-page="routing"' "$state/page.html" || fail "the page is not the routing page"
# Each replaces the other.
apt-get install -y anyway-route
dpkg-query -W -f '${Status}' anyway-route-desktop 2>/dev/null | grep -q 'install ok installed' && fail "anyway-route did not replace anyway-route-desktop"
if ldd /usr/bin/anyway-route | grep -q libpipewire; then fail "the program is still the desktop one"; fi
apt-get install -y anyway-route-desktop
dpkg-query -W -f '${Status}' anyway-route 2>/dev/null | grep -q 'install ok installed' && fail "anyway-route-desktop did not replace anyway-route"
out=$(apt-get remove -y anyway-route-desktop 2>&1)
if echo "$out" | grep -q "place"; then echo "$out"; fail "a removal on its own took itself for a swap"; fi
if [ -e /usr/bin/anyway-route ] || [ -e /usr/lib/anyway-route ]; then fail "files are still there after apt remove"; fi
# A changed Release is refused (the signature no longer matches).
sed -i 's/^Label: .*/Label: changed/' "$repo/dists/stable/InRelease"
if apt-get update 2>&1 | grep -qi 'NOSPLIT\|BADSIG\|not signed\|invalid\|signature verification\|manipulated'; then
  echo "test-apt.sh: a changed InRelease is refused"
else
  apt-get update 2>&1 | tail -5
  echo "test-apt.sh: a changed InRelease was not refused" >&2; exit 1
fi
echo "test-apt.sh: added, installed, checked, removed"
