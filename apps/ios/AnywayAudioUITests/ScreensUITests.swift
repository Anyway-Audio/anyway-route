// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// The start screen, the planned line and the device page over the fake core, in light and dark,
/// upright and turned. Run by scripts/uitest.sh.
@MainActor
final class ScreensUITests: XCTestCase {
    override func setUp() { continueAfterFailure = false }
    override func tearDown() {
        XCUIDevice.shared.orientation = .portrait
        XCUIDevice.shared.appearance = .light
    }

    private func keep(_ name: String) {
        RunLoop.current.run(until: Date().addingTimeInterval(1))
        let a = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        a.name = name
        a.lifetime = .keepAlways
        add(a)
    }

    private func looks(_ name: String, _ arguments: [String], _ check: (XCUIApplication) -> Void) {
        for look in ["light", "dark"] {
            XCUIDevice.shared.appearance = look == "dark" ? .dark : .light
            XCUIDevice.shared.orientation = .portrait
            let app = XCUIApplication()
            app.launchArguments = ["-fake-core", "YES", "-anyway-route-focus", "", "-anyway-route-folded", "()"] + arguments
            app.launch()
            check(app)
            if name != "planned-scrolled" { keep("\(name)-\(look)-upright") }
            XCUIDevice.shared.orientation = .landscapeLeft
            keep("\(name)-\(look)-turned")
            XCUIDevice.shared.orientation = .portrait
            app.terminate()
        }
    }

    func testNoDeviceFound() {
        looks("start", ["-fake-empty", "YES"]) { app in
            XCTAssertTrue(app.staticTexts["No devices found"].waitForExistence(timeout: 10))
            XCTAssertTrue(app.buttons.matching(NSPredicate(format: "label CONTAINS %@", "Search again")).firstMatch.exists)
            XCTAssertFalse(app.buttons["Matrix"].exists)
            XCTAssertTrue(app.buttons["Licences"].exists)
        }
    }

    func testAccessRefused() {
        looks("noaccess", ["-fake-empty", "YES", "-fake-denied", "YES"]) { app in
            XCTAssertTrue(app.staticTexts["Local Network access is off"].waitForExistence(timeout: 10))
            XCTAssertTrue(app.buttons["Licences"].exists)
        }
    }

    func testThePlannedLine() {
        looks("planned", ["-open-lock", "edit", "-open-press", "vox-lobby"]) { app in
            XCTAssertTrue(app.buttons["List 1"].waitForExistence(timeout: 10))
            XCTAssertTrue(app.buttons["Cancel"].exists)
            XCTAssertTrue(app.buttons["Sets"].exists)
        }
    }

    /// On its side and scrolled, the matrix has its channels over the planned line.
    func testTurnedAndScrolledThePlannedLineLeavesChannels() {
        looks("planned-scrolled", ["-open-lock", "edit", "-open-press", "vox-lobby"]) { app in
            XCTAssertTrue(app.buttons["List 1"].waitForExistence(timeout: 10))
            XCUIDevice.shared.orientation = .landscapeLeft
            RunLoop.current.run(until: Date().addingTimeInterval(1))
            app.swipeUp()
            app.swipeUp()
        }
    }

    func testTheDevicePage() {
        looks("device", ["-open-device", "l"]) { app in
            XCTAssertTrue(app.buttons["Details"].waitForExistence(timeout: 10))
            XCTAssertTrue(app.buttons["Name and location"].exists)
            XCTAssertTrue(app.buttons["Clock"].exists)
        }
        looks("device-open", ["-open-device", "l", "-open-lock", "edit"]) { app in
            for line in ["Name and location", "Clock", "Details"] {
                XCTAssertTrue(app.buttons[line].waitForExistence(timeout: 10))
                app.buttons[line].tap()
            }
            XCTAssertTrue(app.textFields["Name"].exists)
        }
    }

    func testAlertsAndARefusedTake() {
        looks("alerts", ["-fake-alerts", "YES"]) { app in
            let alerts = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Alerts,")).firstMatch
            XCTAssertTrue(alerts.waitForExistence(timeout: 10))
            alerts.tap()
            XCTAssertTrue(app.staticTexts["Alerts clear when the fault ends."].waitForExistence(timeout: 5))
        }
        looks("refused", ["-fake-refused-take", "YES"]) { app in
            XCTAssertTrue(app.buttons["Plan again"].waitForExistence(timeout: 10))
            XCTAssertTrue(app.staticTexts["1 of 4 changes failed"].exists)
        }
    }

    func testALongDevicePage() {
        looks("device-long", ["-fake-long-page", "YES", "-open-device", "s", "-open-lock", "edit"]) { app in
            XCTAssertTrue(app.staticTexts["Name and location"].waitForExistence(timeout: 10)
                || app.buttons["Name and location"].exists)
        }
    }
}
