# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# The RPM package of Anyway Route (docs/packaging/rpm.md), for Fedora, and RHEL 9 and its
# rebuilds (AlmaLinux, Rocky Linux), x86_64 and aarch64. Built from source: the release
# workflow (job "rpm") and the Fedora COPR (packaging/rpm/COPR.md) build the source package
# that packaging/rpm/make-srpm.sh makes, which defines upstream_version (the release, as
# 0.1.0-alpha.3; RPM's Version is 0.1.0~alpha.3, which sorts before 0.1.0).
#
# The plain program, as the Debian package (packaging/debian/): no virtual sound card (feature
# `pipewire`), so no libpipewire; the engine uses the sound device by default (--card device).
# On a desktop the Anyway Route sound card comes only from scripts/install.sh, which installs
# the `-pipewire` archive (docs/packaging/rpm.md).
#
# The build downloads the crates (cargo, --locked): COPR needs the project's "Enable internet
# access during builds" (COPR.md).

%{!?upstream_version:%{error:upstream_version is not defined: build the source package with packaging/rpm/make-srpm.sh}}
%global rpm_version %(echo '%{upstream_version}' | tr - '~')
# A Rust program: no debuginfo subpackage.
%global debug_package %{nil}
%global rust_target %{_arch}-unknown-linux-gnu
%if 0%{?rhel} && 0%{?rhel} < 10
%global python python3.11
%else
%global python python3
%endif

Name:           anyway-route
Version:        %{rpm_version}
Release:        1%{?dist}
Summary:        AES67 audio engine with a web routing page
# The program's own code. The crates built into it are under their own licences (MIT,
# Apache-2.0 and others), each with its text in THIRD-PARTY-NOTICES.txt.
License:        AGPL-3.0-or-later
URL:            https://github.com/Anyway-Audio/anyway-route
Source0:        anyway-route-%{upstream_version}.tar.gz
ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo >= 1.88
BuildRequires:  rust >= 1.88
BuildRequires:  gcc
BuildRequires:  pkgconfig(alsa)
BuildRequires:  %{python}
BuildRequires:  systemd-rpm-macros
# The scriptlets: runuser, getent, loginctl and systemctl where systemd runs.
Requires(post): coreutils
Requires(post): util-linux
Requires(preun): util-linux

%description
Anyway Route sends and receives AES67 audio (Dante devices in AES67 mode among
them), follows PTP time, is controlled over AES70, and serves a routing page on
port 8080 to the local network: a grid of every channel sent and every output
that can play it.

Installed with sudo, it runs as a service of that user (systemd --user), from
boot, playing through the sound device. This package has no virtual sound card.

%prep
%autosetup -n anyway-route-%{upstream_version}

%build
export CARGO_HOME="$PWD/.cargo-home"
# Not the distribution's RUSTFLAGS: the program is built as the release archives are.
unset RUSTFLAGS
cargo build --release --locked -p anyway-route-cli --target %{rust_target}
out=$(target/%{rust_target}/release/anyway-route --version)
[ "$out" = "anyway-route %{upstream_version}" ] || { echo "anyway-route --version said '$out'" >&2; exit 1; }
%{python} -I scripts/third-party-notices.py --target %{rust_target} -o THIRD-PARTY-NOTICES.txt

%install
install -D -m 0755 target/%{rust_target}/release/anyway-route %{buildroot}%{_bindir}/anyway-route
# The units of dist/, with the program at /usr/bin, as the Debian package
# (packaging/debian/build-deb.sh): the system unit with no --interface by default.
install -d %{buildroot}%{_userunitdir} %{buildroot}%{_unitdir}
sed 's|^ExecStart=%%h/.local/bin/anyway-route |ExecStart=/usr/bin/anyway-route |' \
  dist/systemd/user/anyway-route.service >%{buildroot}%{_userunitdir}/anyway-route.service
sed -e 's|/usr/local/bin/anyway-route|/usr/bin/anyway-route|g' \
  -e 's|^Environment="ANYWAY_ROUTE_ARGS=--interface eth0"$|Environment=ANYWAY_ROUTE_ARGS=|' \
  dist/systemd/anyway-route.service >%{buildroot}%{_unitdir}/anyway-route.service
grep -q '^ExecStart=/usr/bin/anyway-route ' %{buildroot}%{_userunitdir}/anyway-route.service
grep -q '^ExecStart=/usr/bin/anyway-route ' %{buildroot}%{_unitdir}/anyway-route.service
grep -q '^Environment=ANYWAY_ROUTE_ARGS=$' %{buildroot}%{_unitdir}/anyway-route.service
install -D -m 0644 packaging/rpm/README.Fedora %{buildroot}%{_docdir}/%{name}/README.Fedora

