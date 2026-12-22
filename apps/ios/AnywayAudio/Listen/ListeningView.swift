// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// What Listen L and Listen R play, and what the listener measures for each.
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
                        if let name = oneStreamName(c.patch) {
                            LabeledContent("Stream", value: name)
                        }
                        LabeledContent("Channels", value: earsText(c.patch))
                        if c.starting {
                            Text("starting… (asking the engine)").foregroundStyle(Style.quiet)
                        }
                        if let left = c.patch.left {
                            Picker("Right", selection: Binding(
                                get: { rightPick(c.patch, left) },
                                set: { model.setRight($0) }
                            )) {
                                Text("same as left").tag(UInt16?.none)
                                ForEach(1...max(1, Int(model.stream(left.stream)?.channels ?? 1)), id: \.self) { ch in
                                    if UInt16(ch) != left.channel {
                                        Text("ch \(ch)").tag(UInt16?.some(UInt16(ch)))
                                    }
                                }
                            }
                        }
                        Button("Stop", role: .destructive) { model.stop(reason: nil) }
                    }
                    if let r = model.report {
                        if let timing = timingText(r.timing) {
                            Text(timing).foregroundStyle(Style.quiet)
                        }
                        if r.timing == .oneStream, let s = (r.left ?? r.right)?.stats {
                            measured(s, "Measured")
                        } else {
                            if let l = r.left { measured(l.stats, "Listen L") }
                            if let rr = r.right { measured(rr.stats, "Listen R") }
                        }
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

    /// The stream's name when both ears (or the one patched) play one stream; nil for two.
    private func oneStreamName(_ p: ListenPatch) -> String? {
        let streams = Set([p.left, p.right].compactMap { $0?.stream })
        guard streams.count == 1, let id = streams.first else { return nil }
        return model.stream(id)?.displayName ?? id
    }

    /// "L: Stage out 1 · R: Stage out 2", "silent" for an empty ear.
    private func earsText(_ p: ListenPatch) -> String {
        "L: \(sourceText(p.left)) · R: \(sourceText(p.right))"
    }

    private func sourceText(_ s: ListenSource?) -> String {
        guard let s else { return "silent" }
        return "\(model.stream(s.stream)?.displayName ?? s.stream) \(s.channel)"
    }

    /// What the Right picker shows: nil (same as left) when R plays L's source, else R's channel
    /// of L's stream (nil too when R plays another stream or nothing, which this picker cannot
    /// set).
    private func rightPick(_ p: ListenPatch, _ left: ListenSource) -> UInt16? {
        guard let right = p.right, right != left, right.stream == left.stream else { return nil }
        return right.channel
    }

    private func timingText(_ t: ListenTiming) -> String? {
        switch t {
        case .sharedClock: "in step by timestamp"
        case .byArrival(let why): "by arrival: \(why)"
        case .oneStream, .oneEar, .silent: nil
        }
    }

    @ViewBuilder
    private func measured(_ s: ListenStats, _ title: String) -> some View {
        if let notice = StatsFormat.notice(s) {
            Text(notice).foregroundStyle(Style.attention)
        }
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
        } header: { Text(title).sectionTitle() }
    }

    private func row(_ name: String, _ value: String, alert: Bool = false) -> some View {
        LabeledContent(name) {
            Text(value).monospacedDigit().foregroundStyle(alert ? Style.attention : .primary)
        }
    }
}
