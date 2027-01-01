<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Chase Fiore -->

# Anyway, the desktop app

One program for macOS, Windows and Linux: a window on an engine's page, every engine in the menus
and the tray, a notification when one is lost or back. It is a program of its own beside the
engine: closing, killing or updating it never touches audio.

It is a Tauri 2 shell and holds no rule about engines. Which there are, which one is chosen, what
is lost and since when, what is notified, and the words for it come from `crates/anyway-route-app`,
the one core of the phone's and the desktops' apps.

The one thing a page may save is its report: "Save report" and "Save code list" open a save
dialog. Every other download is refused (`src/guard.rs`).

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
| `src/system/` | what each system's web engine has to be told itself, and the app's one dialog |
| `src/notify.rs` | the system's notifications |
| `src/asks.rs` | the system's question whether the app may notify, and one made up for tests |
| `src/one.rs` | one running app per person, on macOS |
| `src/menus.rs` | what stands in the menus and the tray, as data |
| `src/tray_there.rs` | whether this desktop shows tray icons |
| `src/place.rs` | the window's size, place and zoom |
| `src/core.rs` | the core's calls, as a trait; `src/fake.rs` stands in for it in tests |
| `ui/` | the app's own page, for when there is no engine's page to show |

## What an engine's page may do

It is somebody else's content.

- It reaches none of the app's functions. The app has no command and no capability, and the ways
  Tauri gives a page to send it texts are taken away: what a page sends cannot fill the memory of a
  computer that plays sound.
- The window goes to the chosen engine's origin and nowhere else. A link elsewhere goes to the
  browser only when the person pressed it: to https://anyway.audio/ and
  https://github.com/Anyway-Audio/ at once; to any other place after a question that shows the whole
  address, one at a time. (macOS does not tell a press by VoiceOver, and Windows no press at all, from
  the page's own doing: there it is always asked, at most once a minute.)
- Never a frame of another origin, a second window, a download, a dialog, a box for a password or a
  file, printing or the full screen; never the microphone, camera, clipboard or place. It cannot
  close the window. (WebView2 has no setting against its box for a file: there a script stands in for
  one, which a page made for it can get around.)
- Its process takes at most 3 GB of memory, or half of the computer's when that is less; then it is
  ended as one that hangs. (A page of 1,000 devices and 64 engines took 1.6 GB.)
- When the web engine cannot store the rules that keep a page from the app, no engine's page is shown.
- The app's own page asks for something by a link that is read and not followed, with a token made
  for that visit.

## What stands in the window

- From one engine to another the way is over the app's own page. The page left is out of sight and
  reach at once, so that no press meant for one engine reaches another; the app's own page stays
  until the new one is there, or says that it does not open.
- The window is there before the core is, and says what it waits for, or why it cannot start.
- A page that is left has its process ended, so that one that hangs takes no processor time from an
  engine beside it; so has every page when the app ends (not when the app itself is killed). While
  they run, these processes step back behind others (`nice` 5, or what the system has for it).
- When what is to come does not either, the window is closed after 5 s and a new one opens; it takes
  the keyboard only if the old one had it.
- When the process that draws a page ends, or the page gives no sign of life for some 15 s (60 s just
  after it was loaded, and with the window out of sight), the app says so and loads the page again.
  After three times in ten minutes the page stands still until the person opens it again.
- When the app's own page gives no sign of life for that long, its window is made again and goes on to
  what it was to show; after three times in ten minutes, once a minute.
- The title, the menus and the tray are the system's own, drawn from the core: they hold when the web
  engine does not. What does not work on this computer (a full disk, notifications the system does
  not take) is said in all three.
- Where the system has the person asked before an app may notify (macOS), the app never brings that
  question up by itself: a line under the list of engines says how it stands, with a button. A "Not
  now", that the system was asked, and that it refused this copy of the app are kept (`alerts.json`).
  The menu Anyway, Alerts leads to that line.

## Tests

    cargo test --features fake-core
    cargo build --features fake-core && node tests/live.mjs    # Linux: the app itself, a hostile page in it
    cargo build --features fake-core && node tests/clocks.mjs  # Linux: its clock page
    cargo build --features fake-core && node tests/hostile.mjs # Linux: the worst a page can do, each on its own
    cargo build --features fake-core && node tests/alerts.mjs  # Linux: the question whether the app may notify
    cargo build && node tests/engines.mjs                      # Linux: the real core and real engines
    tests/page.sh                                              # Linux: the page's own test in the app's window

`fake-core` does not compile in a release build. The last five need Xvfb, openbox, xdotool, xwininfo, ImageMagick, WebKitWebDriver, Node and Python's gi.

## What differs between the systems

| | macOS | Windows | Linux |
|---|---|---|---|
| Closing the window | leaves the menu bar icon | leaves the tray icon | leaves the tray icon; without a tray (GNOME as it comes) the window is minimized and says so |
| Pressing a notification | opens the window | opens the window | opens the window |
| Notifications before installing | need the `.app` bundle; the person turns them on in the window | need the Start menu's shortcut, which carries the ID `audio.anyway.desktop` | work |
| Window's place kept | yes | yes | size only on Wayland |
