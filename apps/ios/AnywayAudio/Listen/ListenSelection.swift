// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

/// The channels of a stream being listened to: one channel plays in both outputs (dual mono)
/// until a second is chosen, which makes it stereo (first left, second right).
struct ListenSelection: Equatable, Sendable {
    private(set) var channels: [UInt16]

    var isDualMono: Bool { channels.count == 1 }

    init(first: UInt16) {
        channels = [first]
    }

    /// Chooses the right channel; a channel already left is ignored, a new one replaces the right.
    mutating func add(_ channel: UInt16) {
        guard channel != channels[0] else { return }
        channels = [channels[0], channel]
    }

    mutating func removeSecond() {
        channels = [channels[0]]
    }
}
