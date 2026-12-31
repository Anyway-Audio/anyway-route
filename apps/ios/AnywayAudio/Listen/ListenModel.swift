// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AVFoundation
import Foundation
import Observation

/// Listening on the phone, Listen L and R (two independent mono receives, each any channel of
/// any stream), and what the core reports for each.
@Observable @MainActor
final class ListenModel {
    struct Current: Equatable, Sendable {
        var patch: ListenPatch
        /// Asked for and not playing yet: the core is still starting it (an engine may take
        /// seconds to start its send to the phone).
        var starting = false
    }

    private let core: RouteCore
    private let session: AudioSessionControl
    /// The time now, on a clock that counts while the phone sleeps (how long a pause lasted).
    private let now: @MainActor () -> ContinuousClock.Instant
    private var observers: [NSObjectProtocol] = []
    private(set) var streams: [StreamRow] = []
    private(set) var current: Current?
    private(set) var report: ListenReport?
    /// Why listening stopped, paused or could not start, in one line; nil when nothing went
    /// wrong.
    var lastProblem: String?
    /// Told when what was picked does not play.
    @ObservationIgnored var failed: @MainActor () -> Void = {}
    /// What played when an interruption paused it, to play again if the system says to resume.
    private(set) var paused: ListenPatch?
    /// When the pause began, for how long it lasted (the core's rule resumes only a short one).
    private var pausedAt: ContinuousClock.Instant?
    private var ticker: Task<Void, Never>?
    /// Events posted off the main thread, carried out by one main-actor task in the order posted.
    private let offMain: AsyncStream<ListenEvent>.Continuation
    private var offMainReader: Task<Void, Never>?

    init(
        core: RouteCore, changes: CoreChanges? = nil,
        session: AudioSessionControl = AudioSession(),
        notifications: NotificationCenter = .default,
        now: @escaping @MainActor () -> ContinuousClock.Instant = { ContinuousClock.now }
    ) {
        self.core = core
        self.session = session
        self.now = now
        let (events, offMain) = AsyncStream.makeStream(of: ListenEvent.self)
        self.offMain = offMain
        changes?.add { [weak self] in self?.refreshStreams() }
        refreshStreams()
        offMainReader = Task { [weak self] in
            for await event in events {
                self?.heard(event)
            }
        }
        for name in ListenEvent.names {
            // No queue: the block runs where the notification is posted. On the main thread it
            // is carried out at once; from another thread (the system may post there) it goes
            // through one stream that the main actor reads, so events keep their order.
            observers.append(notifications.addObserver(forName: name, object: nil, queue: nil) { [weak self, offMain] note in
                guard let event = ListenEvent(note) else { return }
                if Thread.isMainThread {
                    MainActor.assumeIsolated { self?.heard(event) }
                } else {
                    offMain.yield(event)
                }
            })
        }
    }

    deinit {
        offMain.finish()
    }

    /// Where the listening is, for the core's rule.
    var life: ListenLife {
        current != nil ? .playing : paused != nil ? .paused : .idle
    }

    /// What the system told: the core's rule says what it does, and the words; this only
    /// carries it out.
    func heard(_ event: ListenEvent) {
        let pausedFor = pausedAt.map { now() - $0 } ?? .zero
        let step = CoreRules.listenStep(life, event, pausedFor: pausedFor)
        switch step.action {
        case .nothing:
            break
        case .pause:
            // Silent at once, here on the main thread: the core's output is closed before any
            // pick still under way is cut short (review I1 of #138), and that pick sees a newer
            // wish before it could open it again.
            mute()
            let kept = current?.patch
            want(.pause(step.words))
            paused = kept
            pausedAt = now()
        case .resume:
            if let patch = paused { apply(patch) }
        case .forget:
            paused = nil
            pausedAt = nil
            // Not to play again: the audio session kept through the pause is let go now.
            if current == nil { want(.stop(step.words)) }
        case .stop:
            mute()
            stop(reason: step.words)
        }
        if let words = step.words { lastProblem = words }
        if step.refresh { refreshNetwork() }
    }

    /// Silent at once, here on the main thread: the core's output is closed, and known closed
    /// (`live`), so that the next pick opens it again (review of 923738f5) even when a pick
    /// begun before comes back saying it was open.
    private func mute() {
        let core = self.core
        wishes.next { core.setAudioActive(false) }
        live = false
        mutedAt = wishes.now
    }

    /// SAP joined again on the phone's interface now (off the main thread: it waits for the
    /// browse before to end), and the streams read again.
    private func refreshNetwork() {
        let core = self.core
        Task.detached { core.networkChanged() }
        refreshStreams()
    }

    func refreshStreams() {
        streams = core.streams()
    }

    /// A stream the phone knows of, by id (for the names an ear's source shows).
    func stream(_ id: String) -> StreamRow? {
        streams.first { $0.id == id }
    }

