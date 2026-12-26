// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile
import Foundation

/// What the screens ask of the core. The Rust core (anyway-route-mobile) and the fake core used
/// before it exists both answer it, so no screen knows which one it talks to.

enum DeviceKind: Sendable, Equatable { case engine, aes70, dante }

enum Health: Sendable, Equatable { case fine, attention, unknown }

struct DeviceRow: Identifiable, Sendable, Equatable {
    let id: String
    /// As the network gives it.
    let name: String
    /// As shown (the core's rule): what the list shows.
    let displayName: String
    let kind: DeviceKind
    let health: Health
    let clockRole: String
    let clockState: String
    let reachable: Bool
    /// It is reachable and answers what it is asked, if only now and then.
    let answers: Bool
    /// What is shown of it is old, though it is reachable: the core's line that says so, "Not
    /// answering. Shown as of 14:05."; nil when it is as it is now.
    let old: String?

    /// `displayName` from the core's rule when not given (the fake core); it answers when it is
    /// reachable, unless said otherwise.
    init(id: String, name: String, displayName: String? = nil, kind: DeviceKind, health: Health,
         clockRole: String, clockState: String, reachable: Bool, answers: Bool? = nil, old: String? = nil) {
        self.id = id
        self.name = name
        self.displayName = displayName ?? CoreRules.displayName(name)
        self.kind = kind
        self.health = health
        self.clockRole = clockRole
        self.clockState = clockState
        self.reachable = reachable
        self.answers = answers ?? reachable
        self.old = old
    }

    /// Connected, answering, and shown as it is now.
    var live: Bool { reachable && answers && old == nil }
}

struct StreamRow: Identifiable, Sendable, Equatable {
    let id: String
    let name: String
    /// As shown (the core's rule).
    let displayName: String
    let origin: String
    let format: String
    let channels: UInt16
    /// Not to be listened to: from the list kept from the last run (not seen since the app
    /// started), or no longer sent (its engine no longer answers); one no longer sent goes after
    /// a while.
    let stale: Bool
    /// A send switched off on an engine that answers: shown as off, not listened to.
    let off: Bool

    init(id: String, name: String, displayName: String? = nil, origin: String, format: String, channels: UInt16,
         stale: Bool = false, off: Bool = false) {
        self.id = id
        self.name = name
        self.displayName = displayName ?? CoreRules.displayName(name)
        self.origin = origin
        self.format = format
        self.channels = channels
        self.stale = stale
        self.off = off
    }
}

/// What the listener reports, in Anyway Route's names.
struct ListenStats: Sendable, Equatable {
    let state: String
    let received, lost, late, duplicated, reordered, dropouts, underrunFrames, resyncs: UInt64
    let jitterMs, longestDropoutMs, delayMs, marginMs, rateCorrectionPpm: Double
    /// Nothing has arrived since the listening began, a few seconds or more ago.
    var unheard = false
}

/// One of the phone's two Listen columns: L plays in the left ear, R in the right.
enum Ear: String, Sendable, Hashable, Codable { case left, right }

/// One send channel of one stream, as an ear plays it (`stream` is a `StreamRow.id`).
struct ListenSource: Hashable, Sendable, Codable {
    let stream: String
    let channel: UInt16
}

/// What each ear plays: two independent mono receives; an empty ear is silent. Changed only by
/// the core's rules (ListenPatch.swift).
struct ListenPatch: Equatable, Sendable {
    var left: ListenSource?
    var right: ListenSource?

    var isEmpty: Bool { left == nil && right == nil }
}

/// How the two ears are kept in step, as the core reports it.
enum ListenTiming: Equatable, Sendable {
    /// Nothing patched.
    case silent
    /// One ear patched.
    case oneEar
    /// One stream on both ears: the same samples.
    case oneStream
    /// Two streams aligned by RTP timestamp (both name one media clock).
    case sharedClock
    /// Two streams played as they arrive, and why.
    case byArrival(String)
}

/// One ear: what it plays and what its receive measures (both ears carry the same stats when
/// they play one stream).
struct ListenEarReport: Equatable, Sendable {
    let ear: Ear
    let source: ListenSource
    let stats: ListenStats
}

