// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import dnssd
import Network
import Testing
@testable import AnywayAudio

/// The start screen and the planned line: what they say, and by what.
@MainActor
struct ScreensTests {
    private func made(lock: String = "edit") -> (FakeCore, ScreenModel) {
        let defaults = UserDefaults(suiteName: "screens-\(UUID().uuidString)")!
        defaults.set(true, forKey: "fake-core")
        defaults.set(lock, forKey: "open-lock")
        let core = FakeCore()
        let changes = CoreChanges()
        core.setObserver(changes)
        let listen = ListenModel(core: core, changes: changes, session: FakeSession())
        let screen = ScreenModel(core: core, listen: listen, changes: changes, defaults: defaults)
        screen.cameToFront()
        return (core, screen)
    }

    private func firstCell(_ screen: ScreenModel) throws -> (String, String) {
        let cols = screen.columns.compactMap { c in if case .channel(let key, _, _) = c { key } else { nil } }
        for case .channel(let row, _, _) in screen.rows {
            for col in cols where screen.data.tap(.edit, .cell(row: row, col: col)) == .edit { return (row, col) }
        }
        throw CoreError.notFound
    }

    @Test func thePlannedLineSaysTheLastChangeAndHowMany() async throws {
        let (_, screen) = made()
        #expect(screen.plannedCount == 0)
        let (row, col) = try firstCell(screen)
        screen.tap(row: row, col: col)
        try await Task.sleep(for: .milliseconds(200))
        #expect(screen.plannedCount == 1)
        #expect(!screen.lastSaid.isEmpty)
        screen.cancelEdits()
        #expect(screen.plannedCount == 0)
    }

    @Test func noDeviceKnownIsTheStartScreenAndASilentOneIsNot() {
        let core = FakeCore()
        let devices = DevicesModel(core: core)
        #expect(!devices.noneKnown)
        core.forgetAll()
        devices.refresh()
        #expect(devices.noneKnown)
        core.addGone(1)
        devices.refresh()
        #expect(!devices.noneKnown)
    }

    @Test func theLastSearchIsTheTimeItEnded() {
        let core = FakeCore()
        core.forgetAll()
        let devices = DevicesModel(core: core)
        let then = Date(timeIntervalSince1970: 1_000_000)
        devices.wall = { then }
        #expect(devices.lastSearch == nil && devices.startWord == nil)
        core.holdSearch = true
        devices.search()
        #expect(devices.startWord == "Looking")
        #expect(devices.lastSearch == nil)
        core.holdSearch = false
        devices.refresh()
        #expect(devices.lastSearch == then)
        #expect(devices.startWord == nil)
    }

    @Test func onlyTheSystemsRefusalSaysAccessIsOff() {
        let denied = NWError.dns(DNSServiceErrorType(kDNSServiceErr_PolicyDenied))
        #expect(Browser.denied(.waiting(denied)) == true)
        #expect(Browser.denied(.failed(denied)) == true)
        #expect(Browser.denied(.ready) == false)
        #expect(Browser.denied(.waiting(.posix(.ENETDOWN))) == nil)
        #expect(Browser.denied(.setup) == nil)
        let core = FakeCore()
        core.forgetAll()
        let devices = DevicesModel(core: core)
        devices.accessDenied = true
        #expect(devices.startWord == "No access")
    }

    @Test func theAddressNamesItsKind() {
        #expect(LocalNetwork.words(kind: .wifi, address: "192.0.2.23") == "Wi-Fi, 192.0.2.23")
        #expect(LocalNetwork.words(kind: .wiredEthernet, address: "192.0.2.23") == "Ethernet, 192.0.2.23")
        #expect(LocalNetwork.words(kind: nil, address: nil) == "no network")
    }

    @Test func anAlertSaysWhereAndSinceWhen() throws {
        let core = FakeCore()
        let alert = try #require(core.screen().alerts().first)
        print("ALERTFACTS \(alert.title ?? "nil") | \(alert.`where` ?? "nil") | \(alert.press ?? "nil") | \(alert.source ?? "") | \(alert.detail ?? "") | \(alert.since) | \(alert.level) | \(alert.text)")
        #expect(alert.title?.isEmpty == false)
        #expect(alert.press != nil && alert.`where`?.isEmpty == false)
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .current
        var a = alert
        a.`where` = "Lobby Pi · Line L"
        a.source = "Source: Music"
        a.detail = "No packets."
        #expect(a.known == "Source: Music. No packets.")
        let at = Date(timeIntervalSince1970: Double(a.since) / 1000)
        if a.since > 0 {
            #expect(a.place(today: at, calendar: calendar) == "Lobby Pi · Line L · since " + at.formatted(.dateTime.hour().minute()))
            #expect(a.place(today: at.addingTimeInterval(3 * 86_400), calendar: calendar).contains(
                at.formatted(.dateTime.day().month(.abbreviated))))
        } else {
            #expect(a.place() == "Lobby Pi · Line L")
        }
    }

    /// The system's question makes the scene inactive: what the browser says behind it is held,
    /// and only a refusal that comes back afterwards is shown.
    @Test func aRefusalBehindThePermissionQuestionIsNotShown() {
        let core = FakeCore()
        core.forgetAll()
        let devices = DevicesModel(core: core)
        var browsed = 0
        devices.browseAgain = { browsed += 1 }
        devices.sceneActive(false)
        devices.accessDenied = true
        #expect(!devices.accessDenied && devices.startWord == nil)
        // Answered: active again. The held word is dropped and the network browsed anew.
        devices.sceneActive(true)
        #expect(!devices.accessDenied && browsed == 1)
        // Refused indeed: it comes back, and is shown.
        devices.accessDenied = true
        #expect(devices.accessDenied && devices.startWord == "No access")
        // Back from Settings, the same once more.
        devices.sceneActive(false)
        devices.sceneActive(true)
        #expect(!devices.accessDenied && browsed == 2)
        // With nothing refused, a return does not browse anew.
        devices.sceneActive(false)
        devices.sceneActive(true)
        #expect(browsed == 2)
    }

    /// A device's page follows the levels of what it lists; left, the matrix's again.
    @Test func aDevicePageAsksForTheLevelsOfItsChannels() throws {
        let (core, screen) = made()
        screen.showDrawn(["a drawn key"])
        screen.devicePath = ["s"]
        let page = try #require(screen.whole.devicePage("s"))
        #expect(!page.sent.isEmpty)
        #expect(core.levelsShown == (page.sent + page.played).map(\.key))
        screen.devicePath = []
        #expect(core.levelsShown == ["a drawn key"])
    }

    @Test func theLongSamplePageHasEveryKindOfRow() throws {
        let core = FakeCore()
        core.longPage = true
        let page = try #require(core.shownPage(core.screen().devicePage("s")))
        #expect(page.sent.count > 8)
        #expect(page.sent.contains { $0.words == "Not routed" && $0.mark == nil })
        #expect(page.sent.contains { $0.problem })
        #expect(page.played.contains { $0.words == "No source" && $0.opens == nil })
    }
}
