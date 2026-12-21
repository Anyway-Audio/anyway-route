// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The routing page's rules on a phone: flush left, hairlines not cards, black on white (white on
/// black in dark mode), and one accent, red, that means only "needs attention".
enum Style {
    static let attention = Color.red
    static let quiet = Color.secondary
    static let margin: CGFloat = 16
    /// The width of the label column in a detail list (channel names, stat names).
    static let labelColumn: CGFloat = 96
}

extension View {
    /// A section title as the page draws one: small, upper case, quiet.
    func sectionTitle() -> some View {
        font(.caption.weight(.semibold)).textCase(.uppercase).foregroundStyle(Style.quiet)
    }
}
