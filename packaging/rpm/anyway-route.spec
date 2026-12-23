# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# The RPM packages of Anyway Route (docs/packaging/rpm.md), for Fedora, and RHEL 9 and its
# rebuilds (AlmaLinux, Rocky Linux), x86_64 and aarch64. Built from source: the release
# workflow (job "rpm") and the Fedora COPR (packaging/rpm/COPR.md) build the source packages
# that packaging/rpm/make-srpm.sh makes, which defines upstream_version (the release, as
# 0.1.0-alpha.3; RPM's Version is 0.1.0~alpha.3, which sorts before 0.1.0).
#
# Two packages from this one spec, as the Debian ones (packaging/debian/), one or the other:
# - anyway-route: the plain program. No virtual sound card, so no libpipewire; the engine uses
#   the sound device by default (--card device). For servers and small systems.
# - anyway-route-desktop (built --with desktop; make-srpm.sh desktop writes it in): the program
#   built with the feature `pipewire`, as the release's -pipewire archives. The Anyway Route
#   sound card (--card virtual), chosen for the installing user where PipeWire is their sound
#   server. Needs libpipewire.
# Not one package built with `pipewire` for both: libpipewire's package (pipewire-libs)
# recommends the PipeWire daemon, which dnf would then install on every server.
#
# The build downloads the crates (cargo, --locked): COPR needs the project's "Enable internet
# access during builds" (COPR.md).

%{!?upstream_version:%{error:upstream_version is not defined: build the source package with packaging/rpm/make-srpm.sh}}
%bcond_with desktop
%global rpm_version %(echo '%{upstream_version}' | tr - '~')
# A Rust program: no debuginfo subpackage.
%global debug_package %{nil}
%global rust_target %{_arch}-unknown-linux-gnu
%if 0%{?rhel} && 0%{?rhel} < 10
%global python python3.11
%else
%global python python3
%endif
%if %{with desktop}
%global other anyway-route
%global features --features pipewire
%global notice_features --features anyway-route-cli/pipewire
%else
%global other anyway-route-desktop
%global features %{nil}
%global notice_features %{nil}
%endif

Name:           anyway-route%{?with_desktop:-desktop}
Version:        %{rpm_version}
Release:        1%{?dist}
%if %{with desktop}
Summary:        AES67 audio engine with a web routing page, and its PipeWire sound card
%else
Summary:        AES67 audio engine with a web routing page
%endif
# The program's own code. The crates built into it are under their own licences (MIT,
# Apache-2.0 and others), each with its text in THIRD-PARTY-NOTICES.txt.
License:        AGPL-3.0-or-later
URL:            https://github.com/Anyway-Audio/anyway-route
Source0:        anyway-route-%{upstream_version}.tar.gz
ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo >= 1.95
BuildRequires:  rust >= 1.95
BuildRequires:  gcc
BuildRequires:  pkgconfig(alsa)
BuildRequires:  %{python}
BuildRequires:  systemd-rpm-macros
%if %{with desktop}
# PipeWire's headers (0.3.49 or later, as the -pipewire archives) and libclang for the
# bindings (bindgen).
BuildRequires:  pkgconfig(libpipewire-0.3) >= 0.3.49
BuildRequires:  clang-devel
# libpipewire-0.3.so.0 is found in the program by rpm; this is its least version.
Requires:       pipewire-libs >= 0.3.49
%endif
# The scriptlets (/usr/lib/anyway-route/package-setup): runuser, getent, loginctl and
# systemctl where systemd runs.
Requires(post): coreutils
Requires(posttrans): util-linux
Requires(preun): util-linux
# One or the other: both have /usr/bin/anyway-route. To change: dnf swap.
Conflicts:      %{other}

%description
Anyway Route sends and receives AES67 audio (Dante devices in AES67 mode among
them), follows PTP time, is controlled over AES70, and serves a routing page on
port 8080 to the local network: a grid of every channel sent and every output
that can play it.

%if %{with desktop}
This package is for a desktop whose sound server is PipeWire: the engine is also
a sound card, "Anyway Route", among the system's outputs and inputs, which
programs play into and record from. Installed with sudo, it runs as a service of
that user, from boot, on that card (--card virtual) where PipeWire is their
sound server. For a server, or a system with no PipeWire, use anyway-route.
%else
Installed with sudo, it runs as a service of that user (systemd --user), from
boot, playing through the sound device. This package has no virtual sound card:
for a desktop, anyway-route-desktop has it.
%endif

