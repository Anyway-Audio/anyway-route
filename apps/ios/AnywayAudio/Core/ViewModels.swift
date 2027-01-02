// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation

/// The screens' view models: the core's JSON (anyway-route-core's \`view\`, serde, camelCase,
/// tagged enums by "type") mirrored field for field. Decoding only; no rule is kept here. A
/// tag or word a newer core adds decodes as \`unknown\`, so an older app never fails on it.

/// A plain word of the core's: one it does not know is \`fallback\`.
protocol CoreWord: RawRepresentable, Decodable, Sendable where RawValue == String {
    static var fallback: Self { get }
}

extension CoreWord {
    init(from decoder: Decoder) throws {
        self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? Self.fallback
    }
}

/// The keys of every tagged enum.
private enum Key: String, CodingKey {
    case type, key, name, fold, device, note, noteTitle, group, block
    case destination, channel, output, input, ear, row, col, of, id, subscription, send
    case from, editable, open, source, why, index, count
}

private extension Decoder {
    /// The tagged enum's fields and its "type".
    func tagged() throws -> (KeyedDecodingContainer<Key>, String) {
        let c = try container(keyedBy: Key.self)
        return (c, try c.decode(String.self, forKey: .type))
    }
}

/// Whether a tap only looks (locked), plans for TAKE (edit) or changes at once (direct).
enum Mode: String, CoreWord, Encodable {
    case locked, edit, direct
    /// The one that changes nothing.
    static var fallback: Mode { .locked }
}

enum StatusKind: String, CoreWord {
    case playing, dropouts
    case noSound = "nosound"
    case silent, off, unknown
    static var fallback: StatusKind { .unknown }
}

struct Status: Decodable, Equatable, Sendable {
    let kind: StatusKind
    let words: String
    let reason: String
    let heardMs: UInt64?
}

// MARK: The Listen page

/// A channel, in both ears, or a stereo pair: one press plays it on this phone.
struct ListenRow: Decodable, Equatable, Sendable, Identifiable {
    /// Its first channel's key in the matrix.
    let key: String
    /// "3", or "4–5" for a pair.
    let channels: String
    let name: String
    /// The matrix's keys of its channels, for their levels.
    let levels: [String]
    /// What a press plays in each ear.
    let left, right: ListenSource
    /// How it plays, while both ears have exactly this.
    let playing: Status?
    var id: String { key }
}

/// The rows of one stream; its name where the device sends several, else empty.
struct ListenGroup: Decodable, Equatable, Sendable {
    let name: String
    let rows: [ListenRow]
}

struct ListenDevice: Decodable, Equatable, Sendable, Identifiable {
    let key: String
    let name: String
    let groups: [ListenGroup]
    var id: String { key }
}

/// What this phone plays: one line, or each ear by itself.
struct ListenNow: Decodable, Equatable, Sendable {
    let what: [String]
    let status: Status
}

struct ListenPage: Decodable, Equatable, Sendable {
    var devices: [ListenDevice] = []
    var now: ListenNow?
}

// MARK: The matrix as drawn

enum DrawnRow: Decodable, Equatable, Sendable {
    case location(key: String, name: String, fold: [String]?)
    case device(key: String, device: String, name: String, note: String, noteTitle: String, fold: [String]?)
    case group(key: String, device: String, group: String, fold: [String]?)
    case channel(key: String, device: String, group: String)
    case unknown

    init(from decoder: Decoder) throws {
        let (c, type) = try decoder.tagged()
        func text(_ k: Key) throws -> String { try c.decode(String.self, forKey: k) }
        func fold() throws -> [String]? { try c.decodeIfPresent([String].self, forKey: .fold) }
        switch type {
        case "location": self = .location(key: try text(.key), name: try text(.name), fold: try fold())
        case "device":
            self = .device(key: try text(.key), device: try text(.device), name: try text(.name),
                           note: try text(.note), noteTitle: try text(.noteTitle), fold: try fold())
        case "group":
            self = .group(key: try text(.key), device: try text(.device), group: try text(.group), fold: try fold())
        case "channel": self = .channel(key: try text(.key), device: try text(.device), group: try text(.group))
        default: self = .unknown
        }
    }
}

