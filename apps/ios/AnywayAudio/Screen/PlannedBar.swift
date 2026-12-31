// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// While something waits for TAKE, one line at the bottom: the last change (or what is wrong, in
/// red), Cancel and the list.
struct PlannedBar: View {
    let model: ScreenModel
    let problem: String?
    @Environment(\.verticalSizeClass) private var height

    var body: some View {
        let bad = [model.lockState.bad.isEmpty ? nil : model.lockState.bad, problem].compactMap { $0 }.joined(separator: " ")
        VStack(spacing: 0) {
            Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
            HStack(spacing: Style.unit) {
                Text(verbatim: bad.isEmpty ? model.lastSaid : bad)
                    .pageText(weight: .bold)
                    .foregroundStyle(bad.isEmpty ? Color.primary : Style.attention)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                word("Cancel") { model.cancelEdits() }
                word("List \(model.plannedCount)") { model.lockListShown = true }
            }
            .padding(.horizontal, Style.margin)
            .padding(.vertical, height == .compact ? 0 : Style.unit)
            // Turned, drawn lower than its words are touched.
            .frame(height: height == .compact ? 36 : nil)
        }
        .background(Style.background)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("planned-bar")
    }

    private func word(_ words: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(verbatim: words.uppercased()).smallCaps().textCase(nil).fixedSize()
                .frame(minWidth: Style.target, minHeight: Style.target)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(verbatim: words))
    }
}
