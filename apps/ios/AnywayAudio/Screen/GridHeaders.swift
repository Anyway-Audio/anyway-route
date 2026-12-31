// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The fixed corner: which way the matrix reads.
struct GridCorner: View {
    let head: GridGeometry.Head

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Color.clear.frame(height: head.location + head.device)
            word("Receive →", head.block).opacity(head.block < GridGeometry.Head.low.block ? 0 : 1).clipped()
            word("Send ↓", head.channel)
        }
        .frame(width: GridGeometry.labelWidth, height: head.height, alignment: .topLeading)
        .background(Style.background)
        .overlay(alignment: .bottom) { Rectangle().fill(Style.ruleColor).frame(height: Style.rule) }
        .contentShape(Rectangle())
    }

    private func word(_ text: String, _ height: CGFloat) -> some View {
        Text(text)
            .smallCaps()
            .foregroundStyle(Style.mute)
            .lineLimit(1)
            .padding(.bottom, Style.unit / 2)
            .frame(height: height, alignment: .bottom)
    }
}

/// The column headers over the columns `cols`, placed in the grid's coordinates across and from
/// its own top down.
struct GridHeaders: View {
    let content: GridContent
    /// The head as it is drawn now: shorter once scrolled down.
    let head: GridGeometry.Head
    let cols: Range<Int>
    /// The part of the grid on screen.
    let port: CGRect
    let lit: Set<Int>
    let levels: Levels
    let toggle: (String) -> Void
    let open: (String) -> Void

    private var geometry: GridGeometry { content.geometry }
    /// The location's and the block's rows are on their way out.
    private var small: Bool { head.block < GridGeometry.Head.low.block }

    var body: some View {
        ZStack(alignment: .topLeading) {
            // Nothing behind the headers is seen or touched.
            Style.background
                .frame(width: port.width, height: head.height)
                .contentShape(Rectangle())
                .offset(x: port.minX)
            ForEach(shown(content.locationRuns)) { location($0).opacity(small ? 0 : 1) }
            ForEach(shown(content.deviceRuns)) { device($0) }
            ForEach(shown(content.blockRuns)) { block($0).opacity(small ? 0 : 1).accessibilityHidden(small) }
            ForEach(cols, id: \.self) { channel($0) }
            ForEach(cols, id: \.self) { boundary($0) }
            Rectangle().fill(Style.ruleColor)
                .frame(width: port.width, height: Style.rule)
                .offset(x: port.minX, y: head.height - Style.rule)
        }
    }

    private func shown(_ runs: [HeaderRun]) -> [HeaderRun] {
        runs.filter { $0.cols.overlaps(cols) }
    }

    private func width(_ run: HeaderRun) -> CGFloat {
        CGFloat(run.cols.count) * GridGeometry.cell
    }

    /// A header that folds what it names, when it can.
    @ViewBuilder
    private func foldable(_ run: HeaderRun, spoken: String, @ViewBuilder _ label: () -> some View) -> some View {
        if let key = run.fold {
            Button { toggle(key) } label: { label().contentShape(Rectangle()) }
                .buttonStyle(.plain)
                .accessibilityLabel(spoken)
                .accessibilityValue(run.folded ? "Folded" : "Open")
        } else {
            label().accessibilityElement(children: .ignore).accessibilityLabel(spoken)
        }
    }

    private func location(_ run: HeaderRun) -> some View {
        // A folded location's name stands on end in the device row; its chevron stays here.
        let folded = run.folded && run.fold != nil
        return foldable(run, spoken: run.name) {
            HStack(alignment: .firstTextBaseline, spacing: Style.unit / 2) {
                if run.fold != nil { Chevron(folded: run.folded) }
                // Over one column there is no room for a word: its place is in the row's label and in
                // what is read out.
                if !folded, run.cols.count > 1 {
                    Text(run.name).smallCaps(weight: .bold)
                        // Two lines, and a little smaller before a word is cut ("Listen" just fills
                        // its two columns); one word is never broken in two ("STAGE"), it is made
                        // smaller.
                        .lineLimit(head == .low || !run.name.contains(" ") ? 1 : 2)
                        .minimumScaleFactor(run.name.contains(" ") ? 0.7 : 0.6)
                        .multilineTextAlignment(.leading)
                }
            }
            // Clear of the rules on both sides ("LISTEN" over two columns touched them); turned, the
            // one line needs the room ("STAGE").
            .padding(.leading, 3)
            .padding(.trailing, head == .low ? 0 : 3)
            .padding(.bottom, Style.unit / 2)
            .frame(width: width(run), height: head.location, alignment: .bottomLeading)
            .clipped()
        }
        .offset(x: geometry.x(run.cols.lowerBound))
    }

