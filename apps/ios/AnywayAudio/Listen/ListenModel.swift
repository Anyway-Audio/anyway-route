// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AVFoundation
import Foundation
import Observation

/// Listening to one stream at a time on the phone, and the stats the core reports for it.
@Observable @MainActor
final class ListenModel {
    struct Current: Equatable, Sendable {
        let stream: StreamRow
        var selection: ListenSelection
        /// Asked for and not playing yet: the core is still starting it (an engine may take
        /// seconds to start its send to the phone).
        var starting = false
    }

    private let core: RouteCore
    private let session: AudioSessionControl
    private var observers: [NSObjectProtocol] = []
    private(set) var streams: [StreamRow] = []
    private(set) var current: Current?
    private(set) var stats: ListenStats?
    /// Why listening stopped or could not start, in one line; nil when nothing went wrong.
    var lastProblem: String?
    private var ticker: Task<Void, Never>?

    init(
        core: RouteCore, changes: CoreChanges? = nil,
        session: AudioSessionControl = AudioSession(),
        notifications: NotificationCenter = .default
    ) {
        self.core = core
        self.session = session
        changes?.add { [weak self] in self?.refreshStreams() }
        refreshStreams()
        for name in [AVAudioSession.interruptionNotification, AVAudioSession.routeChangeNotification] {
            // No queue: the block runs where the notification is posted (the system may post
            // from another thread), and hops to the main actor from there.
            observers.append(notifications.addObserver(forName: name, object: nil, queue: nil) { [weak self] note in
                guard let event = AudioEvent(note) else { return }
                if Thread.isMainThread {
                    MainActor.assumeIsolated { self?.heard(event) }
                } else {
                    Task { @MainActor in self?.heard(event) }
                }
            })
        }
    }

    /// The system took the audio, or the output went: stop, and say why.
    func heard(_ event: AudioEvent) {
        guard current != nil else { return }
        stop(reason: event.reason)
    }

    func refreshStreams() {
        streams = core.streams()
    }

    /// Listens to one channel of a stream in both outputs (dual mono), stopping any other first.
    /// Returns at once: the stream shows as starting until the core has started it.
    func listen(_ stream: StreamRow, channel: UInt16) {
        guard !stream.stale else {
            lastProblem = "\(stream.displayName) is not being sent now"
            return
        }
        guard !stream.off else {
            lastProblem = "\(stream.displayName) is switched off on its device"
            return
        }
        want(.listen(Current(stream: stream, selection: ListenSelection(first: channel), starting: true)))
    }

    /// A second channel: stereo, the first left and this one right.
    func addChannel(_ channel: UInt16) {
        guard var c = current else { return }
        c.selection.add(channel)
        c.starting = true
        want(.listen(c))
    }

    func removeSecond() {
        guard var c = current else { return }
        c.selection.removeSecond()
        c.starting = true
        want(.listen(c))
    }

    func stop(reason: String?) {
        want(.stop(reason))
    }

    func refreshStats() {
        stats = current == nil || current?.starting == true ? nil : core.stats()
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
    }

    /// Asked for, not yet begun.
    private var wanted: Want?
    private var worker: Task<Void, Never>?
    /// The audio session is held and the core may be playing (known to the worker's results).
    private var holding = false

    private func want(_ w: Want) {
        switch w {
        case .listen(let c):
            current = c
            stats = nil
            lastProblem = nil
        case .stop(let reason):
            ticker?.cancel()
            ticker = nil
            current = nil
            stats = nil
            lastProblem = reason
        }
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
            let (core, session, holding) = (self.core, self.session, self.holding)
            let done = await Task.detached { Self.carryOut(w, core: core, session: session, holding: holding) }.value
            self.holding = done.holding
            // A newer pick waits: this one's result is not shown.
            if wanted == nil { show(w, done.result) }
        }
        worker = nil
    }

    private struct Done: Sendable {
        let holding: Bool
        let result: Result<Void, Problem>
    }

    private struct Problem: Error {
        let text: String
    }

    /// Carries out `w`, off the main thread.
    private nonisolated static func carryOut(
        _ w: Want, core: RouteCore, session: AudioSessionControl, holding: Bool
    ) -> Done {
        switch w {
        case .stop:
            if holding {
                core.stop()
                session.deactivate()
                core.setAudioActive(false)
            }
            return Done(holding: false, result: .success(()))
        case .listen(let c):
            if !holding {
                do {
                    try session.activate()
                } catch {
                    return Done(holding: false, result: .failure(Problem(text: "could not start the audio: \(error)")))
                }
                core.setAudioActive(true)
            }
            do throws(CoreError) {
                try core.listen(stream: c.stream.id, channels: c.selection.channels)
                return Done(holding: true, result: .success(()))
            } catch {
                // The session was taken for this start, or held for one before: let it go.
                core.stop()
                session.deactivate()
                core.setAudioActive(false)
                let text = switch error {
                case .refused(let why): why
                case .unreachable: "the stream is not reachable"
                case .notFound: "the stream is gone"
                }
                return Done(holding: false, result: .failure(Problem(text: text)))
            }
        }
    }

    private func show(_ w: Want, _ result: Result<Void, Problem>) {
        guard case .listen(var c) = w else { return }
        switch result {
        case .success:
            c.starting = false
            current = c
            lastProblem = nil
            startTicker()
        case .failure(let p):
            ticker?.cancel()
            ticker = nil
            current = nil
            stats = nil
            lastProblem = p.text
        }
    }

    private func startTicker() {
        guard ticker == nil else { return }
        ticker = Task { [weak self] in
            while !Task.isCancelled {
                self?.refreshStats()
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }
}