struct ListenReport: Equatable, Sendable {
    let left: ListenEarReport?
    let right: ListenEarReport?
    let timing: ListenTiming
}

enum CoreError: Error, Equatable {
    case refused(String)
    case unreachable
    case notFound
}

protocol CoreObserver: AnyObject, Sendable {
    func coreChanged()
}

/// The routing view of the devices as they stood when it was made: what the screens draw, as
/// the core decides it.
protocol ScreenData: Sendable {
    /// The names, blocks and routes behind `rows` and `columns`.
    func matrix() -> Matrix?
    func rows(folds: Set<String>) -> [DrawnRow]
    func columns(folds: Set<String>) -> [DrawnColumn]
    /// Whether anything is on, and any problem, among the crossings of `rows` and `cols`.
    func summary(rows: [String], cols: [String]) -> Summary
    /// The view of one device.
    func focus(_ device: String) -> ScreenData
    func trace(_ from: TraceFrom) -> TraceView?
    func tree(_ o: TreeOptions) -> Tree?
    /// What a tap on `target` means in `mode`; nothing is done.
    func tap(_ mode: Mode, _ target: Target) -> Tap
    /// The crossing in words; nil when its row or column is no longer there.
    func crossing(_ mode: Mode, row: String, col: String) -> Crossing?
    func alerts() -> [AlertItem]
    func devicePage(_ id: String) -> DevicePage?
    /// What to offer while a location is typed for device `except`.
    func suggest(except: String, typed: String) -> [Suggestion]
    /// The near-duplicate question for what is typed; nil when there is none to ask.
    func question(except: String, typed: String) -> Question?
    /// Whose each row and column is: what says a crossing is a device's own, a compare a cell.
    func owners() -> Owners
    /// The matrix's devices, each once, as "From here" offers them.
    func devices() -> [Listed]
    /// Why device `id` has no page; nil when it has one.
    func noPage(_ id: String) -> NoPage?
    /// The core's own view behind it, which the lock is judged against; nil: not the core's.
    var routeView: RouteView? { get }
}

extension ScreenData {
    var routeView: RouteView? { nil }
}

