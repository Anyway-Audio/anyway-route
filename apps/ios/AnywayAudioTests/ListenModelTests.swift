// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

/// A core whose listen fails with the given error, for the failure path.
final class RefusingCore: RouteCore, @unchecked Sendable {
    let error: CoreError
    init(_ error: CoreError) { self.error = error }
    func screen() -> ScreenData { FakeCore().screen() }
    func act(_ mode: Mode, _ target: Target) throws(CoreError) -> Acted { throw error }
    func linkWord() -> String { "No devices" }
    func listenNote() -> String { "" }
    func setName(device: String, name: String) throws(CoreError) { throw error }
    func setLocation(device: String, text: String) throws(CoreError) { throw error }
    func setPortName(device: String, output: Bool, index: UInt16, name: String) throws(CoreError) { throw error }
    func devices() -> [DeviceRow] { [] }
    func device(id: String) -> DeviceDetail? { nil }
    func setFeed(device: String, output: UInt16, option: FeedOption?) throws(CoreError) {}
    func setSendInput(device: String, send: UInt32, channel: UInt16, input: UInt16?) throws(CoreError) {}
    func addAddress(host: String, port: UInt16) {}
    func streams() -> [StreamRow] { [StreamRow(id: "s-x", name: "X", origin: "Y", format: "44.1 kHz L24", channels: 2)] }
    func setListen(_ patch: ListenPatch) throws(CoreError) { throw error }
    func listenPatch() -> ListenPatch { ListenPatch() }
    func listenReport() -> ListenReport? { nil }
    func stop() {}
    func exportFiles() throws(CoreError) -> [URL] { [] }
    func setAudioActive(_ active: Bool) {}
    func setObserver(_ observer: CoreObserver?) {}
    func search() {}
    func isSearching() -> Bool { false }
    func pair(code: String) throws(CoreError) -> String { throw error }
}

@MainActor
struct ListenModelTests {
    let core = FakeCore()

    /// The Streams screen's tap patches the channel to both ears.
    @Test func listenPatchesBothEars() async throws {
        let model = ListenModel(core: core)
        let stream = try #require(core.streams().first)
        model.listen(stream, channel: 1)
        await model.untilIdle()
        #expect(core.calls.last == "setListen L=\(stream.id):1 R=\(stream.id):1")
        let both = ListenSource(stream: stream.id, channel: 1)
        #expect(model.current?.patch == ListenPatch(left: both, right: both))
        #expect(model.current?.starting == false)
    }

    @Test func rightMovesWithinTheStream() async throws {
        let model = ListenModel(core: core)
        let stream = try #require(core.streams().first)
        model.listen(stream, channel: 1)
        await model.untilIdle()
        model.setRight(2)
        await model.untilIdle()
        #expect(core.calls.last == "setListen L=\(stream.id):1 R=\(stream.id):2")
        model.setRight(nil)
        await model.untilIdle()
        #expect(core.calls.last == "setListen L=\(stream.id):1 R=\(stream.id):1")
    }

    @Test func eachEarTakesItsOwnStream() async throws {
        let model = ListenModel(core: core)
        let streams = core.streams()
        let a = ListenSource(stream: streams[0].id, channel: 1)
        let b = ListenSource(stream: streams[1].id, channel: 2)
        model.setEar(.left, a)
        await model.untilIdle()
        model.setEar(.right, b)
        await model.untilIdle()
        #expect(core.calls.last == "setListen L=\(a.stream):1 R=\(b.stream):2")
        let report = try #require(core.listenReport())
        #expect(report.left?.source == a)
        #expect(report.right?.source == b)
        #expect(report.timing == .byArrival("the streams are not timed by one clock"))
    }

    @Test func anEmptyEarIsSilent() async throws {
        let model = ListenModel(core: core)
        let stream = try #require(core.streams().first)
        model.listen(stream, channel: 1)
        await model.untilIdle()
        model.setEar(.right, nil)
        await model.untilIdle()
        #expect(core.calls.last == "setListen L=\(stream.id):1 R=—")
        model.refreshReport()
        #expect(model.report?.left != nil)
        #expect(model.report?.right == nil)
        #expect(model.report?.timing == .oneEar)
    }

