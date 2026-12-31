// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import CoreGraphics

/// How a crossing is marked, as page.css marks it: the shape says it as well as the colour.
enum CellMark: Equatable {
    /// On and playing (or on with nothing to hear yet).
    case playing
    /// No sound, or dropouts.
    case problem
    /// On, turned off.
    case off
    case unknown
    /// A folded block with something on inside, and with a problem inside.
    case dot, problemDot

    init(_ kind: StatusKind) {
        self = switch kind {
        case .playing, .silent: .playing
        case .noSound, .dropouts: .problem
        case .off: .off
        case .unknown: .unknown
        }
    }
}

/// How deep a boundary between two columns runs: where a location, a device or a block begins.
enum GridBoundary: Int, Comparable {
    case none, block, device, location
    static func < (a: GridBoundary, b: GridBoundary) -> Bool { a.rawValue < b.rawValue }

    var width: CGFloat { self == .location ? 2 : self == .none ? 0 : 1 }
}

/// A header over a run of columns.
struct HeaderRun: Identifiable {
    var cols: Range<Int>
    let id: String
    let name: String
    /// The levels of its location after the first ("" when none).
    var place = ""
    /// The key its fold button toggles; nil: plain text.
    var fold: String?
    var folded = false
    /// The engine whose page its name opens; nil: none.
    var page: String?
}

/// What a row's label says.
struct RowLabel {
    enum Kind { case location, device, group, channel }
    let kind: Kind
    /// A channel's number.
    var number = ""
    var name = ""
    var place = ""
    var note = ""
    var fold: String?
    var folded = false
    /// The engine whose page its name opens; nil: none.
    var page: String?
}

/// The drawn rows and columns with their names and marks looked up once, so that a frame only
/// reads what is on screen. Every word and state is the core's.
final class GridContent {
    let geometry: GridGeometry
    let rows: [DrawnRow]
    let columns: [DrawnColumn]
    private(set) var locationRuns: [HeaderRun] = []
    private(set) var deviceRuns: [HeaderRun] = []
    private(set) var blockRuns: [HeaderRun] = []
    /// The boundary at each column's left edge.
    private(set) var boundaries: [GridBoundary] = []
    /// The phone's own columns: "L" and "R" where the head is small.
    private(set) var phoneColumns: Set<Int> = []
    private(set) var rowIndex: [String: Int] = [:]
    private(set) var colIndex: [String: Int] = [:]

    private let routes: [String: [String: Status]]
    private let summary: ([String], [String]) -> Summary
    private var summaries: [Int: Summary] = [:]
    /// Whose each row and column is: a crossing is a device's own send on its own receive when
    /// both are the same engine's (the core's `Crossing.own`, read once a refresh).
    private let owners: Owners
    /// The crossings whose act is under way, by "row\u{1}col": drawn grey until it ends.
    private let pending: Set<String>
    /// The crossings planned for TAKE, or whose plan does not stand, by "row\u{1}col".
    private let planned: [String: LockState.Mark]

    private var sendDevices: [String: SendDevice] = [:]
    private var groupNames: [String: [String: String]] = [:]
    private var rowChannels: [String: RowChannel] = [:]
    private var colLabels: [String: String] = [:]

    convenience init(rows: [DrawnRow], columns: [DrawnColumn], data: ScreenData) {
        self.init(rows: rows, columns: columns, matrix: data.matrix(), summary: data.summary,
                  owners: data.owners())
    }

