// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The fixed corner: which way the matrix reads.
struct GridCorner: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Color.clear.frame(height: GridGeometry.locationHeader + GridGeometry.deviceHeader)
            word("Receive →", GridGeometry.blockHeader)
            word("Send ↓", GridGeometry.channelHeader)
        }
        .frame(width: GridGeometry.labelWidth, height: GridGeometry.headerHeight, alignment: .topLeading)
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
    let cols: Range<Int>
    /// The part of the grid on screen.
    let port: CGRect
    let lit: Set<Int>
    let toggle: (String) -> Void
    let open: (String) -> Void

    private var geometry: GridGeometry { content.geometry }

    var body: some View {
        ZStack(alignment: .topLeading) {
            // Nothing behind the headers is seen or touched.
            Style.background
                .frame(width: port.width, height: GridGeometry.headerHeight)
                .contentShape(Rectangle())
                .offset(x: port.minX)
            ForEach(shown(content.locationRuns)) { location($0) }
            ForEach(shown(content.deviceRuns)) { device($0) }
            ForEach(shown(content.blockRuns)) { block($0) }
            ForEach(cols, id: \.self) { channel($0) }
            ForEach(cols, id: \.self) { boundary($0) }
            Rectangle().fill(Style.ruleColor)
                .frame(width: port.width, height: Style.rule)
                .offset(x: port.minX, y: GridGeometry.headerHeight - Style.rule)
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
            HStack(spacing: Style.unit / 2) {
                if run.fold != nil { Chevron(folded: run.folded) }
                if !folded { Text(run.name).smallCaps(weight: .bold) }
            }
            .lineLimit(1)
            // "Listen" just fills its two columns: cut at the edge, never to an ellipsis.
            .fixedSize()
            .padding(.leading, 3)
            .padding(.bottom, Style.unit / 2)
            .frame(width: width(run), height: GridGeometry.locationHeader, alignment: .bottomLeading)
            .clipped()
        }
        .offset(x: geometry.x(run.cols.lowerBound))
    }

    @ViewBuilder
    private func device(_ run: HeaderRun) -> some View {
        let spoken = run.place.isEmpty ? run.name : "\(run.place) / \(run.name)"
        let name = OnEnd(length: 112) {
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
            if let key = run.fold {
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
        .padding(.bottom, run.fold == nil ? Style.unit / 2 : 0)
        .frame(width: width(run), height: GridGeometry.deviceHeader, alignment: .bottomLeading)
        .offset(x: geometry.x(run.cols.lowerBound), y: GridGeometry.locationHeader)
    }

    private func block(_ run: HeaderRun) -> some View {
        // Only the fold of a computer's other outputs is a button.
        foldable(run, spoken: run.fold == nil ? run.name : "Other outputs, \(run.name.dropFirst())") {
            OnEnd(length: GridGeometry.blockHeader - Style.unit / 2) {
                Text(verbatim: run.name).smallCaps().foregroundStyle(run.fold == nil ? Style.mute : Color.primary)
            }
        }
        .padding(.bottom, Style.unit / 2)
        .offset(x: geometry.x(run.cols.lowerBound),
                y: GridGeometry.locationHeader + GridGeometry.deviceHeader)
    }

    /// A channel's name on end; a folded location's name in the device row.
    @ViewBuilder
    private func channel(_ col: Int) -> some View {
        if case .location(_, let name, _) = content.columns[col] {
            OnEnd(length: GridGeometry.deviceHeader - Style.unit) {
                Text(name).smallCaps(weight: .bold)
            }
            .padding(.bottom, Style.unit / 2)
            .frame(height: GridGeometry.deviceHeader, alignment: .bottom)
            .offset(x: geometry.x(col), y: GridGeometry.locationHeader)
            .accessibilityHidden(true)
        } else {
            let name = content.columnLabel(col)
            OnEnd(length: GridGeometry.channelHeader - Style.unit) {
                Text(name).font(.system(size: 11, weight: lit.contains(col) ? .bold : .regular).monospacedDigit())
            }
            .padding(.vertical, Style.unit / 2)
            .background(lit.contains(col) ? Style.highlight : .clear)
            .offset(x: geometry.x(col), y: GridGeometry.headerHeight - GridGeometry.channelHeader)
            .accessibilityHidden(name.isEmpty)
        }
    }

    /// The rule at a column's left, from the header row that begins there down.
    @ViewBuilder
    private func boundary(_ col: Int) -> some View {
        let boundary = content.boundaries[col]
        if boundary != .none {
            let top: CGFloat = switch boundary {
            case .location: 0
            case .device: GridGeometry.locationHeader
            default: GridGeometry.locationHeader + GridGeometry.deviceHeader
            }
            Rectangle().fill(Style.ruleColor)
                .frame(width: boundary.width, height: GridGeometry.headerHeight - top)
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
                deviceName.layoutPriority(1)
                note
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
        .lineLimit(1)
        .padding(.leading, indent)
        .padding(.trailing, Style.unit)
        // A location's name and a device's sit low, under their rules.
        .padding(.top, label.kind == .location || label.kind == .device ? Style.unit : 0)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }

    private var deviceName: some View {
        Text("\(Text(verbatim: label.place.isEmpty ? "" : "\(label.place) / ").fontWeight(.regular).foregroundStyle(Style.mute))\(Text(verbatim: label.name))")
            .pageText(weight: .bold)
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
                deviceName
                    .padding(.leading, label.fold == nil ? indent : 0)
                    .frame(maxWidth: label.fold == nil ? nil : .infinity, maxHeight: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .accessibilityHint("Opens the device")
            .layoutPriority(1)
            if label.fold == nil {
                note.padding(.leading, Style.unit / 2)
                Spacer(minLength: 0)
            }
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

/// One line read from the bottom up, in a column 24 pt wide and `length` high.
private struct OnEnd<Line: View>: View {
    let length: CGFloat
    @ViewBuilder let line: Line

    var body: some View {
        line
            .lineLimit(1)
            .frame(width: length, height: GridGeometry.cell, alignment: .leading)
            .rotationEffect(.degrees(-90))
            .frame(width: GridGeometry.cell, height: length)
    }
}
