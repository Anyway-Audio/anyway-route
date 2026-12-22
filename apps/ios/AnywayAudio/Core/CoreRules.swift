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

    /// What `event` does to listening that is `life` (pause, resume, stop, and the words).
    static func listenStep(_ life: ListenLife, _ event: ListenEvent) -> ListenStep {
        let rustLife: AnywayRouteMobile.ListenLife = switch life {
        case .idle: .idle
        case .playing: .playing
        case .paused: .paused
        }
        let rustEvent: AnywayRouteMobile.ListenEvent = switch event {
        case .interruptionBegan: .interruptionBegan
        case .interruptionEnded(let resume): .interruptionEnded(shouldResume: resume)
        case .outputGone: .outputGone
        case .mediaReset: .mediaReset
        case .background: .background
        case .foreground: .foreground
        case .picked: .picked
        }
        let s = AnywayRouteMobile.listenStep(life: rustLife, event: rustEvent)
        let action: ListenStep.Action = switch s.action {
        case .nothing: .nothing
        case .pause: .pause
        case .resume: .resume
        case .forget: .forget
        case .stop: .stop
        }
        return ListenStep(action: action, words: s.words, refresh: s.refresh)
    }

    /// An engine's pairing code as the core reads it: its name and addresses; nil when it is
    /// not one.
    static func engineCode(_ text: String) -> (name: String, addresses: [String])? {
        guard let c = try? AnywayRouteMobile.engineCode(text: text) else { return nil }
        return (c.name, c.addresses)
    }
}
