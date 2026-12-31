// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI
import UIKit.UIGestureRecognizerSubclass

/// The matrix: a two-way scroll under pinned headers and labels. The cells are one Canvas of
/// what is on screen; what a finger on one means is asked of the screen's model.
struct MatrixGrid: View {
    let model: ScreenModel
    /// The switches and the status line: they lie over the grid's top and scroll away with the
    /// head. `statusStays`: the line says something that must stay in sight.
    var switches = AnyView(EmptyView())
    var status = AnyView(EmptyView())
    var statusStays = false
    @State private var switchesHeight: CGFloat = 0
    @State private var statusHeight: CGFloat = 0
    /// A phone turned has little height: the headers take less of it. The view stays the same one, so
    /// that the place in the matrix does.
    @Environment(\.verticalSizeClass) private var height

    var body: some View {
        // The names are looked up here, once a change of the core's or a fold; a scroll reads
        // only the view below.
        GridScroller(model: model, content: GridContent(rows: model.rows, columns: model.columns,
                                                        matrix: model.matrix, summary: model.data.summary,
                                                        owners: model.owners, pending: model.pending,
                                                        marks: model.lockState.marks,
                                                        head: height == .compact ? .low : .upright,
                                                        above: switchesHeight + statusHeight,
                                                        pinned: statusStays ? statusHeight : 0),
                     switches: switches.onGeometryChange(for: CGFloat.self) { $0.size.height } action: { switchesHeight = $0 },
                     status: status.onGeometryChange(for: CGFloat.self) { $0.size.height } action: { statusHeight = $0 })
    }

    /// One channel crossing for the accessibility tree.
    struct AccessibilityCell: Identifiable {
        let row: String
        let col: String
        let label: String
        /// Whether it was on when its label was read: what an activate acts on.
        let on: Bool
        /// In the grid's coordinates.
        let rect: CGRect
        var id: [String] { [row, col] }
    }

    /// The channel crossings among `visible` (nil: all), in reading order, in the core's words.
    static func accessibilityCells(_ model: ScreenModel, content: GridContent,
                                   visible: (rows: Range<Int>, cols: Range<Int>)? = nil) -> [AccessibilityCell] {
        let (rows, columns, geometry) = (content.rows, content.columns, content.geometry)
        let range = visible ?? (rows.indices, columns.indices)
        return range.rows.clamped(to: rows.indices).flatMap { r -> [AccessibilityCell] in
            guard case .channel(let row, _, _) = rows[r] else { return [] }
            return range.cols.clamped(to: columns.indices).compactMap { c in
                guard case .channel(let col, _, _) = columns[c],
                      let words = model.data.crossing(model.mode, row: row, col: col) else { return nil }
                // A device's own send on its own receive says so: it is drawn dimmed (the owners
                // read once a refresh, as the grid reads them).
                var label = content.isOwn(row: r, col: c) ? "\(words.label), own device" : words.label
                // Planned, or its plan does not stand: the core's words.
                if let mark = content.planned(row: r, col: c) { label += ", \(mark.words)" }
                // Under way: said as the status line says it.
                if model.pending.contains(ScreenModel.cellKey(row, col)) { label += " …" }
                return AccessibilityCell(row: row, col: col, label: label,
                                         on: model.matrix?.route(row: row, col: col) != nil,
                                         rect: geometry.cellRect(row: r, col: c))
            }
        }
    }

