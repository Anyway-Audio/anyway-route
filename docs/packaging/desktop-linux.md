# The Anyway app for Linux: deb, rpm and pacman

Not released yet. The app (`apps/desktop`, the program `anyway-desktop`) is one package, **`anyway`**,
for Debian, Ubuntu and Raspberry Pi OS (`.deb`), Fedora (`.rpm`) and Arch (`pacman`), x86-64 and arm64.
The real program (`apps/desktop`, branch feat/desktop-app) is a drop-in for the stand-in
(`packaging/desktop/stub`) the packages were first built with: same name, `--version` says
`anyway-desktop <version>`, same version as Route. `packaging/desktop/build-app-in-container.sh`
builds it in Ubuntu 22.04.

| | deb | rpm | pacman |
|---|---|---|---|
| Built by | `packaging/debian/build-deb-app.sh` (nfpm) from the program | `packaging/rpm/anyway.spec`, from source (`make-srpm.sh OUT app`) | `packaging/arch/build-pkg-app.sh` from the program's archive |
| Program | `/usr/bin/anyway-desktop` | same | same |
| Menu entry, icons, AppStream | `audio.anyway.desktop` (`packaging/desktop/stage-data.sh`), the same files in all three | | |
| Needs | `libgtk-3-0`, `libwebkit2gtk-4.1-0`, `libdbus-1-3`, `libc6 >=` the newest glibc symbol the program uses (read from it), `hicolor-icon-theme` | the libraries rpm finds in the program (GTK 3, WebKitGTK 4.1), `hicolor-icon-theme` | `gtk3`, `webkit2gtk-4.1`, `dbus`, `glibc`, `hicolor-icon-theme` |
| The engine | `Recommends: anyway-route-desktop \| anyway-route` | `Recommends: (anyway-route-desktop or anyway-route)` | `optdepends` (pacman has no weak dependencies) |
| Scripts | none | none | none |

No tray library is needed: the app speaks the tray over D-Bus itself.

## The app and the engine are separate

- **A normal install brings both.** `apt install anyway` and `dnf install anyway` take the engine with
  the sound card (`anyway-route-desktop`), because they install recommended packages. If the plain
  `anyway-route` is already there, that satisfies the recommendation and nothing is swapped. On Arch,
  `pacman -S anyway` installs the app only; `pacman -S anyway anyway-route-desktop` brings both.
- **Leaving the engine out works**: `apt install --no-install-recommends anyway`, `dnf install
  --setopt=install_weak_deps=False anyway`, plain `pacman -S anyway`. The app then finds engines on the
  network.
- **The app never touches the engine, the card or the routes.** The package has no scripts and no
  files of the engine's; the engine's packages say nothing of the app. Installing, updating and
  removing either one leaves the other's files, its running process and the user's folder
  (`~/.config/anyway-route`) as they were (`packaging/desktop/test-linux.sh` runs the engine as a
  user's service through all of it and compares).
- **An update of the engine brings no app.** Neither engine package mentions the app, so `apt upgrade`,
  `dnf upgrade` and `pacman -Syu` never install `anyway` unasked; the test installs the engine alone
  with the app in the repository and updates.
- **Automatic clean-up.** The engine, when it came only as the app's recommendation, counts as unneeded
  once the app is gone. What each manager does then, tested:
  - apt: `apt autoremove` would remove the engine. The engine's deb (`anyway-route`,
    `anyway-route-desktop`) therefore carries `/etc/apt/apt.conf.d/60anyway-route`
    (`APT::NeverAutoRemove`), so it never does. Removing the engine by name still works.
  - dnf: `dnf autoremove` would remove the engine (tested on Fedora 45). rpm has no way to ask
    for the engine to be kept, so this page says so: `sudo dnf mark user anyway-route-desktop`
    once, if you want the engine to stay after the app goes. (`dnf remove anyway` itself never
    touches it.)
  - pacman: nothing to do: an optional dependency is installed on its own, so it is explicit.

## Which systems can run it

