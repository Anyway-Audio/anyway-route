// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import CoreGraphics

/// Where the matrix's rows, columns and pinned headers are, in points: the mockup's sizes
/// (`body.phone` in mockups.css). All of it is in the grid's own coordinates, with the labels
/// and headers at the origin as they stand before any scroll.
struct GridGeometry: Sendable {
    /// The label column.
    static let labelWidth: CGFloat = 144
    /// The four header rows: location, device, block, channel.
    static let locationHeader: CGFloat = 24
    static let deviceHeader: CGFloat = 136
    static let blockHeader: CGFloat = 48
    static let channelHeader: CGFloat = 72
    static let headerHeight = locationHeader + deviceHeader + blockHeader + channelHeader
    static let cell: CGFloat = 24
    /// A location's row and a device's (page.css's 4 units); the others are a cell high.
    static let headRow: CGFloat = 32
    /// How far from a cell's centre, each way, a finger still means it: half of 44 pt.
    static let reach: CGFloat = 22

    /// The top of each row, and the bottom of the last.
    private let tops: [CGFloat]
    /// The rows and columns a finger can mean: those that are one channel.
    private let channelRows: [Int]
    private let channelCols: [Int]
    let columnCount: Int
    var rowCount: Int { tops.count - 1 }

    init(rows: [DrawnRow], columns: [DrawnColumn]) {
        var tops = [Self.headerHeight]
        tops.reserveCapacity(rows.count + 1)
        var channelRows: [Int] = []
        for (i, row) in rows.enumerated() {
            let height = switch row {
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
    func nearest(_ p: CGPoint) -> (row: Int, col: Int)? {
        guard p.x >= Self.labelWidth, p.x < size.width, p.y >= Self.headerHeight, p.y < size.height,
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
        let top = max(viewport.minY, 0) + Self.headerHeight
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
