// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation

/// The one observer the app sets on the core: it hands every change to whoever asked, on the main
/// actor, so several screens can follow the same core. Every engine read is a change: those that
/// come while one is waiting for the main actor add nothing to it, so a burst is one refresh.
final class CoreChanges: CoreObserver, @unchecked Sendable {
    private let lock = NSLock()
    private var handlers: [@MainActor () -> Void] = []
    /// A notice is on its way to the main actor and not yet handed out.
    private var pending = false

    func add(_ handler: @escaping @MainActor () -> Void) {
        lock.withLock { handlers.append(handler) }
    }

    func coreChanged() {
        let first = lock.withLock {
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
