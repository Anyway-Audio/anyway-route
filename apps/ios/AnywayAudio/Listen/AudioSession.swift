// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AVFoundation

/// The phone's audio, as listening needs it: taken for playback while a stream plays, let go
/// after. A protocol so that tests use a fake.
protocol AudioSessionControl: AnyObject, Sendable {
    /// Takes the audio for playback; throws when the system refuses (a call, another app).
    func activate() throws
    /// Lets the audio go, so that other apps' sound comes back.
    func deactivate()
}

/// The system's audio session: playback, so it plays with the ringer off, through whatever
/// output the person chose (headphones, AirPods, the speaker).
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

/// What the system tells listening about the audio, from an audio session notification.
enum AudioEvent: Equatable {
    /// A call or another app took the audio.
    case interrupted
    /// The output in use went away (headphones unplugged): the system would play the rest to
    /// the speaker, which a person listening on headphones never wants.
    case outputGone

    /// The event a notification carries, if it is one listening acts on.
    init?(_ note: Notification) {
        switch note.name {
        case AVAudioSession.interruptionNotification:
            guard let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
                  AVAudioSession.InterruptionType(rawValue: raw) == .began
            else { return nil }
            self = .interrupted
        case AVAudioSession.routeChangeNotification:
            guard let raw = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt,
                  AVAudioSession.RouteChangeReason(rawValue: raw) == .oldDeviceUnavailable
            else { return nil }
            self = .outputGone
        default:
            return nil
        }
    }

    /// Why listening stopped, as the Listening tab says it.
    var reason: String {
        switch self {
        case .interrupted: "stopped: interrupted"
        case .outputGone: "stopped: output changed"
        }
    }
}
