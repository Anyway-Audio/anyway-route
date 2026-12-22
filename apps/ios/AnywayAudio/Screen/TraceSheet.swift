// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The trace over the matrix: the core's sections, steps and words, and for one of the phone's
/// ears what the listener measures, with the log's export.
struct TraceSheet: View {
    let model: ScreenModel
    let listen: ListenModel
    @ScaledMetric(relativeTo: .body) private var titleSize: CGFloat = 15
    @ScaledMetric(relativeTo: .caption2) private var noteSize: CGFloat = 11
    /// The column of the steps' kinds: as wide as its small capitals need.
    @ScaledMetric(relativeTo: .caption2) private var kindWidth: CGFloat = 56
    /// The log's files, while the share sheet is up for them.
    @State private var exported: Exported?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                head
                if let trace = model.trace {
                    ForEach(Array(trace.sections.enumerated()), id: \.offset) { _, section in
                        sectionView(section)
                    }
                    if !trace.note.isEmpty { quiet(trace.note) }
                    if !trace.tools.isEmpty { toolRow(trace.tools) }
                    if let ear = Self.ear(of: trace),
                       let report = ear == .left ? listen.report?.left : listen.report?.right {
                        measuredView(report)
                    }
                }
            }
            .padding(.horizontal, Style.margin)
            .padding(.top, Style.unit)
            .padding(.bottom, Style.unit * 4)
        }
        .buttonStyle(.plain)
        .sheet(item: $exported) { ShareSheet(items: $0.files).presentationDetents([.medium, .large]) }
        .overlay(alignment: .top) { Rectangle().fill(Color.primary).frame(height: Style.rule) }
    }

    private var head: some View {
        HStack {
            Text("Trace").font(.system(size: titleSize, weight: .bold)).accessibilityAddTraits(.isHeader)
            Spacer()
            Button { model.closeTrace() } label: {
                Text("Close").smallCaps().foregroundStyle(Style.mute)
                    .frame(minWidth: Style.target, minHeight: Style.target, alignment: .trailing)
                    .contentShape(Rectangle())
            }
        }
    }

    // MARK: The path

    @ViewBuilder
    private func sectionView(_ section: TraceSection) -> some View {
        if !section.heading.isEmpty { heading(section.heading) }
        ForEach(Array(section.steps.enumerated()), id: \.offset) { _, step in
            stepView(step)
            if !step.dest {
                Rectangle().fill(Style.lineColor).frame(height: Style.line)
            }
        }
    }

    private func heading(_ words: String) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(words).smallCaps().foregroundStyle(Style.mute)
                .frame(minHeight: Style.cell, alignment: .leading)
                .accessibilityAddTraits(.isHeader)
            Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
        }
        .padding(.top, Style.unit * 2)
    }

    private func stepView(_ step: StepView) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Style.unit) {
            Text(step.kind).smallCaps().foregroundStyle(Style.mute)
                .frame(width: kindWidth, alignment: .leading)
            VStack(alignment: .leading, spacing: 0) {
                said(step.what, problem: false)
                ForEach(Array(step.lines.enumerated()), id: \.offset) { _, line in
                    HStack(alignment: .firstTextBaseline, spacing: Style.unit) {
                        if let mark = line.mark { TraceMark(kind: mark) }
                        said(line.parts, problem: line.problem)
                    }
                    .foregroundStyle(line.problem ? Style.attention : Style.mute)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.vertical, Style.unit / 2)
        .frame(minHeight: Style.cell)
    }

    /// What the core says can be done about the trace: quiet small-capitals text buttons, as
    /// the desktop's trace draws its tools, each 44 pt to hit.
    private func toolRow(_ tools: [Said]) -> some View {
        let buttons = ForEach(Array(tools.enumerated()), id: \.offset) { _, tool in
            toolButton(tool)
        }
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: Style.unit * 2) { buttons }
            VStack(alignment: .leading, spacing: 0) { buttons }
        }
        .padding(.top, Style.unit / 2)
    }

    @ViewBuilder
    private func toolButton(_ tool: Said) -> some View {
        let label = Text(Self.drawn(tool)).smallCaps().foregroundStyle(Style.mute)
            .lineLimit(1)
            .fixedSize()
            .frame(minWidth: Style.target, minHeight: Style.target, alignment: .leading)
            .contentShape(Rectangle())
        if tool.opens != nil {
            Button { model.open(tool) } label: { label }
        } else {
            label
        }
    }

    static func toolWords(_ trace: TraceView) -> [String] {
        trace.tools.map(\.words)
    }

    private func quiet(_ words: String) -> some View {
        Text(words).font(.system(size: noteSize))
            .foregroundStyle(Style.mute)
            .padding(.top, Style.unit)
    }

    /// One run of the core's words, wrapping as one; a part that opens something is a button.
    /// Drawn word by word, but VoiceOver hears the run's phrases and its links.
    private func said(_ parts: [Said], problem: Bool) -> some View {
        let words = Self.words(parts)
        return WordFlow {
            ForEach(Array(words.enumerated()), id: \.offset) { _, word in
                HStack(spacing: 0) {
                    ForEach(Array(word.enumerated()), id: \.offset) { _, piece in
                        pieceView(piece, problem: problem)
                    }
                }
            }
        }
        .accessibilityRepresentation {
            VStack {
                ForEach(Array(Self.spoken(parts).enumerated()), id: \.offset) { _, phrase in
                    if let link = phrase.link {
                        Button(phrase.words) { model.open(link) }
                    } else {
                        Text(phrase.words)
                    }
                }
            }
        }
    }

    /// The run as VoiceOver hears it: each link alone, the plain words between as one phrase.
    static func spoken(_ parts: [Said]) -> [(words: String, link: Said?)] {
        var spoken: [(words: String, link: Said?)] = []
        var plain = ""
        func flush() {
            let words = plain.trimmingCharacters(in: .whitespaces)
            if !words.isEmpty { spoken.append((words, nil)) }
            plain = ""
        }
        for part in parts {
            let words = drawn(part)
            if part.opens == nil {
                plain += words
            } else {
                flush()
                spoken.append((words, part))
            }
        }
        flush()
        return spoken
    }

    /// A part's words; the time of day when it is one.
    private static func drawn(_ part: Said) -> String {
        part.atMs.map { clockTime(ms: $0) } ?? part.words
    }

    @ViewBuilder
    private func pieceView(_ piece: Piece, problem: Bool) -> some View {
        let text = Text(piece.words).pageText(weight: problem ? .bold : .regular)
        if piece.said.opens != nil {
            Button { model.open(piece.said) } label: {
                text
                    .overlay(alignment: .bottom) {
                        // Locked, a value is a link to what it comes from: a hairline under it.
                        if model.mode == .locked {
                            Rectangle().fill(Style.lineColor).frame(height: Style.line).offset(y: 1)
                        }
                    }
                    // Drawn as text, hit 44 pt high.
                    .contentShape(Rectangle().inset(by: -14))
            }
        } else {
            text
        }
    }

    /// Part of a word as drawn, and the core's piece it is from.
    struct Piece {
        let words: String
        let said: Said
    }

    /// The parts cut at their spaces (a link is not cut): a line may break between two words and
    /// nowhere else, so what the core wrote together (a link and its comma) stays together.
    static func words(_ parts: [Said]) -> [[Piece]] {
        var words: [[Piece]] = []
        var word: [Piece] = []
        for part in parts {
            let text = drawn(part)
            // A link stays whole: one underline, one thing to hit.
            let runs = part.opens == nil ? text.split(separator: " ", omittingEmptySubsequences: false) : [text[...]]
            for (i, run) in runs.enumerated() {
                if i > 0, !word.isEmpty {
                    words.append(word)
                    word = []
                }
                if !run.isEmpty { word.append(Piece(words: String(run), said: part)) }
            }
        }
        if !word.isEmpty { words.append(word) }
        return words
    }

    /// The time of day, 24 h.
    static func clockTime(ms: UInt64, timeZone: TimeZone = .current) -> String {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.timeZone = timeZone
        format.dateFormat = "HH:mm:ss"
        return format.string(from: Date(timeIntervalSince1970: Double(ms) / 1000))
    }

    // MARK: Measured

    /// The ear the trace ends at: none when its last step is not Listen.
    static func ear(of trace: TraceView) -> Ear? {
        trace.sections.last?.steps.last?.ear
    }

    static func measured(_ s: ListenStats) -> [(label: String, value: String)] {
        [
            ("State", s.state),
            ("Delay", StatsFormat.ms(s.delayMs)),
            ("Margin", StatsFormat.ms(s.marginMs)),
            ("Received", StatsFormat.count(s.received)),
            ("Lost", StatsFormat.count(s.lost)),
            ("Late", StatsFormat.count(s.late)),
            ("Duplicated", StatsFormat.count(s.duplicated)),
            ("Reordered", StatsFormat.count(s.reordered)),
            ("Jitter", StatsFormat.ms(s.jitterMs)),
            ("Dropouts", StatsFormat.count(s.dropouts)),
            ("Longest", StatsFormat.ms(s.longestDropoutMs)),
            ("Rate", StatsFormat.ppm(s.rateCorrectionPpm)),
            ("Underruns", StatsFormat.count(s.underrunFrames)),
            ("Resyncs", StatsFormat.count(s.resyncs)),
        ]
    }

    static func measuredLabels(report: ListenEarReport) -> [String] {
        measured(report.stats).map(\.label)
    }

    @ViewBuilder
    private func measuredView(_ report: ListenEarReport) -> some View {
        heading("Measured · Listen \(report.ear == .left ? "Left" : "Right")")
        ForEach(Self.measured(report.stats), id: \.label) { row in
            HStack(alignment: .firstTextBaseline, spacing: Style.unit) {
                Text(row.label).foregroundStyle(Style.mute)
                Spacer(minLength: 0)
                Text(row.value).multilineTextAlignment(.trailing)
            }
            .pageText()
            .padding(.vertical, Style.unit / 2)
            .frame(minHeight: Style.cell)
            .accessibilityElement(children: .combine)
            Rectangle().fill(Style.lineColor).frame(height: Style.line)
        }
        if !model.listenNote.isEmpty { quiet(model.listenNote) }
        // The one row the mockup does not show. The files are written at the tap, not at each
        // redraw: an export adds the counts to the log.
        Button {
            let files = listen.exportFiles()
            if !files.isEmpty { exported = Exported(files: files) }
        } label: {
            Text("Export log").smallCaps().foregroundStyle(Style.mute)
                .frame(minWidth: Style.target, minHeight: Style.target, alignment: .leading)
                .contentShape(Rectangle())
        }
    }
}

