// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

@main
struct AnywayAudioApp: App {
    @State private var devices: DevicesModel

    init() {
        let core: RouteCore = FakeCore()
        let changes = CoreChanges()
        core.setObserver(changes)
        _devices = State(initialValue: DevicesModel(core: core, changes: changes))
    }

    var body: some Scene {
        WindowGroup {
            RootView(devices: devices)
        }
    }
}
