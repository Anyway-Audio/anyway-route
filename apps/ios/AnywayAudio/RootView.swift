// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

struct RootView: View {
    let devices: DevicesModel
    let listen: ListenModel
    /// Opened at launch with `-open-tab <n>` (screenshots and hand checks).
    @State private var tab = UserDefaults.standard.integer(forKey: "open-tab")

    var body: some View {
        TabView(selection: $tab) {
            Tab("Devices", systemImage: "rectangle.connected.to.line.below", value: 0) {
                DevicesView(model: devices)
            }
            Tab("Streams", systemImage: "waveform", value: 1) {
                StreamsView(model: listen)
            }
            Tab("Listening", systemImage: "headphones", value: 2) {
                ListeningView(model: listen)
            }
        }
        .tint(.primary)
    }
}
