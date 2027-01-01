// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile
import Foundation
import os
import UIKit

/// The real core, anyway-route-mobile, through its UniFFI bindings: a thin mapping between its
/// types and the app's, with nothing decided here.
final class RustCore: RouteCore, @unchecked Sendable {
    private let core: MobileCore
    /// Kept: the core holds its observer weakly through the callback.
    private var observer: Relay?
    /// Kept as long as the core: what tells it that the app is in the background.
    private let life: [NSObjectProtocol]

    init(stateDir: String) {
        core = MobileCore(config: Self.config(stateDir: stateDir, info: Bundle.main.infoDictionary))
        life = Self.follow(core)
    }

    deinit { life.forEach { NotificationCenter.default.removeObserver($0) } }

    /// In the background (Listen plays on there) the core asks no engine only to see whether it
    /// answers; on the return it asks each at once.
    private static func follow(_ core: MobileCore) -> [NSObjectProtocol] {
        let moves = [
            (UIApplication.didEnterBackgroundNotification, true),
            (UIApplication.willEnterForegroundNotification, false),
        ]
        return moves.map { name, background in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { [weak core] _ in
                core?.setBackground(background: background)
            }
        }
    }

    #if DEBUG
    /// Debug builds: the core held to 127.0.0.1 (`LoopbackOnly`). The hold is the core's own
    /// (`CoreConfig.loopbackOnly`): no SAP, no search, nothing an engine lists mirrored, only
    /// addresses on loopback added and connected to, no pairing.
    init(stateDir: String, loopbackOnly: Bool) {
        let info = Bundle.main.infoDictionary
        core = MobileCore(config: loopbackOnly
            ? Self.loopbackConfig(stateDir: stateDir, info: info)
            : Self.config(stateDir: stateDir, info: info))
        life = Self.follow(core)
    }

    /// The core's start held to loopback.
    static func loopbackConfig(stateDir: String, info: [String: Any]?) -> CoreConfig {
        var config = config(stateDir: stateDir, info: info)
        config.interface = LoopbackOnly.host
        config.sap = false
        config.loopbackOnly = true
        return config
    }
    #endif

    /// The core's start, with whether this build can receive multicast: its Info.plist's
    /// `AnywayMulticast`, which the build setting MULTICAST_ENTITLEMENT writes (YES only once
    /// Apple grants the entitlement and the build claims it; see the README). The Simulator
    /// does not enforce the entitlement, so there it always can.
    static func config(stateDir: String, info: [String: Any]?, simulator: Bool = isSimulator) -> CoreConfig {
        CoreConfig(
            stateDir: stateDir, interface: nil,
            multicast: simulator || info?["AnywayMulticast"] as? String == "YES")
    }

    #if targetEnvironment(simulator)
    static let isSimulator = true
    #else
    static let isSimulator = false
    #endif

    func screen() -> ScreenData { RustScreenData(core.routeView()) }

    func act(_ mode: Mode, _ target: Target) throws(CoreError) -> Acted {
        var json = ""
        try mapped { json = try core.act(mode: mode.rawValue, targetJson: RustScreenData.json(target)) }
        return Self.acted(json)
    }

    /// The answer of an act the core carried out. One that does not decode is logged (by
    /// `decode`) and reads as done with nothing to say or open: the act ran, so it is no
    /// refusal, and a retry would undo it.
    static func acted(_ json: String) -> Acted {
        RustScreenData.decode(json) ?? Acted(said: "", open: nil)
    }

    func act(_ mode: Mode, _ target: Target, on: Bool) throws(CoreError) -> Acted {
        var json = ""
        try mapped { json = try core.actTo(mode: mode.rawValue, targetJson: RustScreenData.json(target), on: on) }
        return Self.acted(json)
    }

    var screenLock: ScreenLock { ScreenLock(core.lock()) }

    func readSets() { core.readSets() }
    func sets(_ what: String, _ arg: String) -> String { core.sets(what: what, arg: arg) }
    func changeSets(_ what: String, _ arg: String) -> String { core.changeSets(what: what, arg: arg) }
    func undo() -> String { core.undo() }
    func take() { core.take() }

    func linkWord() -> String { core.linkWord() }

    func listenNote() -> String { core.listenNote() }

    func setName(device: String, name: String) throws(CoreError) {
        try mapped { try core.setName(device: device, name: name) }
    }

    func setLocation(device: String, text: String) throws(CoreError) {
        try mapped { try core.setLocation(device: device, text: text) }
    }

