// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// Real presses on the lock, on the fake core: a tap, quick or slow, is Edit; only a hold is Direct.
/// Run by scripts/uitest.sh.
@MainActor
final class LockUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private func launch() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-core", "YES"]
        app.launch()
        return app
    }

    private func lock(_ app: XCUIApplication, says word: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label ==[c] %@", word)).firstMatch
    }

    func testATapIsEditAndASlowTapIsNeverDirect() {
        for held in [0.05, 0.7] {
            let app = launch()
            let locked = lock(app, says: "Locked")
            XCTAssertTrue(locked.waitForExistence(timeout: 10))
            locked.press(forDuration: held)
            XCTAssertTrue(lock(app, says: "Edit").waitForExistence(timeout: 3), "held \(held) s")
            XCTAssertFalse(lock(app, says: "Direct").exists)
        }
    }

    func testAHoldIsDirect() {
        let app = launch()
        let locked = lock(app, says: "Locked")
        XCTAssertTrue(locked.waitForExistence(timeout: 10))
        locked.press(forDuration: 1.5)
        XCTAssertTrue(lock(app, says: "Direct").waitForExistence(timeout: 3))
    }

    /// A held Direct ends when the app goes home and comes back.
    func testAHeldDirectEndsAtHome() {
        let app = launch()
        let locked = lock(app, says: "Locked")
        XCTAssertTrue(locked.waitForExistence(timeout: 10))
        locked.press(forDuration: 1.5)
        XCTAssertTrue(lock(app, says: "Direct").waitForExistence(timeout: 3))
        XCUIDevice.shared.press(.home)
        Thread.sleep(forTimeInterval: 1)
        app.activate()
        XCTAssertTrue(lock(app, says: "Locked").waitForExistence(timeout: 5))
    }

    /// In Edit a tap on this phone's ear is planned: the lock counts it.
    func testInEditATapOnThisPhoneWaitsForTake() {
        let app = launch()
        let locked = lock(app, says: "Locked")
        XCTAssertTrue(locked.waitForExistence(timeout: 10))
        locked.tap()
        XCTAssertTrue(lock(app, says: "Edit").waitForExistence(timeout: 3))
        let ear = app.descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@ AND label ENDSWITH %@", "→ Listen Right", ": off")).firstMatch
        XCTAssertTrue(ear.waitForExistence(timeout: 5))
        Thread.sleep(forTimeInterval: 1.2)
        ear.tap()
        XCTAssertTrue(lock(app, says: "Take 1").waitForExistence(timeout: 3))
    }
}
