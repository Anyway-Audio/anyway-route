#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Run as root in a clean Fedora or EL9 (AlmaLinux, Rocky Linux) container: installs the
# anyway-route RPM with dnf, checks the program (the plain one: not linked to libpipewire, as
# the Debian package), its file capabilities, the units (systemd-analyze verify), the
# documents; removes the package and checks it is gone. With DESKTOP_RPM, then the same for
# anyway-route-desktop, here with no PipeWire running: it needs libpipewire (not the PipeWire
# daemon), its program is linked to it, it chooses --card null for the installer and runs it
# on loopback and serves its page; then each package replaced by the other (dnf
# --allowerasing), and removed.
# Usage: sh test-rpm.sh RPM VERSION [DESKTOP_RPM]

set -eu
rpm_file=$1 version=$2 desktop_rpm=${3:-}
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
for f in "$bin" /usr/lib/systemd/user/anyway-route.service /usr/lib/systemd/system/anyway-route.service \
  /usr/lib/anyway-route; do
  if [ -e "$f" ]; then fail "$f is still there after dnf remove"; fi
done
echo "test-rpm.sh: installed, checked, removed"
[ -n "$desktop_rpm" ] || exit 0

# --- anyway-route-desktop, with no PipeWire running.
id tester >/dev/null 2>&1 || useradd -m -u 1000 tester
home=$(getent passwd tester | cut -d: -f6)
out=$(SUDO_USER=tester dnf -y install "$desktop_rpm" 2>&1) || { echo "$out"; fail "dnf install of the desktop package failed"; }
echo "$out"
rpm -q anyway-route-desktop
rpm -q --requires anyway-route-desktop | grep -v '^rpmlib' | sort
rpm -q --requires anyway-route-desktop | grep -q 'libpipewire-0.3.so.0' || fail "the desktop package does not require libpipewire-0.3.so.0"
if rpm -q --requires anyway-route-desktop | grep -qx 'pipewire'; then fail "the desktop package requires the PipeWire daemon"; fi
getcap "$bin" | grep -q 'cap_net_bind_service,cap_sys_nice=ep' || fail "$bin has no file capabilities"
cp "$bin" /tmp/anyway-route-nocaps
[ "$(/tmp/anyway-route-nocaps --version)" = "anyway-route $version" ] || fail "the desktop program says '$(/tmp/anyway-route-nocaps --version)'"
ldd /tmp/anyway-route-nocaps | grep -q 'libpipewire-0.3.so.0' || fail "the desktop program is not linked to libpipewire"
grep -qx 'ANYWAY_ROUTE_ARGS=--card null' "$home/.config/anyway-route/service.env" || fail "no --card null for tester: $(cat "$home/.config/anyway-route/service.env" 2>&1)"
[ "$(stat -c %U "$home/.config/anyway-route/service.env")" = tester ] || fail "service.env is not tester's"
echo "$out" | grep -q 'Sound card: --card null' || fail "the install did not say the card"
# No PipeWire daemon here: the program runs, with the null card, and serves its page.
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

# One replaces the other, and back; the one in place keeps its services.
out=$(dnf -y install --allowerasing "$rpm_file" 2>&1) || { echo "$out"; fail "the plain package did not replace the desktop one"; }
echo "$out" | grep -q "takes anyway-route-desktop's place" || { echo "$out"; fail "the desktop package's removal did not see the plain one"; }
rpm -q anyway-route >/dev/null && ! rpm -q anyway-route-desktop >/dev/null 2>&1 || fail "not swapped to anyway-route"
[ -f /usr/lib/anyway-route/package.anyway-route ] || fail "no marker of anyway-route"
[ ! -e /usr/lib/anyway-route/package.anyway-route-desktop ] || fail "the desktop package's marker is left"
[ -x "$bin" ] && [ -s /usr/lib/systemd/user/anyway-route.service ] || fail "the program or the user unit is gone after the swap"
if ldd "$bin" | grep -q libpipewire; then fail "the program is still the desktop one"; fi
dnf -y -q install --allowerasing "$desktop_rpm" >/dev/null
rpm -q anyway-route-desktop >/dev/null && ! rpm -q anyway-route >/dev/null 2>&1 || fail "not swapped back to anyway-route-desktop"
[ -x "$bin" ] && [ -s /usr/lib/systemd/user/anyway-route.service ] || fail "the program or the user unit is gone after the swap back"
ldd "$bin" | grep -q libpipewire || fail "the program is not the desktop one after the swap back"
out=$(dnf -y remove anyway-route-desktop 2>&1)
if echo "$out" | grep -q "place"; then echo "$out"; fail "a removal on its own took itself for a swap"; fi
for f in "$bin" /usr/lib/systemd/user/anyway-route.service /usr/lib/anyway-route; do
  if [ -e "$f" ]; then fail "$f is still there after dnf remove"; fi
done
# The user's own choices stay theirs.
test -s "$home/.config/anyway-route/service.env"
echo "test-rpm.sh: the desktop package installed with no PipeWire, ran, swapped both ways, removed"
