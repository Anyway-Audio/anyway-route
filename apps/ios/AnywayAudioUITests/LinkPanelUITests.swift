// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// "Add as mine" through real taps on the fake core: the question's own button adds the device
/// asked about, though the alert closes as it is tapped. Run by scripts/uitest.sh.
@MainActor
final class LinkPanelUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    func testAddAsMineAddsTheDeviceAskedAbout() {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-core", "YES", "-open-lock", "unlocked", "-fake-not-own", "d-amp", "-open-link", "YES"]
        app.launch()
        let add = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Add as mine, ")).firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 10), "the panel offers Add as mine")
        add.tap()
        let alert = app.alerts["Add as mine?"]
        XCTAssertTrue(alert.waitForExistence(timeout: 5), "asked first")
        XCTAssertTrue(alert.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "Address: 192.0.2.5:65000"))
            .firstMatch.exists)
        alert.buttons["Add as mine"].tap()
        let gone = NSPredicate(format: "exists == false")
        let closes = XCTNSPredicateExpectation(predicate: gone, object: alert)
        XCTAssertEqual(XCTWaiter().wait(for: [closes], timeout: 5), .completed, "the question closed")
        // Added: the device offers it no more.
        let added = XCTNSPredicateExpectation(predicate: gone, object: add)
        XCTAssertEqual(XCTWaiter().wait(for: [added], timeout: 5), .completed, "the device was not added")
    }
}