    /// That channel of the stream to both Listen L and Listen R (an
    /// explicit both-ears patch), replacing what played. Returns at once: the stream shows as
    /// starting until the core has started it.
    func listen(_ stream: StreamRow, channel: UInt16) {
        guard !stream.stale else {
            lastProblem = "\(stream.displayName) is not being sent now"
            return
        }
        guard !stream.off else {
            lastProblem = "\(stream.displayName) is switched off on its device"
            return
        }
        let source = ListenSource(stream: stream.id, channel: channel)
        var patch = ListenPatch()
        patch.set(.left, source)
        patch.set(.right, source)
        apply(patch)
    }

    /// A row of the Listen page: what it names to each ear, replacing what played (no stop
    /// between).
    func play(left: ListenSource, right: ListenSource) {
        var patch = ListenPatch()
        patch.set(.left, left)
        patch.set(.right, right)
        apply(patch)
    }

    /// Listen R to that channel of Listen L's stream; nil: the same as Listen L.
    func setRight(_ channel: UInt16?) {
        guard var patch = current?.patch, let left = patch.left else { return }
        patch.set(.right, channel.map { ListenSource(stream: left.stream, channel: $0) } ?? left)
        apply(patch)
    }

    /// One ear to any source, or silent (nil); the other ear is kept. Both silent stops.
    func setEar(_ ear: Ear, _ source: ListenSource?) {
        var patch = current?.patch ?? ListenPatch()
        patch.set(ear, source)
        apply(patch)
    }

    /// A tap on a Listen crossing, with the state the person saw: `on`, the ear plays `source`;
    /// off, it goes silent only while it plays exactly `source` (the core's rule). Built on the
    /// core's patch, the one the grid draws, or on the pick still under way, so that a pick on
    /// the other ear made just before is kept.
    func want(_ ear: Ear, _ source: ListenSource, on: Bool) {
        want([(ear, source, on)])
    }

    /// Several ears at once (a TAKE), each by the rule of `want(_:_:on:)`, made into ONE patch and
    /// applied once: nothing stops in between, and an ear that does not change plays on.
    func want(_ ears: [(ear: Ear, source: ListenSource, on: Bool)]) {
        guard !ears.isEmpty else { return }
        apply(ears.reduce(base) { CoreRules.listenWant($0, $1.ear, $1.source, on: $1.on) })
    }

    /// What a tap is built on: the core's patch, the one the grid draws; while a pick waits or is
    /// under way, that pick; while a stop does, nothing (build 3 took the core's patch then, which
    /// still had the ear being stopped, and it came back). A pause keeps its own rule.
    private var base: ListenPatch {
        guard worker != nil else { return core.listenPatch() }
        if let c = current { return c.patch }
        return stopping ? ListenPatch() : core.listenPatch()
    }

    /// An empty patch is the stop path.
    private func apply(_ patch: ListenPatch) {
        if patch.isEmpty {
            stop(reason: nil)
        } else {
            want(.listen(Current(patch: patch, starting: true)))
        }
    }

    func stop(reason: String?) {
        want(.stop(reason))
    }

    func refreshReport() {
        report = current == nil || current?.starting == true ? nil : core.listenReport()
    }

    func exportFiles() -> [URL] {
        do {
            return try core.exportFiles()
        } catch {
            lastProblem = "could not export: \(error)"
            return []
        }
    }

    /// Returns once every pick made so far has been carried out (for tests).
    func untilIdle() async {
        while worker != nil {
            try? await Task.sleep(for: .milliseconds(5))
        }
    }

    // One listen or stop at a time, off the main thread (the core's listen can wait seconds for
    // an engine): what the person asks for shows at once, and a pick made while another is
    // still starting replaces whatever waits and cuts the one under way short, so quick taps
    // never pile up and only the last is carried out.

    private enum Want {
        case listen(Current)
        case stop(String?)
        /// An interruption: the core stops as by a stop, and the audio session is kept (a
        /// pause is not a stop: review I2 of #138), so that the system tells the app when the
        /// interruption ends.
        case pause(String?)
    }

    /// Asked for, not yet begun.
    private var wanted: Want?
    /// The last wish was a stop (not a pause).
    private var stopping = false
    /// Every wish counted, so that the pick under way, off the main thread, can tell that a
    /// newer one (a stop for the headphones pulled, say) came meanwhile and give way to it.
    private let wishes = WishCount()
    private var worker: Task<Void, Never>?
    /// The audio session is held: taken, and not let go (known to the worker's results).
    private var holding = false
    /// The core was told the audio is up (its output open).
    private var live = false
    /// The wish count at the main thread's last silencing: a step begun before it does not
    /// leave the output taken for open.
    private var mutedAt: UInt64 = 0

    private func want(_ w: Want) {
        // A pick or a stop replaces a pause (the core's rule).
        if CoreRules.listenStep(life, .picked).action == .forget { paused = nil }
        switch w {
        case .listen(let c):
            current = c
            report = nil
            lastProblem = nil
        case .stop(let reason), .pause(let reason):
            ticker?.cancel()
            ticker = nil
            current = nil
            report = nil
            lastProblem = reason
        }
        if case .pause = w {} else { pausedAt = nil }
        if case .stop = w { stopping = true } else { stopping = false }
        wishes.next()
        wanted = w
        if worker != nil {
            // Returns at once: the core's listen under way gives up within a poll.
            core.interrupt()
        } else {
            worker = Task { [weak self] in await self?.work() }
        }
    }

