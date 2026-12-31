// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile
import Foundation

/// The screen's lock as the core has it (anyway-route-core's `view::take`, the routing page's
/// rules): Locked, a press looks; Edit, a press plans, and TAKE carries all out at once and
/// locks; Direct, each press switches at once. Nothing is decided here.
struct ScreenLock: @unchecked Sendable {
    private let lock: AnywayRouteMobile.Lock

    /// One of its own: the sample's and the tests'. It is at no engine.
    init() { lock = AnywayRouteMobile.Lock() }

    init(_ lock: AnywayRouteMobile.Lock) { self.lock = lock }

    /// The lock against `view`, for a draw. A view the core did not make (a test's stand-in)
    /// gives the mode alone.
    func state(_ view: ScreenData) -> LockState {
        if let view = view.routeView, let state: LockState = RustScreenData.decode(lock.state(view: view)) {
            return state
        }
        return LockState(mode: Mode(rawValue: lock.mode()) ?? .fallback)
    }

    /// The button let go: it said `word` as it went down, `ago` ago. True: it is a TAKE, to be
    /// carried out (`RouteCore.take`).
    func press(_ word: String, downAgo ago: Duration) -> Bool {
        lock.press(word: word, downAgoMs: Self.ms(ago))
    }

    /// The button held (`Style.holdDirect`): Direct, or locked again out of it. Why not, or "".
    func hold(downAgo ago: Duration) -> String { lock.hold(downAgoMs: Self.ms(ago)) }

    /// A press in Edit, for a core that has no engines (`FakeCore`); what it did, in words.
    func edit(_ view: ScreenData, row: String, col: String) -> String {
        view.routeView.map { lock.edit(view: $0, row: row, col: col) } ?? ""
    }

    /// What the TAKE pressed last has for the phone's ears, given once.
    func earsTaken() -> [EarTaken] { RustScreenData.decode(lock.earsTaken()) ?? [] }

    /// What was not taken, planned again. What to know of it, or "".
    func again(_ view: ScreenData) -> String { view.routeView.map { lock.again(view: $0) } ?? "" }

    func cancel() -> String { lock.cancel() }

    /// What a press means now.
    var mode: Mode { Mode(rawValue: lock.mode()) ?? .fallback }

    /// The app went to the background: a Direct that was held ends.
    func away() { lock.away() }

    /// The `n`th line of the list pressed, from 0.
    func drop(_ n: Int) -> String { lock.dropEdit(n: UInt32(n)) }

    /// The list is open: what was wrong is seen.
    func opened() { lock.opened() }

    /// A device's field is typed in: Direct does not end by itself just then.
    func pressed() { lock.pressed() }

    /// A device's page is opened, and the last one is left: the matrix's own lock stays as it is.
    func pageOpened() { lock.pageOpened() }
    func pageLeft() { lock.pageLeft() }
    /// The lock on a device's page.
    func pageState() -> PageLock? { RustScreenData.decode(lock.pageState()) }
    /// The button pressed there: it said `word` as it went down.
    func pagePress(_ word: String) { lock.pagePress(word: word) }

    /// Once a second, and before a press: whether it has locked by itself.
    func beat() -> Bool { lock.beat() }

    /// The take under way is carried out by nobody (`FakeCore`): the list says it is not done.
    func giveUp() { lock.giveUp() }

    func list() -> LockList? { RustScreenData.decode(lock.list()) }

    private static func ms(_ d: Duration) -> UInt64 {
        let (seconds, attoseconds) = d.components
        return UInt64(max(0, seconds)) * 1000 + UInt64(max(0, attoseconds) / 1_000_000_000_000_000)
    }
}

/// An ear that a TAKE sets: to play `source` (`on`), or to stop playing it.
struct EarTaken: Decodable, Equatable, Sendable {
    let ear: Ear
    let source: ListenSource
    let on: Bool
    let row: String
}

/// What a draw needs of the lock.
struct LockState: Decodable, Equatable, Sendable {
    /// A crossing that is planned, or whose plan does not stand.
    struct Mark: Decodable, Equatable, Sendable {
        enum Kind: String, CoreWord {
            case coming, going, refused, unknown
            static var fallback: Kind { .unknown }
        }
        let row: String
        let col: String
        let kind: Kind
        let words: String
    }

    let mode: Mode
    /// The button's word.
    let word: String
    /// To be said in red before anything else.
    let bad: String
    /// Said when nothing else is.
    let quiet: String
    /// How to begin, where there is nothing at all to say.
    let hint: String
    /// What was found done already, by another's doing: said once.
    let done: String
    /// Edits wait: the button is TAKE, and Cancel is there.
    let planned: Bool
    /// TAKE takes no press.
    let off: Bool
    /// Part of the last take was not taken: the list says which.
    let failed: Bool
    /// The last take can be undone.
    let undo: Bool
    let marks: [Mark]

    /// The mode alone.
    init(mode: Mode) {
        self.mode = mode
        word = mode.rawValue.prefix(1).uppercased() + mode.rawValue.dropFirst()
        (bad, quiet, hint, done) = ("", "", "", "")
        (planned, off, failed, undo) = (false, false, false, false)
        marks = []
    }
}

/// The lock on a device's page: Locked or Edit, never Direct (there is nothing to take there).
struct PageLock: Decodable, Equatable, Sendable {
    let word: String
    /// Its fields can be written in.
    let open: Bool
    /// What a touch on a field says while they cannot.
    let hint: String
}

/// What waits for TAKE, or how the last one went.
struct LockList: Decodable, Equatable, Sendable {
    struct Step: Decodable, Equatable, Sendable {
        let heading: String
        let out: String
        let what: String
        let mark: String
        /// In red, before `after`.
        let red: String
        let after: String
        /// What it brings that nobody planned.
        let also: String
        /// What a press on it does ("Drop: …"); "" when nothing.
        let cancel: String
    }
    let title: String
    let sub: String
    /// "Plan 2 again", or "".
    let again: String
    let steps: [Step]
}
