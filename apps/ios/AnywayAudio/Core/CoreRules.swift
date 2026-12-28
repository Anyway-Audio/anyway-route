// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile

/// The routing model's rules, from the core (anyway-route-core's `view`, one copy for the
/// phone, the desktop and the routing page): the app only shows what they give.
enum CoreRules {
    /// A name as shown: the whole name, or "(no name)" when it is blank.
    /// A name where it asks for trust: short, and isolated (the core's `short_name`).
    static func shortName(_ name: String) -> String {
        AnywayRouteMobile.shortName(name: name)
    }

    static func displayName(_ name: String) -> String {
        AnywayRouteMobile.displayName(name: name)
    }

    /// The app's own sentences: nothing was sent, since the device did not answer; it is not listed
    /// any more; a question did not come on the screen; a code is no engine's.
    static let noAnswer = AnywayRouteMobile.appWords().noAnswer
    static let gone = AnywayRouteMobile.appWords().gone
    static let notAsked = AnywayRouteMobile.appWords().notAsked
    static let notOurCode = AnywayRouteMobile.appWords().notOurCode

    /// What is said of an act that was not done.
    static func words(_ error: CoreError) -> String {
        switch error {
        case .refused(let why): why
        case .unreachable: noAnswer
        case .notFound: gone
        }
    }

    /// How every screen opens.
    static func lockDefault() -> Mode {
        Mode(rawValue: AnywayRouteMobile.lockDefault()) ?? Mode.fallback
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

    /// How long a crossing or a line must have stood where it is before a press on it acts.
    static let pressSettle: Duration = .milliseconds(Int64(AnywayRouteMobile.pressSettleMs()))

    /// What a press held back says.
    static let pressMoved = AnywayRouteMobile.pressMoved()

    /// What moved on screen from `before` to `after`, the scroll kept on `anchor`.
    static func moved(_ before: [String], _ after: [String], anchor: String?) -> [String] {
        AnywayRouteMobile.movedKeys(before: before, after: after, anchor: anchor)
    }

    /// What `event` does to listening that is `life` (pause, resume, stop, and the words);
    /// `pausedFor`: how long the pause has lasted (a long one is not resumed by itself).
    static func listenStep(_ life: ListenLife, _ event: ListenEvent, pausedFor: Duration = .zero) -> ListenStep {
        let rustLife: AnywayRouteMobile.ListenLife = switch life {
        case .idle: .idle
        case .playing: .playing
        case .paused: .paused
        }
        let rustEvent: AnywayRouteMobile.ListenEvent = switch event {
        case .interruptionBegan: .interruptionBegan
        case .interruptionEnded(let resume):
            .interruptionEnded(shouldResume: resume, pausedMs: Self.milliseconds(pausedFor))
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

    /// A duration in whole milliseconds, none below zero.
    private static func milliseconds(_ d: Duration) -> UInt64 {
        let (seconds, attoseconds) = d.components
        guard seconds >= 0 else { return 0 }
        return UInt64(seconds) * 1000 + UInt64(attoseconds / 1_000_000_000_000_000)
    }

    /// An engine's pairing code as the core reads it: its name and addresses; nil when it is
    /// not one.
    /// The Connect question's lines (the core's `connect_lines`).
    static func connectLines(codeName: String, addresses: [String], shown: Shown?, replaces: Shown?) -> [String] {
        AnywayRouteMobile.connectLines(codeName: codeName, addresses: addresses, shown: shown?.rust, replaces: replaces?.rust)
    }

    /// What a question shows of a device as it answered (the core's `shown_lines`).
    static func shownLines(_ shown: Shown) -> [String] {
        AnywayRouteMobile.shownLines(shown: shown.rust)
    }

    static func engineCode(_ text: String) -> (name: String, addresses: [String])? {
        guard let c = try? AnywayRouteMobile.engineCode(text: text) else { return nil }
        return (c.name, c.addresses)
    }
}
