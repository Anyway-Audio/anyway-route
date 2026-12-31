// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

/// The Clock pane and the levels: the engines are asked only while somebody looks.
@MainActor
struct ClockLevelsModelTests {
    private let core = FakeCore()
    private let changes = CoreChanges()
    private let model: ScreenModel

    init() {
        let suite = "clock-levels-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        core.setObserver(changes)
        let listen = ListenModel(core: core, changes: changes, session: FakeSession(),
                                 notifications: NotificationCenter())
        model = ScreenModel(core: core, listen: listen, changes: changes, defaults: defaults)
    }

    private var keys: [String] {
        model.columns.compactMap { if case .channel(let key, _, _) = $0 { key } else { nil } }
    }

    @Test func theClockIsAskedForOnlyWhileItsPaneShows() {
        #expect(!core.clocksShown)
        model.pane = .clock
        #expect(core.clocksShown && model.clockPage != nil)
        model.covered = true
        #expect(!core.clocksShown)
        model.covered = false
        model.openDevice("c")
        #expect(!core.clocksShown)
        model.devicePath = []
        #expect(core.clocksShown)
        model.wentToBackground()
        #expect(!core.clocksShown)
        model.cameToFront()
        #expect(core.clocksShown)
        model.pane = .tree
        #expect(!core.clocksShown)
    }

    @Test func levelsAreAskedForOnlyWhereTheyAreShown() {
        let drawn = keys
        #expect(!drawn.isEmpty)
        model.showDrawn(drawn)
        #expect(core.levelsShown == drawn)
        model.pane = .tree
        #expect(core.levelsShown.isEmpty)
        model.pane = .matrix
        #expect(core.levelsShown == drawn)
        model.covered = true
        #expect(core.levelsShown.isEmpty)
        model.covered = false
        // A device's page asks for its own channels' levels, not the matrix's.
        model.openDevice("c")
        #expect(!core.levelsShown.isEmpty && core.levelsShown != drawn)
        model.devicePath = []
        #expect(core.levelsShown == drawn)
    }

    @Test func aMarkIsKeptForItsKeyAndMovesWithTheCore() async {
        let drawn = keys
        model.showDrawn(drawn)
        let cells = drawn.map { model.levels.cell($0) }
        #expect(cells.map(\.mark) == core.levelMarks())
        for _ in 0..<12 { core.moveLevels() }
        for _ in 0..<200 where cells.map(\.mark) != core.levelMarks() {
            try? await Task.sleep(for: .milliseconds(5))
        }
        #expect(cells.map(\.mark) == core.levelMarks())
    }
}
