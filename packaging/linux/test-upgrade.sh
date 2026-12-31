#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# That an update stops nothing: run on a machine with podman (a CI runner), it starts IMAGE
# with systemd in it, installs the release before (OLD), runs its engine as a user's service
# and as the system service, installs NEW over it, and checks that the engine is the same
# process, that the package says what to type, and that typing it runs the new one. Then, with
# the new engine: another version put in its place is told in its status; and a library it uses
# is replaced, as the distribution's own updates do, and needrestart is run as Ubuntu's apt runs
# it, which starts services again without asking: the engine has to be left alone, and it is
# checked too that it would not be without our file.
# Usage: sh packaging/linux/test-upgrade.sh IMAGE OLD NEW VERSION
#   IMAGE: ubuntu:24.04, ubuntu:26.04, debian:12, fedora:latest, archlinux:latest. OLD, NEW:
#   two packages of anyway-route for it. VERSION: NEW's.

set -eu
image=$1 old=$(realpath "$2") new=$(realpath "$3") version=$4
work=$(mktemp -d)
name=anyway-upgrade-$$
trap 'podman rm -f "$name" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT
cp "$old" "$work/old.${old##*.}"; cp "$new" "$work/new.${new##*.}"
ext=${new##*.}
case "$ext" in zst) ext=pkg.tar.zst; mv "$work/old.zst" "$work/old.$ext"; mv "$work/new.zst" "$work/new.$ext" ;; esac

fail() { echo "test-upgrade.sh: $image: $*" >&2; exit 1; }
in_it() { podman exec "$name" sh -c "$1"; }
as_tester() { podman exec -u tester -e XDG_RUNTIME_DIR=/run/user/1000 "$name" sh -c "$1"; }

# --- A container with systemd, needrestart where there is one, and a user.
case "$image" in
  *ubuntu* | *debian*)
    prepare='export DEBIAN_FRONTEND=noninteractive; apt-get -qq update; apt-get -qq install -y systemd systemd-sysv dbus dbus-user-session libpam-systemd needrestart sudo libcap2-bin >/dev/null'
    install='DEBIAN_FRONTEND=noninteractive apt-get install -y' ;;
  *fedora*)
    prepare='dnf -y -q install systemd dbus-daemon needrestart sudo libcap util-linux procps-ng >/dev/null'
    install='dnf -y install' ;;
  *arch*)
    prepare='pacman -Syu --noconfirm --needed systemd sudo libcap >/dev/null'
    install='pacman -U --noconfirm' ;;
  *) fail "no preparation for this image" ;;
esac
# --privileged: within the runner's own user, so that the system unit's sandbox can be set up.
podman run -d --name "$name" --systemd=always --privileged -v "$work:/work" "$image" \
  sh -c "{ $prepare; userdel ubuntu; useradd -m -u 1000 tester; touch /work/prepared; } >/work/prepare.txt 2>&1; exec /sbin/init" >/dev/null
i=0
# Ten minutes: a distribution's mirror can be slow.
until [ -e "$work/prepared" ] && in_it 'systemctl is-system-running 2>/dev/null | grep -q "running\|degraded"'; do
  i=$((i + 1)); [ "$i" -lt 600 ] || { tail -5 "$work/prepare.txt"; fail "systemd did not come up"; }
  sleep 1
done

# The engines run on loopback: what podman gives a container is no interface the engine takes by
# itself on every machine (a tap device on GitHub's), and this test is not about the network.
in_it 'h=$(getent passwd tester | cut -d: -f6); d=$h/.config/anyway-route; mkdir -p "$d"; echo "ANYWAY_ROUTE_ARGS=--interface 127.0.0.1" | tee "$d/service.env" >/etc/default/anyway-route; chown -R tester: "$h/.config"'

pid_user() { as_tester 'systemctl --user show -p MainPID --value anyway-route'; }
pid_system() { in_it 'systemctl show -p MainPID --value anyway-route'; }
# Up as systemd sees it: the engine said READY=1. A service by its pid function.
wait_up() {
  i=0
  while :; do
    case "$1" in
      user) state=$(as_tester 'systemctl --user is-active anyway-route' || true) ;;
      system) state=$(in_it 'systemctl is-active anyway-route' || true) ;;
    esac
    [ "$state" = active ] && return 0
    i=$((i + 1))
    [ "$i" -lt 60 ] || { in_it 'journalctl -b --no-pager | tail -20'; fail "the $1 service did not come up ($state)"; }
    sleep 1
  done
}
# The version an engine's status begins with (none before 0.1.0-beta.5).
runs() {
  case "$1" in
    user) as_tester 'systemctl --user show -p StatusText --value anyway-route' ;;
    system) in_it 'systemctl show -p StatusText --value anyway-route' ;;
  esac
}
has() { case "$1" in *"$2"*) ;; *) echo "$1"; fail "not said: $2" ;; esac; }

