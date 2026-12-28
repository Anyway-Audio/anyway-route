// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

@MainActor
struct DevicesModelTests {
    let core = FakeCore()

    /// A model whose waits are run at once (no alert closes in a test: `questionUp = false` is it),
    /// and each question it raises comes on screen.
    private func made() -> DevicesModel {
        let model = DevicesModel(core: core)
        model.later = { _, then in then() }
        model.alertOnScreen = { true }
        return model
    }

    /// No question is raised over a sheet (iOS would not show it): it waits until the sheet
    /// has gone, and nothing else is offered meanwhile.
    @Test func aQuestionWaitsWhileASheetIsUp() {
        let model = made()
        model.covered = true
        #expect(model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000"))
        #expect(model.offered == nil && !model.questionUp, "raised over the sheet")
        #expect(!model.offer(code: "anyway://engine?v=1&name=Other&a=192.0.2.11:65000"))
        #expect(model.lastProblem == DevicesModel.busy)
        model.covered = false
        #expect(model.offered?.name == "Desk")
        #expect(model.questionUp)
    }

    /// A question raised that is not on screen 2 s later is taken back, with a line: nothing
    /// waits on it, and the next code is offered.
    @Test func aQuestionNotOnScreenIsTakenBack() {
        let model = made()
        var waits: [Duration] = []
        model.later = { d, then in waits.append(d); then() }
        model.alertOnScreen = { false }
        #expect(model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000"))
        #expect(waits.contains(DevicesModel.shownWithin))
        #expect(model.offered == nil && !model.questionUp)
        #expect(model.lastProblem == DevicesModel.notShown)
        model.alertOnScreen = { true }
        #expect(model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000"))
        #expect(model.offered?.name == "Desk")
    }

    /// The app keeps the core's order (by the name shown); it sorts nothing itself.
    @Test func rowsInTheCoresOrder() async {
        let model = made()
        #expect(model.rows.map(\.id) == core.devices().map(\.id))
        #expect(model.rows.map(\.displayName) == ["Amp", "Booth engine", "Dante 8x8", "Lobby engine", "Stage engine"])
    }

    /// The core's foot line for the list, when the engines found more than are followed; none
    /// when it gives none.
    @Test func theListsFootLineIsTheCores() async {
        let model = made()
        #expect(model.note == nil)
        core.note = "64 devices the engines found are shown; 3 more are not (this app follows at most 64 found devices at once)"
        model.refresh()
        #expect(model.note == core.note)
        core.note = nil
        model.refresh()
        #expect(model.note == nil)
    }

    /// The Connect question, which any link can open, has a fixed title: the name the code
    /// claims is in the message, short and isolated, with no control or override in it.
    @Test func theConnectQuestionNamesTheEngineShortAndIsolated() async {
        let model = made()
        let hostile = "Stage\n\u{202E}x " + String(repeating: "A", count: 80)
        let o = DevicesModel.OfferedCode(text: "", name: hostile, addresses: ["192.0.2.1:65000"])
        #expect(DevicesModel.connectTitle == "Connect to this engine?")
        let lines = model.connectLines(o)
        #expect(lines.count == 2 && lines[1] == "The code points to 192.0.2.1:65000.")
        #expect(lines[0].hasPrefix("Name: \u{2068}") && lines[0].hasSuffix("…\u{2069}"))
        #expect(!lines[0].contains("\n") && !lines[0].contains("\u{202E}"))
        let unnamed = DevicesModel.OfferedCode(text: "", name: "", addresses: ["192.0.2.1:65000"])
        #expect(model.connectLines(unnamed) == ["The code points to 192.0.2.1:65000."])
    }

    @Test func attentionMarked() async throws {
        let model = made()
        let lobby = try #require(model.rows.first { $0.name == "Lobby engine" })
        let stage = try #require(model.rows.first { $0.name == "Stage engine" })
        #expect(model.dotColor(lobby) == Style.attention)
        #expect(model.dotColor(stage) == nil)
    }