    func setPortName(device: String, output: Bool, index: UInt16, name: String) throws(CoreError) {
        try mapped { try core.setPortName(device: device, output: output, index: index, name: name) }
    }

    func setDelay(device: String, receive: UInt32, us: UInt32) throws(CoreError) {
        try mapped { try core.setDelay(device: device, receive: receive, us: us) }
    }

    func setSendAddress(device: String, send: UInt32, address: String) throws(CoreError) {
        try mapped { try core.setSendAddress(device: device, send: send, address: address) }
    }

    func identifyBy(device: String) throws(CoreError) -> String {
        var by = ""
        try mapped { by = try core.identifyBy(device: device) }
        return by
    }

    func identify(device: String) throws(CoreError) {
        try mapped { try core.identify(device: device) }
    }

    func placeTaken(device: String) -> String? { core.placeTaken(device: device) }

    func readyCheck(set: String) -> String { core.readyCheck(set: set) }

    func reportEngines() -> [ReportChoice] {
        core.reportEngines().map { ReportChoice(id: $0.id, name: $0.name, host: $0.host, why: $0.why) }
    }

    func report(ids: [String]) -> ReportDoc {
        let made = core.report(ids: ids)
        return ReportDoc(
            name: made.name, text: made.text, listName: made.listName, list: made.list, head: made.head,
            parts: made.parts.map { ReportDoc.Part(title: $0.title, text: $0.text) },
            failed: made.failed.map { ReportDoc.Failed(name: $0.name, why: [$0.host, $0.why].filter { !$0.isEmpty }.joined(separator: " · ")) })
    }

    func reportProgress() -> String { core.reportProgress() }

    func devices() -> [DeviceRow] { core.devices().map(DeviceRow.init) }
    func devicesNote() -> String? { core.devicesNote() }

    func trust() -> [DeviceTrust] {
        core.trust().map {
            DeviceTrust(id: $0.id, own: $0.own, reason: $0.reason, address: $0.address)
        }
    }

    func shownDevice(device: String) -> Shown? { core.shownDevice(device: device).map(Shown.init) }

    func savedDevice(device: String) -> Shown? { core.savedDevice(device: device).map(Shown.init) }

    func forget(shown: Shown) throws(CoreError) { try mapped { try core.forget(shown: shown.rust) } }

    func deviceNote(device: String) -> String? { core.deviceNote(device: device) }

    func addAddress(host: String, port: UInt16) -> String? { core.addAddress(host: host, port: port) }

    func pairReplaces(shown: Shown) -> Shown? { core.pairReplaces(shown: shown.rust).map(Shown.init) }

    func canForget(device: String) -> Bool { core.canForget(device: device) }

    func foundNearby(host: String, port: UInt16, name: String) {
        core.foundNearby(host: host, port: port, name: name)
    }

    func search() { core.search() }

    func isSearching() -> Bool { core.isSearching() }

    func askEngine(code: String) throws(CoreError) -> Shown {
        var shown: AnywayRouteMobile.ShownDevice?
        try mapped { shown = try core.askEngine(code: code) }
        guard let shown else { throw .unreachable }
        return Shown(shown)
    }

    func pair(shown: Shown, replaces: Shown?) throws(CoreError) -> String {
        var id = ""
        try mapped { id = try core.pair(shown: shown.rust, replaces: replaces?.rust) }
        return id
    }

    func streams() -> [StreamRow] { core.streams().map(StreamRow.init) }

    func setListen(_ patch: ListenPatch) throws(CoreError) {
        try mapped { try core.setListen(patch: patch.rust) }
    }

    func listenPatch() -> ListenPatch { ListenPatch(core.listenPatch()) }

    func listenReport() -> ListenReport? { core.listenReport().map(ListenReport.init) }

    func stop() { core.stop() }

    func interrupt() { core.interrupt() }

    func exportFiles() throws(CoreError) -> [URL] { core.exportFiles().map { URL(fileURLWithPath: $0) } }

    func setAudioActive(_ active: Bool) { core.setAudioActive(active: active) }

    func networkChanged() { core.networkChanged() }

    func setObserver(_ observer: CoreObserver?) {
        let relay = observer.map(Relay.init)
        self.observer = relay
        core.setObserver(observer: relay)
    }

    func setLevelObserver(_ observer: LevelObserver?) {
        core.setLevelObserver(observer: observer.map(LevelRelay.init))
    }

