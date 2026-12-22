// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Testing
@testable import AnywayAudio

/// The listen rules, through CoreRules (the core's): the cases its own tests give.
struct ListenPatchTests {
    let a3 = ListenSource(stream: "a", channel: 3)
    let a2 = ListenSource(stream: "a", channel: 2)
    let b1 = ListenSource(stream: "b", channel: 1)

    @Test func setLeavesTheOtherEar() {
        var p = ListenPatch()
        p.set(.left, a3)
        #expect(p == ListenPatch(left: a3, right: nil))
        p.set(.right, b1)
        p.set(.left, a2)
        #expect(p == ListenPatch(left: a2, right: b1))
    }

    @Test func channelZeroIsNoSource() {
        var p = ListenPatch(left: a3, right: b1)
        p.set(.left, ListenSource(stream: "a", channel: 0))
        #expect(p.left == nil)
        #expect(p.right == b1)
    }

    @Test func nilSilencesAnEar() {
        var p = ListenPatch(left: a3, right: b1)
        p.set(.right, nil)
        #expect(p == ListenPatch(left: a3, right: nil))
    }

    @Test func toggleSetsThenClears() {
        var p = ListenPatch(left: a3, right: nil)
        p.toggle(.right, a2)
        #expect(p.right == a2)
        p.toggle(.right, a2)
        #expect(p.right == nil)
        #expect(p.left == a3)
    }

    @Test func toggleReplacesAnotherSource() {
        var p = ListenPatch(left: nil, right: a2)
        p.toggle(.right, b1)
        #expect(p.right == b1)
    }
}
