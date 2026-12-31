// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The Listen page: each channel or pair under the device that sends it, one press to hear it,
/// and at the bottom what plays.
struct ListenView: View {
    let model: ScreenModel

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(model.listenPage.devices) { device in
                    heading(device.name, weight: .bold)
                        .padding(.top, Style.unit * 2)
                    Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
                    ForEach(Array(device.groups.enumerated()), id: \.offset) { _, group in
                        if !group.name.isEmpty {
                            heading(group.name, weight: .regular)
                                .foregroundStyle(Style.mute)
                                .padding(.top, Style.unit)
                        }
                        ForEach(group.rows) { row in
                            ListenRowView(model: model, row: row, device: device.name)
                            Rectangle().fill(Style.lineColor).frame(height: Style.line)
                        }
                    }
                }
            }
            .padding(.horizontal, Style.margin)
        }
        .padding(.horizontal, -Style.margin)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if let bar = model.listenBar {
                ListenBarView(model: model, bar: bar).padding(.horizontal, -Style.margin)
            }
        }
    }

    private func heading(_ name: String, weight: Font.Weight) -> some View {
        Text(verbatim: isolated(name))
            .pageText(weight: weight)
            .padding(.bottom, Style.unit / 2)
            .accessibilityAddTraits(.isHeader)
    }
}

/// A name is data: it may read right to left, and must not turn what stands around it.
private func isolated(_ name: String) -> String { "\u{2068}\(name)\u{2069}" }

private struct ListenRowView: View {
    let model: ScreenModel
    let row: ListenRow
    let device: String
    @ScaledMetric(relativeTo: .body) private var numbers: CGFloat = 32

    var body: some View {
        let pressed = model.listenPressed(row)
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Style.unit) {
                number
                name(pressed).lineLimit(1).fixedSize()
                Spacer(minLength: Style.unit)
                level
                button(pressed)
            }
            // At large text the name has its own line.
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: Style.unit) {
                    number
                    name(pressed)
                }
                .padding(.top, Style.unit)
                HStack(spacing: Style.unit) {
                    level
                    Spacer(minLength: 0)
                    button(pressed)
                }
            }
        }
        .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
    }

    private var number: some View {
        Text(verbatim: row.channels).pageText().foregroundStyle(Style.mute)
            .frame(minWidth: numbers, alignment: .leading)
    }

    private func name(_ pressed: Bool) -> some View {
        Text(verbatim: isolated(row.name)).pageText(weight: pressed ? .bold : .regular)
    }

    private var level: some View {
        ListenLevelView(cells: row.levels.map(model.levels.cell), words: model.levelWords)
    }

    private func button(_ pressed: Bool) -> some View {
        ListenButton(pressed: pressed,
                     spoken: "\(pressed ? "Stop" : "Listen") \(isolated(device)) \(isolated(row.name)) \(row.channels)") {
            if pressed { model.stopListening() } else { model.play(row) }
        }
    }
}

/// LISTEN in a frame, or STOP filled.
private struct ListenButton: View {
    let pressed: Bool
    /// What VoiceOver says: not the word in capitals.
    var spoken = "Stop"
    let action: () -> Void
    @ScaledMetric(relativeTo: .caption2) private var width: CGFloat = 68

    var body: some View {
        Button(action: action) {
            // In capitals as written: a text-case style would reach what VoiceOver says.
            Text(verbatim: pressed ? "STOP" : "LISTEN")
                .textCase(nil)
                .smallCaps(weight: pressed ? .bold : .regular)
                .foregroundStyle(pressed ? Style.background : Color.primary)
                .fixedSize()
                .frame(minWidth: width)
                .padding(.vertical, Style.unit * 0.75)
                .background(pressed ? Color.primary : Color.clear)
                .overlay(Rectangle().strokeBorder(Color.primary, lineWidth: Style.line))
                .frame(minHeight: Style.target)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(verbatim: spoken))
    }
}

/// The level of a row: of a pair, the higher of its two. Nothing where nothing is measured; the
/// place is kept.
private struct ListenLevelView: View {
    let cells: [LevelCell]
    let words: (String) -> String

    var body: some View {
        let cell = cells.max { Self.height($0.mark) < Self.height($1.mark) }
        if let cell {
            LevelMarkView(cell: cell, length: 60, words: words)
                .opacity(cell.mark.state == .notMeasured ? 0 : 1)
                .accessibilityHidden(cell.mark.state == .notMeasured)
        }
    }

    private static func height(_ mark: LevelMark) -> Int {
        switch mark.state {
        case .notMeasured: 0
        case .silent: 1
        case .signal: 2 + Int(mark.bar)
        case .clip: 100
        }
    }
}

struct ListenBarView: View {
    static func title(_ idiom: UIUserInterfaceIdiom) -> String {
        idiom == .pad ? "Listening on this iPad" : "Listening on this phone"
    }

    let model: ScreenModel
    let bar: ListenBar

    var body: some View {
        VStack(spacing: 0) {
            Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
            HStack(spacing: Style.unit) {
                VStack(alignment: .leading, spacing: 2) {
                    if bar.stop {
                        Text(verbatim: Self.title(UIDevice.current.userInterfaceIdiom)).pageText().foregroundStyle(Style.mute)
                    }
                    ForEach(Array(bar.lines.enumerated()), id: \.offset) { _, line in
                        Text(verbatim: isolated(line)).pageText(weight: .bold)
                    }
                    if let second = bar.second {
                        Text(verbatim: second).pageText()
                            .foregroundStyle(bar.stop ? Style.mute : Style.attention)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("listen-bar")
                if bar.stop {
                    ListenButton(pressed: true) { model.stopListening() }
                }
            }
            .padding(.horizontal, Style.margin)
            .padding(.vertical, Style.unit)
        }
        .background(Style.highlight)
        .background(Style.background)
    }
}
