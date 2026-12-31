// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Observation
import SwiftUI

/// The devices the core sees, and how one is added: a search, a code, an address.
@Observable @MainActor
final class DevicesModel {
    private let core: RouteCore
    private(set) var rows: [DeviceRow] = []
    /// The core's line for the foot of the list (more devices found than are followed); nil:
    /// none.
    private(set) var note: String?
    /// Why the last code did not connect, in one line; nil after one that did.
    var lastProblem: String?

    init(core: RouteCore, changes: CoreChanges? = nil) {
        self.core = core
        changes?.add { [weak self] in self?.refresh() }
        refresh()
    }

    func refresh() {
        rows = core.devices()
        note = core.devicesNote()
        let ended = searching && !core.isSearching()
        searching = core.isSearching()
        if ended { lastSearch = wall() }
        // A network change while it ran: the search was of the network before.
        if ended && owed { searchIfNothingReachable(gapped: false) }
    }

    /// Why the address typed was not added (the core's line); nil: it was.
    private(set) var addedLine: String?

    /// No device is known, silent ones included: the start screen stands in the matrix's place.
    var noneKnown: Bool { rows.isEmpty }
    /// The system refused the local network (the browser's word, never guessed), and the app
    /// is active: while the system's question is up it is not, and the word is held.
    var accessDenied: Bool {
        get { refused && active }
        set { refused = newValue }
    }
    private var refused = false
    private var active = true

    /// The scene is active, or not. On the return a refusal held is dropped and the network
    /// browsed anew: it shows only if it comes back (also after access given in Settings).
    func sceneActive(_ now: Bool) {
        if now, !active, refused {
            refused = false
            browseAgain()
        }
        active = now
    }
    /// When the last search ended.
    private(set) var lastSearch: Date?
    /// The phone's own network and address, as the start screen says it.
    var network = LocalNetwork.words(kind: nil, address: nil)
    /// The header's word over the start screen; nil: the link's own.
    var startWord: String? {
        guard noneKnown else { return nil }
        if accessDenied { return "No access" }
        return searching ? "Looking" : nil
    }
    /// Starts Bonjour anew, for access given while the app was away.
    var browseAgain: () -> Void = {}
    /// The time of day (tests set their own).
    var wall: () -> Date = { Date() }

    /// A search for engines with no Bonjour is under way.
    private(set) var searching = false

    /// Looks for engines with no Bonjour (anyway.local, then the phone's subnet).
    func search() {
        // Whatever search was owed, this one makes it.
        owed = false
        core.search()
        searching = core.isSearching()
        // One that was over before it could be seen under way.
        if !searching { lastSearch = wall() }
    }

    /// Said of a code that came while an engine was being asked: it is not offered, so that a
    /// yes cannot go to another than the one asked about.
    static let busy = "Not offered: another engine is being asked. Open it again in a moment"
    /// Said when a scan was closed before its engine answered.
    static let scanGone = "Not asked: the scan was closed before the engine answered"
    /// The Connect question is on screen (the alert's own state: SwiftUI sets it false as it
    /// closes, after its button's action).
    var questionUp = false {
        didSet { if oldValue && !questionUp { questionGone() } }
    }
    /// The gap after a question has gone before the next is raised.
    static let questionGap: Duration = .milliseconds(600)
    /// A question about what answered, to raise once the one on screen has gone.
    private var nextQuestion: OfferedCode?
    /// When the last question went from the screen.
    private var goneAt: ContinuousClock.Instant?
    /// An engine is being asked or paired with: one request at a time.
    private var busy = false
    /// The scan whose engine is being asked was closed.
    private var scanGoneWhileAsked = false

    /// The scan sheet closed: an answer that comes after is dropped.
    func scanClosed() { if busy { scanGoneWhileAsked = true } }

    /// The devices menu was left: the line after an address was typed goes.
    func menuLeft() { addedLine = nil }

    /// A sheet or another question is on screen (the screen says so): no question is raised
    /// over it (iOS would not show it); one waits until it has gone.
    var covered = false {
        didSet { if oldValue && !covered { coverGone() } }
    }
    /// Whether an alert is on screen now (the app looks at its windows; tests set their own).
    var alertOnScreen: () -> Bool = { OnScreen.alertShown() }
    /// How long a question raised has to be on screen before it is taken back.
    static let shownWithin: Duration = .seconds(2)
    /// Said when a question raised did not come on screen: it was taken back, nothing asked.
    static let notShown = "Not asked: the question could not be shown. Open the code again"

    /// Raises question `o` now, or once nothing covers the screen; taken back, with a line,
    /// when it is not on screen `shownWithin` later.
    private func raise(_ o: OfferedCode) {
        guard !covered else {
            nextQuestion = o
            return
        }
        offered = o
        questionUp = true
        later(Self.shownWithin) { [weak self] in self?.checkShown(o) }
    }

    /// Question `o` was raised `shownWithin` ago: when it is not on screen, the state goes
    /// back (nothing waits on it), and the status line says so.
    private func checkShown(_ o: OfferedCode) {
        guard offered == o, questionUp, !alertOnScreen() else { return }
        offered = nil
        questionUp = false
        lastProblem = Self.notShown
    }

