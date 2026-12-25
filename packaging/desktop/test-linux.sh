#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore

# The Anyway app's Linux package (docs/packaging/desktop-linux.md) in a container with systemd,
# on a podman machine: a clean install without the engine; remove, and nothing is left; a normal
# install, which brings the engine (not on Arch: pacman has no weak dependencies); an update
# from OLD to NEW through a repository; removing the app; removing the engine. Through all of it
# the engine, which the release before made, runs as a user's service and is never touched:
# the same process, the same files, the same routes (the user's folder), and the app likewise
# when the engine goes.
# Usage: sh packaging/desktop/test-linux.sh IMAGE ARCH OLD NEW ENGINE OLDVER NEWVER
#   IMAGE: debian:12, ubuntu:24.04, fedora:latest, archlinux:latest and so on. ARCH: amd64 or
#   arm64 (the container's; arm64 on an x86-64 machine is run by qemu-user-static, slowly).
#   OLD, NEW: two packages of the app (anyway) for the image. ENGINE: the release's
#   anyway-route-desktop package for it. OLDVER, NEWVER: the app's versions, as they are said
#   (0.1.0-beta.6).
# QUICK=1 stops after the app alone has been installed, run and removed (no engine in it).
# TMPDIR must have room: the work folder is shared with the container (not a small /tmp).
# Needs the machine's network (the distribution's repositories bring GTK and WebKitGTK).

set -eu
image=$1 arch=$2 old=$(realpath "$3") new=$(realpath "$4") engine=$(realpath "$5") oldver=$6 newver=$7
work=$(mktemp -d)
name=anyway-app-test-$$
trap 'podman rm -f "$name" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT
fail() { echo "test-linux.sh: $image $arch: $*" >&2; exit 1; }
say() { echo "test-linux.sh: $image $arch: $*"; }
in_it() { podman exec "$name" sh -c "$1"; }
as_tester() { podman exec -u tester -e XDG_RUNTIME_DIR=/run/user/1000 "$name" sh -c "$1"; }
has() { case "$1" in *"$2"*) ;; *) echo "$1"; fail "not said: $2" ;; esac; }

case "$image" in
  *ubuntu* | *debian*) family=deb ;;
  *fedora* | *almalinux* | *rocky*) family=rpm ;;
  *arch*) family=pacman ;;
  *) fail "no preparation for this image" ;;
