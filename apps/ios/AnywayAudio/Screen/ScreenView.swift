// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The app's one screen: the header, Matrix, Tree or Clock, the Alerts sheet and the Devices menu; the
/// device pages are pushed over it.
struct ScreenView: View {
    @Bindable var model: ScreenModel
    let devices: DevicesModel
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.verticalSizeClass) private var heightClass
    let listen: ListenModel
    /// The screen's height within its safe area: the trace's sheet starts 208 pt down.
    @State private var height: CGFloat = 0
    @State private var adding = false
    @State private var scanning = false
    @State private var connecting = false
    @State private var licence = false
    /// The header's height, so that the link's panel starts under it.
    @State private var headerHeight: CGFloat = 0

    var body: some View {
        NavigationStack(path: $model.devicePath) {
            VStack(alignment: .leading, spacing: 0) {
                // Turned, the phone has little height: the switches stand in the head's one row. The
                // matrix below is the same view either way: its place in the scroll stays.
                HeaderView(model: model, word: devices.startWord ?? (devices.noneKnown ? model.linkSummary.header : nil)) {
                    if !devices.noneKnown {
                        HStack(spacing: Style.unit * 2) {
                            paneButtons
                            endButtons
                        }
                        .buttonStyle(.plain)
                    }
                }
                    .onGeometryChange(for: CGFloat.self) { $0.frame(in: .global).maxY } action: { headerHeight = $0 }
                if devices.noneKnown {
                    StartView(devices: devices, scan: { scanning = true }, add: { adding = true },
                              licences: { licence = true })
                        .accessibilityHidden(model.linkPanelOpen)
                } else {
                    // Over the matrix they lie on the grid and scroll away with its head.
                    if model.pane != .matrix {
                        if heightClass != .compact { switches.padding(.top, Style.unit) }
                        // The Listen page has nothing to say here, unless something waits or failed.
                        if model.pane != .listen || statusStays { status }
                    }
                    pane.accessibilityHidden(model.linkPanelOpen)
                }
                // While something waits for TAKE: one line under everything.
                if planned {
                    PlannedBar(model: model, problem: model.problem ?? devices.lastProblem)
                        .padding(.horizontal, -Style.margin)
                }
            }
            // Turned, there is little height: that line lies where the home indicator is.
            .ignoresSafeArea(.container, edges: planned && heightClass == .compact ? .bottom : [])
            .padding(.horizontal, Style.margin)
            // With the header's 44 pt row, the logo sits 16 pt down, as on the page.
            .padding(.top, heightClass == .compact ? 0 : Style.unit)
            // The link's panel lies over the screen: an overlay, so nothing under it moves.
            .overlay(alignment: .topTrailing) {
                if model.linkPanelOpen {
                    GeometryReader { g in
                        LinkPanel(model: model, top: max(headerHeight - g.frame(in: .global).minY, 0))
                    }
                }
            }
            .toolbar(.hidden, for: .navigationBar)
            // (At the start too: the system's permission question leaves the scene inactive.)
            .onChange(of: scenePhase, initial: true) { _, phase in devices.sceneActive(phase == .active) }
            // A call or the notification centre came over the screen: no finger press goes on.
            .onChange(of: scenePhase) { _, phase in
                if phase != .active { model.touchesLost() }
                // Home or another app: a Direct that was held ends (only then, not at .inactive).
                if phase == .background { model.wentToBackground() }
                // Engines found are not kept: while none answers, look again on coming back.
                if phase == .active { devices.cameToFront(); model.cameToFront() }
            }
            // How long a device is waited for, and when it locks, move with nothing else to draw.
            .task(id: model.mode == .locked) {
                while !Task.isCancelled, model.mode != .locked {
                    try? await Task.sleep(for: .seconds(1))
                    if !Task.isCancelled { model.lockBeat() }
                }
            }
            .navigationDestination(for: String.self) { id in
                DevicePageView(model: model, id: id)
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
        .sheet(item: traced) { _ in
            TraceSheet(model: model, listen: listen)
                .presentationDetents([.height(max(height - 208, 208)), .large])
                .presentationDragIndicator(.hidden)
                .presentationCornerRadius(0)
                .presentationBackground(Style.background)
        }
        .sheet(isPresented: $model.alertsShown, onDismiss: { model.reportShown = false }) {
            if model.reportShown { ReportPage(model: model) } else { AlertsSheet(model: model) }
        }
        .sheet(isPresented: $model.lockListShown) { LockListSheet(model: model) }
        // At the side on iPad and Mac; a sheet on the phone.
        .inspector(isPresented: Binding(get: { model.sets != nil }, set: { if !$0 { model.closeSets() } })) {
            if let sets = model.sets {
                SetsSheet(model: model, sets: sets)
                    .presentationBackground(Style.background)
                    .presentationCornerRadius(0)
            }
        }
        .sheet(isPresented: $scanning) { ScanCodeView(model: devices) }
        .sheet(isPresented: $adding) { AddAddressView(model: devices) }
        .sheet(isPresented: $licence) { LicenceView() }
        .alert(
            // A fixed title (any link can open it): the name the code claims is in the message.
            Text(verbatim: DevicesModel.connectTitle),
            // The alert's own state: a question about what answered is raised only once this
            // one has gone (iOS drops an alert raised while another closes).
            isPresented: Binding(get: { devices.questionUp }, set: { devices.questionUp = $0 }),
            presenting: devices.offered
        ) { shown in
            Button("Connect") {
                connecting = true
                Task { _ = await devices.connect(shown); connecting = false }
            }
            Button("Cancel", role: .cancel) { devices.declineOffered() }
        } message: { o in
            Text(verbatim: devices.connectLines(o).joined(separator: "\n"))
        }
        // "Remove", from a device's page or the link's panel: asked before it is done, naming the
        // device as the core showed it; the button holds the question it was made for (the alert's
        // closing may clear it first).
        .alert(
            Text(verbatim: model.trustAsk?.title ?? ""),
            isPresented: Binding(get: { model.trustAsk != nil }, set: { if !$0 { model.cancelTrust() } }),
            presenting: model.trustAsk
        ) { ask in
            Button(ask.button, role: .destructive) { model.confirmTrust(ask) }
            Button("Cancel", role: .cancel) { model.cancelTrust() }
        } message: { ask in
            Text(verbatim: ask.message)
        }
        // No question is raised over a sheet or another question: it waits until they have gone.
        .onChange(of: covered, initial: true) { _, c in
            devices.covered = c
            model.covered = c
        }
        .task {
            // Bonjour first; with nothing reachable after a few seconds (a network that
            // does not carry it to the phone), the phone looks itself.
            try? await Task.sleep(for: .seconds(4))
            devices.searchIfNothingReachable()
        }
    }

    private var planned: Bool { model.lockState.planned && !devices.noneKnown }

    /// A sheet or another question is on screen.
    private var covered: Bool {
        model.alertsShown || model.lockListShown || model.sets != nil || scanning || adding || licence || model.traced != nil || model.trustAsk != nil
    }

    private var traced: Binding<TraceShown?> {
        Binding(get: { model.traced.map { TraceShown(from: $0) } }, set: { if $0 == nil { model.closeTrace() } })
    }

    /// One row; at large text two, and at the largest a word a line, so that none leaves the
    /// screen.
    private var switches: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Style.unit * 2) {
                paneButtons
                Spacer(minLength: 0)
                endButtons
            }
            // With Listen and the clock the words are many: closer before a second row.
            HStack(spacing: Style.unit) {
                paneButtons
                Spacer(minLength: 0)
                endButtons
            }
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: Style.unit * 2) { paneButtons }
                HStack(spacing: Style.unit * 2) { endButtons }
            }
            VStack(alignment: .leading, spacing: 0) {
                paneButtons
                endButtons
            }
        }
        .buttonStyle(.plain)
        .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
    }

    @ViewBuilder
    private var paneButtons: some View {
        paneButton("Listen", .listen)
        paneButton("Matrix", .matrix)
        paneButton("Tree", .tree)
        if let page = model.clockPage { paneButton(page.headings.page, .clock) }
    }

    /// Alerts and Devices.
    @ViewBuilder
    private var endButtons: some View {
        Button { model.alertsShown = true } label: {
            HStack(spacing: Style.unit / 2) {
                Text("Alerts").foregroundStyle(Style.mute)
                if !model.alerts.isEmpty {
                    Text("\(model.alerts.count)").foregroundStyle(Style.attention)
                }
            }
            .switchWord()
        }
        if devices.searching || connecting {
            ProgressView().accessibilityLabel(connecting ? "Connecting" : "Searching")
        }
        devicesMenu
    }

    private func paneButton(_ word: String, _ pane: Pane) -> some View {
        let current = model.pane == pane
        return Button { model.pane = pane } label: {
            Text(word)
                .foregroundStyle(current ? Color.primary : Style.mute)
                .switchWord(weight: current ? .bold : .regular)
        }
        .accessibilityAddTraits(current ? .isSelected : [])
    }

    private var devicesMenu: some View {
        Menu {
            if devices.searching {
                Button("Searching the network…") {}.disabled(true)
            } else {
                Button("Search the network", systemImage: "magnifyingglass") { devices.search() }
            }
            Button("Scan engine code", systemImage: "qrcode.viewfinder") { scanning = true }
            Button("Add by address", systemImage: "plus") { adding = true }
            Section("Devices") {
                ForEach(devices.rows) { row in
                    // A menu draws no colours of its own: the destructive role is its red.
                    Button(role: row.reachable ? nil : .destructive) {
                        model.openDevice(row.id)
                    } label: {
                        Text(row.displayName)
                        if !row.reachable { Text("unreachable") } else if let old = row.old { Text(verbatim: old) }
                    }
                }
                // Below the last device: how many the engines found are not followed.
                if let note = devices.note {
                    Text(note).foregroundStyle(.secondary)
                }
                // After an address was typed: why it was not added (the core's line).
                if let added = devices.addedLine {
                    Text(added).foregroundStyle(.secondary)
                        .onDisappear { devices.menuLeft() }
                }
            }
            Section {
                Button("Licence", systemImage: "doc.plaintext") { licence = true }
            }
        } label: {
            Text("Devices").foregroundStyle(Style.mute).switchWord()
        }
    }

    /// The status line says something that is never scrolled out of sight: what waits for TAKE, a
    /// refusal, or that each press switches at once.
    private var statusStays: Bool {
        let lock = model.lockState
        return lock.failed || lock.mode == .direct || !lock.bad.isEmpty
            || model.problem != nil || devices.lastProblem != nil
    }

    /// The page's status line: what the last act said, and why one failed (a Connect too). Its
    /// height never changes with what it says, so a line said never slides the grid under a finger
    /// aiming at it; what the core says fits in it whole. The whole of it is read by VoiceOver.
    private var status: some View {
        let lock = model.lockState
        let problems = [lock.bad.isEmpty ? nil : lock.bad, model.problem, devices.lastProblem].compactMap { $0 }
        // What the lock says by itself only when nothing else is said, and then how to begin; but in
        // Direct always, over the rest: that each press switches at once is never out of sight.
        let quiet = lock.quiet.isEmpty ? lock.hint : lock.quiet
        let red = problems.joined(separator: " ")
        let low = heightClass == .compact
        let told = red.isEmpty ? model.lastSaid : red
        // Turned, there is one line: a refusal has it whole, and the lock itself blinks.
        let direct = lock.mode == .direct && !told.isEmpty && !(low && !red.isEmpty)
        let over = direct ? quiet + (low ? " " : "\n") : ""
        let said = told.isEmpty ? quiet : over + model.lastSaid
        return HStack(spacing: Style.unit) {
            // A refusal has the whole room: a sentence cut off helps nobody.
            Text("\(Text(verbatim: red.isEmpty ? said : over).foregroundStyle(Style.mute))\(Text(verbatim: red).foregroundStyle(Style.attention))")
                .lineLimit(low ? 1 : 3, reservesSpace: true)
                .minimumScaleFactor(0.8)
                .pageText()
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(([said] + problems).filter { !$0.isEmpty }.joined(separator: ". "))
                .accessibilityHidden(lock.planned || said.isEmpty && problems.isEmpty)
                // What waits is said at the bottom: the line keeps its room, so nothing moves.
                .opacity(lock.planned ? 0 : 1)
            // Beside the lines, whose height is kept: they come and go and move nothing.
            if lock.failed, !lock.planned { statusButton("List") { model.lockListShown = true } }
            if model.undoOffered { statusButton("Undo") { model.undo() } }
            if model.pane == .matrix { statusButton("Sets") { model.openSets() } }
        }
        .padding(.vertical, low ? Style.unit / 2 : Style.unit)
        .fixedSize(horizontal: false, vertical: true)
        // A button's touch reaches over the grid's top edge.
        .zIndex(1)
    }

    /// 44 pt to touch, but no higher in the line than nothing: turned, the line is one text line
    /// high, and the button stands over its edges (the line lies over the grid for that). Build 3's
    /// button took all the height it was offered, and the line with it a share of the grid's.
    private func statusButton(_ word: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(word).smallCaps().fixedSize()
                .frame(minWidth: Style.target, minHeight: Style.target)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .fixedSize()
        .frame(height: 0)
    }

    /// The grid, or the tree.
    @ViewBuilder
    private var pane: some View {
        switch model.pane {
        case .listen:
            ListenView(model: model)
        case .matrix:
            // To the screen's right edge, as the mockup's.
            MatrixGrid(model: model,
                       switches: AnyView(Group {
                           if heightClass != .compact {
                               switches.padding(.top, Style.unit).padding(.trailing, Style.margin)
                           }
                       }),
                       status: AnyView(status.padding(.trailing, Style.margin)),
                       statusStays: statusStays)
                .padding(.trailing, -Style.margin)
        case .tree:
            TreeView(model: model).padding(.top, Style.unit)
        case .clock:
            ClockView(model: model).padding(.top, Style.unit)
        }
    }
}

