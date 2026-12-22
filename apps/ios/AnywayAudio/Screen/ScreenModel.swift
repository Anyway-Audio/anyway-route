// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import GameController
import Observation
import SwiftUI
import UIKit

/// Which of the screen's two drawings shows.
enum Pane: Sendable { case matrix, tree }

/// The one screen's state: the lock, what is folded and focused, what is traced, the callout
/// under a finger. What is drawn and what a tap means are the core's.
@Observable @MainActor
final class ScreenModel {
    private enum Saved {
        static let lock = "anyway-route-lock"
        static let folded = "anyway-route-folded"
        static let focus = "anyway-route-focus"
    }

    private let core: RouteCore
    private let listen: ListenModel
    private let defaults: UserDefaults

    private(set) var mode: Mode
    /// How many times the lock has been turned: what was typed before a turn is dropped.
    private(set) var lockTurns = 0
    var pane = Pane.matrix
    private(set) var folds: Set<String>
    /// The one device the matrix is narrowed to; nil: all devices.
    private(set) var focus: String?
    /// The device asked for, kept while it is not there (not found yet, say).
    private var wantedFocus: String?
    var treeOptions = TreeOptions() {
        didSet { drawTree() }
    }
    private(set) var traced: TraceFrom?
    /// The crossing whose tap opened `traced`; nil when it was opened another way.
    private(set) var tracedCell: (row: String, col: String)?
    private(set) var callout: (row: String, col: String, crossing: Crossing)?
    var alertsShown = false
    /// The device pages on the navigation stack.
    var devicePath: [String] = []
    /// The device whose page was opened at its clock (a clock link); its page scrolls there.
    var clockShown: String?
    /// What was typed in a device's Location and not saved because the near-duplicate question
    /// was open when its page was left: by device, kept to be asked again when it opens.
    var unsavedLocation: [String: String] = [:]
    private(set) var lastSaid = ""
    private(set) var lastProblem: String? {
        didSet { problemOf = nil }
    }
    /// The field whose refused save `lastProblem` tells of; nil: of something else.
    private var problemOf: String?
    /// The last save asked for: each waits for the one before it.
    private var lastSave: Task<Void, Never>?

    /// The whole system: the trace, the tree, the alerts and the device pages.
    private(set) var whole: ScreenData
    /// What the matrix draws: `whole`, narrowed to `focus`.
    private(set) var data: ScreenData
    /// `whole`'s matrix and `data`'s, each decoded once a refresh.
    private var wholeMatrix: Matrix?
    private(set) var matrix: Matrix?
    /// Counts the refreshes: what is read from `whole` is kept until the next.
    private(set) var generation = 0
    private(set) var rows: [DrawnRow] = []
    private(set) var columns: [DrawnColumn] = []
    private(set) var trace: TraceView?
    private(set) var tree: Tree?
    /// What "From here" offers: the core's list of the matrix's devices.
    private(set) var hereDevices: [Listed] = []
    /// Whose each row and column of `data` is (read once a refresh).
    private(set) var owners = Owners()
    /// The crossings whose act is under way (`cellKey`), drawn grey until it ends.
    private(set) var pending: Set<String> = []
    private(set) var alerts: [AlertItem] = []
    private(set) var link = ""
    private(set) var listenNote = ""

    init(core: RouteCore, listen: ListenModel, changes: CoreChanges? = nil, defaults: UserDefaults = .standard) {
        self.core = core
        self.listen = listen
        self.defaults = defaults
        // With -fake-core only, `-open-lock` and `-open-view` (screenshots and hand checks):
        // read, never saved.
        let fake = defaults.bool(forKey: "fake-core")
        mode = ((fake ? defaults.string(forKey: "open-lock") : nil) ?? defaults.string(forKey: Saved.lock))
            .flatMap(Mode.init(rawValue:)) ?? CoreRules.lockDefault()
        if fake, defaults.string(forKey: "open-view") == "tree" { pane = .tree }
        folds = Set(defaults.stringArray(forKey: Saved.folded) ?? [])
        wantedFocus = defaults.string(forKey: Saved.focus)
        let screen = core.screen()
        whole = screen
        data = screen
        changes?.add { [weak self] in self?.refresh() }
        refresh()
    }