    init(rows: [DrawnRow], columns: [DrawnColumn], matrix: Matrix?,
         summary: @escaping ([String], [String]) -> Summary,
         owners: Owners = Owners(), pending: Set<String> = [], marks: [LockState.Mark] = [],
         head: GridGeometry.Head = .upright, above: CGFloat = 0, pinned: CGFloat = 0) {
        self.rows = rows
        self.columns = columns
        self.summary = summary
        self.owners = owners
        self.pending = pending
        planned = Dictionary(marks.map { (ScreenModel.cellKey($0.row, $0.col), $0) }, uniquingKeysWith: { _, b in b })
        geometry = GridGeometry(rows: rows, columns: columns, head: head, above: above, pinned: pinned)
        routes = matrix?.routes ?? [:]
        for device in matrix?.sends.flatMap(\.devices) ?? [] {
            sendDevices[device.key] = device
            for group in device.groups {
                groupNames[device.key, default: [:]][group.key] = group.name
                for channel in group.channels { rowChannels[channel.key] = channel }
            }
        }
        for (i, row) in rows.enumerated() {
            switch row {
            case .location(let key, _, _), .device(let key, _, _, _, _, _), .group(let key, _, _, _),
                 .channel(let key, _, _):
                rowIndex[key] = i
            case .unknown: break
            }
        }
        headers(matrix?.receives ?? [])
    }

    private func headers(_ receives: [ReceiveLocation]) {
        var location: [String: ReceiveLocation] = [:]
        var device: [String: (ReceiveDevice, ReceiveLocation)] = [:]
        var blocks: [String: ColBlock] = [:]
        for l in receives {
            location["c:\(l.key)"] = l
            for d in l.devices {
                device[d.key] = (d, l)
                for b in d.blocks {
                    blocks[b.key] = b
                    for c in b.channels { colLabels[c.key] = c.short }
                }
            }
        }
        var before: (location: String, device: String, block: String)?
        for (col, column) in columns.enumerated() {
            var here = (location: "", device: "", block: "")
            var locationRun: HeaderRun?, deviceRun: HeaderRun?, blockRun: HeaderRun?
            func run(_ id: String, _ name: String) -> HeaderRun {
                HeaderRun(cols: col..<col + 1, id: id, name: name)
            }
            /// The headers over one of a device's columns.
            func over(_ key: String, folded: Bool, foldable: Bool) {
                guard let (d, l) = device[key] else { return }
                // The phone's own columns take no fold.
                let listen = d.blocks.contains { $0.kind == .listen }
                if listen { phoneColumns.insert(col) }
                here.location = l.key
                here.device = key
                locationRun = run(l.key, l.name)
                locationRun?.fold = listen ? nil : "c:\(l.key)"
                deviceRun = run(key, d.name)
                deviceRun?.place = d.place
                deviceRun?.fold = listen || !foldable ? nil : "c:\(key)"
                deviceRun?.folded = folded
                deviceRun?.page = listen ? nil : key
            }
            switch column {
            case .channel(let key, let d, let block):
                colIndex[key] = col
                over(d, folded: false, foldable: true)
                here.block = block
                blockRun = run(block, blocks[block]?.name ?? "")
            case .folded(let key, let d, _):
                colIndex[key] = col
                over(d, folded: true, foldable: true)
            case .more(let key, let d, _, let open, _, let name):
                colIndex[key] = col
                over(d, folded: false, foldable: true)
                here.block = key
                // Its name is its button: it opens the others, or folds them away.
                blockRun = run(key, name)
                blockRun?.fold = key
                blockRun?.folded = !open
            case .empty(let key, let d):
                colIndex[key] = col
                over(d, folded: false, foldable: false)
            case .location(let key, let name, _):
                colIndex[key] = col
                here.location = location[key]?.key ?? key
                locationRun = run(here.location, name)
                locationRun?.fold = key
                locationRun?.folded = true
            case .unknown:
                break
            }
            let boundary: GridBoundary = if before?.location != here.location { .location }
                else if before?.device != here.device { .device }
                else if before?.block != here.block { .block }
                else { .none }
            boundaries.append(boundary)
            Self.extend(&locationRuns, locationRun, begins: boundary >= .location)
            Self.extend(&deviceRuns, deviceRun, begins: boundary >= .device)
            Self.extend(&blockRuns, blockRun, begins: boundary >= .block)
            before = here
        }
    }

