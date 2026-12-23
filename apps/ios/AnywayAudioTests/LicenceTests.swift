// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

/// The licence screen's words and the notices bundled with the app.
struct LicenceTests {
    @Test func theStatementNamesTheLicence() {
        #expect(Licence.statement
            == "Anyway Audio is free software under the GNU Affero General Public License, version 3 or later (AGPL-3.0-or-later).")
        #expect(Licence.source.absoluteString == "https://github.com/Anyway-Audio/anyway-route")
    }

    /// The notices of the core's crates are in the app, each with its licence text.
    @Test func theNoticesAreBundled() throws {
        let notices = try #require(Licence.notices())
        let all = notices.joined(separator: "\n\n")
        #expect(notices.first == "Third-party software in `anyway-route-mobile`")
        for crate in ["anyway-stream ", "uniffi ", "objc2 ", "tokio "] {
            #expect(all.contains("- \(crate)"), "\(crate)")
        }
        #expect(all.contains("Mozilla Public License Version 2.0"))
        #expect(!all.contains("(no licence file in the published package)"))
    }
}
