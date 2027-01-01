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
    /// Held, as the real core holds it.
    private var observer: CoreObserver?
    /// Every call that changes something, as text, for tests.
    private(set) var calls: [String] = []
    /// What the core was told of the phone's audio session, in order, for tests.
    private(set) var audio: [Bool] = []
    /// The audio told ("audio on", "audio off") and the stops, with what a test marks (the
    /// session's), in one order: for tests of what goes first.
    var order: [String] { lock.withLock { ordered } }
    private var ordered: [String] = []
    func mark(_ what: String) { lock.withLock { ordered.append(what) } }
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
            guard case .listen(_, let source) = data.tap(.direct, .cell(row: row, col: left)) else { continue }
            channels[source.stream] = max(channels[source.stream] ?? 0, source.channel)
        }
        return channels
    }

    func screen() -> ScreenData { screenData }

    // The Listen page of the approved pictures, with what the patch set here plays: the sample's
    // own matrix keeps the ears it was made with.

    private static let pageChannels: [String: UInt16] = ["p-stage": 5, "p-programme": 2, "p-cues": 2, "p-foh": 3]

    private static let pageDevices: [(name: String, groups: [(name: String, stream: String, rows: [(name: String, first: UInt16, last: UInt16)])])] = [
        ("Stage box", [("", "p-stage", [("Vocal", 1, 1), ("Guitar", 2, 2), ("Bass", 3, 3), ("Keys", 4, 5)])]),
        ("Playback Mac", [("Programme", "p-programme", [("Music", 1, 2)]), ("Cues", "p-cues", [("Talk", 1, 1)])]),
        ("Front of house", [("", "p-foh", [("Main", 1, 2), ("Talkback", 3, 3)])]),
    ]

    func listenPage(_ screen: ScreenData) -> ListenPage {
        let patch = listenPatch()
        let playing = Status(kind: .playing, words: "Playing", reason: "", heardMs: nil)
        var now: ListenNow?
        var ears: (left: String?, right: String?) = (nil, nil)
        let devices = Self.pageDevices.map { device in
            ListenDevice(key: device.name, name: device.name, groups: device.groups.map { group in
                ListenGroup(name: group.name, rows: group.rows.map { r in
                    let left = ListenSource(stream: group.stream, channel: r.first)
                    let right = ListenSource(stream: group.stream, channel: r.last)
                    let channels = r.first == r.last ? "\(r.first)" : "\(r.first)–\(r.last)"
                    let whole = patch.left == left && patch.right == right
                    if whole { now = ListenNow(what: ["\(device.name) · \(r.name) \(channels)"], status: playing) }
                    for (source, channel) in [(left, r.first), (right, r.last)] {
                        let said = "\(device.name) · \(r.name) \(channel)"
                        if patch.left == source { ears.left = said }
                        if patch.right == source { ears.right = said }
                    }
                    let keys = (r.first...r.last).map { "\(group.stream):\($0)" }
                    return ListenRow(key: keys[0], channels: channels, name: r.name, levels: keys,
                                     left: left, right: right, playing: whole ? playing : nil)
                })
            })
        }
        if now == nil {
            let what = [ears.left.map { "Left: \($0)" }, ears.right.map { "Right: \($0)" }].compactMap { $0 }
            if !what.isEmpty { now = ListenNow(what: what, status: playing) }
        }
        return ListenPage(devices: devices, now: now)
    }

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
        let tap = data.tap(mode, target)
        switch tap {
        case .plan:
            return Acted(said: said, open: nil)
        case .edit:
            guard case .cell(let row, let col) = target else { return Acted(said: "", open: nil) }
            return Acted(said: screenLock.edit(data, row: row, col: col), open: nil)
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

    let screenLock = ScreenLock()

    /// No engine is called: nothing of it is taken, and the list says so.
    func take() {
        screenLock.giveUp()
        lock.withLock { calls.append("take") }
        notify()
    }

    // MARK: A take partly refused

    /// The list is of a take of which one change failed: for tests and pictures.
    var refusedTake: Bool {
        get { lock.withLock { refusedList } }
        set { lock.withLock { refusedList = newValue } }
    }
    private var refusedList = false

    func shownList(_ list: LockList?) -> LockList? {
        guard refusedTake else { return list }
        func taken(_ out: String, _ what: String, _ was: String) -> LockList.Step {
            .init(heading: "Taken 3", out: out, what: what, mark: "", red: "", after: "Previous: \(was)", also: "", cancel: "")
        }
        return LockList(title: "3 of 4 taken", sub: "1 of 4 changes failed", again: "Plan again", steps: [
            .init(heading: "Wedges", out: "Wedges 1", what: "Vocal", mark: "", red: "No response from Wedges (192.0.2.44).",
                  after: "Current route not confirmed.", also: "", cancel: ""),
            taken("Front of house 1", "Music L", "Keys L"),
            taken("Front of house 2", "Music R", "Keys R"),
            taken("Lobby Pi 1", "Talkback", "none"),
        ])
    }

    /// The approved picture's two alerts in the sample's place: for pictures.
    var picturedAlerts: Bool {
        get { lock.withLock { pictured } }
        set { lock.withLock { pictured = newValue } }
    }
    private var pictured = false

    func shownAlerts(_ alerts: [AlertItem]) -> [AlertItem] {
        guard picturedAlerts, let base = alerts.first else { return alerts }
        func made(_ level: String, _ title: String, _ place: String, _ source: String, _ detail: String,
                  _ press: String, minutesAgo: UInt64) -> AlertItem {
            let now = UInt64(Date().timeIntervalSince1970 * 1000)
            return AlertItem(seq: minutesAgo, key: title, id: title, engineId: base.engineId, engineKey: base.engineKey,
                             engine: place, engineKeeps: false, acked: false, level: level, text: title,
                             since: now - minutesAgo * 60_000, about: title, subscription: nil, opens: base.opens,
                             title: title, where: place, source: source, detail: detail, press: press)
        }
        return [
            made("fail", "No audio received", "Lobby Pi · Line L", "Source: Playback Mac, Music L", "No packets.", "Trace", minutesAgo: 1),
            made("warn", "PTP clock not locked", "Front of house", "", "No PTP leader received. Dropouts possible.", "Clock", minutesAgo: 4),
        ]
    }

    /// A stage box's page with a long list and every kind of row in the sample's place: for
    /// pictures and tests.
    var longPage: Bool {
        get { lock.withLock { long } }
        set { lock.withLock { long = newValue } }
    }
    private var long = false

    func shownPage(_ page: DevicePage?) -> DevicePage? {
        guard longPage, var page else { return page }
        let names = ["Vocal", "Guitar", "Bass", "Keys L", "Keys R", "Kick", "Snare", "Hat", "Tom 1", "Tom 2",
                     "Overhead L", "Overhead R"]
        func row(_ key: String, _ n: Int, _ name: String, _ group: String, _ words: String,
                 _ mark: StatusKind?) -> PageChannel {
            PageChannel(key: key, n: n, name: name, group: group, words: words, mark: mark,
                        problem: mark == .noSound || mark == .dropouts,
                        opens: mark == nil ? nil : page.sent.first?.opens)
        }
        page.sent = names.enumerated().map { i, name in
            let (words, mark): (String, StatusKind?) = switch i {
            case 0...2: ("Not routed", nil)
            case 8: ("→ Wedges 1 · No sound arriving", .noSound)
            case 9: ("→ Front of house 9, Amp rack Fill L and 2 more", .playing)
            default: ("→ Front of house \(i - 2)", .playing)
            }
            return row("fake-sent-\(i + 1)", i + 1, name, i < 8 ? "Stage 1-8" : "Stage 9-12", words, mark)
        }
        page.played = [
            row("fake-out-1", 1, "Out 1", "", "Console · Wedge 1", .playing),
            row("fake-out-2", 2, "Out 2", "", "No source", nil),
        ]
        return page
    }

    // MARK: Saved sets and Undo

    /// The last take can be undone: for tests.
    var undoable: Bool {
        get { lock.withLock { canUndo } }
        set { lock.withLock { canUndo = newValue } }
    }
    private var canUndo = false

    func undoOffered(_ state: LockState) -> Bool { !state.planned && (state.undo || undoable) }

    func undo() -> String {
        lock.withLock { canUndo = false; calls.append("undo") }
        notify()
        return "Undone"
    }

    private struct FakeSet {
        let id: String
        var name: String
        var protected = false
        var now = false
    }
    private var kept = [FakeSet(id: "01", name: "Doors", protected: true), FakeSet(id: "02", name: "Interval", now: true)]
    private var replaced: [FakeSet]?

    func readSets() { lock.withLock { calls.append("readSets") } }

    func sets(_ what: String, _ arg: String) -> String {
        let a = SetsModel.object(arg)
        let id = a["id"] as? String ?? ""
        let all = lock.withLock { kept }
        let scopes = [["", "All"], ["at Stage", "Stage"], ["device stage-box", "Stage box"]]
        let answer: [String: any Sendable]
        switch what {
        case "list":
            let rows: [[any Sendable]] = all.map {
                [$0.id, $0.name, "4 receives" + ($0.protected ? " · protected" : ""), $0.now ? "as now" : "2 differ", $0.now]
            }
            var list: [String: any Sendable] = ["rows": rows, "kept": ["Front of house", "Stage box"]]
            if let was = lock.withLock({ replaced }), let gone = was.first(where: { w in !all.contains { $0.name == w.name } }) {
                list["undo"] = gone.name
            }
            answer = list
        case "one":
            guard let set = all.first(where: { $0.id == id }) else { return SetsModel.text(["error": "The set is not there any more."]) }
            answer = [
                "name": set.name, "sub": "4 receives · " + (set.now ? "as now" : "2 differ"), "at": 1_798_700_000_000.0,
                "by": "Page of Front of house", "protected": set.protected, "scopes": scopes,
                "differs": (set.now ? [] : [["Out 1", "Amp ← Stage · 1 Vocal", "off", ""], ["Out 2", "Amp ← off", "Stage · 2 Guitar", ""]]) as [[String]],
                "left": (set.now ? [] : ["Booth is not reachable"]) as [String],
            ]
        case "making":
            let name = a["name"] as? String ?? ""
            answer = ["name": name, "scopes": scopes, "on": 4, "off": 2, "left": [String]()]
        case "recall":
            lock.withLock { calls.append("sets recall \(arg)") }
            answer = ["planned": planSome(4), "left": ["Booth is not reachable"]]
        default:
            answer = [:]
        }
        return SetsModel.text(answer)
    }

    /// Plans up to `n` crossings of the matrix, so the list of what waits has its lines.
    private func planSome(_ n: Int) -> Int {
        let data = screen()
        var planned = 0
        let columns = data.columns(folds: []).compactMap { c in if case .channel(let key, _, _) = c { key } else { nil } }
        var free = columns[...]
        for case .channel(let row, _, _) in data.rows(folds: []) where planned < n {
            while let col = free.popFirst() {
                if case .edit = data.tap(.edit, .cell(row: row, col: col)) {
                    _ = screenLock.edit(data, row: row, col: col)
                    planned += 1
                    break
                }
            }
        }
        return planned
    }

    func changeSets(_ what: String, _ arg: String) -> String {
        let a = SetsModel.object(arg)
        let (id, name) = (a["id"] as? String ?? "", a["name"] as? String ?? "")
        let answer: [String: any Sendable] = lock.withLock {
            calls.append("changeSets \(what) \(arg)")
            let at = kept.firstIndex { $0.id == id }
            switch what {
            case "save":
                if let same = kept.firstIndex(where: { $0.name == name }) {
                    if a["over"] as? Bool != true { return ["ask": "Replace \(name)?"] }
                    replaced = kept
                    kept[same].now = true
                    return ["said": "\(name) saved", "id": kept[same].id]
                }
                let new = FakeSet(id: "0\(kept.count + 3)", name: name, now: true)
                kept.append(new)
                return ["said": "\(name) saved", "id": new.id]
            case "undo":
                guard let was = replaced else { return ["error": "Nothing to undo."] }
                (kept, replaced) = (was, nil)
                return ["said": "Restored"]
            default:
                guard let at else { return ["error": "The set is not there any more."] }
                let set = kept[at]
                switch what {
                case "rename":
                    kept[at].name = name
                    return ["said": "Renamed", "id": id]
                case "delete":
                    replaced = kept
                    kept.remove(at: at)
                    return ["said": "\(set.name) deleted", "id": id]
                default:
                    replaced = kept
                    kept[at].now = true
                    return ["said": "\(set.name) replaced", "id": id]
                }
            }
        }
        notify()
        return SetsModel.text(answer)
    }

    func linkWord() -> String { "Live" }

    func listenNote() -> String { "" }

    func setName(device: String, name: String) throws(CoreError) {
        try record("setName \(device) \(name)")
    }

    func setLocation(device: String, text: String) throws(CoreError) {
        try record("setLocation \(device) \(text)")
    }

    func setDelay(device: String, receive: UInt32, us: UInt32) throws(CoreError) {
        try record("setDelay \(device) \(receive) \(us)")
    }

    func setSendAddress(device: String, send: UInt32, address: String) throws(CoreError) {
        try record("setSendAddress \(device) \(send) \(address)")
    }

    /// How every device of the sample shows which computer it is.
    var identifiesBy: String {
        get { lock.withLock { identifying } }
        set { lock.withLock { identifying = newValue } }
    }
    private var identifying = UserDefaults.standard.string(forKey: "fake-identify") ?? "Screen"

    func identifyBy(device: String) throws(CoreError) -> String { identifiesBy }

    func identify(device: String) throws(CoreError) { try record("identify \(device)") }

    /// The device whose place another has (-fake-taken, for pictures).
    func placeTaken(device: String) -> String? {
        UserDefaults.standard.string(forKey: "fake-taken") == device ? "http://192.0.2.7:8080/" : nil
    }

    func readyCheck(set: String) -> String {
        lock.withLock { calls.append("readyCheck \(set)") }
        return """
        Ready: 2 devices seen
        Front of house, Stage box
        —
        2\tStage box\tPlays late
        """
    }

    /// Two engines that answer and one that does not.
    func reportEngines() -> [ReportChoice] {
        [ReportChoice(id: "a", name: "Front of house", host: "192.0.2.1", why: ""),
         ReportChoice(id: "b", name: "Stage box", host: "192.0.2.2", why: ""),
         ReportChoice(id: "c", name: "Spare", host: "192.0.2.3", why: "does not answer")]
    }

    func report(ids: [String]) -> ReportDoc {
        lock.withLock { calls.append("report \(ids.joined(separator: " "))") }
        let head = "Anyway Route report of 2 engines of 3, format 1\n\n== Engines\nname-1 at addr-1: 12 KB\n"
        let part = "\n######## name-1 at addr-1\nversion 0.1.0\n"
        return ReportDoc(
            name: "anyway-route-report-20270101212000.txt", text: head + part,
            listName: "anyway-route-report-20270101212000-names-KEEP-PRIVATE.txt",
            list: "name-1  Front of house\n", head: head,
            parts: [ReportDoc.Part(title: "Front of house · 12 KB", text: part)],
            failed: [ReportDoc.Failed(name: "Spare", why: "192.0.2.3 · does not answer")])
    }

    func reportProgress() -> String { "" }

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

    /// No device known at all: for tests of the start screen.
    func forgetAll() {
        lock.withLock { rows = [] }
    }

    /// A search stays under way while true: for tests.
    var holdSearch: Bool {
        get { lock.withLock { searchHeld } }
        set { lock.withLock { searchHeld = newValue } }
    }
    private var searchHeld = false

    /// The device list's foot line, as the core's `devices_note` gives it (nil: none).
    var note: String? {
        get { lock.withLock { noteText } }
        set { lock.withLock { noteText = newValue } }
    }
    private var noteText: String?
    func devicesNote() -> String? { note }

    func setAudioActive(_ active: Bool) {
        lock.withLock {
            audio.append(active)
            ordered.append(active ? "audio on" : "audio off")
        }
    }

    /// Why the next address typed is not added (tests); nil: it is.
    var refusesAddress: String? {
        get { lock.withLock { addressRefused } }
        set { lock.withLock { addressRefused = newValue } }
    }
    private var addressRefused: String?

    @discardableResult
    func addAddress(host: String, port: UInt16) -> String? {
        lock.withLock { calls.append("addAddress \(host) \(port)") }
        return refusesAddress
    }

    func foundNearby(host: String, port: UInt16, name: String) {
        lock.withLock { calls.append("foundNearby \(host) \(port) \(name)") }
    }

    func search() {
        lock.withLock { calls.append("search") }
    }

    func networkChanged() {
        lock.withLock { calls.append("networkChanged") }
    }

    /// Whether a search is under way (tests of the header's "Searching").
    var searching: Bool {
        get { lock.withLock { searchingNow } }
        set { lock.withLock { searchingNow = newValue } }
    }
    private var searchingNow = false
    func isSearching() -> Bool { holdSearch || searching }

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
    /// Which device answers at each row now (its device ID), as the core reads it; a test or
    /// `swapDevice` puts another there.
    private var answering: [String: String] = [:]
    /// Another device answers at `id` now (a new device ID), as after the address was given to
    /// another machine: an act on what was read about before is refused.
    func swapDevice(_ id: String) {
        lock.withLock { answering[id] = "ffffffffffffffffffffffffffffffff" }
        notify()
    }

    func shownDevice(device: String) -> Shown? {
        lock.withLock {
            guard let row = rows.first(where: { $0.id == device }) else { return nil }
            return Shown(id: device, address: judgedRows[device]?.address ?? device,
                         deviceId: answering[device] ?? "00000000000000000000000000000001",
                         name: row.name)
        }
    }

    func savedDevice(device: String) -> Shown? { shownDevice(device: device) }

    /// The core's refusal of an act on `shown` when another is there by now.
    static func changed(_ shown: Shown, now: String) -> CoreError {
        .refused("Not done: \(CoreRules.shortName(now)) answers there now, not \(CoreRules.shortName(shown.name)). Look again.")
    }

    func forget(shown: Shown) throws(CoreError) {
        lock.withLock { calls.append("forget \(shown.id)") }
        guard let saved = savedDevice(device: shown.id) else { throw .notFound }
        guard saved.deviceId == shown.deviceId else {
            throw Self.changed(shown, now: saved.name)
        }
        lock.withLock {
            rows.removeAll { $0.id == shown.id }
            judgedRows[shown.id] = nil
        }
        notify()
    }

    func deviceNote(device: String) -> String? { nil }

    func trust() -> [DeviceTrust] {
        lock.withLock { rows.map { judgedRows[$0.id] ?? DeviceTrust(id: $0.id, own: true, reason: nil) } }
    }

    /// The fake core whose contacts the screen shows (`-fake-show-contacts`, UI tests).
    nonisolated(unsafe) static var shown: FakeCore?

    /// How many times the fake was asked to connect to an engine (`askEngine`, `pair`): what a
    /// link must not do before the person's word.
    var contacts: Int { lock.withLock { calls.filter { $0.hasPrefix("askEngine ") || $0.hasPrefix("pair ") }.count } }

    /// The fake "connects" to any code the core's rule reads (see CoreRules.engineCode): the
    /// engine there answers by the code's name, or "Stage engine" for none.
    /// The name the engine a code leads to answers by (tests); nil: the code's own.
    var answerAs: String? {
        get { lock.withLock { answeringAs } }
        set { lock.withLock { answeringAs = newValue } }
    }
    private var answeringAs: String?

    func askEngine(code: String) throws(CoreError) -> Shown {
        let (answerAs, gate) = lock.withLock { calls.append("askEngine \(code)"); return (answeringAs, self.gate) }
        gate?.wait()
        guard let c = CoreRules.engineCode(code), let at = c.addresses.first else {
            throw .refused(CoreRules.notOurCode)
        }
        return Shown(id: at, address: at, deviceId: "0123456789abcdef0123456789abcdef",
                     name: answerAs ?? (c.name.isEmpty ? "Stage engine" : c.name))
    }

    /// By address: another device saved there (tests), which pairing would replace.
    var savedThere: [String: Shown] {
        get { lock.withLock { saved } }
        set { lock.withLock { saved = newValue } }
    }
    private var saved: [String: Shown] = [:]
    /// Holds `askEngine` until signalled (tests).
    var askGate: DispatchSemaphore? {
        get { lock.withLock { gate } }
        set { lock.withLock { gate = newValue } }
    }
    private var gate: DispatchSemaphore?

    func pairReplaces(shown: Shown) -> Shown? {
        lock.withLock { saved[shown.id] }.flatMap { $0.deviceId == shown.deviceId ? nil : $0 }
    }

    /// As the core: in the place of another saved there only on the person's word with both
    /// names (`replaces`, the saved one as they read it).
    func pair(shown: Shown, replaces: Shown?) throws(CoreError) -> String {
        let there = pairReplaces(shown: shown)
        lock.withLock { calls.append("pair \(shown.id)" + (replaces.map { " in place of \($0.name)" } ?? "")) }
        if let there, there != replaces {
            throw .refused("Not done: \(CoreRules.shortName(there.name)) is saved at this address. Scan the code of \(CoreRules.shortName(shown.name)) again.")
        }
        lock.withLock { saved[shown.id] = nil }
        return addDevice(name: shown.name)
    }

    /// Device `id` was kept from an earlier version's list: not said to be the person's own.
    func keptFromOldList(_ id: String) {
        lock.withLock {
            judgedRows[id] = DeviceTrust(id: id, own: false, reason: nil)
            oldList.insert(id)
        }
    }
    private var oldList: Set<String> = []

    /// As the core: any listed but one only found (one kept from an old list too).
    func canForget(device: String) -> Bool {
        let own = trust().first { $0.id == device }?.own ?? false
        return own || lock.withLock { oldList.contains(device) && rows.contains { $0.id == device } }
    }

    func streams() -> [StreamRow] { streamRows }

    /// The core's rules (anyway-route-core's ListenPatch::check): a stream not on the network
    /// or a channel it does not have is refused, naming the ear, and nothing changes.
    func setListen(_ wanted: ListenPatch) throws(CoreError) {
        for (name, source) in [("L", wanted.left), ("R", wanted.right)] {
            guard let source else { continue }
            let found = streamRows.first(where: { $0.id == source.stream })?.channels
                ?? sampleChannels[source.stream] ?? Self.pageChannels[source.stream]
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
            ordered.append("stop")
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

    // The levels: as the core tells them, each key by its place in what is shown. The states come
    // by turns, so that a picture has them all; `moveLevels` changes them.

    private weak var levelObserver: LevelObserver?
    private var levelKeys: [String] = []
    private var levelStep = 0
    /// Whether the clock page is shown, as the core was told last: for tests.
    private(set) var clocksShown = false
    /// The rows and columns the core was asked to follow last: for tests.
    var levelsShown: [String] { lock.withLock { levelKeys } }

    func setLevelObserver(_ observer: LevelObserver?) { lock.withLock { levelObserver = observer } }

    func showLevels(_ keys: [String]) {
        let (observer, marks) = lock.withLock { () -> (LevelObserver?, [LevelMark]) in
            let new = keys.filter { !levelKeys.contains($0) }
            levelKeys = keys
            return (levelObserver, new.map(levelMark).filter { $0.state != .notMeasured })
        }
        if !marks.isEmpty { observer?.levelsChanged(marks) }
    }

    func levelMarks() -> [LevelMark] { lock.withLock { levelKeys.map(levelMark) } }

    func levelWords(_ key: String) -> String {
        switch lock.withLock({ levelMark(key) }).state {
        case .notMeasured: "not measured"
        case .silent: "silent"
        case .signal: "-18 dBFS peak, -24 RMS"
        case .clip: "clip, 0 dBFS peak, -3 RMS"
        }
    }

    /// The next levels, as a tenth of a second later.
    func moveLevels() {
        let (observer, marks) = lock.withLock { () -> (LevelObserver?, [LevelMark]) in
            let was = levelKeys.map(levelMark)
            levelStep += 1
            return (levelObserver, zip(was, levelKeys.map(levelMark)).filter { $0 != $1 }.map(\.1))
        }
        if !marks.isEmpty { observer?.levelsChanged(marks) }
    }

    /// The same for a key in every run: from its letters, not its hash.
    private func levelMark(_ key: String) -> LevelMark {
        let n = key.unicodeScalars.reduce(0) { ($0 * 31 + Int($1.value)) % 9973 }
        return switch n % 8 {
        case 0: LevelMark(key: key)
        case 1: LevelMark(key: key, state: .silent)
        case 2: LevelMark(key: key, state: .clip, bar: 12)
        default: LevelMark(key: key, state: .signal, bar: UInt8(1 + (n + levelStep) % 12))
        }
    }

    func showClocks(_ show: Bool) { lock.withLock { clocksShown = show } }

    /// The clock page with everything on it that can be there, for pictures and tests: the sample's
    /// own (`screen().clocks()`) is the one where all is well.
    static let troubledClocks = ClockPage(
        headings: .init(page: "Clock", leads: "Leads", follow: "Follow it", off: "Off by", alone: "On their own", idle: "Run no clock now", silent: "Do not say"),
        title: "2 clocks lead at once",
        lines: [
            "There must be only one. Most often two devices do not hear each other: look at the network and at firewalls.",
            "Van and 1 more are not in step",
            "1 device does not answer. Its clock is not known.",
        ],
        ok: false,
        clocks: [
            .init(id: nil, name: "Clock 00-00-5E-FF-FE-00-53-01",
                  said: ["Locked to a time reference.", "Says it is right to within 100 ns.", "Best clock here."], domain: "Domain 0",
                  follow: [
                      .init(id: "c", name: "Console", state: "Hears the clock, but is not locked", off: "1840 µs", problem: true),
                      .init(id: "s", name: "Stagebox A", state: "Locked", off: "8 µs", problem: false),
                  ]),
            .init(id: "l", name: "Laptop", said: ["Names no time reference."], domain: "Domain 0", follow: []),
        ],
        alone: [.init(id: "van", name: "Van", state: "Hears no clock, runs on its own time", off: "", problem: true)],
        idle: [.init(id: "lobby", name: "Lobby speaker", state: "", off: "", problem: false)],
        silent: [
            .init(id: "amp", name: "Amp rack", state: "Does not answer", off: "", problem: false),
            .init(id: "dante:192.0.2.7", name: "AVIO", state: "Dante device: does not report its clock", off: "", problem: false),
        ],
        note: "This phone needs no clock. It plays what arrives.")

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

    /// Device `id` stays connected and stops answering, with the core's line; `nowAndThen`: it
    /// still answers now and then. `line` nil: it answers again.
    func setOld(id: String, _ line: String?, nowAndThen: Bool = false) {
        lock.withLock {
            rows = rows.map { r in
                r.id != id ? r : DeviceRow(id: r.id, name: r.name, displayName: r.displayName, kind: r.kind, health: line == nil ? .fine : .unknown, clockRole: r.clockRole, clockState: r.clockState, reachable: true, answers: line == nil || nowAndThen, old: line)
            }
        }
        notify()
    }

    /// Forgets every device, as a first start would have none.
    func removeAllDevices() {
        lock.withLock { rows = [] }
        notify()
    }

    /// Adds `count` saved devices that do not answer ("Old engine 1", …), for the panel's Remove
    /// (-fake-gone, UI tests).
    func addGone(_ count: Int) {
        let gone = (1...max(count, 1)).map {
            DeviceRow(id: "d-gone-\($0)", name: "Old engine \($0)", kind: .engine, health: .unknown, clockRole: "—",
                      clockState: "—", reachable: false)
        }
        lock.withLock { rows = gone + rows }
        notify()
    }

    /// Device `id` answers again (tests).
    func answersAgain(_ id: String) {
        lock.withLock {
            rows = rows.map { r in
                r.id != id ? r : DeviceRow(id: r.id, name: r.name, kind: r.kind, health: .fine, clockRole: r.clockRole,
                                           clockState: r.clockState, reachable: true)
            }
        }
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