%prep
%autosetup -n anyway-route-%{upstream_version}

%build
export CARGO_HOME="$PWD/.cargo-home"
# Not the distribution's RUSTFLAGS: the program is built as the release archives are.
unset RUSTFLAGS
cargo build --release --locked -p anyway-route-cli %{features} --target %{rust_target}
bin=target/%{rust_target}/release/anyway-route
out=$($bin --version)
[ "$out" = "anyway-route %{upstream_version}" ] || { echo "anyway-route --version said '$out'" >&2; exit 1; }
%if %{with desktop}
ldd $bin | grep -q 'libpipewire-0\.3\.so\.0' || { echo "the program is not linked to libpipewire" >&2; exit 1; }
%else
if ldd $bin | grep -q libpipewire; then echo "the program is linked to libpipewire" >&2; exit 1; fi
%endif
%{python} -I scripts/third-party-notices.py --target %{rust_target} %{notice_features} -o THIRD-PARTY-NOTICES.txt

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
# The packages' setup (packaging/linux/package-setup), the same in the .deb, and this
# package's marker, which the other one's removal sees in a dnf swap.
install -D -m 0755 packaging/linux/package-setup %{buildroot}%{_prefix}/lib/anyway-route/package-setup
echo %{name} >%{buildroot}%{_prefix}/lib/anyway-route/package.%{name}
# Where needrestart is installed: it leaves the engine running after a library update.
install -D -m 0644 packaging/linux/needrestart.conf %{buildroot}%{_sysconfdir}/needrestart/conf.d/anyway-route.conf

%post
# The setup runs in %%posttrans, once the whole transaction is done: in a dnf swap the other
# package's removal (its %%preun) comes after this package's %%post. A first install is
# marked for it here.
if [ "$1" -eq 1 ]; then
  mkdir -p %{_localstatedir}/lib/rpm-state/anyway-route
  : >%{_localstatedir}/lib/rpm-state/anyway-route/first-%{name}
fi
exit 0

%posttrans
# As the Debian package's postinst (packaging/linux/package-setup): on a first install, for
# the person who ran dnf through sudo (unless the system service is enabled), the sound card
# (anyway-route-desktop), lingering and the user service, enabled and started; on an upgrade
# nothing is stopped: a running engine goes on, and the line that changes it over is printed. A
# warning for an install of scripts/install.sh still in
# a home folder; where the page is, and the firewall.
state=%{_localstatedir}/lib/rpm-state/anyway-route/first-%{name}
if [ -e "$state" ]; then
  rm -f "$state"
  sh %{_prefix}/lib/anyway-route/package-setup configure first %{name} %{_docdir}/%{name}/README.Fedora || true
else
  sh %{_prefix}/lib/anyway-route/package-setup configure upgrade %{name} %{_docdir}/%{name}/README.Fedora || true
fi
exit 0

%preun
# On removal (not an upgrade): the user service of every user whose systemd manager runs, and
# the system service, stopped and disabled, as the Debian package's prerm; not when the other
# package takes this one's place (dnf swap). Each user's patch (~/.config/anyway-route) and
# lingering are kept.
[ "$1" -eq 0 ] || exit 0
sh %{_prefix}/lib/anyway-route/package-setup remove %{name} || true
exit 0

%files
%license LICENSE THIRD-PARTY-NOTICES.txt
%doc README.md CHANGELOG.md COMMERCIAL.md TRADEMARKS.md
%{_docdir}/%{name}/README.Fedora
# PTP's ports 319 and 320 and real-time priority, as the Debian package's setcap: set by rpm.
%caps(cap_net_bind_service,cap_sys_nice=ep) %{_bindir}/anyway-route
%{_userunitdir}/anyway-route.service
%{_unitdir}/anyway-route.service
%dir %{_prefix}/lib/anyway-route
%{_prefix}/lib/anyway-route/package-setup
%{_prefix}/lib/anyway-route/package.%{name}
%dir %{_sysconfdir}/needrestart
%dir %{_sysconfdir}/needrestart/conf.d
%config(noreplace) %{_sysconfdir}/needrestart/conf.d/anyway-route.conf

%changelog
* Sat Dec 19 2026 Chase Fiore <chase@anyway.audio> - 0.1.0~alpha.3-1
- The RPM package: what changed in each release is in CHANGELOG.md.