    /// What covered the screen has gone: the question waiting comes after a gap.
    private func coverGone() {
        guard nextQuestion != nil else { return }
        goneAt = now()
        later(Self.questionGap) { [weak self] in self?.raiseWaiting() }
    }

    /// Raises question `o` once the one on screen has gone, and a gap after.
    private func raiseWhenClear(_ o: OfferedCode) {
        if questionUp {
            nextQuestion = o
            return
        }
        let since = goneAt.map { now() - $0 } ?? Self.questionGap
        guard since < Self.questionGap else { return raise(o) }
        nextQuestion = o
        later(Self.questionGap - since) { [weak self] in self?.raiseWaiting() }
    }

    private func raiseWaiting() {
        guard let w = nextQuestion, !questionUp, offered == nil, !covered else { return }
        nextQuestion = nil
        raise(w)
    }

    /// The question went from the screen (answered or not): the one waiting comes after a gap.
    private func questionGone() {
        offered = nil
        goneAt = now()
        if nextQuestion != nil {
            later(Self.questionGap) { [weak self] in self?.raiseWaiting() }
        }
    }

    /// Whether a new request may be taken: none under way, and no question on screen or
    /// waiting to be raised.
    private var free: Bool { !busy && offered == nil && !questionUp && nextQuestion == nil }

    /// Said when what an engine answered could not be asked about: another question was waiting.
    static let dropped = "Not asked: another question was waiting"

    /// The Connect question's title: fixed, since any link can open it.
    static let connectTitle = "Connect to this engine?"

    /// The Connect question's message, a line each. Asked already (a code scanned in the app):
    /// the name the engine answered by, short and isolated, and where it answered. A link not yet
    /// asked: the name the code itself claims (none for no name), then where it points.
    /// In the core's words; both names when the code claimed another, and the device it would
    /// replace when another is saved at that address.
    func connectLines(_ o: OfferedCode) -> [String] {
        CoreRules.connectLines(codeName: o.name, addresses: o.addresses, shown: o.shown, replaces: o.replaces)
    }

    /// An engine's code waiting for the person to say Connect: what the code itself says, and,
    /// for one scanned in the app, the engine it led to as it answered (`shown`; nil for a link,
    /// which nothing has connected to yet).
    struct OfferedCode: Equatable {
        let text: String
        let name: String
        let addresses: [String]
        var shown: Shown? = nil
        /// The device saved where it would be paired, which the question names; nil: none.
        var replaces: Shown? = nil
    }

    /// The code scanned or opened, shown with whose it is and where it points; nothing is
    /// connected until `connectOffered` (a link any web page could open must not connect the
    /// phone by itself).
    private(set) var offered: OfferedCode?

    /// Reads a code and offers it: true when it is the one now offered. A code from a link
    /// (`scanned` false: any web page can open one) replaces nothing waiting, so a page opening
    /// links one after another cannot swap the code asked about; one the person scanned in the
    /// app replaces a link's. Not an engine's code: why, in `lastProblem`.
    @discardableResult
    func offer(code: String, scanned: Bool = false) -> Bool {
        guard free else {
            lastProblem = Self.busy
            return false
        }
        guard let c = CoreRules.engineCode(code) else {
            lastProblem = CoreRules.notOurCode
            return false
        }
        lastProblem = nil
        raise(OfferedCode(text: code, name: c.name, addresses: c.addresses))
        return true
    }

    /// Cancel: the question goes, and nothing is paired.
    func declineOffered() {
        offered = nil
        questionUp = false
    }

    /// A code the person scanned in the app: theirs to connect to, so the engine it leads to is
    /// asked its name (off the main thread) and offered **only once it answered**, as it
    /// answered, with the device it would replace: never a question about nothing asked yet.
    /// True when it is offered.
    func offerScanned(code: String) async -> Bool {
        guard let c = CoreRules.engineCode(code) else {
            lastProblem = CoreRules.notOurCode
            return false
        }
        guard free else {
            lastProblem = Self.busy
            return false
        }
        lastProblem = nil
        busy = true
        scanGoneWhileAsked = false
        defer { busy = false }
        let core = self.core
        let result: Result<(Shown, Shown?), CoreError> = await Task.detached {
            do throws(CoreError) {
                let shown = try core.askEngine(code: code)
                return .success((shown, core.pairReplaces(shown: shown)))
            } catch { return .failure(error) }
        }.value
        switch result {
        case .success(let (shown, replaces)):
            guard !scanGoneWhileAsked else {
                lastProblem = Self.scanGone
                return false
            }
            guard offered == nil, !questionUp else {
                lastProblem = Self.dropped
                return false
            }
            raise(OfferedCode(text: code, name: c.name, addresses: c.addresses, shown: shown, replaces: replaces))
            return true
        case .failure(let error):
            lastProblem = CoreRules.words(error)
            return false
        }
    }

