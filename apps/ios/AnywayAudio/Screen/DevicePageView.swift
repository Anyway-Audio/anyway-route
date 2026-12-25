// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// One engine, as the page draws it: its facts (its name and location to type when unlocked),
/// its inputs and outputs by kind, what it sends and receives.
struct DevicePageView: View {
    let model: ScreenModel
    @State private var state: DevicePageState
    @FocusState private var focus: PageField?
    @ScaledMetric(relativeTo: .body) private var titleSize: CGFloat = 15
    @ScaledMetric(relativeTo: .caption2) private var noteSize: CGFloat = 11
    /// The quiet column of the facts' labels and the lines' names.
    @ScaledMetric(relativeTo: .body) private var scaledLabelWidth: CGFloat = 135
    /// Grown with the text, but not past where the values keep their room.
    private var labelWidth: CGFloat { min(scaledLabelWidth, 160) }
    @ScaledMetric(relativeTo: .body) private var indexWidth: CGFloat = 16
    @Environment(\.dynamicTypeSize) private var typeSize

    init(model: ScreenModel, id: String) {
        self.model = model
        _state = State(initialValue: DevicePageState(model: model, id: id))
    }

    var body: some View {
        let page = state.page
        VStack(alignment: .leading, spacing: 0) {
            HeaderView(model: model)
            crumb(page?.name)
            if let problem = model.problem {
                Text(problem).pageText().foregroundStyle(Style.attention).padding(.top, Style.unit)
            }
            ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if let page {
                        content(page)
                    } else {
                        // The core says why there is no page: gone, not reached, no engine, Dante.
                        Text(state.noPage?.words ?? "").pageText().foregroundStyle(Style.mute)
                            .padding(.top, Style.unit * 2)
                    }
                    trust
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.bottom, Style.unit * 4)
            }
            .scrollDismissesKeyboard(.interactively)
            .task {
                // Opened from a clock link: at its clock (UX standard 8.5).
                guard model.clockShown == state.id, state.page != nil else { return }
                model.clockShown = nil
                try? await Task.sleep(for: .milliseconds(50))
                proxy.scrollTo("clock", anchor: .top)
            }
            }
        }
        .padding(.horizontal, Style.margin)
        .padding(.top, Style.unit)
        .toolbar(.hidden, for: .navigationBar)
        // Leaving a field saves it; locked while it is edited, its value is the device's again.
        .onChange(of: focus) { old, _ in
            if let old { state.submit(old) }
        }
        .onChange(of: model.mode) { focus = nil }
        .onAppear { state.appear() }
        .onDisappear { state.leave() }
        // Asked before it is done, naming the device as the core showed it; the button holds the
        // question it was made for (the alert's closing may clear it first).
        .alert(
            Text(verbatim: model.trustAsk?.title ?? ""),
            isPresented: Binding(get: { model.trustAsk != nil }, set: { if !$0 { model.cancelTrust() } }),
            presenting: model.trustAsk
        ) { ask in
            Button(ask.button, role: ask.act == .forget ? .destructive : nil) { model.confirmTrust(ask) }
            Button("Cancel", role: .cancel) { model.cancelTrust() }
        } message: { ask in
            Text(verbatim: ask.message)
        }
        // With -fake-core only, `-open-typed <text>` in Location and `-open-submit YES`
        // (screenshots; `-open-device` and `-open-lock` bring the page up unlocked).
        .task {
            let defaults = UserDefaults.standard
            guard defaults.bool(forKey: "fake-core"), let typed = defaults.string(forKey: "open-typed") else { return }
            state.type(.location, typed)
            if defaults.bool(forKey: "open-submit") { state.submit(.location) }
        }
    }

    /// Whose the device is: the core's lines for its row, "Use this one" while another device
    /// answers where the person's did, and "Forget" for one of theirs.
    @ViewBuilder
    private var trust: some View {
        let id = state.id
        let note = model.deviceNote(id)
        let other = model.otherDevice(id)
        let needsYes = model.needsYes(id)
        if note != nil || other != nil || needsYes || model.canForget(id) {
            VStack(alignment: .leading, spacing: 0) {
                hairline
                if let note {
                    Text(verbatim: note).pageText().foregroundStyle(Style.attention)
                        .padding(.vertical, Style.unit)
                }
                if other != nil {
                    trustButton("Use this one") { Task { await model.askUseThisOne(id) } }
                }
                if needsYes {
                    trustButton("Allow changes") { model.askAllowChanges(id) }
                }
                if model.canForget(id) {
                    trustButton("Forget") { model.askForget(id) }
                }
            }
            .padding(.top, Style.unit * 2)
        }
    }

    private func trustButton(_ title: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(verbatim: title).smallCaps(weight: .bold)
                .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    /// `Matrix / {name}`: the way back.
    private func crumb(_ name: String?) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Style.unit / 2) {
                Button {
                    model.pane = .matrix
                    model.devicePath = []
                } label: {
                    Text("Matrix")
                        .smallCaps()
                        .underline()
                        .frame(minWidth: Style.target, minHeight: Style.target, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                if let name {
                    Text(verbatim: "/ \(name)").smallCaps().lineLimit(1)
                }
            }
            .foregroundStyle(Style.mute)
            hairline
        }
    }

    @ViewBuilder
    private func content(_ page: DevicePage) -> some View {
        block("Device", first: true) {
            if !page.why.isEmpty {
                Text(verbatim: "Read only · \(page.why)").pageText().foregroundStyle(Style.mute)
                    .padding(.bottom, Style.unit)
            } else if state.unlocked, !page.adminWhy.isEmpty {
                // Routes, but the name and location need an admin: the core's words.
                Text(verbatim: "Name and location read only · \(page.adminWhyReason)").pageText()
                    .foregroundStyle(Style.mute)
                    .padding(.bottom, Style.unit)
            }
            row("Name") { field(.name, "Name") }
                .accessibilityElement(children: state.editable ? .contain : .combine)
            hairline
            row("Location") { location }
                .accessibilityElement(children: state.editable ? .contain : .combine)
            hairline
            ForEach(Array(page.facts.enumerated()), id: \.offset) { _, fact in
                row(fact.label) { value(fact) }
                    .accessibilityElement(children: .combine)
                hairline
            }
        }
        block("Inputs") { ports(page.inputGroups, output: false) }
        block("Outputs") { ports(page.outputGroups, output: true) }
        block("Sends") { lines(page.sendLines) }
        block("Receives") { lines(page.receiveLines) }
        block("Clock") { clock(page.clock) }.id("clock")
    }

    /// The core's clock rows: a label and its value each.
    @ViewBuilder
    private func clock(_ clock: PageClock) -> some View {
        if clock.rows.isEmpty { none }
        ForEach(Array(clock.rows.enumerated()), id: \.offset) { _, row in
            self.row(row.label) {
                Text(row.value).pageText().padding(.vertical, Style.unit / 2)
            }
            .accessibilityElement(children: .combine)
            hairline
        }
    }

    private func block(_ title: String, first: Bool = false, @ViewBuilder _ inside: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if !first { hairline.padding(.top, Style.unit * 4) }
            Text(title)
                .font(.system(size: titleSize, weight: .bold))
                .accessibilityAddTraits(.isHeader)
                .padding(.top, Style.unit * 2)
                .padding(.bottom, Style.unit)
            inside()
        }
    }

    private var hairline: some View {
        Rectangle().fill(Style.lineColor).frame(height: Style.line)
    }

    /// A quiet label and what it labels, in two columns.
    private func row(_ label: String, @ViewBuilder _ value: () -> some View) -> some View {
        HStack(alignment: .top, spacing: Style.unit) {
            Text(label).pageText().foregroundStyle(Style.mute)
                .padding(.vertical, Style.unit / 2)
                .frame(width: labelWidth, alignment: .leading)
                .frame(minHeight: state.editable && (label == "Name" || label == "Location") ? Style.target : nil)
            value().frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(minHeight: Style.cell)
    }

    @ViewBuilder
    private func value(_ fact: Fact) -> some View {
        Group {
            if let url = fact.href.flatMap(URL.init(string:)) {
                Link(fact.value, destination: url).foregroundStyle(Color.primary).underline()
            } else {
                Text(fact.value).foregroundStyle(fact.problem ? Style.attention : Color.primary)
            }
        }
        .pageText(weight: fact.problem ? .bold : .regular)
        .padding(.vertical, Style.unit / 2)
    }

    /// A text to type over a 1 pt line while it can be edited, else plain text. `dark`: the line
    /// is dark whether or not the field has the focus (what is offered under it hangs from it).
    /// `doubled`: it is 2 pt, as the field's line and the top of the list under it read together.
    @ViewBuilder
    private func field(_ field: PageField, _ label: String, dark: Bool = false, doubled: Bool = false) -> some View {
        // Locked, the row is read as one: its label (or number), then the text.
        if state.editable {
            TextField("", text: Binding(get: { state.text(field) }, set: { state.type(field, $0) }))
                .pageText()
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.done)
                .focused($focus, equals: field)
                .onSubmit { state.submit(field) }
                .accessibilityLabel(label)
                // Clear of the line at the largest text.
                .padding(.vertical, Style.unit)
                .frame(minHeight: Style.target)
                .contentShape(Rectangle())
                .onTapGesture { focus = field }
                .overlay(alignment: .bottom) {
                    Rectangle().fill(dark || focus == field ? Color.primary : Style.lineColor)
                        .frame(height: doubled ? Style.line * 2 : Style.line)
                        .padding(.bottom, Style.unit / 2)
                }
        } else {
            Text(state.text(field)).pageText()
                .padding(.vertical, Style.unit / 2)
                .frame(minHeight: Style.cell)
        }
    }

    /// The Location field, what is offered for what is typed, and the near-duplicate question.
    private var location: some View {
        VStack(alignment: .leading, spacing: 0) {
            let offers = state.suggestions
            // What is offered, or the question, hangs from the field's own line, drawn dark. The
            // list's top line touches it; the question has a line of its own, 8 pt below.
            field(.location, "Location", dark: !offers.isEmpty || state.question != nil, doubled: !offers.isEmpty)
            if !offers.isEmpty {
                ForEach(Array(offers.enumerated()), id: \.offset) { _, offer in
                    Button {
                        state.take(offer)
                        focus = nil
                    } label: { suggestion(offer) }
                    hairline
                }
            }
            if let question = state.question { ask(question) }
        }
        .padding(.bottom, state.suggestions.isEmpty ? 0 : Style.unit / 2)
        .buttonStyle(.plain)
    }

    private func suggestion(_ offer: Suggestion) -> some View {
        HStack(spacing: Style.unit) {
            Text("\(Text(verbatim: offer.parent).foregroundStyle(Style.mute))\(Text(verbatim: offer.last))").pageText()
            Spacer(minLength: 0)
            Text(offer.inUse).font(.system(size: noteSize)).foregroundStyle(Style.mute)
        }
        .multilineTextAlignment(.leading)
        .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
        .contentShape(Rectangle())
    }

    private func ask(_ question: Question) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            // 8 pt clear of the field's line, which ends half a unit above the field's frame.
            Rectangle().fill(Color.primary).frame(height: Style.line)
                .padding(.top, Style.unit / 2)
            Text(question.ask).pageText(weight: .bold).padding(.top, Style.unit)
            Text(question.why).font(.system(size: noteSize)).foregroundStyle(Style.mute)
            answer(question.take, Color.primary) { state.take() }
            answer(question.keep, Style.mute) { state.keep() }
        }
    }

    private func answer(_ words: String, _ color: Color, _ act: @escaping () -> Void) -> some View {
        Button {
            act()
            focus = nil
        } label: {
            Text(words).smallCaps(weight: .bold).foregroundStyle(color)
                .multilineTextAlignment(.leading)
                .frame(minWidth: Style.target, minHeight: Style.target, alignment: .leading)
                .contentShape(Rectangle())
        }
    }

    /// One column a kind of channel, as the core groups them, two to the width.
    @ViewBuilder
    private func ports(_ groups: [PortGroup], output: Bool) -> some View {
        if groups.isEmpty {
            none
        } else if typeSize.isAccessibilitySize {
            // Half the width would cut the names: one kind under another.
            ForEach(Array(groups.enumerated()), id: \.offset) { _, group in
                column(group, output: output)
            }
        } else {
            HStack(alignment: .top, spacing: 0) {
                column(groups[0], output: output).padding(.trailing, Style.unit)
                Group {
                    if groups.count > 1 {
                        HStack(alignment: .top, spacing: Style.unit) {
                            ForEach(Array(groups.dropFirst().enumerated()), id: \.offset) { _, group in
                                column(group, output: output)
                            }
                        }
                        .padding(.leading, Style.unit)
                        .overlay(alignment: .leading) {
                            Rectangle().fill(Style.ruleColor).frame(width: Style.line)
                        }
                    } else {
                        Color.clear.frame(height: 0)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }

    private func column(_ group: PortGroup, output: Bool) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if !group.kind.isEmpty {
                Text(group.kind).smallCaps().foregroundStyle(Style.mute)
                    .frame(minHeight: Style.cell, alignment: .leading)
                    .accessibilityAddTraits(.isHeader)
                Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
            }
            ForEach(group.ports, id: \.index) { port in
                HStack(spacing: Style.unit) {
                    Text("\(port.index)").pageText().foregroundStyle(Style.mute)
                        .frame(width: indexWidth, alignment: .leading)
                        .accessibilityHidden(state.editable)
                    field(.port(output: output, index: port.index),
                          "\(output ? "Output" : "Input") \(port.index) name")
                }
                .frame(minHeight: Style.target)
                .accessibilityElement(children: state.editable ? .contain : .combine)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var none: some View {
        Text("—").pageText().foregroundStyle(Style.mute).frame(minHeight: Style.cell)
    }

    /// One line a send or a receive: its name, then its mark and words; one that opens
    /// something is a button.
    @ViewBuilder
    private func lines(_ lines: [PageLine]) -> some View {
        if lines.isEmpty { none }
        ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
            if let target = line.opens {
                Button {
                    focus = nil
                    model.open(target)
                } label: { row(line).frame(minHeight: Style.target).contentShape(Rectangle()) }
                .buttonStyle(.plain)
            } else {
                row(line).accessibilityElement(children: .combine)
            }
            hairline
        }
    }

    private func row(_ line: PageLine) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Style.unit) {
            Text(line.name).pageText().foregroundStyle(Style.mute)
                .frame(width: labelWidth, alignment: .leading)
            if let mark = line.mark { TraceMark(kind: mark) }
            Text(line.words).pageText()
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .multilineTextAlignment(.leading)
        .padding(.vertical, Style.unit / 2)
        .frame(minHeight: Style.cell)
    }
}
