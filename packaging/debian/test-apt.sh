#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Run as root in a clean Debian 12 or Raspberry Pi OS container, with the repository made by
# make-repo.sh at REPO (a folder): adds it the way docs/getting-started tells a user to (the
# key in /etc/apt/keyrings, a deb822 sources file with Signed-By), installs anyway-route,
# checks the files, the capabilities and the program, removes it and checks it is gone.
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
apt-get remove -y anyway-route
if [ -e /usr/bin/anyway-route ]; then echo "test-apt.sh: /usr/bin/anyway-route is still there" >&2; exit 1; fi
# A changed Release is refused (the signature no longer matches).
sed -i 's/^Label: .*/Label: changed/' "$repo/dists/stable/InRelease"
if apt-get update 2>&1 | grep -qi 'NOSPLIT\|BADSIG\|not signed\|invalid\|signature verification\|manipulated'; then
  echo "test-apt.sh: a changed InRelease is refused"
else
  apt-get update 2>&1 | tail -5
  echo "test-apt.sh: a changed InRelease was not refused" >&2; exit 1
fi
echo "test-apt.sh: added, installed, checked, removed"
