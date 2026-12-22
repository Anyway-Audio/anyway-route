// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
import UIKit
@testable import AnywayAudio

/// In the background (Listen playing with the screen locked) the core's changes are not handed
/// to the screens: one refresh on coming back instead.
@MainActor
struct CoreChangesTests {
    final class Count: @unchecked Sendable { var n = 0 }

    @Test(.timeLimit(.minutes(1))) func theBackgroundHoldsChangesUntilTheForeground() async throws {
        let center = NotificationCenter()
        let changes = CoreChanges(notifications: center)
        let count = Count()
        changes.add { count.n += 1 }
        changes.coreChanged()
        while count.n < 1 { try await Task.sleep(for: .milliseconds(5)) }
        center.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
        changes.coreChanged()
        changes.coreChanged()
        try await Task.sleep(for: .milliseconds(100))
        #expect(count.n == 1)
        center.post(name: UIApplication.willEnterForegroundNotification, object: nil)
        while count.n < 2 { try await Task.sleep(for: .milliseconds(5)) }
        try await Task.sleep(for: .milliseconds(50))
        #expect(count.n == 2)
    }

    /// Nothing changed while in the background: nothing to refresh on coming back.
    @Test func noChangeNoRefresh() async throws {
        let center = NotificationCenter()
        let changes = CoreChanges(notifications: center)
        let count = Count()
        changes.add { count.n += 1 }
        center.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
        center.post(name: UIApplication.willEnterForegroundNotification, object: nil)
        try await Task.sleep(for: .milliseconds(100))
        #expect(count.n == 0)
    }
}
