// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The signal tree: the core's tree as a list, two lines a send or receive, with "Problems
/// only" and "From here" over it. Which rows there are, and what is red, is the core's.
struct TreeView: View {
    @Bindable var model: ScreenModel
    @ScaledMetric(relativeTo: .caption2) private var leafSize: CGFloat = 11
    /// The block at the top of the scroll: kept where it is when blocks come or go above it.
    @State private var top: String?
    /// The scroll is moving (a glide): a press then does nothing.
    @State private var scrolling = false
    @Environment(\.dynamicTypeSize) private var typeSize

    /// A block's id: a location's heading, or a send with what it feeds.
    static func id(_ location: TreeLocation) -> String { "l\u{1}\(location.key)" }
    static func id(_ root: Root) -> String { "r\u{1}\(root.key)" }

    /// A block as `CoreRules.moved` compares them: its id and what makes its height.
    static func line(_ location: TreeLocation) -> String { "\(id(location))\u{1}\(location.folded)" }
    static func line(_ root: Root) -> String {
        let under = root.branches.map { "\($0.device):\($0.runs.count)" }.joined(separator: ",")
        return "\(id(root))\u{1}\(root.folded)\u{1}\(under)"
    }

    /// A press on a line of block `block`: a finger's held back if the block slid under it;
    /// an accessibility activation (VoiceOver, Switch Control, Voice Control, a keyboard) acts on
    /// what has the focus.
    private func press(_ block: String, _ action: @escaping () -> Void) -> Guarded {
        Guarded(finger: { model.press(tree: block, action) }, direct: action)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            tools
            if let tree = model.tree {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        if let here = tree.here {
                            fromHere(here)
                        } else {
                            whole(tree)
                        }
                    }
                    .padding(.bottom, Style.unit * 4)
                    .scrollTargetLayout()
                }
                .scrollPosition(id: $top, anchor: .top)
                .onChange(of: top) { _, new in model.treeAnchor = new }
                .onScrollPhaseChange { _, phase in scrolling = phase.isScrolling }
                // A finger's touch-down and lift, read by UIKit: a button's isPressed can come
                // late for a quick tap, or never.
                .gesture(TouchDown(down: { _ in model.touchDown(still: !scrolling) }, up: { model.touchReset() }))
                .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { old, new in
                    if old != new { model.screenMoved() }
                }
            }
            Spacer(minLength: 0)
        }
        .buttonStyle(PressStyle())
        .onChange(of: typeSize) { model.screenMoved() }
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
            if !location.name.isEmpty { locationRow(location).id(Self.id(location)) }
            ForEach(location.roots, id: \.key) { root in
                // A receiver is under several sends: its id is its own only inside its send's
                // stack, not across the lazy one (which drew such rows blank).
                VStack(alignment: .leading, spacing: 0) {
                    rootRow(root)
                    ForEach(root.branches, id: \.device) { branch in
                        branchRow(branch, in: Self.id(root))
                        ForEach(branch.runs, id: \.kind) { leafRow($0) }
                        hairline
                    }
                }
                .id(Self.id(root))
            }
        }
    }

    private func locationRow(_ location: TreeLocation) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            rule
            GuardedButton(press(Self.id(location)) { model.toggleFold("t:\(location.key)") }) {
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
        let hidden = TreeText.hidesProblem(root)
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            if root.folded {
                GuardedButton(press(Self.id(root)) { model.toggleFold("t:\(root.key)") }) {
                    chevron(problem: hidden)
                        .frame(minWidth: Style.target, minHeight: Style.target, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(name.text)
                .accessibilityValue("Folded")
            }
            row(spoken: TreeText.spoken(root), open: press(Self.id(root)) { model.showTrace(root.from) }) {
                HStack(alignment: .firstTextBaseline, spacing: Style.unit / 2) {
                    if !listed, !root.folded { chevron(problem: hidden).accessibilityHidden(true) }
                    name.drawn(alarm: hidden).pageText()
                }
                if listed { stateLine(root.step, root.square) }
            }
        }
        hairline
    }

    private func chevron(problem: Bool) -> some View {
        Text("▸").pageText().foregroundStyle(problem ? Style.attention : Style.mute)
    }

    private func branchRow(_ branch: Branch, in block: String) -> some View {
        let name = TreeText.name(branch)
        return row(spoken: [name.text, TreeText.state(branch.step).text],
                   open: press(block) { model.showTrace(branch.from) }) {
            name.drawn().pageText()
            stateLine(branch.step, branch.square)
        }
        .padding(.leading, Style.unit * 2)
    }

    /// The outputs of one kind a receive plays on, as the core runs them.
    private func leafRow(_ run: LeafRun) -> some View {
        let line = TreeText.run(run)
        return HStack(alignment: .firstTextBaseline, spacing: Style.unit) {
            Text(run.kind).smallCaps(weight: line.problem ? .bold : .regular)
                .foregroundStyle(line.problem ? Style.attention : Style.mute)
            line.drawn().font(.system(size: leafSize).monospacedDigit())
        }
        .padding(.leading, Style.unit * 4)
        .padding(.bottom, Style.unit * 0.75)
        .frame(maxWidth: .infinity, minHeight: Style.cell, alignment: .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: "\(run.kind), \(line.text)"))
    }

    // MARK: From here

    /// What feeds the device, the device with what it receives and sends, and what it feeds:
    /// the core's two lists and two sets of lines.
    @ViewBuilder
    private func fromHere(_ here: Here) -> some View {
        heading("Feeds it")
        VStack(alignment: .leading, spacing: 0) {
            ForEach(here.above, id: \.root.key) { above in
                let name = TreeText.above(above)
                row(spoken: [name.text, TreeText.state(above.root.step).text],
                    open: press("ha\u{1}\(above.root.key)") { model.showTrace(above.root.from) }) {
                    name.drawn().pageText()
                    stateLine(above.root.step, above.root.square)
                }
                .padding(.leading, Style.unit * 2)
                // The head's own rule closes the last.
                if above.root.key != here.above.last?.root.key { hairline }
            }
        }
        head(here)
        heading("It feeds")
        VStack(alignment: .leading, spacing: 0) {
            // One receiver may be under several sends: its place in the list is its id.
            ForEach(Array(here.below.enumerated()), id: \.offset) { _, below in
                branchRow(below.branch, in: "hb\u{1}\(below.root)\u{1}\(below.branch.device)")
                hairline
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
                Text(verbatim: "clock \(here.clock)").pageText().foregroundStyle(Style.mute)
            }
        }
        .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
        rule
        // Each list in a stack of its own: both count from 0.
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(here.receives.enumerated()), id: \.offset) { i, line in
                hereRow("Receives", line, block: "hr\u{1}\(i)\u{1}\(line.words)")
            }
        }
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(here.sends.enumerated()), id: \.offset) { i, line in
                hereRow("Sends", line, block: "hs\u{1}\(i)\u{1}\(line.words)")
            }
        }
    }

    @ViewBuilder
    private func hereRow(_ word: String, _ line: HereLine, block: String) -> some View {
        let name = TreeText.hereLine(word, line)
        row(spoken: [name.text, TreeText.state(line.step).text],
            open: press(block) { if let from = line.from { model.showTrace(from) } }) {
            name.drawn().pageText()
            stateLine(line.step, line.square)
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
        spoken: [String], open: Guarded, @ViewBuilder content: () -> some View
    ) -> some View {
        Button(action: open.finger) {
            VStack(alignment: .leading, spacing: 0) { content() }
                .multilineTextAlignment(.leading)
                .padding(.vertical, Style.unit * 0.75)
                .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(spoken.joined(separator: ", "))
        .accessibilityAction { open.direct() }
    }

    /// The core's square (none where it gives none) and the state's words.
    private func stateLine(_ step: Step, _ square: StatusKind?) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Style.unit) {
            if let square { TraceMark(kind: square) }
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

/// The plain style, dimmed while pressed.
struct PressStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.opacity(configuration.isPressed ? 0.6 : 1)
    }
}

/// A tree button's two ways in: a finger's (`finger`, held back if what it aimed at slid) and
/// an accessibility activation's (`direct`).
struct Guarded {
    let finger: () -> Void
    let direct: () -> Void
}

/// A button pressed by a finger through `Guarded.finger`, activated by VoiceOver and the rest
/// through `Guarded.direct`.
private struct GuardedButton<Label: View>: View {
    let press: Guarded
    let label: Label

    init(_ press: Guarded, @ViewBuilder label: () -> Label) {
        self.press = press
        self.label = label()
    }

    var body: some View {
        Button(action: press.finger) { label }
            .accessibilityAction { press.direct() }
    }
}