enum DrawnColumn: Decodable, Equatable, Sendable {
    case location(key: String, name: String, fold: [String])
    case empty(key: String, device: String)
    case folded(key: String, device: String, fold: [String])
    /// The fold of a computer's other sound outputs (`count` devices): `fold` the columns it
    /// stands for, none while it is open (they follow it then).
    /// `name`: what stands over it, "3 more".
    case more(key: String, device: String, count: Int, open: Bool, fold: [String], name: String)
    case channel(key: String, device: String, block: String)
    case unknown

    init(from decoder: Decoder) throws {
        let (c, type) = try decoder.tagged()
        func text(_ k: Key) throws -> String { try c.decode(String.self, forKey: k) }
        func fold() throws -> [String] { try c.decode([String].self, forKey: .fold) }
        switch type {
        case "location": self = .location(key: try text(.key), name: try text(.name), fold: try fold())
        case "empty": self = .empty(key: try text(.key), device: try text(.device))
        case "folded": self = .folded(key: try text(.key), device: try text(.device), fold: try fold())
        case "more":
            self = .more(key: try text(.key), device: try text(.device), count: try c.decode(Int.self, forKey: .count),
                         open: try c.decode(Bool.self, forKey: .open), fold: try fold(), name: try text(.name))
        case "channel": self = .channel(key: try text(.key), device: try text(.device), block: try text(.block))
        default: self = .unknown
        }
    }
}

struct Summary: Decodable, Equatable, Sendable {
    var on = false
    var problem = false
}

struct Crossing: Decodable, Equatable, Sendable {
    let from: String
    let to: String
    let state: String
    let then: String
    let label: String
    let short: String
    /// A device's own send on its own receive: drawn dimmed, still tappable (a loopback).
    /// False when the core does not say (one from before the field).
    let own: Bool

    init(from: String, to: String, state: String, then: String, label: String, short: String,
         own: Bool = false) {
        (self.from, self.to, self.state, self.then, self.label, self.short, self.own) =
            (from, to, state, then, label, short, own)
    }

    private enum CodingKeys: String, CodingKey { case from, to, state, then, label, short, own }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init(from: try c.decode(String.self, forKey: .from),
                  to: try c.decode(String.self, forKey: .to),
                  state: try c.decode(String.self, forKey: .state),
                  then: try c.decode(String.self, forKey: .then),
                  label: try c.decode(String.self, forKey: .label),
                  short: try c.decode(String.self, forKey: .short),
                  own: try c.decodeIfPresent(Bool.self, forKey: .own) ?? false)
    }
}

// MARK: The matrix

enum RowKind: String, CoreWord {
    case engine, host
    /// The core's "none": not a device.
    case noDevice = "none"
    case unknown
    static var fallback: RowKind { .unknown }
}

enum BlockKind: String, CoreWord {
    case outputs, jack, app, listen, danteOut, unknown
    static var fallback: BlockKind { .unknown }
}

struct RowChannel: Decodable, Equatable, Sendable {
    let key: String
    let n: UInt16
    let label: String
    /// The name of the input the channel sends ("" when not known, and from an older engine).
    let input: String
    let name: String
    let destination: String

    private enum CodingKeys: String, CodingKey { case key, n, label, input, name, destination }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        key = try c.decode(String.self, forKey: .key)
        n = try c.decode(UInt16.self, forKey: .n)
        label = try c.decode(String.self, forKey: .label)
        input = try c.decodeIfPresent(String.self, forKey: .input) ?? ""
        name = try c.decode(String.self, forKey: .name)
        destination = try c.decode(String.self, forKey: .destination)
    }
}

struct SendGroup: Decodable, Equatable, Sendable {
    let key: String
    let name: String
    let destination: String
    let detail: String
    let title: String
    let missing: Bool
    let shared: Bool
    let sending: Bool?
    let channels: [RowChannel]
}