esac
ext=${new##*.}
[ "$family" = pacman ] && ext=pkg.tar.zst
mkdir "$work/repo"
cp "$old" "$work/repo/anyway-old.$ext"
cp "$engine" "$work/repo/engine.$ext"
cp "$(dirname "$0")/../debian/apt-never-autoremove.conf" "$work/never.conf"
cp "$new" "$work/new.$ext"
chmod -R a+rX "$work"

case "$family" in
  deb)
    prepare='export DEBIAN_FRONTEND=noninteractive; apt-get -qq update; apt-get -qq install -y systemd systemd-sysv dbus dbus-user-session libpam-systemd sudo libcap2-bin apt-utils xvfb xauth x11-utils iproute2 binutils desktop-file-utils appstream >/dev/null'
    mkrepo='cd /repo && apt-ftparchive packages . >Packages && echo "deb [trusted=yes] file:/repo ./" >/etc/apt/sources.list.d/test.list && apt-get -qq update'
    refresh='cd /repo && apt-ftparchive packages . >Packages && apt-get -qq update'
    inst='DEBIAN_FRONTEND=noninteractive apt-get install -y'
    inst_norec='DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends'
    upgrade='DEBIAN_FRONTEND=noninteractive apt-get install -y --only-upgrade anyway'
    rm_app='DEBIAN_FRONTEND=noninteractive apt-get remove -y anyway'
    rm_app_deps='DEBIAN_FRONTEND=noninteractive apt-get remove -y --autoremove --purge anyway'
    rm_engine='DEBIAN_FRONTEND=noninteractive apt-get remove -y anyway-route-desktop'
    have() { in_it "dpkg-query -W -f '\${Status}' $1 2>/dev/null | grep -q 'install ok installed'"; }
    ver() { in_it "dpkg-query -W -f '\${Version}' $1"; }
    verify() { in_it "dpkg -V $1"; }
    files() { in_it "dpkg -L $1 | while read -r f; do [ -f \"\$f\" ] && echo \"\$f\"; done | sort"; }
    ;;
  rpm)
    prepare='dnf -y -q install systemd dbus-daemon sudo libcap util-linux procps-ng createrepo_c xorg-x11-server-Xvfb xauth xwininfo iproute binutils desktop-file-utils appstream rpm >/dev/null'
    mkrepo='createrepo_c -q /repo && printf "[test]\nname=test\nbaseurl=file:///repo\nenabled=1\ngpgcheck=0\n" >/etc/yum.repos.d/test.repo'
    refresh='createrepo_c -q --update /repo && dnf -q clean metadata'
    inst='dnf -y install'
    inst_norec='dnf -y --setopt=install_weak_deps=False install'
    upgrade='dnf -y upgrade anyway'
    rm_app='dnf -y --setopt=clean_requirements_on_remove=False remove anyway'
    rm_app_deps='dnf -y --setopt=clean_requirements_on_remove=True remove anyway'
    rm_engine='dnf -y --setopt=clean_requirements_on_remove=False remove anyway-route-desktop'
    have() { in_it "rpm -q $1 >/dev/null 2>&1"; }
    ver() { in_it "rpm -q --qf '%{VERSION}-%{RELEASE}' $1"; }
    verify() { in_it "rpm -V $1"; }
    files() { in_it "rpm -ql $1 | while read -r f; do [ -f \"\$f\" ] && echo \"\$f\"; done | sort"; }
    ;;
  pacman)
    prepare='pacman -Syu --noconfirm --needed systemd sudo libcap xorg-server-xvfb xorg-xauth xorg-xwininfo iproute2 dbus binutils desktop-file-utils appstream >/dev/null'
    mkrepo='cd /repo && repo-add -q anytest.db.tar.gz *.pkg.tar.zst && printf "\n[anytest]\nSigLevel = Never\nServer = file:///repo\n" >>/etc/pacman.conf && pacman -Sy >/dev/null'
    # A new database each time (repo-add cannot extract an old one on a bind mount), without the old app package.
    refresh='cd /repo && rm -f anytest.* anyway-old.pkg.tar.zst && repo-add -q anytest.db.tar.gz *.pkg.tar.zst && pacman -Sy >/dev/null'
    inst='pacman -S --noconfirm --needed'
    inst_norec='pacman -S --noconfirm --needed'
    upgrade='pacman -U --noconfirm /work/new.pkg.tar.zst'
    rm_app='pacman -R --noconfirm anyway'
    rm_app_deps='pacman -Rs --noconfirm anyway'
    rm_engine='pacman -R --noconfirm anyway-route-desktop'
    have() { in_it "pacman -Q $1 >/dev/null 2>&1"; }
    ver() { in_it "pacman -Q $1 | cut -d' ' -f2"; }
    verify() { in_it "pacman -Qk $1"; }
    files() { in_it "pacman -Ql $1 | cut -d' ' -f2 | while read -r f; do [ -f \"\$f\" ] && echo \"\$f\"; done | sort"; }
    ;;
esac

# --- A container with systemd, a user, and a repository of the packages.
podman run -d --name "$name" --arch "$arch" --systemd=always --privileged -v "$work:/work:Z" -v "$work/repo:/repo:Z" "$image" \
  sh -c "{ $prepare; userdel ubuntu 2>/dev/null; useradd -m -u 1000 tester; touch /work/prepared; } >/work/prepare.txt 2>&1; exec /sbin/init" >/dev/null
i=0
until [ -e "$work/prepared" ] && in_it 'systemctl is-system-running 2>/dev/null | grep -q "running\|degraded"'; do
  i=$((i + 1)); [ "$i" -lt 900 ] || { tail -5 "$work/prepare.txt"; fail "systemd did not come up"; }
  sleep 1
done
in_it "$mkrepo" >"$work/mkrepo.txt" 2>&1 || { cat "$work/mkrepo.txt"; fail "the repository"; }
# The engine runs on loopback: no interface of the container is the point of this test.
in_it 'h=$(getent passwd tester | cut -d: -f6); d=$h/.config/anyway-route; mkdir -p "$d"; echo "ANYWAY_ROUTE_ARGS=--interface 127.0.0.1" >"$d/service.env"; chown -R tester: "$h/.config"'

