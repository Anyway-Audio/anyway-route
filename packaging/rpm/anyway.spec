# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Chase Fiore
#
# The RPM of the Anyway desktop app (docs/packaging/desktop-linux.md), for Fedora, x86_64 and
# aarch64, from the same source as anyway-route.spec. Built by packaging/rpm/make-srpm.sh
# OUTDIR app, which defines upstream_version.
#
# The app and the engine are two programs in two packages. This package has no scriptlets:
# installing, updating or removing it never touches the engine (anyway-route or
# anyway-route-desktop), the sound card, or anybody's routes. It recommends the engine, so that
# a normal install brings all of them (dnf installs weak dependencies) and leaving it out
# works: --setopt=install_weak_deps=False.
#
# The program is built from apps/desktop (its own Cargo workspace). `--with stub` builds the
# stand-in of packaging/desktop/stub instead, for as long as the app is not in the tree; the
# build refuses to go on without one or the other, so a release never carries the stand-in
# by mistake.

%{!?upstream_version:%{error:upstream_version is not defined: build the source package with packaging/rpm/make-srpm.sh app}}
%{!?release_date:%{error:release_date is not defined: build the source package with packaging/rpm/make-srpm.sh app}}
%bcond_with stub
%global rpm_version %(echo '%{upstream_version}' | tr - '~')
%global app_id audio.anyway.desktop
# A Rust program (or the stand-in): no debuginfo subpackage, as anyway-route.
%global debug_package %{nil}
%global rust_target %{_arch}-unknown-linux-gnu

Name:           anyway
Version:        %{rpm_version}
Release:        1%{?dist}
Summary:        Desktop app for Anyway Route, the AES67 audio engine
License:        AGPL-3.0-or-later
URL:            https://github.com/Anyway-Audio/anyway-route
Source0:        anyway-route-%{upstream_version}.tar.gz
ExclusiveArch:  x86_64 aarch64

%if %{without stub}
BuildRequires:  cargo >= 1.95
BuildRequires:  rust >= 1.95
%endif
BuildRequires:  gcc
BuildRequires:  python3
BuildRequires:  pkgconfig(gtk+-3.0)
BuildRequires:  pkgconfig(webkit2gtk-4.1)
BuildRequires:  desktop-file-utils
BuildRequires:  appstream
# The tray library is loaded when the program runs, so rpm does not see it; the libraries it
# links (GTK 3, WebKitGTK 4.1) rpm finds in the program.
Requires:       libayatana-appindicator-gtk3
Requires:       hicolor-icon-theme
# One engine or the other, if either is there; if neither, the one with the sound card.
Recommends:     (anyway-route-desktop or anyway-route)

%description
Anyway finds the Anyway Route engines on the network, opens the routing page of the one you
choose, stays in the tray, and says when an engine is lost or back.

The engine is a separate package (anyway-route-desktop, with the PipeWire sound card):
installing, updating or removing this app never starts or stops audio.

%prep
%autosetup -n anyway-route-%{upstream_version}

%build
%if %{with stub}
sh packaging/desktop/stub/build.sh '%{upstream_version}' anyway-desktop
%else
export CARGO_HOME="$PWD/.cargo-home"
# Not the distribution's RUSTFLAGS: the program is built as the release archives are.
unset RUSTFLAGS
[ -f apps/desktop/Cargo.toml ] || { echo "no apps/desktop in this tree: build --with stub, or from a tree that has the app" >&2; exit 1; }
cargo build --release --locked --manifest-path apps/desktop/Cargo.toml --target %{rust_target}
cp apps/desktop/target/%{rust_target}/release/anyway-desktop anyway-desktop
%endif
out=$(./anyway-desktop --version)
[ "$out" = "anyway-desktop %{upstream_version}" ] || { echo "anyway-desktop --version said '$out'" >&2; exit 1; }
%if %{without stub}
# scripts/third-party-notices.py knows only anyway-route-cli: the app's own notices come with the
# app (apps/desktop), and the build stops without them.
[ -s apps/desktop/THIRD-PARTY-NOTICES.txt ] || { echo "no apps/desktop/THIRD-PARTY-NOTICES.txt" >&2; exit 1; }
cp apps/desktop/THIRD-PARTY-NOTICES.txt THIRD-PARTY-NOTICES.txt
%else
cp LICENSE THIRD-PARTY-NOTICES.txt
%endif

%install
install -D -m 0755 anyway-desktop %{buildroot}%{_bindir}/anyway-desktop
sh packaging/desktop/stage-data.sh '%{upstream_version}' staged '%{release_date}'
cp -a staged/usr/share/. %{buildroot}%{_datadir}/

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/%{app_id}.desktop
appstreamcli validate --no-net %{buildroot}%{_datadir}/metainfo/%{app_id}.metainfo.xml

%files
%license LICENSE THIRD-PARTY-NOTICES.txt
%doc README.md CHANGELOG.md COMMERCIAL.md TRADEMARKS.md
%{_bindir}/anyway-desktop
%{_datadir}/applications/%{app_id}.desktop
%{_metainfodir}/%{app_id}.metainfo.xml
%{_datadir}/icons/hicolor/*/apps/%{app_id}.*

%changelog
* Fri Dec 25 2026 Chase Fiore <chase@anyway.audio> - 0.1.0~beta.6-1
- The app's RPM: what changed in each release is in CHANGELOG.md.
