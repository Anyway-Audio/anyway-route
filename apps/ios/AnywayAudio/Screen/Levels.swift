// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Observation

/// One row's or column's level mark. Its own object, so that a level that moves draws that mark
/// and nothing else: never the matrix, ten times a second.
@Observable @MainActor
final class LevelCell {
    fileprivate(set) var mark: LevelMark
    init(key: String) { mark = LevelMark(key: key) }
}

/// The marks by the matrix's keys.
@MainActor
final class LevelBoard {
    private var cells: [String: LevelCell] = [:]

    func cell(_ key: String) -> LevelCell {
        if let cell = cells[key] { return cell }
        let cell = LevelCell(key: key)
        cells[key] = cell
        return cell
    }

    func set(_ marks: [LevelMark]) {
        for m in marks {
            let cell = cell(m.key)
            if cell.mark != m { cell.mark = m }
        }
    }
}

/// Takes the marks on the core's thread and sets them on the main one: what piles up while the
/// main thread is busy is set once, the newest of each.
final class LevelInbox: LevelObserver, @unchecked Sendable {
    private let lock = NSLock()
    private var waiting: [String: LevelMark] = [:]
    private let board: LevelBoard

    init(_ board: LevelBoard) { self.board = board }

    func levelsChanged(_ marks: [LevelMark]) {
        let first = lock.withLock {
            let first = waiting.isEmpty
            for m in marks { waiting[m.key] = m }
            return first
        }
        guard first, !marks.isEmpty else { return }
        Task { @MainActor in self.drain() }
    }

    @MainActor
    private func drain() {
        let marks = lock.withLock {
            defer { waiting = [:] }
            return Array(waiting.values)
        }
        board.set(marks)
    }
}