struct SendDevice: Decodable, Equatable, Sendable {
    let key: String
    let name: String
    let kind: RowKind
    let dante: Bool
    let ready: Bool?
    let note: String
    let noteTitle: String
    let place: String
    let located: String
    let groups: [SendGroup]
}

struct SendLocation: Decodable, Equatable, Sendable {
    let key: String
    /// Its levels, outermost first.
    let location: [String]
    let name: String
    let devices: [SendDevice]
}

enum ColTarget: Decodable, Equatable, Sendable {
    case output(device: String, index: UInt16)
    case listen(ear: Ear)
    case unknown

    init(from decoder: Decoder) throws {
        let (c, type) = try decoder.tagged()
        switch type {
        case "output":
            self = .output(device: try c.decode(String.self, forKey: .device),
                           index: try c.decode(UInt16.self, forKey: .index))
        case "listen": self = .listen(ear: try c.decode(Ear.self, forKey: .ear))
        default: self = .unknown
        }
    }
}

struct ColChannel: Decodable, Equatable, Sendable {
    let key: String
    let n: UInt16
    let label: String
    /// The same over its column: "1" for "Out 1".
    let short: String
    let target: ColTarget
}

struct ColBlock: Decodable, Equatable, Sendable {
    let key: String
    let kind: BlockKind
    let name: String
    let channels: [ColChannel]
}

struct ReceiveDevice: Decodable, Equatable, Sendable {
    let key: String
    let name: String
    let place: String
    let located: String
    let reachable: Bool
    let ready: Bool
    let orphans: [UInt32]
    let notes: [String]
    let inputs: [Port]
    let blocks: [ColBlock]
}

struct ReceiveLocation: Decodable, Equatable, Sendable {
    let key: String
    let location: [String]
    let name: String
    let devices: [ReceiveDevice]
}

struct Matrix: Decodable, Equatable, Sendable {
    let byLocation: Bool
    let sends: [SendLocation]
    let receives: [ReceiveLocation]
    /// Row key, then column key: the route's state.
    let routes: [String: [String: Status]]

    func route(row: String, col: String) -> Status? { routes[row]?[col] }
}

/// Whose each row and column is (the core's `lock::Owners`): a crossing is a device's own send
/// on its own receive when its row's and its column's are the same.
struct Owners: Decodable, Equatable, Sendable {
    /// Row key → engine: only an engine's own send rows.
    var rows: [String: String] = [:]
    /// Column key → its engine.
    var cols: [String: String] = [:]

    func own(row: String, col: String) -> Bool {
        guard let engine = rows[row] else { return false }
        return cols[col] == engine
    }
}

/// A device of the matrix, as "From here" lists it (the core's `fold::Listed`).
struct Listed: Decodable, Equatable, Sendable {
    let key: String
    let name: String
}

// MARK: What is tapped

enum TraceFrom: Codable, Hashable, Sendable {
    case send(name: String, destination: String, channel: UInt16)
    case receive(device: String, output: UInt16)
    case input(device: String, input: UInt16)
    case listen(ear: Ear)
    case unknown

    init(from decoder: Decoder) throws {
        let (c, type) = try decoder.tagged()
        func text(_ k: Key) throws -> String { try c.decode(String.self, forKey: k) }
        func number(_ k: Key) throws -> UInt16 { try c.decode(UInt16.self, forKey: k) }
        switch type {
        case "send":
            self = .send(name: try text(.name), destination: try text(.destination), channel: try number(.channel))
        case "receive": self = .receive(device: try text(.device), output: try number(.output))
        case "input": self = .input(device: try text(.device), input: try number(.input))
        case "listen": self = .listen(ear: try c.decode(Ear.self, forKey: .ear))
        default: self = .unknown
        }
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Key.self)
        switch self {
        case .send(let name, let destination, let channel):
            try c.encode("send", forKey: .type)
            try c.encode(name, forKey: .name)
            try c.encode(destination, forKey: .destination)
            try c.encode(channel, forKey: .channel)
        case .receive(let device, let output):
            try c.encode("receive", forKey: .type)
            try c.encode(device, forKey: .device)
            try c.encode(output, forKey: .output)
        case .input(let device, let input):
            try c.encode("input", forKey: .type)
            try c.encode(device, forKey: .device)
            try c.encode(input, forKey: .input)
        case .listen(let ear):
            try c.encode("listen", forKey: .type)
            try c.encode(ear, forKey: .ear)
        case .unknown:
            try c.encode("unknown", forKey: .type)
        }
    }
}