    /// Reads the core again.
    private func refresh() {
        whole = core.screen()
        wholeMatrix = whole.matrix()
        generation += 1
        narrow()
        // A callout held says what letting go does now; gone with its crossing.
        if let held = callout {
            callout = data.crossing(mode, row: held.row, col: held.col).map { (held.row, held.col, $0) }
        }
        trace = traced.flatMap { whole.trace($0) }
        // What was traced is gone: no empty sheet.
        if traced != nil, trace == nil { closeTrace() }
        drawTree()
        hereDevices = whole.devices()
        alerts = whole.alerts()
        link = core.linkWord()
        listenNote = core.listenNote()
    }

    /// The matrix from `whole`, the focus and the folds.
    private func narrow() {
        let before = matrix
        defer { noteSwitches(from: before) }
        focus = wantedFocus.flatMap { Self.has(wholeMatrix, $0) ? $0 : nil }
        if let focus {
            data = whole.focus(focus)
            matrix = data.matrix()
        } else {
            data = whole
            matrix = wholeMatrix
        }
        owners = data.owners()
        draw()
    }

    private func draw() {
        let (oldRows, oldColumns) = (rows, columns)
        let (newRows, newColumns) = (data.rows(folds: folds), data.columns(folds: folds))
        // The first drawing slides nothing under a finger.
        guard oldRows != newRows || oldColumns != newColumns else { return }
        // A finger on the glass: nothing slides under it until it lifts.
        if fingerOn, !oldRows.isEmpty || !oldColumns.isEmpty {
            drawHeld = true
            return
        }
        rows = newRows
        columns = newColumns
        guard !oldRows.isEmpty || !oldColumns.isEmpty else { return }
        // What slid on screen, and the scroll that keeps the first row and column in view
        // where they were (rows inserted above do not push what is aimed at away).
        let old = GridGeometry(rows: oldRows, columns: oldColumns)
        let new = GridGeometry(rows: rows, columns: columns)
        let (r0, c0) = (oldRows.map(Self.line), oldColumns.map(Self.line))
        let (r1, c1) = (rows.map(Self.line), columns.map(Self.line))
        let shown = old.visible(viewport)
        let anchorRow = shown.rows.isEmpty || viewport.minY <= 0 ? nil : r0[shown.rows.lowerBound]
        let anchorCol = shown.cols.isEmpty || viewport.minX <= 0 ? nil : c0[shown.cols.lowerBound]
        var dx: CGFloat = 0, dy: CGFloat = 0
        if let a = anchorRow, let i = r0.firstIndex(of: a), let j = r1.firstIndex(of: a) { dy = new.y(j) - old.y(i) }
        if let a = anchorCol, let i = c0.firstIndex(of: a), let j = c1.firstIndex(of: a) { dx = new.x(j) - old.x(i) }
        let at = now()
        for key in CoreRules.moved(r0, r1, anchor: anchorRow) { movedAt["r\u{1}" + key] = at }
        for key in CoreRules.moved(c0, c1, anchor: anchorCol) { movedAt["c\u{1}" + key] = at }
        if dx != 0 || dy != 0 {
            shift = Shift(by: CGPoint(x: shift.by.x + dx, y: shift.by.y + dy), count: shift.count + 1)
            // Where the scroll cannot go so far (the grid's end), what is in view slides.
            let content = CGSize(width: max(new.size.width, viewport.width), height: max(new.size.height, viewport.height))
            let to = CGPoint(x: viewport.minX + shift.by.x, y: viewport.minY + shift.by.y)
            if to.x < 0 || to.y < 0 || to.x > content.width - viewport.width || to.y > content.height - viewport.height {
                movedAt["*"] = at
            }
        }
    }

    // MARK: Presses: nothing acts on a crossing that has just slid under the finger

    /// A row's or a column's line as `CoreRules.moved` compares them: its key and its kind (a
    /// kind is a height).
    private static func line(_ row: DrawnRow) -> String {
        switch row {
        case .location(let key, _, let fold): "l\(fold == nil ? "" : "f")\u{1}\(key)"
        case .device(let key, _, _, _, _, let fold): "d\(fold == nil ? "" : "f")\u{1}\(key)"
        case .group(let key, _, _, let fold): "g\(fold == nil ? "" : "f")\u{1}\(key)"
        case .channel(let key, _, _): "c\u{1}\(key)"
        case .unknown: "?"
        }
    }

