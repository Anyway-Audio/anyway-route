<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Chase Fiore -->

# The desktop app: what each system has

One table. "Last test" is what was last run, on what. On 2026-12-25 the app at feat/desktop-app 8a42206b
held in every scene on a hosted Windows runner, a hosted macOS runner and on Linux (Xvfb, the build
machine). Those runs are by-hand jobs now (`windows-scenes`, `macos-scenes` in
`.github/workflows/desktop-ci.yml`; Linux `live.mjs` and `hostile.mjs` in its `linux` job); the table was
not re-run by whoever wrote it. The installers and packages: `desktop-linux.sh` notes, `windows.md`, `macos.md`.

| Feature | Linux | Windows | macOS |
|---|---|---|---|
| Package | deb, rpm, pacman (x86-64 tested in full; arm64 see the last row) | one MSI with features App, Engine | one product archive with choices App, Engine, Sound card |
| App updates leave routes, settings and the engine alone | tested in containers (Debian 12, Ubuntu 24.04, Arch, Fedora 45), 2026-12-25 | MSI tests (`packaging/windows/test/run-tests.ps1`), hosted Windows runner, 2026-12-25 | UNVERIFIED (no Mac); try on a hosted runner |
| Update from a release without the app brings no app | tested (apt, dnf, pacman) | MSI: features kept on update (tested on a runner) | by the Distribution's choices: UNVERIFIED (hosted macOS runner, 2026-12-25, installer over beta.6) |
| Removing the app leaves engine and routes | tested (all four distributions) | tested on a runner | `uninstall.sh app`: UNVERIFIED |
| Removing the engine leaves the app | tested | tested on a runner | `uninstall.sh engine`: UNVERIFIED |
| Window on an engine's page | tested under Xvfb: window class, connection to :8080 | the real app on the real engine, on a runner (looked at) | hosted macOS runner, 2026-12-25 |
| Tray / menu bar icon | not tested on a real desktop (D-Bus StatusNotifier; GNOME as it comes shows none: the window is minimized instead) | looked at on a runner, 2026-12-25 | menu bar icon looked at on a hosted runner, 2026-12-25 |
| Notifications | not tested on a real desktop | toast looked at on a runner, 2026-12-25 | need the .app bundle; the scene ran on a hosted runner, 2026-12-25; macOS's own question to allow notifications is not answered by a script |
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

## Only a person can check

Not run by any script, so not run: nothing here is "tested" until someone does it.

- The installer's windows (Windows: the MSI's dialogs and Customize list; macOS: the Installer's pages
  and Customize; Linux: GNOME Software and Discover showing the app).
- macOS's own question the first time the app sends a notification, and what a person answers.
- Sleep and wake: the app and the engine's list after a laptop sleeps and wakes, on each system.
- A real display with an NVIDIA graphics card (Linux WebKitGTK may draw a blank window; `--simple-drawing` is
  the workaround, not tried on that hardware).
- A screen reader (Narrator, VoiceOver, Orca) reading the window, the menus and the tray.
- A real GNOME, KDE, Windows or macOS desktop session with a person using the tray.
