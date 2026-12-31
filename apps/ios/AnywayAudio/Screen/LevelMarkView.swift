// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// What the matrix's headers need of the levels.
struct Levels {
    let board: LevelBoard
    let words: (String) -> String
}

/// The mark at a channel's row (lying) or column (upright, filled from below): a dotted line
/// where nothing is measured, an empty frame for silence, a bar for sound, and at clip a full bar
/// with an end that stands out of it. Its place is kept in every state.
struct LevelMarkView: View {
    let cell: LevelCell
    let length: CGFloat
    var upright = false
    let words: (String) -> String

    /// A row's length: what leaves "Wedge 1" whole beside it.
    nonisolated static let row: CGFloat = 36
    nonisolated static let thick: CGFloat = 5
    /// How far the clip's end stands out on each side.
    nonisolated static let out: CGFloat = 2

    var body: some View {
        // Read here, not in the canvas: this view alone is drawn again when the mark moves.
        let mark = cell.mark
        let across = Self.thick + 2 * Self.out
        Canvas { context, _ in
            // Drawn lying; upright is the same turned, filled from the foot.
            if upright {
                context.translateBy(x: 0, y: length)
                context.rotate(by: .degrees(-90))
            }
            let frame = CGRect(x: 0.5, y: Self.out + 0.5, width: length - 1, height: Self.thick - 1)
            func fill(_ to: CGFloat) {
                context.fill(Path(CGRect(x: 0, y: Self.out, width: to, height: Self.thick)), with: .color(.primary))
            }
            switch mark.state {
            case .notMeasured:
                var line = Path()
                line.move(to: CGPoint(x: 0, y: frame.midY))
                line.addLine(to: CGPoint(x: length, y: frame.midY))
                context.stroke(line, with: .color(Style.mute), style: StrokeStyle(lineWidth: 1, dash: [1, 3]))
            case .silent:
                context.stroke(Path(frame), with: .color(Style.mute), lineWidth: 1)
            case .signal:
                context.stroke(Path(frame), with: .color(Style.mute), lineWidth: 1)
                fill(length * CGFloat(min(mark.bar, 12)) / 12)
            case .clip:
                fill(length)
                context.fill(Path(CGRect(x: length - 4, y: 0, width: 4, height: across)),
                             with: .color(Style.attention))
            }
        }
        .frame(width: upright ? across : length, height: upright ? length : across)
        .accessibilityElement()
        .accessibilityLabel(words(mark.key))
    }
}
