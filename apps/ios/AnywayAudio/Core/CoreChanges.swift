// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation

/// The one observer the app sets on the core: it hands every change to whoever asked, on the main
/// actor, so several screens can follow the same core.
final class CoreChanges: CoreObserver, @unchecked Sendable {
    private let lock = NSLock()
    private var handlers: [@MainActor () -> Void] = []

    func add(_ handler: @escaping @MainActor () -> Void) {
        lock.withLock { handlers.append(handler) }
    }

    func coreChanged() {
        let hs = lock.withLock { handlers }
        Task { @MainActor in hs.forEach { $0() } }
    }
}
