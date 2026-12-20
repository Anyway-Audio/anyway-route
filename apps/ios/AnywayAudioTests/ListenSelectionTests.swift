// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Testing
@testable import AnywayAudio

struct ListenSelectionTests {
    @Test func startsDualMono() {
        let s = ListenSelection(first: 3)
        #expect(s.channels == [3])
        #expect(s.isDualMono)
    }

    @Test func secondMakesStereo() {
        var s = ListenSelection(first: 3)
        s.add(4)
        #expect(s.channels == [3, 4])
        #expect(!s.isDualMono)
    }

    @Test func thirdReplacesSecond() {
        var s = ListenSelection(first: 3)
        s.add(4)
        s.add(7)
        #expect(s.channels == [3, 7])
    }

    @Test func sameAsFirstIgnored() {
        var s = ListenSelection(first: 3)
        s.add(3)
        #expect(s.channels == [3])
        #expect(s.isDualMono)
    }

    @Test func removeSecondBackToDualMono() {
        var s = ListenSelection(first: 3)
        s.add(4)
        s.removeSecond()
        #expect(s.channels == [3])
        #expect(s.isDualMono)
    }

    /// The core's rules, which the app no longer holds: no channel 0, no repeat.
    @Test func theCoresRulesForOddInput() {
        #expect(ListenSelection(first: 0).channels.isEmpty)
        var s = ListenSelection(first: 0)
        s.add(4)
        #expect(s.channels == [4])
        s.add(0)
        #expect(s.channels == [4])
        #expect(CoreRules.listenValid([4], channelCount: 4))
        #expect(!CoreRules.listenValid([5], channelCount: 4))
        #expect(!CoreRules.listenValid([2, 2], channelCount: 4))
    }
}