# --- The release before, for a user who installs it with sudo; then the new one over it.
in_it "SUDO_USER=tester $install /work/old.$ext" >"$work/first.txt" 2>&1 || { cat "$work/first.txt"; fail "the old package"; }
wait_up user
before=$(pid_user)
out=$(in_it "SUDO_USER=tester $install /work/new.$ext" 2>&1) || { echo "$out"; fail "the new package"; }
sleep 3
[ "$(pid_user)" = "$before" ] || { echo "$out"; fail "the update started the user's engine again"; }
has "$out" "Nothing was stopped"
has "$out" "as tester: systemctl --user restart anyway-route"
has "$(as_tester '/usr/bin/anyway-route status')" "still runs. To change over"
as_tester 'systemctl --user restart anyway-route'
wait_up user
[ "$(pid_user)" != "$before" ] || fail "still the old process after the restart"
has "$(runs user)" "$version, running on"
has "$(as_tester '/usr/bin/anyway-route status')" "Anyway Route $version runs"
echo "test-upgrade.sh: $image: an update left the user's engine running, and said how to change over"

# --- As the system service: the same package again, as an update of it.
as_tester 'systemctl --user disable --now anyway-route' 2>/dev/null
in_it 'systemctl enable --now anyway-route' 2>/dev/null
wait_up system
before=$(pid_system)
case "$image" in
  *ubuntu* | *debian*) again="$install --reinstall /work/new.$ext" ;;
  *fedora*) again="dnf -y reinstall /work/new.$ext" ;;
  *) again="$install /work/new.$ext" ;;
esac
out=$(in_it "$again" 2>&1) || { echo "$out"; fail "the new package once more"; }
sleep 3
[ "$(pid_system)" = "$before" ] || { echo "$out"; fail "the update started the system's engine again"; }
has "$out" "$version still runs. To change over (its sound stops for a few seconds), sudo systemctl restart anyway-route"

# --- Another version put in the program's place: the engine that runs says so.
in_it "sed 's/<anyway-route version $version>/<anyway-route version $(echo "$version" | tr '0-9' '9')>/' /usr/bin/anyway-route >/usr/bin/next && chmod 755 /usr/bin/next && cp -p /usr/bin/anyway-route /root/this && mv /usr/bin/next /usr/bin/anyway-route"
ready="Anyway Route $(echo "$version" | tr '0-9' '9') is ready"
# The RPM's program does not carry the version in its bytes (Fedora's own compiler leaves it out,
# 0.1.0-beta.5): the engine says that another is ready, without its number.
case "$image" in *fedora*) ready="another version is ready" ;; esac
i=0
until runs system | grep -q "$ready"; do
  i=$((i + 1)); [ "$i" -lt 30 ] || { runs system; fail "the engine did not see the new program"; }
  sleep 1
done
[ "$(pid_system)" = "$before" ] || fail "the engine did not go on"
in_it 'mv /root/this /usr/bin/anyway-route; setcap cap_net_bind_service,cap_sys_nice+ep /usr/bin/anyway-route'
echo "test-upgrade.sh: $image: the system's engine went on, and says that another version is ready"

# --- A library's update.
if in_it 'command -v needrestart >/dev/null'; then
  # As dpkg and rpm replace a file: another one takes its name.
  renew='f=$(readlink -f "$(ldd /usr/bin/anyway-route | sed -n "s/.*libc\.so\.6 => \([^ ]*\).*/\1/p")"); cp -p "$f" "$f.new" && mv -f "$f.new" "$f"'
  # On Ubuntu as its apt runs it; elsewhere it asks or only lists, unless told to start all again.
  case "$image" in
    *ubuntu*) look='DEBIAN_FRONTEND=noninteractive needrestart -m u </dev/null 2>&1' ;;
    *) look='needrestart -r a </dev/null 2>&1' ;;
  esac
  before=$(pid_system)
  out=$(in_it "$renew; $look")
  sleep 2
  [ "$(pid_system)" = "$before" ] || { echo "$out"; fail "needrestart started the engine again"; }
  has "$out" "systemctl restart anyway-route.service"
  echo "test-upgrade.sh: $image: a library's update left the engine running"
  in_it 'mv /etc/needrestart/conf.d/anyway-route.conf /root/'
  in_it "$look" >/dev/null
  sleep 2
  [ "$(pid_system)" != "$before" ] || fail "needrestart leaves the engine alone without our file: this test shows nothing"
  in_it 'mv /root/anyway-route.conf /etc/needrestart/conf.d/'
  echo "test-upgrade.sh: $image: without our file it is started again"
fi
echo "test-upgrade.sh: $image: passed"
