// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

/// What the Listen page's bar at the bottom says.
struct ListenBar: Equatable, Sendable {
    /// What plays: one line, or each ear by itself.
    var lines: [String]
    /// Its state where it is not playing: "Starting", the core's words, or why it failed.
    var second: String?
    var stop: Bool

    init(lines: [String], second: String?, stop: Bool) {
        (self.lines, self.second, self.stop) = (lines, second, stop)
    }

    init(now: ListenNow) {
        self.init(lines: now.what, second: now.status.kind == .playing ? nil : now.status.words, stop: true)
    }
}
