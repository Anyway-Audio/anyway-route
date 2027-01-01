#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# `anyway-route headless` on a system with systemd in it: in a container of IMAGE, with podman.
#   1. A person's engine with a patch becomes the box's: the system service, the same device ID
#      and patch, the log in memory; run again it starts nothing again; it is there after a
#      restart of the computer; --undo puts back what was there, file for file.
#   2. cloud-init runs packaging/linux/headless/user-data at a first start, from a package source
#      made here: the box has its name and its engine, and nobody logged in.
# Usage: sh packaging/linux/test-headless.sh IMAGE DEB
#   IMAGE: ubuntu:24.04 or ubuntu:26.04. DEB: the package anyway-route for it.

set -eu
image=$1 deb=$(realpath "$2")
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
name=anyway-headless-$$
trap 'podman rm -f "$name" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT
chmod 755 "$work"
cp "$deb" "$work/route.deb"

fail() { echo "test-headless.sh: $image: $*" >&2; exit 1; }
in_it() { podman exec "$name" sh -c "$1"; }
as_tester() { podman exec -u tester -e XDG_RUNTIME_DIR=/run/user/1000 "$name" sh -c "$1"; }
has() { case "$1" in *"$2"*) ;; *) echo "$1"; fail "not said: $2" ;; esac; }
# until_ok SECONDS WHAT COMMAND
until_ok() {
  i=0
  until in_it "$3" >/dev/null 2>&1; do
    i=$((i + 1))
    [ "$i" -lt "$1" ] || { in_it 'journalctl -b --no-pager | tail -40' || true; fail "$2"; }
    sleep 1
  done
}
# start PACKAGES COMMAND: a container with systemd, after COMMAND in it.
start() {
  podman rm -f "$name" >/dev/null 2>&1 || true
  podman run -d --name "$name" --systemd=always --privileged -v "$work:/work:z" "$image" \
    sh -c "{ [ -e /prepared ] || { export DEBIAN_FRONTEND=noninteractive; apt-get -qq update && apt-get -qq install -y systemd systemd-sysv dbus dbus-user-session libpam-systemd needrestart unattended-upgrades sudo curl libcap2-bin $1 >/dev/null && $2 && touch /prepared; }; } >/work/prepare.txt 2>&1; exec /sbin/init" >/dev/null
  i=0
  until in_it '[ -e /prepared ] && systemctl is-system-running 2>/dev/null | grep -q "running\|degraded"' 2>/dev/null; do
    i=$((i + 1)); [ "$i" -lt 600 ] || { tail -5 "$work/prepare.txt"; fail "systemd did not come up"; }
    sleep 1
  done
}
active() { echo "systemctl is-active --quiet $1"; }

# --- 1. A person's engine becomes the box's, and back.
start "" "{ userdel ubuntu; useradd -m -u 1000 tester; }"
in_it 'd=/home/tester/.config/anyway-route; mkdir -p $d; echo "ANYWAY_ROUTE_ARGS=--interface 127.0.0.1 --name \"Rack Pi\"" >$d/service.env; chown -R tester: /home/tester/.config'
in_it 'SUDO_USER=tester DEBIAN_FRONTEND=noninteractive apt-get install -y /work/route.deb' >"$work/install.txt" 2>&1 || { cat "$work/install.txt"; fail "the package"; }
until_ok 60 "the person's engine did not come up" 'runuser -u tester -- env XDG_RUNTIME_DIR=/run/user/1000 systemctl --user is-active --quiet anyway-route'
until_ok 30 "no patch" '[ -e /home/tester/.config/anyway-route/patch.toml ]'
id=$(in_it 'cat /home/tester/.config/anyway-route/device-id')
snapshot='{ find /etc /var/lib/anyway-route* /var/lib/private ! -type d -printf "%p %m %u %l\n"; find /etc -type f -exec sha256sum {} +; } 2>/dev/null | sort'
in_it "$snapshot" >"$work/before.txt"
out=$(in_it 'SUDO_USER=tester anyway-route headless') || { echo "$out"; fail "headless"; }
echo "$out"
has "$out" "off: the service of tester"
has "$out" "copied from /home/tester/.config/anyway-route"
has "$out" "http://127.0.0.1:8080/"
has "$out" "the engine goes on"
in_it "$(active anyway-route)" || fail "the service does not run"
as_tester 'systemctl --user is-active --quiet anyway-route' && fail "the person's service still runs"
[ "$(in_it 'cat /var/lib/anyway-route/device-id')" = "$id" ] || fail "another device ID"
in_it 'grep -q "Rack Pi" /var/lib/anyway-route/patch.toml' || fail "another patch"
in_it '[ "$(stat -c %u /var/lib/anyway-route/patch.toml)" != 0 ]' || fail "the patch is not the service's own"
in_it 'curl -fsS http://127.0.0.1:8080/ >/dev/null' || fail "no page"
in_it 'journalctl --header | grep -q /run/log/journal' || fail "the log is not in memory"
in_it 'apt-config dump | grep -q "APT::Periodic::Unattended-Upgrade \"1\""' || fail "apt does not read the setting"
in_it 'apt-config dump | grep -q "Automatic-Reboot \"false\""' || fail "apt does not read the setting"
pid=$(in_it 'systemctl show -p MainPID --value anyway-route')
in_it 'SUDO_USER=tester anyway-route headless' >/dev/null || fail "headless, again"
[ "$(in_it 'systemctl show -p MainPID --value anyway-route')" = "$pid" ] || fail "the second run started the engine again"
echo "test-headless.sh: $image: the person's engine is the box's; a second run left it running"

