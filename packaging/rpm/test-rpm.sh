#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Run as root in a clean Fedora or EL9 (AlmaLinux, Rocky Linux) container: installs the
# anyway-route RPM with dnf, checks the program (the plain one: not linked to libpipewire, as
# the Debian package), its file capabilities, the units (systemd-analyze verify), the
# documents; removes the package and checks it is gone.
# Usage: sh test-rpm.sh RPM VERSION

set -eu
rpm_file=$1 version=$2
fail() { echo "test-rpm.sh: $*" >&2; exit 1; }

dnf -y -q install "$rpm_file" libcap systemd >/dev/null
rpm -q anyway-route
rpm -q --requires anyway-route | grep -v '^rpmlib' | sort
if rpm -q --requires anyway-route | grep -q libpipewire; then fail "the package requires libpipewire"; fi
rpm -q --requires anyway-route | grep -q 'libasound.so.2' || fail "the package does not require libasound.so.2"

bin=/usr/bin/anyway-route
[ -f "$bin" ] && [ ! -L "$bin" ] || fail "$bin is not a file"
getcap "$bin" | grep -q 'cap_net_bind_service,cap_sys_nice=ep' || fail "$bin has no file capabilities"
# Run from a copy, which has no file capabilities: a container's bounding set may lack
# CAP_SYS_NICE, and then the kernel refuses to start a program that has it (EPERM).
cp "$bin" /tmp/anyway-route-nocaps
[ "$(/tmp/anyway-route-nocaps --version)" = "anyway-route $version" ] || fail "the program says '$(/tmp/anyway-route-nocaps --version)'"
if ldd /tmp/anyway-route-nocaps | grep -q libpipewire; then fail "the program is linked to libpipewire"; fi

grep -q '^ExecStart=/usr/bin/anyway-route run' /usr/lib/systemd/user/anyway-route.service
grep -q '^ExecStart=/usr/bin/anyway-route run --state-dir /var/lib/anyway-route' /usr/lib/systemd/system/anyway-route.service
grep -q '^Environment=ANYWAY_ROUTE_ARGS=$' /usr/lib/systemd/system/anyway-route.service
XDG_RUNTIME_DIR=$(mktemp -d) systemd-analyze verify --user /usr/lib/systemd/user/anyway-route.service
systemd-analyze verify /usr/lib/systemd/system/anyway-route.service
# Not in an image that leaves documents out (tsflags=nodocs).
if ! grep -qs '^tsflags=.*nodocs' /etc/dnf/dnf.conf; then
  test -s /usr/share/licenses/anyway-route/THIRD-PARTY-NOTICES.txt
  test -s /usr/share/doc/anyway-route/README.Fedora
fi

dnf -y -q remove anyway-route >/dev/null
for f in "$bin" /usr/lib/systemd/user/anyway-route.service /usr/lib/systemd/system/anyway-route.service; do
  if [ -e "$f" ]; then fail "$f is still there after dnf remove"; fi
done
echo "test-rpm.sh: installed, checked, removed"