    /// Clearing both ears is the stop path: the core stops, the audio is let go.
    @Test func clearingBothEarsStops() async throws {
        let session = FakeSession()
        let model = ListenModel(core: core, session: session, notifications: NotificationCenter())
        let stream = try #require(core.streams().first)
        model.listen(stream, channel: 1)
        await model.untilIdle()
        model.refreshReport()
        #expect(model.report != nil)
        model.setEar(.left, nil)
        await model.untilIdle()
        #expect(model.current != nil)
        model.setEar(.right, nil)
        await model.untilIdle()
        #expect(model.current == nil)
        #expect(model.report == nil)
        #expect(core.calls.last == "stop")
        #expect(session.deactivations == 1)
        #expect(core.audio == [true, false])
    }

    /// One ear that fails to start leaves the other playing: the session and the ticker are
    /// kept, the problem is shown, and the model shows what the core kept.
    @Test func oneEarRefusedTheOtherPlaysOn() async throws {
        let session = FakeSession()
        let model = ListenModel(core: core, session: session, notifications: NotificationCenter())
        let streams = core.streams()
        core.refuseStream = streams[1].id
        model.listen(streams[0], channel: 1)
        await model.untilIdle()
        model.setEar(.right, ListenSource(stream: streams[1].id, channel: 1))
        await model.untilIdle()
        #expect(model.lastProblem == "Listen R: refused (made up)")
        #expect(model.current?.patch == ListenPatch(left: ListenSource(stream: streams[0].id, channel: 1), right: nil))
        #expect(model.current?.starting == false)
        #expect(session.deactivations == 0)
        #expect(core.audio == [true])
        #expect(!core.calls.contains("stop"))
    }

