// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile
import Foundation
import Testing
@testable import AnywayAudio

/// Counts what it is told.
private final class Told: AnywayAudio.CoreObserver, @unchecked Sendable {
    private let lock = NSLock()
    private var n = 0
    var count: Int { lock.withLock { n } }
    func coreChanged() { lock.withLock { n += 1 } }
}

/// The sample's rows and columns as the tests name them.
private struct Sample {
    let data: ScreenData = RustScreenData(RouteView.sample())
    let rows: [String]
    let cols: [String]
    init() {
        rows = data.rows(folds: []).compactMap { if case .channel(let key, _, _) = $0 { key } else { nil } }
        cols = data.columns(folds: []).compactMap { if case .channel(let key, _, _) = $0 { key } else { nil } }
    }
    var left: String { cols[0] }
    /// The row of Stage 1-8 channel 8.
    var vox: String {
        // Each name isolated (the core's: a right-to-left one cannot reorder the line).
        rows.first {
            data.crossing(.locked, row: $0, col: left)?.from == "\u{2068}Stagebox A\u{2069} · \u{2068}Stage 1-8\u{2069} · 8 \u{2068}Vox\u{2069}"
        } ?? ""
    }
    /// The first engine column of the Lobby speaker.
    var lobby: String {
        data.columns(folds: []).compactMap {
            if case .channel(let key, "lobby", _) = $0 { key } else { nil }
        }.first ?? ""
    }
}

struct ViewModelsTests {
    @Test func theSampleDecodesWithListenFirst() throws {
        let s = RustScreenData(RouteView.sample())
        let cols = s.columns(folds: [])
        guard case .channel(let key, let device, _) = cols.first else { Issue.record("\(cols.first as Any)"); return }
        #expect(device == "\u{2}listen" && key.hasSuffix("\u{1}1"))
        #expect(s.rows(folds: []).contains { if case .location(_, let name, _) = $0 { name == "Stage" } else { false } })
    }

    @Test func aTraceFromListenLeftEndsOnThisPhone() throws {
        let t = try #require(RustScreenData(RouteView.sample()).trace(.listen(ear: .left)))
        #expect(t.sections.last?.steps.last?.kind == "Listen")
    }

    @Test func aCrossingDecodesOwnAndIsNotOwnWithoutIt() throws {
        let words = #""from":"Laptop · Laptop play · 1","to":"→ Laptop Out 1","state":"Off","then":"let go to connect","label":"Laptop play 1 → Laptop Out 1: off","short":"Laptop play 1 → Laptop Out 1""#
        let own = try JSONDecoder().decode(Crossing.self, from: Data("{\(words),\"own\":true}".utf8))
        #expect(own.own && own.then == "let go to connect")
        let not = try JSONDecoder().decode(Crossing.self, from: Data("{\(words),\"own\":false}".utf8))
        #expect(!not.own)
        // From a core before the field: not own.
        #expect(try !JSONDecoder().decode(Crossing.self, from: Data("{\(words)}".utf8)).own)
    }

    @Test func theSamplesLaptopOnItsOwnReceiveIsOwn() throws {
        let s = Sample()
        let laptop = s.data.columns(folds: []).compactMap {
            if case .channel(let key, "l", _) = $0 { key } else { nil }
        }
        let own = s.rows.flatMap { row in laptop.compactMap { s.data.crossing(.unlocked, row: row, col: $0) } }
            .filter(\.own)
        #expect(!own.isEmpty)
        #expect(own.allSatisfy { $0.from.hasPrefix("\u{2068}Laptop\u{2069} · ") })
        #expect(s.data.crossing(.locked, row: s.vox, col: s.left)?.own == false)
    }

