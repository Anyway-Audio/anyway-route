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
    func addAddress(host: String, port: UInt16) { lock.withLock { added.append((host, port)) } }
    func foundNearby(host: String, port: UInt16, name: String) {
        lock.withLock { heard.append((host, port, name)) }
    }
    func search() { inner.search() }
    func isSearching() -> Bool { inner.isSearching() }
    func pair(code: String) throws(CoreError) -> String { try inner.pair(code: code) }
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
        listener = try NWListener(using: .tcp, on: .any)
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
