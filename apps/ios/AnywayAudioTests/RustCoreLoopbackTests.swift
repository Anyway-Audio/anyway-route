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
    let core = RustCore(stateDir: stateDir())

    func engineRow() async -> DeviceRow? {
        core.addAddress(host: engine!.host, port: engine!.port)
        _ = await until(5) { core.devices().contains { $0.kind == .engine && $0.reachable } }
        return core.devices().first { $0.kind == .engine && $0.reachable }
    }

    @Test func seesLoopbackEngine() async {
        #expect(await engineRow() != nil)
    }

    @Test func setFeedRoundTrips() async throws {
        let row = try #require(await engineRow())
        _ = await until(5) { core.device(id: row.id)?.outputs.first?.groups.isEmpty == false }
        let detail = try #require(core.device(id: row.id))
        let output = try #require(detail.outputs.first)
        let option = try #require(output.groups.first?.options.first, "no stream to feed from")
        try core.setFeed(device: row.id, output: output.output, option: option)
        #expect(await until(3) { core.device(id: row.id)?.outputs.first?.current == option })
        try core.setFeed(device: row.id, output: output.output, option: nil)
        #expect(await until(3) { core.device(id: row.id)?.outputs.first?.current == nil })
    }

    /// The stream named in ANYWAY_STREAM (another machine's send, heard over SAP on the phone's
    /// interface), else the first seen. SAP announces every 30 s or so: up to 35 s.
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
