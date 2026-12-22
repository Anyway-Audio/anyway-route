// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

@main
struct AnywayAudioApp: App {
    @State private var devices: DevicesModel
    @State private var listen: ListenModel
    @State private var screen: ScreenModel
    private let browser: Browser

    init() {
        // The real core; the fake one with the launch argument -fake-core (screenshots, the
        // Simulator with no network).
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let stateDir = (try? StateDirectory.make(in: support)) ?? support.appendingPathComponent("core")
        let core: RouteCore = UserDefaults.standard.bool(forKey: "fake-core") ? FakeCore() : RustCore(stateDir: stateDir.path)
        let changes = CoreChanges()
        core.setObserver(changes)
        _devices = State(initialValue: DevicesModel(core: core, changes: changes))
        let listen = ListenModel(core: core, changes: changes)
        // Hand checks: `-listen-left <stream>:<channel>` patches the left ear.
        if let argument = UserDefaults.standard.string(forKey: "listen-left"),
           let source = ListenSource(argument: argument) {
            listen.setEar(.left, source)
        }
        _listen = State(initialValue: listen)
        let screen = ScreenModel(core: core, listen: listen, changes: changes)
        // Screenshots and hand checks: `-open-device <id>`.
        if let id = UserDefaults.standard.string(forKey: "open-device") { screen.openDevice(id) }
        // With -fake-core only, `-open-trace left` or `right`: that ear's trace.
        if UserDefaults.standard.bool(forKey: "fake-core"),
           let ear = UserDefaults.standard.string(forKey: "open-trace").flatMap(Ear.init(rawValue:)) {
            screen.showTrace(.listen(ear: ear))
        }
        // With -fake-core only, `-open-problems YES` and `-open-here <id>`: the tree's tools.
        if UserDefaults.standard.bool(forKey: "fake-core") {
            if UserDefaults.standard.bool(forKey: "open-problems") { screen.treeOptions.problemsOnly = true }
            if let id = UserDefaults.standard.string(forKey: "open-here") { screen.treeOptions.fromHere = id }
        }
        _screen = State(initialValue: screen)
        browser = Browser(core: core)
        browser.start()
    }

    var body: some Scene {
        WindowGroup {
            RootView(screen: screen, devices: devices, listen: listen)
                // An engine's code opened from the system camera (anyway://engine?...).
                // Offered only: the screen asks before it connects.
                .onOpenURL { url in devices.offer(code: url.absoluteString) }
        }
    }
}

extension ListenSource {
    /// `<stream>:<channel>`; a stream's id may hold colons of its own.
    init?(argument: String) {
        guard let colon = argument.lastIndex(of: ":"), colon != argument.startIndex,
              let channel = UInt16(argument[argument.index(after: colon)...]) else { return nil }
        self.init(stream: String(argument[..<colon]), channel: channel)
    }
}
