// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

/// The channels of a stream being listened to, as the core's listen rules make them
/// ([`CoreRules`]): one channel plays in both outputs (dual mono) until a second is chosen,
/// which makes it stereo (first left, second right).
struct ListenSelection: Equatable, Sendable {
    private(set) var channels: [UInt16]

    var isDualMono: Bool { CoreRules.listenIsDualMono(channels) }

    init(first: UInt16) {
        channels = CoreRules.listenFirst(first)
    }

    mutating func add(_ channel: UInt16) {
        channels = CoreRules.listenAdd(channels, channel)
    }

    mutating func removeSecond() {
        channels = CoreRules.listenRemoveSecond(channels)
    }
}
