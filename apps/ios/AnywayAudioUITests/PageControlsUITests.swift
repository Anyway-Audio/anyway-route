// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// A route's delay, a send's address, Identify and Ready check over the fake core, as touched.
/// Run by scripts/uitest.sh.
@MainActor
final class PageControlsUITests: XCTestCase {
    override func setUp() { continueAfterFailure = false }

    private func keep(_ name: String) {
        RunLoop.current.run(until: Date().addingTimeInterval(1))
        let a = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        a.name = name
        a.lifetime = .keepAlways
        add(a)
    }

    private func launch(_ more: [String]) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-fake-core", "YES", "-anyway-route-focus", "", "-anyway-route-folded", "()",
                               "-open-lock", "edit"] + more
        app.launch()
        return app
    }

    private func field(_ app: XCUIApplication, ending: String) -> XCUIElement {
        let field = app.textFields.matching(NSPredicate(format: "label ENDSWITH %@", ending)).firstMatch
        for _ in 0..<8 where !(field.exists && field.isHittable) { app.swipeUp() }
        return field
    }

    private func type(_ text: String, into field: XCUIElement) {
        let was = field.value as? String ?? ""
        // One tap, at the end, where the caret goes: a second one can land on the keyboard as it
        // rises over the field.
        field.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5)).tap()
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: was.count) + text + "\n")
    }

    func testIdentifyAndARoutesDelayAndASendsAddress() {
        let app = launch(["-open-device", "s", "-fake-identify", "Tone"])
        let identify = app.buttons["Identify"]
        XCTAssertTrue(identify.waitForExistence(timeout: 10))
        keep("page-head")
        identify.tap()
        XCTAssertTrue(app.alerts.buttons["Play the tone"].waitForExistence(timeout: 5))
        keep("identify-tone")
        app.alerts.buttons["Play the tone"].tap()

        let address = field(app, ending: " address")
        XCTAssertTrue(address.exists, "no address field")
        keep("address")
        type("239.69.1.2:5010", into: address)
        XCTAssertTrue(app.alerts.buttons["Change"].waitForExistence(timeout: 5))
        keep("address-asked")
        app.alerts.buttons["Change"].tap()

        let delay = field(app, ending: " delay in milliseconds")
        XCTAssertTrue(delay.exists, "no delay field")
        type("900", into: delay)
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "1 to 250 ms"))
            .firstMatch.waitForExistence(timeout: 5))
        keep("delay-refused")
    }

    func testAComputerWhosePlaceIsTakenSaysSo() {
        let app = launch(["-open-device", "s", "-fake-taken", "s"])
        XCTAssertTrue(app.staticTexts["Place taken by another computer. Silent."].waitForExistence(timeout: 10))
        XCTAssertTrue(app.links["Play here or new identity"].exists)
        keep("place-taken")
    }

    func testReadyCheckIsOpenedFromSets() {
        for look in ["light", "dark"] {
            XCUIDevice.shared.appearance = look == "dark" ? .dark : .light
            let app = launch([])
            let sets = app.buttons["Sets"]
            XCTAssertTrue(sets.waitForExistence(timeout: 10))
            sets.tap()
            let ready = app.buttons["Ready check"]
            XCTAssertTrue(ready.waitForExistence(timeout: 5))
            keep("sets-\(look)")
            ready.tap()
            XCTAssertTrue(app.staticTexts["Ready: 2 devices seen"].waitForExistence(timeout: 5))
            keep("ready-\(look)")
            app.terminate()
        }
        XCUIDevice.shared.appearance = .light
    }
}
