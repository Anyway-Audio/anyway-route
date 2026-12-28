// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile
import Foundation
import SwiftUI
import Testing
@testable import AnywayAudio

extension GridGeometry {
    /// A grid of `rows` channel rows and `cols` channel columns, with made-up keys.
    static func sample(rows: Int, cols: Int) -> GridGeometry {
        GridGeometry(rows: sampleRows(rows), columns: sampleColumns(cols))
    }

    static func sampleRows(_ n: Int) -> [DrawnRow] {
        (0..<n).map { .channel(key: "r\($0)", device: "d", group: "g") }
    }

    static func sampleColumns(_ n: Int) -> [DrawnColumn] {
        (0..<n).map { .channel(key: "c\($0)", device: "e", block: "b") }
    }
}

@Test func nearestPicksTheCellUnderAFingerAndNilOutside() {
    let g = GridGeometry.sample(rows: 10, cols: 10)
    let c = g.cellRect(row: 3, col: 4)
    #expect(g.nearest(CGPoint(x: c.midX + 10, y: c.midY - 10))! == (3, 4))
    #expect(g.nearest(CGPoint(x: 10, y: 400)) == nil)   // the row labels
    #expect(g.nearest(CGPoint(x: c.midX, y: 20)) == nil) // the headers
}

@Test func theMockupsSizes() {
    let rows: [DrawnRow] = [
        .location(key: "r:l", name: "Stage", fold: nil),
        .device(key: "r:s", device: "s", name: "Stagebox A", note: "", noteTitle: "", fold: nil),
        .group(key: "r:s:g", device: "s", group: "g", fold: nil),
        .channel(key: "k", device: "s", group: "g"),
    ]
    let g = GridGeometry(rows: rows, columns: GridGeometry.sampleColumns(2))
    // 144 pt of labels; headers of 36, 120, 72 and 64 pt; rows of 32 (a location, a device) and 24.
    #expect(g.cellRect(row: 0, col: 0) == CGRect(x: 144, y: 292, width: 24, height: 32))
    #expect(g.cellRect(row: 1, col: 0) == CGRect(x: 144, y: 324, width: 24, height: 32))
    #expect(g.cellRect(row: 3, col: 1) == CGRect(x: 168, y: 380, width: 24, height: 24))
    #expect(g.size == CGSize(width: 192, height: 404))
}

