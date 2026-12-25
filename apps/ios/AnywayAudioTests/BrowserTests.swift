// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Network
import Testing
@testable import AnywayAudio

/// A fake core that also keeps every address it was given, safely across threads.
final class RecordingCore: RouteCore, @unchecked Sendable {
    private let inner = FakeCore()
    private let lock = NSLock()
    private var added: [(String, UInt16)] = []
    private var heard: [(host: String, port: UInt16, name: String)] = []

    /// What was given to `addAddress`: what the person chose, saved by the core once reached.
    var addresses: [(String, UInt16)] { lock.withLock { added } }
    /// What was given to `foundNearby`, every call.
    var nearby: [(host: String, port: UInt16, name: String)] { lock.withLock { heard } }

    func screen() -> ScreenData { inner.screen() }
    func act(_ mode: Mode, _ target: Target) throws(CoreError) -> Acted { try inner.act(mode, target) }
    func linkWord() -> String { inner.linkWord() }
    func listenNote() -> String { inner.listenNote() }
    func setName(device: String, name: String) throws(CoreError) { try inner.setName(device: device, name: name) }
    func setLocation(device: String, text: String) throws(CoreError) { try inner.setLocation(device: device, text: text) }
    func setPortName(device: String, output: Bool, index: UInt16, name: String) throws(CoreError) {
        try inner.setPortName(device: device, output: output, index: index, name: name)
    }
    func devices() -> [DeviceRow] { inner.devices() }
    func addAddress(host: String, port: UInt16) -> String? { lock.withLock { added.append((host, port)) }; return nil }
    func foundNearby(host: String, port: UInt16, name: String) {
        lock.withLock { heard.append((host, port, name)) }
    }
    func search() { inner.search() }
    func isSearching() -> Bool { inner.isSearching() }
    func askEngine(code: String) throws(CoreError) -> Shown { try inner.askEngine(code: code) }
    func pair(shown: Shown, replaces: Shown?) throws(CoreError) -> String { try inner.pair(shown: shown, replaces: replaces) }
    func streams() -> [StreamRow] { inner.streams() }
    func setListen(_ patch: ListenPatch) throws(CoreError) { try inner.setListen(patch) }
    func listenPatch() -> ListenPatch { inner.listenPatch() }
    func listenReport() -> ListenReport? { inner.listenReport() }
    func stop() { inner.stop() }
    func exportFiles() throws(CoreError) -> [URL] { try inner.exportFiles() }
    func setAudioActive(_ active: Bool) { inner.setAudioActive(active) }
    func setObserver(_ observer: CoreObserver?) { inner.setObserver(observer) }
}

/// An `_oca._tcp` service announced by Bonjour on the Mac, which counts every connection
/// made to it.
private final class Announced: @unchecked Sendable {
    let name = "Browser Test \(UUID().uuidString.prefix(8))"
    private let listener: NWListener
    private let lock = NSLock()
    private var opened = 0
    /// How many connections were made to it.
    var connections: Int { lock.withLock { opened } }

    init() throws {
        // On loopback only (127.0.0.1): another controller on the network that hears it cannot
        // connect to it (one did, and the count was its).
        let parameters = NWParameters.tcp
        parameters.requiredInterfaceType = .loopback
        parameters.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: .any)
        listener = try NWListener(using: parameters)
        listener.service = NWListener.Service(name: name, type: "_oca._tcp")
        listener.newConnectionHandler = { [weak self] connection in
            self?.lock.withLock { self?.opened += 1 }
            connection.start(queue: .global())
            connection.cancel()
        }
        listener.start(queue: .global())
    }

    /// Its port, once it listens.
    func port() async throws -> UInt16 {
        for _ in 0..<100 {
            if let p = listener.port?.rawValue, p != 0 { return p }
            try await Task.sleep(for: .milliseconds(50))
        }
        throw CancellationError()
    }

    deinit { listener.cancel() }
}

/// Waits up to `seconds` for `what`.
private func until(_ seconds: Double, _ what: () -> Bool) async -> Bool {
    let end = Date().addingTimeInterval(seconds)
    while Date() < end {
        if what() { return true }
        try? await Task.sleep(for: .milliseconds(50))
    }
    return what()
}

@Suite(.serialized)
struct BrowserTests {
    /// A device heard by Bonjour goes to `foundNearby` by its service's name, with an IPv4
    /// address the core can dial; never to `addAddress`, which saves it as the person's (the
    /// core's own test, a_device_heard_nearby_is_mirrored_by_the_rule_and_never_saved, shows
    /// what `foundNearby` is given is not in the saved list after a restart).
    @Test func aHeardDeviceIsFoundNearbyNeverAdded() async throws {
        let service = try Announced()
        let want = try await service.port()
        let core = RecordingCore()
        let browser = Browser(core: core)
        browser.start()
        defer { browser.stop() }
        _ = await until(10) { core.nearby.contains { $0.port == want } }
        let found = try #require(core.nearby.first { $0.port == want })
        #expect(IPv4Address(found.host) != nil)
        #expect(!found.host.contains("%"))
        #expect(found.name == service.name)
        #expect(core.addresses.isEmpty)
    }

