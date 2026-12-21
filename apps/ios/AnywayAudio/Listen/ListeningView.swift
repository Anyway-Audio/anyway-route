// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The stream being listened to, its channels, and what the listener measures.
struct ListeningView: View {
    let model: ListenModel

    var body: some View {
        NavigationStack {
            List {
                if let problem = model.lastProblem {
                    Text(problem).foregroundStyle(Style.attention)
                }
                if let c = model.current {
                    Section {
                        LabeledContent("Stream", value: c.stream.displayName)
                        LabeledContent("Channels", value: channelsText(c.selection))
                        if c.starting {
                            Text("starting… (asking the engine)").foregroundStyle(Style.quiet)
                        }
                        Picker("Right", selection: Binding(
                            get: { c.selection.isDualMono ? UInt16?.none : c.selection.channels[1] },
                            set: { v in if let v { model.addChannel(v) } else { model.removeSecond() } }
                        )) {
                            Text("same as left").tag(UInt16?.none)
                            ForEach(1...max(1, Int(c.stream.channels)), id: \.self) { ch in
                                if UInt16(ch) != c.selection.channels[0] {
                                    Text("ch \(ch)").tag(UInt16?.some(UInt16(ch)))
                                }
                            }
                        }
                        Button("Stop", role: .destructive) { model.stop(reason: nil) }
                    }
                    if let notice = model.stats.flatMap(StatsFormat.notice) {
                        Text(notice).foregroundStyle(Style.attention)
                    }
                    if let s = model.stats {
                        Section {
                            row("State", s.state)
                            row("Delay", StatsFormat.ms(s.delayMs))
                            row("Margin", StatsFormat.ms(s.marginMs))
                            row("Received", StatsFormat.count(s.received))
                            row("Lost", StatsFormat.count(s.lost), alert: s.lost > 0)
                            row("Late", StatsFormat.count(s.late), alert: s.late > 0)
                            row("Duplicated", StatsFormat.count(s.duplicated))
                            row("Reordered", StatsFormat.count(s.reordered))
                            row("Jitter", StatsFormat.ms(s.jitterMs))
                            row("Dropouts", StatsFormat.count(s.dropouts), alert: s.dropouts > 0)
                            row("Longest", StatsFormat.ms(s.longestDropoutMs))
                            row("Rate", StatsFormat.ppm(s.rateCorrectionPpm))
                            row("Underruns", StatsFormat.count(s.underrunFrames), alert: s.underrunFrames > 0)
                            row("Resyncs", StatsFormat.count(s.resyncs))
                        } header: { Text("Measured").sectionTitle() }
                        Section {
                            ShareLink("Export log", items: model.exportFiles())
                        }
                    }
                } else if model.lastProblem == nil {
                    Text("Nothing playing. Pick a stream in Streams.").foregroundStyle(Style.quiet)
                }
            }
            .listStyle(.plain)
            .navigationTitle("Listening")
        }
    }

    private func channelsText(_ s: ListenSelection) -> String {
        s.isDualMono ? "ch \(s.channels[0]) (dual mono)" : "ch \(s.channels[0]) · ch \(s.channels[1])"
    }

    private func row(_ name: String, _ value: String, alert: Bool = false) -> some View {
        LabeledContent(name) {
            Text(value).monospacedDigit().foregroundStyle(alert ? Style.attention : .primary)
        }
    }
}
