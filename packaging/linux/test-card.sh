#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# Run as root in a clean Fedora, Debian 12 or Ubuntu 24.04 container: the anyway-route-desktop
# package (.rpm or .deb) on a desktop whose PipeWire runs. A user, tester, runs PipeWire and
# WirePlumber of their own (in /run/user/<uid>, as a login does; no D-Bus, no sound devices, as
# scripts/test-pipewire-card.sh); with an install of scripts/install.sh left in their home.
# `SUDO_USER=tester` installs the package, which must warn of that install and write
# --card virtual into tester's service.env; the program, run as tester with those arguments,
# must make the card's two nodes in tester's PipeWire. Then a --card already in service.env
# is kept by an install, and the package is removed.
# Usage: sh packaging/linux/test-card.sh PACKAGE_FILE VERSION

set -eu
pkg_file=$1 version=$2
fail() { echo "test-card.sh: $*" >&2; exit 1; }

if command -v dnf >/dev/null 2>&1; then
  dnf -y -q install --setopt=install_weak_deps=False pipewire wireplumber pipewire-utils \
    procps-ng util-linux libcap >/dev/null
  install_pkg() { dnf -y install "$pkg_file"; }
  remove_pkg() { dnf -y -q remove anyway-route-desktop >/dev/null; }
else
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends pipewire pipewire-bin wireplumber procps \
    passwd ca-certificates >/dev/null
  install_pkg() { apt-get install -y "$pkg_file"; }
  remove_pkg() { apt-get remove -y -qq anyway-route-desktop >/dev/null; }
fi

id tester >/dev/null 2>&1 || useradd -m tester
uid=$(id -u tester)
home=$(getent passwd tester | cut -d: -f6)
rt=/run/user/$uid
mkdir -p "$rt" && chown tester "$rt" && chmod 700 "$rt"
as_tester() { runuser -u tester -- env HOME="$home" XDG_RUNTIME_DIR="$rt" DBUS_SESSION_BUS_ADDRESS="unix:path=$rt/no-bus" "$@"; }

# WirePlumber with no devices, no D-Bus (0.5's settings; 0.4 does not read them).
as_tester mkdir -p "$home/.config/wireplumber/wireplumber.conf.d"
as_tester sh -c "cat >'$home/.config/wireplumber/wireplumber.conf.d/90-test.conf'" <<'EOF'
wireplumber.profiles = {
  main = {
    monitor.alsa = disabled
    monitor.alsa-midi = disabled
    monitor.bluez = disabled
    monitor.bluez-midi = disabled
    monitor.libcamera = disabled
    monitor.v4l2 = disabled
    support.reserve-device = disabled
    support.portal-permissionstore = disabled
    support.logind = disabled
    support.dbus = disabled
  }
}
EOF
log=$(mktemp -d)
chmod 1777 "$log"
as_tester pipewire >"$log/pipewire.log" 2>&1 &
pw=$!
as_tester sh -c 'sleep 1; exec wireplumber' >"$log/wireplumber.log" 2>&1 &
wp=$!
engine=""
finish() {
  [ -n "$engine" ] && kill "$engine" 2>/dev/null || true
  kill "$wp" "$pw" 2>/dev/null || true
  pkill -u tester 2>/dev/null || true
}
trap finish EXIT
i=0
until [ -S "$rt/pipewire-0" ]; do
  i=$((i + 1)); [ "$i" -lt 50 ] || { cat "$log/pipewire.log"; fail "PipeWire did not start"; }
  sleep 0.1
done
sleep 2
kill -0 "$wp" 2>/dev/null || { cat "$log/wireplumber.log"; echo "test-card.sh: WirePlumber did not keep running (the card does not need it)"; }

# An install of scripts/install.sh left behind: its program and its user unit.
as_tester mkdir -p "$home/.local/bin" "$home/.config/systemd/user"
as_tester sh -c "printf '#!/bin/sh\n' >'$home/.local/bin/anyway-route'; : >'$home/.config/systemd/user/anyway-route.service'"