# What a list of files and folders looks like: the package managers' own state, caches and
# the logs are left out; they change with every command.
snapshot() {
  in_it "find / -xdev \\( -path /proc -o -path /sys -o -path /work -o -path /repo -o -path /tmp -o -path /run -o -path /var/log -o -path /var/cache -o -path /var/lib/dpkg -o -path /var/lib/apt -o -path /var/lib/rpm -o -path /usr/lib/sysimage -o -path /var/lib/dnf -o -path /var/lib/pacman -o -path /var/lib/systemd -o -path /var/tmp -o -path /root -o -path /etc/apt/sources.list.d/test.list \\) -prune -o -print | sort" >"$1"
}
# The app in a window on a virtual display and a session bus of its own, as the user, for 15
# seconds; what it says is the window's names and the connections to the engine's page (8080).
cat >"$work/sess.sh" <<'EOS'
export LANG=C.UTF-8 LC_ALL=C.UTF-8
anyway-desktop >/tmp/app.out 2>&1 &
p=$!
# The connection to the page is looked for every half second (the web view may close it at once).
i=0; seen=""
while [ $i -lt 30 ]; do
  sleep 0.5; i=$((i + 1))
  c=$(ss -tnp 2>/dev/null | grep ESTAB | grep ':8080 ' || true)
  [ -n "$c" ] && seen=$c
done
if kill -0 $p 2>/dev/null; then echo "ALIVE"; else echo "DEAD"; fi
xwininfo -root -tree | grep '"' | sed 's/^ *//'
[ -n "$seen" ] && echo "$seen"
kill $p 2>/dev/null
wait $p 2>/dev/null
echo "-- app said:"; cat /tmp/app.out
EOS
app_session() {
  out=$(podman exec -u tester "$name" sh -c 'dbus-run-session -- xvfb-run -a -s "-screen 0 1280x800x24" sh /work/sess.sh' 2>&1) || { echo "$out"; fail "$1: the app's session"; }
  case "$out" in *ALIVE*) ;; *) echo "$out"; fail "$1: the app did not stay up" ;; esac
  case "$out" in *'"Anyway-desktop"'*) ;; *) echo "$out"; fail "$1: the app has no window" ;; esac
  session_out=$out
}
# With an engine on this computer (on 127.0.0.1): the app finds it, names it in the title ("NAME - Anyway"
# with an en dash, the real app) and its web view loads the engine's page from port 8080.
engine_seen() {
  app_session "$1"
  case "$session_out" in *':8080'*) ;; *) echo "$session_out"; fail "$1: no connection to the engine's page on port 8080" ;; esac
  if [ -n "${REAL:-}" ]; then
    case "$session_out" in *"– Anyway"*) ;; *) echo "$session_out"; fail "$1: the window does not name an engine" ;; esac
  fi
}

# --- 1. The app alone, from the repository, with no engine.
snapshot "$work/s0"
in_it "$inst_norec anyway" >"$work/i1.txt" 2>&1 || { tail -20 "$work/i1.txt"; fail "install of the app alone"; }
have anyway || fail "anyway is not installed"
if have anyway-route-desktop || have anyway-route; then fail "the app alone brought an engine"; fi
[ "$(in_it '/usr/bin/anyway-desktop --version 2>&1')" = "anyway-desktop $oldver" ] || fail "the program says '$(in_it '/usr/bin/anyway-desktop --version 2>&1')'"
app_session "the app alone"
echo "$session_out" | sed 's/^/  /' | head -n 8
in_it 'desktop-file-validate /usr/share/applications/audio.anyway.desktop.desktop'
in_it 'appstreamcli validate --no-net /usr/share/metainfo/audio.anyway.desktop.metainfo.xml' >/dev/null
for f in /usr/share/applications/audio.anyway.desktop.desktop /usr/share/metainfo/audio.anyway.desktop.metainfo.xml \
  /usr/share/icons/hicolor/scalable/apps/audio.anyway.desktop.svg /usr/share/icons/hicolor/128x128/apps/audio.anyway.desktop.png; do
  in_it "test -s $f" || fail "$f is not there"
done
# Nothing of the engine's is touched or made: no unit, no capabilities, no marker.
if in_it 'ls /usr/lib/anyway-route /usr/lib/systemd/user/anyway-route.service /usr/bin/anyway-route' >/dev/null 2>&1; then fail "the app's install made engine files"; fi
in_it 'test -z "$(getcap /usr/bin/anyway-desktop)"' || fail "the app has file capabilities"
verify anyway >"$work/verify.txt" 2>&1 || { cat "$work/verify.txt"; fail "the package does not verify"; }
say "the app alone: installed, runs (window), verifies; no engine came"

