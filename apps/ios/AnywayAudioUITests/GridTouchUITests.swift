// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// Real touches on the grid and the tree, through UIKit, on the fake core (no network). Written
/// for the press guard's open risks: that a touch's own tap or lift is never refused by the
/// clearing of its touch-down, after a scroll too. Run by scripts/uitest.sh.
@MainActor
final class GridTouchUITests: XCTestCase {
    private static let moved = "The matrix moved as you pressed. Nothing changed; press again."

    override func setUp() {
        continueAfterFailure = false
    }

    private func launch(_ extra: [String] = []) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-core", "YES", "-open-lock", "direct"] + extra
        app.launch()
        return app
    }

    /// The crossing whose spoken label starts with `prefix` ("Laptop play 1 → Console In 2"). The
    /// crossings named are in view at launch (FOH Booth comes first): one scrolled out of view is
    /// not in the accessibility tree until it is scrolled to.
    private func crossing(_ app: XCUIApplication, _ prefix: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", prefix)).firstMatch
    }

    /// Waits until `element`'s label holds `words`.
    private func waitFor(_ element: XCUIElement, holding words: String, timeout: TimeInterval = 5) -> Bool {
        let holds = NSPredicate(format: "label CONTAINS %@", words)
        return XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: holds, object: element)], timeout: timeout) == .completed
    }

    /// The status line says an act was done ("… · done"): the touch reached the core. (The fake
    /// engine changes no route, so a crossing's own state does not tell.)
    private func acted(_ app: XCUIApplication) -> Bool {
        app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "· done")).firstMatch
            .waitForExistence(timeout: 5)
    }

    private func refused(_ app: XCUIApplication) -> Bool {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", Self.moved)).firstMatch.exists
    }

    /// Lets the grid stand still past the 800 ms a press waits for.
    private func settle() {
        Thread.sleep(forTimeInterval: 1.2)
    }

    /// A plain tap routes: its touch-down, ended by UIKit's reset, is still its tap's.
    func testAPlainTapOnACrossingRoutes() {
        let app = launch()
        let cell = crossing(app, "Laptop play 1 → Console In 2")
        XCTAssertTrue(cell.waitForExistence(timeout: 10))
        settle()
        cell.tap()
        XCTAssertTrue(acted(app), "the tap was refused or lost: \(cell.label)")
        XCTAssertFalse(refused(app))
    }

    /// A hold shows the callout and letting go routes.
    func testAHoldAndLetGoRoutes() {
        let app = launch()
        let cell = crossing(app, "Laptop play 1 → Console In 3")
        XCTAssertTrue(cell.waitForExistence(timeout: 10))
        settle()
        cell.press(forDuration: 1.0)
        XCTAssertTrue(acted(app), "letting go did nothing: \(cell.label)")
        XCTAssertFalse(refused(app))
    }

    /// A tap straight after a scroll has come to rest routes (the scroll's touch, taken by the
    /// pan, leaves no touch-down behind to refuse it).
    func testATapStraightAfterAScrollRoutes() {
        let app = launch()
        let grid = app.scrollViews.firstMatch
        XCTAssertTrue(grid.waitForExistence(timeout: 10))
        grid.swipeUp()
        grid.swipeDown()
        // At rest, then a tap at once (no 800 ms wait: a scroll moves no crossing).
        Thread.sleep(forTimeInterval: 1.5)
        let cell = crossing(app, "Laptop play 1 → Console In 4")
        XCTAssertTrue(cell.waitForExistence(timeout: 5))
        cell.tap()
        // Which it was: held back (the status line says the grid moved), or never heard.
        XCTAssertTrue(acted(app), "the tap after a scroll was \(refused(app) ? "refused" : "lost"): \(cell.label)")
        XCTAssertFalse(refused(app))
    }

    /// A tree button acts on a finger's tap: its trace opens.
    func testATreeButtonActsOnATap() {
        let app = launch()
        // A slow first launch (an iPad's) has no head yet.
        XCTAssertTrue(app.buttons["Tree"].waitForExistence(timeout: 10))
        app.buttons["Tree"].tap()
        settle()
        let line = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Stagebox A · Stage 1-8")).firstMatch
        XCTAssertTrue(line.waitForExistence(timeout: 10))
        line.tap()
        XCTAssertTrue(app.staticTexts["Trace"].waitForExistence(timeout: 5), "the tree's tap was refused")
        XCTAssertFalse(refused(app))
    }

    /// An act the engine refuses, then a tap again: the second acts (the refused one left no
    /// "own" switch and no touch-down behind). The fake engine refuses its first act
    /// (-fake-refuse-acts 1). The same route made by another controller in between needs a
    /// second controller; the model test anActThatChangedNothingLeavesNoOwnSwitch covers it.
    func testARefusedActThenATapActs() {
        let app = launch(["-fake-refuse-acts", "1"])
        let cell = crossing(app, "Laptop play 1 → Console In 1")
        XCTAssertTrue(cell.waitForExistence(timeout: 10))
        settle()
        cell.tap()
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "refused it")).firstMatch
            .waitForExistence(timeout: 5))
        settle()
        cell.tap()
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "· done")).firstMatch
            .waitForExistence(timeout: 5))
        XCTAssertFalse(refused(app))
    }
}
