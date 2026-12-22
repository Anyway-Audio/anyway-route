// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AVFoundation
import Foundation
import Testing
import UIKit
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

    func began() {
        center.post(
            name: AVAudioSession.interruptionNotification, object: nil,
            userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue])
    }

    func ended(resume: Bool) {
        let options: AVAudioSession.InterruptionOptions = resume ? .shouldResume : []
        center.post(
            name: AVAudioSession.interruptionNotification, object: nil,
            userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.ended.rawValue,
                       AVAudioSessionInterruptionOptionKey: options.rawValue])
    }

    /// A call, Siri or another app's audio pauses: the core stops (the engines' sends to the
    /// phone end), the audio is let go, and the status line says so.
    @Test func interruptionPauses() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        began()
        await m.untilIdle()
        #expect(m.current == nil)
        #expect(m.life == .paused)
        #expect(m.lastProblem == "paused: interrupted")
        #expect(core.calls.last == "stop")
        #expect(session.deactivations == 1)
    }

    /// The system hands the audio back and says to resume: what played plays again.
    @Test func interruptionEndedWithResumePlaysAgain() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        let before = m.current?.patch
        began()
        await m.untilIdle()
        ended(resume: true)
        await m.untilIdle()
        #expect(m.current?.patch == before)
        #expect(m.current?.starting == false)
        #expect(m.life == .playing)
        #expect(m.lastProblem == nil)
        #expect(core.calls.filter { $0.hasPrefix("setListen") }.count == 2)
        #expect(session.activations == 2)
    }

    /// The system hands the audio back without saying to resume: it stays paused, and says
    /// how to play again.
    @Test func interruptionEndedWithoutResumeStaysPaused() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        began()
        await m.untilIdle()
        ended(resume: false)
        await m.untilIdle()
        #expect(m.current == nil)
        #expect(m.life == .idle)
        #expect(m.lastProblem == "paused: interrupted; tap to listen again")
        #expect(core.calls.filter { $0.hasPrefix("setListen") }.count == 1)
        #expect(core.calls.last == "stop")
        // A late resume finds nothing kept.
        ended(resume: true)
        await m.untilIdle()
        #expect(m.current == nil)
    }

    /// Paused by a call and then the headphones pulled out: a resume would play to the
    /// speaker, so the pause is forgotten.
    @Test func outputGoneWhilePausedIsNotResumed() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        began()
        await m.untilIdle()
        center.post(
            name: AVAudioSession.routeChangeNotification, object: nil,
            userInfo: [AVAudioSessionRouteChangeReasonKey: AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue])
        ended(resume: true)
        await m.untilIdle()
        #expect(m.current == nil)
        #expect(m.lastProblem == "stopped: output changed")
    }

    /// A tap while paused plays what is tapped, and a resume after it changes nothing.
    @Test func aPickWhilePausedForgetsThePause() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        began()
        await m.untilIdle()
        m.listen(stage(m), channel: 2)
        await m.untilIdle()
        #expect(m.life == .playing)
        ended(resume: true)
        await m.untilIdle()
        #expect(core.calls.filter { $0.hasPrefix("setListen") }.count == 2)
        #expect(m.current?.patch.left?.channel == 2)
    }

    @Test func mediaServicesResetStops() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        center.post(name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
        await m.untilIdle()
        #expect(m.current == nil)
        #expect(m.lastProblem == "stopped: the phone's audio restarted")
        #expect(core.calls.last == "stop")
    }

    /// The background keeps Listen playing, like a music app (the audio background mode).
    @Test func theBackgroundKeepsPlaying() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        center.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
        await m.untilIdle()
        #expect(m.current != nil)
        #expect(!core.calls.contains("stop"))
        #expect(session.deactivations == 0)
    }

    /// Back in the foreground: still playing, and the network is looked at again (SAP joined
    /// again on the phone's interface now).
    @Test(.timeLimit(.minutes(1))) func theForegroundRefreshesTheNetwork() async throws {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        center.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
        center.post(name: UIApplication.willEnterForegroundNotification, object: nil)
        while !core.calls.contains("networkChanged") {
            try await Task.sleep(for: .milliseconds(10))
        }
        #expect(m.current != nil)
        #expect(!core.calls.contains("stop"))
    }

    /// Notifications posted off the main thread are carried out in the order posted.
    @Test(.timeLimit(.minutes(1))) func eventsFromAnotherThreadKeepTheirOrder() async throws {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        let center = self.center
        await Task.detached {
            center.post(
                name: AVAudioSession.interruptionNotification, object: nil,
                userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.began.rawValue])
            center.post(
                name: AVAudioSession.interruptionNotification, object: nil,
                userInfo: [AVAudioSessionInterruptionTypeKey: AVAudioSession.InterruptionType.ended.rawValue,
                           AVAudioSessionInterruptionOptionKey: AVAudioSession.InterruptionOptions.shouldResume.rawValue])
        }.value
        while core.calls.filter({ $0.hasPrefix("setListen") }).count < 2 {
            try await Task.sleep(for: .milliseconds(10))
        }
        await m.untilIdle()
        #expect(m.life == .playing)
        #expect(m.lastProblem == nil)
    }

    /// The app's Info.plist asks for the audio background mode.
    @Test func theAppMayPlayInTheBackground() {
        let modes = Bundle.main.object(forInfoDictionaryKey: "UIBackgroundModes") as? [String]
        #expect(modes == ["audio"])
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
