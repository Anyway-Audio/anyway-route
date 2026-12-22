// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile
import Foundation

/// A core with made-up devices and streams, for building the screens before the real core
/// exists, for the Simulator (launch argument -fake-core) and for tests. Names and addresses are
/// invented. Its screen is the core's view of the mockups' sample system.
final class FakeCore: RouteCore, @unchecked Sendable {
    private let lock = NSLock()
    private var rows: [DeviceRow]
    private var details: [String: DeviceDetail]
    private var locked: Set<String> = []
    private let streamRows: [StreamRow]
    /// The sample's streams an ear can play, and how many channels of each it patches.
    private let sampleChannels: [String: UInt16]
    private var data: ScreenData
    private var patch = ListenPatch()
    private var ticks: UInt64 = 0
    private weak var observer: CoreObserver?
    /// Every call that changes something, as text, for tests.
    private(set) var calls: [String] = []
    /// What the core was told of the phone's audio session, in order, for tests.
    private(set) var audio: [Bool] = []
    /// While true, each listen waits (as the real core waits for an engine) until it is
    /// interrupted or this is set false again: for tests of quick picks.
    var holdListens: Bool {
        get { lock.withLock { holding } }
        set { lock.withLock { holding = newValue } }
    }
    private var holding = false
    private var listensUnderWay = 0
    private var interrupted = false
    /// An ear patched to this stream fails to start (cleared, the other ear plays on), as an
    /// engine that refuses would: for tests.
    var refuseStream: String? {
        get { lock.withLock { refusing } }
        set { lock.withLock { refusing = newValue } }
    }
    private var refusing: String?

    /// What the screens draw; setting it tells the observer, as a change on the network would.
    var screenData: ScreenData {
        get { lock.withLock { data } }
        set {
            lock.withLock { data = newValue }
            notify()
        }
    }

    init() {
        let sample = RustScreenData(RouteView.sample())
        data = sample
        sampleChannels = Self.channels(of: sample)
        streamRows = [
            StreamRow(id: "s-stage", name: "Stage out", origin: "Stage engine", format: "48 kHz L24", channels: 2),
            StreamRow(id: "s-dante", name: "Dante 8x8 1-8", origin: "Dante 8x8", format: "48 kHz L24", channels: 8),
            StreamRow(id: "s-booth", name: "Booth mix", origin: "Booth engine", format: "48 kHz L24", channels: 2),
        ]
        let groups = streamRows.map { s in
            FeedGroup(stream: s.name, options: (1...s.channels).map {
                FeedOption(stream: s.id, channel: $0, label: "\(s.name) · \($0)")
            })
        }
        func outputs(_ n: UInt16) -> [OutputPick] {
            (1...n).map { OutputPick(output: $0, label: "out \($0)", current: nil, groups: groups) }
        }
        let stage = DeviceRow(id: "d-stage", name: "Stage engine", kind: .engine, health: .fine, clockRole: "leader", clockState: "locked", reachable: true)
        let booth = DeviceRow(id: "d-booth", name: "Booth engine", kind: .engine, health: .fine, clockRole: "follower", clockState: "locked", reachable: true)
        let lobby = DeviceRow(id: "d-lobby", name: "Lobby engine", kind: .engine, health: .attention, clockRole: "follower", clockState: "no clock", reachable: true)
        let amp = DeviceRow(id: "d-amp", name: "Amp", kind: .aes70, health: .unknown, clockRole: "—", clockState: "—", reachable: true)
        let dante = DeviceRow(id: "d-dante", name: "Dante 8x8", kind: .dante, health: .unknown, clockRole: "—", clockState: "—", reachable: true)
        // In the core's order: by the name shown, without regard to case.
        rows = [amp, booth, dante, lobby, stage]
        details = [
            stage.id: DeviceDetail(row: stage, outputs: outputs(4), sends: [
                SendPick(send: 1, sendName: "Stage out", channel: 1, current: 1, inputs: [1, 2]),
                SendPick(send: 1, sendName: "Stage out", channel: 2, current: 2, inputs: [1, 2]),
            ], alerts: []),
            booth.id: DeviceDetail(row: booth, outputs: outputs(2), sends: [], alerts: []),
            lobby.id: DeviceDetail(row: lobby, outputs: outputs(2), sends: [], alerts: ["No sound arriving on out 1"]),
            amp.id: DeviceDetail(row: amp, outputs: [], sends: [], alerts: []),
            dante.id: DeviceDetail(row: dante, outputs: [], sends: [], alerts: []),
        ]
        locked = [booth.id]
    }