    /// Draws the cells in `visible`, in the grid's coordinates.
    static func draw(_ context: inout GraphicsContext, content: GridContent,
                     visible: (rows: Range<Int>, cols: Range<Int>),
                     litRows: Set<String>, litCols: Set<String>, tapped: (row: Int, col: Int)?) {
        let geometry = content.geometry
        guard !visible.cols.isEmpty else { return }
        let left = geometry.x(visible.cols.lowerBound)
        let width = geometry.x(visible.cols.upperBound) - left
        let lit = (rows: Set(litRows.compactMap { content.rowIndex[$0] }),
                   cols: Set(litCols.compactMap { content.colIndex[$0] }))
        // One path a colour, filled once.
        var shade = Path(), lines = Path(), rules = Path(), ink = Path(), grey = Path(), red = Path()
        for row in visible.rows {
            let top = geometry.y(row), height = geometry.height(row: row)
            let across = CGRect(x: left, y: top, width: width, height: 1)
            // Each row has a hairline under it, but the last before a location, which begins
            // with 2 pt of rule.
            let next = row + 1 < geometry.rowCount ? content.rows[row + 1] : nil
            let lined = content.hasCells(row: row) || content.isLocation(row)
            if case .location = next {} else if lined {
                lines.addRect(across.offsetBy(dx: 0, dy: height - 1))
            }
            if content.isLocation(row), row > 0 {
                rules.addRect(CGRect(x: left, y: top, width: width, height: 2))
            }
            // A device under a header with no line of its own draws one over itself.
            if case .device = content.rows[row], row > 0,
               !content.hasCells(row: row - 1), !content.isLocation(row - 1) {
                lines.addRect(across)
            }
            guard content.hasCells(row: row) else { continue }
            for col in visible.cols {
                let cell = geometry.cellRect(row: row, col: col)
                let nothing = content.routesNothing(col: col)
                // A device's own send on its own receive is dimmed as page.css's td.own is (the
                // shade of a column that routes nothing), and keeps its mark and its tap.
                if nothing || content.isOwn(row: row, col: col) || lit.rows.contains(row) || lit.cols.contains(col) {
                    shade.addRect(cell)
                }
                let boundary = content.boundaries[col]
                if boundary == .none {
                    lines.addRect(CGRect(x: cell.minX, y: cell.minY, width: 1, height: cell.height))
                } else {
                    rules.addRect(CGRect(x: cell.minX, y: cell.minY, width: boundary.width, height: cell.height))
                }
                // An act under way: its mark greys until it ends (the page greys a busy name); an
                // empty one shows a grey ring.
                let busy = !nothing && content.isPending(row: row, col: col)
                // In a taller row the square keeps to the foot.
                let centre = CGPoint(x: cell.midX, y: cell.maxY - GridGeometry.cell / 2)
                func square(_ side: CGFloat) -> CGRect {
                    CGRect(x: centre.x - side / 2, y: centre.y - side / 2, width: side, height: side)
                }
                func ring(_ path: inout Path, _ width: CGFloat) {
                    let outer = square(12)
                    path.addRect(CGRect(x: outer.minX, y: outer.minY, width: 12, height: width))
                    path.addRect(CGRect(x: outer.minX, y: outer.maxY - width, width: 12, height: width))
                    path.addRect(CGRect(x: outer.minX, y: outer.minY + width, width: width, height: 12 - 2 * width))
                    path.addRect(CGRect(x: outer.maxX - width, y: outer.minY + width, width: width, height: 12 - 2 * width))
                }
                // Planned for TAKE, over the route's own mark, as the page draws it: a half square
                // will come on, a cut one will go off, a red cross does not stand.
                if !nothing, let plan = content.planned(row: row, col: col) {
                    let b = square(12)
                    func corner(_ path: inout Path, _ points: [CGPoint]) {
                        path.addLines(points)
                        path.closeSubpath()
                    }
                    switch plan.kind {
                    case .coming:
                        ring(&ink, 1)
                        corner(&ink, [CGPoint(x: b.minX, y: b.minY), CGPoint(x: b.maxX, y: b.maxY),
                                      CGPoint(x: b.minX, y: b.maxY)])
                    case .going:
                        corner(&ink, [CGPoint(x: b.minX, y: b.minY + 2.4), CGPoint(x: b.maxX - 2.4, y: b.maxY),
                                      CGPoint(x: b.minX, y: b.maxY)])
                        corner(&ink, [CGPoint(x: b.minX + 2.4, y: b.minY), CGPoint(x: b.maxX, y: b.minY),
                                      CGPoint(x: b.maxX, y: b.maxY - 2.4)])
                    case .refused, .unknown:
                        var cross = Path()
                        cross.move(to: CGPoint(x: b.minX, y: b.minY))
                        cross.addLine(to: CGPoint(x: b.maxX, y: b.maxY))
                        cross.move(to: CGPoint(x: b.maxX, y: b.minY))
                        cross.addLine(to: CGPoint(x: b.minX, y: b.maxY))
                        red.addPath(cross.strokedPath(StrokeStyle(lineWidth: 2)))
                    }
                    continue
                }
                guard !nothing, let mark = content.mark(row: row, col: col) ?? (busy ? .off : nil) else { continue }
                switch mark {
                case .playing where busy: grey.addRect(square(12))
                case .problem where busy: ring(&grey, 2)
                case .off where busy: ring(&grey, 1)
                case .playing: ink.addRect(square(12))
                case .problem: ring(&red, 2)
                case .off: ring(&ink, 1)
                case .unknown: grey.addRect(square(12))
                case .dot: ink.addEllipse(in: square(6))
                case .problemDot: red.addEllipse(in: square(6))
                }
            }
        }
        context.fill(shade, with: .color(Style.highlight))
        context.fill(lines, with: .color(Style.gridLine))
        context.fill(rules, with: .color(Style.ruleColor))
        context.fill(ink, with: .color(.primary))
        context.fill(grey, with: .color(Style.mute))
        context.fill(red, with: .color(Style.attention))
        if let tapped, tapped.row < geometry.rowCount, tapped.col < geometry.columnCount {
            let cell = geometry.cellRect(row: tapped.row, col: tapped.col)
            context.stroke(Path(cell.insetBy(dx: 1, dy: 1)), with: .color(.primary), lineWidth: 2)
        }
    }
}

