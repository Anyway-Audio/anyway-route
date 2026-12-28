// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

/// The real core against an engine on the Mac's loopback, which scripts/test-core.sh starts
/// (with --ptp never) and names in ANYWAY_ENGINE (host:port). Without it these are skipped.
private let engine: (host: String, port: UInt16)? = {
    guard let text = ProcessInfo.processInfo.environment["ANYWAY_ENGINE"],
          let colon = text.lastIndex(of: ":"),
          let port = UInt16(text[text.index(after: colon)...])
    else { return nil }
    return (String(text[..<colon]), port)
}()

private func until(_ seconds: Double, _ what: () -> Bool) async -> Bool {
    let end = Date().addingTimeInterval(seconds)
    while Date() < end {
        if what() { return true }
        try? await Task.sleep(for: .milliseconds(100))
    }
    return what()
}

private func stateDir() -> String {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("core-\(UUID().uuidString)")
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir.path
}

@Suite(.enabled(if: engine != nil, "no loopback engine (scripts/test-core.sh starts one)"), .serialized)
struct RustCoreLoopbackTests {
    let core = RustCore(stateDir: stateDir(), loopbackOnly: true)

    /// The engine at the address the test gives, added as a person adds one: whoever answers there
    /// first is the one meant, and nothing is asked.
    func engineRow() async -> DeviceRow? {
        core.addAddress(host: engine!.host, port: engine!.port)
        _ = await until(5) { core.devices().contains { $0.kind == .engine && $0.reachable } }
        return core.devices().first { $0.kind == .engine && $0.reachable }
    }

    /// The whole way of a first evening, on the real core: a device that answers is planned on and
    /// written to, and nobody is asked whether they may.
    @Test func whatAnswersCanBeUsedAtOnce() async throws {
        let row = try #require(await engineRow())
        #expect(core.question(device: row.id) == nil)
        let page = try #require(core.screen().devicePage(row.id))
        #expect(page.facts.contains { $0.label == "Version" } && !page.facts.contains { $0.value == "—" })
        let place = page.location
        try core.setLocation(device: row.id, text: "Living Room")
        try core.setLocation(device: row.id, text: place)
        let screen = core.screen()
        let matrix = try #require(screen.matrix())
        let device = try #require(matrix.sends.flatMap(\.devices).first { $0.key == row.id && !$0.groups.isEmpty })
        let send = try #require(device.groups.first?.channels.first)
        let output = try #require(matrix.receives.flatMap(\.devices).first { $0.key == row.id }?.blocks.first?.channels.first)
        #expect(!core.screenLock.press("Locked", downAgo: .zero))
        let acted = try core.act(.edit, .cell(row: send.key, col: output.key))
        #expect(acted.ask == nil && !acted.said.isEmpty)
        #expect(core.screenLock.state(core.screen()).word == "Take 1")
        // Nothing is left behind on the engine: taken back before TAKE.
        _ = core.screenLock.cancel()
    }

    @Test func seesLoopbackEngine() async {
        #expect(await engineRow() != nil)
    }

    /// The stream named in ANYWAY_STREAM, else the first seen: one the engine lists, as the
    /// core is held to loopback (LoopbackOnly: no SAP, so nothing of the network around is
    /// heard). Up to 35 s.
    @Test func listenToLoopbackSend() async throws {
        _ = await engineRow()
        let wanted = ProcessInfo.processInfo.environment["ANYWAY_STREAM"]
        let pick = { core.streams().first { wanted == nil || $0.name == wanted } }
        _ = await until(35) { pick() != nil }
        print("LOOPBACK streams seen: \(core.streams().map(\.name))")
        let stream = try #require(pick(), "no stream seen")
        let source = ListenSource(stream: stream.id, channel: 1)
        try core.setListen(ListenPatch(left: source, right: source))
        defer { core.stop() }
        let measured = { core.listenReport()?.left?.stats }
        #expect(await until(3) { (measured()?.received ?? 0) > 100 })
        #expect(await until(5) { measured()?.state == "playing" })
        #expect(core.listenReport()?.timing == .oneStream)
        let stats = measured()
        print("LOOPBACK stream \(stream.name) state \(stats?.state ?? "-") received \(stats?.received ?? 0) lost \(stats?.lost ?? 0)")
    }
}
