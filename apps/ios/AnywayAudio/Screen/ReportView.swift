// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2027 Chase Fiore

import SwiftUI

extension View {
    /// The words of a button in a box, with a target to touch.
    func boxed() -> some View {
        smallCaps()
            .padding(.horizontal, Style.unit * 2)
            .frame(minHeight: Style.cell + Style.unit)
            .border(Color.primary, width: Style.line)
            .frame(minHeight: Style.target)
            .contentShape(Rectangle())
    }
}

/// "Report", as the routing page has it: pick the engines, make the report, read it, and hand it
/// over by the share sheet. The app sends nothing by itself.
struct ReportPage: View {
    let model: ScreenModel
    private var report: ReportModel { model.report }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                HStack {
                    Button { model.reportShown = false } label: {
                        Text("Alerts").smallCaps().frame(minWidth: Style.target, minHeight: Style.target)
                            .contentShape(Rectangle())
                    }
                    Text(verbatim: "REPORT").smallCaps(weight: .bold).textCase(nil)
                        .accessibilityAddTraits(.isHeader)
                    Spacer()
                    Button { model.alertsShown = false } label: {
                        Text("Close").smallCaps().frame(minWidth: Style.target, minHeight: Style.target)
                            .contentShape(Rectangle())
                    }
                }
                Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
                if let doc = report.doc { made(doc) } else { picking }
            }
            .padding(.horizontal, Style.margin)
            .padding(.top, Style.unit)
        }
        .buttonStyle(.plain)
        .onAppear { report.open() }
    }

    private var makeWords: String { report.busy != nil ? "Under way" : "Make report" }
    private var allWords: String { report.chosen.isEmpty ? "All" : "None" }

    @ViewBuilder private var picking: some View {
        if let busy = report.busy, !busy.isEmpty {
            Text(verbatim: busy).pageText().padding(.vertical, Style.unit * 2)
        }
        ForEach(report.engines) { engine in
            Toggle(isOn: Binding(get: { report.chosen.contains(engine.id) },
                                 set: { report.tick(engine.id, $0) })) {
                VStack(alignment: .leading, spacing: Style.unit / 2) {
                    Text(verbatim: engine.name).pageText()
                    Text(verbatim: [engine.host, engine.why].filter { !$0.isEmpty }.joined(separator: " · "))
                        .pageText().foregroundStyle(Style.mute)
                }
            }
            .disabled(report.busy != nil)
            .padding(.vertical, Style.unit)
            Rectangle().fill(Style.lineColor).frame(height: Style.line)
        }
        HStack(spacing: Style.unit * 2) {
            Button { Task { await report.make() } } label: { Text(verbatim: makeWords).boxed() }
                .disabled(report.busy != nil || report.chosen.isEmpty)
            Button { report.tickAll() } label: { Text(verbatim: allWords).boxed() }
                .disabled(report.busy != nil)
        }
        .padding(.top, Style.unit * 2)
        if report.chosen.isEmpty {
            Text("No engine chosen").pageText().foregroundStyle(Style.mute)
        }
        note("Log, versions, computer, network, clock, routes, alerts. Shown here before it is shared. Nothing is sent by this app.")
    }

    @ViewBuilder private func made(_ doc: ReportDoc) -> some View {
        if !doc.failed.isEmpty {
            Text("No report from").smallCaps(weight: .bold).textCase(nil).padding(.top, Style.unit * 2)
            ForEach(Array(doc.failed.enumerated()), id: \.offset) { _, failed in
                VStack(alignment: .leading, spacing: Style.unit / 2) {
                    Text(verbatim: failed.name).pageText()
                    Text(verbatim: failed.why).pageText().foregroundStyle(Style.mute)
                }
                .padding(.vertical, Style.unit)
            }
        }
        VStack(alignment: .leading, spacing: 0) {
            if let url = report.reportFile {
                ShareLink(item: url) { Text("Share report").boxed() }
            }
            if let url = report.listFile {
                ShareLink(item: url) { Text("Share code list").boxed() }
            }
            Button { report.again() } label: { Text("New report").boxed() }
        }
        .padding(.top, Style.unit * 2)
        note("Names, addresses and identities are replaced by codes. Code list: what they stand for, not for sending. Nothing is sent by this app.")
        text(doc.head)
        ForEach(Array(doc.parts.enumerated()), id: \.offset) { _, part in
            DisclosureGroup {
                text(part.text)
            } label: {
                Text(verbatim: part.title).pageText()
            }
            .frame(minHeight: Style.target)
        }
    }

    private func note(_ words: String) -> some View {
        Text(words).pageText().foregroundStyle(Style.mute).padding(.vertical, Style.unit * 2)
    }

    /// A part of the report, a line at a time: one of 256 KiB in one Text would stop the sheet.
    private func text(_ text: String) -> some View {
        LazyVStack(alignment: .leading, spacing: 0) {
            ForEach(Array(text.split(separator: "\n", omittingEmptySubsequences: false).enumerated()), id: \.offset) { _, line in
                Text(verbatim: String(line)).font(.caption.monospaced())
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }
}