    /// The address is learnt by DNS-SD, not by connecting: a device the core's rule refuses
    /// (this core refuses every one) has had no connection from the phone.
    @Test func noConnectionIsOpenedToLearnTheAddress() async throws {
        let service = try Announced()
        let want = try await service.port()
        let core = RecordingCore()
        let browser = Browser(core: core)
        browser.start()
        defer { browser.stop() }
        _ = await until(10) { core.nearby.contains { $0.port == want } }
        #expect(core.nearby.contains { $0.port == want })
        try await Task.sleep(for: .seconds(1))
        #expect(service.connections == 0)
    }

    /// A device still heard is told to the core again and again (the core drops one a minute
    /// after it was last told): at least every 30 s, here every 200 ms so that the test is quick.
    /// One heard for 90 s has been told at least three times, the last under 30 s ago.
    @Test func aDeviceStillHeardIsToldAgain() async throws {
        #expect(Browser.refresh <= .seconds(30))
        let service = try Announced()
        let want = try await service.port()
        let core = RecordingCore()
        let browser = Browser(core: core, refresh: .milliseconds(200))
        browser.start()
        defer { browser.stop() }
        let told = { core.nearby.filter { $0.port == want }.count }
        _ = await until(10) { told() >= 4 }
        #expect(told() >= 4)
    }
}

/// The browser's limits, and what it will look up.
struct BrowserLimitTests {
    /// Only a target named in .local. is looked up, and by multicast: a responder that names a
    /// public host would have the phone ask ordinary DNS for it.
    @Test func aTargetOutsideDotLocalIsNeverLookedUp() {
        var ended: [Browser.Heard?] = []
        let queue = DispatchQueue(label: "test")
        for target in ["printer.example.com.", "evil" + ".local.example.com.", "local.", "amp" + ".local"] {
            let r = Resolve(name: "x", type: "_oca._tcp", domain: "local.", interface: 0, queue: queue) { ended.append($0) }
            r.resolved(0, target, 65000)
            #expect(r.lookedUp.isEmpty, "\(target)")
        }
        #expect(ended.count == 4 && ended.allSatisfy { $0 == nil })
        let r = Resolve(name: "x", type: "_oca._tcp", domain: "local.", interface: 0, queue: queue) { _ in }
        // Built, so that no host name is written out in the source.
        let onLink = "Amp-2" + ".LOCAL."
        r.resolved(0, onLink, 65000)
        #expect(r.lookedUp == [onLink])
        r.cancel()
    }

    /// A new name is resolved before one asked again (a refresh), so a real device does not
    /// wait behind dead names repeated.
    @Test func aNewNameGoesAheadOfRepeats() {
        var gate = ResolveGate(most: 1)
        let began = [
            gate.begin("busy"),
            gate.begin("old-1", again: true),
            gate.begin("old-2", again: true),
            gate.begin("new"),
        ]
        #expect(began == [true, false, false, false])
        #expect(gate.waiting == ["new", "old-1", "old-2"])
        let next = gate.end("busy")
        #expect(next == "new")
    }

    /// What the browser keeps of what it lists is capped (as the core keeps at most 256
    /// heard), those it has heard first.
    @Test func theListIsCapped() {
        let keys = (0..<300).map { "k\($0)" }
        let heard = Dictionary(uniqueKeysWithValues: ["k290", "k299", "k5"].enumerated().map {
            ($1, Browser.Heard(host: "192.0.2.\($0 + 1)", port: 65000, name: $1))
        })
        let kept = Browser.kept(keys, heard: heard)
        #expect(kept.count == Browser.mostListed && Browser.mostListed == 256)
        #expect(Set(heard.keys).isSubset(of: kept))
    }

    /// One host announcing many names cannot take every slot: at most four of its names it was
    /// heard at come first, and another host's device, heard or not yet, is still kept.
    @Test func oneHostWithManyNamesLeavesRoomForAnother() {
        let flood = (0..<300).map { "flood-\($0)" }
        var heard = Dictionary(uniqueKeysWithValues: flood.map {
            ($0, Browser.Heard(host: "192.0.2.7", port: 65000, name: $0))
        })
        let keys = flood + ["real"]
        // Not yet resolved: kept all the same.
        #expect(Browser.kept(keys, heard: heard).contains("real"))
        // Resolved, on another host: kept, ahead of the flood.
        heard["real"] = Browser.Heard(host: "192.0.2.8", port: 65000, name: "real")
        #expect(Browser.kept(keys, heard: heard).contains("real"))
        // Names never heard all get a turn, though more are announced than are kept.
        let many = (0..<400).map { "new-\($0)" }
        let turns = (0..<4).map { Browser.kept(many, heard: [:], turn: $0) }
        #expect(turns.reduce(Set<String>()) { $0.union($1) } == Set(many))
    }