/// A phone turned: lower headers, and each row where it was under them, so that the place in the
/// matrix stays through the turn. A device with a note has a second line for it.
@Test func turnedTheHeadersAreLowerAndTheRowsStay() {
    let rows: [DrawnRow] = [
        .device(key: "r:s", device: "s", name: "Amp", note: "no sends", noteTitle: "", fold: nil),
    ] + GridGeometry.sampleRows(3)
    let up = GridGeometry(rows: rows, columns: GridGeometry.sampleColumns(2))
    let low = GridGeometry(rows: rows, columns: GridGeometry.sampleColumns(2), head: .low)
    // At most 206 pt: three whole rows under it on a turned iPhone 13 mini with a change planned
    // (LayoutUITests), and room for "Lobby speaker" and "Wedge 1" on end.
    #expect(low.head.height <= 206 && low.head.height < up.head.height)
    for row in rows.indices { #expect(up.y(row) - up.head.height == low.y(row) - low.head.height) }
    #expect(up.height(row: 0) == GridGeometry.noteRow)
}

/// The scroll rests with whole rows and columns under the headers and labels; at its ends it stays.
@Test func theScrollRestsOnWholeCells() {
    let g = GridGeometry.sample(rows: 100, cols: 50)
    let most = CGPoint(x: 800, y: 1_700)
    #expect(g.rest(CGPoint(x: 0, y: 0), most: most) == .zero)
    #expect(g.rest(CGPoint(x: 30, y: 37), most: most) == CGPoint(x: 24, y: 48))
    #expect(g.rest(CGPoint(x: 800, y: 1_700), most: most) == most)
    #expect(g.rest(CGPoint(x: 799, y: 1_699), most: most) == most)
    #expect(g.rest(CGPoint(x: -20, y: -20), most: most) == CGPoint(x: -20, y: -20), "a bounce")
}

@Test func onlyChannelCrossingsAreTapped() {
    let rows: [DrawnRow] = [
        .location(key: "r:l", name: "Stage", fold: nil),
        .channel(key: "k", device: "s", group: "g"),
    ]
    let columns: [DrawnColumn] = [.empty(key: "e:x", device: "x")] + GridGeometry.sampleColumns(1)
    let g = GridGeometry(rows: rows, columns: columns)
    // In the location row, near the channel row below: that row. On the column that routes
    // nothing, near the channel column: that column.
    #expect(g.nearest(CGPoint(x: g.cellRect(row: 1, col: 0).midX + 8, y: 320))! == (1, 1))
    // Nothing within 22 pt.
    let far = GridGeometry(rows: rows, columns: [.empty(key: "e:x", device: "x")])
    #expect(far.nearest(CGPoint(x: 156, y: 332)) == nil)
}

@Test func visibleRangeIsOnlyWhatIsOnScreen() {
    let g = GridGeometry.sample(rows: 4096, cols: 4096)
    let v = g.visible(CGRect(x: 0, y: 0, width: 390, height: 844))
    #expect(v.cols.count <= 12 && v.rows.count <= 40)
    // Scrolled: the cells that show are the ones between the pinned headers and the edges.
    let w = g.visible(CGRect(x: 2400, y: 2400, width: 390, height: 844))
    #expect(w.cols == 100..<111)
    #expect(w.rows.lowerBound == 100 && w.rows.count <= 25)
    // Past the end (a bounce).
    #expect(g.visible(CGRect(x: 200_000, y: 200_000, width: 390, height: 844)).cols.isEmpty)
}

@Test func calloutStaysOnScreen() {
    let g = GridGeometry.sample(rows: 10, cols: 30)
    let o = g.calloutOrigin(for: g.cellRect(row: 9, col: 29), size: CGSize(width: 224, height: 72), in: CGRect(x: 0, y: 0, width: 390, height: 844))
    #expect(o.x + 224 <= 390 - 16 && o.x >= 16)
}

/// A press on the top row, just under the pinned headers, with a callout taller than the room
/// above it (large text): the callout stays 16 pt inside the top and bottom.
@Test func calloutStaysOnScreenUpAndDown() {
    let g = GridGeometry.sample(rows: 10, cols: 30)
    let top = g.cellRect(row: 0, col: 0)
    let size = CGSize(width: 224, height: 320)
    for bounds in [CGRect(x: 0, y: 0, width: 390, height: 844), CGRect(x: 0, y: 200, width: 390, height: 600)] {
        let o = g.calloutOrigin(for: top, size: size, in: bounds)
        #expect(o.y >= bounds.minY + 16, "\(bounds)")
        #expect(o.y + size.height <= bounds.maxY - 16, "\(bounds)")
    }
}

@Test func theCalloutSitsAsInTheMockup() {
    let g = GridGeometry.sample(rows: 20, cols: 10)
    let cell = g.cellRect(row: 10, col: 0)
    let o = g.calloutOrigin(for: cell, size: CGSize(width: 224, height: 72), in: CGRect(x: 0, y: 0, width: 500, height: 844))
    #expect(o == CGPoint(x: cell.minX + 32, y: cell.minY - 80))
}

@MainActor
private func sampleModel() -> ScreenModel {
    let core = FakeCore()
    let changes = CoreChanges()
    let listen = ListenModel(core: core, changes: changes, session: FakeSession(),
                             notifications: NotificationCenter())
    let suite = "grid-\(UUID().uuidString)"
    return ScreenModel(core: core, listen: listen, changes: changes, defaults: UserDefaults(suiteName: suite)!)
}

@Test @MainActor func accessibilityCellsCarryTheCoresLabels() {
    let model = sampleModel()
    let content = GridContent(rows: model.rows, columns: model.columns, data: model.data)
    let cells = MatrixGrid.accessibilityCells(model, content: content)
    // One a channel crossing, each a button with the core's words: Vox on the left ear is on
    // and playing, on the right ear off.
    let channels = model.rows.filter { if case .channel = $0 { true } else { false } }.count
    let cols = model.columns.filter { if case .channel = $0 { true } else { false } }.count
    #expect(cells.count == channels * cols)
    let labels = cells.map(\.label)
    #expect(labels.contains("Stage 1-8 8 → Listen Left: on, playing"))
    #expect(labels.contains("Stage 1-8 8 → Listen Right: off"))
}

@Test @MainActor func theSamplesMarksAndHeadersAreTheCores() {
    let model = sampleModel()
    let content = GridContent(rows: model.rows, columns: model.columns, data: model.data)
    // Stage 1-8 channel 8 plays in the left ear.
    let vox = model.rows.indices.first { content.rowLabel($0).number == "8" }!
    #expect(content.mark(row: vox, col: 0) == .playing)
    #expect(content.mark(row: vox, col: 1) == nil)
    #expect(content.rowLabel(vox).name == "Vox" && content.rowLabel(vox).number == "8")
    #expect(content.locationRuns.first?.name == "Listen")
    #expect(content.deviceRuns.first?.name == "This phone")
    #expect(content.deviceRuns.first?.fold == nil)
    #expect(content.deviceRuns.contains { $0.name == "Console" && $0.place == "Rack B" && $0.fold == "c:c" })
    #expect(!content.blockRuns.contains { $0.name == "JACK" })
    #expect(content.blockRuns.contains { $0.name == "Apps" })
}

/// A device's own send on its own receive is dimmed (shaded as page.css's td.own), keeps its
/// mark, is still a crossing a finger finds and a tap routes, and VoiceOver says "own device".
@Test @MainActor func anOwnCrossingIsDimmedAndStillTapped() throws {
    let model = sampleModel()
    let content = GridContent(rows: model.rows, columns: model.columns, data: model.data)
    let cells = model.rows.indices.flatMap { r in model.columns.indices.map { (r, $0) } }
    let own = cells.filter { content.isOwn(row: $0.0, col: $0.1) }
    try #require(!own.isEmpty)
    // The Listen columns are no device's own.
    #expect(!own.contains { $0.1 == 0 || $0.1 == 1 })
    let geometry = content.geometry
    for (r, c) in own {
        let cell = geometry.cellRect(row: r, col: c)
        #expect(geometry.nearest(CGPoint(x: cell.midX, y: cell.midY))! == (r, c))
        guard case .channel(let row, _, _) = model.rows[r], case .channel(let col, _, _) = model.columns[c] else {
            Issue.record("not a channel crossing"); continue
        }
        let tap = model.data.tap(.direct, .cell(row: row, col: col))
        if case .nothing = tap { Issue.record("\(tap)") }
    }
    let labels = MatrixGrid.accessibilityCells(model, content: content)
    let (r, c) = own[0]
    guard case .channel(let row, _, _) = model.rows[r], case .channel(let col, _, _) = model.columns[c] else { return }
    let label = try #require(labels.first { $0.row == row && $0.col == col }).label
    #expect(label.hasSuffix(", own device"))
    #expect(labels.filter { $0.label.hasSuffix(", own device") }.count == own.count)
}

@Test @MainActor func aFoldedRowSumsWhatIsUnderIt() {
    let model = sampleModel()
    model.toggleFold("r:s")
    let content = GridContent(rows: model.rows, columns: model.columns, data: model.data)
    let row = model.rows.indices.first {
        if case .device(_, "s", _, _, _, _) = model.rows[$0] { true } else { false }
    }!
    #expect(content.mark(row: row, col: 0) == .dot)
    model.toggleFold("r:s")
}

@Test @MainActor func oneFrameAt4096IsQuick() {
    let n = 4096
    let rows = GridGeometry.sampleRows(n), columns = GridGeometry.sampleColumns(n)
    let status = Status(kind: .playing, words: "Playing", reason: "", heardMs: nil)
    let routes = Dictionary(uniqueKeysWithValues: (0..<n).map { ("r\($0)", ["c\($0)": status]) })
    let content = GridContent(rows: rows, columns: columns,
                              matrix: Matrix(byLocation: false, sends: [], receives: [], routes: routes),
                              summary: { _, _ in Summary() })
    let viewport = CGRect(x: 24_000, y: 24_000, width: 390, height: 844)
    let clock = ContinuousClock()
    var drawn = 0
    // The frame's pixels, so that the time measured includes making them.
    let bitmap = CGContext(data: nil, width: 390, height: 844, bitsPerComponent: 8, bytesPerRow: 0,
                           space: CGColorSpaceCreateDeviceRGB(),
                           bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    let times = (0..<20).map { i in
        // A new place each time, so that nothing is served from the last frame.
        let port = viewport.offsetBy(dx: CGFloat(i * 24), dy: CGFloat(i * 24))
        let renderer = ImageRenderer(content: Canvas { context, _ in
            context.translateBy(x: -port.minX, y: -port.minY)
            MatrixGrid.draw(&context, content: content, visible: content.geometry.visible(port),
                            litRows: ["r1000"], litCols: ["c1000"], tapped: nil)
            drawn += 1
        }.frame(width: port.width, height: port.height))
        return clock.measure {
            if let image = renderer.cgImage {
                bitmap.draw(image, in: CGRect(x: 0, y: 0, width: 390, height: 844))
            }
        }
    }.sorted()
    let median = times[times.count / 2]
    #expect(drawn >= 20)
    // Something was drawn.
    let pixels = UnsafeRawBufferPointer(start: bitmap.data, count: bitmap.bytesPerRow * bitmap.height)
    #expect(pixels.contains { $0 != 0 })
    #expect(median < .milliseconds(8))
}

/// The grid's lines are 25 % black in light and 30 % white in dark over every crossing, a plain
/// one and a shaded one alike (one that routes nothing, a device's own): the shade is filled
/// first and the lines over it. (page.css's td.na and td.own take their borders away; the phone
/// does not.)
@Test @MainActor func theGridLinesAreOneShadeOverEveryCrossing() throws {
    let model = sampleModel()
    let content = GridContent(rows: model.rows, columns: model.columns, data: model.data)
    let geometry = content.geometry
    let cells = model.rows.indices.flatMap { r in model.columns.indices.map { (r, $0) } }
    // A crossing whose left edge is a hairline (not a rule), shaded and plain.
    let hairline = { (c: (Int, Int)) in content.boundaries[c.1] == .none && c.1 > 0 }
    let shaded = try #require(cells.first { content.isOwn(row: $0.0, col: $0.1) && hairline($0) })
    let plain = try #require(cells.first {
        content.hasCells(row: $0.0) && content.mark(row: $0.0, col: $0.1) == nil
            && !content.isOwn(row: $0.0, col: $0.1) && !content.routesNothing(col: $0.1) && hairline($0)
            && !content.isOwn(row: $0.0, col: $0.1 - 1) && !content.routesNothing(col: $0.1 - 1)
    })
    for scheme in [ColorScheme.light, .dark] {
        let width = Int(geometry.size.width), height = Int(geometry.size.height)
        let renderer = ImageRenderer(content: Canvas { context, _ in
            MatrixGrid.draw(&context, content: content,
                            visible: (rows: 0..<geometry.rowCount, cols: 0..<geometry.columnCount),
                            litRows: [], litCols: [], tapped: nil)
        }.frame(width: geometry.size.width, height: geometry.size.height).environment(\.colorScheme, scheme))
        renderer.scale = 1
        let image = try #require(renderer.cgImage)
        let bitmap = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                                            bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
                                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        let ground: CGFloat = scheme == .dark ? 0 : 1
        bitmap.setFillColor(CGColor(red: ground, green: ground, blue: ground, alpha: 1))
        bitmap.fill(CGRect(x: 0, y: 0, width: width, height: height))
        bitmap.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        let pixels = UnsafeRawBufferPointer(start: bitmap.data, count: width * 4 * height)
        func grey(_ x: CGFloat, _ y: CGFloat) -> Double { Double(pixels[(Int(y) * width + Int(x)) * 4]) }
        for (r, c) in [shaded, plain] {
            let cell = geometry.cellRect(row: r, col: c)
            // Clear of the mark at the foot and of the line under the row.
            let y = cell.minY + 4
            let line = grey(cell.minX, y), fill = grey(cell.minX + 6, y)
            // The line over the fill: 25 % black, or 30 % white.
            let want = scheme == .dark ? fill + (255 - fill) * Double(Style.gridLineAlpha.dark)
                : fill * (1 - Double(Style.gridLineAlpha.light))
            #expect(abs(line - want) <= 3, "\(scheme) \(r),\(c): line \(line), fill \(fill), want \(want)")
        }
    }
    #expect(Style.gridLineAlpha == (0.25, 0.30))
}