podman restart "$name" >/dev/null
until_ok 90 "the engine is not there after a restart" "$(active anyway-route)"
[ "$(in_it 'cat /var/lib/anyway-route/device-id')" = "$id" ] || fail "another device ID after a restart"
echo "test-headless.sh: $image: it is there after a restart of the computer"

out=$(in_it 'anyway-route headless --undo') || { echo "$out"; fail "undo"; }
echo "$out"
in_it "$(active anyway-route)" && fail "the service still runs"
in_it '[ -e /var/lib/anyway-route.headless/state/patch.toml ]' || fail "the box's patch is gone"
in_it 'rm -r /var/lib/anyway-route.headless'
in_it "$snapshot" >"$work/after.txt"
# A start of the computer makes some files of its own (/etc/.updated, the machine's locale).
grep -v '/etc/\.updated\|/etc/\.pwd\.lock\|/etc/hostname\|/etc/hosts\|/etc/resolv\|/etc/mtab\|/run/' "$work/before.txt" >"$work/b.txt"
grep -v '/etc/\.updated\|/etc/\.pwd\.lock\|/etc/hostname\|/etc/hosts\|/etc/resolv\|/etc/mtab\|/run/' "$work/after.txt" >"$work/a.txt"
diff "$work/b.txt" "$work/a.txt" || fail "undo did not put everything back"
until_ok 60 "the person's engine is not back" 'runuser -u tester -- env XDG_RUNTIME_DIR=/run/user/1000 systemctl --user is-active --quiet anyway-route'
[ "$(in_it 'cat /home/tester/.config/anyway-route/device-id')" = "$id" ] || fail "another device ID after undo"
echo "test-headless.sh: $image: undo put back every file, and the person's engine"

# --- 2. The file for the card, by cloud-init. The package source: this package alone, signed by a
# key made here, as a folder; no page of the internet is ours in this test.
mkdir -p "$work/apt" "$work/seed"
podman exec "$name" sh -c 'DEBIAN_FRONTEND=noninteractive apt-get -qq install -y apt-utils gpg >/dev/null 2>&1
  set -e; cd /work/apt; mkdir -p dists/stable/main/binary-amd64 dists/stable/main/binary-arm64 pool; cp ../route.deb pool/anyway-route_0_amd64.deb
  for a in amd64 arm64; do apt-ftparchive -a $a packages pool >dists/stable/main/binary-$a/Packages; done; grep -q "^Package: anyway-route$" dists/stable/main/binary-amd64/Packages
  apt-ftparchive -o APT::FTPArchive::Release::Suite=stable -o APT::FTPArchive::Release::Components=main -o APT::FTPArchive::Release::Architectures="amd64 arm64" release dists/stable >/tmp/Release
  mv /tmp/Release dists/stable/Release
  export GNUPGHOME=$(mktemp -d); gpg -q --batch --passphrase "" --quick-generate-key test ed25519 sign never
  gpg -q --batch --clearsign -o dists/stable/InRelease dists/stable/Release; gpg --export >anyway-archive-keyring.gpg' >/dev/null || fail "the package source"
sed 's|^\( *source=\).*|\1file:///work/apt|' "$here/headless/user-data" >"$work/seed/user-data"
grep -q 'source=file:///work/apt' "$work/seed/user-data" || fail "the file's source was not found"
echo "instance-id: test-1" >"$work/seed/meta-data"
# podman lays its own files over the computer's name and hosts, which then cannot be changed.
start "cloud-init" "{ umount /etc/hostname /etc/hosts; mkdir -p /var/lib/cloud/seed/nocloud; cp /work/seed/* /var/lib/cloud/seed/nocloud/; echo 'datasource_list: [ NoCloud ]' >/etc/cloud/cloud.cfg.d/99-test.cfg; echo 'network: {config: disabled}' >>/etc/cloud/cloud.cfg.d/99-test.cfg; mkdir -p /etc/default; echo 'ANYWAY_ROUTE_ARGS=--interface 127.0.0.1' >/etc/default/anyway-route; }"
until_ok 300 "the box did not set itself up" "$(active anyway-route)"
until_ok 60 "its first start did not end" '! systemctl is-enabled --quiet anyway-first-start.service'
mac=$(in_it 'for n in /sys/class/net/*; do [ "$(cat $n/type)" = 1 ] && cat $n/address && break; done' | tr -d : | tail -c 5 | head -c 4)
[ "$(in_it hostname)" = "anyway-$mac" ] || fail "its name is $(in_it hostname), not anyway-$mac"
in_it "grep -q 'anyway-$mac' /var/lib/anyway-route/patch.toml" || in_it "curl -fsS http://127.0.0.1:8080/ >/dev/null" || fail "no page"
in_it 'journalctl -u anyway-first-start --no-pager -o cat' | grep -A12 '^Service'
echo "test-headless.sh: $image: cloud-init made the box anyway-$mac; nobody logged in"
echo "test-headless.sh: $image: passed"
