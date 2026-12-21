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
        // "c" waited its turn: letting "a" go hands it on.
        let next = g.end("a")
        #expect(next == "c")
        #expect(g.pending == ["b", "c"])
    }

    @Test func theBrowsersBoundIsSixteen() {
        var g = ResolveGate(most: Browser.mostResolving)
        for i in 0..<100 { _ = g.begin("service \(i)") }
        #expect(g.pending.count == 16)
    }

    /// One past the bound waits its turn instead of being dropped, and starts when a slot is
    /// let go; a repeat of one waiting is kept once.
    @Test func onePastTheBoundWaitsItsTurn() {
        var g = ResolveGate(most: 1)
        let a = g.begin("a")
        let b = g.begin("b")
        let b2 = g.begin("b")
        #expect(a && !b && !b2)
        #expect(g.waiting == ["b"])
        let next = g.end("a")
        #expect(next == "b")
        #expect(g.pending == ["b"])
        #expect(g.waiting.isEmpty)
    }

    @Test func theWaitingAreBoundedToo() {
        var g = ResolveGate(most: 1)
        for i in 0..<1000 { _ = g.begin("s\(i)") }
        #expect(g.waiting.count == ResolveGate.mostWaiting)
    }
}
