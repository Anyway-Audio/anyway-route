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
    /// How wide a group of ports is: its names can be read at it, and the edge of the next one shows
    /// that there is more to the side.
    @ScaledMetric(relativeTo: .body) private var scaledGroupWidth: CGFloat = 168
    @State private var width: CGFloat = 0
    /// The lines at the foot that are open.
    @State private var open: Set<Fold> = []
    private enum Fold: String { case name = "Name and location", clock = "Clock", details = "Details" }
    private var groupWidth: CGFloat { min(scaledGroupWidth, max(width - 40, 120)) }
    /// The page is scrolled: what goes under the head fades there.
    @State private var scrolled = false

    init(model: ScreenModel, id: String) {
        self.model = model
        _state = State(initialValue: DevicePageState(model: model, id: id))
    }

    var body: some View {
        let page = state.page
        VStack(alignment: .leading, spacing: 0) {
            HeaderView(model: model, page: true)
            crumb()
            if let problem = model.problem {
                Text(problem).pageText().foregroundStyle(Style.attention).padding(.top, Style.unit)
            } else if !model.fieldHint.isEmpty {
                // A field was touched that waits for the lock: said quietly where a refusal stands.
                Text(verbatim: model.fieldHint).pageText().foregroundStyle(Style.mute).padding(.top, Style.unit)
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
            .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y + $0.contentInsets.top > 1 } action: { _, now in
                scrolled = now
            }
            .overlay(alignment: .top) {
                // No row is cut off hard under the head.
                LinearGradient(colors: [Style.background, Style.background.opacity(0)], startPoint: .top, endPoint: .bottom)
                    .frame(height: Style.unit * 2)
                    .opacity(scrolled ? 1 : 0)
                    .allowsHitTesting(false)
            }
            .task {
                // Opened from a clock link: at its clock (UX standard 8.5).
                guard model.clockShown == state.id, state.page != nil else { return }
                model.clockShown = nil
                open.insert(.clock)
                try? await Task.sleep(for: .milliseconds(50))
                proxy.scrollTo("clock", anchor: .top)
            }
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .padding(.horizontal, Style.margin)
        .padding(.top, Style.unit)
        .toolbar(.hidden, for: .navigationBar)
        .alert(Text(verbatim: state.ask?.title ?? ""),
               isPresented: Binding(get: { state.ask != nil }, set: { if !$0 { state.cancelAsk() } }),
               presenting: state.ask) { ask in
            Button(ask.button) { state.confirm(ask) }
            Button("Cancel", role: .cancel) { state.cancelAsk() }
        } message: { ask in
            Text(verbatim: ask.message)
        }
        // Leaving a field saves it; locked while it is edited, its value is the device's again.
        .onChange(of: focus) { old, _ in
            if let old { state.submit(old) }
        }
        .onChange(of: model.fieldsOpen) { focus = nil }
        .onAppear {
            model.pageOpened()
            // A location left with its question open is asked again: its line is open.
            if model.unsavedLocation[state.id] != nil { open.insert(.name) }
            state.appear()
        }
        .onDisappear {
            // What is typed is saved first: then the lock is the matrix's again.
            state.leave()
            model.pageLeft()
        }
        // "Remove" asks by the screen's alert (ScreenView), as the link's panel does.
        // With -fake-core only, `-open-typed <text>` in Location and `-open-submit YES`
        // (screenshots; `-open-device` and `-open-lock` bring the page up unlocked).
        .task {
            let defaults = UserDefaults.standard
            guard defaults.bool(forKey: "fake-core"), let typed = defaults.string(forKey: "open-typed") else { return }
            open.insert(.name)
            state.type(.location, typed)
            if defaults.bool(forKey: "open-submit") { state.submit(.location) }
        }
    }

    /// What is to be known of the device itself: the core's lines for its row; while another device
    /// answers in its place, the button that takes it; and "Remove" for one that is saved.
    @ViewBuilder
    private var trust: some View {
        let id = state.id
        let note = model.deviceNote(id)
        if note != nil || model.canForget(id) {
            VStack(alignment: .leading, spacing: 0) {
                hairline
                if let note {
                    Text(verbatim: note).pageText().foregroundStyle(Style.attention)
                        .padding(.vertical, Style.unit)
                }
                if model.canForget(id) {
                    trustButton("Remove") { model.askForget(id) }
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

    /// The way back.
    private func crumb() -> some View {
        Button {
            model.pane = .matrix
            model.devicePath = []
        } label: {
            Text("← Matrix")
                .smallCaps()
                .frame(minWidth: Style.target, minHeight: Style.target, alignment: .leading)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(Style.mute)
        .accessibilityLabel("Matrix")
    }

    /// What it sends and receives first; the rest behind a line each, open at a press.
    @ViewBuilder
    private func content(_ page: DevicePage) -> some View {
        head(page)
        section("Sends") {
            channels(page.sent)
            addresses(page)
        }
        section("Receives") {
            channels(page.played)
            delays(page)
        }
        VStack(alignment: .leading, spacing: 0) {
            hairline
            fold(.name, [page.name, page.location]) { naming(page) }
            fold(.clock, [page.clockLine]) { clock(page.clock) }.id("clock")
            fold(.details, [fact(page, "Version"), fact(page, "Model")]) { details(page) }
        }
        .padding(.top, Style.unit * 4)
    }

    private func fact(_ page: DevicePage, _ label: String) -> String {
        page.facts.first { $0.label == label && $0.value != "—" }?.value ?? ""
    }

    /// The name, then where it is, its state and its clock: the core's words.
    private func head(_ page: DevicePage) -> some View {
        VStack(alignment: .leading, spacing: Style.unit / 2) {
            Text(verbatim: page.name).font(.title.bold()).accessibilityAddTraits(.isHeader)
            let under = [page.location, fact(page, "State"), page.clockShort].filter { !$0.isEmpty }
            if !under.isEmpty {
                Text(verbatim: under.joined(separator: " · ")).pageText().foregroundStyle(Style.mute)
            }
            if !page.why.isEmpty {
                Text(verbatim: "Read only · \(page.why)").pageText().foregroundStyle(Style.mute)
            }
            if let web = model.placeTaken(state.id) { taken(web) }
            if state.canIdentify {
                trustButton("Identify") {
                    if state.operable { Task { await state.identify() } } else if !state.unlocked { model.pointToLock() }
                }
                .opacity(state.operable ? 1 : 0.4)
            }
        }
        .padding(.top, Style.unit)
    }

    /// Another computer has this one's place. The two choices are made on the web page.
    private func taken(_ web: String) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(verbatim: "Place taken by another computer. Silent.").pageText(weight: .bold)
                .foregroundStyle(Style.attention)
                .padding(.top, Style.unit)
            if let url = URL(string: web), !web.isEmpty {
                Link("Play here or new identity", destination: url)
                    .pageText().underline().foregroundStyle(Color.primary)
                    .frame(minHeight: Style.target)
            } else {
                Text(verbatim: "Play here or new identity: on its web page").pageText()
                    .foregroundStyle(Style.mute)
            }
        }
    }

    /// Where each send goes, to be changed.
    @ViewBuilder private func addresses(_ page: DevicePage) -> some View {
        let sends = page.sends.filter { $0.destination.contains(":") }
        if !sends.isEmpty {
            block("Address") {
                ForEach(sends, id: \.id) { one in
                    row(one.name, typed: state.operable) { field(.address(one.id), "\(one.name) address") }
                        .accessibilityElement(children: state.operable ? .contain : .combine)
                    hairline
                }
            }
        }
    }

    /// Each receive's delay: the one chosen, or what it plays at now in grey.
    @ViewBuilder private func delays(_ page: DevicePage) -> some View {
        if !page.receives.isEmpty {
            block("Delay, ms") {
                ForEach(page.receives, id: \.id) { one in
                    row(one.name, typed: state.operable) { field(.delay(one.id), "\(one.name) delay in milliseconds", prompt: one.delay) }
                        .accessibilityElement(children: state.operable ? .contain : .combine)
                    hairline
                }
            }
        }
    }

    private func section(_ title: String, @ViewBuilder _ inside: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(verbatim: title).smallCaps().foregroundStyle(Style.mute)
                .accessibilityAddTraits(.isHeader)
                .padding(.top, Style.unit * 3)
                .padding(.bottom, Style.unit)
            Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
            inside()
        }
    }

    private func fold(_ fold: Fold, _ summary: [String], @ViewBuilder _ inside: () -> some View) -> some View {
        let shown = open.contains(fold)
        return VStack(alignment: .leading, spacing: 0) {
            Button {
                focus = nil
                open.formSymmetricDifference([fold])
            } label: {
                HStack(spacing: Style.unit) {
                    Text(verbatim: fold.rawValue).pageText(weight: .bold).fixedSize()
                    Spacer(minLength: 0)
                    if !shown {
                        Text(verbatim: summary.filter { !$0.isEmpty }.joined(separator: fold == .name ? ", " : " · "))
                            .pageText().foregroundStyle(Style.mute).lineLimit(1).truncationMode(.tail)
                    }
                }
                .frame(maxWidth: .infinity, minHeight: 48)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(fold.rawValue)
            .accessibilityValue(shown ? "Open" : "Closed")
            if shown { inside().padding(.bottom, Style.unit * 2) }
            hairline
        }
    }

    @ViewBuilder
    private func naming(_ page: DevicePage) -> some View {
        if state.unlocked, !page.adminWhy.isEmpty, page.why.isEmpty {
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
    }

    @ViewBuilder
    private func details(_ page: DevicePage) -> some View {
        ForEach(Array(page.facts.enumerated()), id: \.offset) { _, fact in
            row(fact.label) { value(fact) }
                .accessibilityElement(children: .combine)
            hairline
        }
        block("Inputs") { ports(page.inputGroups, output: false) }
        block("Outputs") { ports(page.outputGroups, output: true) }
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

    private func block(_ title: String, @ViewBuilder _ inside: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title)
                .font(.system(size: titleSize, weight: .bold))
                .accessibilityAddTraits(.isHeader)
                .padding(.top, Style.unit * 3)
                .padding(.bottom, Style.unit)
            inside()
        }
    }

    private var hairline: some View {
        Rectangle().fill(Style.lineColor).frame(height: Style.line)
    }

    /// A quiet label and what it labels, in two columns.
    private func row(_ label: String, typed: Bool = false, @ViewBuilder _ value: () -> some View) -> some View {
        HStack(alignment: .top, spacing: Style.unit) {
            Text(label).pageText().foregroundStyle(Style.mute)
                .padding(.vertical, Style.unit / 2)
                .frame(width: labelWidth, alignment: .leading)
                // Level with the text of a field that can be typed in.
                .frame(minHeight: typed || state.editable && (label == "Name" || label == "Location")
                    ? Style.target : nil)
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
    private func field(_ field: PageField, _ label: String, prompt: String = "", dark: Bool = false,
                       doubled: Bool = false) -> some View {
        // Locked, the row is read as one: its label (or number), then the text.
        if state.canType(field) {
            TextField("", text: Binding(get: { state.text(field) }, set: { state.type(field, $0) }),
                      prompt: prompt.isEmpty ? nil : Text(verbatim: prompt))
                .pageText()
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.done)
                // Digits with a return key, for a delay and an address.
                .keyboardType(field.isNumber ? .numbersAndPunctuation : .default)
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
            let text = state.text(field)
            Text(verbatim: text.isEmpty ? prompt : text).pageText()
                .foregroundStyle(text.isEmpty ? Style.mute : Color.primary)
                .padding(.vertical, Style.unit / 2)
                .frame(maxWidth: .infinity, minHeight: Style.cell, alignment: .leading)
                .contentShape(Rectangle())
                // Held back by the lock alone: it is pointed to.
                .onTapGesture { if state.waitsForLock(field) { model.pointToLock() } }
                .accessibilityHint(state.waitsForLock(field) ? model.pageLock?.hint ?? "" : "")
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

    /// One column a group of channels, as the core groups them, side by side. What the width does not
    /// hold comes with a swipe over this row; the screen itself never moves sideways.
    @ViewBuilder
    private func ports(_ groups: [PortGroup], output: Bool) -> some View {
        if groups.isEmpty {
            none
        } else {
            ScrollView(.horizontal) {
                HStack(alignment: .top, spacing: Style.unit * 2) {
                    ForEach(Array(groups.enumerated()), id: \.offset) { _, group in
                        column(group, output: output).frame(width: groupWidth)
                    }
                }
                .scrollTargetLayout()
            }
            .scrollTargetBehavior(.viewAligned)
            .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
            .scrollDismissesKeyboard(.never)
        }
    }

    private func column(_ group: PortGroup, output: Bool) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if !group.kind.isEmpty {
                Text(verbatim: group.kind).smallCaps().foregroundStyle(Style.mute)
                    .frame(minHeight: Style.cell, alignment: .leading)
                    .accessibilityAddTraits(.isHeader)
            }
            Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
            ForEach(group.shown, id: \.index) { port in
                HStack(spacing: Style.unit) {
                    Text(verbatim: "\(port.n)").pageText().foregroundStyle(Style.mute)
                        .fixedSize()
                        .frame(minWidth: indexWidth, alignment: .leading)
                        .accessibilityHidden(state.editable)
                    field(.port(output: output, index: port.index),
                          "\(group.kind) \(output ? "output" : "input") \(port.n) name")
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

    /// One row a channel: its number, its name over where it goes or what it plays, and its
    /// level; one that opens something is a button.
    @ViewBuilder
    private func channels(_ channels: [PageChannel]) -> some View {
        if channels.isEmpty { none }
        ForEach(Array(channels.enumerated()), id: \.element.key) { n, channel in
            if !channel.group.isEmpty, n == 0 || channels[n - 1].group != channel.group {
                Text(verbatim: channel.group).smallCaps().foregroundStyle(Style.mute)
                    .frame(minHeight: Style.cell, alignment: .bottomLeading)
                    .padding(.top, Style.unit)
                    .accessibilityAddTraits(.isHeader)
            }
            if let target = channel.opens {
                Button {
                    focus = nil
                    model.open(target)
                } label: { row(channel).frame(minHeight: Style.target).contentShape(Rectangle()) }
                .buttonStyle(.plain)
            } else {
                row(channel).accessibilityElement(children: .combine)
            }
            hairline
        }
    }

    private func row(_ channel: PageChannel) -> some View {
        let cell = model.levels.cell(channel.key)
        return HStack(alignment: .firstTextBaseline, spacing: Style.unit) {
            Text(verbatim: "\(channel.n)").pageText().foregroundStyle(Style.mute)
                .fixedSize()
                .frame(minWidth: indexWidth + Style.unit, alignment: .leading)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: channel.name).pageText()
                HStack(alignment: .firstTextBaseline, spacing: Style.unit) {
                    // A route that plays is said by its words alone.
                    if let mark = channel.mark, mark != .playing { TraceMark(kind: mark) }
                    Text(verbatim: channel.words).pageText()
                        .foregroundStyle(channel.problem ? Style.attention : Style.mute)
                }
            }
            .multilineTextAlignment(.leading)
            Spacer(minLength: 0)
            LevelMarkView(cell: cell, length: 60, words: model.levelWords)
                .opacity(cell.mark.state == .notMeasured ? 0 : 1)
                .accessibilityHidden(cell.mark.state == .notMeasured)
                .alignmentGuide(.firstTextBaseline) { $0[.bottom] }
        }
        .padding(.vertical, Style.unit)
        .frame(maxWidth: .infinity, minHeight: Style.cell, alignment: .leading)
    }
}

private extension PageField {
    var isNumber: Bool {
        switch self {
        case .delay, .address: true
        case .name, .location, .port: false
        }
    }
}