%post
# As the Debian package's postinst (packaging/debian/postinst): on a first install,
# for the person who ran dnf through sudo (unless the system service is enabled), lingering
# and the user service, enabled and started; on an upgrade, the running services started
# again. Through each user's own systemd manager's socket: no D-Bus session bus needed.
user_cmd() { u=$1; shift; runuser -u "$u" -- env XDG_RUNTIME_DIR="/run/user/$(id -u "$u")" systemctl --user "$@" 2>/dev/null; }
started=no
if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
  if [ "$1" -ge 2 ]; then
    systemctl try-restart anyway-route.service 2>/dev/null || true
    for dir in /run/user/*; do
      [ -S "$dir/systemd/private" ] || continue
      u=$(getent passwd "$(basename "$dir")" | cut -d: -f1)
      [ -n "$u" ] && user_cmd "$u" daemon-reload && user_cmd "$u" try-restart anyway-route.service || true
    done
  else
    user="${SUDO_USER:-}"
    uid=$( [ -n "$user" ] && id -u "$user" 2>/dev/null || echo 0)
    if systemctl is-enabled --quiet anyway-route.service 2>/dev/null; then
      echo "anyway-route: the system service is enabled; the user service is left off."
    elif [ "$uid" -ge 1000 ]; then
      loginctl enable-linger "$user" 2>/dev/null || true
      i=0
      while [ ! -S "/run/user/$uid/systemd/private" ] && [ "$i" -lt 10 ]; do sleep 1; i=$((i + 1)); done
      if user_cmd "$user" daemon-reload && user_cmd "$user" enable anyway-route.service &&
        user_cmd "$user" restart --no-block anyway-route.service; then
        started=yes
      fi
    fi
  fi
fi
echo ""
if [ "$1" -ge 2 ]; then
  echo "Anyway Route is upgraded; a running service of it was started again."
elif [ "$started" = yes ]; then
  echo "Anyway Route runs as a service of $user (systemd --user), from boot (lingering)."
  echo "Its routing page's address:  journalctl --user -u anyway-route -o cat | grep 'web:'   (as $user)"
else
  echo "Anyway Route is installed. To run it as a service of your own user, from boot:"
  echo "  systemctl --user enable --now anyway-route"
  echo "  sudo loginctl enable-linger \"\$USER\""
fi
echo "The routing page: http://<this computer's address>:8080/ or http://$(hostname 2>/dev/null || echo '<name>').local:8080/"
if command -v firewall-cmd >/dev/null 2>&1 && firewall-cmd --state >/dev/null 2>&1; then
  echo "firewalld is running: open the ports (see %{_docdir}/%{name}/README.Fedora):"
  echo "  sudo firewall-cmd --permanent --add-port=319-320/udp --add-port=5004/udp --add-port=9875/udp \\"
  echo "    --add-port=8080/tcp --add-port=65000-65001/tcp"
  echo "  sudo firewall-cmd --permanent --add-service=mdns"
  echo "  sudo firewall-cmd --permanent --add-protocol=igmp"
  echo "  sudo firewall-cmd --reload"
fi
exit 0

%preun
# On removal (not an upgrade): the user service of every user whose systemd manager runs, and
# the system service, stopped and disabled, as the Debian package's prerm. Each user's patch
# (~/.config/anyway-route) and lingering are kept.
[ "$1" -eq 0 ] || exit 0
command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ] || exit 0
for dir in /run/user/*; do
  [ -S "$dir/systemd/private" ] || continue
  user=$(getent passwd "$(basename "$dir")" | cut -d: -f1)
  [ -n "$user" ] || continue
  runuser -u "$user" -- env XDG_RUNTIME_DIR="$dir" systemctl --user disable --now anyway-route.service >/dev/null 2>&1 || true
done
systemctl disable --now anyway-route.service >/dev/null 2>&1 || true
exit 0

%files
%license LICENSE THIRD-PARTY-NOTICES.txt
%doc README.md CHANGELOG.md COMMERCIAL.md TRADEMARKS.md
%{_docdir}/%{name}/README.Fedora
# PTP's ports 319 and 320 and real-time priority, as the Debian package's setcap: set by rpm.
%caps(cap_net_bind_service,cap_sys_nice=ep) %{_bindir}/anyway-route
%{_userunitdir}/anyway-route.service
%{_unitdir}/anyway-route.service

%changelog
* Sat Dec 19 2026 Chase Fiore <chase@anyway.audio> - 0.1.0~alpha.3-1
- The RPM package: what changed in each release is in CHANGELOG.md.
