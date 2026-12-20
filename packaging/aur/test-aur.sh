#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Run as root in a clean Arch Linux container (x86_64), with packaging/aur at AURDIR:
# checks .SRCINFO is what makepkg writes for the PKGBUILD, builds the package with makepkg
# (as a user: makepkg refuses root), checks it with namcap, installs it with pacman, checks
# the program, the capabilities and the units, removes it and checks it is gone.
# Usage: sh test-aur.sh AURDIR VERSION

set -eu
aur=$1 version=$2
fail() { echo "test-aur.sh: $*" >&2; exit 1; }
pacman -Syu --noconfirm --needed base-devel namcap >/dev/null
id builder >/dev/null 2>&1 || useradd -m builder
work=/tmp/aur-build
mkdir -p "$work"
cp "$aur/PKGBUILD" "$aur/.SRCINFO" "$aur/anyway-route.install" "$work/"
chown -R builder "$work"
cd "$work"
runuser -u builder -- makepkg --printsrcinfo >/tmp/srcinfo
diff -u .SRCINFO /tmp/srcinfo || fail ".SRCINFO is not what makepkg --printsrcinfo writes (run packaging/aur/bump.sh)"
# The package's dependencies, as root (makepkg -s would need sudo).
pacman -S --noconfirm --needed $(awk -F' = ' '$1 == "\tdepends" { print $2 }' .SRCINFO) >/dev/null
runuser -u builder -- makepkg -f --noconfirm
pkg=$(ls anyway-route-bin-*.pkg.tar.zst)
namcap PKGBUILD
namcap "$pkg"
pacman -U --noconfirm "$pkg"
getcap /usr/bin/anyway-route | grep -q 'cap_net_bind_service,cap_sys_nice=ep' || fail "no file capabilities"
# From a copy, with no file capabilities (a container's bounding set may lack CAP_SYS_NICE).
cp /usr/bin/anyway-route /tmp/anyway-route-nocaps
[ "$(/tmp/anyway-route-nocaps --version)" = "anyway-route $version" ] || fail "the program says '$(/tmp/anyway-route-nocaps --version)'"
grep -q '^ExecStart=/usr/bin/anyway-route run' /usr/lib/systemd/user/anyway-route.service
grep -q '^ExecStart=/usr/bin/anyway-route run --state-dir /var/lib/anyway-route' /usr/lib/systemd/system/anyway-route.service
XDG_RUNTIME_DIR=$(mktemp -d) systemd-analyze verify --user /usr/lib/systemd/user/anyway-route.service
systemd-analyze verify /usr/lib/systemd/system/anyway-route.service
test -s /usr/share/licenses/anyway-route-bin/THIRD-PARTY-NOTICES.txt
pacman -Qi anyway-route-bin | grep -E '^(Version|Depends On)'
pacman -R --noconfirm anyway-route-bin
[ ! -e /usr/bin/anyway-route ] || fail "/usr/bin/anyway-route is still there"
echo "test-aur.sh: .SRCINFO agrees, built, namcap, installed, checked, removed"