enum ValueOf: Codable, Hashable, Sendable {
    case route(row: String, col: String)
    case send(name: String, destination: String, channel: UInt16)
    case receive(device: String, output: UInt16)
    case clock(device: String)
    case alert(device: String, id: String, subscription: UInt32?, send: UInt32?)
    case unknown

    init(from decoder: Decoder) throws {
        let (c, type) = try decoder.tagged()
        func text(_ k: Key) throws -> String { try c.decode(String.self, forKey: k) }
        func number(_ k: Key) throws -> UInt16 { try c.decode(UInt16.self, forKey: k) }
        switch type {
        case "route": self = .route(row: try text(.row), col: try text(.col))
        case "send":
            self = .send(name: try text(.name), destination: try text(.destination), channel: try number(.channel))
        case "receive": self = .receive(device: try text(.device), output: try number(.output))
        case "clock": self = .clock(device: try text(.device))
        case "alert":
            self = .alert(device: try text(.device), id: try text(.id),
                          subscription: try c.decodeIfPresent(UInt32.self, forKey: .subscription),
                          send: try c.decodeIfPresent(UInt32.self, forKey: .send))
        default: self = .unknown
        }
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Key.self)
        switch self {
        case .route(let row, let col):
            try c.encode("route", forKey: .type)
            try c.encode(row, forKey: .row)
            try c.encode(col, forKey: .col)
        case .send(let name, let destination, let channel):
            try c.encode("send", forKey: .type)
            try c.encode(name, forKey: .name)
            try c.encode(destination, forKey: .destination)
            try c.encode(channel, forKey: .channel)
        case .receive(let device, let output):
            try c.encode("receive", forKey: .type)
            try c.encode(device, forKey: .device)
            try c.encode(output, forKey: .output)
        case .clock(let device):
            try c.encode("clock", forKey: .type)
            try c.encode(device, forKey: .device)
        case .alert(let device, let id, let subscription, let send):
            try c.encode("alert", forKey: .type)
            try c.encode(device, forKey: .device)
            try c.encode(id, forKey: .id)
            try c.encodeIfPresent(subscription, forKey: .subscription)
            try c.encodeIfPresent(send, forKey: .send)
        case .unknown:
            try c.encode("unknown", forKey: .type)
        }
    }
}

enum Target: Codable, Hashable, Sendable {
    case cell(row: String, col: String)
    case deviceName(device: String)
    case value(of: ValueOf)
    case unknown

    init(from decoder: Decoder) throws {
        let (c, type) = try decoder.tagged()
        func text(_ k: Key) throws -> String { try c.decode(String.self, forKey: k) }
        switch type {
        case "cell": self = .cell(row: try text(.row), col: try text(.col))
        case "deviceName": self = .deviceName(device: try text(.device))
        case "value": self = .value(of: try c.decode(ValueOf.self, forKey: .of))
        default: self = .unknown
        }
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: Key.self)
        switch self {
        case .cell(let row, let col):
            try c.encode("cell", forKey: .type)
            try c.encode(row, forKey: .row)
            try c.encode(col, forKey: .col)
        case .deviceName(let device):
            try c.encode("deviceName", forKey: .type)
            try c.encode(device, forKey: .device)
        case .value(let of):
            try c.encode("value", forKey: .type)
            try c.encode(of, forKey: .of)
        case .unknown:
            try c.encode("unknown", forKey: .type)
        }
    }
}