    private static func line(_ column: DrawnColumn) -> String {
        switch column {
        case .location(let key, _, _): "l\u{1}\(key)"
        case .empty(let key, _): "e\u{1}\(key)"
        case .folded(let key, _, _): "f\u{1}\(key)"
        case .channel(let key, _, _): "c\u{1}\(key)"
        case .unknown: "?"
        }
    }

    /// The scroll to add to keep what is in view where it was, after rebuilds: `by` adds up
    /// every rebuild's until the view applies it (`shiftApplied`); `count` tells one from the next.
    struct Shift: Equatable {
        var by = CGPoint.zero
        var count = 0
    }
    private(set) var shift = Shift()

    /// The view has scrolled by `shift.by`.
    func shiftApplied() {
        shift.by = .zero
    }

    /// The part of the grid on screen, as the scroll last left it (no view is drawn again for it).
    @ObservationIgnored var viewport = CGRect.zero
    /// The tree's first line in view.
    @ObservationIgnored var treeAnchor: String?
    /// The clock the presses are timed by (a test's own).
    @ObservationIgnored var now: () -> ContinuousClock.Instant = { ContinuousClock.now }
    /// Whether the phone is used with no finger: VoiceOver, Switch Control or a keyboard (a
    /// tree button's press then comes with no touch-down, and is not held back). A test's own.
    @ObservationIgnored var noFinger: () -> Bool = {
        UIAccessibility.isVoiceOverRunning || UIAccessibility.isSwitchControlRunning || GCKeyboard.coalesced != nil
    }
    /// When each row, column or tree line last slid on screen, by "r", "c" or "t" and its line;
    /// "*" when everything did (the screen around it moved, the text size changed).
    @ObservationIgnored private var movedAt: [String: ContinuousClock.Instant] = [:]
    /// When each crossing (`cellKey`) last turned on or off, whoever turned it.
    @ObservationIgnored private var switchedAt: [String: ContinuousClock.Instant] = [:]

    /// The finger's touch-down: the crossing under it (none on the tree) and its state, as they
    /// were drawn, and whether the scroll stood still.
    struct Down {
        let row: String?
        let col: String?
        let on: Bool
        let at: ContinuousClock.Instant
        let still: Bool
    }
    @ObservationIgnored private var down: Down?
    /// A finger is on the glass: rows and columns that would move wait until it lifts.
    @ObservationIgnored private var fingerOn = false
    @ObservationIgnored private var drawHeld = false

    /// The finger came down on the grid at crossing `row`, `col` (nil: on no crossing, or on
    /// the tree); `still`: the scroll was not moving. A press is judged from here.
    func touchDown(row: String? = nil, col: String? = nil, still: Bool = true) {
        let at = now()
        let on = row.flatMap { r in col.map { matrix?.route(row: r, col: $0) != nil } } ?? false
        down = Down(row: row, col: col, on: on, at: at, still: still)
        fingerOn = true
        let old = at - CoreRules.pressSettle
        movedAt = movedAt.filter { $0.value > old }
        switchedAt = switchedAt.filter { $0.value > old }
    }

    /// The finger lifted (or the scroll took it): what was held back is drawn.
    func touchUp() {
        fingerOn = false
        if drawHeld {
            drawHeld = false
            draw()
        }
    }

    /// The screen around the grid and the tree moved, or the text size changed: everything
    /// on it slid.
    func screenMoved() {
        movedAt["*"] = now()
    }

    /// Says a press was held back, on the status line and to VoiceOver.
    private func refuse() -> Bool {
        lastSaid = CoreRules.pressMoved
        lastProblem = nil
        listen.lastProblem = nil
        AccessibilityNotification.Announcement(CoreRules.pressMoved).post()
        return false
    }

    /// Whether `key` stood for `CoreRules.pressSettle` before `at`.
    private func stood(_ key: String, in times: [String: ContinuousClock.Instant], before at: ContinuousClock.Instant) -> Bool {
        times[key].map { at - $0 >= CoreRules.pressSettle } ?? true
    }