The program needs WebKitGTK 4.1 (the `webkit2gtk-4.1` API) and GTK 3, and the glibc it was linked
with. The release builds it on Ubuntu 22.04 (glibc 2.35, as the engine's archives). Measured:

The real app (feat/desktop-app, fea8f541), built in Ubuntu 22.04, needs glibc 2.34 at most (read
from its symbols: the deb says `libc6 (>= 2.34)`), links GTK 3, WebKitGTK 4.1, libdbus and libsoup 3.
So the limit is WebKitGTK 4.1, not glibc: every system that has it has a newer glibc than 2.34.
"Full" is all seven tests below with the real app and the engine of release 0.1.0-beta.6 running;
"app alone" is tests 1 to 3 (installed from a repository, started under a virtual display on its
own session bus and kept up for 15 seconds, removed). All x86-64, in podman containers.

| System | Result |
|---|---|
| Debian 12 | full |
| Ubuntu 22.04 | app alone |
| Ubuntu 24.04 | full |
| Ubuntu 26.04 | app alone |
| Debian 13 | app alone |
| Fedora 45 | full (the rpm built from source in Fedora 45 with its own Rust, from the app's tree plus these files) |
| Arch Linux | full (the app alone does not bring the engine: pacman has no weak dependencies) |
| Fedora 42, 43; AlmaLinux 10 | not run; `webkit2gtk4.1` is in their repositories (a query) |
| AlmaLinux 9, Rocky Linux 9, RHEL 9 | cannot: only `webkit2gtk3` (the 4.0 API) is there |

arm64: the packages are built for it, but the real app was not (compiling it under emulation was
not done); with the stand-in program, the deb installed on Debian 12 arm64 (under qemu), started,
and was removed. Raspberry Pi OS 64-bit is Debian 12: UNVERIFIED with the real app.

Not measured, and not expected to work: Debian 11 and Ubuntu 20.04 (WebKitGTK 4.0 only: UNVERIFIED, from
memory). The engine runs on all of these.

## Tests

`packaging/desktop/test-linux.sh IMAGE ARCH OLD NEW ENGINE OLDVER NEWVER` (podman; systemd in the
container; the engine of the release before runs as a user's service):

1. the app alone, from a repository: files, desktop file and AppStream validated, started in a
   window on a virtual display (Xvfb, a session bus of its own) and kept up, verifies (`dpkg -V`,
   `rpm -V`, `pacman -Qk`), no engine came, no engine file made;
2. removed with what only it needed: a list of all files before and after: no file of the app is left;
3. the engine alone, updated with the app in the repository: no app comes;
4. a normal install: the engine comes (not on Arch); the app, started with the engine running on
   this computer, finds it: its window is named for the engine (`NAME – Anyway`) and its web view
   holds a connection to the engine's page on port 8080;
5. an update OLD to NEW through the repository: the engine is the same process with the same files,
   and a marker file in the user's folder is untouched; the app is up again and sees the engine;
6. the app removed: the engine runs on, the same;
7. the app installed again and the engine removed: the app is as it was and runs.

What the app writes in the user's own folders (`~/.config/audio.anyway.desktop`,
`~/.local/share/audio.anyway.desktop`) stays after removal: it is the user's.

`QUICK=1` stops after 2. Not tested: a real desktop (a session, GNOME or KDE, Wayland or X11, NVIDIA),
that the menu shows the entry, the tray, notifications (the stand-in has none), GNOME Software or
Discover installing the package from a downloaded file.

## Window class (StartupWMClass)

The running window, read with `xprop` under Xvfb, has `WM_CLASS` instance `anyway-desktop` and
class `Anyway-desktop`. The .desktop file says `StartupWMClass=anyway-desktop`: the instance, which
desktops on X11 compare as well, and the same as the Wayland application id GTK takes from the
program name. UNVERIFIED on a real GNOME or KDE session (grouping with the launcher icon).

## Notices

`THIRD-PARTY-NOTICES.txt` in the packages is made by `scripts/third-party-notices.py --target
<triple> --manifest-path apps/desktop/Cargo.toml --package anyway-desktop`, from the app's own
workspace: no placeholder. The rpm spec makes it in `%build`; the deb and pacman builds take the file
in their DOCDIR; the CI job makes it before building the deb.

## One tree, 2026-12-25 (branch feat/desktop)

Every package below was made from the one tree of this branch (the real app of `apps/desktop`, built
once per architecture; the real notices file; packages named the same, no stand-in).

- x86-64: built in Ubuntu 22.04 (glibc 2.35, the oldest to run it) by `build-app-in-container.sh`.
- arm64: cross-built on the x86-64 build machine by `build-app-cross-arm64.sh` (Ubuntu 22.04
  multiarch libraries and gcc-aarch64-linux-gnu; no compiler under emulation): 4 minutes 24 seconds
  of cargo. The result is an aarch64 ELF; the deb for arm64 was installed, run in a window, verified
  and removed in a Debian 12 arm64 container under qemu (QUICK: the app alone).
- Full tests (clean install, engine brought by the recommendation, update through a repository,
  removal either way, nothing left, app starts with the engine running and its title names it):
  Debian 12, Ubuntu 24.04, Fedora 45 (the rpm built from source in the Fedora 45 container, two
  releases `fc45` and `fc45b` for the update), Arch Linux (the first Arch run missed the page's
  connection, which the web view may close at once; the test now looks through all 15 seconds;
  the rerun passed).
- App alone (QUICK): Ubuntu 22.04, Ubuntu 26.04, Debian 13.
- Not run: the rpm and the pacman package for arm64 (the pacman test image is x86-64 only, the rpm
  would be a compile under emulation); a real desktop session; the update of a package whose
  program really differs (the two versions of each test are one program under two labels, so the
  test is of the package manager's path, with `APP_BIN_VERSION` naming what the program says).