protocol RouteCore: AnyObject, Sendable {
    /// The view of the devices now.
    func screen() -> ScreenData
    /// Does what a tap on `target` means in `mode`. Waits for an engine: not on the main thread.
    func act(_ mode: Mode, _ target: Target) throws(CoreError) -> Acted
    /// As `act`, with the state the person wants the crossing in, as they saw it: planned to
    /// stand so, not toggled; nothing when it already does. Not on the main thread.
    func act(_ mode: Mode, _ target: Target, on: Bool) throws(CoreError) -> Acted
    /// The screen's lock: its button, its marks and what waits for TAKE.
    var screenLock: ScreenLock { get }
    /// Carries out the take under way (`ScreenLock.press` said the press was one), on every engine
    /// at once. Waits for all of them: not on the main thread.
    func take()
    /// The phone's link in a word.
    func linkWord() -> String
    /// The phone's link as the header and its panel show it: the state, the header's word, what
    /// VoiceOver says of it, the panel's title and its rows. The core's (shared with the page);
    /// until it lands, `LinkSummary.standIn`.
    func linkSummary() -> LinkSummary
    /// Whose each device is, and why one is not connected when the rule keeps it away.
    func trust() -> [DeviceTrust]
    /// Device `device` as it is now, for the question before an act on it: its name and address
    /// are what the question shows, and the act is given it back. nil: no such row.
    func shownDevice(device: String) -> Shown?
    /// Device `device` as it is saved, for the question before "Forget" (while another answers
    /// there, the saved one's name). nil: no such row.
    func savedDevice(device: String) -> Shown?
    /// "Add as mine": the device the person read about (`shownDevice`) becomes their own, saved
    /// with which device it is. Refused, nothing done and the core's line, when another device or
    /// another address is there by now.
    func addAsMine(shown: Shown) throws(CoreError)
    /// Whether changes to device `device` wait for the person's yes: it says no device ID, and
    /// none was given on the connection up now.
    func needsYes(device: String) -> Bool
    /// "Allow changes": the person said yes to who answers at device `shown` (`shownDevice`),
    /// one that says no device ID, for the connection it was read on. Refused when what answers
    /// is not what was read.
    func allowChanges(shown: Shown) throws(CoreError)
    /// "Use this one": the other device that answers where one the person added did
    /// (`otherDevice`) is saved in its place. Refused when it is a third by now.
    func useThisOne(shown: Shown) throws(CoreError)
    /// "Forget": the device the person read about (`savedDevice`) is theirs no more; its pairing
    /// keys go too. Refused for one only found, or when another is saved there.
    func forget(shown: Shown) throws(CoreError)
    /// When another device answers where one the person added did: both names. nil otherwise.
    func otherDevice(device: String) -> OtherDevice?
    /// What is to be said on a device's own row (the core's lines); nil: nothing.
    func deviceNote(device: String) -> String?
    /// How the two ears are timed, in a sentence; "" with fewer than two.
    func listenNote() -> String
    /// The three edits wait for the engine: not on the main thread.
    func setName(device: String, name: String) throws(CoreError)
    func setLocation(device: String, text: String) throws(CoreError)
    /// Output (`output` true) or input `index`, from 1.
    func setPortName(device: String, output: Bool, index: UInt16, name: String) throws(CoreError)
    /// Every device, in the core's order (by the name shown).
    func devices() -> [DeviceRow]
    /// The line for the foot of the device list when the engines found more devices than the
    /// app follows; nil when every one that may be followed is.
    func devicesNote() -> String?
    /// Mirrors a device **the person chose** (typed its address): theirs from then on, saved
    /// once reached. Never for one the app only heard of: that is `foundNearby`.
    /// The core's line to show: what is taken for an address that has not answered yet; nil:
    /// nothing to say.
    @discardableResult
    func addAddress(host: String, port: UInt16) -> String?
    /// The app's own Bonjour browse heard a device called `name` at `host`:`port` (an address
    /// written out). Nobody chose it: the core holds it to the rule for what an engine lists
    /// (on one of the phone's own subnets, one limit of 64 with those, never saved) and drops
    /// it a minute after it was last heard, so it is called again for each one still heard, at
    /// least every 30 s.
    func foundNearby(host: String, port: UInt16, name: String)
    /// Looks for engines with no Bonjour (anyway.local, then the phone's subnet); nothing while
    /// a search is under way. The observer is told as engines are found and when it ends.
    func search()
    func isSearching() -> Bool
    /// The engine a code leads to, asked its name: it **connects**, so only at the person's word
    /// (for a link, once they said Connect to what the code itself says). Nothing is saved.
    /// Blocks: not on the main thread.
    func askEngine(code: String) throws(CoreError) -> Shown
    /// Pairs with the engine the person read about (`askEngine`): asked once more, then theirs,
    /// saved. Its id. Blocks: not on the main thread.
    /// Where another device is saved at that address (`pairReplaces`), refused unless
    /// `replaces` is that one as the person read it, beside the new one's name.
    func pair(shown: Shown, replaces: Shown?) throws(CoreError) -> String
    /// The device saved where pairing with `shown` would put it, which the question must name;
    /// nil when none, or the same.
    func pairReplaces(shown: Shown) -> Shown?
    /// Whether the app offers Forget for device `device` (one kept from an old list too).
    func canForget(device: String) -> Bool
    func streams() -> [StreamRow]
    /// Plays what the patch names in each ear. A patch that cannot be played changes nothing;
    /// an ear that fails to start is cleared and the other plays on (the error names the ear).
    func setListen(_ patch: ListenPatch) throws(CoreError)
    /// The patch last set, less any ear whose stream is no longer received.
    func listenPatch() -> ListenPatch
    /// What each ear measures and how they are kept in step; nil when both ears are silent.
    func listenReport() -> ListenReport?
    /// Silences both ears (cutting short a setListen under way first).
    func stop()
    /// Cuts short a setListen under way on another thread (it throws refused). Returns at once:
    /// for the main thread, when a newer pick replaces one still starting.
    func interrupt()
    func exportFiles() throws(CoreError) -> [URL]
    /// The phone's audio session is had (true) or was taken or let go (false).
    func setAudioActive(_ active: Bool)
    /// The network may have changed (back in the foreground): SAP is joined again on the
    /// phone's interface now. Waits for the browse before to end: not on the main thread.
    func networkChanged()
    func setObserver(_ observer: CoreObserver?)
}