    @Test func listenReplacesCurrent() async throws {
        let model = ListenModel(core: core)
        let streams = core.streams()
        model.listen(streams[0], channel: 1)
        await model.untilIdle()
        model.listen(streams[1], channel: 3)
        await model.untilIdle()
        // The core's setListen ends what played before itself.
        let tail = Array(core.calls.suffix(2))
        #expect(tail == ["setListen L=\(streams[0].id):1 R=\(streams[0].id):1",
                         "setListen L=\(streams[1].id):3 R=\(streams[1].id):3"])
        #expect(model.current?.patch.left?.stream == streams[1].id)
    }

    @Test func stopClears() async throws {
        let model = ListenModel(core: core)
        let stream = try #require(core.streams().first)
        model.listen(stream, channel: 1)
        await model.untilIdle()
        model.refreshReport()
        #expect(model.report != nil)
        model.stop(reason: nil)
        await model.untilIdle()
        #expect(model.current == nil)
        #expect(model.report == nil)
        #expect(core.calls.last == "stop")
    }

    @Test func listenFailureShowsReason() async throws {
        let refusing = RefusingCore(.refused("format mismatch: 44.1 kHz"))
        let model = ListenModel(core: refusing)
        model.listen(refusing.streams()[0], channel: 1)
        await model.untilIdle()
        #expect(model.lastProblem == "format mismatch: 44.1 kHz")
        #expect(model.current == nil)
    }

    /// A pick returns at once and shows as starting; quick picks while one is still starting
    /// cut it short and only the last is started, so taps never pile up behind a slow engine.
    @Test(.timeLimit(.minutes(1))) func quickPicksStartOnlyTheLast() async throws {
        let model = ListenModel(core: core)
        let streams = core.streams()
        core.holdListens = true
        let began = ContinuousClock.now
        model.listen(streams[0], channel: 1)
        // The first under way in the core (held), then two quick picks.
        try await Task.sleep(for: .milliseconds(30))
        model.listen(streams[1], channel: 1)
        model.listen(streams[2], channel: 2)
        #expect(ContinuousClock.now - began < .milliseconds(200), "a pick waited on the core")
        #expect(model.current?.patch.left?.stream == streams[2].id)
        #expect(model.current?.starting == true)
        #expect(model.report == nil)
        try await Task.sleep(for: .milliseconds(50))
        core.holdListens = false
        await model.untilIdle()
        let listens = core.calls.filter { $0.hasPrefix("setListen") }
        #expect(listens == ["setListen L=\(streams[0].id):1 R=\(streams[0].id):1",
                            "setListen L=\(streams[2].id):2 R=\(streams[2].id):2"])
        #expect(core.calls.contains("interrupt"))
        #expect(model.current?.patch.left?.stream == streams[2].id)
        #expect(model.current?.starting == false)
        #expect(model.lastProblem == nil)
    }

    /// Stop while a listen is still starting cuts it short and nothing plays after.
    @Test(.timeLimit(.minutes(1))) func stopWhileStartingEndsIt() async throws {
        let model = ListenModel(core: core)
        let stream = try #require(core.streams().first)
        core.holdListens = true
        model.listen(stream, channel: 1)
        try await Task.sleep(for: .milliseconds(20))
        model.stop(reason: nil)
        #expect(model.current == nil)
        await model.untilIdle()
        #expect(model.current == nil)
        #expect(model.lastProblem == nil)
        #expect(core.listenReport() == nil)
    }

    @Test func statsFormat() async {
        #expect(StatsFormat.ms(92) == "92 ms")
        #expect(StatsFormat.ms(0.42) == "0.4 ms")
        #expect(StatsFormat.count(1234567) == "1,234,567")
        #expect(StatsFormat.ppm(-3.25) == "\u{2212}3.3 ppm")
        #expect(StatsFormat.ppm(0) == "0.0 ppm")
    }

    /// A stream from the list kept from the last run is not tried until it is seen again.
    @Test func aStaleStreamIsNotListenedTo() async {
        let model = ListenModel(core: core)
        let old = StreamRow(id: "s-old", name: "Old", origin: "", format: "", channels: 2, stale: true)
        model.listen(old, channel: 1)
        await model.untilIdle()
        #expect(!core.calls.contains { $0.hasPrefix("setListen") })
        #expect(model.current == nil)
        #expect(model.lastProblem == "Old is not being sent now")
    }

    /// A send switched off on its engine is listed but not tried.
    @Test func aSwitchedOffStreamIsNotListenedTo() async {
        let model = ListenModel(core: core)
        let off = StreamRow(id: "s-off", name: "Desk", origin: "", format: "", channels: 1, off: true)
        model.listen(off, channel: 1)
        await model.untilIdle()
        #expect(!core.calls.contains { $0.hasPrefix("setListen") })
        #expect(model.current == nil)
        #expect(model.lastProblem == "Desk is switched off on its device")
    }

    /// The line under a stream's name leaves out what is not known and says why one cannot be
    /// listened to.
    @Test func aStreamsLineSaysOffOrNotSentAndNoBlanks() async {
        let on = StreamRow(id: "a", name: "A", origin: "192.0.2.1", format: "L24 48 kHz", channels: 2)
        #expect(StreamsView.detail(on) == "192.0.2.1 · L24 48 kHz · 2 ch")
        let off = StreamRow(id: "b", name: "B", origin: "", format: "", channels: 1, off: true)
        #expect(StreamsView.detail(off) == "off · 1 ch")
        let gone = StreamRow(id: "c", name: "C", origin: "192.0.2.2", format: "", channels: 2, stale: true)
        #expect(StreamsView.detail(gone) == "not sent now · 192.0.2.2 · 2 ch")
    }

    /// A stream nothing arrives from is said plainly not to be heard, rather than shown as
    /// silence; one playing is not.
    @Test func aStreamNothingArrivesFromIsSaidNotToBeHeard() async {
        func stats(_ state: String, unheard: Bool) -> ListenStats {
            ListenStats(state: state, received: 0, lost: 0, late: 0, duplicated: 0, reordered: 0,
                        dropouts: 0, underrunFrames: 0, resyncs: 0, jitterMs: .nan,
                        longestDropoutMs: .nan, delayMs: .nan, marginMs: .nan,
                        rateCorrectionPpm: .nan, unheard: unheard)
        }
        let wifi = stats("not heard: this Wi-Fi does not pass multicast to the phone", unheard: true)
        #expect(StatsFormat.notice(wifi)
            == "Not heard: this Wi-Fi does not pass multicast to the phone.")
        #expect(StatsFormat.notice(stats("playing", unheard: false)) == nil)
        #expect(StatsFormat.notice(stats("starting", unheard: false)) == nil)
    }

    /// A count the core does not have (jitter, which Route does not give yet, is NaN) shows as
    /// a dash; it must never stop the app.
    @Test func aValueNotKnownShowsAsADash() async {
        #expect(StatsFormat.ms(.nan) == "\u{2014}")
        #expect(StatsFormat.ms(.infinity) == "\u{2014}")
        #expect(StatsFormat.ms(-.infinity) == "\u{2014}")
        #expect(StatsFormat.ppm(.nan) == "\u{2014}")
        #expect(StatsFormat.ms(1e300) == "\u{2014}")
        #expect(StatsFormat.ms(2.25) == "2.3 ms")
    }
}