    @Test func namesFromNetworkRender() async {
        let long = String(repeating: "Ä", count: 200)
        let model = made()
        #expect(model.displayName(long) == long)
        #expect(model.displayName("") == "(no name)")
        #expect(model.displayName("   ") == "(no name)")
        // The core's blank, as the routing page's: U+FEFF is blank, U+0085 is not (a control,
        // it is shown replaced).
        #expect(model.displayName("\u{FEFF}") == "(no name)")
        #expect(model.displayName("\u{85}") == "\u{FFFD}")
    }

    @Test func aBlankRowNameIsShownAsTheCoreSays() async {
        let row = DeviceRow(id: "x", name: " ", kind: .aes70, health: .unknown, clockRole: "", clockState: "", reachable: true)
        #expect(row.displayName == "(no name)")
        #expect(row.name == " ")
    }

    /// With no Bonjour on the network, the phone looks for engines itself.
    @Test func searchesWhenNoEngineIsReachable() async {
        let model = made()
        for r in core.devices() { core.setReachable(id: r.id, false) }
        model.searchIfNothingReachable()
        #expect(core.calls.last == "search")
    }

    @Test func doesNotSearchWhenAnEngineIsReachable() async {
        let model = made()
        model.searchIfNothingReachable()
        #expect(!core.calls.contains("search"))
    }

    @Test func aSearchAskedIsMade() async {
        let model = made()
        model.search()
        #expect(core.calls.last == "search")
    }

    /// A code (scanned, or a link any page could open) is only offered: nothing is connected
    /// until the person says so, having seen whose code it is and where it points.
    @Test func aCodeIsOfferedBeforeAnythingIsConnected() async {
        let model = made()
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        #expect(model.offered?.name == "Desk")
        #expect(model.offered?.addresses == ["192.0.2.10:65000"])
        #expect(model.offered?.shown == nil, "a link's engine is not asked who it is")
        #expect(core.contacts == 0)
    }

