// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

@main
struct AnywayAudioApp: App {
    @State private var devices: DevicesModel
    @State private var listen: ListenModel
    private let browser: Browser

    init() {
        // The real core; the fake one with the launch argument -fake-core (screenshots, the
        // Simulator with no network).
        let stateDir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("core")
        try? FileManager.default.createDirectory(at: stateDir, withIntermediateDirectories: true)
        let core: RouteCore = UserDefaults.standard.bool(forKey: "fake-core") ? FakeCore() : RustCore(stateDir: stateDir.path)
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
                // An engine's code opened from the system camera (anyway://engine?...).
                .onOpenURL { url in
                    let devices = devices
                    Task { _ = await devices.pair(code: url.absoluteString) }
                }
        }
    }
}
