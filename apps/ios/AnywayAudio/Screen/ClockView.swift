// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The clock page: whether everyone is in step, who leads, who follows, who does not say. Every
/// word on it is the core's.
struct ClockView: View {
    let model: ScreenModel

    var body: some View {
        ScrollView {
            if let page = model.clockPage {
                content(page)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.bottom, Style.unit * 2)
            }
        }
    }

    private func content(_ page: ClockPage) -> some View {
        let red = !page.ok && !(page.clocks.isEmpty && page.alone.isEmpty)
        return VStack(alignment: .leading, spacing: 0) {
            Text(verbatim: page.title).font(.title2.bold())
                .foregroundStyle(red ? Style.attention : Color.primary)
                .accessibilityAddTraits(.isHeader)
            ForEach(Array(page.lines.enumerated()), id: \.offset) { _, line in
                Text(verbatim: line).pageText().foregroundStyle(Style.mute).padding(.top, Style.unit / 2)
            }
            ForEach(Array(page.clocks.enumerated()), id: \.offset) { _, clock in
                leading(clock, page.headings)
            }
            group(page.headings.alone, page.alone)
            group(page.headings.idle, page.idle)
            group(page.headings.silent, page.silent)
            if !page.note.isEmpty {
                Text(verbatim: page.note).pageText().foregroundStyle(Style.mute).padding(.top, Style.unit * 3)
            }
        }
    }

    @ViewBuilder
    private func leading(_ clock: ClockPage.Leading, _ headings: ClockPage.Headings) -> some View {
        heading(headings.leads, "")
        let leader = HStack(alignment: .firstTextBaseline) {
            VStack(alignment: .leading, spacing: 0) {
                Text(verbatim: clock.name).pageText(weight: .bold)
                Text(verbatim: clock.said.joined(separator: " ")).pageText().foregroundStyle(Style.mute)
            }
            Spacer(minLength: Style.unit)
            Text(verbatim: clock.domain).pageText().foregroundStyle(Style.mute)
        }
        .padding(.vertical, Style.unit)
        opening(clock.id) { leader }
        if !clock.follow.isEmpty {
            heading(headings.follow, headings.off)
            ForEach(clock.follow) { row($0) }
        }
    }

    @ViewBuilder
    private func group(_ name: String, _ rows: [ClockPage.Row]) -> some View {
        if !rows.isEmpty {
            heading(name, "")
            ForEach(rows) { row($0) }
        }
    }

    /// Small spaced capitals and a thick rule under them.
    private func heading(_ name: String, _ end: String) -> some View {
        VStack(spacing: Style.unit / 2) {
            HStack {
                Text(verbatim: name).smallCaps()
                Spacer()
                Text(verbatim: end).smallCaps()
            }
            .foregroundStyle(Style.mute)
            Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
        }
        .padding(.top, Style.unit * 3)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    private func row(_ row: ClockPage.Row) -> some View {
        VStack(spacing: 0) {
            opening(row.id) {
                HStack(spacing: Style.unit) {
                    VStack(alignment: .leading, spacing: 0) {
                        Text(verbatim: row.name).pageText(weight: .bold)
                        if !row.state.isEmpty {
                            Text(verbatim: row.state).pageText()
                                .foregroundStyle(row.problem ? Style.attention : Style.mute)
                        }
                    }
                    Spacer(minLength: Style.unit)
                    Text(verbatim: row.off).pageText().monospacedDigit()
                }
                .padding(.vertical, Style.unit)
            }
            Rectangle().fill(Style.lineColor).frame(height: Style.line)
        }
    }

    /// A tap opens the device's page, where there is a device.
    @ViewBuilder
    private func opening(_ id: String?, @ViewBuilder _ label: () -> some View) -> some View {
        if let id {
            Button { model.openDevice(id) } label: { label().contentShape(Rectangle()) }
                .buttonStyle(.plain)
                .accessibilityHint("Opens the device")
        } else {
            label().accessibilityElement(children: .combine)
        }
    }
}
