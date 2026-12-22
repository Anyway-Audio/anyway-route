#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Run as root in a clean Arch Linux container (x86_64), with the repository made by
# make-repo.sh at REPO (a folder, signed): adds it the way docs/getting-started/arch.md tells a
# user to (the key imported into pacman's keyring after its fingerprint is checked, and
# locally signed; the [anyway] entry in pacman.conf with signatures required), installs
# anyway-route-desktop with `pacman -Syu` for a user who ran it through sudo (here with no
# PipeWire running: --card null written for them), checks the program, its capabilities,
# libpipewire, the units and the files, runs it on loopback and fetches its page; swaps it for
# anyway-route and back; removes it. Then a changed database and a changed package are refused.
# Usage: sh test-pacman.sh REPO VERSION

set -eu
version=$2
fail() { echo "test-pacman.sh: $*" >&2; exit 1; }
# A copy: the last checks change it.
rm -rf /tmp/anyway-pacman-repo && cp -R "$1" /tmp/anyway-pacman-repo
repo=/tmp/anyway-pacman-repo
pacman -Syu --noconfirm --needed curl >/dev/null

# --- Adding the repository, as a user does.
pacman-key --init >/dev/null 2>&1
fpr=$(gpg --batch --with-colons --import-options show-only --import "$repo/anyway-pacman-key.asc" 2>/dev/null | awk -F: '/^fpr/ { print $10; exit }')
[ -n "$fpr" ] || fail "no key in $repo/anyway-pacman-key.asc"
echo "the repository's key: $fpr"
pacman-key --add "$repo/anyway-pacman-key.asc"
pacman-key --lsign-key "$fpr"
cat >>/etc/pacman.conf <<CONF

[anyway]
SigLevel = Required DatabaseRequired
Server = file://$repo/\$arch
CONF

# --- anyway-route-desktop, for a user who installs it with sudo, headless.
id tester >/dev/null 2>&1 || useradd -m tester
home=$(getent passwd tester | cut -d: -f6)
out=$(SUDO_USER=tester pacman -Syu --noconfirm anyway-route-desktop 2>&1) || { echo "$out"; fail "pacman -Syu anyway-route-desktop failed"; }
echo "$out"
pacman -Qi anyway-route-desktop | grep -E '^(Version|Depends On|Provides|Conflicts With)'
pacman -Q pipewire >/dev/null 2>&1 && fail "the PipeWire daemon was installed"
pacman -Q libpipewire >/dev/null || fail "libpipewire is not installed"
getcap /usr/bin/anyway-route | grep -q 'cap_net_bind_service,cap_sys_nice=ep' || fail "no file capabilities: $(getcap /usr/bin/anyway-route)"
# From a copy, with no file capabilities (a container's bounding set may lack CAP_SYS_NICE).
cp /usr/bin/anyway-route /tmp/anyway-route-nocaps
[ "$(/tmp/anyway-route-nocaps --version)" = "anyway-route $version" ] || fail "the program says '$(/tmp/anyway-route-nocaps --version)'"
ldd /tmp/anyway-route-nocaps | grep -q 'libpipewire-0.3.so.0' || fail "the desktop program is not linked to libpipewire"
grep -q '^ExecStart=/usr/bin/anyway-route run' /usr/lib/systemd/user/anyway-route.service
grep -q '^ExecStart=/usr/bin/anyway-route run --state-dir /var/lib/anyway-route' /usr/lib/systemd/system/anyway-route.service
XDG_RUNTIME_DIR=$(mktemp -d) systemd-analyze verify --user /usr/lib/systemd/user/anyway-route.service
systemd-analyze verify /usr/lib/systemd/system/anyway-route.service
test -x /usr/lib/anyway-route/package-setup
test -f /usr/lib/anyway-route/package.anyway-route-desktop
test -s /usr/share/licenses/anyway-route-desktop/THIRD-PARTY-NOTICES.txt
# In the package's list (the container image's pacman.conf leaves usr/share/doc out: NoExtract).
pacman -Qlq anyway-route-desktop | grep -qx /usr/share/doc/anyway-route-desktop/README.Arch || fail "no README.Arch"
grep -qx 'ANYWAY_ROUTE_ARGS=--card null' "$home/.config/anyway-route/service.env" || fail "no --card null for tester"
echo "$out" | grep -q 'Sound card: --card null' || fail "the install did not say the card"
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

# --- Each replaces the other (pacman asks; --ask=4 answers yes to removing the conflict).
pacman -S --noconfirm --ask=4 anyway-route
pacman -Qq | grep -qx anyway-route-desktop && fail "anyway-route did not replace anyway-route-desktop"
getcap /usr/bin/anyway-route | grep -q 'cap_net_bind_service,cap_sys_nice=ep' || fail "no file capabilities on anyway-route"
cp /usr/bin/anyway-route /tmp/anyway-route-nocaps
[ "$(/tmp/anyway-route-nocaps --version)" = "anyway-route $version" ] || fail "anyway-route's program says '$(/tmp/anyway-route-nocaps --version)'"
if ldd /tmp/anyway-route-nocaps | grep -q libpipewire; then fail "the plain program is linked to libpipewire"; fi
pacman -S --noconfirm --ask=4 anyway-route-desktop
pacman -Qq | grep -qx anyway-route && fail "anyway-route-desktop did not replace anyway-route"
out=$(pacman -R --noconfirm anyway-route-desktop 2>&1)
echo "$out"
if echo "$out" | grep -q "place"; then fail "a removal on its own took itself for a swap"; fi
if [ -e /usr/bin/anyway-route ] || [ -e /usr/lib/anyway-route ]; then fail "files are still there after pacman -R"; fi

# --- A changed database is refused (its signature no longer matches).
db="$repo/$(uname -m)/anyway.db"
printf 'x' >>"$db"
if pacman -Sy --noconfirm >/tmp/sy.out 2>&1; then
  cat /tmp/sy.out; fail "a changed database was not refused"
fi
grep -qi 'signature\|invalid\|corrupted' /tmp/sy.out || { cat /tmp/sy.out; fail "the changed database failed for another reason"; }
echo "test-pacman.sh: a changed database is refused"
cp "$repo/$(uname -m)/anyway.db.tar.gz" "$db"
# pacman keeps the refused copy in its sync folder (and says so on each run until replaced).
rm -f /var/lib/pacman/sync/anyway.db /var/lib/pacman/sync/anyway.db.sig
pacman -Syy --noconfirm >/tmp/sy.out 2>&1 || { cat /tmp/sy.out; fail "the restored database is refused"; }
if grep -qi 'error' /tmp/sy.out; then cat /tmp/sy.out; fail "the restored database gave an error"; fi

# --- A package whose signature is not the key's is refused, even with the right sum.
pkg=$(ls "$repo/$(uname -m)"/anyway-route-[0-9]*.pkg.tar.zst)
cp "$(ls "$repo/$(uname -m)"/anyway-route-desktop-*.pkg.tar.zst.sig)" "$pkg.sig"
rm -f /var/cache/pacman/pkg/anyway-route-[0-9]*
if pacman -S --noconfirm anyway-route >/tmp/s.out 2>&1; then
  cat /tmp/s.out; fail "a package with a wrong signature was installed"
fi
cat /tmp/s.out
grep -qi 'anyway-route.*signature.*invalid\|signature.*anyway-route.*invalid' /tmp/s.out || fail "the package failed for another reason"
echo "test-pacman.sh: a package with a wrong signature is refused"
echo "test-pacman.sh: added, installed, checked, swapped, removed"