/// The scroll rests with a whole row and a whole column under the headers and labels
/// (`GridGeometry.rest`).
private struct WholeCells: ScrollTargetBehavior {
    let geometry: GridGeometry

    func updateTarget(_ target: inout ScrollTarget, context: TargetContext) {
        let most = CGPoint(x: context.contentSize.width - context.containerSize.width,
                           y: context.contentSize.height - context.containerSize.height)
        target.rect.origin = geometry.rest(target.rect.origin, most: most)
    }
}

/// Where the scroll stands: the part of the grid on screen.
private struct ScrollPort: Equatable {
    var offset = CGPoint.zero
    var size = CGSize.zero
    var rect: CGRect { CGRect(origin: offset, size: size) }
}

/// A crossing by its keys.
private struct Crosspoint: Equatable {
    let row: String
    let col: String
}

private struct GridScroller<Switches: View, Status: View>: View {
    let model: ScreenModel
    let content: GridContent
    let switches: Switches
    let status: Status
    @State private var port = ScrollPort()
    /// Where the scroll last came to rest: what the accessibility tree lists.
    @State private var rested = ScrollPort()
    @State private var scrolling = false
    /// The finger left the held crossing: nothing more until it lifts.
    @State private var gone = false
    @State private var calloutSize = CGSize(width: 224, height: 72)
    /// The scroll, moved by a rebuild's shift so that what is in view stays where it was.
    @State private var position = ScrollPosition()
    /// The scroll view's frame in the window: where a finger's touch-down is read.
    @State private var frame = CGRect.zero
    @Environment(\.dynamicTypeSize) private var typeSize

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var width
    @Environment(\.verticalSizeClass) private var height

    /// The content's geometry, shrinking or not: an iPad's head stays unless it takes more than a
    /// third of the height.
    private var geometry: GridGeometry {
        var g = content.geometry
        let pad = width == .regular && height == .regular
        g.shrinks = !pad || g.above + g.head.height > port.size.height / 3
        return g
    }

    /// The offset what is over the rows is drawn for: with less motion, at once, not by degrees.
    private var headOffset: CGFloat {
        let at = port.offset.y
        return reduceMotion ? (at >= geometry.range / 2 ? geometry.range : 0) : at
    }

