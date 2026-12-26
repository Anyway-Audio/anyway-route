// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The logo, the link in a word and the lock, over the page's 2 pt rule.
struct HeaderView: View {
    let model: ScreenModel

    var body: some View {
        VStack(spacing: 0) {
            // One row; at large text the logo has its own, so that it keeps its size, and at the
            // largest the link and the lock too, so that neither leaves the screen.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: Style.unit) {
                    logo
                    Spacer(minLength: 0)
                    link
                    lock
                }
                VStack(alignment: .leading, spacing: 0) {
                    logo
                    HStack(spacing: Style.unit) {
                        link
                        Spacer(minLength: 0)
                        lock
                    }
                }
                VStack(alignment: .leading, spacing: 0) {
                    logo
                    link
                    lock
                }
            }
            .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
            Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
        }
    }

    /// 28 pt high, its width from the drawing's 201.742 by 30.333.
    private var logo: some View {
        Image("Logo")
            .resizable()
            .frame(width: 28 * 201.742 / 30.333, height: 28)
            .accessibilityLabel("Anyway Route")
    }

    /// The link's sign and word: a dot when every device is reachable and answers, a cross in its
    /// place when one is missing or does not (a shape, not a colour). A tap slides out the panel of devices.
    private var link: some View {
        let s = model.linkSummary
        return Button {
            withAnimation(.easeOut(duration: 0.2)) { model.toggleLinkPanel() }
        } label: {
            HStack(spacing: Style.unit) {
                switch s.sign {
                case .dot:
                    Circle().frame(width: Style.unit, height: Style.unit)
                case .cross:
                    Image(systemName: "xmark").font(.system(size: Style.unit, weight: .bold))
                }
                Text(s.header).smallCaps().lineLimit(1).fixedSize()
            }
            .frame(minHeight: Style.target)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(s.rows.isEmpty)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(s.label)
        .accessibilityAddTraits(model.linkPanelOpen ? .isSelected : [])
    }

    /// The lock: a press goes on to the next word (Locked, Edit, TAKE n), held for 0.6 s it is
    /// Direct. It says its mode in a word, not by colour; TAKE is one steady block.
    private var lock: some View {
        let state = model.lockState
        let locked = state.mode == .locked
        return Text(verbatim: state.word)
            .smallCaps(weight: state.planned ? .bold : .regular)
            .fixedSize()
            .foregroundStyle(state.planned ? Style.background : Color.primary)
            .padding(.horizontal, Style.unit)
            // The box grows with the text.
            .frame(minHeight: Style.cell)
            .background(state.planned ? Color.primary : Color.clear)
            .border(Color.primary, width: state.mode == .direct ? 3 : Style.line)
            .opacity(state.off ? 0.4 : 1)
            // Drawn 24 pt high, hit 44 pt high.
            .frame(minHeight: Style.target)
            .contentShape(Rectangle())
            .onTapGesture { model.pressLock() }
            .onLongPressGesture(minimumDuration: 0.6) {
                model.holdLock()
            } onPressingChanged: { down in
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
