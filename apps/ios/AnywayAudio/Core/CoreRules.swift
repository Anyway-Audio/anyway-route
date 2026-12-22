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

    /// How the phone's screen opens.
    static func lockDefault() -> Mode {
        Mode(rawValue: AnywayRouteMobile.lockDefault(screen: "phone")) ?? Mode.fallback
    }

    /// That ear plays `source` (nil or channel 0: silent); the other ear is kept.
    static func listenSet(_ patch: ListenPatch, _ ear: Ear, _ source: ListenSource?) -> ListenPatch {
        ListenPatch(AnywayRouteMobile.listenSet(patch: patch.rust, ear: ear.rust, source: source?.rust))
    }

    /// `source` on that ear, or silent if the ear already plays exactly it.
    static func listenToggle(_ patch: ListenPatch, _ ear: Ear, _ source: ListenSource) -> ListenPatch {
        ListenPatch(AnywayRouteMobile.listenToggle(patch: patch.rust, ear: ear.rust, source: source.rust))
    }

    /// A tap that wants `source` on `ear` (`on`) or not, as the person saw it: on, the ear
    /// plays it; off, it goes silent only while it plays exactly `source`.
    static func listenWant(_ patch: ListenPatch, _ ear: Ear, _ source: ListenSource, on: Bool) -> ListenPatch {
        ListenPatch(AnywayRouteMobile.listenWant(patch: patch.rust, ear: ear.rust, source: source.rust, on: on))
    }

    /// An engine's pairing code as the core reads it: its name and addresses; nil when it is
    /// not one.
    static func engineCode(_ text: String) -> (name: String, addresses: [String])? {
        guard let c = try? AnywayRouteMobile.engineCode(text: text) else { return nil }
        return (c.name, c.addresses)
    }
}
