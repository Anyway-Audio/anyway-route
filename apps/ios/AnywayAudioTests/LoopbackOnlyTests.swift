// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

/// Debug builds' `-core-loopback-only YES`: the real core held to 127.0.0.1, with no SAP, no
/// search and only devices added by address there. Its absence from Release is
/// scripts/check-release.sh's.
struct LoopbackOnlyTests {
    private func stateDir() -> String {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("held-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.path
    }

    /// The app hosting these tests started its real core held (the scheme's test arguments).
    @Test func theTestHostIsHeld() {
        #expect(LoopbackOnly.asked())
    }

    @Test func theLaunchArgumentIsRead() throws {
        let defaults = try #require(UserDefaults(suiteName: "held-\(UUID().uuidString)"))
        // (Not asked is not shown here: the host's own -core-loopback-only, in the argument
        // domain, is in every UserDefaults of the process.)
        #expect(LoopbackOnly.argument == "core-loopback-only")
        defaults.set(true, forKey: "core-loopback-only")
        #expect(LoopbackOnly.asked(defaults))
    }

    @Test func theCoreStartsOnLoopbackWithNoSap() {
        let held = RustCore.loopbackConfig(stateDir: "/s", info: ["AnywayMulticast": "NO"])
        #expect(held.interface == "127.0.0.1")
        #expect(held.sap == false)
        #expect(held.loopbackOnly == true)
        #expect(held.stateDir == "/s")
        // The app's own start is unchanged: SAP heard, the phone's interface.
        let own = RustCore.config(stateDir: "/s", info: [:])
        #expect(own.interface == nil)
        #expect(own.sap == true)
        #expect(own.loopbackOnly == false)
    }

    @Test func theHeldCoreSearchesNothing() {
        let core = RustCore(stateDir: stateDir(), loopbackOnly: true)
        core.search()
        #expect(!core.isSearching())
        #expect(core.devices().isEmpty)
    }

    @Test func theHeldCoreMirrorsOnlyAddressesOnLoopback() {
        let core = RustCore(stateDir: stateDir(), loopbackOnly: true)
        // Documentation addresses: never reached.
        #expect(core.addAddress(host: "192.0.2.1", port: 65000)?.contains("held to 127.0.0.1") == true)
        core.foundNearby(host: "192.0.2.2", port: 65000, name: "Elsewhere")
        #expect(core.devices().isEmpty)
        #expect(throws: CoreError.self) { try core.askEngine(code: "anyway://engine?a=192.0.2.3") }
        // Nothing listens on port 9 of loopback: listed, not reachable.
        core.addAddress(host: "127.0.0.1", port: 9)
        #expect(core.devices().count == 1)
    }
}
