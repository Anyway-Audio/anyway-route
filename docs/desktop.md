<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Chase Fiore -->

# The Anyway desktop app

A program for macOS, Windows and Linux that shows the page of an Anyway engine in a window, and
keeps a small icon (the tray, or the menu bar on a Mac). It is under development, and nothing here is
a promise of what a later version will do.

## What it does now

- It finds the Anyway engines on your network and opens the page of the one you choose, in its own
  window. Every engine it found is in the menus and the tray icon; you can change over from one to another.
- It says when an engine is lost, and when it is back, with a notification. Pressing one opens the window (on a
  Mac this has not been tried by a person yet).
- It is a program of its own beside the engine. Closing the window, quitting the app or updating it
  never stops the engine's audio or changes your routes.
- It remembers the size and place of its window (on Linux with Wayland, only the size).
- `anyway-desktop --engine ADDRESS` opens a particular engine.

## What it does not do yet

- It does not make the engine, the sound card or your routes: those are the engine's, in its own
  page or its own program.
- On Linux, GNOME as it comes has no tray icon:
  the window is minimized instead, and the app says so.
- Links in an engine's page that lead elsewhere are asked about before they open in your browser; the
  page cannot open windows, downloads, your camera or microphone.
- It is not signed or notarized yet; your system may warn you the first time.
- Several things have been tried only by test programs, not by people: the installers' windows,
  sleep and wake, screen readers, and some graphics cards. If one fails for you, that is useful to know
  (https://github.com/Anyway-Audio/anyway-route/issues).

## Install

Where it is released, the package is called `anyway` (Linux: deb, rpm, pacman), an installer with
choices (macOS), or an installer with features (Windows). The engine comes with it by recommendation,
and may be left out. Removing the app leaves the engine and your routes, and removing the engine
leaves the app. See `docs/packaging/desktop-linux.md`, `windows.md` and `macos.md`, and the table of
what each system has in `docs/packaging/desktop-parity.md`.
