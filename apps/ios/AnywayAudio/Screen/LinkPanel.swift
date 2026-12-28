// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The link's panel, slid out from the header's word over the matrix: "3 of 4 live", then each
/// device with its state, the missing first. It lies over the screen and never moves what is
/// under it; the matrix takes no press while it is out (`ScreenModel.linkPanelOpen`). A tap on
/// the word again, a tap outside or a swipe up closes it (on the title while its rows scroll); a
/// sideways swipe on a row is that row's: "Remove", as everywhere on iPhone, asked before it is
/// done. A tap on a row opens the device's page.
struct LinkPanel: View {
    let model: ScreenModel
    /// How far down the screen the panel starts: under the header.
    let top: CGFloat
    /// The height the screen leaves the rows.
    @State private var room: CGFloat = 400
    @State private var titleHeight: CGFloat = Style.target

    var body: some View {
        let s = model.linkSummary
        let gone = model.removableGone
        let rows = model.linkRows
        // A List sizes to nothing of itself: its rows are 44 pt, a reason a footnote line more.
        let rowsHeight = CGFloat(rows.count + (gone.count >= 2 ? 1 : 0)) * Style.target
            + CGFloat(rows.filter { $0.reason != nil }.count) * 18
        let scrolls = rowsHeight > room
        ZStack(alignment: .topTrailing) {
            // Outside the panel: a tap closes it, and reaches nothing under it.
            Color.clear
                .contentShape(Rectangle())
                .onTapGesture { close() }
                .accessibilityHidden(true)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: {
                    room = max($0 - top - Style.margin - titleHeight, Style.target)
                }
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 0) {
                    Text(s.title).smallCaps(weight: .bold)
                        .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
                        .accessibilityAddTraits(.isHeader)
                    Rectangle().fill(Style.ruleColor).frame(height: Style.line)
                }
                .padding(.horizontal, Style.margin)
                .contentShape(Rectangle())
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { titleHeight = $0 }
                .gesture(swipeUp, isEnabled: scrolls)
                List {
                    ForEach(rows) { row in
                        Button { open(row.id) } label: { words(row) }
                            .buttonStyle(.plain)
                            .listRowInsets(EdgeInsets(top: 0, leading: Style.margin, bottom: 0, trailing: Style.margin))
                            .listRowSeparator(.hidden)
                            .listRowBackground(Style.background)
                            .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                                if model.canForget(row.id) {
                                    // No role: a destructive one takes the row away before the question.
                                    Button("Remove") { model.askRemove([row.id]) }.tint(Style.attention)
                                }
                            }
                            .accessibilityActions {
                                if model.canForget(row.id) {
                                    Button("Remove \(CoreRules.shortName(row.name))") { model.askRemove([row.id]) }
                                }
                            }
                    }
                    if gone.count >= 2 {
                        Button { model.askRemove(gone, goneOnly: true) } label: {
                            Text("Remove all not reachable").smallCaps(weight: .bold)
                                .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .listRowInsets(EdgeInsets(top: 0, leading: Style.margin, bottom: 0, trailing: Style.margin))
                        .listRowSeparator(.hidden)
                        .listRowBackground(Style.background)
                    }
                }
                .listStyle(.plain)
                .scrollContentBackground(.hidden)
                .environment(\.defaultMinListRowHeight, Style.target)
                .scrollBounceBehavior(.basedOnSize)
                .frame(height: min(rowsHeight, room))
            }
            .frame(maxWidth: 320, alignment: .leading)
            .background(Style.background)
            .border(Color.primary, width: Style.line)
            .padding(.top, top)
            .padding(.trailing, Style.margin)
            // Up only: a sideways swipe is a row's. While the rows scroll, a swipe up scrolls them,
            // and the title takes the swipe that closes.
            .simultaneousGesture(swipeUp, isEnabled: !scrolls)
            .accessibilityElement(children: .contain)
            .accessibilityAddTraits(.isModal)
            .accessibilityAction(.escape) { close() }
            .transition(.move(edge: .trailing).combined(with: .opacity))
        }
    }

    private var swipeUp: some Gesture {
        DragGesture(minimumDistance: 20).onEnded { g in
            if g.translation.height < -40 && abs(g.translation.width) < abs(g.translation.height) { close() }
        }
    }

    private func words(_ row: LinkRow) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(verbatim: "\(CoreRules.shortName(row.name)) · \(row.words)")
                .foregroundStyle(row.reachable ? Color.primary : Style.attention)
            // Only when it is on another network: the core's words.
            if let reason = row.reason {
                Text(verbatim: reason).font(.footnote).foregroundStyle(Style.mute)
            }
        }
        .frame(maxWidth: .infinity, minHeight: Style.target, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens the device")
    }

    private func open(_ id: String) {
        model.closeLinkPanel()
        model.openDevice(id)
    }

    private func close() {
        withAnimation(.easeOut(duration: 0.2)) { model.closeLinkPanel() }
    }
}
