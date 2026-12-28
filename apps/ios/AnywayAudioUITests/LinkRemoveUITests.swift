// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// "Remove" in the link's panel: a row swiped to the left, as everywhere on iPhone, asks before it
/// removes; "Remove all not reachable" at the foot; a sideways swipe never closes the panel. On
/// the fake core with saved devices that do not answer (-fake-gone). That a removed one stays gone
/// after a restart is the core's (ScreenModelTests.removeAllNotReachable with the model again).
@MainActor
final class LinkRemoveUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private func launch(gone: Int) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-core", "YES", "-open-lock", "locked", "-fake-gone", "\(gone)"]
        app.launch()
        // Narrow (an iPhone 13 mini with 23 devices) the word is "5 of 23", without "live".
        let word = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "5 of \(5 + gone)")).firstMatch
        XCTAssertTrue(word.waitForExistence(timeout: 15))
        word.tap()
        XCTAssertTrue(title(app, "5 of \(5 + gone) live").waitForExistence(timeout: 5))
        return app
    }

    /// The panel's title: the panel's rows are out (the header's word may say the same words, and
    /// comes first).
    private func title(_ app: XCUIApplication, _ words: String) -> XCUIElement {
        guard app.collectionViews.firstMatch.exists else { return app.collectionViews.firstMatch }
        let all = app.staticTexts.matching(NSPredicate(format: "label == %@", words))
        return all.element(boundBy: max(all.count - 1, 0))
    }

    private func row(_ app: XCUIApplication, _ name: String) -> XCUIElement {
        // The name is isolated in the label ("⁨Old engine 1⁩ · Not reachable").
        app.buttons.matching(NSPredicate(format: "label CONTAINS %@", name)).firstMatch
    }

    private func swipeToRemove(_ app: XCUIApplication, _ name: String) -> XCUIElement {
        let r = row(app, name)
        XCTAssertTrue(r.waitForExistence(timeout: 5))
        r.swipeLeft()
        let remove = app.buttons["Remove"]
        XCTAssertTrue(remove.waitForExistence(timeout: 5), "no Remove after a swipe on \(name)")
        remove.tap()
        let alert = app.alerts.firstMatch
        XCTAssertTrue(alert.waitForExistence(timeout: 5))
        XCTAssertTrue(alert.staticTexts["It comes back if it answers again."].exists)
        return alert
    }

    func testCancelKeepsTheRow() {
        let app = launch(gone: 2)
        let alert = swipeToRemove(app, "Old engine 1")
        XCTAssertTrue(alert.label.contains("Old engine 1"))
        alert.buttons["Cancel"].tap()
        XCTAssertTrue(row(app, "Old engine 1").waitForExistence(timeout: 5))
        XCTAssertTrue(title(app, "5 of 7 live").exists)
    }

    func testRemoveTakesTheRowOff() {
        let app = launch(gone: 2)
        swipeToRemove(app, "Old engine 1").buttons["Remove"].tap()
        XCTAssertTrue(row(app, "Old engine 1").waitForNonExistence(timeout: 5))
        XCTAssertTrue(row(app, "Old engine 2").exists)
        XCTAssertTrue(title(app, "5 of 6 live").waitForExistence(timeout: 5))
    }

    func testRemoveAllNotReachable() {
        let app = launch(gone: 2)
        let all = app.buttons.matching(NSPredicate(format: "label ==[c] %@", "Remove all not reachable")).firstMatch
        XCTAssertTrue(all.exists)
        all.tap()
        let alert = app.alerts.firstMatch
        XCTAssertTrue(alert.waitForExistence(timeout: 5))
        XCTAssertTrue(alert.label.contains("Remove 2 devices?"))
        alert.buttons["Remove"].tap()
        // All live: the header's word is "Live", the panel's title "5 of 5 live".
        XCTAssertTrue(app.staticTexts["5 of 5 live"].waitForExistence(timeout: 5))
        XCTAssertFalse(row(app, "Old engine").exists)
        XCTAssertFalse(all.exists)
    }

    /// Sideways on a row, either way, and on a live one: the panel stays out.
    func testASwipeNeverClosesThePanel() {
        let app = launch(gone: 2)
        for name in ["Old engine 2", "Stage engine"] {
            let r = row(app, name)
            XCTAssertTrue(r.waitForExistence(timeout: 5))
            r.swipeLeft()
            // A full swipe asks, as Remove does: Cancel keeps the row.
            let cancel = app.alerts.firstMatch.buttons["Cancel"]
            if cancel.waitForExistence(timeout: 2) { cancel.tap() }
            XCTAssertTrue(title(app, "5 of 7 live").exists, "a swipe left on \(name) closed it")
            r.swipeRight()
            XCTAssertTrue(title(app, "5 of 7 live").exists, "a swipe right on \(name) closed it")
            XCTAssertTrue(r.exists)
        }
    }

    /// Twenty rows and more: the panel scrolls to its last row and stays out.
    func testTheRowsScroll() {
        let app = launch(gone: 18)
        let last = row(app, "Stage engine")
        for _ in 0..<8 where !(last.exists && last.isHittable) {
            row(app, "Old engine 1").exists ? row(app, "Old engine 1").swipeUp() : app.swipeUp()
            RunLoop.current.run(until: Date().addingTimeInterval(0.5))
        }
        XCTAssertTrue(last.exists && last.isHittable, "the last row did not come")
        XCTAssertTrue(title(app, "5 of 23 live").exists)
    }

    /// A tap on a row opens that device's page.
    func testATapOpensTheDevice() {
        let app = launch(gone: 2)
        row(app, "Stage engine").tap()
        XCTAssertTrue(app.buttons["Remove"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.collectionViews.firstMatch.exists, "the panel stayed out")
    }
}
