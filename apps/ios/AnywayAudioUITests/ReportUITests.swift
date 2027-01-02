// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2027 Chase Fiore

import XCTest

/// "Report" in Alerts over the fake core, as touched. Run by scripts/uitest.sh.
@MainActor
final class ReportUITests: XCTestCase {
    override func setUp() { continueAfterFailure = false }

    private func keep(_ name: String) {
        RunLoop.current.run(until: Date().addingTimeInterval(1))
        let a = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        a.name = name
        a.lifetime = .keepAlways
        add(a)
    }

    /// A button by its words, which the sheet shows in capitals.
    private func button(_ app: XCUIApplication, _ words: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label ==[c] %@", words)).firstMatch
    }

    func testPickTheEnginesMakeTheReportAndShareIt() {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-core", "YES", "-anyway-route-focus", "", "-anyway-route-folded", "()",
                               "-open-lock", "edit"]
        app.launch()
        let alerts = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Alerts'")).firstMatch
        XCTAssertTrue(alerts.waitForExistence(timeout: 10))
        alerts.tap()
        let report = button(app, "Report")
        for _ in 0..<6 where !(report.exists && report.isHittable) { app.swipeUp() }
        keep("alerts")
        report.tap()
        XCTAssertTrue(button(app, "Make report").waitForExistence(timeout: 5))
        keep("report-engines")
        button(app, "Make report").tap()
        XCTAssertTrue(button(app, "Share report").waitForExistence(timeout: 5))
        XCTAssertTrue(button(app, "Share code list").exists)
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label ==[c] %@", "No report from")).firstMatch.exists)
        keep("report-made")
        button(app, "Share report").tap()
        let sheet = app.otherElements["ActivityListView"]
        XCTAssertTrue(sheet.waitForExistence(timeout: 20), "no share sheet")
        keep("report-share")
    }
}