    @Test func anUnknownCaseDecodesAsUnknown() throws {
        let json = Data(#"{"type":"fromTheFuture"}"#.utf8)
        #expect(try JSONDecoder().decode(DrawnRow.self, from: json) == .unknown)
        #expect(try JSONDecoder().decode(DrawnColumn.self, from: json) == .unknown)
        #expect(try JSONDecoder().decode(TraceFrom.self, from: json) == .unknown)
        #expect(try JSONDecoder().decode(Target.self, from: json) == .unknown)
        #expect(try JSONDecoder().decode(ValueOf.self, from: json) == .unknown)
        #expect(try JSONDecoder().decode(Open.self, from: json) == .unknown)
        #expect(try JSONDecoder().decode(Tap.self, from: json) == .unknown)
        #expect(try JSONDecoder().decode(ColTarget.self, from: json) == .unknown)
    }

    @Test func aNewWordFromANewerCoreDecodes() throws {
        let word = Data(#""fromTheFuture""#.utf8)
        #expect(try JSONDecoder().decode(StatusKind.self, from: word) == .unknown)
        #expect(try JSONDecoder().decode(Mark.self, from: word) == .unknown)
        #expect(try JSONDecoder().decode(StepKind.self, from: word) == .unknown)
        #expect(try JSONDecoder().decode(BlockKind.self, from: word) == .unknown)
        #expect(try JSONDecoder().decode(RowKind.self, from: word) == .unknown)
    }

    @Test func targetsAreWrittenAsTheCoreReadsThem() throws {
        let targets: [Target] = [
            .cell(row: "r", col: "c"), .deviceName(device: "amp"),
            .value(of: .route(row: "r", col: "c")),
            .value(of: .send(name: "n", destination: "192.0.2.1:5004", channel: 2)),
            .value(of: .receive(device: "amp", output: 1)), .value(of: .clock(device: "amp")),
            .value(of: .alert(device: "amp", id: "a#1#2", subscription: 2, send: nil)),
        ]
        for t in targets {
            let data = try JSONEncoder().encode(t)
            #expect(try JSONDecoder().decode(Target.self, from: data) == t)
            // The core reads it: an answer, not an error (which would decode as no tap).
            #expect(RustScreenData(RouteView.sample()).tap(.locked, t) != .nothing(why: ""))
        }
        for from: TraceFrom in [
            .send(name: "Stage 1-8", destination: "239.0.0.1:5004", channel: 1),
            .receive(device: "amp", output: 1), .input(device: "s", input: 1), .listen(ear: .right),
        ] {
            #expect(RustScreenData(RouteView.sample()).trace(from) != nil, "\(from)")
        }
    }

    @Test func everyScreenOfTheSampleDecodes() throws {
        let s = Sample()
        #expect(s.rows.count > 8 && s.cols.count > 4 && !s.vox.isEmpty && !s.lobby.isEmpty)
        let summary = s.data.summary(rows: [s.vox], cols: [s.left])
        #expect(summary.on && !summary.problem)
        let crossing = try #require(s.data.crossing(.locked, row: s.vox, col: s.left))
        #expect(crossing.then == "playing · let go to trace")
        #expect(s.data.crossing(.locked, row: "x", col: "y") == nil)
        let tree = try #require(s.data.tree(TreeOptions()))
        #expect(!tree.locations.isEmpty && tree.here == nil)
        #expect(tree.locations.contains { $0.roots.contains { !$0.branches.isEmpty } })
        let here = try #require(s.data.tree(TreeOptions(problemsOnly: false, fromHere: "c", folds: []))?.here)
        #expect(here.device == "c" && !here.receives.isEmpty && !here.sends.isEmpty)
        let alerts = s.data.alerts()
        #expect(alerts.first?.text == "Console mix: no sound arriving")
        for id in ["s", "c", "l", "amp", "lobby"] {
            #expect(s.data.devicePage(id)?.id == id, "\(id)")
        }
        let amp = try #require(s.data.devicePage("amp"))
        #expect(!amp.facts.isEmpty && !amp.outputs.isEmpty && !amp.receiveLines.isEmpty && !amp.alerts.isEmpty)
        #expect(s.data.devicePage("nothing") == nil)
        #expect(!s.data.suggest(except: "amp", typed: "F").isEmpty)
        #expect(s.data.question(except: "amp", typed: "House") == nil)
        #expect(s.data.question(except: "amp", typed: "house") != nil)
        let focused = s.data.focus("lobby").columns(folds: [])
        #expect(focused.allSatisfy { if case .channel(_, let d, _) = $0 { d == "lobby" || d == "\u{2}listen" } else { true } })
    }

    @Test func theMatrixDecodesWithTheGridsNamesAndRoutes() throws {
        let s = Sample()
        let m = try #require(s.data.matrix())
        let listen = try #require(m.receives.first)
        let phone = try #require(listen.devices.first)
        #expect(listen.name == "Listen" && phone.name == "This phone")
        let ears = try #require(phone.blocks.first)
        #expect(ears.kind == .listen && ears.channels.map(\.label) == ["Left", "Right"])
        #expect(ears.channels.map(\.target) == [.listen(ear: .left), .listen(ear: .right)])
        let stage = try #require(m.receives.first { $0.name == "Stage" })
        #expect(stage.location == ["Stage"])
        let box = try #require(stage.devices.first)
        #expect(box.name == "Stagebox A" && box.located == "Stage")
        let jack = try #require(box.blocks.first)
        #expect(jack.kind == .jack && jack.name == "JACK")
        #expect(jack.channels.first?.target == .output(device: box.key, index: 1))
        let group = try #require(m.sends.flatMap(\.devices).flatMap(\.groups).first { $0.name == "Stage 1-8" })
        let vox = try #require(group.channels.first { $0.n == 8 })
        #expect(vox.key == s.vox)
        #expect(vox.input == "Vox")
        #expect(m.route(row: vox.key, col: ears.channels[0].key)?.kind == .playing)
        #expect(m.route(row: vox.key, col: ears.channels[1].key) == nil)
    }

    @Test func aChannelRowFromAnOlderEngineHasNoInputName() throws {
        let json = #"{"key":"k","n":8,"label":"8","name":"Stage 1-8","destination":"239.0.0.1:5004"}"#
        let channel = try JSONDecoder().decode(RowChannel.self, from: Data(json.utf8))
        #expect(channel.input == "" && channel.label == "8")
    }

    @Test func foldsDecodeAsDrawn() throws {
        let s = Sample()
        let keys = s.data.rows(folds: []).compactMap { row -> String? in
            if case .location(let key, _, _) = row { key } else { nil }
        }
        let folded = s.data.rows(folds: Set(keys))
        #expect(folded.allSatisfy { if case .location(_, _, let fold) = $0 { fold != nil } else { false } })
        #expect(folded.contains { if case .location(_, _, let fold) = $0 { fold?.isEmpty == false } else { false } })
    }

    @Test func aTraceViewDecodesItsLinksAndTools() throws {
        let t = try #require(Sample().data.trace(.receive(device: "amp", output: 1)))
        #expect(!t.sections.isEmpty && !t.rows.isEmpty)
        #expect(t.sections.flatMap(\.steps).flatMap(\.what).contains { $0.opens != nil })
    }

    @Test func everyKindOfTapDecodes() throws {
        let s = Sample()
        let cell = Target.cell(row: s.vox, col: s.left)
        guard case .open(.trace(.listen(ear: .left))) = s.data.tap(.locked, cell) else {
            Issue.record("\(s.data.tap(.locked, cell))"); return
        }
        guard case .listen(.left, let source) = s.data.tap(.unlocked, cell) else {
            Issue.record("\(s.data.tap(.unlocked, cell))"); return
        }
        #expect(source.channel == 8)
        #expect(s.data.tap(.unlocked, .cell(row: s.vox, col: s.lobby)) == .plan(device: "lobby"))
        #expect(s.data.tap(.locked, .cell(row: "x", col: "y")) == .nothing(why: "no such crossing"))
        #expect(s.data.tap(.unlocked, .deviceName(device: "amp")) == .open(.device(device: "amp", editable: true)))
    }

    @Test func thePhoneOpensLocked() {
        #expect(CoreRules.lockDefault() == .locked)
    }

    /// Review of 73c34d23: unlocked is not remembered. Each start opens locked, whatever the
    /// last one left, and an earlier build's saved word is let go.
    @MainActor @Test func eachStartOpensLocked() throws {
        let defaults = try #require(UserDefaults(suiteName: "lock-\(UUID().uuidString)"))
        let start = { ScreenModel(core: FakeCore(), listen: ListenModel(core: FakeCore()), defaults: defaults) }
        let first = start()
        #expect(first.mode == .locked)
        first.toggleLock()
        #expect(first.mode == .unlocked)
        #expect(start().mode == .locked)
        defaults.set("unlocked", forKey: "anyway-route-lock")
        #expect(start().mode == .locked)
        #expect(defaults.string(forKey: "anyway-route-lock") == nil)
    }

    @Test func theFakeActsThroughTheSample() throws {
        let core = FakeCore()
        let s = Sample()
        let acted = try core.act(.unlocked, .cell(row: s.vox, col: s.lobby))
        #expect(acted.said.hasSuffix(" · done") && acted.open == nil)
        #expect(core.calls.last?.hasPrefix("act unlocked") == true)
        let looked = try core.act(.locked, .cell(row: s.vox, col: s.lobby))
        #expect(looked.said.isEmpty && looked.open != nil)
        #expect(core.calls.last?.hasPrefix("act locked") == true)
    }

    @Test func theFakeTogglesAnEarThroughSetListen() throws {
        let core = FakeCore()
        let s = Sample()
        let cell = Target.cell(row: s.vox, col: s.left)
        #expect(core.listenPatch().isEmpty)
        #expect(try core.act(.unlocked, cell).said.hasSuffix(" · done"))
        #expect(core.listenPatch().left?.channel == 8)
        #expect(core.calls.contains { $0.hasPrefix("setListen L=239.0.0.1:5004|Stage 1-8:8") })
        _ = try core.act(.unlocked, cell)
        #expect(core.listenPatch().isEmpty)
    }

    @Test func theFakesScreenCanBeSwappedAndTellsTheObserver() {
        let core = FakeCore()
        let told = Told()
        core.setObserver(told)
        core.screenData = RustScreenData(RouteView.sample()).focus("lobby")
        #expect(told.count == 1)
        #expect(core.screen().devicePage("amp") != nil)
        #expect(core.screen().columns(folds: []).count < RustScreenData(RouteView.sample()).columns(folds: []).count)
    }

    @Test func theRealCoreAnswersTheNewCalls() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("vm-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let core: RouteCore = RustCore(stateDir: dir.path, loopbackOnly: true)
        // The phone's two ears are there with no device at all.
        #expect(core.screen().columns(folds: []).filter { if case .channel = $0 { true } else { false } }.count == 2)
        #expect(["No devices", "Searching"].contains(core.linkWord()))
        #expect(core.listenNote() == "")
        #expect(throws: (any Error).self) { try core.act(.unlocked, .cell(row: "x", col: "y")) }
        #expect(throws: (any Error).self) { try core.setName(device: "gone", name: "n") }
    }

    /// An act that ran is not undone by a retry: an answer that does not decode is an act
    /// with nothing to say or open (and a line in the log), not a refusal.
    @Test func anActWhoseAnswerDoesNotDecodeIsStillDone() {
        #expect(RustCore.acted("not json") == Acted(said: "", open: nil))
        #expect(RustCore.acted(#"{"said":"x · done","open":null}"#) == Acted(said: "x · done", open: nil))
    }

    @Test func theFakeRecordsItsEdits() throws {
        let core = FakeCore()
        try core.setName(device: "amp", name: "Amp 2")
        try core.setLocation(device: "amp", text: "House")
        try core.setPortName(device: "amp", output: true, index: 1, name: "Main")
        #expect(core.calls == ["setName amp Amp 2", "setLocation amp House", "setPortName amp out 1 Main"])
        #expect(core.linkWord() == "Live")
    }
}
