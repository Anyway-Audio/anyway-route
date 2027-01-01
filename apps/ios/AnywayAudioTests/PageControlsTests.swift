// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

/// A route's delay, a send's address, Identify and Ready check: what the phone asks of the core,
/// what it asks the person first and what it refuses.
@MainActor
struct PageControlsTests {
    private struct Made {
        let core: FakeCore
        let screen: ScreenModel
        let state: DevicePageState
        let send: UInt32
        let receive: UInt32
    }

    private func screen(lock: String?) -> (FakeCore, ScreenModel) {
        let defaults = UserDefaults(suiteName: "controls-\(UUID().uuidString)")!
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

    /// A device's page that sends and receives, opened.
    private func made(lock: String? = "edit") throws -> Made {
        let (core, screen) = screen(lock: lock)
        let pages = screen.whole.devices().compactMap { screen.whole.devicePage($0.key) }
        let page = try #require(pages.first { !$0.sends.isEmpty && !$0.receives.isEmpty && $0.canOperate })
        screen.devicePath = [page.id]
        screen.pageOpened()
        return Made(core: core, screen: screen, state: DevicePageState(model: screen, id: page.id),
                    send: page.sends[0].id, receive: page.receives[0].id)
    }

    private func settle() async { try? await Task.sleep(for: .milliseconds(100)) }

    private func edits(_ core: FakeCore) -> [String] {
        core.calls.filter { $0.hasPrefix("setDelay") || $0.hasPrefix("setSendAddress") || $0.hasPrefix("identify ") }
    }

    @Test func aDelayIsSentInMicroseconds() async throws {
        let m = try made()
        m.state.type(.delay(m.receive), "2.5")
        m.state.submit(.delay(m.receive))
        await settle()
        #expect(edits(m.core) == ["setDelay \(m.state.id) \(m.receive) 2500"])
    }

    @Test(arguments: ["0.5", "251", "ten"])
    func aDelayOutsideTheRangeIsSaidAndNotSent(typed: String) async throws {
        let m = try made()
        m.state.type(.delay(m.receive), typed)
        m.state.submit(.delay(m.receive))
        await settle()
        #expect(edits(m.core) == [])
        #expect(m.screen.problem?.hasSuffix("delay · not done: 1 to 250 ms, or empty for automatic") == true)
        #expect(m.state.text(.delay(m.receive)) == "")
    }

    @Test func aNewAddressIsAskedAboutBeforeItIsSent() async throws {
        let m = try made()
        m.state.type(.address(m.send), "239.69.1.2:5010")
        m.state.submit(.address(m.send))
        await settle()
        #expect(edits(m.core) == [])
        let ask = try #require(m.state.ask)
        #expect(ask.message.hasSuffix("to 239.69.1.2:5010? What receives it goes silent until it follows the new address."))
        #expect(ask.button == "Change")
        m.state.confirm()
        await settle()
        #expect(edits(m.core) == ["setSendAddress \(m.state.id) \(m.send) 239.69.1.2:5010"])
    }

    @Test func aCancelledAddressGoesBack() async throws {
        let m = try made()
        let was = m.state.text(.address(m.send))
        m.state.type(.address(m.send), "239.69.1.2:5010")
        m.state.submit(.address(m.send))
        m.state.cancelAsk()
        await settle()
        #expect(edits(m.core) == [])
        #expect(m.state.ask == nil)
        #expect(m.state.text(.address(m.send)) == was)
    }

    @Test(arguments: ["239.69.1.2", "desk:5004", "239.69.1.2:70000", "239.69.1.2:0"])
    func whatIsNoAddressIsSaidAndNotAsked(typed: String) async throws {
        let m = try made()
        m.state.type(.address(m.send), typed)
        m.state.submit(.address(m.send))
        await settle()
        #expect(m.state.ask == nil)
        #expect(edits(m.core) == [])
        #expect(m.screen.problem?.hasSuffix("address · not done: a.b.c.d:port") == true)
    }

    @Test func lockedNothingIsTypedOrIdentified() async throws {
        let m = try made(lock: nil)
        m.state.type(.delay(m.receive), "2")
        m.state.submit(.delay(m.receive))
        await m.state.identify()
        await settle()
        #expect(edits(m.core) == [])
    }

    @Test func aComputerWithAScreenIdentifiesAtOnce() async throws {
        let m = try made()
        m.core.identifiesBy = "Screen"
        await m.state.identify()
        await settle()
        #expect(edits(m.core) == ["identify \(m.state.id)"])
    }

    @Test func aToneIsAskedAboutFirst() async throws {
        let m = try made()
        m.core.identifiesBy = "Tone"
        await m.state.identify()
        #expect(edits(m.core) == [])
        let ask = try #require(m.state.ask)
        #expect(ask.message == "A quiet tone for 10 s, on the outputs with no route?")
        #expect(ask.button == "Play the tone")
        m.state.confirm()
        await settle()
        #expect(edits(m.core) == ["identify \(m.state.id)"])
    }

    @Test func aComputerThatCanShowNothingSaysSo() async throws {
        let m = try made()
        m.core.identifiesBy = "Nothing to show"
        await m.state.identify()
        await settle()
        #expect(edits(m.core) == [])
        #expect(m.screen.problem == "Identify · not done: that computer has no screen or free output")
    }

    @Test func readyChecksLinesAreReadAsThePageReadsThem() {
        let check = ReadyCheck("Not ready: 1 thing\nDesk, Amp\nBox\n2\tAmp\tPlays late\n3\tDesk\tNot reachable")
        #expect(check.verdict == "Not ready: 1 thing")
        #expect(check.seen == "Desk, Amp")
        #expect(check.notSeen == "Dante: Box · Dante receivers, receivers of other makers, loudspeakers")
        #expect(check.groups.map(\.title) == ["Faults 1", "Warnings 1"])
        #expect(check.groups[0].lines == [ReadyCheck.Line(who: "Desk", fact: "Not reachable")])
    }

    @Test func readyCheckIsAskedWithTheSetOpenedLast() async throws {
        let (core, screen) = screen(lock: "edit")
        screen.openSets()
        await screen.sets?.untilIdle()
        let sets = try #require(screen.sets)
        sets.open(sets.list.rows[1])
        screen.closeSets()
        screen.openSets()
        let again = try #require(screen.sets)
        again.startReady()
        await settle()
        #expect(core.calls.contains("readyCheck 02"))
        #expect(again.ready?.verdict == "Ready: 2 devices seen")
        screen.closeSets()
    }
}
