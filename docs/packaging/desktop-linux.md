# The Anyway app for Linux: deb, rpm and pacman

Not released yet. The app (`apps/desktop`, the program `anyway-desktop`) is one package, **`anyway`**,
for Debian, Ubuntu and Raspberry Pi OS (`.deb`), Fedora (`.rpm`) and Arch (`pacman`), x86-64 and arm64.
Built with a stand-in program (`packaging/desktop/stub`) until the app is in the tree; the real program
is a drop-in (same name, `--version` says `anyway-desktop <version>`, same version as Route).

| | deb | rpm | pacman |
|---|---|---|---|
| Built by | `packaging/debian/build-deb-app.sh` (nfpm) from the program | `packaging/rpm/anyway.spec`, from source (`make-srpm.sh OUT app`) | `packaging/arch/build-pkg-app.sh` from the program's archive |
| Program | `/usr/bin/anyway-desktop` | same | same |
| Menu entry, icons, AppStream | `audio.anyway.desktop` (`packaging/desktop/stage-data.sh`), the same files in all three | | |
| Needs | `libgtk-3-0`, `libwebkit2gtk-4.1-0`, `libc6 >=` the newest glibc symbol the program uses (read from it), `hicolor-icon-theme` | the libraries rpm finds in the program (GTK 3, WebKitGTK 4.1), `hicolor-icon-theme` | `gtk3`, `webkit2gtk-4.1`, `glibc`, `hicolor-icon-theme` |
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
  - dnf: DNF_AUTOREMOVE_RESULT
  - pacman: nothing to do: an optional dependency is installed on its own, so it is explicit.

## Which systems can run it

The program needs WebKitGTK 4.1 (the `webkit2gtk-4.1` API) and GTK 3, and the glibc it was linked
with. The release builds it on Ubuntu 22.04 (glibc 2.35, as the engine's archives). Measured with the
stand-in program, which links the same two libraries, by installing the package in a clean container,
running it under a virtual display (a window with a web view), and removing it:

MATRIX

Not measured, and not expected to work: Debian 11 and RHEL 9 and its rebuilds (they have WebKitGTK 4.0
only, so the libraries the package needs are not there), Ubuntu 20.04. The engine runs on them.

## Tests

`packaging/desktop/test-linux.sh IMAGE ARCH OLD NEW ENGINE OLDVER NEWVER` (podman; systemd in the
container; the engine of the release before runs as a user's service):

1. the app alone, from a repository: files, desktop file and AppStream validated, runs, verifies
   (`dpkg -V`, `rpm -V`, `pacman -Qk`), no engine came, no engine file made;
2. removed with what only it needed: a list of all files before and after: no file of the app is left;
3. the engine alone, updated with the app in the repository: no app comes;
4. a normal install: the engine comes (not on Arch);
5. an update OLD to NEW through the repository: the engine is the same process with the same files,
   and a marker file in the user's folder is untouched;
6. the app removed: the engine runs on, the same;
7. the app installed again and the engine removed: the app is as it was and runs.

`QUICK=1` stops after 2. Not tested: a real desktop (a session, GNOME or KDE, Wayland or X11, NVIDIA),
that the menu shows the entry, the tray, notifications (the stand-in has none), GNOME Software or
Discover installing the package from a downloaded file.
