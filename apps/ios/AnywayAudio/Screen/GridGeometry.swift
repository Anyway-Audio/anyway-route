// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import CoreGraphics

/// Where the matrix's rows, columns and pinned headers are, in points: the mockup's sizes
/// (`body.phone` in mockups.css). All of it is in the grid's own coordinates, with the labels
/// and headers at the origin as they stand before any scroll.
struct GridGeometry: Sendable {
    /// The label column.
    static let labelWidth: CGFloat = 144
    /// The four header rows: location, device, block, channel. Names stand in two lines where their
    /// columns leave the room.
    struct Head: Equatable, Sendable {
        let location, device, block, channel: CGFloat
        var height: CGFloat { location + device + block + channel }

        static let upright = Head(location: 36, device: 120, block: 72, channel: 64)
        /// A phone turned: little height, so that the rows have some (three whole ones on an iPhone 13
        /// mini with a change planned), and still room for a name such as "Lobby speaker" on end over
        /// one column, and "Wedge 1".
        static let low = Head(location: 22, device: 104, block: 32, channel: 48)
        /// Scrolled down, upright or turned: each column's device and its channel, no more.
        static let shrunk = Head(location: 0, device: 60, block: 0, channel: 48)

        /// `part` of the way from this head to the shrunk one.
        func shrunk(by part: CGFloat) -> Head {
            func way(_ from: CGFloat, _ to: CGFloat) -> CGFloat { from + (to - from) * part }
            return Head(location: way(location, Head.shrunk.location), device: way(device, Head.shrunk.device),
                        block: way(block, Head.shrunk.block), channel: way(channel, Head.shrunk.channel))
        }
    }
    let head: Head
    /// What lies over the head at the top of the scroll (the switches and the status line), and how
    /// much of it, from its foot, is never scrolled away.
    let above: CGFloat
    let pinned: CGFloat
    /// Whether what is above and the head get out of the way of a scroll.
    var shrinks = false

    /// How far a scroll shrinks; past it the rows pass under what is left.
    var range: CGFloat { shrinks ? above - pinned + head.height - Head.shrunk.height : 0 }

    /// How much is gone at scroll offset `offset`: what the finger has scrolled, up to `range`.
    func collapse(_ offset: CGFloat) -> CGFloat { min(max(offset, 0), range) }

    /// What is seen of what is above the head.
    func aboveShown(_ offset: CGFloat) -> CGFloat { above - min(collapse(offset), above - pinned) }

    /// The head as it is drawn.
    func head(at offset: CGFloat) -> Head {
        let most = head.height - Head.shrunk.height
        let gone = max(collapse(offset) - (above - pinned), 0)
        return gone == 0 ? head : head.shrunk(by: gone / most)
    }

    /// How far down the screen what lies over the rows reaches.
    func headBottom(_ offset: CGFloat) -> CGFloat { above + head.height - collapse(offset) }

    static let cell: CGFloat = 24
    /// A location's row and a device's (page.css's 4 units); the others are a cell high.
    static let headRow: CGFloat = 32
    /// A device's with a note, which has a line of its own under the name.
    static let noteRow: CGFloat = 48
    /// How far from a cell's centre, each way, a finger still means it: half of 44 pt.
    static let reach: CGFloat = 22

    /// The top of each row, and the bottom of the last.
    private let tops: [CGFloat]
    /// The rows and columns a finger can mean: those that are one channel.
    private let channelRows: [Int]
    private let channelCols: [Int]
    let columnCount: Int
    var rowCount: Int { tops.count - 1 }

    init(rows: [DrawnRow], columns: [DrawnColumn], head: Head = .upright, above: CGFloat = 0,
         pinned: CGFloat = 0) {
        self.head = head
        self.above = above
        self.pinned = pinned
        var tops = [above + head.height]
        tops.reserveCapacity(rows.count + 1)
        var channelRows: [Int] = []
        for (i, row) in rows.enumerated() {
            let height = switch row {
            case .device(_, _, _, let note, _, _) where !note.isEmpty: Self.noteRow
            case .location, .device: Self.headRow
            default: Self.cell
            }
            if case .channel = row { channelRows.append(i) }
            tops.append(tops[i] + height)
        }
        self.tops = tops
        self.channelRows = channelRows
        channelCols = columns.indices.filter { if case .channel = columns[$0] { true } else { false } }
        columnCount = columns.count
    }

    /// The whole grid, headers and labels included.
    var size: CGSize {
        CGSize(width: x(columnCount), height: tops[rowCount])
    }

    /// The left edge of column `col`.
    func x(_ col: Int) -> CGFloat { Self.labelWidth + CGFloat(col) * Self.cell }