    /// Whether the finger's press on crossing `row`, `col` acts: the crossing is the one it came
    /// down on, the scroll stood still, the crossing had neither slid nor been switched for
    /// `CoreRules.pressSettle` before it, and it is still in the state it was drawn in then.
    /// Refused, the status line says so. No touch-down, no press.
    private func pressed(row: String, col: String) -> Down? {
        guard let d = down, d.row == row, d.col == col, d.still,
              ["*", "r\u{1}c\u{1}" + row, "c\u{1}c\u{1}" + col].allSatisfy({ stood($0, in: movedAt, before: d.at) }),
              stood(Self.cellKey(row, col), in: switchedAt, before: d.at),
              (matrix?.route(row: row, col: col) != nil) == d.on
        else { _ = refuse(); return nil }
        return d
    }

    /// A finger's tap on a crossing of the grid, where it lifted: done only as `pressed` allows,
    /// toward the other state than the one drawn at touch-down.
    func press(tapped row: String, col: String) {
        defer { down = nil; touchUp() }
        guard let d = pressed(row: row, col: col) else { return }
        tap(row: row, col: col, on: !d.on)
    }

    /// VoiceOver's (or a keyboard's) activate of a crossing it read out as `announcedOn`:
    /// done only if it is still so and was not switched in the last `CoreRules.pressSettle`;
    /// else refused, and said.
    func activate(row: String, col: String, announcedOn: Bool) {
        guard (matrix?.route(row: row, col: col) != nil) == announcedOn,
              stood(Self.cellKey(row, col), in: switchedAt, before: now())
        else { _ = refuse(); return }
        tap(row: row, col: col, on: !announcedOn)
    }

    /// A press on tree line `line` (`TreeView.line`): `action` only if a finger came down on
    /// a still scroll and the line had stood there for `CoreRules.pressSettle` before it. With no
    /// touch-down: only when the phone is used with no finger (`noFinger`).
    func press(tree line: String, _ action: () -> Void) {
        defer { down = nil }
        if let d = down {
            guard d.still, ["*", "t\u{1}" + line].allSatisfy({ stood($0, in: movedAt, before: d.at) })
            else { _ = refuse(); return }
        } else if !noFinger() {
            _ = refuse()
            return
        }
        action()
    }

    /// Notes the crossings that turned on or off, from `before` to `matrix`.
    private func noteSwitches(from before: Matrix?) {
        guard let before, let after = matrix else { return }
        let at = now()
        for row in Set(before.routes.keys).union(after.routes.keys) {
            let (b, a) = (before.routes[row] ?? [:], after.routes[row] ?? [:])
            for col in Set(b.keys).union(a.keys) where (b[col] == nil) != (a[col] == nil) {
                switchedAt[Self.cellKey(row, col)] = at
            }
        }
    }

    /// The tree's lines as drawn: what `CoreRules.moved` compares, and what a press names.
    @ObservationIgnored private var treeLines: [String] = []

    /// Notes what of the tree slid on screen.
    private func noteTreeMoves() {
        let lines = tree.map(Self.lines) ?? []
        guard lines != treeLines else { return }
        defer { treeLines = lines }
        // The first drawing slides nothing under a finger.
        guard !treeLines.isEmpty else { return }
        let anchor = treeAnchor.flatMap { a in treeLines.first { Self.block($0) == a } }
        let at = now()
        for line in CoreRules.moved(treeLines, lines, anchor: anchor) { movedAt["t\u{1}" + Self.block(line)] = at }
    }

    /// The block a line of `lines` is (`TreeView.id`): a location's or a send's id leaves out
    /// what makes its height; a line of "from here" is its own.
    private static func block(_ line: String) -> String {
        guard line.hasPrefix("l\u{1}") || line.hasPrefix("r\u{1}") else { return line }
        return line.split(separator: "\u{1}", maxSplits: 2, omittingEmptySubsequences: false)
            .prefix(2).joined(separator: "\u{1}")
    }