// MARK: The trace

struct Said: Decodable, Equatable, Sendable {
    let words: String
    let opens: Target?
    let atMs: UInt64?
}

struct Line: Decodable, Equatable, Sendable {
    let parts: [Said]
    let mark: StatusKind?
    let problem: Bool
}

struct StepView: Decodable, Equatable, Sendable {
    let kind: String
    let what: [Said]
    let lines: [Line]
    let dest: Bool
    /// Which of the phone's ears a "Listen" step is; nil on any other.
    let ear: Ear?
}

struct TraceSection: Decodable, Equatable, Sendable {
    let heading: String
    let steps: [StepView]
}

struct TraceView: Decodable, Equatable, Sendable {
    let what: String
    let sub: String
    let sections: [TraceSection]
    let tools: [Said]
    let note: String
    let rows: [String]
    let cols: [String]
}

// MARK: The tree

struct TreeOptions: Encodable, Equatable, Sendable {
    var problemsOnly = false
    var fromHere: String?
    var folds: Set<String> = []
}

enum Mark: String, CoreWord {
    case ok, problem, afterProblem, off, unknown, notMeasured
    static var fallback: Mark { .unknown }
}

enum StepKind: String, CoreWord {
    case input, send, receive, output, listen, unknown
    static var fallback: StepKind { .unknown }
}

enum ChannelKind: String, CoreWord {
    case jack, app, unknown
    static var fallback: ChannelKind { .unknown }
}

enum RootSide: String, CoreWord {
    case all, below, above, unknown
    static var fallback: RootSide { .unknown }
}

struct Step: Decodable, Equatable, Sendable {
    let kind: StepKind
    let device: String
    let deviceName: String
    let label: String
    let index: UInt16
    let row: String
    let channelKind: ChannelKind?
    let words: String
    let reason: String
    let heardMs: UInt64?
    let mark: Mark
    let lost: UInt64?
    let late: UInt64?
    let clock: String
}

struct Leaf: Decodable, Equatable, Sendable {
    let channel: UInt16
    let step: Step
}

/// The outputs of one kind (Jack or App) a branch plays on, in the core's order.
struct LeafRun: Decodable, Equatable, Sendable {
    /// "Jack" or "App".
    let kind: String
    let labels: [String]
    let words: String
    let mark: Mark
}

struct Branch: Decodable, Equatable, Sendable {
    let device: String
    let deviceName: String
    let location: String
    let place: String
    let channels: String
    let step: Step
    let square: StatusKind?
    let problem: Bool
    let leaves: [Leaf]
    let runs: [LeafRun]
    let from: TraceFrom
}

struct Root: Decodable, Equatable, Sendable {
    let key: String
    let device: String
    let deviceName: String
    let channels: String
    let name: String
    let count: UInt16
    let place: String
    let folded: Bool
    let step: Step
    let square: StatusKind?
    let side: RootSide
    let problem: Bool
    let branches: [Branch]
    let from: TraceFrom
}

struct TreeLocation: Decodable, Equatable, Sendable {
    let key: String
    let name: String
    let folded: Bool
    let roots: [Root]
}

struct HereLine: Decodable, Equatable, Sendable {
    let words: String
    let step: Step
    let square: StatusKind?
    /// What a tap on it traces.
    let from: TraceFrom?
}

/// A send that feeds the "from here" device, with its location's name.
struct HereAbove: Decodable, Equatable, Sendable {
    let location: String
    let root: Root
}

/// A receive of what the "from here" device sends, with its root's key.
struct HereBelow: Decodable, Equatable, Sendable {
    let root: String
    let branch: Branch
}

struct Here: Decodable, Equatable, Sendable {
    let device: String
    let deviceName: String
    let located: String
    let clock: String
    let receives: [HereLine]
    let sends: [HereLine]
    let above: [HereAbove]
    let below: [HereBelow]
}

struct Tree: Decodable, Equatable, Sendable {
    let locations: [TreeLocation]
    let here: Here?
}

