// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import UIKit

/// What a finger is told.
enum Feel: Equatable, Sendable {
    /// A press did what it does: light.
    case press
    /// It did nothing, or a device refused it: the system's warning.
    case refused
    /// TAKE is done, all of it: the system's success.
    case taken
    /// The lock went to Direct: heavy.
    case direct
}

/// The system's own feedback, one generator a kind, kept: made for one press, a generator is gone
/// before it plays. An iPad has none, and Settings can turn it off: then nothing comes.
@MainActor
enum Haptics {
    private static let light = UIImpactFeedbackGenerator(style: .light)
    private static let heavy = UIImpactFeedbackGenerator(style: .heavy)
    private static let notice = UINotificationFeedbackGenerator()

    /// A finger came down: what it may bring comes without delay.
    static func prepare() {
        light.prepare()
        notice.prepare()
    }

    static func play(_ feel: Feel) {
        switch feel {
        case .press: light.impactOccurred()
        case .refused: notice.notificationOccurred(.warning)
        case .taken: notice.notificationOccurred(.success)
        case .direct: heavy.impactOccurred()
        }
    }
}
