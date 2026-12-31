// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// Room for the matrix's rows, upright and turned, with a change planned, a refusal shown and in
/// DIRECT: the status line beside CANCEL and LIST takes no more height than its text (build 3 gave
/// it a share of the free height, and a turned phone showed only the grid's head). On the fake core;
/// SIM=<name> scripts/uitest.sh -only-testing:AnywayAudioUITests/LayoutUITests for another phone.
@MainActor
final class LayoutUITests: XCTestCase {
    /// The rows at the matrix's top: FOH Booth (a location, 32 pt), Rack B / Console (a device,
    /// 32 pt), then a block's and its channels' (24 pt each).
    private static func rows(_ count: Int) -> CGFloat {
        [32, 32, 24, 24, 24, 24, 24, 24].prefix(count).reduce(0, +)
    }

    private static let planned = ["-open-lock", "edit", "-open-press", "vox-lobby"]
    private static let refused = ["-open-lock", "direct", "-fake-refuse-acts", "1", "-open-press", "vox-lobby"]
    private static let direct = ["-open-lock", "direct", "-open-press", "vox-lobby"]
    private static let locked = ["-open-lock", "locked"]

    override func setUp() {
        continueAfterFailure = false
    }

    override func tearDown() {
        XCUIDevice.shared.orientation = .portrait
    }

    private func launch(_ arguments: [String], turned: Bool) -> XCUIApplication {
        XCUIDevice.shared.orientation = turned ? .landscapeLeft : .portrait
        let app = XCUIApplication()
        app.launchArguments = ["-fake-core", "YES", "-anyway-route-focus", "", "-anyway-route-folded", "()",
                               "-open-view", "matrix"] + arguments
        app.launch()
        XCTAssertTrue(app.scrollViews.firstMatch.waitForExistence(timeout: 15))
        // The press and its answer, and the turn.
        RunLoop.current.run(until: Date().addingTimeInterval(3))
        let window = app.windows.firstMatch.frame
        XCTAssertEqual(window.width > window.height, turned)
        return app
    }

    /// The row labels: in the scroll, at its left edge. From one snapshot (element by element takes
    /// minutes on an iPad's grid).
    private func rowLabels(_ app: XCUIApplication) -> [CGRect] {
        guard let root = try? app.scrollViews.firstMatch.snapshot() else { return [] }
        let grid = root.frame
        var frames: [CGRect] = []
        func walk(_ s: XCUIElementSnapshot) {
            frames.append(s.frame)
            s.children.forEach(walk)
        }
        root.children.forEach(walk)
        // A row is 48 pt at most: what is higher is the grid's whole content.
        return frames.filter { $0.height > 0 && $0.height <= 60 && abs($0.minX - grid.minX) < 1 && $0.width > 20 && $0.minY < grid.maxY }
    }

    /// The top of the first row (the foot of the grid's head), in the window.
    private func firstRowTop(_ app: XCUIApplication) -> CGFloat {
        let labels = app.scrollViews.firstMatch.buttons.matching(NSPredicate(format: "label == %@", "FOH Booth"))
            .allElementsBoundByIndex.map(\.frame)
        let grid = app.scrollViews.firstMatch.frame
        guard let row = labels.filter({ abs($0.minX - grid.minX) < 1 }).max(by: { $0.minY < $1.minY }) else {
            XCTFail("no row label FOH Booth")
            return .infinity
        }
        return row.minY
    }

    /// Where the rows end: the top of the planned line, else the window's foot.
    private func isTurned(_ app: XCUIApplication) -> Bool {
        let window = app.windows.firstMatch.frame
        return window.width > window.height
    }

    private func foot(_ app: XCUIApplication, turned: Bool) -> CGFloat {
        let window = app.windows.firstMatch.frame
        let cancel = app.buttons["Cancel"]
        guard app.descendants(matching: .any).matching(identifier: "planned-bar").firstMatch.exists, cancel.exists else {
            return window.maxY
        }
        // The line's words stand in its middle and reach 44 pt, over its edge where it is drawn
        // lower: half its height (turned 36 pt, else 60) and the 2 pt rule.
        return cancel.frame.midY - (turned ? 20 : 32)
    }

    /// The height for rows under the grid's head, down to its foot.
    private func room(_ app: XCUIApplication) -> CGFloat {
        foot(app, turned: isTurned(app)) - firstRowTop(app)
    }

    /// Swipes up until the scroll is at its end; then the last row stands whole at the grid's foot.
    private func lastRowComes(_ app: XCUIApplication, _ what: String) {
        let grid = app.scrollViews.firstMatch
        let bottom = foot(app, turned: isTurned(app))
        let first = rowLabels(app).map(\.maxY).max() ?? 0
        var before = first
        var moved = false
        for _ in 0..<12 {
            grid.swipeUp()
            RunLoop.current.run(until: Date().addingTimeInterval(1))
            let now = rowLabels(app).map(\.maxY).max() ?? 0
            if abs(now - before) < 1 { break }
            moved = true
            before = now
        }
        let last = rowLabels(app).map(\.maxY).max() ?? 0
        XCTAssertLessThanOrEqual(last, bottom + 0.5, "\(what): the last row is cut at the foot")
        // Where the rows are more than the screen (not on an iPad, say), the scroll ends on the last.
        if moved || first > bottom { XCTAssertGreaterThan(last, bottom - 40, "\(what): the scroll did not reach the last row") }
    }

    /// Turned, with a change planned (and as the user had it): three whole rows under the head at
    /// least, and a swipe brings the last row.
    func testTurnedPlannedLeavesRowsAndScrolls() {
        let app = launch(Self.planned, turned: true)
        XCTAssertTrue(app.buttons["Cancel"].exists)
        XCTAssertGreaterThanOrEqual(room(app), Self.rows(3), "turned, planned: room \(room(app))")
        lastRowComes(app, "turned, planned")
    }

    func testTurnedRefusedAndDirectLeaveRows() {
        for (what, arguments) in [("refused", Self.refused), ("direct", Self.direct)] {
            let app = launch(arguments, turned: true)
            XCTAssertGreaterThanOrEqual(room(app), Self.rows(3), "turned, \(what): room \(room(app))")
            lastRowComes(app, "turned, \(what)")
            app.terminate()
        }
    }

    /// Upright: six whole rows at least, and planning moves the head by a text line at most
    /// against LOCKED.
    func testUprightPlannedKeepsTheHeadWhereItWas() {
        let locked = launch(Self.locked, turned: false)
        let top = firstRowTop(locked)
        locked.terminate()
        for (what, arguments) in [("planned", Self.planned), ("refused", Self.refused), ("direct", Self.direct)] {
            let app = launch(arguments, turned: false)
            XCTAssertGreaterThanOrEqual(room(app), Self.rows(6), "upright, \(what): room \(room(app))")
            XCTAssertLessThanOrEqual(abs(firstRowTop(app) - top), 17, "upright, \(what): the head moved")
            lastRowComes(app, "upright, \(what)")
            app.terminate()
        }
    }

    /// CANCEL keeps 44 pt to touch, turned too, where its line is one text line high: a touch 18 pt
    /// under its middle still cancels.
    func testCancelIsFortyFourPointsHigh() {
        let app = launch(Self.planned, turned: true)
        let cancel = app.buttons["Cancel"]
        XCTAssertTrue(cancel.exists)
        cancel.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).withOffset(CGVector(dx: 0, dy: 18)).tap()
        XCTAssertTrue(cancel.waitForNonExistence(timeout: 5), "a touch 18 pt under CANCEL's middle did nothing")
    }
}
