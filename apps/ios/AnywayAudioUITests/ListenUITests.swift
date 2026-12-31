// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// The Listen page by real touches: a press plays while LOCKED and STOP ends it; and its
/// pictures upright and turned, light and dark (xcrun xcresulttool export attachments). The fake
/// core's page: nothing of a network.
@MainActor
final class ListenUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    override func tearDown() {
        XCUIDevice.shared.orientation = .portrait
        XCUIDevice.shared.appearance = .light
    }

    func testAPressPlaysWhileLockedAndStopEndsIt() {
        for (look, appearance) in [("light", XCUIDevice.Appearance.light), ("dark", .dark)] {
            XCUIDevice.shared.appearance = appearance
            XCUIDevice.shared.orientation = .portrait
            let app = XCUIApplication()
            app.launchArguments = ["-fake-core", "YES", "-anyway-route-focus", "", "-anyway-route-folded", "()",
                                   "-open-lock", "locked", "-open-view", "listen"]
            app.launch()
            let music = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Music'")).firstMatch
            XCTAssertTrue(music.waitForExistence(timeout: 10))
            shots(app, "idle-\(look)")
            music.tap()
            XCTAssertTrue(app.buttons["Stop"].waitForExistence(timeout: 5))
            XCTAssertTrue(music.label.hasPrefix("Stop"), music.label)
            XCTAssertTrue(app.buttons["Locked"].exists || app.buttons.matching(NSPredicate(format: "label BEGINSWITH[c] 'Locked'")).count > 0)
            shots(app, "playing-\(look)")
            app.buttons["Stop"].tap()
            XCTAssertTrue(app.buttons["Stop"].waitForNonExistence(timeout: 5))
            XCTAssertTrue(music.label.hasPrefix("Listen"), music.label)
            app.terminate()
        }
    }

    private func shots(_ app: XCUIApplication, _ name: String) {
        for (way, orientation) in [("upright", UIDeviceOrientation.portrait), ("turned", .landscapeLeft)] {
            XCUIDevice.shared.orientation = orientation
            RunLoop.current.run(until: Date().addingTimeInterval(2))
            let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
            shot.name = "\(name)-\(way)"
            shot.lifetime = .keepAlways
            add(shot)
        }
        XCUIDevice.shared.orientation = .portrait
        RunLoop.current.run(until: Date().addingTimeInterval(1))
    }
}
