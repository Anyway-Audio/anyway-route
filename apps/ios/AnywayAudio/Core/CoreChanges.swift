// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import UIKit

/// The one observer the app sets on the core: it hands every change to whoever asked, on the main
/// actor, so several screens can follow the same core. Every engine read is a change: those that
/// come while one is waiting for the main actor add nothing to it, so a burst is one refresh.
/// While the app is in the background (Listen playing with the screen locked) nothing is handed
/// out: the screens are not on show, and one refresh follows the return to the foreground.
final class CoreChanges: CoreObserver, @unchecked Sendable {
    private let lock = NSLock()
    private var handlers: [@MainActor () -> Void] = []
    /// A notice is on its way to the main actor and not yet handed out.
    private var pending = false
    /// In the background; `missed`: a change came meanwhile.
    private var background = false
    private var missed = false
    private var observers: [NSObjectProtocol] = []

    init(notifications: NotificationCenter = .default) {
        observers.append(notifications.addObserver(
            forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: nil
        ) { [weak self] _ in
            self?.lock.withLock { self?.background = true }
        })
        observers.append(notifications.addObserver(
            forName: UIApplication.willEnterForegroundNotification, object: nil, queue: nil
        ) { [weak self] _ in
            guard let self else { return }
            let missed = lock.withLock {
                defer { background = false; self.missed = false }
                return self.missed
            }
            if missed { coreChanged() }
        })
    }

    func add(_ handler: @escaping @MainActor () -> Void) {
        lock.withLock { handlers.append(handler) }
    }

    func coreChanged() {
        let first = lock.withLock {
            if background {
                missed = true
                return false
            }
            defer { pending = true }
            return !pending
        }
        guard first else { return }
        Task { @MainActor in
            // Cleared before the handlers run: a change while they read the core is told again.
            let hs = lock.withLock {
                pending = false
                return handlers
            }
            hs.forEach { $0() }
        }
    }
}
