// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

/// A core whose listen fails with the given error, for the failure path.
final class RefusingCore: RouteCore, @unchecked Sendable {
    let error: CoreError
    init(_ error: CoreError) { self.error = error }
    func devices() -> [DeviceRow] { [] }
    func device(id: String) -> DeviceDetail? { nil }
    func setFeed(device: String, output: UInt16, option: FeedOption?) throws(CoreError) {}
    func setSendInput(device: String, send: UInt32, channel: UInt16, input: UInt16?) throws(CoreError) {}
    func addAddress(host: String, port: UInt16) {}
    func streams() -> [StreamRow] { [StreamRow(id: "s-x", name: "X", origin: "Y", format: "44.1 kHz L24", channels: 2)] }
    func listen(stream: String, channels: [UInt16]) throws(CoreError) { throw error }
    func stop() {}
    func stats() -> ListenStats? { nil }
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

    @Test func listenStartsDualMono() throws {
        let model = ListenModel(core: core)
        let stream = try #require(core.streams().first)
        model.listen(stream, channel: 1)
        #expect(core.calls.last == "listen \(stream.id) [1]")
        #expect(model.current?.selection.isDualMono == true)
    }

    @Test func addChannelGoesStereo() throws {
        let model = ListenModel(core: core)
        let stream = try #require(core.streams().first)
        model.listen(stream, channel: 1)
        model.addChannel(2)
        #expect(core.calls.last == "listen \(stream.id) [1, 2]")
        #expect(model.current?.selection.channels == [1, 2])
    }

    @Test func removeSecondGoesBackToDualMono() throws {
        let model = ListenModel(core: core)
        let stream = try #require(core.streams().first)
        model.listen(stream, channel: 1)
        model.addChannel(2)
        model.removeSecond()
        #expect(core.calls.last == "listen \(stream.id) [1]")
    }

    @Test func listenReplacesCurrent() throws {
        let model = ListenModel(core: core)
        let streams = core.streams()
        model.listen(streams[0], channel: 1)
        model.listen(streams[1], channel: 3)
        let tail = Array(core.calls.suffix(2))
        #expect(tail == ["stop", "listen \(streams[1].id) [3]"])
        #expect(model.current?.stream == streams[1])
    }

    @Test func stopClears() throws {
        let model = ListenModel(core: core)
        let stream = try #require(core.streams().first)
        model.listen(stream, channel: 1)
        model.refreshStats()
        #expect(model.stats != nil)
        model.stop(reason: nil)
        #expect(model.current == nil)
        #expect(model.stats == nil)
        #expect(core.calls.last == "stop")
    }

    @Test func listenFailureShowsReason() throws {
        let refusing = RefusingCore(.refused("format mismatch: 44.1 kHz"))
        let model = ListenModel(core: refusing)
        model.listen(refusing.streams()[0], channel: 1)
        #expect(model.lastProblem == "format mismatch: 44.1 kHz")
        #expect(model.current == nil)
    }

    @Test func statsFormat() {
        #expect(StatsFormat.ms(92) == "92 ms")
        #expect(StatsFormat.ms(0.42) == "0.4 ms")
        #expect(StatsFormat.count(1234567) == "1,234,567")
        #expect(StatsFormat.ppm(-3.25) == "\u{2212}3.3 ppm")
        #expect(StatsFormat.ppm(0) == "0.0 ppm")
    }

    /// A stream from the list kept from the last run is not tried until it is seen again.
    @Test func aStaleStreamIsNotListenedTo() {
        let model = ListenModel(core: core)
        let old = StreamRow(id: "s-old", name: "Old", origin: "", format: "", channels: 2, stale: true)
        model.listen(old, channel: 1)
        #expect(!core.calls.contains { $0.hasPrefix("listen") })
        #expect(model.current == nil)
        #expect(model.lastProblem == "Old is not being sent now")
    }

    /// A send switched off on its engine is listed but not tried.
    @Test func aSwitchedOffStreamIsNotListenedTo() {
        let model = ListenModel(core: core)
        let off = StreamRow(id: "s-off", name: "Desk", origin: "", format: "", channels: 1, off: true)
        model.listen(off, channel: 1)
        #expect(!core.calls.contains { $0.hasPrefix("listen") })
        #expect(model.current == nil)
        #expect(model.lastProblem == "Desk is switched off on its device")
    }

    /// The line under a stream's name leaves out what is not known and says why one cannot be
    /// listened to.
    @Test func aStreamsLineSaysOffOrNotSentAndNoBlanks() {
        let on = StreamRow(id: "a", name: "A", origin: "192.0.2.1", format: "L24 48 kHz", channels: 2)
        #expect(StreamsView.detail(on) == "192.0.2.1 · L24 48 kHz · 2 ch")
        let off = StreamRow(id: "b", name: "B", origin: "", format: "", channels: 1, off: true)
        #expect(StreamsView.detail(off) == "off · 1 ch")
        let gone = StreamRow(id: "c", name: "C", origin: "192.0.2.2", format: "", channels: 2, stale: true)
        #expect(StreamsView.detail(gone) == "not sent now · 192.0.2.2 · 2 ch")
    }

    /// A stream nothing arrives from is said plainly not to be heard, rather than shown as
    /// silence; one playing is not.
    @Test func aStreamNothingArrivesFromIsSaidNotToBeHeard() {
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
    @Test func aValueNotKnownShowsAsADash() {
        #expect(StatsFormat.ms(.nan) == "\u{2014}")
        #expect(StatsFormat.ms(.infinity) == "\u{2014}")
        #expect(StatsFormat.ms(-.infinity) == "\u{2014}")
        #expect(StatsFormat.ppm(.nan) == "\u{2014}")
        #expect(StatsFormat.ms(1e300) == "\u{2014}")
        #expect(StatsFormat.ms(2.25) == "2.3 ms")
    }
}
