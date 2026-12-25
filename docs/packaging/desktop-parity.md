<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Chase Fiore -->

# The desktop app: what each system has

One table. "Last test" is what was last run, by whom, and on what; an empty cell is a feature
nobody ran there. Sources: `docs/packaging/desktop-linux.md`, `windows.md`, `macos.md`,
`apps/desktop/README.md`, and the reports of the Windows and Mac sessions: both last tested on
2026-12-25 on GitHub's hosted runners (Windows: the MSI tests and the real app on the real engine,
feat/desktop-windows 0cd30ab7; macOS: the app and the installer over beta.6, try/desktop-mac 3b2c129a).
Those runs were not repeated for this table. Linux: containers on the build machine, 2026-12-25.

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| Package | deb, rpm, pacman (x86-64 tested in full; arm64 see the last row) | one MSI with features App, Engine | one product archive with choices App, Engine, Sound card |
| App updates leave routes, settings and the engine alone | tested in containers (Debian 12, Ubuntu 24.04, Arch, Fedora 45), 2026-12-25 | MSI tests (`packaging/windows/test/run-tests.ps1`), hosted Windows runner, 2026-12-25 | UNVERIFIED (no Mac); try on a hosted runner |
| Update from a release without the app brings no app | tested (apt, dnf, pacman) | MSI: features kept on update (tested on a runner) | by the Distribution's choices: UNVERIFIED (hosted macOS runner, 2026-12-25, installer over beta.6) |
| Removing the app leaves engine and routes | tested (all four distributions) | tested on a runner | `uninstall.sh app`: UNVERIFIED |
| Removing the engine leaves the app | tested | tested on a runner | `uninstall.sh engine`: UNVERIFIED |
| Window on an engine's page | tested under Xvfb: window class, connection to :8080 | the real app on the real engine, on a runner (looked at) | hosted macOS runner, 2026-12-25 |
| Tray / menu bar icon | not tested on a real desktop (D-Bus StatusNotifier; GNOME as it comes shows none: the window is minimized instead) | looked at on a runner | UNVERIFIED |
| Notifications | not tested on a real desktop | toast looked at on a runner | need the .app bundle: UNVERIFIED |
| Pressing a notification | opens the window (design) | opens the window (design) | nothing yet |
| Window place kept | size only on Wayland (design) | yes (design) | yes (design) |
| Web view | WebKitGTK 4.1 from the distribution | WebView2: fetched from Microsoft's bootstrapper at install time when missing, never inside the MSI | WKWebView (the system's) |
| Menu entry, icon, grouping | .desktop file, AppStream, icons; `StartupWMClass=anyway-desktop` from the running window; no GNOME/KDE test | Start-menu entry with AppUserModelID `audio.anyway.desktop` | `/Applications/Anyway.app` |
| Licence notices of the app | `/usr/share/doc/anyway/THIRD-PARTY-NOTICES.txt` | app folder, `-AppNotices` of `build-msi.ps1` | `/usr/local/share/doc/anyway/` (app package) |
| Sound card | the engine's own package (recommended, never required) | feature SoundCard, hidden, needs Microsoft-signed driver: not shipped | choice Sound card: UNVERIFIED |
| Signing | none (the repositories sign) | MSI unsigned; no certificate used here | unsigned archive in the packaging job; the signing job unchanged |
| arm64 | cross-built; deb installed, run in a window and removed in a Debian 12 arm64 container under qemu; rpm and pacman not run | engine/app target aarch64-pc-windows-msvc: `cargo check` only | Apple silicon is the one target |

Linux, app on core 16e68791 (feat/desktop-app d31ea6c5): `live.mjs` and `hostile.mjs` pass under Xvfb on the build machine
(`terminal` only when the test is not started under `nohup`, which makes SIGHUP ignored on purpose); the deb with the real
app and its notices passes the app-alone test on Debian 12 and Ubuntu 24.04. The Windows and macOS columns are as reported.

Not run anywhere: a real GNOME, KDE, Windows or macOS desktop session with a person using the tray.
