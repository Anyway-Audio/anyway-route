// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

#if DEBUG
import Foundation

/// Debug builds only (compiled out of Release; scripts/check-release.sh shows it is absent):
/// the launch argument `-core-loopback-only YES` holds the real core to 127.0.0.1, for runs on
/// the Simulator against an engine on the Mac's loopback. SAP is not heard, Bonjour does not
/// browse, nothing is searched for on the network, and only a device added by address on
/// 127.0.0.1 is mirrored: nothing of the network around the Mac reaches the screen. The
/// Simulator never runs the real core without it (the unit tests' real cores are held too).
enum LoopbackOnly {
    /// The launch argument (and its UserDefaults key). Longer than 15 bytes, so that Swift
    /// keeps it as a C string in the binary, where the Release check looks for it.
    static let argument = "core-loopback-only"
    static let host = "127.0.0.1"
    /// What a device added at another host gets instead of being mirrored.
    static let refused = "Not added: this debug run is held to 127.0.0.1."

    static func asked(_ defaults: UserDefaults = .standard) -> Bool {
        defaults.bool(forKey: argument)
    }
}
#endif