    var body: some View {
        let geometry = geometry
        let drawn = drawnKeys
        ScrollView([.horizontal, .vertical]) {
            ZStack(alignment: .topLeading) {
                cells
                labels
                headers
                corner
                top
                callout
            }
            // At least the screen's size, or a small grid would sit in its middle.
            .frame(width: max(geometry.size.width, port.size.width),
                   height: max(geometry.size.height, port.size.height), alignment: .topLeading)
        }
        .scrollPosition($position)
        // What the engines are to measure: told when it changes, not at each point of a scroll.
        .onChange(of: drawn, initial: true) { _, keys in model.showDrawn(keys) }
        .scrollTargetBehavior(WholeCells(geometry: geometry))
        .onChange(of: model.shift.count) {
            // Rows or columns came or went above or left of what is in view: it stays put. The
            // shifts of every rebuild since the last frame, added up.
            let by = model.shift.by
            model.shiftApplied()
            position.scrollTo(point: CGPoint(x: max(0, port.offset.x + by.x), y: max(0, port.offset.y + by.y)))
        }
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { old, new in
            frame = new
            // Moved on screen (a line above grew, the keyboard): what is under a finger slid.
            if old != new { model.screenMoved() }
        }
        .onChange(of: typeSize) { model.screenMoved() }
        .onScrollGeometryChange(for: ScrollPort.self) { scroll in
            ScrollPort(offset: CGPoint(x: scroll.contentOffset.x + scroll.contentInsets.leading,
                                 y: scroll.contentOffset.y + scroll.contentInsets.top),
                 size: scroll.containerSize)
        } action: { _, new in
            port = new
            model.viewport = new.rect
            if !scrolling { rested = new }
        }
        .onScrollPhaseChange { _, phase in
            scrolling = phase.isScrolling
            if !scrolling { rested = port }
        }
    }

    /// The keys of the channel rows and columns on screen.
    private var drawnKeys: [String] {
        guard !port.size.equalTo(.zero) else { return [] }
        let visible = geometry.visible(port.rect)
        return visible.rows.compactMap { if case .channel(let key, _, _) = content.rows[$0] { key } else { nil } }
            + visible.cols.compactMap { if case .channel(let key, _, _) = content.columns[$0] { key } else { nil } }
    }

    private var levels: Levels { Levels(board: model.levels, words: model.levelWords) }

    // MARK: Cells and fingers

    private var cells: some View {
        let port = port
        let lit = lit
        let outlined = outlined
        return ZStack(alignment: .topLeading) {
            // Takes the fingers, over the whole grid.
            Color.clear
                .contentShape(Rectangle())
                .gesture(tap)
                .gesture(HoldGesture { state, start, now in hold(state, start: start, now: now) })
                .gesture(TouchDown(down: { touchDown(at: $0) }, up: { model.touchReset() }))
                .accessibilityHidden(true)
            Canvas { context, _ in
                context.translateBy(x: -port.offset.x, y: -port.offset.y)
                MatrixGrid.draw(&context, content: content, visible: geometry.visible(port.rect),
                                litRows: lit.rows, litCols: lit.cols, tapped: outlined)
            }
            .allowsHitTesting(false)
            .accessibilityChildren {
                AccessibilityCells(model: model, content: content, geometry: geometry, port: rested, tap: activate)
            }
            .frame(width: port.size.width, height: port.size.height)
            .offset(x: port.offset.x, y: port.offset.y)
        }
    }

    /// The rows and columns shaded: the trace's, and those of the crossing held.
    private var lit: (rows: Set<String>, cols: Set<String>) {
        var rows = Set(model.trace?.rows ?? []), cols = Set(model.trace?.cols ?? [])
        if let held = model.callout {
            rows.insert(held.row)
            cols.insert(held.col)
        }
        return (rows, cols)
    }

    private var outlined: (row: Int, col: Int)? {
        // The crossing held, or else the one whose tap opened the trace shown.
        guard let at = model.callout.map({ (row: $0.row, col: $0.col) }) ?? model.tracedCell,
              let row = content.rowIndex[at.row], let col = content.colIndex[at.col] else { return nil }
        return (row, col)
    }

    /// The channel crossing a finger at `p` means.
    private func crosspoint(at p: CGPoint) -> Crosspoint? {
        guard let near = geometry.nearest(p, offset: port.offset.y),
              case .channel(let row, _, _) = content.rows[near.row],
              case .channel(let col, _, _) = content.columns[near.col] else { return nil }
        return Crosspoint(row: row, col: col)
    }

    /// VoiceOver's or a keyboard's activate: on the state it read out.
    private func activate(_ cell: MatrixGrid.AccessibilityCell) {
        model.activate(row: cell.row, col: cell.col)
    }

    /// The finger came down at `p` in the window: the crossing under it as drawn now.
    private func touchDown(at p: CGPoint) {
        let at = CGPoint(x: p.x - frame.minX + port.offset.x, y: p.y - frame.minY + port.offset.y)
        let cross = crosspoint(at: at)
        model.touchDown(row: cross?.row, col: cross?.col, still: !scrolling)
    }

