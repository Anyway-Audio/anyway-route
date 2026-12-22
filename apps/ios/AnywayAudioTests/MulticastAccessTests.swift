// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile
import Foundation
import Testing
@testable import AnywayAudio

/// Whether the app can receive multicast is the build's (MULTICAST_ENTITLEMENT, NO until Apple
/// grants the entitlement), and the core is told it: what a multicast stream not heard is
/// said to be. The Simulator, which does not enforce the entitlement, always can.
struct MulticastAccessTests {
    /// Whichever way the switch is set (it is NO until the grant), the build says YES or NO and
    /// that is what a phone build passes to the core.
    @Test func theBuildsSwitchReachesTheCore() throws {
        let value = try #require(Bundle.main.object(forInfoDictionaryKey: "AnywayMulticast") as? String)
        #expect(value == "YES" || value == "NO")
        let config = RustCore.config(stateDir: "/s", info: Bundle.main.infoDictionary, simulator: false)
        #expect(config.multicast == (value == "YES"))
    }

    @Test func theFlagIsPassedToTheCore() {
        let on = RustCore.config(stateDir: "/s", info: ["AnywayMulticast": "YES"], simulator: false)
        #expect(on.multicast == true)
        #expect(on.stateDir == "/s")
        #expect(on.interface == nil)
        #expect(RustCore.config(stateDir: "/s", info: ["AnywayMulticast": "NO"], simulator: false).multicast == false)
        // A build that does not say cannot claim it.
        #expect(RustCore.config(stateDir: "/s", info: [:], simulator: false).multicast == false)
        #expect(RustCore.config(stateDir: "/s", info: nil, simulator: false).multicast == false)
    }

    /// The Simulator receives multicast with or without the entitlement: a stream not heard
    /// there is not put down to the app.
    @Test func theSimulatorCanReceiveMulticast() {
        #expect(RustCore.config(stateDir: "/s", info: ["AnywayMulticast": "NO"], simulator: true).multicast == true)
        #expect(RustCore.isSimulator)
    }
}
