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
    /// Where what it is asked is marked, in one order with the core's audio and stops.
    var marks: FakeCore?
    /// When set, an activation waits for it (a session slow to start, the first time).
    var holdActivate: DispatchSemaphore?

    func activate() throws {
        holdActivate?.wait()
        if let refuse { throw refuse }
        activations += 1
        marks?.mark("session on")
    }

    func deactivate() {
        deactivations += 1
        marks?.mark("session off")
    }
}

/// A clock a test moves on by hand.
@MainActor
final class TestClock {
    private(set) var now = ContinuousClock.now
    func advance(_ d: Duration) { now += d }
}

struct Refused: Error, CustomStringConvertible {
    var description: String { "another app has the audio" }
}

@MainActor
struct AudioSessionTests {
    let core = FakeCore()
    let session = FakeSession()
    let center = NotificationCenter()

    /// The time the model reads (a test moves it on).
    let clock = TestClock()

    func model() -> ListenModel {
        session.marks = core
        let clock = self.clock
        return ListenModel(core: core, session: session, notifications: center, now: { clock.now })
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
    /// phone end) and the status line says so. The audio session is kept (review I2 of #138).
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
        #expect(session.deactivations == 0)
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
        // Not to play again: the audio kept through the pause is let go now.
        #expect(session.deactivations == 1)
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

    func outputGone() {
        center.post(
            name: AVAudioSession.routeChangeNotification, object: nil,
            userInfo: [AVAudioSessionRouteChangeReasonKey: AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue])
    }

    /// Review I1 of #138: the headphones pulled out, the phone goes silent first (the core's
    /// output closed), then the core stops (it deletes the engines' sends after, itself), then
    /// the audio is let go. It never plays on to the speaker.
    @Test func outputGoneIsSilentFirst() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        outputGone()
        await m.untilIdle()
        #expect(Array(core.order.suffix(3)) == ["audio off", "stop", "session off"])
        #expect(m.current == nil)
        #expect(m.lastProblem == "stopped: output changed")
    }

    /// Silent at once, even while a pick is still starting (a slow engine): the output is closed
    /// before the pick under way is cut short.
    @Test func outputGoneIsSilentAtOnceWhileAPickStarts() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        core.holdListens = true
        m.listen(stage(m), channel: 2)
        try? await Task.sleep(for: .milliseconds(50))
        outputGone()
        // No wait: the main thread closed the output itself.
        #expect(core.order.last == "audio off")
        core.holdListens = false
        await m.untilIdle()
        #expect(m.current == nil)
        #expect(Array(core.order.suffix(2)) == ["stop", "session off"])
        #expect(m.lastProblem == "stopped: output changed")
    }

    /// Review of 73c34d23: the headphones pulled while the first listen's audio session is
    /// still starting. The main thread closes the output at once; the pick under way, carried
    /// out after, must not open it again (the speaker would play for a moment) nor ask the core
    /// to listen: the stop that came meanwhile wins.
    @Test func outputGoneWhileTheFirstListenStartsIsNeverUnmuted() async {
        let m = model()
        let slow = DispatchSemaphore(value: 0)
        session.holdActivate = slow
        m.listen(stage(m), channel: 1)
        try? await Task.sleep(for: .milliseconds(50))
        outputGone()
        #expect(core.order.last == "audio off")
        slow.signal()
        await m.untilIdle()
        let silenced = core.order.firstIndex(of: "audio off") ?? core.order.endIndex
        #expect(!core.order[silenced...].contains("audio on"), "\(core.order)")
        #expect(!core.calls.contains { $0.hasPrefix("setListen") }, "\(core.calls)")
        #expect(m.current == nil)
        // The session taken for the pick is let go.
        #expect(core.order.last == "session off", "\(core.order)")
        #expect(m.lastProblem == "stopped: output changed")
    }

    /// Review of 923738f5: the headphones pulled while a second pick is still starting, then
    /// Listen again before that pick has given way. The main thread closed the output; the
    /// worker must not take it as still open (it would read "playing" and be silent): the
    /// output is opened again for the new pick.
    @Test func listenAgainAfterTheOutputWentDuringAPickOpensTheOutputAgain() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        core.holdListens = true
        m.listen(stage(m), channel: 2)
        try? await Task.sleep(for: .milliseconds(50))
        outputGone()
        m.listen(stage(m), channel: 1)
        core.holdListens = false
        await m.untilIdle()
        let silenced = core.order.lastIndex(of: "audio off") ?? core.order.endIndex
        #expect(core.order[silenced...].contains("audio on"), "\(core.order)")
        #expect(m.current?.starting == false)
    }

    /// Review I2 of #138: a pause is not a stop. The output is closed and the core stops, but
    /// the audio session is not let go during the interruption, so that the system tells the
    /// app when it ends.
    @Test func aPauseKeepsTheAudioSession() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        began()
        await m.untilIdle()
        #expect(Array(core.order.suffix(2)) == ["audio off", "stop"])
        #expect(session.deactivations == 0)
        #expect(!core.order.contains("session off"))
    }

    /// Review m2 of #138: the system says to resume after an interruption of under 10 minutes:
    /// it plays again by itself.
    @Test func aShortInterruptionResumes() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        began()
        await m.untilIdle()
        clock.advance(.seconds(9 * 60 + 59))
        ended(resume: true)
        await m.untilIdle()
        #expect(m.life == .playing)
        #expect(core.calls.filter { $0.hasPrefix("setListen") }.count == 2)
    }

    /// Review m2 of #138: after 10 minutes or more, even when the system says to resume, it
    /// waits for a tap, and lets the audio go.
    @Test func aLongInterruptionWaitsForATap() async {
        let m = model()
        m.listen(stage(m), channel: 1)
        await m.untilIdle()
        began()
        await m.untilIdle()
        clock.advance(.seconds(10 * 60))
        ended(resume: true)
        await m.untilIdle()
        #expect(m.life == .idle)
        #expect(m.current == nil)
        #expect(m.lastProblem == "paused: interrupted; tap to listen again")
        #expect(core.calls.filter { $0.hasPrefix("setListen") }.count == 1)
        #expect(session.deactivations == 1)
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
