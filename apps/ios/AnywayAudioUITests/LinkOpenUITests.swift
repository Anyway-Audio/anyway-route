// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// An anyway:// link, which any web page can open: the phone shows what the code itself says
/// and connects to nothing until the person taps Connect; then it asks the engine who it is
/// and pairs.
final class LinkOpenUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private func contacts(_ app: XCUIApplication) -> String {
        app.staticTexts["fake-contacts"].label
    }

    func testALinkContactsNothingUntilTheTap() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-core", "YES", "-open-lock", "unlocked", "-fake-show-contacts", "YES"]
        app.launch()
        let counter = app.staticTexts["fake-contacts"]
        XCTAssertTrue(counter.waitForExistence(timeout: 10))
        let code = "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000"
        app.open(try XCTUnwrap(URL(string: code)))
        let alert = app.alerts["Connect to this engine?"]
        XCTAssertTrue(alert.waitForExistence(timeout: 10))
        // What the code itself says: its name and where it points.
        XCTAssertTrue(alert.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "192.0.2.10:65000"))
            .firstMatch.exists)
        XCTAssertEqual(contacts(app), "contacts 0")
        Thread.sleep(forTimeInterval: 2)
        XCTAssertEqual(contacts(app), "contacts 0", "contacted before the tap")
        alert.buttons["Connect"].tap()
        // Asked who it is, then paired.
        let end = Date().addingTimeInterval(10)
        while contacts(app) != "contacts 2" && Date() < end { Thread.sleep(forTimeInterval: 0.2) }
        XCTAssertEqual(contacts(app), "contacts 2")
    }
}
