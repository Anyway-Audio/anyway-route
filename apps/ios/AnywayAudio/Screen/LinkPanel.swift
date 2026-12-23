// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The link's panel, slid out from the header's word over the matrix: "3 of 4 live", then each
/// device with its state, the missing first. It lies over the screen and never moves what is
/// under it; the matrix takes no press while it is out (`ScreenModel.linkPanelOpen`). A tap on
/// the word again, a tap outside or a swipe closes it.
struct LinkPanel: View {
    let model: ScreenModel
    /// How far down the screen the panel starts: under the header.
    let top: CGFloat

    var body: some View {
        let s = model.linkSummary
        ZStack(alignment: .topTrailing) {
            // Outside the panel: a tap closes it, and reaches nothing under it.
            Color.clear
                .contentShape(Rectangle())
                .onTapGesture { close() }
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 0) {
                Text(s.title).smallCaps(weight: .bold)
                    .frame(minHeight: Style.target, alignment: .leading)
                    .accessibilityAddTraits(.isHeader)
                Rectangle().fill(Style.ruleColor).frame(height: Style.line)
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(model.linkRows) { row in
                            VStack(alignment: .leading, spacing: 0) {
                                Text(verbatim: "\(CoreRules.shortName(row.name)) · \(row.words)")
                                    .foregroundStyle(row.reachable ? Color.primary : Style.attention)
                                // Only when the rule keeps it away: the core's words.
                                // The address with the name: a name is the device's to claim.
                                if let address = row.address, row.add != nil {
                                    Text(verbatim: address).font(.footnote.monospacedDigit()).foregroundStyle(Style.mute)
                                }
                                if let reason = row.reason {
                                    Text(verbatim: reason).font(.footnote).foregroundStyle(Style.mute)
                                }
                            }
                            .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
                            .accessibilityElement(children: .combine)
                            // Not the person's own: one tap makes it theirs, on any network.
                            if let add = row.add {
                                Button { Task { await model.askAddAsMine(row) } } label: {
                                    VStack(alignment: .leading, spacing: 0) {
                                        Text(verbatim: add).smallCaps(weight: .bold)
                                        if let line = row.addLine {
                                            Text(verbatim: line).font(.footnote).foregroundStyle(Style.mute)
                                        }
                                    }
                                    .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                                .accessibilityElement(children: .combine)
                                .accessibilityLabel(Text(verbatim: "\(add), \(CoreRules.shortName(row.name))"))
                                .accessibilityHint(Text(verbatim: row.addLine ?? ""))
                            }
                        }
                    }
                }
                .scrollBounceBehavior(.basedOnSize)
            }
            .padding(.horizontal, Style.margin)
            .frame(maxWidth: 320, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
            .background(Style.background)
            .border(Color.primary, width: Style.line)
            .padding(.top, top)
            .padding(.trailing, Style.margin)
            .gesture(DragGesture(minimumDistance: 20).onEnded { g in
                if abs(g.translation.width) > 40 || g.translation.height < -40 { close() }
            })
            .accessibilityElement(children: .contain)
            .accessibilityAddTraits(.isModal)
            .accessibilityAction(.escape) { close() }
            // Asked before it is done, naming the device and its address, as pairing does; the
            // device is the one asked about, whatever the rows do meanwhile.
            .alert(
                // A fixed title: nothing the device names goes in it.
                Text(verbatim: model.addAsk.map { "\($0.add)?" } ?? ""),
                isPresented: Binding(get: { model.addAsk != nil }, set: { if !$0 { model.cancelAddAsMine() } }),
                presenting: model.addAsk
            ) { ask in
                // The question this button was made for: the alert's closing may clear
                // `addAsk` before the tap acts.
                Button(ask.add) { Task { await model.confirmAddAsMine(ask) } }
                Button("Cancel", role: .cancel) { model.cancelAddAsMine() }
            } message: { ask in
                Text(verbatim: model.lines(of: ask).joined(separator: "\n"))
            }
            .transition(.move(edge: .trailing).combined(with: .opacity))
        }
    }

    private func close() {
        withAnimation(.easeOut(duration: 0.2)) { model.closeLinkPanel() }
    }
}