# --- 2. Removed with what only it needed: nothing of ours is left.
in_it "$rm_app_deps" >"$work/r1.txt" 2>&1 || { tail -20 "$work/r1.txt"; fail "remove"; }
snapshot "$work/s1"
if have anyway; then fail "anyway is still installed"; fi
left=$(diff "$work/s0" "$work/s1" | grep '^[<>]' || true)
# What the app made in the user's own folders by running (settings, the web view's storage) is the
# user's, and stays; a package never reaches into a home folder.
kept=$(printf '%s\n' "$left" | grep ' /home/' | grep -i 'anyway' || true)
if [ -n "$kept" ]; then say "kept, the user's own: $(printf '%s\n' "$kept" | grep -c .) entries under $(printf '%s\n' "$kept" | sed 's|^> ||' | cut -d/ -f1-5 | sort -u | tr '\n' ' ')"; fi
left=$(printf '%s\n' "$left" | grep -v ' /home/' || true)
if [ -n "$left" ]; then
  mine=$(printf '%s\n' "$left" | grep -i 'anyway\|webkit\|appindicator' || true)
  echo "$left" | head -20
  [ -z "$mine" ] || fail "left behind: $mine"
  say "the removal changed other files too (the list above: caches of other packages); none is the app's"
fi
say "removed: no file of the app is left"
if [ -n "${QUICK:-}" ]; then say "passed the app alone (QUICK: no engine, update or independence checks) ($(in_it '. /etc/os-release; echo $PRETTY_NAME'))"; exit 0; fi

# --- 2b. An engine alone, with the app in the repository: updating brings no app unasked.
in_it "SUDO_USER=tester $inst anyway-route-desktop" >"$work/i0.txt" 2>&1 || { tail -20 "$work/i0.txt"; fail "the engine alone"; }
case "$family" in
  deb) in_it 'DEBIAN_FRONTEND=noninteractive apt-get -y upgrade && DEBIAN_FRONTEND=noninteractive apt-get -y dist-upgrade' >"$work/up0.txt" 2>&1 ;;
  rpm) in_it 'dnf -y upgrade' >"$work/up0.txt" 2>&1 ;;
  pacman) in_it 'pacman -S --noconfirm --needed anyway-route-desktop' >"$work/up0.txt" 2>&1 ;;
esac || { tail -20 "$work/up0.txt"; fail "the update with only the engine installed"; }
if have anyway; then fail "an update of the engine alone brought the app"; fi
say "the engine alone, updated with the app in the repository: no app came"
in_it "$rm_engine" >"$work/r0.txt" 2>&1 || { tail -20 "$work/r0.txt"; fail "remove of the engine"; }

# --- 3. A normal install: the engine comes with it (not on Arch, where pacman has no weak dependencies).
in_it "SUDO_USER=tester $inst anyway" >"$work/i2.txt" 2>&1 || { tail -20 "$work/i2.txt"; fail "normal install"; }
if [ "$family" = pacman ]; then
  have anyway-route-desktop && fail "pacman brought an engine by itself"
  in_it "SUDO_USER=tester $inst anyway-route-desktop" >"$work/i3.txt" 2>&1 || { tail -20 "$work/i3.txt"; fail "the engine"; }
  say "Arch: the app alone does not bring the engine (optdepends); installed on request"
else
  have anyway-route-desktop || fail "a normal install did not bring the engine (anyway-route-desktop)"
  say "a normal install brought the engine"
fi
wait_up() {
  i=0
  until [ "$(as_tester 'systemctl --user is-active anyway-route' || true)" = active ]; do
    i=$((i + 1)); [ "$i" -lt 60 ] || { in_it 'journalctl -b --no-pager | tail -20'; fail "the engine did not come up"; }
    sleep 1
  done
}
wait_up
in_it 'echo "a route of the user" >/home/tester/.config/anyway-route/marker; chown tester: /home/tester/.config/anyway-route/marker'
sleep 5
pid=$(as_tester 'systemctl --user show -p MainPID --value anyway-route')
[ -n "$pid" ] && [ "$pid" != 0 ] || fail "no engine process"
# The engine's files, and the user's own in the folder the engine keeps its routes in: a marker of
# ours stands for them (the engine's own writes there, while it runs, are not the test's business).
engine_sums() { in_it "for f in /usr/bin/anyway-route /usr/lib/systemd/user/anyway-route.service /usr/lib/systemd/system/anyway-route.service /usr/lib/anyway-route/package-setup /home/tester/.config/anyway-route/service.env /home/tester/.config/anyway-route/marker; do sha256sum \$f; done; ls /home/tester/.config/anyway-route"; }
sums=$(engine_sums)
engine_seen "the app with the engine"
say "the app started with the engine running: a window, and the engine's page loaded from port 8080${REAL:+, the engine named in the title}"
same_engine() {
  [ "$(as_tester 'systemctl --user show -p MainPID --value anyway-route')" = "$pid" ] || fail "$1: the engine's process changed"
  [ "$(as_tester 'systemctl --user is-active anyway-route')" = active ] || fail "$1: the engine does not run"
  now=$(engine_sums)
  [ "$now" = "$sums" ] || { printf '%s\n' "$sums" >"$work/sums-before"; printf '%s\n' "$now" >"$work/sums-now"; diff "$work/sums-before" "$work/sums-now" || true; fail "$1: the engine's files or the user's folder changed"; }
}