    /// A finger's tap: on the crossing under it now, only if that crossing stood there when the
    /// finger came down (`ScreenModel.press(tapped:col:)`).
    private var tap: some Gesture {
        SpatialTapGesture().onEnded { value in
            if let at = crosspoint(at: value.location) { model.press(tapped: at.row, col: at.col) }
        }
    }

    /// A finger held: the callout says what letting go will do, until the finger leaves the
    /// crossing's 44 pt. `start` is where it was held, `now` where it is.
    private func hold(_ state: UIGestureRecognizer.State, start: CGPoint, now: CGPoint) {
        switch state {
        case .began:
            gone = false
            guard let at = crosspoint(at: start) else { return }
            model.press(row: at.row, col: at.col)
        case .changed:
            guard !gone, let held = model.callout, !inBand(now, row: held.row, col: held.col) else { return }
            gone = true
            model.cancelPress()
        case .ended:
            model.letGo()
        case .cancelled, .failed:
            model.cancelPress()
        default:
            break
        }
    }

    /// Whether `p` is still within the 44 pt about the crossing's centre.
    private func inBand(_ p: CGPoint, row: String, col: String) -> Bool {
        guard let r = content.rowIndex[row], let c = content.colIndex[col] else { return false }
        let cell = content.geometry.cellRect(row: r, col: c)
        return abs(p.x - cell.midX) <= GridGeometry.reach && abs(p.y - cell.midY) <= GridGeometry.reach
    }

    @ViewBuilder
    private var callout: some View {
        if let held = model.callout, let r = content.rowIndex[held.row], let c = content.colIndex[held.col] {
            let origin = content.geometry.calloutOrigin(for: content.geometry.cellRect(row: r, col: c),
                                                        size: calloutSize, in: port.rect)
            Callout(crossing: held.crossing)
                .onGeometryChange(for: CGSize.self) { $0.size } action: { calloutSize = $0 }
                .offset(x: origin.x, y: origin.y)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
    }

    // MARK: Pinned labels and headers

    private var labels: some View {
        ForEach(geometry.visible(port.rect).rows, id: \.self) { row in
            GridRowLabel(label: content.rowLabel(row), lit: litRow(row), first: row == 0,
                         level: level(row: row),
                         toggle: { model.toggleFold($0) }, open: { model.openDevice($0) })
                .frame(width: GridGeometry.labelWidth, height: content.geometry.height(row: row))
                .offset(x: port.offset.x, y: content.geometry.y(row))
        }
    }

    private func level(row: Int) -> LevelMarkView? {
        guard case .channel(let key, _, _) = content.rows[row] else { return nil }
        return LevelMarkView(cell: model.levels.cell(key), length: LevelMarkView.row, words: model.levelWords)
    }

    private func litRow(_ row: Int) -> Bool {
        lit.rows.contains { content.rowIndex[$0] == row }
    }

    private var headers: some View {
        GridHeaders(content: content, head: geometry.head(at: headOffset),
                    cols: geometry.visible(port.rect).cols, port: port.rect,
                    lit: Set(lit.cols.compactMap { content.colIndex[$0] }), levels: levels,
                    toggle: { model.toggleFold($0) }, open: { model.openDevice($0) })
            .offset(y: headY)
    }

    /// Where the head stands in the content: under what is seen of the switches and the status.
    private var headY: CGFloat { max(port.offset.y, 0) + geometry.aboveShown(headOffset) + min(port.offset.y, 0) }

    private var corner: some View {
        GridCorner(head: geometry.head(at: headOffset))
            .offset(x: port.offset.x, y: headY)
    }

    /// The switches and the status line, over the grid's top: they leave by its upper edge.
    private var top: some View {
        VStack(alignment: .leading, spacing: 0) {
            switches
            status
        }
        .frame(width: port.size.width, height: geometry.above, alignment: .topLeading)
        .background(Style.background)
        .offset(x: port.offset.x, y: port.offset.y + geometry.aboveShown(headOffset) - geometry.above)
    }
}

/// The crossings on screen, as buttons for VoiceOver and the other ways of using the phone. Its
/// own view, so that the core is asked for their words when a scroll comes to rest, not as it
/// moves.
private struct AccessibilityCells: View {
    let model: ScreenModel
    let content: GridContent
    let geometry: GridGeometry
    let port: ScrollPort
    let tap: (MatrixGrid.AccessibilityCell) -> Void
    /// The crossing VoiceOver's focus is on: its state is noted as it gets there (what is read out).
    @AccessibilityFocusState private var focus: [String]?

