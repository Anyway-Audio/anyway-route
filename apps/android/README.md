# Anyway Route for Android

This folder will hold the Android app for Anyway Route on phones, written in Kotlin.
The first version receives AES67 streams and plays them; sending from the phone
comes later. The MVP is unicast only: no multicast discovery (no SAP or mDNS
browsing), and packet-timed only: the phone does not run PTP.

- Minimum OS: Android API 27 (Android 8.1).
- The app calls the `anyway-route-mobile` crate (`crates/anyway-route-mobile`) for all
  receiving, timing and statistics. It does not reimplement them.
- Build tooling (Gradle project, bindings to `anyway-route-mobile`) is to come. No
  generated project files are checked in yet.

## Licence

Copyright (C) 2026 Chase Fiore. Licensed under AGPL-3.0-or-later, like the rest
of this repository; see [LICENSE](../../LICENSE) and the Licence section of the
[top-level README](../../README.md).
