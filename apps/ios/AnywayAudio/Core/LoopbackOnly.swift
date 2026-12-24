// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

#if DEBUG
import Foundation

/// Debug builds only (compiled out of Release; scripts/check-release.sh shows it is absent):
/// the launch argument `-core-loopback-only YES` holds the real core to 127.0.0.1, for runs on
/// the Simulator against an engine on the Mac's loopback. The hold is the core's
/// (`CoreConfig.loopbackOnly`): SAP is not heard, nothing is searched for, nothing an engine
/// lists is mirrored, only an address on loopback is added or connected to, and pairing is
/// refused; the app does not browse with Bonjour or search on a network change either.
/// Nothing of the network around the Mac reaches the screen. The Simulator never runs the real
/// core without it (the test hosts and the tests' own real cores are held too).
enum LoopbackOnly {
    /// The launch argument (and its UserDefaults key). Longer than 15 bytes, so that Swift
    /// keeps it as a C string in the binary, where the Release check looks for it.
    static let argument = "core-loopback-only"
    static let host = "127.0.0.1"

    static func asked(_ defaults: UserDefaults = .standard) -> Bool {
        defaults.bool(forKey: argument)
    }
}
#endif
