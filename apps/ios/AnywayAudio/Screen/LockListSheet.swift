// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The list of what waits for TAKE, or of how the last one went: the core's lines and words.
struct LockListSheet: View {
    let model: ScreenModel

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                HStack {
                    Text(verbatim: model.lockList?.title ?? "").smallCaps(weight: .bold)
                        .accessibilityAddTraits(.isHeader)
                    Spacer()
                    if model.lockState.planned { button("Cancel") { model.cancelEdits() } }
                    button("Close") { model.lockListShown = false }
                }
                Rectangle().fill(Style.ruleColor).frame(height: Style.rule)
                if let list = model.lockList {
                    // What failed comes first, and "Plan again" right under it.
                    let failed = list.steps.lastIndex { !$0.red.isEmpty }
                    if !list.sub.isEmpty {
                        if failed != nil, !model.lockState.planned {
                            Text(verbatim: list.sub).font(.title.bold()).padding(.vertical, Style.unit * 2)
                        } else {
                            Text(verbatim: list.sub).pageText().foregroundStyle(Style.mute).padding(.vertical, Style.unit)
                        }
                    }
                    ForEach(Array(list.steps.enumerated()), id: \.offset) { n, step in
                        if n == 0 || list.steps[n - 1].heading != step.heading {
                            Text(verbatim: step.heading).smallCaps().foregroundStyle(Style.mute)
                                .frame(minHeight: Style.cell, alignment: .leading)
                                .padding(.top, Style.unit)
                                .accessibilityAddTraits(.isHeader)
                        }
                        line(n, step)
                        Rectangle().fill(Style.lineColor).frame(height: Style.line)
                        if n == failed, !list.again.isEmpty { planAgain(list.again) }
                    }
                    if failed == nil, !list.again.isEmpty { planAgain(list.again) }
                }
            }
            .padding(.horizontal, Style.margin)
            .padding(.top, Style.unit)
        }
        .buttonStyle(.plain)
    }

    private func planAgain(_ word: String) -> some View {
        Button { model.planAgain() } label: {
            Text(verbatim: word.uppercased()).smallCaps(weight: .bold).textCase(nil)
                .foregroundStyle(Style.background)
                .frame(maxWidth: .infinity, minHeight: 48)
                .background(Color.primary)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(Text(verbatim: word))
        .padding(.vertical, Style.unit * 2)
    }

    private func button(_ word: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(verbatim: word).smallCaps().frame(minWidth: Style.target, minHeight: Style.target)
                .contentShape(Rectangle())
        }
    }

    private func line(_ n: Int, _ step: LockList.Step) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Style.unit) {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: [step.out, step.what].filter { !$0.isEmpty }.joined(separator: " ← ")).pageText(weight: .bold)
                if !step.red.isEmpty { Text(verbatim: step.red).pageText().foregroundStyle(Style.attention) }
                // Under what failed, what follows from it is red too.
                if !step.after.isEmpty {
                    Text(verbatim: step.after).pageText()
                        .foregroundStyle(step.red.isEmpty ? Style.mute : Style.attention)
                }
                if !step.also.isEmpty { Text(verbatim: step.also).pageText() }
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 0)
            if !step.cancel.isEmpty {
                button("Drop") { model.dropEdit(n) }.accessibilityLabel(Text(verbatim: step.cancel))
            }
        }
        .padding(.vertical, Style.unit)
        .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
    }
}
