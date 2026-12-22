// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The signal tree: the core's tree as a list, two lines a send or receive, with "Problems
/// only" and "From here" over it. Which rows there are, and what is red, is the core's.
struct TreeView: View {
    @Bindable var model: ScreenModel
    @ScaledMetric(relativeTo: .caption2) private var leafSize: CGFloat = 11

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            tools
            if let tree = model.tree {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        if model.treeOptions.fromHere != nil, tree.here != nil {
                            fromHere(tree)
                        } else {
                            whole(tree)
                        }
                    }
                    .padding(.bottom, Style.unit * 4)
                }
            }
            Spacer(minLength: 0)
        }
        .buttonStyle(.plain)
    }

    // MARK: Tools

    private var tools: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Style.unit * 2) { toolButtons }
            VStack(alignment: .leading, spacing: 0) { toolButtons }
        }
    }

    @ViewBuilder
    private var toolButtons: some View {
        let only = model.treeOptions.problemsOnly
        Button { model.treeOptions.problemsOnly.toggle() } label: { tool("Problems only", on: only) }
            .accessibilityAddTraits(only ? [.isToggle, .isSelected] : .isToggle)
        let here = model.treeOptions.fromHere
        Menu {
            Button { model.treeOptions.fromHere = nil } label: { choice("Everything", chosen: here == nil) }
            ForEach(model.hereDevices, id: \.key) { device in
                Button { model.treeOptions.fromHere = device.key } label: {
                    choice(CoreRules.displayName(device.name), chosen: here == device.key)
                }
            }
        } label: {
            tool("From here", on: here != nil)
        }
        .accessibilityAddTraits(here != nil ? .isSelected : [])
    }

    private func tool(_ word: String, on: Bool) -> some View {
        Text(word)
            .smallCaps(weight: on ? .bold : .regular)
            .foregroundStyle(on ? Color.primary : Style.mute)
            .lineLimit(1)
            .fixedSize()
            .frame(minWidth: Style.target, minHeight: Style.target)
            .contentShape(Rectangle())
    }

    @ViewBuilder
    private func choice(_ name: String, chosen: Bool) -> some View {
        if chosen {
            Label(name, systemImage: "checkmark")
        } else {
            Text(name)
        }
    }

    // MARK: The whole tree

    @ViewBuilder
    private func whole(_ tree: Tree) -> some View {
        // Nothing to list (problems only, and none).
        if tree.locations.isEmpty {
            Text("—").pageText().foregroundStyle(Style.mute).padding(.vertical, Style.unit)
        }
        ForEach(tree.locations, id: \.key) { location in
            // Not grouped by location: the core's one location has no name.
            if !location.name.isEmpty { locationRow(location) }
            ForEach(location.roots, id: \.key) { root in
                // A receiver is under several sends: its id is its own only inside its send's
                // stack, not across the lazy one (which drew such rows blank).
                VStack(alignment: .leading, spacing: 0) {
                    rootRow(root)
                    ForEach(root.branches, id: \.device) { branch in
                        branchRow(branch)
                        if !branch.leaves.isEmpty { leafRow(branch.leaves) }
                        hairline
                    }
                }
            }
        }
    }

    private func locationRow(_ location: TreeLocation) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            rule
            Button { model.toggleFold("t:\(location.key)") } label: {
                HStack(spacing: Style.unit / 2) {
                    Text(location.folded ? "▸" : "▾")
                    Text(location.name)
                }
                .smallCaps(weight: .bold)
                .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
                .contentShape(Rectangle())
            }
            .accessibilityLabel(location.name)
            .accessibilityValue(location.folded ? "Folded" : "Open")
            .accessibilityAddTraits(.isHeader)
        }
    }

    /// A send. One with no receives listed shows ▸, and no state; folded, the ▸ opens it.
    @ViewBuilder
    private func rootRow(_ root: Root) -> some View {
        let listed = !root.branches.isEmpty
        let name = TreeText.name(root)
        // A problem among what is not listed still shows.
        let hidden = !listed && root.problem
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            if root.folded {
                Button { model.toggleFold("t:\(root.key)") } label: {
                    chevron(problem: hidden)
                        .frame(minWidth: Style.target, minHeight: Style.target, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(name.text)
                .accessibilityValue("Folded")
            }
            row(spoken: listed ? [name.text, TreeText.state(root.step).text] : [name.text]) {
                model.openRoot(root)
            } content: {
                HStack(alignment: .firstTextBaseline, spacing: Style.unit / 2) {
                    if !listed, !root.folded { chevron(problem: hidden).accessibilityHidden(true) }
                    name.drawn(alarm: hidden).pageText()
                }
                if listed { stateLine(root.step) }
            }
        }
        hairline
    }

    private func chevron(problem: Bool) -> some View {
        Text("▸").pageText().foregroundStyle(problem ? Style.attention : Style.mute)
    }

    private func branchRow(_ branch: Branch) -> some View {
        let name = TreeText.name(branch)
        return row(spoken: [name.text, TreeText.state(branch.step).text]) {
            model.openBranch(branch)
        } content: {
            name.drawn().pageText()
            stateLine(branch.step)
        }
        .padding(.leading, Style.unit * 2)
    }

    private func leafRow(_ leaves: [Leaf]) -> some View {
        let text = TreeText.leaves(leaves)
        let kind = TreeText.kind(leaves)
        return HStack(alignment: .firstTextBaseline, spacing: Style.unit) {
            if let kind { Text(kind).smallCaps() }
            text.drawn().font(.system(size: leafSize).monospacedDigit())
        }
        .foregroundStyle(Style.mute)
        .padding(.leading, Style.unit * 4)
        .padding(.bottom, Style.unit * 0.75)
        .frame(maxWidth: .infinity, minHeight: Style.cell, alignment: .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([kind, text.text].compactMap { $0 }.joined(separator: ", "))
    }

    // MARK: From here

    /// What feeds the device, the device with what it receives and sends, and what it feeds.
    @ViewBuilder
    private func fromHere(_ tree: Tree) -> some View {
        let roots = tree.locations.flatMap { location in location.roots.map { (location.name, $0) } }
        heading("Feeds it")
        let above = roots.filter { $0.1.side == .above }
        ForEach(above, id: \.1.key) { location, root in
            let name = TreeText.above(root, at: location)
            row(spoken: [name.text, TreeText.state(root.step).text]) {
                model.openRoot(root)
            } content: {
                name.drawn().pageText()
                stateLine(root.step)
            }
            .padding(.leading, Style.unit * 2)
            // The head's own rule closes the last.
            if root.key != above.last?.1.key { hairline }
        }
        if let here = tree.here { head(here) }
        heading("It feeds")
        ForEach(roots.filter { $0.1.side == .below }, id: \.1.key) { _, root in
            VStack(alignment: .leading, spacing: 0) {
                ForEach(root.branches, id: \.device) { branch in
                    branchRow(branch)
                    hairline
                }
            }
        }
    }

    @ViewBuilder
    private func head(_ here: Here) -> some View {
        let name = TreeText.here(here)
        rule
        VStack(alignment: .leading, spacing: 0) {
            name.drawn().pageText()
            if !here.clock.isEmpty {
                Text("clock \(here.clock)").pageText().foregroundStyle(Style.mute)
            }
        }
        .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
        rule
        // Each list in a stack of its own: both count from 0.
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(here.receives.enumerated()), id: \.offset) { _, line in
                hereRow("Receives", line) { model.openReceive(line.step.device, line.step.index) }
            }
        }
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(here.sends.enumerated()), id: \.offset) { _, line in
                // The line's step is its send's first channel.
                hereRow("Sends", line) { model.openSend(row: line.step.row) }
            }
        }
    }

    @ViewBuilder
    private func hereRow(_ word: String, _ line: HereLine, open: @escaping () -> Void) -> some View {
        let name = TreeText.hereLine(word, line)
        row(spoken: [name.text, TreeText.state(line.step).text], open: open) {
            name.drawn().pageText()
            stateLine(line.step)
        }
        hairline
    }

    private func heading(_ words: String) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            rule
            Text(words).smallCaps(weight: .bold)
                .frame(minHeight: Style.unit * 4, alignment: .leading)
                .accessibilityAddTraits(.isHeader)
        }
    }

    // MARK: Parts

    /// A row that opens a trace: one button that reads its whole line.
    private func row(
        spoken: [String], open: @escaping () -> Void, @ViewBuilder content: () -> some View
    ) -> some View {
        Button(action: open) {
            VStack(alignment: .leading, spacing: 0) { content() }
                .multilineTextAlignment(.leading)
                .padding(.vertical, Style.unit * 0.75)
                .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(spoken.joined(separator: ", "))
    }

    private func stateLine(_ step: Step) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Style.unit) {
            TraceMark(kind: TreeText.square(step.mark))
            TreeText.state(step).drawn().pageText()
        }
    }

    private var hairline: some View {
        Rectangle().fill(Style.lineColor).frame(height: Style.line)
    }

    private var rule: some View {
        Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
    }
}