extension RouteCore {
    /// Until the core gives its own (one function shared with the page): the stand-in rule, from
    /// the devices and the search.
    func linkSummary() -> LinkSummary {
        LinkSummary.standIn(devices(), searching: isSearching(), trust: trust())
    }

    /// A core with no lock of its own (the tests' stand-ins): one at no engine, asked for once.
    var screenLock: ScreenLock { ScreenLock() }
    func take() {}

    /// A core that judges no device (the tests' stand-ins) gives no reasons.
    func trust() -> [DeviceTrust] { [] }

    /// A core with no trust of its own (the tests' stand-ins): each device as its row says, and
    /// nothing to add, use or forget.
    func shownDevice(device: String) -> Shown? {
        devices().first { $0.id == device }.map { Shown(id: $0.id, address: $0.id, deviceId: "", name: $0.name) }
    }
    func savedDevice(device: String) -> Shown? { shownDevice(device: device) }
    func addAsMine(shown: Shown) throws(CoreError) {}
    func needsYes(device: String) -> Bool { false }
    func allowChanges(shown: Shown) throws(CoreError) {}
    func useThisOne(shown: Shown) throws(CoreError) { throw .notFound }
    func forget(shown: Shown) throws(CoreError) { throw .notFound }
    func otherDevice(device: String) -> OtherDevice? { nil }
    func deviceNote(device: String) -> String? { nil }
    func pairReplaces(shown: Shown) -> Shown? { nil }
    func canForget(device: String) -> Bool { trust().first { $0.id == device }?.own ?? false }

    /// A core whose listen never waits has nothing to cut short.
    func interrupt() {}
    /// A core with no SAP has nothing to join again.
    func networkChanged() {}

    /// A core that follows every device found (the tests' stand-ins) has no note.
    func devicesNote() -> String? { nil }

    /// A core with no wanted state (the tests' stand-ins) acts as a tap does.
    func act(_ mode: Mode, _ target: Target, on: Bool) throws(CoreError) -> Acted {
        try act(mode, target)
    }
}

/// How many of the devices known the phone reaches, as the header's sign shows it.
enum LinkState: Sendable, Equatable {
    /// Every device known is reachable and answers.
    case live
    /// Some are, not all.
    case degraded
    /// None of those known is.
    case lost
    /// None known yet, and a search is under way.
    case searching
    /// None known.
    case none
}

/// Whose a device is, and why it is not connected when the rule keeps it away (the core's).
struct DeviceTrust: Sendable, Equatable {
    let id: String
    /// The person added or paired with it: connected to on any network.
    let own: Bool
    /// The core's words, only when the rule keeps it away; nil for one simply switched off.
    let reason: String?
    /// "Add as mine" and the line under it, in the core's words; nil for the person's own.
    var add: String? = nil
    var addLine: String? = nil
    /// Where the phone reaches it (`address:port`): shown with its name wherever it is offered.
    var address: String? = nil
}

/// A device as the person reads about it before they act on it (the core's `ShownDevice`):
/// what they say yes to, given back to the act as it is.
struct Shown: Sendable, Equatable, Hashable {
    /// Its row.
    let id: String
    /// Where it answers, `address:port`; "" when not known.
    let address: String
    /// Its device ID, 32 hex digits; "" when it says none.
    let deviceId: String
    /// Its name, to show (short and isolated) in the question.
    let name: String
    /// The connection it was read on (0: none): a yes to one that says no device ID holds for
    /// that connection only.
    var connection: UInt64 = 0
}

/// Another device that answers where one the person added did (the core's).
struct OtherDevice: Sendable, Equatable {
    /// The one that answers now.
    let name: String
    /// The one that did.
    let was: String
}