    /// The streams the sample's rows can put on an ear: what a tap on a Listen column names.
    private static func channels(of data: ScreenData) -> [String: UInt16] {
        let left = data.columns(folds: []).lazy.compactMap {
            if case .channel(let key, _, _) = $0 { key } else { nil }
        }.first
        guard let left else { return [:] }
        var channels: [String: UInt16] = [:]
        for case .channel(let row, _, _) in data.rows(folds: []) {
            guard case .listen(_, let source) = data.tap(.unlocked, .cell(row: row, col: left)) else { continue }
            channels[source.stream] = max(channels[source.stream] ?? 0, source.channel)
        }
        return channels
    }

    func screen() -> ScreenData { screenData }

    /// What the sample's `tap` says, with no engine called: an ear is toggled through
    /// `setListen`. Recorded once done, so it is the last call.
    func act(_ mode: Mode, _ target: Target) throws(CoreError) -> Acted {
        defer {
            let text = "act \(mode.rawValue) \(RustScreenData.json(target))"
            lock.withLock { calls.append(text) }
        }
        let data = screen()
        var said = ""
        if case .cell(let row, let col) = target, let c = data.crossing(mode, row: row, col: col) {
            said = "\(c.short) · done"
        }
        switch data.tap(mode, target) {
        case .plan:
            return Acted(said: said, open: nil)
        case .listen(let ear, let source):
            try setListen(CoreRules.listenToggle(listenPatch(), ear, source))
            return Acted(said: said, open: nil)
        case .open(let open):
            return Acted(said: "", open: open)
        case .nothing(let why):
            throw .refused(why)
        case .unknown:
            throw .refused("a tap this app does not know")
        }
    }

    func linkWord() -> String { "Live" }

    func listenNote() -> String { "" }

    func setName(device: String, name: String) throws(CoreError) {
        record("setName \(device) \(name)")
    }

    func setLocation(device: String, text: String) throws(CoreError) {
        record("setLocation \(device) \(text)")
    }

    func setPortName(device: String, output: Bool, index: UInt16, name: String) throws(CoreError) {
        record("setPortName \(device) \(output ? "out" : "in") \(index) \(name)")
    }

    private func record(_ call: String) {
        lock.withLock { calls.append(call) }
        notify()
    }

    func devices() -> [DeviceRow] { lock.withLock { rows } }

    func device(id: String) -> DeviceDetail? { lock.withLock { details[id] } }

    func setFeed(device: String, output: UInt16, option: FeedOption?) throws(CoreError) {
        try change(device, "setFeed \(device) \(output) \(option?.label ?? "—")") { (d: DeviceDetail) throws(CoreError) -> DeviceDetail in
            guard let i = d.outputs.firstIndex(where: { $0.output == output }) else { throw .notFound }
            var outputs = d.outputs
            let o = outputs[i]
            outputs[i] = OutputPick(output: o.output, label: o.label, current: option, groups: o.groups)
            return DeviceDetail(row: d.row, outputs: outputs, sends: d.sends, alerts: d.alerts)
        }
    }

    func setSendInput(device: String, send: UInt32, channel: UInt16, input: UInt16?) throws(CoreError) {
        try change(device, "setSendInput \(device) \(send).\(channel) \(input.map(String.init) ?? "—")") { (d: DeviceDetail) throws(CoreError) -> DeviceDetail in
            guard let i = d.sends.firstIndex(where: { $0.send == send && $0.channel == channel }) else { throw .notFound }
            var sends = d.sends
            let s = sends[i]
            sends[i] = SendPick(send: s.send, sendName: s.sendName, channel: s.channel, current: input, inputs: s.inputs)
            return DeviceDetail(row: d.row, outputs: d.outputs, sends: sends, alerts: d.alerts)
        }
    }

    func setAudioActive(_ active: Bool) {
        lock.withLock { audio.append(active) }
    }

    func addAddress(host: String, port: UInt16) {
        lock.withLock { calls.append("addAddress \(host) \(port)") }
    }

    func search() {
        lock.withLock { calls.append("search") }
    }

    func isSearching() -> Bool { false }

    /// The fake pairs any code the core's rule reads (see CoreRules.engineCode).
    func pair(code: String) throws(CoreError) -> String {
        lock.withLock { calls.append("pair \(code)") }
        guard let c = CoreRules.engineCode(code) else { throw .refused("not an Anyway engine code") }
        return addDevice(name: c.name)
    }

    func streams() -> [StreamRow] { streamRows }

