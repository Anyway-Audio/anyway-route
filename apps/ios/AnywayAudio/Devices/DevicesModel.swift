// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Observation
import SwiftUI

/// The devices the core sees, and the picks made on an engine's channels.
@Observable @MainActor
final class DevicesModel {
    private let core: RouteCore
    private(set) var rows: [DeviceRow] = []
    /// Bumped on every change, so a detail screen reads the core again.
    private(set) var revision = 0
    /// The last change the engine refused or could not take, in one line; nil after a good one.
    var lastProblem: String?

    init(core: RouteCore, changes: CoreChanges? = nil) {
        self.core = core
        changes?.add { [weak self] in self?.refresh() }
        refresh()
    }

    func refresh() {
        rows = core.devices()
        searching = core.isSearching()
        revision += 1
    }

    /// A search for engines with no Bonjour is under way.
    private(set) var searching = false

    /// Looks for engines with no Bonjour (anyway.local, then the phone's subnet).
    func search() {
        core.search()
        searching = core.isSearching()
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
    /// phone): the app calls it a few seconds after it starts.
    func searchIfNothingReachable() {
        // What the core holds now, not the rows last read.
        guard !core.devices().contains(where: { $0.kind == .engine && $0.reachable }) else { return }
        search()
    }

    func detail(_ id: String) -> DeviceDetail? {
        _ = revision
        return core.device(id: id)
    }

    /// Only a reachable engine is patched from the phone; Dante and other AES70 devices are shown only.
    func canEdit(_ id: String) -> Bool {
        guard let row = detail(id)?.row else { return false }
        return row.reachable && row.kind == .engine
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

    func pickFeed(device: String, output: UInt16, option: FeedOption?) {
        let core = self.core
        attempt(device) { () throws(CoreError) in try core.setFeed(device: device, output: output, option: option) }
    }

    func pickInput(device: String, send: UInt32, channel: UInt16, input: UInt16?) {
        let core = self.core
        attempt(device) { () throws(CoreError) in try core.setSendInput(device: device, send: send, channel: channel, input: input) }
    }

    /// Changes being carried out (each waits for the engine, seconds at most): shown as
    /// "applying…".
    private(set) var applying = 0

    /// Returns once every change asked for so far has been carried out (for tests).
    func untilIdle() async {
        while applying > 0 {
            try? await Task.sleep(for: .milliseconds(5))
        }
    }

    /// Carries out `change` off the main thread (the core waits for the engine's answer), then
    /// shows how it went.
    private func attempt(_ device: String, _ change: @escaping @Sendable () throws(CoreError) -> Void) {
        applying += 1
        Task {
            let result: Result<Void, CoreError> = await Task.detached {
                do throws(CoreError) { try change(); return .success(()) } catch { return .failure(error) }
            }.value
            applying -= 1
            switch result {
            case .success:
                lastProblem = nil
            case .failure(let error):
                let name = rows.first { $0.id == device }?.displayName ?? displayName(device)
                switch error {
                case .refused(let why): lastProblem = "\(name) refused: \(why)"
                case .unreachable: lastProblem = "\(name) is not reachable"
                case .notFound: lastProblem = "\(name) no longer has that channel"
                }
            }
            refresh()
        }
    }
}
