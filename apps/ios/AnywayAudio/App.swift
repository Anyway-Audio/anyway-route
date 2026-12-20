// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

@main
struct AnywayAudioApp: App {
    @State private var devices: DevicesModel
    @State private var listen: ListenModel
    private let browser: Browser

    init() {
        let core: RouteCore = FakeCore()
        let changes = CoreChanges()
        core.setObserver(changes)
        _devices = State(initialValue: DevicesModel(core: core, changes: changes))
        let listen = ListenModel(core: core, changes: changes)
        if let s = UserDefaults.standard.string(forKey: "listen-stream"),
           let row = listen.streams.first(where: { $0.id == s }) {
            listen.listen(row, channel: 1)
        }
        _listen = State(initialValue: listen)
        browser = Browser(core: core)
        browser.start()
    }

    var body: some Scene {
        WindowGroup {
            RootView(devices: devices, listen: listen)
        }
    }
}
