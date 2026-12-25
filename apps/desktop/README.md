<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Chase Fiore -->

# Anyway, the desktop app

One program for macOS, Windows and Linux: a window on an engine's page, every engine in the menus
and the tray, a notification when one is lost or back. It is a program of its own beside the
engine: closing, killing or updating it never touches audio.

It is a Tauri 2 shell and holds no rule about engines. Which there are, which one is chosen, what
is lost and since when, what is notified, and the words for it come from `crates/anyway-route-app`,
the one core of the phone's and the desktops' apps.

## Build

A workspace of its own, so that building an engine never builds this:

    cd apps/desktop
    cargo build --release        # target/release/anyway-desktop

Linux needs the development files of WebKitGTK 4.1 and GTK 3; the finished program needs their
libraries, and no other for its tray. Windows 11 has the web engine (WebView2).

`anyway-desktop --engine <address>` opens an engine, in the running app if there is one.
`--simple-drawing` is for a Linux window that stays blank.

## Where things are

| File | |
|---|---|
| `src/shell.rs` | the window, menus, tray and notifications, drawn with Tauri |
| `src/guard.rs` | where the window may go |
| `src/menus.rs` | what stands in the menus and the tray, as data |
| `src/tray_there.rs` | whether this desktop shows tray icons |
| `src/place.rs` | the window's size, place and zoom |
| `src/core.rs` | the core's calls, as a trait; `src/fake.rs` stands in for it in tests |
| `ui/` | the app's own page, for when there is no engine's page to show |

## What an engine's page may do

It is somebody else's content.

- It reaches none of the app's functions. The app has no command, no capability, and an app
  manifest with nothing in it, so Tauri refuses every call.
- The window goes to the chosen engine's origin and nowhere else. A link elsewhere opens in the
  browser, at most one a second. Never a second window, never a download, never the microphone,
  camera, clipboard or place.
- The app's own page asks for something by a link that is read and not followed, with a token made
  for that visit.
- A page that will not go when its engine is lost is closed with its window, and a new window opens.

## Tests

    cargo test --features fake-core
    cargo build --features fake-core && node tests/live.mjs    # Linux: the app itself, a hostile page in it
    cargo build && node tests/engines.mjs                      # Linux: the real core and real engines
    tests/page.sh                                              # Linux: the page's own test in the app's window

The last three need Xvfb, openbox, xdotool, ImageMagick, WebKitWebDriver, Node and Python's gi.

## What differs between the systems

| | macOS | Windows | Linux |
|---|---|---|---|
| Closing the window | leaves the menu bar icon | leaves the tray icon | leaves the tray icon; without a tray (GNOME as it comes) the window is minimized and says so |
| Pressing a notification | nothing yet | opens the window | opens the window |
| Notifications before installing | need the `.app` bundle | need the Start menu's shortcut, which carries the ID `audio.anyway.desktop` | work |
| Window's place kept | yes | yes | size only on Wayland |
