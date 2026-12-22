// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

final class CountingObserver: CoreObserver, @unchecked Sendable {
    private(set) var count = 0
    func coreChanged() { count += 1 }
}

struct FakeCoreTests {
    @Test func fixtureHasEachKind() {
        let rows = FakeCore().devices()
        #expect(rows.contains { $0.kind == .engine })
        #expect(rows.contains { $0.kind == .aes70 })
        #expect(rows.contains { $0.kind == .dante })
        #expect(rows.contains { $0.health == .attention })
    }

    @Test func setFeedChangesCurrent() throws {
        let core = FakeCore()
        let stage = try #require(core.devices().first { $0.name == "Stage engine" })
        let detail = try #require(core.device(id: stage.id))
        let option = try #require(detail.outputs[0].groups.first?.options.first)
        try core.setFeed(device: stage.id, output: detail.outputs[0].output, option: option)
        #expect(core.device(id: stage.id)?.outputs[0].current == option)
    }

    @Test func setFeedOnLockedDeviceRefuses() throws {
        let core = FakeCore()
        let booth = try #require(core.devices().first { $0.name == "Booth engine" })
        let before = try #require(core.device(id: booth.id))
        let option = try #require(before.outputs[0].groups.first?.options.last)
        #expect(throws: CoreError.refused("locked")) {
            try core.setFeed(device: booth.id, output: before.outputs[0].output, option: option)
        }
        #expect(core.device(id: booth.id)?.outputs[0].current == before.outputs[0].current)
    }

    @Test func setSendInputChangesCurrent() throws {
        let core = FakeCore()
        let stage = try #require(core.devices().first { $0.name == "Stage engine" })
        let send = try #require(core.device(id: stage.id)?.sends.first)
        try core.setSendInput(device: stage.id, send: send.send, channel: send.channel, input: 2)
        #expect(core.device(id: stage.id)?.sends.first?.current == 2)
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