    /// Pairs with `code`, the one the person saw and said Connect to (not whatever is offered
    /// by the time this runs): true when its engine was paired. A link's engine is asked who it
    /// is only now, after the person's word; when what answers is not what the link showed (by
    /// another name, at another address, or the link named none), nothing is paired and the
    /// person is asked again, about what answered: only that second yes pairs.
    func connect(_ code: OfferedCode) async -> Bool {
        if offered == code { offered = nil }
        guard !busy else {
            lastProblem = Self.busy
            return false
        }
        busy = true
        defer { busy = false }
        let core = self.core
        let shown: Shown
        let replaces: Shown?
        if let asked = code.shown {
            (shown, replaces) = (asked, code.replaces)
        } else {
            let text = code.text
            let answered: Result<(Shown, Shown?), CoreError> = await Task.detached {
                do throws(CoreError) {
                    let s = try core.askEngine(code: text)
                    return .success((s, core.pairReplaces(shown: s)))
                } catch { return .failure(error) }
            }.value
            switch answered {
            case .failure(let error):
                lastProblem = CoreRules.words(error)
                return false
            case .success(let (s, there)):
                // Another name, another address, no name in the link, or another device saved
                // there: asked again about what answered (and what it replaces).
                guard Self.isWhatTheLinkShowed(s, code), there == nil else {
                    // Asked again, once the first question has gone; never over another.
                    guard offered == nil, nextQuestion == nil else {
                        lastProblem = Self.dropped
                        return false
                    }
                    lastProblem = nil
                    raiseWhenClear(OfferedCode(text: code.text, name: code.name, addresses: code.addresses,
                                               shown: s, replaces: there))
                    return false
                }
                (shown, replaces) = (s, nil)
            }
        }
        let result: Result<String, CoreError> = await Task.detached {
            do throws(CoreError) { return .success(try core.pair(shown: shown, replaces: replaces)) } catch { return .failure(error) }
        }.value
        refresh()
        switch result {
        case .success:
            lastProblem = nil
            return true
        case .failure(let error):
            lastProblem = CoreRules.words(error)
            return false
        }
    }

    /// Whether the engine that answered is the one the link showed: the same name (the link
    /// named one) at one of its addresses.
    static func isWhatTheLinkShowed(_ s: Shown, _ code: OfferedCode) -> Bool {
        !code.name.isEmpty && s.name == code.name && code.addresses.contains(s.address)
    }

    /// Searches when no engine is reachable (a network that does not carry Bonjour to the
    /// phone): the app calls it a few seconds after it starts, when it comes to the front and
    /// when the network changes, since engines found are not kept. Never while a search is
    /// under way, and not more than once every `researchGap`. A network change it cannot act
    /// on then is owed: searched for when the search under way ends, or when the gap does.
    func searchIfNothingReachable() { searchIfNothingReachable(gapped: true) }

    private func searchIfNothingReachable(gapped: Bool) {
        // What the core holds now, not the rows last read.
        guard !core.devices().contains(where: { $0.kind == .engine && $0.reachable }) else {
            owed = false
            return
        }
        guard !core.isSearching() else { return }
        let at = now()
        if gapped, let last = lastSearchAt, at - last < Self.researchGap {
            if owed && !waiting {
                waiting = true
                later(last + Self.researchGap - at) { [weak self] in
                    guard let self else { return }
                    waiting = false
                    if owed { searchIfNothingReachable() }
                }
            }
            return
        }
        lastSearchAt = at
        search()
    }

    /// The app came to the front.
    func cameToFront() { searchIfNothingReachable() }

    /// The phone's network changed (`PathSignal`): a search is owed until one runs.
    func networkChanged() {
        owed = true
        searchIfNothingReachable()
    }

    static let researchGap: Duration = .seconds(30)
    /// When the app last searched by itself.
    private var lastSearchAt: ContinuousClock.Instant?
    /// A network change has had no search since.
    private var owed = false
    /// A wait to the gap's end is under way, for what is owed.
    private var waiting = false
    /// The clock (tests set their own).
    var now: () -> ContinuousClock.Instant = { .now }
    /// Runs `then` on the main actor after `delay` (tests run it themselves).
    var later: (_ delay: Duration, _ then: @escaping @MainActor () -> Void) -> Void = { delay, then in
        Task { @MainActor in
            try? await Task.sleep(for: delay)
            then()
        }
    }

    func dotColor(_ row: DeviceRow) -> Color? {
        row.health == .attention ? Style.attention : nil
    }

    /// A name from the network as shown (the core's rule): the whole name, or "(no name)".
    func displayName(_ name: String) -> String {
        CoreRules.displayName(name)
    }

    /// Mirrors the AES70 device at `host`:`port` (one Bonjour does not find: another network,
    /// say). False, and nothing asked of the core, for no host or a port that is not 1 to 65535.
    @discardableResult
    func addAddress(host: String, port: String) -> Bool {
        let host = host.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !host.isEmpty, let port = UInt16(port.trimmingCharacters(in: .whitespaces)), port > 0
        else { return false }
        addedLine = core.addAddress(host: host, port: port)
        return true
    }
}