// MARK: What a tap means

enum Open: Decodable, Hashable, Sendable {
    case trace(TraceFrom)
    case device(device: String, editable: Bool)
    case clock(device: String)
    case alert(device: String, id: String)
    case unknown

    init(from decoder: Decoder) throws {
        let (c, type) = try decoder.tagged()
        func text(_ k: Key) throws -> String { try c.decode(String.self, forKey: k) }
        switch type {
        case "trace": self = .trace(try c.decode(TraceFrom.self, forKey: .from))
        case "device":
            self = .device(device: try text(.device), editable: try c.decode(Bool.self, forKey: .editable))
        case "clock": self = .clock(device: try text(.device))
        case "alert": self = .alert(device: try text(.device), id: try text(.id))
        default: self = .unknown
        }
    }
}

enum Tap: Decodable, Equatable, Sendable {
    /// Engine \`device\` is to be called; \`act\` makes the calls.
    case plan(device: String)
    /// Planned for TAKE: `act` plans it, no engine is called.
    case edit
    case open(Open)
    case listen(Ear, ListenSource)
    case nothing(why: String)
    case unknown

    init(from decoder: Decoder) throws {
        let (c, type) = try decoder.tagged()
        switch type {
        case "plan": self = .plan(device: try c.decode(String.self, forKey: .device))
        case "edit": self = .edit
        case "open": self = .open(try c.decode(Open.self, forKey: .open))
        case "listen":
            self = .listen(try c.decode(Ear.self, forKey: .ear),
                           try c.decode(ListenSource.self, forKey: .source))
        case "nothing": self = .nothing(why: try c.decode(String.self, forKey: .why))
        default: self = .unknown
        }
    }
}

/// What \`act\` did: what to say, and the view to open.
struct Acted: Decodable, Equatable, Sendable {
    let said: String
    let open: Open?
}

/// Why a device has no page (the core's `device_page::NoPage`), and the words drawn in its place.
struct NoPage: Decodable, Equatable, Sendable {
    enum Kind: String, CoreWord {
        case gone, notReached, beingRead, notEngine, dante, unknown
        static var fallback: Kind { .unknown }
    }
    let kind: Kind
    let words: String
}

// MARK: The clock page

/// The clock page (the core's `clock_page::ClockPage`): every word on it, the headings too. The
/// headings are drawn in capitals; nothing here is worked out from another field.
struct ClockPage: Decodable, Equatable, Sendable {
    struct Headings: Decodable, Equatable, Sendable {
        let page, leads, follow, off, alone, idle, silent: String
    }
    struct Row: Decodable, Equatable, Sendable, Identifiable {
        /// The device's id, to open its page.
        let id: String
        let name: String
        /// "Locked", or what it does instead; "" where the heading says it all.
        let state: String
        /// "41 µs", or a word that it does not say; "" for none.
        let off: String
        /// It is not in step: `state` in red.
        let problem: Bool
    }
    struct Leading: Decodable, Equatable, Sendable {
        /// The device's id; nil for a clock that is no device here.
        let id: String?
        let name: String
        /// Whole sentences, drawn in one line after one another.
        let said: [String]
        /// "Domain 3" where more than one clock leads; else "".
        let domain: String
        let follow: [Row]
    }
    let headings: Headings
    let title: String
    let lines: [String]
    let ok: Bool
    /// One, or several, each with its own followers under it.
    let clocks: [Leading]
    let alone: [Row]
    let idle: [Row]
    let silent: [Row]
    /// At the foot; "" for none.
    let note: String
}

// MARK: The levels

/// What the mark at a row or a column looks like: told apart by shape, not only by colour.
enum LevelState: Sendable {
    /// Nothing is known: a dotted line, never an empty frame.
    case notMeasured
    /// An empty frame.
    case silent
    /// A bar in the frame, `bar` twelfths of it long.
    case signal
    /// The bar full, with a mark at its end.
    case clip
}

