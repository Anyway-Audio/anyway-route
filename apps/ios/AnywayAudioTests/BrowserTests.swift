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

    var addresses: [(String, UInt16)] { lock.withLock { added } }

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
    func device(id: String) -> DeviceDetail? { inner.device(id: id) }
    func setFeed(device: String, output: UInt16, option: FeedOption?) throws(CoreError) {
        try inner.setFeed(device: device, output: output, option: option)
    }
    func setSendInput(device: String, send: UInt32, channel: UInt16, input: UInt16?) throws(CoreError) {
        try inner.setSendInput(device: device, send: send, channel: channel, input: input)
    }
    func addAddress(host: String, port: UInt16) { lock.withLock { added.append((host, port)) } }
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

struct BrowserTests {
    @Test func findsAnnouncedService() async throws {
        let listener = try NWListener(using: .tcp, on: .any)
        listener.service = NWListener.Service(name: "Browser Test \(UUID().uuidString.prefix(8))", type: "_oca._tcp")
        listener.newConnectionHandler = { $0.start(queue: .global()); $0.cancel() }
        listener.start(queue: .global())
        defer { listener.cancel() }
        var port: UInt16?
        for _ in 0..<100 where port == nil {
            port = listener.port?.rawValue
            if port == 0 { port = nil }
            try await Task.sleep(for: .milliseconds(50))
        }
        let want = try #require(port)

        let core = RecordingCore()
        let browser = Browser(core: core)
        browser.start()
        defer { browser.stop() }
        for _ in 0..<100 where !core.addresses.contains(where: { $0.1 == want }) {
            try await Task.sleep(for: .milliseconds(100))
        }
        let found = try #require(core.addresses.first { $0.1 == want })
        // An IPv4 address the core can dial, with no interface suffix.
        #expect(IPv4Address(found.0) != nil)
        #expect(!found.0.contains("%"))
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
