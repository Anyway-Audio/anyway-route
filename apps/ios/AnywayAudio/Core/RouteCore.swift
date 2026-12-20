// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation

/// What the screens ask of the core. The Rust core (anyway-route-mobile) and the fake core used
/// before it exists both answer it, so no screen knows which one it talks to.

enum DeviceKind: Sendable, Equatable { case engine, aes70, dante }

enum Health: Sendable, Equatable { case fine, attention, unknown }

struct DeviceRow: Identifiable, Sendable, Equatable {
    let id: String
    let name: String
    let kind: DeviceKind
    let health: Health
    let clockRole: String
    let clockState: String
    let reachable: Bool
}

/// One channel of one stream that can feed a receive channel.
struct FeedOption: Hashable, Sendable {
    let stream: String
    let channel: UInt16
    let label: String
}

/// The channels of one stream, as a picker section.
struct FeedGroup: Sendable, Equatable {
    let stream: String
    let options: [FeedOption]
}

/// One receive channel (an output) of an engine: what feeds it now and what could.
struct OutputPick: Identifiable, Sendable, Equatable {
    var id: UInt16 { output }
    let output: UInt16
    let label: String
    let current: FeedOption?
    let groups: [FeedGroup]
}

/// One channel of one of an engine's sends: which input it carries now and which it could.
struct SendPick: Identifiable, Sendable, Equatable {
    var id: String { "\(send).\(channel)" }
    let send: UInt32
    let sendName: String
    let channel: UInt16
    let current: UInt16?
    let inputs: [UInt16]
}

struct DeviceDetail: Sendable, Equatable {
    let row: DeviceRow
    let outputs: [OutputPick]
    let sends: [SendPick]
    let alerts: [String]
}

struct StreamRow: Identifiable, Sendable, Equatable {
    let id: String
    let name: String
    let origin: String
    let format: String
    let channels: UInt16
}

/// What the listener reports, in Anyway Route's names.
struct ListenStats: Sendable, Equatable {
    let state: String
    let received, lost, late, duplicated, reordered, dropouts, underrunFrames, resyncs: UInt64
    let jitterMs, longestDropoutMs, delayMs, marginMs, rateCorrectionPpm: Double
}

enum CoreError: Error, Equatable {
    case refused(String)
    case unreachable
    case notFound
}

protocol CoreObserver: AnyObject, Sendable {
    func coreChanged()
}

protocol RouteCore: AnyObject, Sendable {
    func devices() -> [DeviceRow]
    func device(id: String) -> DeviceDetail?
    func setFeed(device: String, output: UInt16, option: FeedOption?) throws(CoreError)
    func setSendInput(device: String, send: UInt32, channel: UInt16, input: UInt16?) throws(CoreError)
    func addAddress(host: String, port: UInt16)
    func streams() -> [StreamRow]
    /// One channel plays in both outputs (dual mono); two play left and right.
    func listen(stream: String, channels: [UInt16]) throws(CoreError)
    func stop()
    func stats() -> ListenStats?
    func exportFiles() throws(CoreError) -> [URL]
    /// The phone's audio session is had (true) or was taken or let go (false).
    func setAudioActive(_ active: Bool)
    func setObserver(_ observer: CoreObserver?)
}