# --- 4. Update the app from OLD to NEW, through the repository.
cp "$work/new.$ext" "$work/repo/anyway-new.$ext"
chmod a+r "$work/repo/anyway-new.$ext"
in_it "$refresh" >"$work/refresh.txt" 2>&1 || { cat "$work/refresh.txt"; fail "the repository after adding the new package"; }
pkgver_before=$(ver anyway)
in_it "$upgrade" >"$work/u.txt" 2>&1 || { tail -20 "$work/u.txt"; fail "the update"; }
[ "$(ver anyway)" != "$pkgver_before" ] || fail "the package's version did not change in the update ($pkgver_before)"
# APP_BIN_VERSION: what the program says, when the updated package is the same program under another
# label (a real app built once, packed as two versions); the package's own version is checked below.
[ "$(in_it '/usr/bin/anyway-desktop --version 2>&1')" = "anyway-desktop ${APP_BIN_VERSION:-$newver}" ] || fail "after the update the program says '$(in_it '/usr/bin/anyway-desktop --version 2>&1')'"
engine_seen "after the update"
verify anyway >"$work/verify.txt" 2>&1 || { cat "$work/verify.txt"; fail "the updated package does not verify"; }
same_engine "after the update"
say "updated $oldver to $newver through the repository: the engine is the same process, with the same files and routes"

# --- 5. Remove the app: the engine goes on.
in_it "$rm_app" >"$work/r2.txt" 2>&1 || { tail -20 "$work/r2.txt"; fail "remove of the app"; }
have anyway && fail "anyway is still installed"
for f in /usr/bin/anyway-desktop /usr/share/applications/audio.anyway.desktop.desktop; do in_it "test ! -e $f" || fail "$f is left"; done
same_engine "after the app's removal"
say "the app removed: the engine runs on, same process, same files and routes"
# What an automatic clean-up would do to the engine, which the app had brought (said, not judged).
case "$family" in
  deb)
    would=$(in_it 'apt-get -s autoremove 2>/dev/null | grep "^Remv" | cut -d" " -f2 | tr "\n" " "')
    case "$would" in *anyway-route*) say "apt autoremove WOULD remove the engine without the engine package's apt.conf.d file (the libraries came with it: ${#would} characters of names)" ;; *) say "apt autoremove leaves the engine" ;; esac
    # What the engine package's /etc/apt/apt.conf.d/60anyway-route does, dropped in by hand here (the
    # engine of this test is the release before, which has no such file).
    in_it 'cp /work/never.conf /etc/apt/apt.conf.d/60anyway-route'
    would=$(in_it 'apt-get -s autoremove 2>/dev/null | grep "^Remv" | cut -d" " -f2 | tr "\n" " "')
    case "$would" in *anyway-route*) fail "with the file, apt autoremove still takes the engine" ;; esac
    say "with that file, apt autoremove leaves the engine"
    in_it 'rm /etc/apt/apt.conf.d/60anyway-route' ;;
  rpm) say "dnf autoremove would remove: $(in_it 'dnf -q autoremove --assumeno 2>&1 | grep -o "anyway-route[a-z-]*" | sort -u | tr "\n" " "')" ;;
esac

# --- 6. The other way: the app on, the engine removed.
in_it "SUDO_USER=tester $inst_norec anyway" >"$work/i4.txt" 2>&1 || { tail -20 "$work/i4.txt"; fail "the app again"; }
have anyway || fail "the app again"
app_sums=$(in_it 'sha256sum /usr/bin/anyway-desktop /usr/share/applications/audio.anyway.desktop.desktop')
in_it "$rm_engine" >"$work/r3.txt" 2>&1 || { tail -20 "$work/r3.txt"; fail "remove of the engine"; }
have anyway-route-desktop && fail "the engine is still installed"
have anyway || fail "removing the engine removed the app"
[ "$(in_it 'sha256sum /usr/bin/anyway-desktop /usr/share/applications/audio.anyway.desktop.desktop')" = "$app_sums" ] || fail "the app's files changed"
app_session "without the engine"
in_it 'test -s /home/tester/.config/anyway-route/service.env' || fail "the user's folder lost its file"
say "the engine removed: the app is as it was and runs; the user's routes folder is kept"
say "passed ($(in_it '. /etc/os-release; echo $PRETTY_NAME'))"
