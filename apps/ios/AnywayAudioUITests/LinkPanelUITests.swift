// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// The panel behind "3 of 4 live": every device with its state, and nothing to claim or allow.
/// And the app turned: the head is one row, and the matrix is where it was. Run by scripts/uitest.sh.
@MainActor
final class LinkPanelUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    override func tearDown() {
        XCUIDevice.shared.orientation = .portrait
    }

    func testThePanelOffersNothingToClaim() {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-core", "YES", "-open-link", "YES"]
        app.launch()
        // The panel is modal: the page behind it is not there to be found, so wait for its head.
        let head = NSPredicate(format: "label ENDSWITH %@", " of 5 live")
        XCTAssertTrue(app.staticTexts.matching(head).firstMatch.waitForExistence(timeout: 10))
        for word in ["mine", "Allow", "Use this one"] {
            let any = NSPredicate(format: "label CONTAINS %@", word)
            XCTAssertFalse(app.descendants(matching: .any).matching(any).firstMatch.exists, word)
        }
    }

    func testTurnedNothingIsUnderTheCameraAndTheLockStays() {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-core", "YES", "-open-lock", "edit", "-anyway-route-folded", "()"]
        app.launch()
        let lock = app.buttons["Edit"]
        XCTAssertTrue(lock.waitForExistence(timeout: 10))
        let upright = app.buttons["Matrix"].frame.minY
        XCUIDevice.shared.orientation = .landscapeLeft
        let window = app.windows.firstMatch
        for _ in 0..<50 where window.frame.width < window.frame.height {
            RunLoop.current.run(until: Date().addingTimeInterval(0.1))
        }
        XCTAssertGreaterThan(window.frame.width, window.frame.height, "it turned")
        XCTAssertTrue(lock.isHittable, "the lock is on the screen, and as it was")
        let matrix = app.buttons["Matrix"]
        XCTAssertTrue(matrix.isHittable)
        // A phone turned has a compact height: the switches go up into the head. An iPad keeps
        // its regular height turned, and its head as it was.
        if UIDevice.current.userInterfaceIdiom == .phone {
            XCTAssertLessThan(matrix.frame.minY, upright, "the switches stand in the head")
        } else {
            XCTAssertLessThanOrEqual(matrix.frame.minY, upright, "the switches are where they were, or higher")
        }
    }
}