/// The tree's lines: the core's words and numbers laid out in runs, each drawn in one of the
/// page's three ways.
enum TreeText {
    enum Tone { case bold, plain, mute, alarm }

    struct Line {
        var runs: [(words: String, tone: Tone)]

        var text: String { runs.map(\.words).joined() }
        var problem: Bool { runs.contains { $0.tone == .alarm } }

        /// As one wrapping text; `alarm`: its names are red too.
        func drawn(alarm: Bool = false) -> Text {
            runs.reduce(Text(verbatim: "")) { line, run in
                let words = Text(verbatim: run.words)
                let next = switch run.tone {
                case .bold: words.fontWeight(.bold).foregroundStyle(alarm ? Style.attention : Color.primary)
                case .plain: words.foregroundStyle(alarm ? Style.attention : Color.primary)
                case .mute: words.foregroundStyle(Style.mute)
                case .alarm: words.fontWeight(.bold).foregroundStyle(Style.attention)
                }
                return Text("\(line)\(next)")
            }
        }
    }

    private static func prefix(_ levels: [String]) -> [(words: String, tone: Tone)] {
        let place = levels.filter { !$0.isEmpty }.joined(separator: " / ")
        return place.isEmpty ? [] : [("\(place) / ", .mute)]
    }

    static func name(_ r: Root) -> Line {
        Line(runs: prefix([r.place]) + [(r.deviceName, .bold), (" · \(r.name) · \(r.count) ch", .mute)])
    }