out=$(SUDO_USER=tester install_pkg 2>&1) || { echo "$out"; fail "the install failed"; }
echo "$out"
echo "$out" | grep -q 'WARNING: tester still has Anyway Route installed by the install line' || fail "no warning of the install line's install"
echo "$out" | grep -q "$home/.local/bin/anyway-route" || fail "the warning does not name the program"
echo "$out" | grep -q 'Sound card: --card virtual' || fail "the install did not say --card virtual"
env_file=$home/.config/anyway-route/service.env
grep -qx 'ANYWAY_ROUTE_ARGS=--card virtual' "$env_file" || fail "service.env: $(cat "$env_file" 2>&1)"
[ "$(stat -c %U "$env_file")" = tester ] || fail "service.env is not tester's"
as_tester rm -f "$home/.local/bin/anyway-route" "$home/.config/systemd/user/anyway-route.service"

bin=/usr/bin/anyway-route
cp "$bin" /tmp/anyway-route-nocaps && chmod 755 /tmp/anyway-route-nocaps
[ "$(/tmp/anyway-route-nocaps --version)" = "anyway-route $version" ] || fail "the program says '$(/tmp/anyway-route-nocaps --version)'"
ldd /tmp/anyway-route-nocaps | grep -q 'libpipewire-0.3.so.0' || fail "the program is not linked to libpipewire"

# The engine as tester, with service.env's arguments (as the user unit runs it), on loopback.
args=$(sed -n 's/^ANYWAY_ROUTE_ARGS=//p' "$env_file")
state=$(as_tester mktemp -d)
# shellcheck disable=SC2086
# Its own pid in a file: `as_tester ... &` is a subshell, which a signal would not reach it through.
as_tester sh -c 'echo $$ >"$0"; exec "$@"' "$log/engine.pid" \
  /tmp/anyway-route-nocaps run $args --interface 127.0.0.1 --state-dir "$state" --no-announce >"$log/engine.log" 2>&1 &
shell=$!
i=0
until [ -s "$log/engine.pid" ]; do i=$((i + 1)); [ "$i" -lt 50 ] || fail "the engine did not start"; sleep 0.1; done
engine=$(cat "$log/engine.pid")
i=0
while :; do
  nodes=$(as_tester pw-cli ls Node 2>/dev/null || true)
  echo "$nodes" | grep -q '"anyway_route.outputs"' && echo "$nodes" | grep -q '"anyway_route.inputs"' && break
  i=$((i + 1))
  if [ "$i" -ge 30 ] || ! kill -0 "$engine" 2>/dev/null; then
    cat "$log/engine.log"; echo "$nodes"; fail "the card's nodes did not appear in tester's PipeWire"
  fi
  sleep 1
done
echo "$nodes" | grep -E 'node.name|node.description|media.class' | grep -i -A0 'anyway' || true
[ "$(echo "$nodes" | grep -c 'node.description = "Anyway Route (')" -ge 2 ] || fail "the nodes are not described 'Anyway Route (...)...'"
kill -INT "$engine"
wait "$shell" || { cat "$log/engine.log"; fail "the engine did not end cleanly on SIGINT"; }
engine=""
grep -q 'virtual' "$log/engine.log" || { cat "$log/engine.log"; fail "the engine did not say the virtual card"; }

# A --card already chosen is kept by an install.
remove_pkg
as_tester sh -c "echo 'ANYWAY_ROUTE_ARGS=--card device --no-speakers' >'$env_file'"
out=$(SUDO_USER=tester install_pkg 2>&1) || { echo "$out"; fail "the second install failed"; }
grep -qx 'ANYWAY_ROUTE_ARGS=--card device --no-speakers' "$env_file" || fail "service.env changed: $(cat "$env_file")"
echo "$out" | grep -q 'Sound card: --card device (kept from' || { echo "$out"; fail "the install did not say the card was kept"; }
remove_pkg
[ ! -e "$bin" ] || fail "$bin is still there after the removal"
echo "test-card.sh: the card chosen and made in tester's PipeWire; a chosen card kept; removed"
