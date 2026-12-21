// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Testing
@testable import AnywayAudio

/// The browser's bound on resolving: whatever the network advertises, an endpoint is resolved
/// once at a time and only so many at once.
struct ResolveGateTests {
    @Test func anEndpointIsResolvedOnceAtATime() {
        var g = ResolveGate(most: 4)
        let b1 = g.begin("a")
        #expect(b1)
        let b2 = g.begin("a")
        #expect(!b2)
        g.end("a")
        let b3 = g.begin("a")
        #expect(b3)
    }

    @Test func noMoreThanMostAtOnce() {
        var g = ResolveGate(most: 2)
        let b4 = g.begin("a")
        #expect(b4)
        let b5 = g.begin("b")
        #expect(b5)
        let b6 = g.begin("c")
        #expect(!b6)
        g.end("a")
        let b7 = g.begin("c")
        #expect(b7)
        #expect(g.pending.count == 2)
    }

    @Test func theBrowsersBoundIsSixteen() {
        var g = ResolveGate(most: Browser.mostResolving)
        for i in 0..<100 { _ = g.begin("service \(i)") }
        #expect(g.pending.count == 16)
    }
}
