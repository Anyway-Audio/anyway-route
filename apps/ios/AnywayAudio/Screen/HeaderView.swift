// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The logo, the link in a word and the lock, over the page's 2 pt rule.
/// On a device's page (`page`) the lock is that page's own: Locked or Edit.
struct HeaderView<Middle: View>: View {
    let model: ScreenModel
    var page = false
    /// Said in place of the link's word, with its cross (the start screen).
    var word: String?
    /// What stands between the logo and the link where a phone is turned: the head is one row then.
    @ViewBuilder let middle: Middle
    @Environment(\.verticalSizeClass) private var height
    /// The lock is marked: a field was touched that waits for it.
    @State private var pointed = false
    @State private var held = false

    var body: some View {
        VStack(spacing: 0) {
            // One row; at large text the logo has its own, so that it keeps its size, and at the
            // largest the link and the lock too, so that neither leaves the screen.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: Style.unit) {
                    logo
                    if height == .compact { middle.padding(.leading, Style.unit) }
                    Spacer(minLength: 0)
                    link(long: true)
                    lock
                }
                HStack(spacing: Style.unit) {
                    logo
                    if height == .compact { middle.padding(.leading, Style.unit) }
                    Spacer(minLength: 0)
                    link(long: false)
                    lock
                }
                VStack(alignment: .leading, spacing: 0) {
                    logo
                    HStack(spacing: Style.unit) {
                        link(long: true)
                        Spacer(minLength: 0)
                        lock
                    }
                }
                VStack(alignment: .leading, spacing: 0) {
                    logo
                    if height == .compact { middle }
                    link(long: true)
                    lock
                }
            }
            .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
            Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
        }
    }

    /// 24 pt high, so that the words beside it have room; its width from the drawing's 201.742 by
    /// 30.333.
    private var logo: some View {
        Image("Logo")
            .resizable()
            .frame(width: 24 * 201.742 / 30.333, height: 24)
            .accessibilityLabel("Anyway Route")
    }

    /// The link's sign and word: a dot when every device is reachable and answers, a cross in its
    /// place when one is missing or does not (a shape, not a colour). A tap slides out the panel of devices.
    /// Its word says it too: "Live", or how many of them are: "3 of 4 live" (`long`), "3 of 4".
    private func link(long: Bool) -> some View {
        let s = model.linkSummary
        return Button {
            withAnimation(.easeOut(duration: 0.2)) { model.toggleLinkPanel() }
        } label: {
            HStack(spacing: Style.unit) {
                switch word == nil ? s.sign : .cross {
                case .dot:
                    Circle().frame(width: Style.unit, height: Style.unit)
                case .cross:
                    Image(systemName: "xmark").font(.system(size: Style.unit, weight: .bold))
                }
                Text(word ?? (long || s.short.isEmpty ? s.header : s.short)).smallCaps().lineLimit(1).fixedSize()
            }
            .frame(minHeight: Style.target)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(s.rows.isEmpty)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(word ?? s.label)
        .accessibilityAddTraits(model.linkPanelOpen ? .isSelected : [])
    }

    /// The lock: a press goes on to the next word (Locked, Edit, TAKE n), held for `holdDirect` it
    /// is Direct, and the word uncovers itself meanwhile, as on the page.
    @ViewBuilder
    private var lock: some View {
        if page { pageLock } else { matrixLock }
    }

    /// The lock of a device's page: a press goes from Locked to Edit and back. Marked for a moment
    /// when a field is touched that waits for it: a thick line around it, nothing that moves.
    private var pageLock: some View {
        let state = model.pageLock
        return Button { model.pressPageLock() } label: {
            Text(verbatim: state?.word ?? "")
                .smallCaps()
                .fixedSize()
                .padding(.horizontal, Style.unit)
                .frame(minHeight: Style.cell)
                .background(pointed ? Style.highlight : Color.clear)
                .border(Color.primary, width: pointed ? 3 : Style.line)
                .frame(minHeight: Style.target)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(state?.open == false ? .isSelected : [])
        .task(id: model.lockPointed) {
            guard model.lockPointed > 0, !model.fieldHint.isEmpty else { return }
            pointed = true
            try? await Task.sleep(for: .seconds(1.5))
            pointed = false
        }
    }

    private var matrixLock: some View {
        let state = model.lockState
        let locked = state.mode == .locked
        return LockWord(state: state)
            .overlay { if held, state.mode != .direct, !state.planned { LockFill(over: Style.holdDirect) } }
            // Drawn 24 pt high, hit 44 pt high.
            .frame(minHeight: Style.target)
            .contentShape(Rectangle())
            .onTapGesture { model.pressLock() }
            .onLongPressGesture(minimumDuration: Style.holdDirect) {
                model.holdLock()
            } onPressingChanged: { down in
                held = down
                if down { model.lockTouched() }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(verbatim: state.word))
            .accessibilityAddTraits(locked ? [.isButton, .isSelected] : .isButton)
            .accessibilityHint(hint(state))
            .accessibilityAction { model.pressLock() }
            .accessibilityAction(named: "Direct") { model.holdLock() }
    }

    private func hint(_ state: LockState) -> String {
        if state.off { return state.bad }
        return switch state.mode {
        case .locked: "Locked: a tap looks"
        case .edit, .direct: state.quiet
        }
    }
}

extension HeaderView where Middle == EmptyView {
    init(model: ScreenModel, page: Bool = false, word: String? = nil) {
        self.init(model: model, page: page, word: word) { EmptyView() }
    }
}

/// The lock's word in its box. It says its mode in a word, not by colour. TAKE is one steady block;
/// Direct a thick frame with a gap, its middle on and off once a second, as on the page.
private struct LockWord: View {
    let state: LockState
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        if state.mode == .direct, !still {
            TimelineView(.periodic(from: Date(timeIntervalSinceReferenceDate: 0), by: 0.5)) { t in
                word(filled: Int((t.date.timeIntervalSinceReferenceDate * 2).rounded()).isMultiple(of: 2))
            }
        } else {
            word(filled: state.planned || state.mode == .direct)
        }
    }

    private func word(filled: Bool) -> some View {
        let direct = state.mode == .direct
        return Text(verbatim: state.word)
            .smallCaps(weight: state.planned || direct ? .bold : .regular)
            .fixedSize()
            .foregroundStyle(filled ? Style.background : Color.primary)
            .padding(.horizontal, Style.unit)
            // The box grows with the text.
            .frame(minHeight: Style.cell)
            .background { (filled ? Color.primary : Color.clear).padding(direct ? 4 : 0) }
            .border(Color.primary, width: direct ? 2 : Style.line)
            .opacity(state.off ? 0.4 : 1)
    }
}

/// Held: the word that is coming, uncovered from the left. Not in the first moment, which a tap has
/// too.
private struct LockFill: View {
    let over: Double
    @State private var shown = false
    private let wait = 0.12

    var body: some View {
        Text(verbatim: "Direct")
            .smallCaps(weight: .bold)
            .lineLimit(1)
            .foregroundStyle(Style.background)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color.primary)
            .mask(alignment: .leading) {
                Rectangle().scaleEffect(x: shown ? 1 : 0, anchor: .leading)
            }
            .onAppear {
                withAnimation(.linear(duration: over - wait).delay(wait)) { shown = true }
            }
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}
