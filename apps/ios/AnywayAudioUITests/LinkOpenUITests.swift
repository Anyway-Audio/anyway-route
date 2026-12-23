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

    /// A link whose engine answers by another name: after Connect, the question about what
    /// answered really appears (raised once the first has gone), and its Connect pairs.
    func testTheSecondQuestionAfterALinkAppears() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-core", "YES", "-open-lock", "unlocked", "-fake-show-contacts", "YES",
                               "-fake-answer-as", "Impostor"]
        app.launch()
        XCTAssertTrue(app.staticTexts["fake-contacts"].waitForExistence(timeout: 10))
        app.open(try XCTUnwrap(URL(string: "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000")))
        let alert = app.alerts["Connect to this engine?"]
        XCTAssertTrue(alert.waitForExistence(timeout: 10))
        alert.buttons["Connect"].tap()
        let impostor = alert.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "Impostor")).firstMatch
        XCTAssertTrue(impostor.waitForExistence(timeout: 10), "the second question did not appear")
        XCTAssertEqual(contacts(app), "contacts 1", "asked, not paired")
        alert.buttons["Connect"].tap()
        let end = Date().addingTimeInterval(10)
        while contacts(app) != "contacts 2" && Date() < end { Thread.sleep(forTimeInterval: 0.2) }
        XCTAssertEqual(contacts(app), "contacts 2")
    }
}