/// What the sheet is up for. One identity, so that a link to another trace redraws the sheet
/// rather than putting up a new one.
struct TraceShown: Identifiable {
    let id = 0
    let from: TraceFrom
}

private struct Exported: Identifiable {
    let id = UUID()
    let files: [URL]
}

/// The system's share sheet.
private struct ShareSheet: UIViewControllerRepresentable {
    let items: [URL]

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: items, applicationActivities: nil)
    }

    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}

/// A state's square, in the company of its words.
struct TraceMark: View {
    let kind: StatusKind

    var body: some View {
        square.frame(width: 12, height: 12).accessibilityHidden(true)
    }

    @ViewBuilder
    private var square: some View {
        switch kind {
        case .playing, .silent: Rectangle().fill(Color.primary)
        case .noSound, .dropouts: Rectangle().strokeBorder(Style.attention, lineWidth: 2)
        case .unknown: Rectangle().fill(Style.mute)
        case .off: Rectangle().strokeBorder(Style.lineColor, lineWidth: 1)
        }
    }
}

/// Words left to right, a space apart, wrapping.
private struct WordFlow: Layout {
    @ScaledMetric(relativeTo: .body) private var space: CGFloat = 3.6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let frames = frames(width: proposal.width ?? .infinity, subviews: subviews)
        return CGSize(width: frames.map(\.maxX).max() ?? 0, height: frames.map(\.maxY).max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (view, frame) in zip(subviews, frames(width: bounds.width, subviews: subviews)) {
            view.place(at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY),
                       proposal: ProposedViewSize(frame.size))
        }
    }

    func explicitAlignment(
        of guide: VerticalAlignment, in bounds: CGRect, proposal: ProposedViewSize,
        subviews: Subviews, cache: inout ()
    ) -> CGFloat? {
        // The first line's baseline, for the step's kind to sit on.
        guard guide == .firstTextBaseline, let first = subviews.first else { return nil }
        return bounds.minY + first.dimensions(in: .unspecified)[.firstTextBaseline]
    }

    private func frames(width: CGFloat, subviews: Subviews) -> [CGRect] {
        var x: CGFloat = 0, y: CGFloat = 0, height: CGFloat = 0
        return subviews.map { view in
            var size = view.sizeThatFits(.unspecified)
            // A word longer than the line wraps within itself.
            if size.width > width { size = view.sizeThatFits(ProposedViewSize(width: width, height: nil)) }
            if x > 0, x + size.width > width {
                x = 0
                y += height
                height = 0
            }
            let frame = CGRect(origin: CGPoint(x: x, y: y), size: size)
            x += size.width + space
            height = max(height, size.height)
            return frame
        }
    }
}
