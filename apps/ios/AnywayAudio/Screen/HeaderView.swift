// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The logo, the link in a word and the lock, over the page's 2 pt rule.
struct HeaderView: View {
    let model: ScreenModel

    var body: some View {
        VStack(spacing: Style.unit) {
            HStack(spacing: Style.unit) {
                Image("Logo")
                    .resizable()
                    .scaledToFit()
                    .frame(height: 28)
                    .accessibilityLabel("Anyway Route")
                Spacer(minLength: 0)
                HStack(spacing: Style.unit) {
                    Circle().frame(width: Style.unit, height: Style.unit).accessibilityHidden(true)
                    Text(model.link).smallCaps().lineLimit(1)
                }
                lock
            }
            Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
        }
    }

    private var lock: some View {
        let locked = model.mode == .locked
        return Button { model.toggleLock() } label: {
            Text(locked ? "Locked" : "Unlocked")
                .smallCaps()
                .fixedSize()
                .padding(.horizontal, Style.unit)
                .frame(height: Style.cell)
                .border(Color.primary, width: Style.line)
                // Drawn 24 pt high, hit 44 pt high.
                .frame(height: Style.target)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(.vertical, -(Style.target - Style.cell) / 2)
        .accessibilityAddTraits(locked ? .isSelected : [])
        .accessibilityHint(locked ? "Locked: a tap looks; unlock to patch" : "Unlocked: a click patches; lock to look")
    }
}