    /// The top of row `row`.
    func y(_ row: Int) -> CGFloat { tops[row] }

    func height(row: Int) -> CGFloat { tops[row + 1] - tops[row] }

    func cellRect(row: Int, col: Int) -> CGRect {
        CGRect(x: x(col), y: y(row), width: Self.cell, height: height(row: row))
    }

    /// The channel cell whose centre is nearest `p`; nil outside the cells, or with none within
    /// reach each way.
    func nearest(_ p: CGPoint, offset: CGFloat = 0) -> (row: Int, col: Int)? {
        guard p.x >= Self.labelWidth, p.x < size.width, p.y >= max(offset, 0) + headBottom(offset),
              p.y < size.height,
              let col = Self.closest(channelCols, to: p.x, centre: { x($0) + Self.cell / 2 }),
              let row = Self.closest(channelRows, to: p.y, centre: { y($0) + height(row: $0) / 2 })
        else { return nil }
        return (row, col)
    }

    /// The one of `indices` (in order) whose centre is nearest `at`, if within reach.
    private static func closest(_ indices: [Int], to at: CGFloat, centre: (Int) -> CGFloat) -> Int? {
        let after = partition(indices.count) { centre(indices[$0]) < at }
        let near = [after - 1, after].filter(indices.indices.contains).map { indices[$0] }
        guard let best = near.min(by: { abs(centre($0) - at) < abs(centre($1) - at) }),
              abs(centre(best) - at) <= reach else { return nil }
        return best
    }

    /// Where a scroll that would come to rest at `offset` rests: with a whole row under the headers
    /// and a whole column beside the labels, so that no name is cut by them. `most`: the furthest it
    /// can go, where it stays (the last row is then whole at the foot).
    func rest(_ offset: CGPoint, most: CGPoint) -> CGPoint {
        func near(_ at: CGFloat, _ most: CGFloat, _ edges: (Int) -> CGFloat, _ count: Int) -> CGFloat {
            guard at > 0, at < most else { return at }
            let after = Self.partition(count) { edges($0) < at }
            // The end counts as one: a scroll that nearly reaches it does.
            let there = [after - 1, after].filter { (0..<count).contains($0) }.map(edges) + [most]
            return min(there.min { abs($0 - at) < abs($1 - at) } ?? at, most)
        }
        // While the head shrinks no row passes under it: the scroll rests where it was let go.
        let under = above + head.height - range
        return CGPoint(x: near(offset.x, most.x, { CGFloat($0) * Self.cell }, columnCount),
                       y: offset.y <= range && range > 0 ? offset.y
                           : near(offset.y, most.y, { tops[$0] - under }, rowCount))
    }

    /// The first of `0..<count` for which `before` is false.
    private static func partition(_ count: Int, _ before: (Int) -> Bool) -> Int {
        var low = 0, high = count
        while low < high {
            let mid = (low + high) / 2
            if before(mid) { low = mid + 1 } else { high = mid }
        }
        return low
    }

    /// The rows and columns that show in `viewport` (the part of the grid on screen): those
    /// past the pinned headers and labels, which cover its top and left.
    func visible(_ viewport: CGRect) -> (rows: Range<Int>, cols: Range<Int>) {
        let left = max(viewport.minX, 0) + Self.labelWidth
        let top = max(viewport.minY, 0) + headBottom(viewport.minY)
        let firstRow = Self.partition(rowCount) { tops[$0 + 1] <= top }
        let endRow = Self.partition(rowCount) { tops[$0] < viewport.maxY }
        let firstCol = Self.index((left - Self.labelWidth) / Self.cell, .down, columnCount)
        let endCol = Self.index((viewport.maxX - Self.labelWidth) / Self.cell, .up, columnCount)
        return (firstRow..<max(firstRow, endRow), firstCol..<max(firstCol, endCol))
    }

    private static func index(_ value: CGFloat, _ rule: FloatingPointRoundingRule, _ count: Int) -> Int {
        Int(min(max(value.rounded(rule), 0), CGFloat(count)))
    }

    /// Where the callout for `cell` goes, as the mockup places it: 32 pt right of the cell's
    /// left edge and 8 pt above it, kept 16 pt inside `bounds`.
    func calloutOrigin(for cell: CGRect, size: CGSize, in bounds: CGRect) -> CGPoint {
        let inside = bounds.insetBy(dx: 16, dy: 16)
        return CGPoint(x: max(inside.minX, min(cell.minX + 32, inside.maxX - size.width)),
                       y: max(inside.minY, min(cell.minY - 8 - size.height, inside.maxY - size.height)))
    }
}