    private func work() async {
        while let w = wanted {
            wanted = nil
            let (core, session, holding, live) = (self.core, self.session, self.holding, self.live)
            // No newer wish than this one now (it would be in `wanted`).
            let (wish, wishes) = (wishes.now, self.wishes)
            let done = await Task.detached {
                Self.carryOut(w, core: core, session: session, holding: holding, live: live,
                              wish: wish, wishes: wishes)
            }.value
            self.holding = done.holding
            // Silenced since this step began: the output is closed, whatever it found.
            self.live = done.live && wish >= mutedAt
            // A newer pick waits: this one's result is not shown.
            if wanted == nil { show(w, done.result) }
        }
        worker = nil
    }

    private struct Done: Sendable {
        let holding: Bool
        var live = false
        let result: Result<Void, Problem>
    }

    private struct Problem: Error {
        let text: String
        /// What the core still plays (one ear may play on when the other failed); empty when
        /// nothing does.
        var kept = ListenPatch()
    }

    /// Carries out `w`, off the main thread. Silent first: the core's output is closed before
    /// the core stops (it deletes the engines' sends after, in the background), and the audio
    /// session is let go last (review I1 of #138). A pick gives way to a wish newer than its own
    /// (`wish`) before it opens the output and before it asks the core, so that a stop the main
    /// thread made meanwhile (silent at once) is never undone: the output is opened only under
    /// the count's lock, which the main thread's silencing takes too.
    private nonisolated static func carryOut(
        _ w: Want, core: RouteCore, session: AudioSessionControl, holding: Bool, live: Bool,
        wish: UInt64, wishes: WishCount
    ) -> Done {
        switch w {
        case .stop:
            if holding {
                core.setAudioActive(false)
                core.stop()
                session.deactivate()
            }
            return Done(holding: false, result: .success(()))
        case .pause:
            // The session is kept: never setActive(false) on an interruption.
            if holding {
                core.setAudioActive(false)
                core.stop()
            }
            return Done(holding: holding, result: .success(()))
        case .listen(let c):
            var live = live
            if !holding || !live {
                // After a pause the session is held, but the system took it for the
                // interruption: it is made active again.
                do {
                    try session.activate()
                } catch {
                    if holding { session.deactivate() }
                    return Done(holding: false, result: .failure(Problem(text: "could not start the audio: \(error)")))
                }
                // The session is held now, for whatever comes next to let go.
                guard wishes.unlessNewer(than: wish, { core.setAudioActive(true) }) else {
                    return Done(holding: true, live: live, result: .success(()))
                }
                live = true
            }
            if wishes.now != wish { return Done(holding: true, live: live, result: .success(())) }
            do throws(CoreError) {
                try core.setListen(c.patch)
                return Done(holding: true, live: true, result: .success(()))
            } catch {
                let text = switch error {
                case .refused(let why): why
                case .unreachable: "the stream is not reachable"
                case .notFound: "the stream is gone"
                }
                // One ear failed and the other plays on: keep the session.
                let kept = core.listenPatch()
                if !kept.isEmpty {
                    return Done(holding: true, live: true, result: .failure(Problem(text: text, kept: kept)))
                }
                // The session was taken for this start, or held for one before: let it go,
                // silent first.
                core.setAudioActive(false)
                core.stop()
                session.deactivate()
                return Done(holding: false, result: .failure(Problem(text: text)))
            }
        }
    }

    private func show(_ w: Want, _ result: Result<Void, Problem>) {
        // A pause or a stop shows what want() set.
        guard case .listen(var c) = w else { return }
        switch result {
        case .success:
            c.starting = false
            current = c
            lastProblem = nil
            startTicker()
        case .failure(let p) where !p.kept.isEmpty:
            c.patch = p.kept
            c.starting = false
            current = c
            lastProblem = p.text
            failed()
            startTicker()
        case .failure(let p):
            ticker?.cancel()
            ticker = nil
            current = nil
            report = nil
            lastProblem = p.text
            failed()
        }
    }

    private func startTicker() {
        guard ticker == nil else { return }
        ticker = Task { [weak self] in
            while !Task.isCancelled {
                self?.refreshReport()
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }
}

/// A count of the wishes made on the main thread, read by the worker off it.
final class WishCount: @unchecked Sendable {
    private let lock = NSLock()
    private var count: UInt64 = 0

    /// A new wish, and `then` under the same hold of the lock.
    func next(_ then: () -> Void = {}) {
        lock.withLock {
            count += 1
            then()
        }
    }

    /// `body`, under the lock, only while no wish newer than `wish` was made; whether it ran.
    func unlessNewer(than wish: UInt64, _ body: () -> Void) -> Bool {
        lock.withLock {
            guard count == wish else { return false }
            body()
            return true
        }
    }

    var now: UInt64 {
        lock.withLock { count }
    }
}
