// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile
import Foundation
import Testing
@testable import AnywayAudio

/// The Listen page: what a press does and what the rows and the bar say.
@MainActor
struct ListenPageTests {
    private func made(lock: String? = nil) -> (FakeCore, ListenModel, ScreenModel) {
        let defaults = UserDefaults(suiteName: "listen-page-\(UUID().uuidString)")!
        if let lock {
            defaults.set(true, forKey: "fake-core")
            defaults.set(lock, forKey: "open-lock")
        }
        let core = FakeCore()
        let changes = CoreChanges()
        core.setObserver(changes)
        let listen = ListenModel(core: core, changes: changes, session: FakeSession())
        let screen = ScreenModel(core: core, listen: listen, changes: changes, defaults: defaults)
        return (core, listen, screen)
    }

    /// The core's notice reaches the screen on the main actor, a moment later.
    private func settle(_ listen: ListenModel) async {
        await listen.untilIdle()
        try? await Task.sleep(for: .milliseconds(50))
    }

    private func row(_ page: ListenPage, _ name: String) throws -> ListenRow {
        try #require(page.devices.flatMap(\.groups).flatMap(\.rows).first { $0.name == name })
    }

    @Test func theCoresPageIsRead() throws {
        let page = RustScreenData(RouteView.sample()).listenPage()
        #expect(!page.devices.isEmpty)
        #expect(page.devices.allSatisfy { !$0.groups.isEmpty })
    }

    @Test func aPressPlaysBothSidesOfTheRowWhileLockedAndTheLockStays() async throws {
        let (core, listen, screen) = made()
        let keys = try row(screen.listenPage, "Keys")
        #expect(screen.mode == .locked)
        screen.play(keys)
        await listen.untilIdle()
        #expect(core.listenPatch() == ListenPatch(left: keys.left, right: keys.right))
        #expect(keys.left.channel == 4 && keys.right.channel == 5)
        #expect(screen.mode == .locked)
    }

    @Test func aPressOnAnotherRowChangesOverWithNoStopBetween() async throws {
        let (core, listen, screen) = made()
        screen.play(try row(screen.listenPage, "Vocal"))
        await listen.untilIdle()
        let before = core.calls.count
        screen.play(try row(screen.listenPage, "Guitar"))
        await listen.untilIdle()
        let after = core.calls.dropFirst(before)
        #expect(after.contains { $0.hasPrefix("setListen") })
        #expect(!after.contains("stop"))
    }

    @Test func theRowPressedSaysStopAndTheBarStartingUntilTheCoreHasIt() async throws {
        let (core, listen, screen) = made()
        core.holdListens = true
        let music = try row(screen.listenPage, "Music")
        screen.play(music)
        #expect(screen.listenPressed(music))
        #expect(!screen.listenPressed(try row(screen.listenPage, "Vocal")))
        #expect(screen.listenBar == ListenBar(lines: ["Playback Mac · Music 1–2"], second: "Starting", stop: true))
        core.holdListens = false
        await settle(listen)
        #expect(screen.listenPressed(try row(screen.listenPage, "Music")))
        #expect(screen.listenBar == ListenBar(lines: ["Playback Mac · Music 1–2"], second: nil, stop: true))
    }

    @Test func aStateThatIsNotPlayingIsSaidInTheBar() {
        let status = Status(kind: .noSound, words: "No sound", reason: "", heardMs: nil)
        let now = ListenNow(what: ["Stage box · Vocal 1"], status: status)
        #expect(ListenBar(now: now).second == "No sound")
    }

    @Test func aMixFromTheMatrixHasALineForEachEar() async throws {
        let (core, listen, screen) = made()
        let (vocal, bass) = (try row(screen.listenPage, "Vocal"), try row(screen.listenPage, "Bass"))
        listen.play(left: vocal.left, right: bass.right)
        await settle(listen)
        #expect(core.listenPatch() == ListenPatch(left: vocal.left, right: bass.right))
        #expect(screen.listenBar?.lines == ["Left: Stage box · Vocal 1", "Right: Stage box · Bass 3"])
    }

    @Test func stopEndsItAndTheBarGoes() async throws {
        let (core, listen, screen) = made()
        screen.play(try row(screen.listenPage, "Vocal"))
        await listen.untilIdle()
        screen.stopListening()
        await settle(listen)
        #expect(core.listenPatch().isEmpty)
        #expect(screen.listenBar == nil)
    }

    @Test func aDeviceWithTwoStreamsNamesEach() {
        let (_, _, screen) = made()
        let mac = screen.listenPage.devices.first { $0.name == "Playback Mac" }
        #expect(mac?.groups.map(\.name) == ["Programme", "Cues"])
    }

    @Test func theCoreMeasuresTheRowsOfThePageWhileItIsShown() throws {
        let (core, _, screen) = made()
        screen.pane = .listen
        #expect(Set(core.levelsShown) == Set(screen.listenPage.devices.flatMap(\.groups).flatMap(\.rows).flatMap(\.levels)))
        screen.pane = .tree
        #expect(core.levelsShown.isEmpty)
    }

    @Test func theBarNamesTheDeviceItPlaysOn() {
        #expect(ListenBarView.title(.phone) == "Listening on this phone")
        #expect(ListenBarView.title(.pad) == "Listening on this iPad")
    }
}
