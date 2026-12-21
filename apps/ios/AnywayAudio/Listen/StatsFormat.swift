// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation

/// Numbers as the stats screen shows them: values, not sentences.
enum StatsFormat {
    private static let minus = "\u{2212}"
    /// What a value not known shows as (NaN, infinite, or past what a count can be).
    static let notKnown = "\u{2014}"

    /// A value that can be shown: finite and within what Int holds once in tenths.
    private static func shown(_ value: Double) -> Bool {
        value.isFinite && abs(value) < 1e15
    }

    /// Whole milliseconds from 10 ms up, one decimal below.
    static func ms(_ value: Double) -> String {
        guard shown(value) else { return notKnown }
        return abs(value) >= 10 ? "\(Int(value.rounded())) ms" : "\(oneDecimal(value)) ms"
    }

    /// What to tell the person when the stream is not heard (the core's state, as a sentence);
    /// nil while it is, or may yet be.
    static func notice(_ s: ListenStats) -> String? {
        guard s.unheard, let first = s.state.first else { return nil }
        return first.uppercased() + s.state.dropFirst() + "."
    }

    static func count(_ value: UInt64) -> String {
        value.formatted(.number.grouping(.automatic).locale(Locale(identifier: "en_US")))
    }

    static func ppm(_ value: Double) -> String {
        guard shown(value) else { return notKnown }
        return "\(oneDecimal(value)) ppm"
    }

    /// One decimal, halves away from zero, a true minus sign.
    private static func oneDecimal(_ value: Double) -> String {
        let tenths = Int((value * 10).rounded())
        let sign = tenths < 0 ? minus : ""
        let a = abs(tenths)
        return "\(sign)\(a / 10).\(a % 10)"
    }
}