    /// A lookup that does not answer is given up soon, so dead names hold nothing up long.
    @Test func aLookupIsGivenUpWithinThreeSeconds() {
        #expect(Browser.resolveLimit <= .seconds(3))
    }
}

/// The app searches again by itself while no engine answers: on coming to the front and on a
/// network change, at most once every 30 s and never while a search is under way.
@MainActor
struct ReSearchTests {
    let core = FakeCore()
    let model: DevicesModel
    var t = ContinuousClock.now

    init() {
        model = DevicesModel(core: core)
        for d in core.devices() { core.setReachable(id: d.id, false) }
    }

    var searches: Int { core.calls.filter { $0 == "search" }.count }

    @Test mutating func aSearchOnForegroundThenNotAgainSoonThenOnANetworkChange() {
        let start = t
        model.now = { [start] in start }
        model.cameToFront()
        #expect(searches == 1, "foreground with no engine: one search")
        model.now = { start + .seconds(10) }
        model.cameToFront()
        #expect(searches == 1, "10 s later: none")
        model.now = { start + .seconds(40) }
        model.networkChanged()
        #expect(searches == 2, "a network change at 40 s: one")
    }

    @Test func noneWhileASearchRuns() {
        core.searching = true
        model.cameToFront()
        model.networkChanged()
        #expect(searches == 0)
    }

    /// A network change 10 s after a search (the app opened before Wi-Fi joined) is not
    /// dropped: the search it missed runs when the gap ends, once.
    @Test func aNetworkChangeInTheGapIsMadeUpWhenTheGapEnds() {
        let start = t
        var waits: [(Duration, @MainActor () -> Void)] = []
        model.later = { waits.append(($0, $1)) }
        model.now = { start }
        model.cameToFront()
        model.now = { start + .seconds(10) }
        model.networkChanged()
        model.networkChanged()
        #expect(searches == 1, "not in the gap")
        #expect(waits.count == 1 && waits[0].0 == .seconds(20), "one wait, to the gap's end")
        model.now = { start + .seconds(30) }
        waits[0].1()
        #expect(searches == 2, "made up when the gap ends")
        model.now = { start + .seconds(31) }
        model.cameToFront()
        #expect(searches == 2, "a new gap")
    }

    /// A network change while a search runs is made up when that search ends, whatever the gap
    /// (the search was of the network before).
    @Test func aNetworkChangeDuringASearchIsMadeUpWhenItEnds() {
        let start = t
        model.now = { start }
        model.cameToFront()
        core.searching = true
        model.refresh()
        model.now = { start + .seconds(5) }
        model.networkChanged()
        #expect(searches == 1)
        core.searching = false
        model.refresh()
        #expect(searches == 2, "made up when the search ends")
        core.searching = false
        model.refresh()
        #expect(searches == 2, "once")
    }

    /// No search is made up once an engine is reachable, nor when none was missed.
    @Test func noneMadeUpWithAnEngineReachableOrNoneMissed() {
        let start = t
        var waits: [(Duration, @MainActor () -> Void)] = []
        model.later = { waits.append(($0, $1)) }
        model.now = { start }
        model.cameToFront()
        model.now = { start + .seconds(10) }
        model.networkChanged()
        core.setReachable(id: "d-stage", true)
        model.now = { start + .seconds(30) }
        waits.forEach { $0.1() }
        #expect(searches == 1)
        core.setReachable(id: "d-stage", false)
        core.searching = true
        model.refresh()
        core.searching = false
        model.refresh()
        #expect(searches == 1, "a search ending owes nothing by itself")
    }

    @Test func noneWithAnEngineReachable() {
        core.setReachable(id: "d-stage", true)
        model.cameToFront()
        model.networkChanged()
        #expect(searches == 0)
    }
}

@MainActor
struct AddAddressTests {
    @Test func addsAHostWithTheDefaultPort() {
        let core = FakeCore()
        let m = DevicesModel(core: core)
        #expect(m.addAddress(host: " 192.0.2.10 ", port: "65000"))
        #expect(core.calls.last == "addAddress 192.0.2.10 65000")
    }

    @Test func refusesABadPortOrNoHost() {
        let core = FakeCore()
        let m = DevicesModel(core: core)
        #expect(!m.addAddress(host: "192.0.2.10", port: "70000"))
        #expect(!m.addAddress(host: "192.0.2.10", port: "x"))
        #expect(!m.addAddress(host: "  ", port: "65000"))
        #expect(!core.calls.contains { $0.hasPrefix("addAddress") })
    }
}
