// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

/// The matrix's head shrinks as soon as one scrolls down. The rows keep their places in the
/// scroll: only what lies over them gets shorter.
struct CollapsingHeadTests {
    /// 100 pt of switches and status above the head, the status 60 of them.
    private func grid(pinned: CGFloat = 0, rows: Int = 100) -> GridGeometry {
        var g = GridGeometry(rows: GridGeometry.sampleRows(rows), columns: GridGeometry.sampleColumns(10),
                             above: 100, pinned: pinned)
        g.shrinks = true
        return g
    }
    private let range: CGFloat = 100 + 292 - 108

    @Test func theRowsStandUnderAllThatIsAbove() {
        #expect(grid().y(0) == 392)
        #expect(grid().range == range)
    }

    @Test func itFollowsTheFingerAndStops() {
        let g = grid()
        for offset: CGFloat in [0, 1, 50, 150, range] {
            #expect(g.collapse(offset) == offset)
            #expect(g.headBottom(offset) == 392 - offset)
        }
        #expect(g.collapse(-30) == 0 && g.collapse(2_000) == range)
        #expect(g.head(at: 0) == .upright)
        // What is above goes first, then the head's own rows.
        #expect(g.head(at: 100) == .upright && g.aboveShown(100) == 0)
        #expect(g.head(at: range) == .shrunk && GridGeometry.Head.shrunk.height == 108)
        #expect(g.head(at: 100 + 98).height == CGFloat(194))
    }

    @Test func whatMustBeSeenStays() {
        let g = grid(pinned: 60)
        #expect(g.range == range - 60)
        #expect(g.aboveShown(2_000) == 60)
        #expect(g.headBottom(2_000) == CGFloat(168))
    }

    @Test func aTapAfterAHalfShrinkMeansWhatIsSeen() {
        let g = grid()
        let offset: CGFloat = 148
        let row = 0, col = 4
        let cell = g.cellRect(row: row, col: col)
        // The first row is just under the head.
        #expect(cell.minY - offset == g.headBottom(offset))
        #expect(g.nearest(CGPoint(x: cell.midX, y: cell.midY), offset: offset)! == (row, col))
        // Under the head nothing is meant.
        #expect(g.nearest(CGPoint(x: cell.midX, y: offset + g.headBottom(offset) - 2), offset: offset) == nil)
        #expect(g.visible(CGRect(x: 0, y: offset, width: 390, height: 600)).rows.lowerBound == 0)
    }

    @Test func pastTheShrinkTheRowsPassUnderTheShrunkHead() {
        let g = grid()
        let viewport = CGRect(x: 0, y: range + 48, width: 390, height: 600)
        #expect(g.visible(viewport).rows.lowerBound == 2)
        #expect(g.rest(CGPoint(x: 0, y: range + 37), most: CGPoint(x: 0, y: 3_000)).y == range + 48)
        // While the head is shrinking the scroll rests where it is: nothing glides by itself.
        #expect(g.rest(CGPoint(x: 0, y: 137), most: CGPoint(x: 0, y: 3_000)).y == 137)
    }

    @Test func aHeadThatDoesNotShrinkStays() {
        var g = grid()
        g.shrinks = false
        #expect(g.range == 0 && g.head(at: 500) == .upright && g.headBottom(0) == 392)
    }
}
