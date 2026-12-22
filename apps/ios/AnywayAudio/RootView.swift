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
    }
}