    /// One a block of the tree: a location's heading, a send with what it feeds (its branches
    /// and their leaves make its height), and in "from here" each line.
    static func lines(_ tree: Tree) -> [String] {
        if let here = tree.here {
            return ["h\u{1}\(here.device)"]
                + here.receives.enumerated().map { "hr\u{1}\($0.offset)\u{1}\($0.element.words)" }
                + here.sends.enumerated().map { "hs\u{1}\($0.offset)\u{1}\($0.element.words)" }
                + here.above.map { "ha\u{1}\($0.root.key)" }
                + here.below.map { "hb\u{1}\($0.root)\u{1}\($0.branch.device)" }
        }
        return tree.locations.flatMap { location in
            [TreeView.line(location)] + location.roots.map(TreeView.line)
        }
    }

    /// The core's tree. The folds are the grid's set (the core takes those that start "t:");
    /// "from here" takes none: the core's two lists come from what is not folded, and it draws
    /// no fold to open again. A device
    /// that is not there is not asked for.
    private func drawTree() {
        var options = treeOptions
        options.fromHere = options.fromHere.flatMap { Self.has(wholeMatrix, $0) ? $0 : nil }
        options.folds = options.fromHere == nil ? folds : []
        tree = whole.tree(options)
        noteTreeMoves()
    }

    private static func has(_ matrix: Matrix?, _ device: String) -> Bool {
        guard let m = matrix else { return false }
        return m.sends.contains { $0.devices.contains { $0.key == device } }
            || m.receives.contains { $0.devices.contains { $0.key == device } }
    }

    func toggleLock() {
        mode = mode == .locked ? .unlocked : .locked
        lockTurns += 1
        defaults.set(mode.rawValue, forKey: Saved.lock)
        callout = nil
    }

    func toggleFold(_ key: String) {
        folds.formSymmetricDifference([key])
        defaults.set(folds.sorted(), forKey: Saved.folded)
        draw()
        drawTree()
    }

    func setFocus(_ device: String?) {
        wantedFocus = device
        defaults.set(device, forKey: Saved.focus)
        narrow()
    }

    /// A crossing's key in `pending`.
    nonisolated static func cellKey(_ row: String, _ col: String) -> String { "\(row)\u{1}\(col)" }

    /// A tap on a crossing, with the state the person saw: it asks for the other one (connect
    /// what was drawn off, disconnect what was drawn on), so that a second tap before the first
    /// is done, or a change from elsewhere, never undoes what was asked. An ear goes to the
    /// listen model, whose one worker lets the last pick win; anything else is the core's.
    func tap(row: String, col: String) {
        tap(row: row, col: col, on: matrix?.route(row: row, col: col) == nil)
    }

    private func tap(row: String, col: String, on: Bool) {
        let target = Target.cell(row: row, col: col)
        switch data.tap(mode, target) {
        case .listen(let ear, let source):
            lastSaid = ""
            lastProblem = nil
            listen.want(ear, source, on: on)
        case .plan:
            act(target, on: on)
        default:
            act(target)
        }
    }

    /// A finger held on a crossing: says what letting go will do.
    func press(row: String, col: String) {
        // One that slid under the finger as it came down, or changed, is not offered.
        guard let d = pressed(row: row, col: col) else { callout = nil; return }
        callout = data.crossing(mode, row: row, col: col).map { (row, col, $0) }
        heldOn = d.on
    }

    /// Whether the crossing held was drawn on when the finger came down.
    private var heldOn = false

    /// Taps the crossing under the finger, if the core still has it at this moment, asking for
    /// what the callout said when the finger came down.
    func letGo() {
        guard let held = callout else { return }
        callout = nil
        defer { down = nil; touchUp() }
        let wanted = !heldOn
        // A change may be on its way and not yet here.
        refresh()
        guard data.crossing(mode, row: held.row, col: held.col) != nil else { return }
        // Switched while held: the callout said otherwise when the finger came down.
        guard (matrix?.route(row: held.row, col: held.col) != nil) == heldOn else { _ = refuse(); return }
        tap(row: held.row, col: held.col, on: wanted)
    }

    func cancelPress() {
        callout = nil
        down = nil
        touchUp()
    }

