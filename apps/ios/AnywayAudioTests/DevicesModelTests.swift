// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Testing
@testable import AnywayAudio

@MainActor
struct DevicesModelTests {
    let core = FakeCore()

    @Test func rowsSortedByName() {
        let model = DevicesModel(core: core)
        let names = model.rows.map(\.name)
        #expect(names == names.sorted { $0.localizedStandardCompare($1) == .orderedAscending })
        #expect(names.count == 5)
    }

    @Test func attentionMarked() throws {
        let model = DevicesModel(core: core)
        let lobby = try #require(model.rows.first { $0.name == "Lobby engine" })
        let stage = try #require(model.rows.first { $0.name == "Stage engine" })
        #expect(model.dotColor(lobby) == Style.attention)
        #expect(model.dotColor(stage) == nil)
    }

    @Test func pickFeedCallsCore() throws {
        let model = DevicesModel(core: core)
        let detail = try #require(model.detail("d-stage"))
        let option = try #require(detail.outputs[1].groups[1].options.first)
        model.pickFeed(device: "d-stage", output: 2, option: option)
        #expect(core.calls.last == "setFeed d-stage 2 \(option.label)")
        #expect(model.detail("d-stage")?.outputs[1].current == option)
        #expect(model.lastProblem == nil)
    }

    @Test func pickInputCallsCore() {
        let model = DevicesModel(core: core)
        model.pickInput(device: "d-stage", send: 1, channel: 1, input: 2)
        #expect(core.calls.last == "setSendInput d-stage 1.1 2")
        #expect(model.detail("d-stage")?.sends.first?.current == 2)
    }

    @Test func refusedPickReverts() throws {
        let model = DevicesModel(core: core)
        let before = try #require(model.detail("d-booth"))
        let option = try #require(before.outputs[0].groups[0].options.first)
        model.pickFeed(device: "d-booth", output: 1, option: option)
        #expect(model.detail("d-booth")?.outputs[0].current == before.outputs[0].current)
        #expect(model.lastProblem == "Booth engine refused: locked")
    }

    @Test func detailDisablesPickersWhenUnreachable() {
        let model = DevicesModel(core: core)
        #expect(model.canEdit("d-stage"))
        core.setReachable(id: "d-stage", false)
        #expect(model.detail("d-stage")?.row.reachable == false)
        #expect(!model.canEdit("d-stage"))
    }

    @Test func dataOnlyDevicesCannotBeEdited() {
        let model = DevicesModel(core: core)
        #expect(!model.canEdit("d-dante"))
        #expect(!model.canEdit("d-amp"))
    }

    @Test func namesFromNetworkRender() {
        let long = String(repeating: "Ä", count: 200)
        let model = DevicesModel(core: core)
        #expect(model.displayName(long) == long)
        #expect(model.displayName("") == "(no name)")
        #expect(model.displayName("   ") == "(no name)")
    }
}
