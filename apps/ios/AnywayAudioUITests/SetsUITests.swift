// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// The Sets sheet over the fake core: list, one set, a save and a recall, in light and dark.
/// Run by scripts/uitest.sh.
@MainActor
final class SetsUITests: XCTestCase {
    override func setUp() { continueAfterFailure = false }

    private func keep(_ name: String) {
        RunLoop.current.run(until: Date().addingTimeInterval(1))
        let a = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        a.name = name
        a.lifetime = .keepAlways
        add(a)
    }

    func testSetsAreListedOpenedSavedAndRecalled() {
        for look in ["light", "dark"] {
            XCUIDevice.shared.appearance = look == "dark" ? .dark : .light
            let app = XCUIApplication()
            app.launchArguments = ["-fake-core", "YES", "-anyway-route-focus", "", "-anyway-route-folded", "()", "-open-lock", "edit", "-fake-undo", "YES"]
            app.launch()
            let open = app.buttons["Sets"]
            XCTAssertTrue(open.waitForExistence(timeout: 10))
            XCTAssertTrue(app.buttons["Undo"].exists)
            keep("line-\(look)")
            open.tap()
            let doors = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", "Doors")).firstMatch
            XCTAssertTrue(doors.waitForExistence(timeout: 5))
            keep("list-\(look)")
            app.buttons["Save set"].tap()
            XCTAssertTrue(app.buttons["Save"].waitForExistence(timeout: 5))
            keep("save-\(look)")
            app.buttons["All sets"].tap()
            doors.tap()
            let recall = app.buttons["Recall"].firstMatch
            XCTAssertTrue(recall.waitForExistence(timeout: 5))
            keep("one-\(look)")
            recall.tap()
            XCTAssertTrue(app.buttons["Drop"].firstMatch.waitForExistence(timeout: 5)
                || app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Drop")).firstMatch.exists)
            keep("recalled-\(look)")
            app.terminate()
        }
        XCUIDevice.shared.appearance = .light
    }
}
