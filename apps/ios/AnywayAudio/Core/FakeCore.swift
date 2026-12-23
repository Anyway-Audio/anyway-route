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

    /// While set, each edit of a device is refused with it, as an engine would: for tests.
    var refusal: CoreError? {
        get { lock.withLock { editRefusal } }
        set { lock.withLock { editRefusal = newValue } }
    }
    private var editRefusal: CoreError?

    /// The edit recorded as this waits a moment before it is carried out, as a slow engine
    /// would: for tests.
    var slowEdit: String? {
        get { lock.withLock { slow } }
        set { lock.withLock { slow = newValue } }
    }
    private var slow: String?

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
        let stage = DeviceRow(id: "d-stage", name: "Stage engine", kind: .engine, health: .fine, clockRole: "leader", clockState: "locked", reachable: true)
        let booth = DeviceRow(id: "d-booth", name: "Booth engine", kind: .engine, health: .fine, clockRole: "follower", clockState: "locked", reachable: true)
        let lobby = DeviceRow(id: "d-lobby", name: "Lobby engine", kind: .engine, health: .attention, clockRole: "follower", clockState: "no clock", reachable: true)
        let amp = DeviceRow(id: "d-amp", name: "Amp", kind: .aes70, health: .unknown, clockRole: "—", clockState: "—", reachable: true)
        let dante = DeviceRow(id: "d-dante", name: "Dante 8x8", kind: .dante, health: .unknown, clockRole: "—", clockState: "—", reachable: true)
        // In the core's order: by the name shown, without regard to case.
        rows = [amp, booth, dante, lobby, stage]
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
        try act(mode, target, wanted: nil)
    }

    /// As the core's act_to: an ear is set to the state wanted, not toggled. Recorded with "to
    /// on" or "to off".
    func act(_ mode: Mode, _ target: Target, on: Bool) throws(CoreError) -> Acted {
        try act(mode, target, wanted: on)
    }

    /// How many acts still to refuse, as an engine would (-fake-refuse-acts, UI tests).
    var refuseActs: Int {
        get { lock.withLock { refusalsLeft } }
        set { lock.withLock { refusalsLeft = newValue } }
    }
    private var refusalsLeft = 0

    /// While true, act number `n` (from 0, counted from the first act) waits until
    /// `letAct(n)`, as an engine slow to answer would: for tests of acts that overlap.
    var holdActs: Bool {
        get { lock.withLock { holdingActs } }
        set { lock.withLock { holdingActs = newValue } }
    }
    private var holdingActs = false
    private var actsBegun = 0
    /// How many acts have begun: each is numbered by when it began (`letAct`).
    var begun: Int { lock.withLock { actsBegun } }
    private var actsLet: Set<Int> = []

    /// Lets act number `n` go on.
    func letAct(_ n: Int) {
        lock.withLock { _ = actsLet.insert(n) }
    }

    private func act(_ mode: Mode, _ target: Target, wanted: Bool?) throws(CoreError) -> Acted {
        let number = lock.withLock {
            actsBegun += 1
            return actsBegun - 1
        }
        while lock.withLock({ holdingActs && !actsLet.contains(number) }) {
            Thread.sleep(forTimeInterval: 0.005)
        }
        let refuse: Bool = lock.withLock {
            guard refusalsLeft > 0 else { return false }
            refusalsLeft -= 1
            return true
        }
        if refuse {
            lock.withLock { calls.append("act refused") }
            throw .refused("the fake engine refused it")
        }
        defer {
            let to = wanted.map { $0 ? " to on" : " to off" } ?? ""
            let text = "act \(mode.rawValue) \(RustScreenData.json(target))\(to)"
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
            let now = listenPatch()
            try setListen(wanted.map { CoreRules.listenWant(now, ear, source, on: $0) }
                ?? CoreRules.listenToggle(now, ear, source))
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
        try record("setName \(device) \(name)")
    }

    func setLocation(device: String, text: String) throws(CoreError) {
        try record("setLocation \(device) \(text)")
    }

    func setPortName(device: String, output: Bool, index: UInt16, name: String) throws(CoreError) {
        try record("setPortName \(device) \(output ? "out" : "in") \(index) \(name)")
    }

    private func record(_ call: String) throws(CoreError) {
        if call == slowEdit { Thread.sleep(forTimeInterval: 0.1) }
        let refusal = lock.withLock {
            calls.append(call)
            return editRefusal
        }
        notify()
        if let refusal { throw refusal }
    }

    func devices() -> [DeviceRow] { lock.withLock { rows } }

    /// The device list's foot line, as the core's `devices_note` gives it (nil: none).
    var note: String? {
        get { lock.withLock { noteText } }
        set { lock.withLock { noteText = newValue } }
    }
    private var noteText: String?
    func devicesNote() -> String? { note }

    func setAudioActive(_ active: Bool) {
        lock.withLock { audio.append(active) }
    }

    func addAddress(host: String, port: UInt16) {
        lock.withLock { calls.append("addAddress \(host) \(port)") }
    }

    func foundNearby(host: String, port: UInt16, name: String) {
        lock.withLock { calls.append("foundNearby \(host) \(port) \(name)") }
    }

    func search() {
        lock.withLock { calls.append("search") }
    }

    /// Whether a search is under way (tests of the header's "Searching").
    var searching: Bool {
        get { lock.withLock { searchingNow } }
        set { lock.withLock { searchingNow = newValue } }
    }
    private var searchingNow = false
    func isSearching() -> Bool { searching }

    /// When each device the fake lost was last reached, as the panel says it ("18:42").
    private var lostAt: [String: String] = [:]
    func linkSummary() -> LinkSummary {
        let (rows, since) = lock.withLock { (rows, lostAt) }
        return LinkSummary.standIn(rows, searching: searching, since: since, trust: trust())
    }

    /// Whose each device is, as the core judges it; every one the fake has is the person's own
    /// unless a test says otherwise.
    var judged: [String: DeviceTrust] {
        get { lock.withLock { judgedRows } }
        set { lock.withLock { judgedRows = newValue }; notify() }
    }
    private var judgedRows: [String: DeviceTrust] = [:]
    /// As the core: the device becomes the person's own, unless it answers as another now than
    /// when the person was asked (the core's line, `addChanged`).
    func addAsMine(id: String, answered: String) -> String? {
        let why: String? = lock.withLock {
            calls.append("addAsMine \(id)")
            guard (judgedRows[id]?.answered ?? "") == answered else { return Self.addChanged }
            judgedRows[id] = DeviceTrust(id: id, own: true, reason: nil)
            return nil
        }
        notify()
        return why
    }
    /// The core's line (view::ADD_CHANGED).
    static let addChanged = "Not added: another device answers at this address now. Look at it again before adding it."

    /// UI tests (`-fake-not-own <id>`): device `id` is not the person's own and offers "Add as
    /// mine", in the core's words.
    func notOwn(_ id: String) {
        judged[id] = DeviceTrust(id: id, own: false, reason: nil, add: "Add as mine",
                                 addLine: "Keeps this device, on any network.", address: "192.0.2.5:65000",
                                 answered: "a3:Amp0:")
    }

    func trust() -> [DeviceTrust] {
        lock.withLock { rows.map { judgedRows[$0.id] ?? DeviceTrust(id: $0.id, own: true, reason: nil) } }
    }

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
            lostAt[id] = reachable ? nil : Date().formatted(date: .omitted, time: .shortened)
            rows = rows.map { r in
                r.id != id ? r : DeviceRow(id: r.id, name: r.name, displayName: r.displayName, kind: r.kind, health: r.health, clockRole: r.clockRole, clockState: r.clockState, reachable: reachable)
            }
        }
        notify()
    }

    /// Forgets every device, as a first start would have none.
    func removeAllDevices() {
        lock.withLock { rows = [] }
        notify()
    }

    /// Adds a device with the given name, for tests of names from the network.
    func addDevice(name: String) -> String {
        let id = "d-\(UUID().uuidString)"
        let row = DeviceRow(id: id, name: name, kind: .aes70, health: .unknown, clockRole: "—", clockState: "—", reachable: true)
        lock.withLock { rows.append(row) }
        notify()
        return id
    }

    private func notify() {
        let o = lock.withLock { observer }
        o?.coreChanged()
    }
}
