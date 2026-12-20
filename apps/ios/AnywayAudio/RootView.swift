// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

struct RootView: View {
    let devices: DevicesModel

    var body: some View {
        TabView {
            Tab("Devices", systemImage: "rectangle.connected.to.line.below") {
                DevicesView(model: devices)
            }
        }
        .tint(.primary)
    }
}
