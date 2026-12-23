// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

struct RootView: View {
    let screen: ScreenModel
    let devices: DevicesModel
    let listen: ListenModel

    var body: some View {
        ScreenView(model: screen, devices: devices, listen: listen)
            .tint(.primary)
            .overlay(alignment: .bottomLeading) { FakeContacts() }
    }
}

/// UI tests, with `-fake-core` and `-fake-show-contacts` only: how many times the fake core was
/// asked to connect to an engine, as an element a test can read (a link must connect nothing
/// before the person's word).
private struct FakeContacts: View {
    private let core = FakeCore.shown

    var body: some View {
        if let core {
            TimelineView(.periodic(from: .now, by: 0.25)) { _ in
                Text(verbatim: "contacts \(core.contacts)").font(.system(size: 6)).opacity(0.02)
                    .accessibilityIdentifier("fake-contacts")
            }
        }
    }
}
