// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile

/// The routing model's rules, from the core (anyway-route-core's `view`, one copy for the
/// phone, the desktop and the routing page): the app only shows what they give.
enum CoreRules {
    /// A name as shown: the whole name, or "(no name)" when it is blank.
    static func displayName(_ name: String) -> String {
        AnywayRouteMobile.displayName(name: name)
    }

    static func listenFirst(_ channel: UInt16) -> [UInt16] {
        AnywayRouteMobile.listenFirst(channel: channel).channels
    }

    static func listenAdd(_ channels: [UInt16], _ channel: UInt16) -> [UInt16] {
        AnywayRouteMobile.listenAdd(selection: .init(channels: channels), channel: channel).channels
    }

    static func listenRemoveSecond(_ channels: [UInt16]) -> [UInt16] {
        AnywayRouteMobile.listenRemoveSecond(selection: .init(channels: channels)).channels
    }

    static func listenIsDualMono(_ channels: [UInt16]) -> Bool {
        AnywayRouteMobile.listenIsDualMono(selection: .init(channels: channels))
    }

    /// An engine's pairing code as the core reads it: its name and addresses; nil when it is
    /// not one.
    static func engineCode(_ text: String) -> (name: String, addresses: [String])? {
        guard let c = try? AnywayRouteMobile.engineCode(text: text) else { return nil }
        return (c.name, c.addresses)
    }

    static func listenValid(_ channels: [UInt16], channelCount: UInt16) -> Bool {
        AnywayRouteMobile.listenValid(selection: .init(channels: channels), channelCount: channelCount)
    }
}
