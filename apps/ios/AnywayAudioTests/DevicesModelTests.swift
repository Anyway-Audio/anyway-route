// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Testing
@testable import AnywayAudio

@MainActor
struct DevicesModelTests {
    let core = FakeCore()

    /// The app keeps the core's order (by the name shown); it sorts nothing itself.
    @Test func rowsInTheCoresOrder() async {
        let model = DevicesModel(core: core)
        #expect(model.rows.map(\.id) == core.devices().map(\.id))
        #expect(model.rows.map(\.displayName) == ["Amp", "Booth engine", "Dante 8x8", "Lobby engine", "Stage engine"])
    }

    @Test func attentionMarked() async throws {
        let model = DevicesModel(core: core)
        let lobby = try #require(model.rows.first { $0.name == "Lobby engine" })
        let stage = try #require(model.rows.first { $0.name == "Stage engine" })
        #expect(model.dotColor(lobby) == Style.attention)
        #expect(model.dotColor(stage) == nil)
    }

    @Test func pickFeedCallsCore() async throws {
        let model = DevicesModel(core: core)
        let detail = try #require(model.detail("d-stage"))
        let option = try #require(detail.outputs[1].groups[1].options.first)
        model.pickFeed(device: "d-stage", output: 2, option: option)
        await model.untilIdle()
        #expect(core.calls.last == "setFeed d-stage 2 \(option.label)")
        #expect(model.detail("d-stage")?.outputs[1].current == option)
        #expect(model.lastProblem == nil)
    }

    @Test func pickInputCallsCore() async {
        let model = DevicesModel(core: core)
        model.pickInput(device: "d-stage", send: 1, channel: 1, input: 2)
        await model.untilIdle()
        #expect(core.calls.last == "setSendInput d-stage 1.1 2")
        #expect(model.detail("d-stage")?.sends.first?.current == 2)
    }

    @Test func refusedPickReverts() async throws {
        let model = DevicesModel(core: core)
        let before = try #require(model.detail("d-booth"))
        let option = try #require(before.outputs[0].groups[0].options.first)
        model.pickFeed(device: "d-booth", output: 1, option: option)
        await model.untilIdle()
        #expect(model.detail("d-booth")?.outputs[0].current == before.outputs[0].current)
        #expect(model.lastProblem == "Booth engine refused: locked")
    }

    /// A pick returns at once and shows as applying until the engine has answered.
    @Test func aPickShowsApplyingUntilDone() async {
        let model = DevicesModel(core: core)
        model.pickInput(device: "d-stage", send: 1, channel: 1, input: 2)
        #expect(model.applying == 1)
        await model.untilIdle()
        #expect(model.applying == 0)
        #expect(model.detail("d-stage")?.sends.first?.current == 2)
    }

    @Test func detailDisablesPickersWhenUnreachable() async {
        let model = DevicesModel(core: core)
        #expect(model.canEdit("d-stage"))
        core.setReachable(id: "d-stage", false)
        #expect(model.detail("d-stage")?.row.reachable == false)
        #expect(!model.canEdit("d-stage"))
    }

    @Test func dataOnlyDevicesCannotBeEdited() async {
        let model = DevicesModel(core: core)
        #expect(!model.canEdit("d-dante"))
        #expect(!model.canEdit("d-amp"))
    }

    @Test func namesFromNetworkRender() async {
        let long = String(repeating: "Ä", count: 200)
        let model = DevicesModel(core: core)
        #expect(model.displayName(long) == long)
        #expect(model.displayName("") == "(no name)")
        #expect(model.displayName("   ") == "(no name)")
        // The core's blank, as the routing page's: U+FEFF is blank, U+0085 is not.
        #expect(model.displayName("\u{FEFF}") == "(no name)")
        #expect(model.displayName("\u{85}") == "\u{85}")
    }

    @Test func aBlankRowNameIsShownAsTheCoreSays() async {
        let row = DeviceRow(id: "x", name: " ", kind: .aes70, health: .unknown, clockRole: "", clockState: "", reachable: true)
        #expect(row.displayName == "(no name)")
        #expect(row.name == " ")
    }

    /// With no Bonjour on the network, the phone looks for engines itself.
    @Test func searchesWhenNoEngineIsReachable() async {
        let model = DevicesModel(core: core)
        for r in core.devices() { core.setReachable(id: r.id, false) }
        model.searchIfNothingReachable()
        #expect(core.calls.last == "search")
    }

    @Test func doesNotSearchWhenAnEngineIsReachable() async {
        let model = DevicesModel(core: core)
        model.searchIfNothingReachable()
        #expect(!core.calls.contains("search"))
    }

    @Test func aSearchAskedIsMade() async {
        let model = DevicesModel(core: core)
        model.search()
        #expect(core.calls.last == "search")
    }

    /// A code (scanned, or a link any page could open) is only offered: nothing is connected
    /// until the person says so, having seen whose code it is and where it points.
    @Test func aCodeIsOfferedBeforeAnythingIsConnected() async {
        let model = DevicesModel(core: core)
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        #expect(model.offered?.name == "Desk")
        #expect(model.offered?.addresses == ["192.0.2.10:65000"])
        #expect(!core.calls.contains { $0.hasPrefix("pair") })
    }

    @Test func connectingWhatIsOfferedPairs() async throws {
        let model = DevicesModel(core: core)
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        let shown = try #require(model.offered)
        // The alert closing clears what is offered before its button's task runs.
        model.declineOffered()
        let ok = await model.connect(shown)
        #expect(ok)
        #expect(core.calls.last == "pair anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        #expect(model.offered == nil)
        #expect(model.lastProblem == nil)
    }

    /// While one code waits for an answer, another (a page opening links one after another)
    /// does not take its place.
    @Test func aSecondCodeWhileOneWaitsIsPassedOver() async {
        let model = DevicesModel(core: core)
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        model.offer(code: "anyway://engine?v=1&name=Other&a=192.0.2.11:65000")
        #expect(model.offered?.name == "Desk")
    }

    /// A code the person scans in the app replaces a link's waiting code, so the question asked
    /// is about what they just scanned; a link replaces nothing.
    @Test func aScanReplacesALinksCodeButNotTheOtherWayRound() async {
        let model = DevicesModel(core: core)
        model.offer(code: "anyway://engine?v=1&name=FromLink&a=192.0.2.11:65000")
        let taken = model.offer(code: "anyway://engine?v=1&name=Scanned&a=192.0.2.10:65000", scanned: true)
        #expect(taken)
        #expect(model.offered?.name == "Scanned")
        let link = model.offer(code: "anyway://engine?v=1&name=FromLink&a=192.0.2.11:65000")
        #expect(!link)
        #expect(model.offered?.name == "Scanned")
    }

    @Test func declinedNothingIsConnected() async {
        let model = DevicesModel(core: core)
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        model.declineOffered()
        #expect(model.offered == nil)
        #expect(!core.calls.contains { $0.hasPrefix("pair") })
    }

    @Test func aCodeThatIsNotAnEnginesSaysSo() async {
        let model = DevicesModel(core: core)
        model.offer(code: "https://example.com")
        #expect(model.offered == nil)
        #expect(model.lastProblem == "not an Anyway engine code")
    }
}
