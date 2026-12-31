// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

/// The Sets sheet and Undo: what is shown, what is asked of the core, and what the line says.
@MainActor
struct SetsTests {
    private func made(lock: String? = nil) -> (FakeCore, ScreenModel) {
        let defaults = UserDefaults(suiteName: "sets-\(UUID().uuidString)")!
        if let lock {
            defaults.set(true, forKey: "fake-core")
            defaults.set(lock, forKey: "open-lock")
        }
        let core = FakeCore()
        let changes = CoreChanges()
        core.setObserver(changes)
        let listen = ListenModel(core: core, changes: changes, session: FakeSession())
        let screen = ScreenModel(core: core, listen: listen, changes: changes, defaults: defaults)
        screen.cameToFront()
        return (core, screen)
    }

    private func settle(_ screen: ScreenModel) async {
        await screen.sets?.untilIdle()
        try? await Task.sleep(for: .milliseconds(50))
    }

    private func opened(lock: String? = "edit") async throws -> (FakeCore, ScreenModel, SetsModel) {
        let (core, screen) = made(lock: lock)
        screen.openSets()
        await settle(screen)
        return (core, screen, try #require(screen.sets))
    }

    @Test func openingReadsTheSetsAndListsThem() async throws {
        let (core, _, sets) = try await opened()
        #expect(core.calls.contains("readSets"))
        #expect(sets.list.rows.map(\.name) == ["Doors", "Interval"])
        #expect(sets.list.rows.map(\.now) == [false, true])
        #expect(sets.list.kept == ["Front of house", "Stage box"])
    }

    @Test func whileLockedEverythingIsReadAndNothingIsChanged() async throws {
        let (_, screen, sets) = try await opened(lock: nil)
        #expect(sets.off == "Locked: unlock to edit")
        sets.open(sets.list.rows[0])
        #expect(sets.one?.name == "Doors")
        #expect(sets.recallWhy == "Locked: unlock to edit")
        _ = screen
    }

    @Test func inDirectThereIsNoRecall() async throws {
        let (_, screen, sets) = try await opened(lock: "direct")
        sets.open(sets.list.rows[0])
        #expect(sets.off == "")
        #expect(sets.recallWhy == "Recall is planned in Edit, not in Direct")
        _ = screen
    }

    @Test func aSetThatDiffersByNothingIsNotRecalled() async throws {
        let (_, screen, sets) = try await opened()
        sets.open(sets.list.rows[1])
        #expect(sets.recallWhy == "Nothing differs")
        _ = screen
    }

    @Test func aRecallClosesTheSheetAndOpensTheListOfWhatWaits() async throws {
        let (core, screen, sets) = try await opened()
        sets.open(sets.list.rows[0])
        screen.recallSet()
        #expect(core.calls.contains { $0.hasPrefix("sets recall") })
        #expect(screen.sets == nil)
        #expect(screen.lockListShown)
        #expect(screen.lockList?.steps.isEmpty == false)
        #expect(screen.lastSaid == "Doors · 4 planned · 1 not available")
    }

    @Test func aSaveIsSentWithThisDevicesNameAndTheLineSaysIt() async throws {
        let (core, screen, sets) = try await opened()
        sets.startSave()
        #expect(sets.making?.on == 4)
        sets.name = "Matinee"
        sets.save()
        await settle(screen)
        let call = try #require(core.calls.first { $0.hasPrefix("changeSets save") })
        #expect(call.contains("\"name\":\"Matinee\"") && call.contains("\"by\":"))
        #expect(screen.lastSaid == "Matinee saved")
        #expect(sets.page == .list)
        #expect(sets.list.rows.map(\.name) == ["Doors", "Interval", "Matinee"])
    }

    @Test func aNameThatIsTakenAsksBeforeItReplaces() async throws {
        let (_, screen, sets) = try await opened()
        sets.startSave()
        sets.name = "Doors"
        sets.save()
        await settle(screen)
        #expect(sets.ask == .replace("Replace Doors?"))
        #expect(sets.page == .save)
        sets.confirm()
        await settle(screen)
        #expect(screen.lastSaid == "Doors saved")
        #expect(sets.page == .list && sets.ask == nil)
    }

    @Test func deletingAsksOnceMoreAndUndoInTheListPutsItBack() async throws {
        let (_, screen, sets) = try await opened()
        sets.open(sets.list.rows[1])
        sets.askDelete()
        #expect(sets.ask == .delete("Delete Interval?"))
        sets.confirm()
        await settle(screen)
        #expect(sets.list.rows.map(\.name) == ["Doors"])
        #expect(sets.list.undo == "Interval")
        sets.undoChange()
        await settle(screen)
        #expect(sets.list.rows.map(\.name) == ["Doors", "Interval"])
    }

    @Test func aRenameKeepsTheSetOpen() async throws {
        let (_, screen, sets) = try await opened()
        sets.open(sets.list.rows[1])
        sets.rename("Second half")
        await settle(screen)
        #expect(sets.one?.name == "Second half")
        #expect(screen.lastSaid == "Renamed")
    }

    @Test func undoIsOfferedAfterATakeAndItsWordsGoInTheLine() async throws {
        let (core, screen) = made(lock: "edit")
        #expect(!screen.undoOffered)
        core.undoable = true
        screen.lockBeat()
        try? await Task.sleep(for: .milliseconds(50))
        #expect(screen.undoOffered)
        screen.undo()
        try? await Task.sleep(for: .milliseconds(100))
        #expect(core.calls.contains("undo"))
        #expect(screen.lastSaid == "Undone")
        #expect(!screen.undoOffered)
    }
}
