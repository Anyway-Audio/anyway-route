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
        // A network change while it ran: the search was of the network before.
        if ended && owed { searchIfNothingReachable(gapped: false) }
    }

    /// The core's line after an address was typed; nil: none.
    private(set) var addedLine: String?

    /// A search for engines with no Bonjour is under way.
    private(set) var searching = false

    /// Looks for engines with no Bonjour (anyway.local, then the phone's subnet).
    func search() {
        // Whatever search was owed, this one makes it.
        owed = false
        core.search()
        searching = core.isSearching()
    }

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
        guard offered == nil || scanned else { return false }
        guard let c = CoreRules.engineCode(code) else {
            lastProblem = "not an Anyway engine code"
            return false
        }
        lastProblem = nil
        offered = OfferedCode(text: code, name: c.name, addresses: c.addresses)
        return true
    }

    func declineOffered() { offered = nil }

    /// A code the person scanned in the app: theirs to connect to, so the engine it leads to is
    /// asked its name (off the main thread) and offered **only once it answered**, as it
    /// answered, with the device it would replace: never a question about nothing asked yet.
    /// True when it is offered.
    func offerScanned(code: String) async -> Bool {
        guard let c = CoreRules.engineCode(code) else {
            lastProblem = "not an Anyway engine code"
            return false
        }
        lastProblem = nil
        let core = self.core
        let result: Result<(Shown, Shown?), CoreError> = await Task.detached {
            do throws(CoreError) {
                let shown = try core.askEngine(code: code)
                return .success((shown, core.pairReplaces(shown: shown)))
            } catch { return .failure(error) }
        }.value
        switch result {
        case .success(let (shown, replaces)):
            offered = OfferedCode(text: code, name: c.name, addresses: c.addresses, shown: shown, replaces: replaces)
            return true
        case .failure(let error):
            lastProblem = Self.words(error)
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
                lastProblem = Self.words(error)
                return false
            case .success(let (s, there)):
                // Another name, another address, no name in the link, or another device saved
                // there: asked again about what answered (and what it replaces).
                guard Self.isWhatTheLinkShowed(s, code), there == nil else {
                    lastProblem = nil
                    offered = OfferedCode(text: code.text, name: code.name, addresses: code.addresses,
                                          shown: s, replaces: there)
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
            lastProblem = Self.words(error)
            return false
        }
    }

    /// Whether the engine that answered is the one the link showed: the same name (the link
    /// named one) at one of its addresses.
    static func isWhatTheLinkShowed(_ s: Shown, _ code: OfferedCode) -> Bool {
        !code.name.isEmpty && s.name == code.name && code.addresses.contains(s.address)
    }

    /// A refusal's words, for the status line.
    static func words(_ error: CoreError) -> String {
        switch error {
        case .refused(let why): why
        case .unreachable: "the engine is not reachable"
        case .notFound: "no such engine"
        }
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