    /// The core's rules (anyway-route-core's ListenPatch::check): a stream not on the network
    /// or a channel it does not have is refused, naming the ear, and nothing changes.
    func setListen(_ wanted: ListenPatch) throws(CoreError) {
        for (name, source) in [("L", wanted.left), ("R", wanted.right)] {
            guard let source else { continue }
            let found = streamRows.first(where: { $0.id == source.stream })?.channels ?? sampleChannels[source.stream]
            guard let channels = found else {
                throw .refused("Listen \(name): the stream is not on the network")
            }
            guard source.channel != 0, source.channel <= channels else {
                throw .refused("Listen \(name): no such channel: the stream has \(channels)")
            }
        }
        lock.withLock {
            calls.append("setListen L=\(Self.text(wanted.left)) R=\(Self.text(wanted.right))")
            listensUnderWay += 1
        }
        defer {
            lock.withLock {
                listensUnderWay -= 1
                if listensUnderWay == 0 { interrupted = false }
            }
        }
        while lock.withLock({ holding && !interrupted }) {
            Thread.sleep(forTimeInterval: 0.005)
        }
        let cut = lock.withLock {
            defer { interrupted = false }
            return interrupted
        }
        if cut { throw .refused("the listening stopped") }
        // An ear on the refused stream is cleared; the other plays on.
        let failed = lock.withLock { () -> String? in
            var kept = wanted
            let refused = refusing
            let left = kept.left != nil && kept.left?.stream == refused
            let right = kept.right != nil && kept.right?.stream == refused
            if left { kept.left = nil }
            if right { kept.right = nil }
            patch = kept
            ticks = 0
            return left && right ? "L and R" : left ? "L" : right ? "R" : nil
        }
        notify()
        if let failed { throw .refused("Listen \(failed): refused (made up)") }
    }

    func listenPatch() -> ListenPatch { lock.withLock { patch } }

    private static func text(_ s: ListenSource?) -> String {
        s.map { "\($0.stream):\($0.channel)" } ?? "—"
    }

    func interrupt() {
        lock.withLock {
            calls.append("interrupt")
            if listensUnderWay > 0 { interrupted = true }
        }
    }

    func stop() {
        lock.withLock {
            patch = ListenPatch()
            calls.append("stop")
        }
        notify()
    }

    /// Made-up stats for each ear, and the timing the core would give the patch.
    func listenReport() -> ListenReport? {
        lock.withLock {
            guard !patch.isEmpty else { return nil }
            ticks += 1
            let stats = ListenStats(state: "receiving", received: ticks * 1000, lost: 0, late: 0, duplicated: 0,
                                    reordered: 0, dropouts: 0, underrunFrames: 0, resyncs: 0,
                                    jitterMs: 0.4, longestDropoutMs: 0, delayMs: 92, marginMs: 31, rateCorrectionPpm: -3.2)
            let timing: ListenTiming = switch (patch.left, patch.right) {
            case let (l?, r?): l.stream == r.stream ? .oneStream : .byArrival("the streams are not timed by one clock")
            default: .oneEar
            }
            return ListenReport(
                left: patch.left.map { ListenEarReport(ear: .left, source: $0, stats: stats) },
                right: patch.right.map { ListenEarReport(ear: .right, source: $0, stats: stats) },
                timing: timing)
        }
    }

    func exportFiles() throws(CoreError) -> [URL] { [] }

    func setObserver(_ observer: CoreObserver?) { lock.withLock { self.observer = observer } }

    // Test hooks.

    /// Marks a device reachable or not, as a lost connection would.
    func setReachable(id: String, _ reachable: Bool) {
        lock.withLock {
            guard let d = details[id] else { return }
            let r = d.row
            let row = DeviceRow(id: r.id, name: r.name, displayName: r.displayName, kind: r.kind, health: r.health, clockRole: r.clockRole, clockState: r.clockState, reachable: reachable)
            details[id] = DeviceDetail(row: row, outputs: d.outputs, sends: d.sends, alerts: d.alerts)
            rows = rows.map { $0.id == id ? row : $0 }
        }
        notify()
    }

    /// Adds a device with the given name, for tests of names from the network.
    func addDevice(name: String) -> String {
        let id = "d-\(UUID().uuidString)"
        let row = DeviceRow(id: id, name: name, kind: .aes70, health: .unknown, clockRole: "—", clockState: "—", reachable: true)
        lock.withLock {
            rows.append(row)
            details[id] = DeviceDetail(row: row, outputs: [], sends: [], alerts: [])
        }
        notify()
        return id
    }

    private func change(_ id: String, _ call: String, _ edit: (DeviceDetail) throws(CoreError) -> DeviceDetail) throws(CoreError) {
        lock.lock()
        calls.append(call)
        guard let d = details[id] else { lock.unlock(); throw .notFound }
        guard d.row.reachable else { lock.unlock(); throw .unreachable }
        guard !locked.contains(id) else { lock.unlock(); throw .refused("locked") }
        do {
            details[id] = try edit(d)
        } catch {
            lock.unlock()
            throw error
        }
        lock.unlock()
        notify()
    }

    private func notify() {
        let o = lock.withLock { observer }
        o?.coreChanged()
    }
}
