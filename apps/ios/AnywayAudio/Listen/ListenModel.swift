// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AVFoundation
import Foundation
import Observation

/// Listening to one stream at a time on the phone, and the stats the core reports for it.
@Observable @MainActor
final class ListenModel {
    struct Current: Equatable {
        let stream: StreamRow
        var selection: ListenSelection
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
    func listen(_ stream: StreamRow, channel: UInt16) {
        guard !stream.stale else {
            lastProblem = "\(stream.displayName) is not being sent now"
            return
        }
        guard !stream.off else {
            lastProblem = "\(stream.displayName) is switched off on its device"
            return
        }
        if current != nil {
            core.stop()
            current = nil
            stats = nil
        }
        start(Current(stream: stream, selection: ListenSelection(first: channel)))
    }

    /// A second channel: stereo, the first left and this one right.
    func addChannel(_ channel: UInt16) {
        guard var c = current else { return }
        c.selection.add(channel)
        start(c)
    }

    func removeSecond() {
        guard var c = current else { return }
        c.selection.removeSecond()
        start(c)
    }

    func stop(reason: String?) {
        ticker?.cancel()
        ticker = nil
        if current != nil {
            core.stop()
            session.deactivate()
            core.setAudioActive(false)
        }
        current = nil
        stats = nil
        lastProblem = reason
    }

    func refreshStats() {
        stats = current == nil ? nil : core.stats()
    }

    func exportFiles() -> [URL] {
        do {
            return try core.exportFiles()
        } catch {
            lastProblem = "could not export: \(error)"
            return []
        }
    }

    private func start(_ c: Current) {
        do {
            try session.activate()
        } catch {
            ticker?.cancel()
            ticker = nil
            if current != nil { core.stop() }
            current = nil
            stats = nil
            lastProblem = "could not start the audio: \(error)"
            return
        }
        core.setAudioActive(true)
        do {
            try core.listen(stream: c.stream.id, channels: c.selection.channels)
            current = c
            lastProblem = nil
            startTicker()
        } catch {
            ticker?.cancel()
            ticker = nil
            // The session was taken for this start: let it go.
            session.deactivate()
            core.setAudioActive(false)
            current = nil
            stats = nil
            switch error {
            case .refused(let why): lastProblem = why
            case .unreachable: lastProblem = "the stream is not reachable"
            case .notFound: lastProblem = "the stream is gone"
            }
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