/// One device of the link's panel.
struct LinkRow: Identifiable, Sendable, Equatable {
    let id: String
    let name: String
    /// Its state in words: "Live", "Not reachable since 18:42", "Not answering. Shown as of 14:05."
    let words: String
    /// Live: the panel marks every other.
    let reachable: Bool
    /// Why it is not connected, only when the rule keeps it away (the core's words).
    var reason: String? = nil
    /// "Add as mine" and its line, for one not the person's own (the core's words).
    var add: String? = nil
    var addLine: String? = nil
    /// Where the phone reaches it (the core's): a name is the device's to claim, this is not.
    var address: String? = nil
}

/// The phone's link: the header's sign and word, and the panel it slides out. The shape of the
/// core's function (shared with the page), so that the real one drops in.
struct LinkSummary: Sendable, Equatable {
    let state: LinkState
    /// The header's word: "Live", "Lost", "No answer", "Searching", "No devices".
    let header: String
    /// What VoiceOver says of the header: "Live, all 4 devices".
    let label: String
    /// The panel's title: "3 of 4 live".
    let title: String
    /// Missing ones first.
    let rows: [LinkRow]

    /// The header's sign, one shape for each meaning so that it reads without colour: a dot when
    /// all is well (or nothing is known yet), a cross where a device is missing.
    enum Sign: Equatable { case dot, cross }
    var sign: Sign {
        switch state {
        case .degraded, .lost: .cross
        case .live, .searching, .none: .dot
        }
    }

    static let empty = LinkSummary(state: .none, header: "No devices", label: "No devices", title: "", rows: [])

    /// The stand-in for the core's rule, until it lands (and for the tests' cores): from the
    /// devices, the search and when each missing one was last reached (`since`, by id).
    static func standIn(_ devices: [DeviceRow], searching: Bool, since: [String: String] = [:],
                        trust: [DeviceTrust] = []) -> LinkSummary {
        let judged = Dictionary(trust.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        let total = devices.count
        let live = devices.filter(\.live).count
        guard total > 0 else {
            let word = searching ? "Searching" : "No devices"
            return LinkSummary(state: searching ? .searching : .none, header: word, label: word, title: "", rows: [])
        }
        // One that answers only now and then answers: the link is not lost for it.
        let answers = devices.contains(where: \.answers)
        let state: LinkState = live == total ? .live : answers ? .degraded : .lost
        // Connected all the same: not lost, but nothing of them is known now.
        let silent = state == .lost && devices.contains(where: \.reachable)
        let one = total == 1 ? "device" : "devices"
        let label = switch state {
        case .live: "Live, all \(total) \(one)"
        case .lost where silent: "No answer, 0 of \(total) \(one) live. Shows the devices."
        case .lost: "Lost, 0 of \(total) \(one) live. Shows the devices."
        default: "Degraded, \(live) of \(total) \(one) live. Shows the devices."
        }
        let missing = devices.filter { !$0.reachable }.map { d in
            LinkRow(id: d.id, name: d.displayName,
                    words: since[d.id].map { "Not reachable since \($0)" } ?? "Not reachable", reachable: false,
                    reason: judged[d.id]?.reason, add: judged[d.id]?.add, addLine: judged[d.id]?.addLine,
                    address: judged[d.id]?.address)
        }
        // Connected, and what is shown of them is old: the core's line says so.
        let old = devices.filter { $0.reachable && !$0.live }.map { d in
            LinkRow(id: d.id, name: d.displayName, words: d.old ?? "No answer", reachable: false,
                    add: judged[d.id]?.add, addLine: judged[d.id]?.addLine, address: judged[d.id]?.address)
        }
        let reached = devices.filter(\.live).map {
            LinkRow(id: $0.id, name: $0.displayName, words: "Live", reachable: true,
                    add: judged[$0.id]?.add, addLine: judged[$0.id]?.addLine, address: judged[$0.id]?.address)
        }
        return LinkSummary(state: state, header: silent ? "No answer" : state == .lost ? "Lost" : "Live",
                           label: label, title: "\(live) of \(total) live", rows: missing + old + reached)
    }
}
