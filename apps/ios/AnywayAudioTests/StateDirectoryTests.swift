// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

struct StateDirectoryTests {
    @Test func theCoresStateIsMadeAndKeptOutOfBackups() throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: base) }
        // Its place alone makes nothing: the core finds no folder at the first start of all.
        #expect(!FileManager.default.fileExists(atPath: StateDirectory.path(in: base).path))
        let dir = try StateDirectory.make(in: base)
        #expect(dir.lastPathComponent == "core")
        #expect(FileManager.default.fileExists(atPath: dir.path))
        let values = try dir.resourceValues(forKeys: [.isExcludedFromBackupKey])
        #expect(values.isExcludedFromBackup == true)
        // Again (each start): the same, no error.
        #expect(try StateDirectory.make(in: base) == dir)
    }
}