    var body: some View {
        // One on another: in a stack that shares out the height, each would sit in its own share.
        ZStack(alignment: .topLeading) {
            ForEach(MatrixGrid.accessibilityCells(model, content: content,
                                                      visible: geometry.visible(port.rect))) { cell in
                Rectangle()
                    .frame(width: cell.rect.width, height: cell.rect.height)
                    .accessibilityElement()
                    .accessibilityLabel(cell.label)
                    .accessibilityAddTraits(.isButton)
                    .accessibilityAction { tap(cell) }
                    .accessibilityFocused($focus, equals: cell.id)
                    .position(x: cell.rect.midX - port.offset.x, y: cell.rect.midY - port.offset.y)
            }
        }
        .onChange(of: focus) { _, now in
            if let now, now.count == 2 { model.focused(row: now[0], col: now[1]) }
        }
    }
}

/// The mockup's callout: from, to, and what letting go does.
private struct Callout: View {
    let crossing: Crossing

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(crossing.from).pageText(weight: .bold)
            Text(crossing.to).pageText()
            // The core's then says the route's state first where a tap opens its trace ("playing ·
            // let go to trace"), as the page's callout has it.
            Text(crossing.then)
                .smallCaps()
                .foregroundStyle(Style.mute)
                .padding(.top, Style.unit / 2)
        }
        .padding(.horizontal, Style.unit * 1.5)
        .padding(.vertical, Style.unit)
        .frame(width: 224, alignment: .leading)
        .fixedSize(horizontal: false, vertical: true)
        .background(Style.background)
        .overlay(Rectangle().strokeBorder(Color.primary, lineWidth: 2))
    }
}

/// A long press that leaves the scroll to scroll: SwiftUI's own, sequenced with a drag, holds
/// back a ScrollView's pan, and gives no place for a finger that has not moved.
private struct HoldGesture: UIGestureRecognizerRepresentable {
    let action: (_ state: UIGestureRecognizer.State, _ start: CGPoint, _ now: CGPoint) -> Void

    final class Coordinator {
        var start = CGPoint.zero
    }

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator() }

    func makeUIGestureRecognizer(context: Context) -> UILongPressGestureRecognizer {
        let recognizer = UILongPressGestureRecognizer()
        recognizer.minimumPressDuration = 0.5
        return recognizer
    }

    func handleUIGestureRecognizerAction(_ recognizer: UILongPressGestureRecognizer, context: Context) {
        let at = context.converter.localLocation
        if recognizer.state == .began { context.coordinator.start = at }
        action(recognizer.state, context.coordinator.start, at)
    }
}

/// The moment a finger comes down, where in the window, and the moment it lifts (or the
/// scroll takes it), and nothing else: it never recognises, so the scroll, the tap and the hold
/// go on as before. What a press does is judged from here.
struct TouchDown: UIGestureRecognizerRepresentable {
    let down: (CGPoint) -> Void
    let up: () -> Void

    final class Recognizer: UIGestureRecognizer {
        var down: ((CGPoint) -> Void)?
        var up: (() -> Void)?

        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
            if let touch = touches.first { down?(touch.location(in: nil)) }
        }

        override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
            state = .failed
        }

        override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
            state = .failed
        }

        /// Every way a touch ends comes here, a scroll that took it too (which fails the other
        /// recognisers with no end or cancel of their own).
        override func reset() {
            super.reset()
            up?()
        }
    }

    func makeUIGestureRecognizer(context: Context) -> Recognizer {
        let recognizer = Recognizer()
        recognizer.cancelsTouchesInView = false
        recognizer.delaysTouchesBegan = false
        recognizer.delaysTouchesEnded = false
        updateUIGestureRecognizer(recognizer, context: context)
        return recognizer
    }

    func updateUIGestureRecognizer(_ recognizer: Recognizer, context: Context) {
        recognizer.down = down
        recognizer.up = up
    }
}