    func showLevels(_ keys: [String]) { core.showLevels(keys: keys) }

    func levelMarks() -> [LevelMark] { core.levelMarks().map(LevelMark.init) }

    func levelWords(_ key: String) -> String { core.levelWords(key: key) }

    func showClocks(_ show: Bool) { core.showClocks(show: show) }

    private func mapped(_ call: () throws -> Void) throws(CoreError) {
        do {
            try call()
        } catch let error as AnywayRouteMobile.CoreError {
            switch error {
            case .Refused(let reason): throw .refused(reason)
            case .Unreachable: throw .unreachable
            case .NotFound: throw .notFound
            }
        } catch {
            throw .refused("\(error)")
        }
    }
}

/// A `RouteView` of the core's, its JSON decoded. An answer that does not decode (an error in
/// JSON, say) is logged and gives nothing.
struct RustScreenData: ScreenData {
    private let view: RouteView

    init(_ view: RouteView) { self.view = view }

    var routeView: RouteView? { view }

    func matrix() -> Matrix? { Self.decode(view.matrix()) }

    func rows(folds: Set<String>) -> [DrawnRow] { Self.decode(view.rows(folds: Array(folds))) ?? [] }

    func columns(folds: Set<String>) -> [DrawnColumn] { Self.decode(view.columns(folds: Array(folds))) ?? [] }

    func summary(rows: [String], cols: [String]) -> Summary {
        Self.decode(view.summary(rows: rows, cols: cols)) ?? Summary()
    }

    func focus(_ device: String) -> ScreenData { RustScreenData(view.focus(device: device)) }

    func trace(_ from: TraceFrom) -> TraceView? { Self.decode(view.traceView(fromJson: Self.json(from))) }

    func tree(_ o: TreeOptions) -> Tree? { Self.decode(view.tree(optionsJson: Self.json(o))) }

    func tap(_ mode: Mode, _ target: Target) -> Tap {
        Self.decode(view.tap(mode: mode.rawValue, targetJson: Self.json(target))) ?? .nothing(why: "")
    }

    func crossing(_ mode: Mode, row: String, col: String) -> Crossing? {
        view.crossing(mode: mode.rawValue, row: row, col: col).flatMap { Self.decode($0) }
    }

    func clocks() -> ClockPage? { Self.decode(view.clocks()) }

    func listenPage() -> ListenPage { Self.decode(view.listenPage()) ?? ListenPage() }

    func alerts() -> [AlertItem] { Self.decode(view.alerts()) ?? [] }

    func devicePage(_ id: String) -> DevicePage? { view.devicePage(id: id).flatMap { Self.decode($0) } }

    func suggest(except: String, typed: String) -> [Suggestion] {
        Self.decode(view.locationSuggest(except: except, typed: typed)) ?? []
    }

    func question(except: String, typed: String) -> Question? {
        view.locationQuestion(except: except, typed: typed).flatMap { Self.decode($0) }
    }

    func owners() -> Owners { Self.decode(view.owners()) ?? Owners() }

    func devices() -> [Listed] { Self.decode(view.devices()) ?? [] }

    func noPage(_ id: String) -> NoPage? { view.noPage(id: id).flatMap { Self.decode($0) } }

    /// As the core reads it.
    static func json(_ value: some Encodable) -> String {
        (try? JSONEncoder().encode(value)).map { String(decoding: $0, as: UTF8.self) } ?? ""
    }

    static func decode<T: Decodable>(_ json: String) -> T? {
        do {
            return try JSONDecoder().decode(T.self, from: Data(json.utf8))
        } catch {
            // The type's name is the app's own; the error's coding path can hold stream names and
            // addresses, so it stays private.
            Logger(subsystem: "audio.anyway.app", category: "core")
                .error("\(String(describing: T.self), privacy: .public) not read: \(String(describing: error), privacy: .private)")
            return nil
        }
    }
}

/// Passes the core's "something changed" to the app's observer, which it keeps: the app holds
/// no other reference to it (App.init). No cycle: the observer holds only handlers, and they
/// hold their models weakly.
private final class Relay: AnywayRouteMobile.CoreObserver, @unchecked Sendable {
    private let target: CoreObserver
    init(_ target: CoreObserver) { self.target = target }
    func coreChanged() { target.coreChanged() }
}

private final class LevelRelay: AnywayRouteMobile.LevelObserver, @unchecked Sendable {
    /// Weak: the core keeps the relay for as long as it runs.
    private weak var target: LevelObserver?
    init(_ target: LevelObserver) { self.target = target }
    func levelsChanged(marks: [AnywayRouteMobile.LevelMark]) { target?.levelsChanged(marks.map(LevelMark.init)) }
}

