// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import XCTest

/// The screens upright and turned, kept with the test's result (xcrun xcresulttool export
/// attachments), on an iPhone and on an iPad (SIM=<name> scripts/uitest.sh
/// -only-testing:AnywayAudioUITests/ShotsUITests). The sample system: nothing of a network.
@MainActor
final class ShotsUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    override func tearDown() {
        XCUIDevice.shared.orientation = .portrait
    }

    func testTheScreensBothWays() {
        let screens: [(String, [String])] = [
            ("matrix", ["-open-lock", "locked", "-open-view", "matrix"]),
            ("direct", ["-open-lock", "direct", "-open-view", "matrix"]),
            ("planned", ["-open-lock", "edit", "-open-view", "matrix", "-open-press", "vox-lobby"]),
            ("asks", ["-open-lock", "edit", "-open-view", "matrix", "-fake-other", "lobby", "-open-press", "vox-lobby"]),
            ("tree", ["-open-lock", "locked", "-open-view", "tree"]),
            ("device", ["-open-lock", "direct", "-open-device", "l"]),
        ]
        for (name, arguments) in screens {
            let app = XCUIApplication()
            app.launchArguments = ["-fake-core", "YES", "-anyway-route-focus", "", "-anyway-route-folded", "()"] + arguments
            app.launch()
            for (way, orientation) in [("upright", UIDeviceOrientation.portrait), ("turned", .landscapeLeft)] {
                XCUIDevice.shared.orientation = orientation
                RunLoop.current.run(until: Date().addingTimeInterval(2))
                let window = app.windows.firstMatch.frame
                XCTAssertEqual(window.width > window.height, way == "turned", "\(name) \(way)")
                let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
                shot.name = "\(name)-\(way)"
                shot.lifetime = .keepAlways
                add(shot)
            }
            app.terminate()
        }
    }
}
