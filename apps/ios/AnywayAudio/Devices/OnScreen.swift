// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import UIKit

/// What is on the app's screen, as UIKit holds it.
@MainActor
enum OnScreen {
    /// Whether an alert is presented in any of the app's windows.
    static func alertShown() -> Bool {
        for case let scene as UIWindowScene in UIApplication.shared.connectedScenes {
            for window in scene.windows {
                var shown = window.rootViewController?.presentedViewController
                while let vc = shown {
                    if vc is UIAlertController { return true }
                    shown = vc.presentedViewController
                }
            }
        }
        return false
    }
}
