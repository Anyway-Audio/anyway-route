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
        rows = core.devices().sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
        revision += 1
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

    /// A name from the network as shown: the whole name, or "(no name)" when it is blank.
    func displayName(_ name: String) -> String {
        name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "(no name)" : name
    }

    func pickFeed(device: String, output: UInt16, option: FeedOption?) {
        attempt(device) { () throws(CoreError) in try core.setFeed(device: device, output: output, option: option) }
    }

    func pickInput(device: String, send: UInt32, channel: UInt16, input: UInt16?) {
        attempt(device) { () throws(CoreError) in try core.setSendInput(device: device, send: send, channel: channel, input: input) }
    }

    private func attempt(_ device: String, _ change: () throws(CoreError) -> Void) {
        do {
            try change()
            lastProblem = nil
        } catch {
            let name = displayName(rows.first { $0.id == device }?.name ?? device)
            switch error {
            case .refused(let why): lastProblem = "\(name) refused: \(why)"
            case .unreachable: lastProblem = "\(name) is not reachable"
            case .notFound: lastProblem = "\(name) no longer has that channel"
            }
        }
        refresh()
    }
}