    @Test func connectingWhatIsOfferedPairs() async throws {
        let model = made()
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        let shown = try #require(model.offered)
        // The alert closing clears what is offered before its button's task runs.
        model.declineOffered()
        let ok = await model.connect(shown)
        #expect(ok)
        // Only now, after the person's word: asked who it is, then paired.
        #expect(Array(core.calls.suffix(2)) == ["askEngine anyway://engine?v=1&name=Desk&a=192.0.2.10:65000",
                                                 "pair 192.0.2.10:65000"])
        #expect(model.offered == nil)
        #expect(model.lastProblem == nil)
    }

    /// A link's engine that answers by another name than the link showed is not paired on the
    /// first yes: the person is asked again, about what answered; Cancel pairs nothing.
    @Test func aLinkWhoseEngineAnswersByAnotherNameAsksAgain() async throws {
        let model = made()
        core.answerAs = "Impostor"
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        let first = try #require(model.offered)
        model.declineOffered()
        #expect(await model.connect(first) == false)
        #expect(core.calls.filter { $0.hasPrefix("pair") }.isEmpty, "paired on a yes to another name")
        let again = try #require(model.offered)
        #expect(again.shown?.name == "Impostor")
        // Both names, in the core's words.
        let lines = model.connectLines(again)
        #expect(lines == CoreRules.connectLines(codeName: "Desk", addresses: ["192.0.2.10:65000"], shown: again.shown, replaces: nil))
        #expect(lines.contains("The code says \(CoreRules.shortName("Desk")); the engine answers as \(CoreRules.shortName("Impostor"))"))
        model.declineOffered()
        #expect(core.calls.filter { $0.hasPrefix("pair") }.isEmpty)
    }

    /// The second yes, about what answered, pairs with it, not asked again.
    @Test func theSecondYesPairsWithWhatAnswered() async throws {
        let model = made()
        core.answerAs = "Impostor"
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        let first = try #require(model.offered)
        _ = await model.connect(first)
        model.questionUp = false
        let again = try #require(model.offered)
        #expect(await model.connect(again))
        #expect(core.calls.filter { $0.hasPrefix("askEngine") }.count == 1)
        #expect(core.calls.last == "pair 192.0.2.10:65000")
    }

    /// A link to an address saved for another device: asked again, naming the one it replaces;
    /// the second yes pairs in its place.
    @Test func aLinkToAnAddressSavedForAnotherAsksAgainNamingIt() async throws {
        let model = made()
        core.savedThere["192.0.2.10:65000"] = Shown(id: "192.0.2.10:65000", address: "192.0.2.10:65000",
                                                    deviceId: "11111111111111111111111111111111", name: "Stage")
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        let first = try #require(model.offered)
        #expect(await model.connect(first) == false)
        #expect(core.calls.filter { $0.hasPrefix("pair") }.isEmpty)
        model.questionUp = false
        let again = try #require(model.offered)
        #expect(again.replaces?.name == "Stage")
        #expect(model.connectLines(again).contains("In place of \(CoreRules.shortName("Stage")), saved at this address"))
        #expect(await model.connect(again))
        #expect(core.calls.last == "pair 192.0.2.10:65000 in place of Stage")
    }

    /// A second link (or a scan) while the first's engine is being asked is not offered: the
    /// question that comes back is the first's, and the person's yes cannot go to the other.
    @Test func aSecondLinkDuringTheFirstsAskIsNotOffered() async throws {
        let model = made()
        core.answerAs = "Impostor"
        let gate = DispatchSemaphore(value: 0)
        core.askGate = gate
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        let first = try #require(model.offered)
        let task = Task { await model.connect(first) }
        while !core.calls.contains(where: { $0.hasPrefix("askEngine") }) { try await Task.sleep(for: .milliseconds(5)) }
        #expect(model.offer(code: "anyway://engine?v=1&name=Bar&a=192.0.2.20:65000") == false)
        #expect(model.offered == nil)
        #expect(model.lastProblem == DevicesModel.busy)
        #expect(await model.offerScanned(code: "anyway://engine?v=1&name=Bar&a=192.0.2.20:65000") == false)
        gate.signal()
        #expect(await task.value == false)
        model.questionUp = false
        let again = try #require(model.offered)
        #expect(again.shown?.address == "192.0.2.10:65000" && again.shown?.name == "Impostor")
        core.askGate = nil
        // Asked about the first's engine: Connect pairs that one.
        #expect(await model.connect(again))
        #expect(core.calls.last == "pair 192.0.2.10:65000")
    }

    /// The question about what answered is raised only once the first has gone from the
    /// screen (iOS drops an alert raised while another closes), after a short gap.
    @Test func theSecondQuestionIsRaisedOnlyAfterTheFirstHasGone() async throws {
        let model = made()
        var later: [@MainActor () -> Void] = []
        model.later = { d, then in if d == DevicesModel.questionGap { later.append(then) } }
        core.answerAs = "Impostor"
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        let first = try #require(model.offered)
        #expect(model.questionUp)
        // Connect tapped: the alert is still closing when the answer comes.
        #expect(await model.connect(first) == false)
        #expect(model.offered == nil && later.isEmpty, "raised while the first closes")
        model.questionUp = false
        #expect(model.offered == nil, "not at once")
        try #require(later.count == 1)
        later.removeFirst()()
        #expect(model.offered?.shown?.name == "Impostor")
        #expect(model.questionUp)
    }

    /// A scan closed before its engine answered offers nothing, and says so.
    @Test func aScanClosedBeforeTheAnswerOffersNothing() async throws {
        let model = made()
        let gate = DispatchSemaphore(value: 0)
        core.askGate = gate
        let task = Task { await model.offerScanned(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000") }
        while !core.calls.contains(where: { $0.hasPrefix("askEngine") }) { try await Task.sleep(for: .milliseconds(5)) }
        model.scanClosed()
        gate.signal()
        #expect(await task.value == false)
        #expect(model.offered == nil)
        #expect(model.lastProblem == DevicesModel.scanGone)
    }

    /// The line after an address was typed goes when the menu is left.
    @Test func theAddedLineGoesWhenTheMenuIsLeft() {
        let model = made()
        core.refusesAddress = "not here"
        #expect(model.addAddress(host: "192.0.2.41", port: "65000"))
        #expect(model.addedLine == "not here")
        model.menuLeft()
        #expect(model.addedLine == nil)
    }

    /// A code scanned in the app is offered only once its engine has answered: never a question
    /// with nothing asked yet.
    @Test func aScannedCodeIsOfferedOnlyOnceTheEngineAnswered() async throws {
        let model = made()
        let gate = DispatchSemaphore(value: 0)
        core.askGate = gate
        let task = Task { await model.offerScanned(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000") }
        while !core.calls.contains(where: { $0.hasPrefix("askEngine") }) { try await Task.sleep(for: .milliseconds(5)) }
        #expect(model.offered == nil, "asked before the engine answered")
        gate.signal()
        #expect(await task.value)
        #expect(model.offered?.shown?.name == "Desk")
    }

    /// A scanned code whose engine does not answer offers nothing at all.
    @Test func aScannedCodeWhoseEngineDoesNotAnswerOffersNothing() async {
        let model = made()
        #expect(await model.offerScanned(code: "anyway://engine?v=1&name=Desk") == false)
        #expect(model.offered == nil)
    }

    /// A typed address: whoever answers there first is the one meant, and nothing is said of it.
    @Test func aTypedAddressIsSimplyAdded() {
        let model = made()
        #expect(model.addAddress(host: "192.0.2.41", port: "65000"))
        #expect(model.addedLine == nil)
    }

    /// A link with no name: what answers is shown before it is paired.
    @Test func aLinkWithNoNameAsksAgainWithWhatAnswered() async throws {
        let model = made()
        model.offer(code: "anyway://engine?v=1&a=192.0.2.10:65000")
        let first = try #require(model.offered)
        #expect(await model.connect(first) == false)
        #expect(core.calls.filter { $0.hasPrefix("pair") }.isEmpty)
        model.questionUp = false
        #expect(model.offered?.shown != nil)
    }

    /// A code scanned in the app is the person's to connect to: its engine is asked who it is
    /// first, and the question names it as it answered and where; Connect pairs with that one,
    /// not asked again.
    @Test func aScannedCodeAsksTheEngineThenPairsWithTheOneShown() async throws {
        let model = made()
        let ok = await model.offerScanned(code: "anyway://engine?v=1&a=192.0.2.10:65000")
        #expect(ok)
        let o = try #require(model.offered)
        let shown = try #require(o.shown)
        #expect(model.connectLines(o) == ["Name: \(CoreRules.shortName(shown.name))", "Address: 192.0.2.10:65000"])
        #expect(core.calls.filter { $0.hasPrefix("pair") }.isEmpty)
        model.declineOffered()
        #expect(await model.connect(o))
        #expect(core.calls.filter { $0.hasPrefix("askEngine") }.count == 1)
        #expect(core.calls.last == "pair 192.0.2.10:65000")
    }

    /// While one code waits for an answer, another (a page opening links one after another)
    /// does not take its place.
    @Test func aSecondCodeWhileOneWaitsIsPassedOver() async {
        let model = made()
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        model.offer(code: "anyway://engine?v=1&name=Other&a=192.0.2.11:65000")
        #expect(model.offered?.name == "Desk")
    }

    /// One request at a time: a scan never swaps the question on screen either, and says so.
    @Test func aScanDoesNotSwapALinksQuestion() async {
        let model = made()
        model.offer(code: "anyway://engine?v=1&name=FromLink&a=192.0.2.11:65000")
        let taken = model.offer(code: "anyway://engine?v=1&name=Scanned&a=192.0.2.10:65000", scanned: true)
        #expect(!taken)
        #expect(model.offered?.name == "FromLink")
        #expect(model.lastProblem == DevicesModel.busy)
    }

    @Test func declinedNothingIsConnected() async {
        let model = made()
        model.offer(code: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")
        model.declineOffered()
        #expect(model.offered == nil)
        #expect(core.contacts == 0)
    }

    @Test func aCodeThatIsNotAnEnginesSaysSo() async {
        let model = made()
        model.offer(code: "https://example.com")
        #expect(model.offered == nil)
        #expect(model.lastProblem == "not an Anyway engine code")
    }
}