    /// A trace put up directly (a tree row's `from`, screenshots and hand checks); no cell is
    /// its own.
    func showTrace(_ from: TraceFrom) {
        traced = from
        tracedCell = nil
        trace = whole.trace(from)
        if trace == nil { closeTrace() }
    }

    /// A link in a trace or the tree.
    func open(_ said: Said) {
        if let target = said.opens { open(target) }
    }

    /// A line that opens something (a device page's sends and receives).
    func open(_ target: Target) {
        act(target)
    }

    /// Carries out an edit of a device off the main actor (it waits for the engine), after the
    /// edits asked for before it; a refusal shows in `lastProblem`, and stays there when
    /// another field (`field`) is saved. `done` is told whether it was carried out.
    func save(_ field: String, _ change: @escaping @Sendable (RouteCore) throws(CoreError) -> Void,
              done: @escaping @MainActor (Bool) -> Void) {
        let (core, before) = (self.core, lastSave)
        listen.lastProblem = nil
        lastSaid = ""
        acting += 1
        lastSave = Task {
            await before?.value
            let result: Result<Void, CoreError> = await Task.detached {
                do throws(CoreError) { try change(core); return .success(()) } catch { return .failure(error) }
            }.value
            acting -= 1
            switch result {
            case .success:
                if problemOf == nil || problemOf == field { lastProblem = nil }
            case .failure(let error):
                lastProblem = Self.words(error)
                problemOf = field
            }
            refresh()
            if case .success = result { done(true) } else { done(false) }
        }
    }

    private static func words(_ error: CoreError) -> String {
        switch error {
        case .refused(let why): why
        case .unreachable: "the engine is not reachable"
        case .notFound: "it is no longer there"
        }
    }

    func openAlert(_ alert: AlertItem) {
        alertsShown = false
        act(alert.opens)
    }

    /// A device chosen by name: its page.
    func openDevice(_ device: String) {
        if devicePath.last != device { devicePath.append(device) }
    }

    /// Why the last act, or the listening, did not do what was asked: the status line's.
    var problem: String? { lastProblem ?? listen.lastProblem }

    func closeTrace() {
        traced = nil
        tracedCell = nil
        trace = nil
    }

    /// Acts under way.
    private var acting = 0

    /// Returns once every act asked for so far has been carried out (for tests).
    func untilIdle() async {
        while acting > 0 {
            try? await Task.sleep(for: .milliseconds(5))
        }
    }

    /// Has the core do what a tap on `target` means (toward `on` for a crossing), off the main
    /// actor (it waits for an engine), then shows what came of it. A crossing is pending, drawn
    /// grey and said "… " on the status line, until it ends.
    private func act(_ target: Target, on: Bool? = nil) {
        let (core, mode) = (self.core, self.mode)
        // The status line is about what was asked last.
        listen.lastProblem = nil
        acting += 1
        var key: String?
        if on != nil, case .cell(let row, let col) = target {
            key = Self.cellKey(row, col)
            pending.insert(Self.cellKey(row, col))
            lastProblem = nil
            lastSaid = data.crossing(mode, row: row, col: col).map { "\($0.short) …" } ?? ""
        }
        Task {
            let result: Result<Acted, CoreError> = await Task.detached {
                do throws(CoreError) {
                    if let on { return .success(try core.act(mode, target, on: on)) }
                    return .success(try core.act(mode, target))
                } catch { return .failure(error) }
            }.value
            acting -= 1
            if let key { pending.remove(key) }
            switch result {
            case .success(let acted):
                lastSaid = acted.said
                lastProblem = nil
                if let open = acted.open { show(open, from: target) }
            case .failure(let error):
                lastSaid = ""
                lastProblem = Self.words(error)
            }
            refresh()
        }
    }

    private func show(_ open: Open, from target: Target) {
        switch open {
        case .trace(let from):
            traced = from
            tracedCell = if case .cell(let row, let col) = target { (row, col) } else { nil }
        case .device(let device, _), .alert(let device, _):
            // The page is pushed under the trace's sheet: the sheet goes.
            closeTrace()
            openDevice(device)
        case .clock(let device):
            // The device page, at its clock (UX standard 8.5).
            closeTrace()
            clockShown = device
            openDevice(device)
        case .unknown:
            break
        }
    }
}
