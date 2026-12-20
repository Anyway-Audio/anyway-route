// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

/// The real core's "something changed", with no engine: the app hands the core its observer
/// and keeps no other hold on it (App.init), so the core must keep it.
@MainActor
struct RustCoreObserverTests {
    final class Told { var count = 0 }

    @Test func theCoreKeepsTheObserverItIsGiven() async {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("core-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let core = RustCore(stateDir: dir.path)
        let told = Told()
        do {
            let changes = CoreChanges()
            changes.add { told.count += 1 }
            core.setObserver(changes)
        }
        // A device added (a documentation address: it is never reached) is a change.
        core.addAddress(host: "192.0.2.1", port: 65000)
        let end = Date().addingTimeInterval(3)
        while told.count == 0, Date() < end { try? await Task.sleep(for: .milliseconds(50)) }
        #expect(told.count > 0)
    }
}
