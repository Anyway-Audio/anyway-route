// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation

/// Where the core keeps its state (the devices reached, the streams seen last, its logs).
enum StateDirectory {
    /// `core` in `base`, made if it is not there and kept out of iCloud and computer backups:
    /// what it holds is about this network and this phone only, and is found again.
    static func make(in base: URL) throws -> URL {
        var dir = base.appendingPathComponent("core", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try dir.setResourceValues(values)
        return dir
    }
}