private extension LevelMark {
    init(_ m: AnywayRouteMobile.LevelMark) {
        let state: LevelState = switch m.state {
        case .notMeasured: .notMeasured
        case .silent: .silent
        case .signal: .signal
        case .clip: .clip
        }
        self.init(key: m.key, state: state, bar: m.bar)
    }
}

private extension DeviceKind {
    init(_ k: AnywayRouteMobile.DeviceKind) {
        switch k {
        case .engine: self = .engine
        case .aes70: self = .aes70
        case .dante: self = .dante
        }
    }
}

private extension Health {
    init(_ h: AnywayRouteMobile.Health) {
        switch h {
        case .fine: self = .fine
        case .attention: self = .attention
        case .unknown: self = .unknown
        }
    }
}

private extension DeviceRow {
    init(_ r: AnywayRouteMobile.DeviceRow) {
        self.init(id: r.id, name: r.name, displayName: r.displayName, kind: DeviceKind(r.kind), health: Health(r.health),
                  clockRole: r.clockRole, clockState: r.clockState, reachable: r.reachable,
                  answers: r.answers, old: r.old)
    }
}

private extension StreamRow {
    init(_ s: AnywayRouteMobile.StreamRow) {
        self.init(id: s.id, name: s.name, displayName: s.displayName, origin: s.origin, format: s.format,
                  channels: s.channels, stale: s.stale, off: s.off)
    }
}

// Internal, not private: CoreRules maps the listen rules' types through these too.

extension Ear {
    init(_ e: AnywayRouteMobile.Ear) {
        switch e {
        case .left: self = .left
        case .right: self = .right
        }
    }
    var rust: AnywayRouteMobile.Ear {
        switch self {
        case .left: .left
        case .right: .right
        }
    }
}

extension ListenSource {
    init(_ s: AnywayRouteMobile.ListenSource) {
        self.init(stream: s.stream, channel: s.channel)
    }
    var rust: AnywayRouteMobile.ListenSource {
        AnywayRouteMobile.ListenSource(stream: stream, channel: channel)
    }
}

extension ListenPatch {
    init(_ p: AnywayRouteMobile.ListenPatch) {
        self.init(left: p.left.map(ListenSource.init), right: p.right.map(ListenSource.init))
    }
    var rust: AnywayRouteMobile.ListenPatch {
        AnywayRouteMobile.ListenPatch(left: left?.rust, right: right?.rust)
    }
}

private extension ListenTiming {
    init(_ t: AnywayRouteMobile.ListenTiming) {
        switch t {
        case .silent: self = .silent
        case .oneEar: self = .oneEar
        case .oneStream: self = .oneStream
        case .sharedClock: self = .sharedClock
        case .byArrival(let why): self = .byArrival(why)
        }
    }
}

private extension ListenEarReport {
    init(_ r: AnywayRouteMobile.ListenEarReport) {
        self.init(ear: Ear(r.ear), source: ListenSource(r.source), stats: ListenStats(r.stats))
    }
}

private extension ListenReport {
    init(_ r: AnywayRouteMobile.ListenReport) {
        self.init(left: r.left.map(ListenEarReport.init), right: r.right.map(ListenEarReport.init),
                  timing: ListenTiming(r.timing))
    }
}

private extension ListenStats {
    init(_ s: AnywayRouteMobile.ListenStats) {
        self.init(state: s.state, received: s.received, lost: s.lost, late: s.late, duplicated: s.duplicated,
                  reordered: s.reordered, dropouts: s.dropouts, underrunFrames: s.underrunFrames,
                  resyncs: s.resyncs, jitterMs: s.jitterMs, longestDropoutMs: s.longestDropoutMs,
                  delayMs: s.delayMs, marginMs: s.marginMs, rateCorrectionPpm: s.rateCorrectionPpm,
                  unheard: s.unheard)
    }
}

extension Shown {
    init(_ s: AnywayRouteMobile.ShownDevice) {
        self.init(id: s.id, address: s.address, deviceId: s.deviceId, name: s.name, connection: s.connection)
    }

    /// As the core takes it back.
    var rust: AnywayRouteMobile.ShownDevice {
        AnywayRouteMobile.ShownDevice(id: id, address: address, deviceId: deviceId, name: name, connection: connection)
    }
}
