// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AVFoundation
import UIKit

/// The phone's audio, as listening needs it: taken for playback while a stream plays, let go
/// after. A protocol so that tests use a fake.
protocol AudioSessionControl: AnyObject, Sendable {
    /// Takes the audio for playback; throws when the system refuses (a call, another app).
    func activate() throws
    /// Lets the audio go, so that other apps' sound comes back.
    func deactivate()
}

/// The system's audio session: playback, so it plays with the ringer off, with the screen
/// locked and in the background (the app's audio background mode), through whatever output the
/// person chose (headphones, AirPods, the speaker). Not mixed with other apps' audio, as a
/// music app: other apps' sound stops while Listen plays, and another app that starts its own
/// unmixed audio interrupts Listen (the interruption notification), which pauses it.
final class AudioSession: AudioSessionControl, Sendable {
    func activate() throws {
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.playback, mode: .default)
        try session.setActive(true)
    }

    func deactivate() {
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
}

/// What the system tells listening, from a notification: the audio session's (an
/// interruption, the output gone, the audio services restarted) and the app's (the background
/// and the foreground). What each does is the core's rule (`CoreRules.listenStep`).
enum ListenEvent: Equatable, Sendable {
    /// A call, Siri, or another app's unmixed audio took the audio.
    case interruptionBegan
    /// The audio was handed back; `shouldResume`: the system says to play again.
    case interruptionEnded(shouldResume: Bool)
    /// The output in use went away (headphones pulled out).
    case outputGone
    /// The system's audio services restarted.
    case mediaReset
    case background
    case foreground
    /// The person picked what plays (a tap) or stopped it (not a notification).
    case picked

    /// The notifications listening watches.
    static let names: [Notification.Name] = [
        AVAudioSession.interruptionNotification, AVAudioSession.routeChangeNotification,
        AVAudioSession.mediaServicesWereResetNotification,
        UIApplication.didEnterBackgroundNotification, UIApplication.willEnterForegroundNotification,
    ]

    /// The event a notification carries, if it is one listening acts on.
    init?(_ note: Notification) {
        switch note.name {
        case AVAudioSession.interruptionNotification:
            guard let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
                  let type = AVAudioSession.InterruptionType(rawValue: raw)
            else { return nil }
            switch type {
            case .began:
                self = .interruptionBegan
            case .ended:
                let options = (note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt)
                    .map(AVAudioSession.InterruptionOptions.init(rawValue:)) ?? []
                self = .interruptionEnded(shouldResume: options.contains(.shouldResume))
            @unknown default:
                return nil
            }
        case AVAudioSession.routeChangeNotification:
            guard let raw = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
                  AVAudioSession.RouteChangeReason(rawValue: raw) == .oldDeviceUnavailable
            else { return nil }
            self = .outputGone
        case AVAudioSession.mediaServicesWereResetNotification:
            self = .mediaReset
        case UIApplication.didEnterBackgroundNotification:
            self = .background
        case UIApplication.willEnterForegroundNotification:
            self = .foreground
        default:
            return nil
        }
    }
}

/// Where the listening is, as the core's rule reads it.
enum ListenLife: Equatable, Sendable {
    case idle
    case playing
    /// Paused by an interruption, the patch kept to play again.
    case paused
}

/// What the core's rule says to do after an event.
struct ListenStep: Equatable, Sendable {
    enum Action: Equatable, Sendable { case nothing, pause, resume, forget, stop }
    let action: Action
    /// For the status line; nil: leave it.
    let words: String?
    /// Look at the network again (SAP, the streams).
    let refresh: Bool
}