    @ViewBuilder
    private func device(_ run: HeaderRun) -> some View {
        let spoken = run.place.isEmpty ? run.name : "\(run.place) / \(run.name)"
        // Small, the whole row is the name's: the chevron is back at the top.
        let folds = run.fold != nil && !small
        let name = OnEnd(length: head.device - (folds ? Style.cell : Style.unit / 2),
                         lines: run.cols.count > 1 ? 2 : 1) {
            // Verbatim: a name from the network is text, never Markdown.
            Text("\(Text(verbatim: run.place.isEmpty ? "" : "\(run.place) / ").fontWeight(.regular).foregroundStyle(Style.mute))\(Text(verbatim: run.name))")
                .pageText(weight: .bold)
        }
        // The name opens the device's page; the chevron in its own slot under it folds.
        VStack(alignment: .leading, spacing: 0) {
            if let page = run.page {
                Button { open(page) } label: { name.contentShape(Rectangle()) }
                    .buttonStyle(.plain)
                    .accessibilityLabel(spoken)
                    .accessibilityHint("Opens the device")
            } else {
                name.accessibilityLabel(spoken)
            }
            if folds, let key = run.fold {
                Button { toggle(key) } label: {
                    Chevron(folded: run.folded)
                        .frame(width: GridGeometry.cell)
                        .frame(width: width(run), height: Style.cell, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text(verbatim: "Fold \(spoken)"))
                .accessibilityValue(run.folded ? "Folded" : "Open")
            }
        }
        .padding(.bottom, folds ? 0 : Style.unit / 2)
        .frame(width: width(run), height: head.device, alignment: .bottomLeading)
        .offset(x: geometry.x(run.cols.lowerBound), y: head.location)
    }

    private func block(_ run: HeaderRun) -> some View {
        // Only the fold of a computer's other outputs is a button.
        foldable(run, spoken: run.fold == nil ? run.name : "Other outputs, \(run.name)") {
            OnEnd(length: head.block - Style.unit / 2, lines: run.cols.count > 1 ? 2 : 1) {
                Text(verbatim: run.name).smallCaps().foregroundStyle(run.fold == nil ? Style.mute : Color.primary)
            }
        }
        .padding(.bottom, Style.unit / 2)
        .offset(x: geometry.x(run.cols.lowerBound),
                y: head.location + head.device)
    }

    /// A channel's name on end; a folded location's name in the device row.
    @ViewBuilder
    private func channel(_ col: Int) -> some View {
        if case .location(_, let name, _) = content.columns[col] {
            OnEnd(length: head.device - Style.unit) {
                Text(name).smallCaps(weight: .bold)
            }
            .padding(.bottom, Style.unit / 2)
            .frame(height: head.device, alignment: .bottom)
            .offset(x: geometry.x(col), y: head.location)
            .accessibilityHidden(true)
        } else {
            let full = content.columnLabel(col)
            let name = small && content.phoneColumns.contains(col) ? String(full.prefix(1)) : full
            // The level over the name; in a low head there is less room for both.
            let mark: CGFloat = head.channel < GridGeometry.Head.upright.channel ? 14 : 22
            let key: String? = if case .channel(let key, _, _) = content.columns[col] { key } else { nil }
            VStack(spacing: 2) {
                if let key {
                    LevelMarkView(cell: levels.board.cell(key), length: mark, upright: true, words: levels.words)
                }
                OnEnd(length: head.channel - Style.unit - (key == nil ? 0 : mark + 2)) {
                    Text(name).font(.system(size: 11, weight: lit.contains(col) ? .bold : .regular).monospacedDigit())
                }
            }
            .frame(width: GridGeometry.cell, height: head.channel - Style.unit, alignment: .bottom)
            .padding(.vertical, Style.unit / 2)
            .background(lit.contains(col) ? Style.highlight : .clear)
            .offset(x: geometry.x(col), y: head.height - head.channel)
            .accessibilityElement(children: .combine)
            .accessibilityHidden(full.isEmpty)
        }
    }

    /// The rule at a column's left, from the header row that begins there down.
    @ViewBuilder
    private func boundary(_ col: Int) -> some View {
        let boundary = content.boundaries[col]
        if boundary != .none {
            let top: CGFloat = switch boundary {
            case .location: 0
            case .device: head.location
            default: head.location + head.device
            }
            Rectangle().fill(Style.ruleColor)
                .frame(width: boundary.width, height: head.height - top)
                .offset(x: geometry.x(col), y: top)
                .allowsHitTesting(false)
        }
    }
}

/// One row's label, at the left.
struct GridRowLabel: View {
    let label: RowLabel
    let lit: Bool
    /// The first row's rule is the headers'.
    let first: Bool
    /// A channel row's level, at its right end.
    var level: LevelMarkView?
    let toggle: (String) -> Void
    let open: (String) -> Void

