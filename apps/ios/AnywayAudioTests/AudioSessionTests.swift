// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AVFoundation
import Foundation
import Testing
@testable import AnywayAudio

/// A session that counts what it was asked, and can refuse to start.
final class FakeSession: AudioSessionControl, @unchecked Sendable {
    var activations = 0
    var deactivations = 0
    var refuse: (any Error)?

    func activate() throws {
        if let refuse { throw refuse }
        activations += 1
    }

    func deactivate() {
        deactivations += 1
    }
}

struct Refused: Error, CustomStringConvertible {
    var description: String { "another app has the audio" }
}

@MainActor
struct AudioSessionTests {
    let core = FakeCore()
    let session = FakeSession()
    let center = NotificationCenter()

    func model() -> ListenModel {
        ListenModel(core: core, session: session, notifications: center)
    }

    func stage(_ m: ListenModel) -> StreamRow {
        m.streams.first { $0.id == "s-stage" }!
    }

    @Test func activatedOnListen() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        #expect(session.activations == 1)
        #expect(m.current != nil)
    }

    @Test func deactivatedOnStop() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        m.stop(reason: nil)
        await m.untilIdle()
        #expect(session.deactivations == 1)
    }

    @Test func interruptionStops() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        center.post(
            name: AVAudioSession.interruptionNotification, object: nil,
            userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue])
        await m.untilIdle()
        #expect(m.current == nil)
        #expect(m.lastProblem == "stopped: interrupted")
        #expect(core.calls.last == "stop")
    }

    @Test func interruptionEndedChangesNothing() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        center.post(
            name: AVAudioSession.interruptionNotification, object: nil,
            userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.ended.rawValue])
        await m.untilIdle()
        #expect(m.current != nil)
    }

    @Test func oldDeviceUnavailableStops() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        center.post(
            name: AVAudioSession.routeChangeNotification, object: nil,
            userInfo: [AVAudioSessionRouteChangeReasonKey: AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue])
        await m.untilIdle()
        #expect(m.current == nil)
        #expect(m.lastProblem == "stopped: output changed")
    }

    @Test func otherRouteChangesKeepListening() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        center.post(
            name: AVAudioSession.routeChangeNotification, object: nil,
            userInfo: [AVAudioSessionRouteChangeReasonKey: AVAudioSession.RouteChangeReason.newDeviceAvailable.rawValue])
        await m.untilIdle()
        #expect(m.current != nil)
    }

    @Test func theCoreIsToldWhenTheAudioIsHadAndLetGo() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        #expect(core.audio == [true])
        m.stop(reason: nil)
        await m.untilIdle()
        #expect(core.audio == [true, false])
    }

    @Test func activateFailureShowsReason() async {
        session.refuse = Refused()
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        #expect(m.current == nil)
        #expect(m.lastProblem == "could not start the audio: another app has the audio")
        #expect(!core.calls.contains { $0.hasPrefix("setListen") })
    }

    @Test func notificationsWhileNotListeningChangeNothing() async {
        let m = model()
        center.post(
            name: AVAudioSession.interruptionNotification, object: nil,
            userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue])
        await m.untilIdle()
        #expect(m.lastProblem == nil)
        #expect(session.deactivations == 0)
    }
}