    private static func extend(_ runs: inout [HeaderRun], _ run: HeaderRun?, begins: Bool) {
        guard let run else { return }
        if !begins, let last = runs.indices.last, runs[last].id == run.id {
            runs[last].cols = runs[last].cols.lowerBound..<run.cols.upperBound
        } else {
            runs.append(run)
        }
    }

    /// The column's channel name ("" for a column that is not one channel).
    func columnLabel(_ col: Int) -> String {
        if case .channel(let key, _, _) = columns[col] { colLabels[key] ?? "" } else { "" }
    }

    func rowLabel(_ row: Int) -> RowLabel {
        switch rows[row] {
        case .location(let key, let name, let fold):
            return RowLabel(kind: .location, name: name, fold: key, folded: fold != nil)
        case .device(let key, let device, let name, let note, _, let fold):
            return RowLabel(kind: .device, name: name, place: sendDevices[device]?.place ?? "", note: note,
                            fold: note.isEmpty ? key : nil, folded: fold != nil,
                            page: sendDevices[device]?.kind == .engine ? device : nil)
        case .group(let key, let device, let group, let fold):
            return RowLabel(kind: .group, name: groupNames[device]?[group] ?? "", fold: key, folded: fold != nil)
        case .channel(let key, _, _):
            let channel = rowChannels[key]
            return RowLabel(kind: .channel, number: channel.map { String($0.n) } ?? "",
                            name: channel?.input ?? "")
        case .unknown:
            return RowLabel(kind: .channel)
        }
    }

    /// The channel keys a row stands for; nil: a header over open rows, which has no cells.
    private func rowKeys(_ row: Int) -> [String]? {
        switch rows[row] {
        case .location(_, _, let fold), .group(_, _, _, let fold): fold
        case .device(_, _, _, _, _, let fold): fold
        case .channel(let key, _, _): [key]
        case .unknown: nil
        }
    }

    func hasCells(row: Int) -> Bool { rowKeys(row) != nil }

    func isLocation(_ row: Int) -> Bool {
        if case .location = rows[row] { true } else { false }
    }

    /// A column that routes nothing.
    func routesNothing(col: Int) -> Bool {
        switch columns[col] {
        case .empty: true
        // The others follow it while it is open.
        case .more(_, _, _, let open, _, _): open
        default: false
        }
    }

    /// The lock's mark on a channel crossing: planned, or a plan that does not stand.
    func planned(row: Int, col: Int) -> LockState.Mark? {
        guard !planned.isEmpty, case .channel(let r, _, _) = rows[row], case .channel(let c, _, _) = columns[col]
        else { return nil }
        return planned[ScreenModel.cellKey(r, c)]
    }

    /// A channel crossing of a device's own send on its own receive: drawn dimmed, still
    /// tappable. Two values compared; no call to the core.
    func isOwn(row: Int, col: Int) -> Bool {
        guard case .channel(let r, _, _) = rows[row], case .channel(let c, _, _) = columns[col] else {
            return false
        }
        return owners.own(row: r, col: c)
    }

    /// A channel crossing whose act is under way.
    func isPending(row: Int, col: Int) -> Bool {
        guard !pending.isEmpty, case .channel(let r, _, _) = rows[row], case .channel(let c, _, _) = columns[col]
        else { return false }
        return pending.contains(ScreenModel.cellKey(r, c))
    }

    func mark(row: Int, col: Int) -> CellMark? {
        if case .channel(let r, _, _) = rows[row], case .channel(let c, _, _) = columns[col] {
            return routes[r]?[c].map { CellMark($0.kind) }
        }
        guard let under = rowKeys(row) else { return nil }
        let over: [String]
        switch columns[col] {
        case .channel(let key, _, _): over = [key]
        case .folded(_, _, let fold), .location(_, _, let fold), .more(_, _, _, _, let fold, _): over = fold
        case .empty, .unknown: return nil
        }
        let at = row * columns.count + col
        let sum = summaries[at] ?? summary(under, over)
        summaries[at] = sum
        return sum.problem ? .problemDot : sum.on ? .dot : nil
    }
}
