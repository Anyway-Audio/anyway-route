// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile
import Foundation

/// The real core, anyway-route-mobile, through its UniFFI bindings: a thin mapping between its
/// types and the app's, with nothing decided here.
final class RustCore: RouteCore, @unchecked Sendable {
    private let core: MobileCore
    /// Kept: the core holds its observer weakly through the callback.
    private var observer: Relay?

    init(stateDir: String) {
        core = MobileCore(config: CoreConfig(stateDir: stateDir))
    }

    func devices() -> [DeviceRow] { core.devices().map(DeviceRow.init) }

    func device(id: String) -> DeviceDetail? { core.device(id: id).map(DeviceDetail.init) }

    func setFeed(device: String, output: UInt16, option: FeedOption?) throws(CoreError) {
        try mapped { try core.setFeed(device: device, output: output, option: option.map(\.rust)) }
    }

    func setSendInput(device: String, send: UInt32, channel: UInt16, input: UInt16?) throws(CoreError) {
        try mapped { try core.setSendInput(device: device, send: send, channel: channel, input: input) }
    }

    func addAddress(host: String, port: UInt16) { core.addAddress(host: host, port: port) }

    func search() { core.search() }

    func isSearching() -> Bool { core.isSearching() }

    func pair(code: String) throws(CoreError) -> String {
        var id = ""
        try mapped { id = try core.pair(code: code) }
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

    func setObserver(_ observer: CoreObserver?) {
        let relay = observer.map(Relay.init)
        self.observer = relay
        core.setObserver(observer: relay)
    }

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

/// Passes the core's "something changed" to the app's observer, which it keeps: the app holds
/// no other reference to it (App.init). No cycle: the observer holds only handlers, and they
/// hold their models weakly.
private final class Relay: AnywayRouteMobile.CoreObserver, @unchecked Sendable {
    private let target: CoreObserver
    init(_ target: CoreObserver) { self.target = target }
    func coreChanged() { target.coreChanged() }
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
                  clockRole: r.clockRole, clockState: r.clockState, reachable: r.reachable)
    }
}

private extension FeedOption {
    init(_ o: AnywayRouteMobile.FeedOption) {
        self.init(stream: o.stream, channel: o.channel, label: o.label)
    }
    var rust: AnywayRouteMobile.FeedOption {
        AnywayRouteMobile.FeedOption(stream: stream, channel: channel, label: label)
    }
}

private extension DeviceDetail {
    init(_ d: AnywayRouteMobile.DeviceDetail) {
        self.init(
            row: DeviceRow(d.row),
            outputs: d.outputs.map { o in
                OutputPick(output: o.output, label: o.label, current: o.current.map(FeedOption.init),
                           groups: o.groups.map { FeedGroup(stream: $0.stream, options: $0.options.map(FeedOption.init)) })
            },
            sends: d.sends.map {
                SendPick(send: $0.send, sendName: $0.sendName, channel: $0.channel, current: $0.current, inputs: $0.inputs)
            },
            alerts: d.alerts)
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
