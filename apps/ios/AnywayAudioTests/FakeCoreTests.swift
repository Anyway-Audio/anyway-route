// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

final class CountingObserver: CoreObserver, @unchecked Sendable {
    private(set) var count = 0
    func coreChanged() { count += 1 }
}

private final class LevelsTold: LevelObserver, @unchecked Sendable {
    private(set) var told: [[LevelMark]] = []
    func levelsChanged(_ marks: [LevelMark]) { told.append(marks) }
}

struct FakeCoreTests {
    /// The sample's clocks decode as the core gives them, and say that all is well.
    @Test func theClockPageIsTheCores() throws {
        let page = try #require(FakeCore().screen().clocks())
        #expect(page.title == "Everyone is in step" && page.ok)
        #expect(page.clocks.count == 1 && page.clocks[0].follow.count == 5)
        #expect(page.clocks[0].follow[1].off == "12 µs")
        #expect(page.headings.follow == "Follow it" && !page.note.isEmpty)
    }

    /// Only the marks that look different are told, and none of what is not shown.
    @Test func levelsAreToldOfWhatIsShown() {
        let (core, told) = (FakeCore(), LevelsTold())
        core.setLevelObserver(told)
        core.moveLevels()
        #expect(told.told.isEmpty && core.levelMarks().isEmpty)
        let keys = (1...24).map { "row \($0)" }
        core.showLevels(keys)
        #expect(core.levelMarks().map(\.key) == keys)
        #expect(Set(told.told.joined().map(\.key)).isSubset(of: keys))
        core.moveLevels()
        #expect(told.told.last?.allSatisfy { $0.state == .signal } == true)
        core.showLevels([])
        let n = told.told.count
        core.moveLevels()
        #expect(told.told.count == n)
    }

    @Test func fixtureHasEachKind() {
        let rows = FakeCore().devices()
        #expect(rows.contains { $0.kind == .engine })
        #expect(rows.contains { $0.kind == .aes70 })
        #expect(rows.contains { $0.kind == .dante })
        #expect(rows.contains { $0.health == .attention })
    }

    @Test func listenThenStop() throws {
        let core = FakeCore()
        let stream = try #require(core.streams().first)
        let source = ListenSource(stream: stream.id, channel: 1)
        try core.setListen(ListenPatch(left: source, right: source))
        #expect(core.listenReport()?.timing == .oneStream)
        core.stop()
        #expect(core.listenReport() == nil)
        #expect(core.listenPatch().isEmpty)
    }

    /// A patch the fake cannot play changes nothing, and names the ear.
    @Test func aBadPatchChangesNothing() throws {
        let core = FakeCore()
        let stream = try #require(core.streams().first { $0.channels == 2 })
        let playing = ListenPatch(left: ListenSource(stream: stream.id, channel: 1), right: nil)
        try core.setListen(playing)
        #expect(throws: CoreError.refused("Listen R: no such channel: the stream has 2")) {
            try core.setListen(ListenPatch(left: playing.left, right: ListenSource(stream: stream.id, channel: 3)))
        }
        #expect(throws: CoreError.refused("Listen L: the stream is not on the network")) {
            try core.setListen(ListenPatch(left: ListenSource(stream: "s-none", channel: 1), right: nil))
        }
        #expect(throws: CoreError.refused("Listen R: the stream is not on the network")) {
            try core.setListen(ListenPatch(left: playing.left, right: ListenSource(stream: "s-none", channel: 1)))
        }
        #expect(core.listenPatch() == playing)
    }

    @Test func observerCalledOnChange() throws {
        let core = FakeCore()
        let observer = CountingObserver()
        core.setObserver(observer)
        let stream = try #require(core.streams().first)
        try core.setListen(ListenPatch(left: ListenSource(stream: stream.id, channel: 1), right: nil))
        #expect(observer.count >= 1)
    }
}
