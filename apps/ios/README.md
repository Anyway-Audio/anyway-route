# Anyway Route for iOS

This folder will hold the iOS app for Anyway Route on phones, written in Swift and SwiftUI.
The first version receives AES67 streams and plays them; sending from the phone
comes later.

- Minimum OS: iOS 17.
- The app calls the `cielo-mobile` crate (`crates/cielo-mobile`) for all
  receiving, timing and statistics. It does not reimplement them.
- Build tooling (Xcode project, bindings to `cielo-mobile`) is to come. No
  generated project files are checked in yet.

## Licence

Copyright (C) 2026 Chase Fiore. Licensed under AGPL-3.0-or-later, like the rest
of this repository; see [LICENSE](../../LICENSE) and the Licence section of the
[top-level README](../../README.md).
