// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The routing page's rules on a phone: flush left, hairlines not cards, black on white (white on
/// black in dark mode), and one accent, red, that means only "needs attention".
enum Style {
    static let attention = Color.red
    static let quiet = Color.secondary
    static let margin: CGFloat = 16
    /// The page's 8 pt unit, a cell, and a thing to hit.
    static let unit: CGFloat = 8
    static let cell: CGFloat = 24
    static let target: CGFloat = 44
    /// How long the lock is held for Direct: longer than a slow tap, and shown while it is held.
    static let holdDirect = 1.0
    /// The page's two hairlines and their colours.
    static let line: CGFloat = 1
    static let rule: CGFloat = 2
    static let lineColor = Color.primary.opacity(0.12)
    /// The matrix's grid lines, over every crossing, white or shaded (the owner's choice, as the
    /// page's): 25 % black in light, 30 % white in dark. The rules between devices and the other
    /// hairlines keep their own.
    static let gridLine = Color(UIColor {
        $0.userInterfaceStyle == .dark ? UIColor(white: 1, alpha: 0.30) : UIColor(white: 0, alpha: 0.25)
    })
    static let gridLineAlpha: (light: CGFloat, dark: CGFloat) = (0.25, 0.30)
    static let ruleColor = Color.primary.opacity(0.85)
    static let mute = Color.primary.opacity(0.5)
    /// The page's `--hl` (a lit path, a crossing that routes nothing) and `--bg`.
    static let highlight = Color(UIColor {
        UIColor.label.withAlphaComponent($0.userInterfaceStyle == .dark ? 0.08 : 0.05)
    })
    static let background = Color(.systemBackground)
}

/// The system's typeface at one of the page's sizes, growing with Dynamic Type.
private struct PageText: ViewModifier {
    @ScaledMetric private var size: CGFloat
    private let weight: Font.Weight
    private let caps: Bool

    init(size: CGFloat, weight: Font.Weight, caps: Bool) {
        _size = ScaledMetric(wrappedValue: size, relativeTo: caps ? .caption2 : .body)
        self.weight = weight
        self.caps = caps
    }

    func body(content: Content) -> some View {
        content
            .font(.system(size: size, weight: weight).monospacedDigit())
            .textCase(caps ? .uppercase : nil)
            .tracking(caps ? size * 0.08 : 0)
    }
}

extension View {
    /// The page's body text: 13 pt.
    func pageText(weight: Font.Weight = .regular) -> some View {
        modifier(PageText(size: 13, weight: weight, caps: false))
    }

    /// The page's headings and controls: 11 pt small capitals, tracked 0.08 em.
    func smallCaps(weight: Font.Weight = .regular) -> some View {
        modifier(PageText(size: 11, weight: weight, caps: true))
    }
}