    static func name(_ b: Branch) -> Line {
        Line(runs: prefix([b.place]) + [(b.deviceName, .plain), (" · ch \(b.channels)", .mute)])
    }

    /// A send that feeds the device "from here": named as a receive is, with what it takes.
    static func above(_ r: Root, at location: String) -> Line {
        let channels = r.branches.first.map { " · ch \($0.channels)" } ?? ""
        return Line(runs: prefix([location, r.place]) + [(r.deviceName, .plain), (" · \(r.name)\(channels)", .mute)])
    }

    static func here(_ h: Here) -> Line {
        Line(runs: prefix([h.located]) + [(h.deviceName, .bold)])
    }

    static func hereLine(_ word: String, _ line: HereLine) -> Line {
        Line(runs: [(word, .bold), (" · \(line.words)", .mute)])
    }

    /// The state's words, red when the core marks this step the problem (one after it is not),
    /// then a receive's numbers and clock (a send's line is its words alone, as the mockup's).
    static func state(_ step: Step) -> Line {
        var rest = ""
        if let lost = step.lost { rest += " · \(lost) lost" }
        if let late = step.late { rest += " · \(late) late" }
        if step.kind == .receive, !step.clock.isEmpty { rest += " · clock \(step.clock)" }
        return Line(runs: [(step.words, step.mark == .problem ? .alarm : .mute), (rest, .mute)])
    }

    /// The outputs a receive plays on; one with a problem of its own says it.
    static func leaves(_ leaves: [Leaf]) -> Line {
        var runs: [(words: String, tone: Tone)] = []
        for leaf in leaves {
            if !runs.isEmpty { runs.append((" · ", .mute)) }
            if leaf.step.mark == .problem {
                runs.append(("\(leaf.step.label) · \(leaf.step.words)", .alarm))
            } else {
                runs.append((leaf.step.label, .mute))
            }
        }
        if leaves.contains(where: { $0.step.mark == .afterProblem }) { runs.append((" · after a problem", .mute)) }
        return Line(runs: runs)
    }

    static func kind(_ leaves: [Leaf]) -> String? {
        switch leaves.first?.step.channelKind {
        case .jack: "Jack"
        case .app: "App"
        case .unknown, nil: nil
        }
    }

    /// The square beside a state's words.
    static func square(_ mark: Mark) -> StatusKind {
        switch mark {
        case .ok: .playing
        case .problem: .noSound
        case .off, .afterProblem: .off
        case .unknown, .notMeasured: .unknown
        }
    }
}
