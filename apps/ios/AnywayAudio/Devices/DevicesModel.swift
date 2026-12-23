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

    /// The Connect question's message, a line each: the name the code claims, short and
    /// isolated (none for no name), then where it points.
    func connectLines(_ o: OfferedCode) -> [String] {
        (o.name.isEmpty ? [] : ["Name: \(CoreRules.shortName(o.name))"])
            + ["The code points to \(o.addresses.joined(separator: ", "))."]
    }

    /// An engine's code waiting for the person to say Connect.
    struct OfferedCode: Equatable {
        let text: String
        let name: String
        let addresses: [String]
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

    /// Pairs with `code`, the one the person saw and said Connect to (not whatever is offered
    /// by the time this runs): true when one of its addresses answered as an engine.
    func connect(_ code: OfferedCode) async -> Bool {
        if offered == code { offered = nil }
        return await pair(code: code.text)
    }

    /// Pairs by an engine's code: true when an address in it answered as an engine; else why
    /// not, in `lastProblem`.
    private func pair(code: String) async -> Bool {
        let core = self.core
        let result: Result<String, CoreError> = await Task.detached {
            do throws(CoreError) { return .success(try core.pair(code: code)) } catch { return .failure(error) }
        }.value
        refresh()
        switch result {
        case .success:
            lastProblem = nil
            return true
        case .failure(.refused(let why)):
            lastProblem = why
        case .failure(.unreachable):
            lastProblem = "the engine is not reachable"
        case .failure(.notFound):
            lastProblem = "no such engine"
        }
        return false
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
        core.addAddress(host: host, port: port)
        return true
    }
}
