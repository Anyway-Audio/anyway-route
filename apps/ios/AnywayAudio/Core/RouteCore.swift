// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation

/// What the screens ask of the core. The Rust core (anyway-route-mobile) and the fake core used
/// before it exists both answer it, so no screen knows which one it talks to.

enum DeviceKind: Sendable, Equatable { case engine, aes70, dante }

enum Health: Sendable, Equatable { case fine, attention, unknown }

struct DeviceRow: Identifiable, Sendable, Equatable {
    let id: String
    /// As the network gives it.
    let name: String
    /// As shown (the core's rule): what the list shows.
    let displayName: String
    let kind: DeviceKind
    let health: Health
    let clockRole: String
    let clockState: String
    let reachable: Bool

    /// `displayName` from the core's rule when not given (the fake core).
    init(id: String, name: String, displayName: String? = nil, kind: DeviceKind, health: Health,
         clockRole: String, clockState: String, reachable: Bool) {
        self.id = id
        self.name = name
        self.displayName = displayName ?? CoreRules.displayName(name)
        self.kind = kind
        self.health = health
        self.clockRole = clockRole
        self.clockState = clockState
        self.reachable = reachable
    }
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
    /// As shown (the core's rule).
    let displayName: String
    let origin: String
    let format: String
    let channels: UInt16
    /// Not to be listened to: from the list kept from the last run (not seen since the app
    /// started), or no longer sent (its engine no longer answers); one no longer sent goes after
    /// a while.
    let stale: Bool
    /// A send switched off on an engine that answers: shown as off, not listened to.
    let off: Bool

    init(id: String, name: String, displayName: String? = nil, origin: String, format: String, channels: UInt16,
         stale: Bool = false, off: Bool = false) {
        self.id = id
        self.name = name
        self.displayName = displayName ?? CoreRules.displayName(name)
        self.origin = origin
        self.format = format
        self.channels = channels
        self.stale = stale
        self.off = off
    }
}

/// What the listener reports, in Anyway Route's names.
struct ListenStats: Sendable, Equatable {
    let state: String
    let received, lost, late, duplicated, reordered, dropouts, underrunFrames, resyncs: UInt64
    let jitterMs, longestDropoutMs, delayMs, marginMs, rateCorrectionPpm: Double
    /// Nothing has arrived since the listening began, a few seconds or more ago.
    var unheard = false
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
    /// Every device, in the core's order (by the name shown).
    func devices() -> [DeviceRow]
    func device(id: String) -> DeviceDetail?
    func setFeed(device: String, output: UInt16, option: FeedOption?) throws(CoreError)
    func setSendInput(device: String, send: UInt32, channel: UInt16, input: UInt16?) throws(CoreError)
    func addAddress(host: String, port: UInt16)
    /// Looks for engines with no Bonjour (anyway.local, then the phone's subnet); nothing while
    /// a search is under way. The observer is told as engines are found and when it ends.
    func search()
    func isSearching() -> Bool
    /// Pairs by an engine's code (its QR code): the first of its addresses that answers is
    /// mirrored and remembered. Its id. Blocks while it tries: not on the main thread.
    func pair(code: String) throws(CoreError) -> String
    func streams() -> [StreamRow]
    /// One channel plays in both outputs (dual mono); two play left and right.
    func listen(stream: String, channels: [UInt16]) throws(CoreError)
    func stop()
    /// Cuts short a listen under way on another thread (it throws refused). Returns at once:
    /// for the main thread, when a newer pick replaces one still starting.
    func interrupt()
    func stats() -> ListenStats?
    func exportFiles() throws(CoreError) -> [URL]
    /// The phone's audio session is had (true) or was taken or let go (false).
    func setAudioActive(_ active: Bool)
    func setObserver(_ observer: CoreObserver?)
}

extension RouteCore {
    /// A core whose listen never waits has nothing to cut short.
    func interrupt() {}
}
