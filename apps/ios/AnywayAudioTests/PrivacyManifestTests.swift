// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile
import Foundation
import Testing

/// The privacy manifests in the built app (App Store Connect rejects an upload that uses
/// required-reason API without saying why): nothing tracked, nothing collected, and the
/// reasons for what the app and its core use.
struct PrivacyManifestTests {
    private func manifest(_ bundle: Bundle) throws -> [String: Any] {
        let url = try #require(bundle.url(forResource: "PrivacyInfo", withExtension: "xcprivacy"))
        let data = try Data(contentsOf: url)
        return try #require(try PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any])
    }

    /// Category to reasons.
    private func reasons(_ m: [String: Any]) -> [String: [String]] {
        let types = m["NSPrivacyAccessedAPITypes"] as? [[String: Any]] ?? []
        var out: [String: [String]] = [:]
        for t in types {
            if let type = t["NSPrivacyAccessedAPIType"] as? String {
                out[type] = t["NSPrivacyAccessedAPITypeReasons"] as? [String] ?? []
            }
        }
        return out
    }

    private func nothingTracked(_ m: [String: Any]) {
        #expect(m["NSPrivacyTracking"] as? Bool == false)
        #expect((m["NSPrivacyTrackingDomains"] as? [String])?.isEmpty == true)
        #expect((m["NSPrivacyCollectedDataTypes"] as? [Any])?.isEmpty == true)
    }

    @Test func theAppSaysWhy() throws {
        let m = try manifest(Bundle.main)
        nothingTracked(m)
        #expect(reasons(m) == [
            "NSPrivacyAccessedAPICategoryUserDefaults": ["CA92.1"],
            "NSPrivacyAccessedAPICategoryFileTimestamp": ["C617.1"],
            "NSPrivacyAccessedAPICategorySystemBootTime": ["35F9.1"],
        ])
    }

    /// The core's framework is scanned too: Rust std's stat family and mach_absolute_time.
    @Test func theCoresFrameworkSaysWhy() throws {
        let m = try manifest(Bundle(for: MobileCore.self))
        nothingTracked(m)
        #expect(reasons(m) == [
            "NSPrivacyAccessedAPICategoryFileTimestamp": ["C617.1"],
            "NSPrivacyAccessedAPICategorySystemBootTime": ["35F9.1"],
        ])
    }
}
