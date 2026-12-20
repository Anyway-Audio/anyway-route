#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Run as root in a clean Fedora or EL9 (AlmaLinux, Rocky Linux) container: installs the
# anyway-route RPM with dnf, checks the program, the link to the plain program (no PipeWire
# library yet), the file capabilities, the units (systemd-analyze verify), the documents;
# installs pipewire-libs and checks the link moves to the PipeWire program, which runs;
# removes pipewire-libs and checks it moves back; removes the package and checks it is gone.
# Usage: sh test-rpm.sh RPM VERSION

set -eu
rpm_file=$1 version=$2
fail() { echo "test-rpm.sh: $*" >&2; exit 1; }
# Runs a program from a copy, which has no file capabilities: a container's bounding set may
# lack CAP_SYS_NICE, and then the kernel refuses to start a program that has it (EPERM).
version_of() { cp "$1" /tmp/anyway-route-nocaps && /tmp/anyway-route-nocaps --version; }

dnf -y -q install "$rpm_file" libcap systemd >/dev/null
rpm -q anyway-route
rpm -q --requires anyway-route | grep -v '^rpmlib' | sort
if rpm -q --requires anyway-route | grep -q libpipewire; then fail "the package requires libpipewire"; fi
rpm -q --requires anyway-route | grep -q 'libasound.so.2' || fail "the package does not require libasound.so.2"

prog=/usr/libexec/anyway-route
[ -L /usr/bin/anyway-route ] || fail "/usr/bin/anyway-route is not a link"
want=anyway-route
[ -e /usr/lib64/libpipewire-0.3.so.0 ] && want=anyway-route-pipewire
[ "$(readlink /usr/bin/anyway-route)" = "../libexec/anyway-route/$want" ] ||
  fail "/usr/bin/anyway-route points at $(readlink /usr/bin/anyway-route), not $want"
for p in anyway-route anyway-route-pipewire; do
  getcap "$prog/$p" | grep -q 'cap_net_bind_service,cap_sys_nice=ep' || fail "$prog/$p has no file capabilities"
done
[ "$(version_of "$prog/anyway-route")" = "anyway-route $version" ] || fail "the plain program says '$(version_of "$prog/anyway-route")'"
# The link resolves to a program that starts.
[ "$(version_of "$(readlink -f /usr/bin/anyway-route)")" = "anyway-route $version" ] || fail "/usr/bin/anyway-route does not run"

grep -q '^ExecStart=/usr/bin/anyway-route run' /usr/lib/systemd/user/anyway-route.service
grep -q '^ExecStart=/usr/bin/anyway-route run --state-dir /var/lib/anyway-route' /usr/lib/systemd/system/anyway-route.service
grep -q '^Environment=ANYWAY_ROUTE_ARGS=$' /usr/lib/systemd/system/anyway-route.service
XDG_RUNTIME_DIR=$(mktemp -d) systemd-analyze verify --user /usr/lib/systemd/user/anyway-route.service
systemd-analyze verify /usr/lib/systemd/system/anyway-route.service
# Not in an image that leaves documents out (tsflags=nodocs: Fedora's and AlmaLinux's
# container images).
if ! grep -qs '^tsflags=.*nodocs' /etc/dnf/dnf.conf; then
  test -s /usr/share/licenses/anyway-route/THIRD-PARTY-NOTICES.txt
  test -s /usr/share/doc/anyway-route/README.Fedora
fi

# PipeWire's library installed: the link moves to the program with the virtual card.
dnf -y -q install pipewire-libs >/dev/null
[ "$(readlink /usr/bin/anyway-route)" = ../libexec/anyway-route/anyway-route-pipewire ] ||
  fail "with pipewire-libs, /usr/bin/anyway-route points at $(readlink /usr/bin/anyway-route)"
[ "$(version_of /usr/bin/anyway-route)" = "anyway-route $version" ] || fail "the PipeWire program does not run"
ldd /tmp/anyway-route-nocaps | grep -q 'libpipewire-0.3.so.0' || fail "the PipeWire program is not linked to libpipewire"
# And removed: back to the plain one.
rpm -e --nodeps pipewire-libs
[ "$(readlink /usr/bin/anyway-route)" = ../libexec/anyway-route/anyway-route ] ||
  fail "without pipewire-libs, /usr/bin/anyway-route points at $(readlink /usr/bin/anyway-route)"
[ "$(version_of /usr/bin/anyway-route)" = "anyway-route $version" ] || fail "the plain program does not run"

dnf -y -q remove anyway-route >/dev/null
for f in /usr/bin/anyway-route "$prog" /usr/lib/systemd/user/anyway-route.service /usr/lib/systemd/system/anyway-route.service; do
  if [ -e "$f" ] || [ -L "$f" ]; then fail "$f is still there after dnf remove"; fi
done
echo "test-rpm.sh: installed, checked, the link followed pipewire-libs, removed"