struct LevelMark: Equatable, Sendable {
    /// The matrix's key of the row or column.
    let key: String
    var state: LevelState = .notMeasured
    /// 0 to 12.
    var bar: UInt8 = 0
}

// MARK: Alerts, a device, a location

struct AlertItem: Decodable, Equatable, Sendable {
    let seq: UInt64
    let key: String
    let id: String
    let engineId: String
    let engineKey: String
    let engine: String
    let engineKeeps: Bool
    let acked: Bool
    let level: String
    let text: String
    /// When it was raised, ms since 1970; 0 when not known.
    let since: UInt64
    let about: String
    let subscription: UInt32?
    let opens: Target
    /// The facts, each in its place (the alerts sheet's; a device page's alerts have none).
    var title: String? = nil
    var `where`: String? = nil
    /// "Source: Music", or "".
    var source: String? = nil
    var detail: String? = nil
    /// The word on its button: "Trace", "Clock" or "Details".
    var press: String? = nil

    /// "Lobby Pi · Line L · since 14:01", with the date when that was not `today`; no time
    /// when it is not known.
    func place(today: Date = Date(), calendar: Calendar = .current) -> String {
        let place = `where` ?? engine
        guard since > 0 else { return place }
        let at = Date(timeIntervalSince1970: Double(since) / 1000)
        var time = at.formatted(.dateTime.hour().minute())
        if !calendar.isDate(at, inSameDayAs: today) {
            time = at.formatted(.dateTime.day().month(.abbreviated)) + " " + time
        }
        return "\(place) · since \(time)"
    }

    /// The source and what else is known, on one line.
    var known: String {
        let parts = [source ?? "", detail ?? ""].filter { !$0.isEmpty }
        return parts.enumerated().map { n, part in
            n < parts.count - 1 && !part.hasSuffix(".") ? part + "." : part
        }.joined(separator: " ")
    }
}

struct Fact: Decodable, Equatable, Sendable {
    let label: String
    let value: String
    let href: String?
    let problem: Bool
}

struct Port: Decodable, Equatable, Sendable {
    let index: UInt16
    let name: String
}

/// A port as a person reads it under its group's name: `n` from 1, and `name` only where it says
/// more than that ("" for "Out 1", and for "Speakers 1" under Speakers).
struct PortShown: Decodable, Equatable, Sendable {
    let index: UInt16
    let n: UInt16
    let name: String
}

struct PortGroup: Decodable, Equatable, Sendable {
    let kind: String
    let ports: [Port]
    let shown: [PortShown]
}

struct PageLine: Decodable, Equatable, Sendable {
    let name: String
    let words: String
    let mark: StatusKind?
    let opens: Target?
}

struct InputPick: Decodable, Equatable, Sendable {
    let index: UInt16
    let missing: Bool
}

struct PageSend: Decodable, Equatable, Sendable {
    let id: UInt32
    let name: String
    let channels: UInt16
    let inputs: [InputPick]
    let destination: String
    let on: Bool
    let words: String
    let problem: Bool
}

struct Path2: Decodable, Equatable, Sendable {
    let id: UInt32
    let destination: String
    let words: String
    let problem: Bool
}

struct PageReceive: Decodable, Equatable, Sendable {
    let id: UInt32
    let name: String
    let label: String
    let outputs: String
    let path2: Path2?
    let inSet: Bool
    let delay: String
    /// The delay a person chose, in ms ("2.5"); "" when it is automatic.
    let delaySet: String
    let on: Bool
    let words: String
    let problem: Bool
}

/// One channel a device sends, or one of its outputs.
struct PageChannel: Decodable, Equatable, Sendable {
    /// The matrix's row or column key: its level's too.
    let key: String
    let n: Int
    let name: String
    /// A small heading over the rows that share it, or "".
    let group: String
    let words: String
    /// nil with no route.
    let mark: StatusKind?
    let problem: Bool
    /// nil: the row takes no press.
    let opens: Target?
}

