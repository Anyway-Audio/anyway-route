// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// The licence screen, from the main screen's Devices menu: the licence, the source and the
/// notices, scrolled, then closed. Run by scripts/uitest.sh.
@MainActor
final class LicenceUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    func testTheLicenceIsReachedFromTheMainScreen() {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-core", "YES"]
        app.launch()
        let devices = app.buttons["Devices"]
        XCTAssertTrue(devices.waitForExistence(timeout: 10), "the Devices menu")
        devices.tap()
        let licence = app.buttons["Licence"]
        XCTAssertTrue(licence.waitForExistence(timeout: 5), "Licence in the menu")
        licence.tap()
        let statement = app.staticTexts["licence-statement"]
        XCTAssertTrue(statement.waitForExistence(timeout: 5), "the licence screen")
        XCTAssertTrue(statement.label.hasPrefix("Anyway Audio is free software under the GNU Affero General Public License"))
        XCTAssertTrue(app.links["https://github.com/Anyway-Audio/anyway-route"].exists, "the source's address")
        app.swipeUp()
        app.swipeUp()
        app.buttons["licence-close"].firstMatch.tap()
        XCTAssertTrue(devices.waitForExistence(timeout: 5), "back on the main screen")
    }
}
