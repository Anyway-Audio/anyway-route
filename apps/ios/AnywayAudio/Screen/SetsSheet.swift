// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The saved sets: the list, one set, or a save. The words are the routing page's; no Download,
/// Load or Protect here (design 12.11).
struct SetsSheet: View {
    let model: ScreenModel
    @Bindable var sets: SetsModel
    /// The name as it is being typed over the open set's.
    @State private var renamed = ""

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                head
                Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
                if !sets.error.isEmpty {
                    Text(verbatim: sets.error).pageText().foregroundStyle(Style.attention).padding(.vertical, Style.unit)
                }
                switch sets.page {
                case .list: list
                case .one: if let one = sets.one { opened(one) }
                case .save: if let making = sets.making { save(making) }
                case .ready: ready
                }
            }
            .padding(.horizontal, Style.margin)
            .padding(.top, Style.unit)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .buttonStyle(.plain)
        .background(Style.background)
    }

    private var head: some View {
        HStack(spacing: Style.unit) {
            Text(verbatim: title).smallCaps(weight: .bold).accessibilityAddTraits(.isHeader)
            Spacer(minLength: 0)
            if sets.page != .list { word("All sets") { sets.showList() } }
            word("Close") { model.closeSets() }
        }
    }

    private var title: String {
        switch sets.page {
        case .list: "Sets"
        case .one: sets.one?.name ?? "Sets"
        case .save: "Save set"
        case .ready: "Ready check"
        }
    }

    // MARK: The list

    @ViewBuilder private var list: some View {
        let list = sets.list
        quiet(!list.kept.isEmpty ? "Kept on \(list.kept.joined(separator: ", "))"
            : sets.reading ? "Loading …" : "No device here can keep sets.")
        ForEach(list.rows) { row in
            Button { sets.open(row) } label: {
                HStack(alignment: .firstTextBaseline, spacing: 0) {
                    Text(verbatim: row.now ? "NOW" : "").smallCaps().foregroundStyle(Style.mute)
                        .frame(width: 64, alignment: .leading)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: row.name).pageText(weight: .bold)
                        Text(verbatim: row.info).pageText().foregroundStyle(Style.mute)
                        Text(verbatim: row.state).pageText().foregroundStyle(Style.mute)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.vertical, Style.unit)
                .contentShape(Rectangle())
            }
            .accessibilityElement(children: .combine)
            rule
        }
        if !list.kept.isEmpty, list.rows.isEmpty, !sets.reading { quiet("No sets saved.") }
        tools {
            box("Save set", off: list.kept.isEmpty || !sets.off.isEmpty) { sets.startSave() }
            if let undo = list.undo { word("Undo: \(undo)", off: !sets.off.isEmpty) { sets.undoChange() } }
            word("Ready check") { sets.startReady() }
        }
        if !sets.off.isEmpty { quiet(sets.off) }
    }

    // MARK: Ready check

    @ViewBuilder private var ready: some View {
        if let check = sets.ready {
            Text(verbatim: check.verdict).pageText(weight: .bold).padding(.top, Style.unit * 2)
            ForEach(Array(check.groups.enumerated()), id: \.offset) { _, group in
                section(group.title)
                ForEach(Array(group.lines.enumerated()), id: \.offset) { _, one in
                    line("", one.fact, one.who)
                }
            }
            section("Devices")
            line("Seen", check.seen, column: 104)
            line("Not seen", check.notSeen, column: 104)
        } else {
            quiet("Loading …")
        }
    }

    // MARK: One set

    @ViewBuilder private func opened(_ one: SetOne) -> some View {
        quiet(one.sub)
        field("Name") {
            TextField("Name", text: $renamed)
                .pageText()
                .submitLabel(.done)
                .onSubmit { sets.rename(renamed) }
                .disabled(!sets.off.isEmpty)
                .onChange(of: one.name, initial: true) { _, name in renamed = name }
                .accessibilityLabel("Name")
        }
        field("Recall") { scopes(one.scopes, label: "Recall") }
        field("Saved") {
            Text(verbatim: "\(one.at.formatted(.dateTime.day().month(.abbreviated).hour().minute())) · \(one.by)").pageText()
        }
        if one.protected { field("Protected") { Text("Yes").pageText() } }
        if let ask = sets.ask {
            Text(verbatim: ask.words).pageText().padding(.top, Style.unit * 2)
            if one.protected { quiet("This set is protected.") }
            tools {
                box(ask.button) { sets.confirm() }
                word("Cancel") { sets.cancelAsk() }
            }
        } else {
            tools { box("Recall", off: !sets.recallWhy.isEmpty) { model.recallSet() } }
            if !sets.recallWhy.isEmpty { quiet(sets.recallWhy) }
        }
        if !one.left.isEmpty {
            section("Not available \(one.left.count)")
            ForEach(Array(one.left.enumerated()), id: \.offset) { _, words in
                line("", words)
            }
        }
        if !one.differs.isEmpty {
            section("Differs \(one.differs.count)")
            ForEach(Array(one.differs.enumerated()), id: \.offset) { _, d in
                line(d.output, d.to, "now \(d.now)", d.note)
            }
        }
        tools {
            word("Save over", off: !sets.off.isEmpty) { sets.askOver() }
            word("Delete", off: !sets.off.isEmpty) { sets.askDelete() }
        }
    }

    // MARK: A save

    @ViewBuilder private func save(_ making: SetMaking) -> some View {
        field("Name") {
            TextField("Name", text: $sets.name)
                .pageText()
                .submitLabel(.done)
                .accessibilityLabel("Name")
        }
        field("What") { scopes(making.scopes, label: "What") }
        section("Contents")
        line("On", String(making.on))
        line("Off", String(making.off))
        if !making.left.isEmpty {
            section("Left out \(making.left.count)")
            ForEach(Array(making.left.enumerated()), id: \.offset) { _, words in
                line("", words)
            }
        }
        if let ask = sets.ask {
            Text(verbatim: ask.words).pageText().padding(.top, Style.unit * 2)
            tools {
                box(ask.button) { sets.confirm() }
                word("Cancel") { sets.cancelAsk() }
            }
        } else {
            tools { box("Save", off: !sets.off.isEmpty) { sets.save() } }
        }
        quiet("Routes only: no names, clocks or send settings.")
    }

    // MARK: Parts

    private var rule: some View { Rectangle().fill(Style.lineColor).frame(height: Style.line) }

    private func quiet(_ words: String) -> some View {
        Text(verbatim: words).pageText().foregroundStyle(Style.mute).padding(.vertical, Style.unit)
    }

    private func section(_ words: String) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(verbatim: words).smallCaps().foregroundStyle(Style.mute)
                .padding(.top, Style.unit * 2).padding(.bottom, Style.unit)
                .accessibilityAddTraits(.isHeader)
            Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
        }
    }

    @ViewBuilder private func line(_ kind: String, _ what: String, _ more: String..., column: CGFloat = 64) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            Text(verbatim: kind).smallCaps().foregroundStyle(Style.mute).frame(width: column, alignment: .leading)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: what).pageText()
                ForEach(more.filter { !$0.isEmpty }, id: \.self) { Text(verbatim: $0).pageText().foregroundStyle(Style.mute) }
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, Style.unit)
        .accessibilityElement(children: .combine)
        rule
    }

    @ViewBuilder private func field(_ label: String, @ViewBuilder _ value: () -> some View) -> some View {
        HStack(spacing: 0) {
            Text(verbatim: label).smallCaps().foregroundStyle(Style.mute).frame(width: 88, alignment: .leading)
            value()
            Spacer(minLength: 0)
        }
        .frame(minHeight: Style.target)
        rule
    }

    private func scopes(_ all: [SetScope], label: String) -> some View {
        Picker(label, selection: $sets.scope) {
            ForEach(all) { Text(verbatim: $0.words).tag($0.value) }
        }
        .labelsHidden()
        .tint(.primary)
    }

    private func tools(@ViewBuilder _ all: () -> some View) -> some View {
        HStack(spacing: Style.unit * 2) { all() }.padding(.top, Style.unit * 2)
    }

    private func word(_ words: String, off: Bool = false, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(verbatim: words).smallCaps().foregroundStyle(Style.mute)
                .frame(minWidth: Style.target, minHeight: Style.target)
                .contentShape(Rectangle())
        }
        .disabled(off)
        .opacity(off ? 0.4 : 1)
    }

    private func box(_ words: String, off: Bool = false, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(verbatim: words).pageText()
                .padding(.horizontal, Style.unit * 2)
                .frame(minHeight: Style.target)
                .border(Color.primary, width: 1)
                .contentShape(Rectangle())
        }
        .disabled(off)
        .opacity(off ? 0.4 : 1)
    }
}
