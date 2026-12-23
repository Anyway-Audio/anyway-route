// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Network

/// Says when the phone's network changes (Wi-Fi to another network, cellular, back): each
/// update of NWPathMonitor after the first, which only says what the network is at start.
final class PathSignal: @unchecked Sendable {
    private let monitor = NWPathMonitor()
    private let queue = DispatchQueue(label: "audio.anyway.app.path")
    /// Only touched on `queue`.
    private var seen = false

    /// Calls `changed` on the main actor at each change.
    func start(_ changed: @escaping @MainActor () -> Void) {
        monitor.pathUpdateHandler = { [weak self] _ in
            guard let self else { return }
            guard seen else { seen = true; return }
            Task { @MainActor in changed() }
        }
        monitor.start(queue: queue)
    }

    func stop() { monitor.cancel() }
}