extension Style {
    /// An alert's level, as the page colours it: red only for a failure.
    static func levelColor(_ level: String) -> Color { level == "fail" ? attention : mute }
}

private extension View {
    /// A word of the switch row: small capitals, 44 pt to hit.
    func switchWord(weight: Font.Weight = .regular) -> some View {
        smallCaps(weight: weight)
            .lineLimit(1)
            .fixedSize()
            .frame(minWidth: Style.target, minHeight: Style.target)
            .contentShape(Rectangle())
    }
}

/// Every alert, in the core's order: the fault, where and since when, what is known, and its
/// button.
private struct AlertsSheet: View {
    let model: ScreenModel

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                HStack {
                    Text(verbatim: model.alerts.isEmpty ? "ALERTS" : "ALERTS \(model.alerts.count)")
                        .smallCaps(weight: .bold).textCase(nil).accessibilityAddTraits(.isHeader)
                    Spacer()
                    Button { model.alertsShown = false } label: {
                        Text("Close").smallCaps().frame(minWidth: Style.target, minHeight: Style.target)
                            .contentShape(Rectangle())
                    }
                }
                Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
                if model.alerts.isEmpty {
                    Text("—").pageText().foregroundStyle(Style.mute).padding(.vertical, Style.unit)
                }
                ForEach(Array(model.alerts.enumerated()), id: \.offset) { _, alert in
                    row(alert)
                    Rectangle().fill(Style.lineColor).frame(height: Style.line)
                }
                Text("Alerts clear when the fault ends.").pageText().foregroundStyle(Style.mute)
                    .padding(.vertical, Style.unit * 2)
                Button { model.reportShown = true } label: { Text("Report").boxed() }
            }
            .padding(.horizontal, Style.margin)
            .padding(.top, Style.unit)
        }
        .buttonStyle(.plain)
    }

    private func row(_ alert: AlertItem) -> some View {
        VStack(alignment: .leading, spacing: Style.unit / 2) {
            Text(verbatim: alert.title ?? alert.about).font(.title3.bold())
                .foregroundStyle(alert.level == "fail" ? Style.levelColor(alert.level) : Color.primary)
            Text(verbatim: alert.place()).pageText().foregroundStyle(Style.mute)
            if !alert.known.isEmpty { Text(verbatim: alert.known).pageText().foregroundStyle(Style.mute) }
            Button { model.openAlert(alert) } label: {
                Text(verbatim: (alert.press ?? "Details").uppercased()).smallCaps().textCase(nil)
                    .padding(.horizontal, Style.unit * 2)
                    .frame(minHeight: Style.cell + Style.unit)
                    .border(Color.primary, width: Style.line)
                    .frame(minHeight: Style.target)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel(Text(verbatim: alert.press ?? "Details"))
        }
        .padding(.vertical, Style.unit * 2)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
