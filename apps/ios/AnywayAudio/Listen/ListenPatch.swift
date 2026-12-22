// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

/// Changing what each ear plays, by the core's listen rules ([`CoreRules`]): the app holds
/// none of them.
extension ListenPatch {
    /// That ear plays `source`; nil (or channel 0) makes it silent. The other ear is kept.
    mutating func set(_ ear: Ear, _ source: ListenSource?) {
        self = CoreRules.listenSet(self, ear, source)
    }

    /// `source` on that ear, or silent if the ear already plays exactly that source.
    mutating func toggle(_ ear: Ear, _ source: ListenSource) {
        self = CoreRules.listenToggle(self, ear, source)
    }
}
