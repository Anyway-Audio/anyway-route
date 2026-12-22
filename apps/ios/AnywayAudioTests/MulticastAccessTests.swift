// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile
import Foundation
import Testing
@testable import AnywayAudio

/// Whether the app can receive multicast is the build's (MULTICAST_ENTITLEMENT, NO until Apple
/// grants the entitlement), and the core is told it: what a multicast stream not heard is
/// said to be.
struct MulticastAccessTests {
    @Test func theBuildSaysItWithoutTheEntitlement() {
        #expect(Bundle.main.object(forInfoDictionaryKey: "AnywayMulticast") as? String == "NO")
        #expect(RustCore.config(stateDir: "/s", info: Bundle.main.infoDictionary).multicast == false)
    }

    @Test func theFlagIsPassedToTheCore() {
        let on = RustCore.config(stateDir: "/s", info: ["AnywayMulticast": "YES"])
        #expect(on.multicast == true)
        #expect(on.stateDir == "/s")
        #expect(on.interface == nil)
        #expect(RustCore.config(stateDir: "/s", info: ["AnywayMulticast": "NO"]).multicast == false)
        // A build that does not say cannot claim it.
        #expect(RustCore.config(stateDir: "/s", info: [:]).multicast == false)
        #expect(RustCore.config(stateDir: "/s", info: nil).multicast == false)
    }
}