    var body: some View {
        Group {
            if let page = label.page {
                device(opening: page)
            } else if let key = label.fold {
                Button { toggle(key) } label: { words }
                    .buttonStyle(.plain)
                    .accessibilityValue(label.folded ? "Folded" : "Open")
            } else {
                words.accessibilityElement(children: .combine)
            }
        }
        .background(Style.background)
        .overlay(alignment: .top) {
            if label.kind == .location && !first { Rectangle().fill(Style.ruleColor).frame(height: Style.rule) }
        }
        .overlay(alignment: .bottom) {
            if label.kind == .location { Rectangle().fill(Style.lineColor).frame(height: Style.line) }
        }
    }

    private var indent: CGFloat {
        switch label.kind {
        case .location: 0
        case .device: Style.unit
        case .group: Style.unit * 2
        case .channel: Style.unit * 3
        }
    }

    private var words: some View {
        HStack(spacing: Style.unit / 2) {
            if label.fold != nil { Chevron(folded: label.folded) }
            switch label.kind {
            case .location:
                Text(label.name).smallCaps(weight: .bold)
            case .device:
                VStack(alignment: .leading, spacing: 0) {
                    deviceName
                    note
                }
            case .group:
                Text(label.name).pageText()
            case .channel:
                HStack(spacing: 0) {
                    Text(label.number).pageText(weight: lit ? .bold : .regular)
                        .foregroundStyle(Style.mute)
                        .frame(minWidth: Style.unit * 2, alignment: .leading)
                    Text(label.name).pageText(weight: lit ? .bold : .regular)
                }
            }
        }
        // A little smaller before it is cut, and then in its middle: names differ at their end.
        .lineLimit(1)
        .minimumScaleFactor(0.8)
        .truncationMode(.middle)
        .padding(.leading, indent)
        .padding(.trailing, level == nil ? Style.unit : LevelMarkView.row + 1.5 * Style.unit)
        // A location's name and a device's sit low, under their rules.
        .padding(.top, label.kind == .location || label.kind == .device ? Style.unit : 0)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        .overlay(alignment: .trailing) { level.padding(.trailing, Style.unit / 2) }
        .contentShape(Rectangle())
    }

    private var deviceName: some View {
        Text("\(Text(verbatim: label.place.isEmpty ? "" : "\(label.place) / ").fontWeight(.regular).foregroundStyle(Style.mute))\(Text(verbatim: label.name))")
            .pageText(weight: .bold)
            // Its end is what tells two of one kind apart.
            .minimumScaleFactor(0.8)
            .truncationMode(.middle)
    }

    @ViewBuilder
    private var note: some View {
        if !label.note.isEmpty { Text(label.note).pageText().foregroundStyle(Style.mute) }
    }

    /// A device whose name opens its page. One that folds: the chevron's target ends where the
    /// name begins, and the name's button takes the rest of the row.
    private func device(opening page: String) -> some View {
        HStack(spacing: 0) {
            if let key = label.fold {
                Button { toggle(key) } label: {
                    Chevron(folded: label.folded)
                        .padding(.leading, indent)
                        .frame(width: Style.cell, alignment: .leading)
                        .frame(maxHeight: .infinity)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(Text(verbatim: "Fold \(label.name)"))
                .accessibilityValue(label.folded ? "Folded" : "Open")
            }
            Button { open(page) } label: {
                VStack(alignment: .leading, spacing: 0) {
                    deviceName
                    note
                }
                    .padding(.leading, label.fold == nil ? indent : 0)
                    .frame(maxWidth: label.fold == nil ? nil : .infinity, maxHeight: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .accessibilityHint("Opens the device")
            .layoutPriority(1)
            if label.fold == nil { Spacer(minLength: 0) }
        }
        .buttonStyle(.plain)
        .lineLimit(1)
        .padding(.trailing, Style.unit)
        .padding(.top, Style.unit)
    }
}

/// ▾ open, ▸ folded.
private struct Chevron: View {
    let folded: Bool

    var body: some View {
        Text(folded ? "▸" : "▾")
            .font(.system(size: 13))
            .foregroundStyle(Style.mute)
            .frame(minWidth: Style.unit)
            .accessibilityHidden(true)
    }
}

/// One line, or two where two columns leave the room, read from the bottom up: `length` high, a
/// column's 24 pt wide a line. Cut only past that, and a little smaller before.
private struct OnEnd<Line: View>: View {
    let length: CGFloat
    var lines = 1
    @ViewBuilder let line: Line

    var body: some View {
        let width = GridGeometry.cell * CGFloat(lines)
        line
            .lineLimit(lines)
            .multilineTextAlignment(.leading)
            .minimumScaleFactor(0.8)
            // The first line stands in the first column, whether there is a second or not.
            .padding(.top, lines > 1 ? 4 : 0)
            .frame(width: length, height: width, alignment: lines > 1 ? .topLeading : .leading)
            .rotationEffect(.degrees(-90))
            .frame(width: width, height: length)
    }
}