struct DevicePage: Decodable, Equatable, Sendable {
    let id: String
    let name: String
    let location: String
    let located: String
    let reachable: Bool
    let ready: Bool
    let locked: Bool
    let canOperate: Bool
    let canAdminister: Bool
    let editable: Bool
    let why: String
    let adminWhy: String
    let whyReason: String
    let adminWhyReason: String
    let fault: Bool
    let facts: [Fact]
    let inputs: [Port]
    let outputs: [Port]
    let inputGroups: [PortGroup]
    let outputGroups: [PortGroup]
    let settable: Bool
    let card: String
    let sends: [PageSend]
    let receives: [PageReceive]
    let sendLines: [PageLine]
    let receiveLines: [PageLine]
    /// Each channel the device sends, and each of its outputs, for the phone's page.
    var sent: [PageChannel]
    var played: [PageChannel]
    /// The clock in a few words, and the same with the clock it follows; "" when not read.
    let clockShort: String
    let clockLine: String
    let alerts: [AlertItem]
    let history: [HistoryItem]
    let clock: PageClock
}

/// One line of a device's history: its time in ms since 1970 (0 not known), what it is about,
/// its text and who made it.
struct HistoryItem: Decodable, Equatable, Sendable {
    let seq: UInt64
    let time: UInt64
    let about: String
    let text: String
    let who: String
}

/// A label and its value, as a clock's rows are drawn.
struct ClockRow: Decodable, Equatable, Sendable {
    let label: String
    let value: String
}

/// The device page's clock: whether a person may set it, the role kept, and its rows.
struct PageClock: Decodable, Equatable, Sendable {
    let settable: Bool
    let role: String
    let rows: [ClockRow]
}

struct Suggestion: Decodable, Equatable, Sendable {
    let text: String
    let parent: String
    let last: String
    let inUse: String
}

struct Question: Decodable, Equatable, Sendable {
    let ask: String
    let why: String
    let take: String
    let keep: String
    let text: String
}

/// An engine "Report" may ask. `why`: it cannot answer ("" when it may).
struct ReportChoice: Equatable, Sendable, Identifiable {
    let id: String
    let name: String
    let host: String
    let why: String
}

/// A report the core made: what may be sent (`text`, saved as `name`), and the code list
/// (`list`), which is not for sending. `head` and `parts` are `text`, to read.
struct ReportDoc: Equatable, Sendable {
    struct Part: Equatable, Sendable {
        let title: String
        let text: String
    }
    struct Failed: Equatable, Sendable {
        let name: String
        let why: String
    }
    let name: String
    let text: String
    let listName: String
    let list: String
    let head: String
    let parts: [Part]
    let failed: [Failed]
}

/// The core's "Ready check": the verdict, the devices seen, the Dante devices, then
/// "level\tdevices\tfact" lines (3 a fault, 0 not checked, 2 a warning), read as the page does.
struct ReadyCheck: Equatable, Sendable {
    struct Line: Equatable, Sendable {
        let who: String
        let fact: String
    }
    struct Group: Equatable, Sendable {
        let title: String
        let fault: Bool
        let lines: [Line]
    }
    let verdict: String
    let seen: String
    let notSeen: String
    let groups: [Group]

    init(_ text: String) {
        let d = text.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        func at(_ i: Int) -> String { i < d.count ? d[i] : "" }
        verdict = at(0)
        seen = at(1)
        let dante = at(2)
        notSeen = (dante.isEmpty || dante == "—" ? "" : "Dante: \(dante) · ")
            + "Dante receivers, receivers of other makers, loudspeakers"
        let lines = d.dropFirst(3).map { $0.split(separator: "\t", maxSplits: 2, omittingEmptySubsequences: false).map(String.init) }
        groups = [("3", "Faults"), ("0", "Not checked"), ("2", "Warnings")].compactMap { level, heading in
            let of = lines.filter { $0.count == 3 && $0[0] == level }.map { Line(who: $0[1], fact: $0[2]) }
            return of.isEmpty ? nil : Group(title: "\(heading) \(of.count)", fault: level == "3", lines: of)
        }
    }
}
