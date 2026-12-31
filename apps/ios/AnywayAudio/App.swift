// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

@main
struct AnywayAudioApp: App {
    @State private var devices: DevicesModel
    @State private var listen: ListenModel
    @State private var screen: ScreenModel
    private let browser: Browser
    private let path = PathSignal()

    init() {
        // The real core; the fake one with the launch argument -fake-core (screenshots, the
        // Simulator with no network).
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        // Made by the core: a folder not there yet tells it that this is the first start of all.
        let stateDir = StateDirectory.path(in: support)
        // Debug builds: -core-loopback-only YES holds the real core to 127.0.0.1 (LoopbackOnly),
        // with a state folder of its own; the Simulator never runs the real core without it.
        #if DEBUG
        let loopbackOnly = LoopbackOnly.asked()
        #else
        let loopbackOnly = false
        #endif
        let core: RouteCore
        if UserDefaults.standard.bool(forKey: "fake-core") {
            core = FakeCore()
        } else if loopbackOnly {
            #if DEBUG
            core = RustCore(stateDir: stateDir.appendingPathComponent("loopback-only").path, loopbackOnly: true)
            #else
            core = RustCore(stateDir: stateDir.path)
            #endif
        } else {
            core = RustCore(stateDir: stateDir.path)
        }
        if core is RustCore { _ = try? StateDirectory.make(in: support) }
        // UI tests: the fake engine refuses its first acts.
        (core as? FakeCore)?.refuseActs = UserDefaults.standard.integer(forKey: "fake-refuse-acts")
        if UserDefaults.standard.bool(forKey: "fake-show-contacts") { FakeCore.shown = core as? FakeCore }
        // UI tests: the engine a code leads to answers by this name.
        if let name = UserDefaults.standard.string(forKey: "fake-answer-as") { (core as? FakeCore)?.answerAs = name }
        // UI tests: saved devices that do not answer, for the link panel's Remove.
        let gone = UserDefaults.standard.integer(forKey: "fake-gone")
        if gone > 0 { (core as? FakeCore)?.addGone(gone) }
        // UI tests: the start screen.
        if UserDefaults.standard.bool(forKey: "fake-empty") { (core as? FakeCore)?.forgetAll() }
        if UserDefaults.standard.bool(forKey: "fake-refused-take") { (core as? FakeCore)?.refusedTake = true }
        if UserDefaults.standard.bool(forKey: "fake-alerts") { (core as? FakeCore)?.picturedAlerts = true }
        if UserDefaults.standard.bool(forKey: "fake-long-page") { (core as? FakeCore)?.longPage = true }
        let changes = CoreChanges()
        core.setObserver(changes)
        let found = DevicesModel(core: core, changes: changes)
        if core is FakeCore {
            found.accessDenied = UserDefaults.standard.bool(forKey: "fake-denied")
            found.network = LocalNetwork.words(kind: .wifi, address: "192.0.2.23")
        }
        _devices = State(initialValue: found)
        let listen = ListenModel(core: core, changes: changes)
        // Hand checks: `-listen-left <stream>:<channel>` patches the left ear.
        if let argument = UserDefaults.standard.string(forKey: "listen-left"),
           let source = ListenSource(argument: argument) {
            listen.setEar(.left, source)
        }
        _listen = State(initialValue: listen)
        let screen = ScreenModel(core: core, listen: listen, changes: changes)
        // Screenshots and hand checks, with -fake-core only: none acts on a real system.
        if UserDefaults.standard.bool(forKey: "fake-core") {
            screen.openStates(UserDefaults.standard, listen: listen)
        }
        _screen = State(initialValue: screen)
        browser = Browser(core: core)
        // Held to loopback: no Bonjour browse and no search on a network change.
        if !loopbackOnly {
            let held = _devices.wrappedValue
            if !(core is FakeCore) { browser.access = { denied in Task { @MainActor in held.accessDenied = denied } } }
            // The fake's refusal comes back when asked anew, as a real one does.
            let fakeRefuses = core is FakeCore && UserDefaults.standard.bool(forKey: "fake-denied")
            held.browseAgain = { [browser] in
                browser.restart()
                if fakeRefuses { Task { @MainActor in held.accessDenied = true } }
            }
            browser.start()
            // A new network: while no engine answers, the phone looks again (engines found
            // there before are not kept).
            let devices = _devices.wrappedValue
            // The fake's network is made up: pictures say no real address.
            let real = !(core is FakeCore)
            path.start({ devices.networkChanged() }, network: { if real { devices.network = $0 } })
        }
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

extension ScreenModel {
    /// The states the launch arguments ask for (`-open-view` and `-open-lock` are the model's
    /// own, `-open-typed` and `-open-submit` the device page's):
    /// - `-open-device <id>`: that device's page;
    /// - `-open-problems YES` and `-open-here <id>`: the tree's tools;
    /// - `-open-link YES`: the link's panel;
    /// - `-open-callout <input>-<ear>`, as `vox-left`: a finger held on that crossing;
    /// - `-open-press <input>-<device>`, as `vox-lobby`: a tap on that crossing of the device's first
    ///   output;
    /// - `-open-trace listen-left` (or `left`): that ear's trace, with the ear listening to
    ///   what the sample system patches to it, so that there is something measured.
    fileprivate func openStates(_ arguments: UserDefaults, listen: ListenModel) {
        if let id = arguments.string(forKey: "open-device") { openDevice(id) }
        if arguments.bool(forKey: "open-problems") { treeOptions.problemsOnly = true }
        if arguments.bool(forKey: "open-link") { openLinkPanel() }
        if let id = arguments.string(forKey: "open-here") { treeOptions.fromHere = id }
        if let words = arguments.string(forKey: "open-callout")?.split(separator: "-"), words.count == 2,
           let ear = Ear(rawValue: String(words[1])), let col = column(of: ear),
           let row = data.matrix()?.sends.lazy.flatMap(\.devices).flatMap(\.groups).flatMap(\.channels)
               .first(where: { $0.input.lowercased() == words[0] }) {
            press(row: row.key, col: col)
        }
        if let words = arguments.string(forKey: "open-press")?.split(separator: "-"), words.count == 2,
           let col = data.matrix()?.receives.lazy.flatMap(\.devices).first(where: { $0.key == words[1] })?
               .blocks.first?.channels.first,
           let row = data.matrix()?.sends.lazy.flatMap(\.devices).flatMap(\.groups).flatMap(\.channels)
               .first(where: { $0.input.lowercased() == words[0] }) {
            tap(row: row.key, col: col.key)
        }
        if let word = arguments.string(forKey: "open-trace"),
           let ear = Ear(rawValue: String(word.trimmingPrefix("listen-"))) {
            if let col = column(of: ear),
               let row = data.matrix()?.routes.first(where: { $0.value[col] != nil })?.key,
               case .listen(_, let source) = data.tap(.direct, .cell(row: row, col: col)) {
                listen.setEar(ear, source)
            }
            showTrace(.listen(ear: ear))
        }
    }

    /// The key of that ear's Listen column.
    private func column(of ear: Ear) -> String? {
        data.matrix()?.receives.lazy.flatMap(\.devices).flatMap(\.blocks).flatMap(\.channels)
            .first { $0.target == .listen(ear: ear) }?.key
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
