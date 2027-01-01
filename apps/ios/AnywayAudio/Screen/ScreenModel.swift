// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Observation
import SwiftUI
import UIKit

/// Which of the screen's two drawings shows.
enum Pane: Sendable { case listen, matrix, tree, clock }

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

    private let lock: ScreenLock
    /// The lock as the core has it, read at each refresh and press.
    private(set) var lockState: LockState
    var mode: Mode { lockState.mode }
    /// The list of what waits for TAKE, or of how the last one went, while it is shown.
    private(set) var lockList: LockList?
    var lockListShown = false {
        didSet {
            guard lockListShown != oldValue else { return }
            // Open, what was wrong is seen; closed, it has been.
            lock.opened()
            readLock()
        }
    }
    /// How many times fields went from held to editable or back: what was typed before is dropped.
    private(set) var lockTurns = 0
    var pane = Pane.matrix {
        didSet { sendShown() }
    }
    /// The clock page as the core has it, read at each refresh.
    private(set) var clockPage: ClockPage?
    /// The Listen page as the core has it, read at each refresh.
    private(set) var listenPage = ListenPage()
    /// A sheet or a question lies over the screen (the view's).
    var covered = false {
        didSet { sendShown() }
    }
    /// The matrix's level marks.
    @ObservationIgnored let levels = LevelBoard()
    /// The core holds its observer weakly.
    @ObservationIgnored private var levelInbox: LevelInbox?
    /// Not in the background.
    @ObservationIgnored private var front = true
    /// The keys of the channel rows and columns drawn now.
    @ObservationIgnored private var drawnKeys: [String] = []
    /// What the core was told last.
    @ObservationIgnored private var levelsAsked: [String] = []
    @ObservationIgnored private var clocksAsked = false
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
    /// The Alerts sheet shows "Report".
    var reportShown = false
    /// Kept while the app runs, so that a report made is there when the sheet is opened again.
    @ObservationIgnored private(set) lazy var report = ReportModel(core: core)
    /// The device pages on the navigation stack.
    var devicePath: [String] = [] {
        didSet { sendShown() }
    }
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
    /// The link as the header and its panel show it (the core's).
    private(set) var linkSummary = LinkSummary.empty
    /// The link's panel is out, over the matrix: the matrix under it takes no press.
    private(set) var linkPanelOpen = false

    /// Slides the link's panel out, or back.
    func toggleLinkPanel() { linkPanelOpen ? closeLinkPanel() : openLinkPanel() }

    func openLinkPanel() {
        linkPanelOpen = true
        // The rows keep their places while it is out: none moves under a finger.
        panelOrder = linkSummary.rows.map(\.id)
        // A finger already down on the matrix acts on nothing now.
        callout = nil
        down = nil
    }

    func closeLinkPanel() {
        linkPanelOpen = false
        panelOrder = nil
    }

    /// The order of the panel's rows when it slid out.
    @ObservationIgnored private var panelOrder: [String]?

    /// The panel's rows: the core's, in the places they had when the panel slid out (one new
    /// since goes last).
    var linkRows: [LinkRow] {
        let rows = linkSummary.rows
        guard let order = panelOrder else { return rows }
        let place = Dictionary(order.enumerated().map { ($1, $0) }, uniquingKeysWith: { a, _ in a })
        return rows.enumerated().sorted {
            (place[$0.element.id] ?? order.count + $0.offset, $0.offset) < (place[$1.element.id] ?? order.count + $1.offset, $1.offset)
        }.map(\.element)
    }

    /// Whether an alert is on screen now (the app looks at its windows; tests set their own).
    var alertOnScreen: () -> Bool = { OnScreen.alertShown() }
    /// Runs `then` on the main actor after `delay` (tests run it themselves).
    var later: (_ delay: Duration, _ then: @escaping @MainActor () -> Void) -> Void = { delay, then in
        Task { @MainActor in
            try? await Task.sleep(for: delay)
            then()
        }
    }
    /// The question just raised (`trustAsk`) is taken back, with a line, when it is
    /// not on screen `DevicesModel.shownWithin` later (iOS may not show an alert): else its
    /// buttons would stay dead.
    private func takeBackUnlessShown() {
        let trust = trustAsk
        later(DevicesModel.shownWithin) { [weak self] in
            guard let self, trustAsk == trust, trust != nil, !alertOnScreen() else { return }
            trustAsk = nil
            lastSaid = ""
            lastProblem = CoreRules.notAsked
        }
    }

    /// A question about a device is up (or being raised): another tap asks nothing more.
    private var asking: Bool { trustAsk != nil }

    /// An act on the person's trust (add, use, forget): done now (the core only holds its
    /// lock), its refusal on the status line.
    @discardableResult
    private func trusted(_ act: (RouteCore) throws(CoreError) -> Void) -> Bool {
        defer { refresh() }
        do throws(CoreError) {
            try act(core)
            return true
        } catch {
            lastSaid = ""
            lastProblem = CoreRules.words(error)
            return false
        }
    }

    /// "Remove" asked about, waiting for the person: the devices as the core showed them then,
    /// given back to it.
    struct TrustAsk: Equatable {
        let shown: [Shown]
        /// Asked as "Remove all not reachable": one that answers again by the press is kept.
        var goneOnly = false
        /// The question, a fixed shape: the name short and isolated.
        var title: String {
            shown.count == 1 ? "Remove \(CoreRules.shortName(shown[0].name))?" : "Remove \(shown.count) devices?"
        }
        var message: String { "It comes back if it answers again." }
        var button: String { "Remove" }
    }
    private(set) var trustAsk: TrustAsk?

    /// Whether device `id` can be forgotten here: the person's own, saved.
    /// Any listed but one only found, which leaves the list by itself (the core's rule): one
    /// kept from an earlier version's list too.
    func canForget(_ id: String) -> Bool {
        core.canForget(device: id)
    }

    /// "Remove" on a device's page, or a row of the link's panel swiped: asks first, naming the
    /// device as it is saved.
    func askForget(_ id: String) { askRemove([id]) }

    /// "Remove" for these devices (those the core lets go of): asks first.
    func askRemove(_ ids: [String], goneOnly: Bool = false) {
        let shown = ids.filter { core.canForget(device: $0) }.compactMap { core.savedDevice(device: $0) }
        guard !asking, !shown.isEmpty else { return }
        trustAsk = TrustAsk(shown: shown, goneOnly: goneOnly)
        takeBackUnlessShown()
    }

    /// The panel's rows that are not reachable and can be removed: "Remove all not reachable".
    var removableGone: [String] {
        linkRows.filter { !$0.reachable && core.canForget(device: $0.id) }.map(\.id)
    }

    /// Confirmed, the question `ask` (its button holds it): done on the devices asked about, each
    /// on its own (one the core refuses says why, and the others go). A route that uses one is not
    /// touched.
    func confirmTrust(_ ask: TrustAsk) {
        if trustAsk == ask { trustAsk = nil }
        // The core's forget is pinned to the device as it was shown (another there by now is refused).
        let reachable = Set(core.linkSummary().rows.filter(\.reachable).map(\.id))
        for shown in ask.shown where !(ask.goneOnly && reachable.contains(shown.id)) {
            if trusted({ (core: RouteCore) throws(CoreError) in try core.forget(shown: shown) }) {
                devicePath.removeAll { $0 == shown.id }
            }
        }
    }

    func cancelTrust() { trustAsk = nil }

    /// The core's lines for device `id`'s row.
    func deviceNote(_ id: String) -> String? { core.deviceNote(device: id) }
    private(set) var listenNote = ""

    init(core: RouteCore, listen: ListenModel, changes: CoreChanges? = nil, defaults: UserDefaults = .standard) {
        self.core = core
        self.listen = listen
        self.defaults = defaults
        // Each start opens locked (the core's rule), whatever the last one left: Edit with nothing
        // planned, and Direct, are not remembered (review of 73c34d23), and an earlier build's
        // saved word is let go. What was planned is there again, as after a reload of the page: the
        // core keeps it, for the system closes an app when it likes. It waits for TAKE.
        // With -fake-core only, `-open-lock` ("edit", "direct") and `-open-view` (screenshots and
        // hand checks): read, never saved.
        let fake = defaults.bool(forKey: "fake-core")
        defaults.removeObject(forKey: Saved.lock)
        let lock = core.screenLock
        self.lock = lock
        let screen = core.screen()
        if !lock.state(screen).planned { _ = lock.cancel() }
        // Set here, for what the launch arguments do next, and again when the app is first in front
        // (`cameToFront`): a launch can keep the lock's beat away longer than the core takes for a
        // sleep, which locks again.
        openLock = fake ? defaults.string(forKey: "open-lock").flatMap(Mode.init(rawValue:)) : nil
        if let asked = openLock { Self.reach(asked, lock) }
        lockState = LockState(mode: .locked)
        if fake, defaults.string(forKey: "open-view") == "listen" { pane = .listen }
        if fake, defaults.string(forKey: "open-view") == "tree" { pane = .tree }
        if fake, defaults.string(forKey: "open-view") == "clock" { pane = .clock }
        if fake, defaults.bool(forKey: "fake-refused-take") { lockListShown = true }
        if fake, defaults.bool(forKey: "fake-undo") { (core as? FakeCore)?.undoable = true }
        folds = Set(defaults.stringArray(forKey: Saved.folded) ?? [])
        wantedFocus = defaults.string(forKey: Saved.focus)
        whole = screen
        data = screen
        listen.failed = { [weak self] in self?.feel(.refused) }
        changes?.add { [weak self] in self?.refresh() }
        let inbox = LevelInbox(levels)
        levelInbox = inbox
        core.setLevelObserver(inbox)
        refresh()
    }

    /// Reads the core again.
    private func refresh() {
        whole = core.screen()
        clockPage = whole.clocks()
        listenPage = core.listenPage(whole)
        sets?.read()
        if pane == .listen { sendShown() }
        wholeMatrix = whole.matrix()
        generation += 1
        narrow()
        readLock()
        // A callout held says what letting go does now; gone with its crossing.
        if let held = callout {
            callout = data.crossing(mode, row: held.row, col: held.col).map { (held.row, held.col, $0) }
        }
        trace = traced.flatMap { whole.trace($0) }
        // What was traced is gone: no empty sheet.
        if traced != nil, trace == nil { closeTrace() }
        drawTree()
        hereDevices = whole.devices()
        alerts = core.shownAlerts(whole.alerts())
        link = core.linkWord()
        linkSummary = core.linkSummary()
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
        }
        // Where the scroll cannot stay (the grid's end came up, shift or none), what is in view
        // slides with it.
        if !viewport.isEmpty {
            let content = CGSize(width: max(new.size.width, viewport.width), height: max(new.size.height, viewport.height))
            let to = CGPoint(x: viewport.minX + shift.by.x, y: viewport.minY + shift.by.y)
            if to.x < 0 || to.y < 0 || to.x > content.width - viewport.width + 0.5
                || to.y > content.height - viewport.height + 0.5 {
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
        case .more(let key, _, _, _, _, _): "m\u{1}\(key)"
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
    /// When each row, column or tree line last slid on screen, by "r", "c" or "t" and its line;
    /// "*" when everything did (the screen around it moved, the text size changed).
    @ObservationIgnored private var movedAt: [String: ContinuousClock.Instant] = [:]
    /// When each crossing (`cellKey`) last turned on or off, whoever turned it.
    @ObservationIgnored private var switchedAt: [String: ContinuousClock.Instant] = [:]

    /// The finger's touch-down: the crossing under it (none on the tree) and its state, as they
    /// were drawn, and whether the scroll stood still.
    struct Down {
        /// Each touch-down its own number: a press uses one up, once.
        let number: Int
        let row: String?
        let col: String?
        let on: Bool
        let at: ContinuousClock.Instant
        let still: Bool
        /// When UIKit said the touch ended (its reset); nil while it goes on.
        var endedAt: ContinuousClock.Instant?
    }
    @ObservationIgnored private var touches = 0
    /// How long after its touch ended a touch-down may still be used by its tap or its lift.
    static let touchKeep: Duration = .milliseconds(500)

    /// The touch-down still to be used: none once it is used, and none when its touch ended
    /// more than `touchKeep` ago.
    private var liveDown: Down? {
        guard let d = down else { return nil }
        if let ended = d.endedAt, now() - ended >= Self.touchKeep { return nil }
        return d
    }
    @ObservationIgnored private var down: Down?

    /// The finger came down on the grid at crossing `row`, `col` (nil: on no crossing, or on
    /// the tree); `still`: the scroll was not moving. A press is judged from here.
    func touchDown(row: String? = nil, col: String? = nil, still: Bool = true) {
        let at = now()
        let on = row.flatMap { r in col.map { matrix?.route(row: r, col: $0) != nil } } ?? false
        touches += 1
        Haptics.prepare()
        down = Down(number: touches, row: row, col: col, on: on, at: at, still: still)
        let old = at - CoreRules.pressSettle
        movedAt = movedAt.filter { $0.value > old }
        switchedAt = switchedAt.filter { $0.value > old }
    }

    /// The touch ended, or the scroll took it (UIKit's reset): its touch-down is stamped as
    /// ended, to be used by its tap or lift within `touchKeep`, whatever comes first; a new
    /// touch-down replaces it.
    func touchReset() {
        if down?.endedAt == nil { down?.endedAt = now() }
    }

    /// The scene went inactive (a call, the notification centre): no finger press is under way.
    func touchesLost() {
        down = nil
        callout = nil
    }

    /// The screen around the grid and the tree moved, or the text size changed: everything
    /// on it slid.
    func screenMoved() {
        movedAt["*"] = now()
    }

    /// What the finger is told (a test's own).
    @ObservationIgnored var feel: @MainActor (Feel) -> Void = { Haptics.play($0) }

    /// Says a press was held back, on the status line and to VoiceOver.
    private func refuse() -> Bool {
        feel(.refused)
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
        guard let d = liveDown, d.row == row, d.col == col, d.still,
              ["*", "r\u{1}c\u{1}" + row, "c\u{1}c\u{1}" + col].allSatisfy({ stood($0, in: movedAt, before: d.at) }),
              stood(Self.cellKey(row, col), in: switchedAt, before: d.at),
              (matrix?.route(row: row, col: col) != nil) == d.on
        else { _ = refuse(); return nil }
        return d
    }

    /// A finger's tap on a crossing of the grid, where it lifted: done only as `pressed` allows,
    /// toward the other state than the one drawn at touch-down.
    func press(tapped row: String, col: String) {
        defer { down = nil }
        // Under the link's panel: nothing, and nothing said (nothing moved).
        if linkPanelOpen { return }
        // Locked, a tap only looks (a trace): nothing to hold back, nothing to say.
        if mode == .locked {
            tap(row: row, col: col)
            return
        }
        guard let d = pressed(row: row, col: col) else { return }
        tap(row: row, col: col, on: !d.on)
    }

    /// The crossing VoiceOver (or another assistive way) put its focus on, and the state it read
    /// out then: what an activate acts on, however long after. (Read by the assistive tests.)
    @ObservationIgnored private(set) var readOut: (key: String, on: Bool)?

    /// VoiceOver's focus came to crossing `row`, `col`: its state now is what was read out.
    func focused(row: String, col: String) {
        readOut = (Self.cellKey(row, col), matrix?.route(row: row, col: col) != nil)
    }

    /// VoiceOver's (or a keyboard's) activate of a crossing: on the state read out when the
    /// focus came to it (none recorded: the state now). Done only if it is still so and was not
    /// switched in the last `CoreRules.pressSettle`; else refused, and said.
    func activate(row: String, col: String) {
        if linkPanelOpen { return }
        let now = matrix?.route(row: row, col: col) != nil
        let key = Self.cellKey(row, col)
        let announced = readOut.flatMap { $0.key == key ? $0.on : nil } ?? now
        guard now == announced, stood(key, in: switchedAt, before: self.now()) else {
            _ = refuse()
            // What it is now is what is read out next: the next activate acts on it.
            readOut = (key, now)
            if let words = data.crossing(mode, row: row, col: col)?.label {
                AccessibilityNotification.Announcement(words).post()
            }
            return
        }
        // Asked the other state: that is what the crossing is read as from now on.
        readOut = (key, !announced)
        tap(row: row, col: col, on: !announced)
    }

    /// A finger's press on tree line `line` (`TreeView.line`): `action` only if the finger came
    /// down, within the last 2 s, on a still scroll, and the line had stood there for
    /// `CoreRules.pressSettle` before it. No touch-down, no press. VoiceOver, Switch Control,
    /// Voice Control and a keyboard activate a tree button by its accessibility action, which
    /// does `action` straight away (on what has the focus).
    func press(tree line: String, _ action: () -> Void) {
        defer { down = nil }
        if linkPanelOpen { return }
        guard let d = liveDown, d.still,
              ["*", "t\u{1}" + line].allSatisfy({ stood($0, in: movedAt, before: d.at) })
        else { _ = refuse(); return }
        action()
    }

    /// The crossing this phone switched last, and the one it replaced in its column (an output
    /// plays one channel), each with the state it asked for: turning so, it is not a switch from
    /// elsewhere.
    @ObservationIgnored private var ownSwitch: [String: Bool] = [:]
    /// When this phone asked for `ownSwitch`: after `ownSwitchKeep` it is no longer its own.
    @ObservationIgnored private var ownSwitchAt: ContinuousClock.Instant?
    static let ownSwitchKeep: Duration = .seconds(3)
    /// Which switch `ownSwitch` is, counted: an act's end clears it only while it is that
    /// act's, never a later act's.
    @ObservationIgnored private var ownSwitchNumber = 0

    /// This phone asks crossing `row`, `col` to be `on`.
    private func switching(row: String, col: String, on: Bool) {
        ownSwitch = [Self.cellKey(row, col): on]
        ownSwitchAt = now()
        ownSwitchNumber += 1
        guard on, let routes = matrix?.routes else { return }
        for (other, cols) in routes where other != row && cols[col] != nil {
            ownSwitch[Self.cellKey(other, col)] = false
        }
    }

    /// Notes the crossings that turned on or off, from `before` to `matrix`.
    private func noteSwitches(from before: Matrix?) {
        guard let before, let after = matrix else { return }
        let at = now()
        for row in Set(before.routes.keys).union(after.routes.keys) {
            let (b, a) = (before.routes[row] ?? [:], after.routes[row] ?? [:])
            for col in Set(b.keys).union(a.keys) where (b[col] == nil) != (a[col] == nil) {
                let key = Self.cellKey(row, col)
                // This phone's own last switch, as it asked it: no move to hold back.
                if let wanted = ownSwitch[key], wanted == (a[col] != nil),
                   let asked = ownSwitchAt, at - asked < Self.ownSwitchKeep {
                    ownSwitch[key] = nil
                    continue
                }
                switchedAt[key] = at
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

    // MARK: The lock (the core's rules: Locked, Edit and TAKE, Direct)

    /// Reads the lock against what is there now: its button, its marks and its list.
    private func readLock() {
        let (was, now) = (lockState, lock.state(whole))
        let wasOpen = fieldsOpen
        if was != now { lockState = now }
        let page = pageLock == nil ? nil : lock.pageState()
        if page != pageLock { pageLock = page }
        if wasOpen != fieldsOpen { lockTurns += 1 }
        if was.mode != now.mode { callout = nil }
        if !now.done.isEmpty { lastSaid = now.done }
        let list = lockListShown ? core.shownList(lock.list()) : nil
        if list != lockList { lockList = list }
        let undo = core.undoOffered(now)
        if undo != undoOffered { undoOffered = undo }
        let waiting = now.planned ? lock.list()?.steps.count ?? 0 : 0
        if waiting != plannedCount { plannedCount = waiting }
    }

    /// The lock of the device page that is open: Locked or Edit, never Direct, since nothing there is
    /// taken or switched. nil: no page is open. The matrix finds its own lock as it left it.
    private(set) var pageLock: PageLock?

    /// Whether a device's fields can be written in (the core's word; with no page open, as the
    /// matrix's lock has it).
    var fieldsOpen: Bool { pageLock?.open ?? (mode != .locked) }

    func pageOpened() {
        lock.pageOpened()
        let wasOpen = fieldsOpen
        pageLock = lock.pageState()
        if wasOpen != fieldsOpen { lockTurns += 1 }
    }

    /// The last device's page is left (one under another is none left).
    func pageLeft() {
        guard devicePath.isEmpty else { return }
        lock.pageLeft()
        pageLock = nil
        fieldHint = ""
        readLock()
    }

    /// The button let go on a device's page.
    func pressPageLock() {
        guard let word = pageLock?.word else { return }
        lock.pagePress(word)
        fieldHint = ""
        lastProblem = nil
        readLock()
    }

    /// A quiet line where a refusal would stand: how to begin, after a touch on a field that only the
    /// lock holds back; "" when there is none.
    private(set) var fieldHint = ""
    /// Counts those touches: the lock is marked for a moment at each.
    private(set) var lockPointed = 0
    static let hintKept: Duration = .seconds(4)

    /// A field was touched that can be written in once it is unlocked: the lock is pointed to.
    func pointToLock() {
        guard let hint = pageLock?.hint, !hint.isEmpty else { return }
        fieldHint = hint
        lockPointed += 1
        AccessibilityNotification.Announcement(hint).post()
        let pointed = lockPointed
        later(Self.hintKept) { [weak self] in
            if let self, lockPointed == pointed { fieldHint = "" }
        }
    }

    /// The button's word as a finger came down on it, and when: the press is judged by it.
    @ObservationIgnored private var lockDown: (word: String, at: ContinuousClock.Instant)?

    /// A finger came down on the button.
    func lockTouched() {
        Haptics.prepare()
        lockDown = (lockState.word, now())
    }

    /// The button let go, or activated by VoiceOver: on to the next word, or TAKE.
    func pressLock() {
        let down = lockDown ?? (lockState.word, now())
        lockDown = nil
        lockBeat()
        let was = mode
        let take = lock.press(down.word, downAgo: now() - down.at)
        callout = nil
        lastProblem = nil
        lastSaid = take ? "\(down.word) …" : ""
        readLock()
        feel(take || mode != was ? .press : .refused)
        if take { carryOut() }
    }

    /// `-open-lock` (with -fake-core only), until the app is first in front.
    @ObservationIgnored private var openLock: Mode?

    /// The app is in front (again). The first time, the mode `-open-lock` asked for is set, from
    /// the one the core has (the first start after an installation can be in Direct already, and
    /// a hold there locks again).
    func cameToFront() {
        front = true
        sendShown()
        lockBeat()
        if let asked = openLock {
            openLock = nil
            if mode != asked {
                Self.reach(asked, lock)
                readLock()
            }
        }
    }

    /// How many changes wait for TAKE: the core's list's lines.
    private(set) var plannedCount = 0

    // MARK: Saved sets and Undo

    /// The Sets sheet; nil: it is shut.
    private(set) var sets: SetsModel? {
        didSet {
            guard let oldValue, oldValue !== sets else { return }
            lastSet = oldValue.showSet
            oldValue.stopReady()
        }
    }
    /// The set opened last: "Ready check" holds the show against it.
    @ObservationIgnored private var lastSet = ""
    /// The last take can be undone: the line offers it.
    private(set) var undoOffered = false

    func openSets() {
        closeTrace()
        let sets = SetsModel(core: core, showSet: lastSet,
                             mode: { [weak self] in self?.lockState.mode ?? .locked },
                             planned: { [weak self] in self?.lockState.planned ?? false },
                             say: { [weak self] in
                                 self?.lastProblem = nil
                                 self?.lastSaid = $0
                             })
        self.sets = sets
        sets.read()
    }

    func closeSets() { sets = nil }

    /// The open set is planned for TAKE: the sheet goes, and the list of what waits opens.
    func recallSet() {
        lock.pressed()
        guard let r = sets?.planRecall() else { return }
        sets = nil
        lockListShown = true
        lastProblem = nil
        lastSaid = "\(r.name) · \(r.planned) planned" + (r.notAvailable > 0 ? " · \(r.notAvailable) not available" : "")
        readLock()
    }

    /// Puts back what the last take changed.
    func undo() {
        undoOffered = false
        lastProblem = nil
        lastSaid = "Undo …"
        let core = core
        Task {
            let said = await Task.detached { core.undo() }.value
            lastSaid = said
            refresh()
        }
    }

    // MARK: The Listen page

    /// A press on LISTEN: it plays at once whatever the lock says, and leaves what is planned
    /// alone.
    func play(_ row: ListenRow) {
        lastProblem = nil
        listen.play(left: row.left, right: row.right)
    }

    func stopListening() {
        listen.stop(reason: nil)
    }

    /// The row that says STOP: the one being started, else the one the core says plays.
    func listenPressed(_ row: ListenRow) -> Bool {
        guard let current = listen.current else { return false }
        guard current.starting else { return row.playing != nil }
        return current.patch == ListenPatch(left: row.left, right: row.right)
    }

    /// The bar at the bottom; nil: nothing plays and nothing went wrong.
    var listenBar: ListenBar? {
        if let current = listen.current, current.starting {
            let pressed = listenPage.devices.lazy.flatMap { device in
                device.groups.flatMap(\.rows).filter(self.listenPressed).map { "\(device.name) · \($0.name) \($0.channels)" }
            }.first
            return ListenBar(lines: pressed.map { [$0] } ?? listenPage.now?.what ?? [], second: "Starting", stop: true)
        }
        if listen.current != nil, let now = listenPage.now { return ListenBar(now: now) }
        return listen.lastProblem.map { ListenBar(lines: [], second: $0, stop: false) }
    }

    /// A device's page, as shown.
    func shownPage(_ id: String) -> DevicePage? { core.shownPage(whole.devicePage(id)) }

    /// A level mark in words, for VoiceOver.
    func levelWords(_ key: String) -> String { core.levelWords(key) }

    /// The matrix draws these rows and columns now (told when the set changes, not at each
    /// point of a scroll).
    func showDrawn(_ keys: [String]) {
        drawnKeys = keys
        sendShown()
    }

    /// Tells the core what of the levels and the clocks is looked at: an engine measures only
    /// while somebody does.
    private func sendShown() {
        let seen = front && !covered
        let clock = seen && devicePath.isEmpty && pane == .clock
        if clock != clocksAsked {
            clocksAsked = clock
            core.showClocks(clock)
        }
        let keys = seen ? keysShown : []
        if keys != levelsAsked {
            levelsAsked = keys
            core.showLevels(keys)
            levels.set(core.levelMarks())
        }
    }

    /// The rows and columns whose levels the screen shows now.
    private var keysShown: [String] {
        if let id = devicePath.last {
            let page = shownPage(id)
            return page.map { ($0.sent + $0.played).map(\.key) } ?? []
        }
        return switch pane {
        case .matrix: drawnKeys
        case .listen: listenPage.devices.flatMap(\.groups).flatMap(\.rows).flatMap(\.levels)
        case .tree, .clock: []
        }
    }

    /// The lock brought to `asked` from the mode it has.
    private static func reach(_ asked: Mode, _ lock: ScreenLock) {
        let now = lock.mode
        switch asked {
        case .edit:
            if now == .direct { _ = lock.hold(downAgo: .zero) }
            if now != .edit { _ = lock.press("Locked", downAgo: .zero) }
        case .direct: if now != .direct { _ = lock.hold(downAgo: .zero) }
        case .locked: if now == .direct { _ = lock.hold(downAgo: .zero) }
        }
    }

    /// The app went to the background (home, another app; not a mere .inactive: the notification
    /// centre, a call's banner, the app switcher): a Direct that was held ends. The core keeps
    /// one of the first start after an installation that was never touched.
    func wentToBackground() {
        front = false
        sendShown()
        lock.away()
        readLock()
    }

    /// The button held (`Style.holdDirect`): Direct, or locked again out of it.
    func holdLock() {
        let down = lockDown ?? (lockState.word, now())
        lockDown = nil
        lockBeat()
        lastProblem = nil
        let was = mode
        lastSaid = lock.hold(downAgo: now() - down.at)
        readLock()
        feel(mode == was ? .refused : mode == .direct ? .direct : .press)
    }

    /// Carries the take out off the main actor (it waits for every engine), then shows what came
    /// of it: what was not taken opens the list.
    private func carryOut() {
        // The phone's own ears, by the listening's one worker: it has the audio session. All of them
        // in one patch, so that nothing stops between them and an ear not planned plays on.
        var ears: [(ear: Ear, source: ListenSource, on: Bool)] = []
        for e in lock.earsTaken() {
            ears.append((e.ear, e.source, e.on))
        }
        listen.want(ears)
        let core = self.core
        acting += 1
        Task {
            await Task.detached { core.take() }.value
            acting -= 1
            lastSaid = ""
            refresh()
            feel(lockState.failed ? .refused : .taken)
            if lockState.failed { lockListShown = true }
        }
    }

    /// Every edit dropped, and locked.
    func cancelEdits() {
        lastSaid = lock.cancel()
        lockListShown = false
        readLock()
    }

    /// The `n`th line of the list, dropped.
    func dropEdit(_ n: Int) {
        lastSaid = lock.drop(n)
        readLock()
        if !lockState.planned { lockListShown = false }
    }

    /// What was not taken, planned again.
    func planAgain() {
        lastSaid = lock.again(whole)
        lockListShown = false
        readLock()
    }

    /// Once a second while it is not locked, and as the app comes to the front: after a sleep, or
    /// five minutes with no press, what is unlocked with nothing planned is locked.
    func lockBeat() {
        if lock.beat() { lastSaid = "" }
        readLock()
    }

    /// A device's field is typed in.
    func typedInField() { lock.pressed() }

    /// Why something was not done, said where a refusal stands.
    func refuse(_ words: String) {
        lastSaid = ""
        lastProblem = words
    }

    /// What was done, for the line.
    func say(_ words: String) {
        lastProblem = nil
        lastSaid = words
    }

    /// Another computer has engine `id`'s place: its web page's address, or "".
    func placeTaken(_ id: String) -> String? { core.placeTaken(device: id) }

    /// How engine `id` shows which computer it is; nil where it cannot be asked to.
    func identifyBy(_ id: String) async -> String? {
        let core = core
        return await Task.detached { try? core.identifyBy(device: id) }.value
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
        feel(.press)
        let target = Target.cell(row: row, col: col)
        let tap = data.tap(mode, target)
        switch tap {
        case .listen, .plan: switching(row: row, col: col, on: on)
        default: break
        }
        switch tap {
        case .listen(let ear, let source):
            lastSaid = ""
            lastProblem = nil
            listen.want(ear, source, on: on)
        case .plan:
            act(target, on: on)
        default:
            // A look, or in Edit a plan for TAKE.
            act(target)
        }
    }

    /// A finger held on a crossing: says what letting go will do.
    func press(row: String, col: String) {
        if linkPanelOpen { callout = nil; return }
        // Locked, a hold only looks: nothing to hold back.
        if mode == .locked {
            callout = data.crossing(mode, row: row, col: col).map { (row, col, $0) }
            heldOn = matrix?.route(row: row, col: col) != nil
            return
        }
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
        // Every way out forgets the touch-down, refused or vanished callouts too.
        defer { down = nil }
        guard !linkPanelOpen, let held = callout else { callout = nil; return }
        callout = nil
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
                lastProblem = CoreRules.words(error)
                problemOf = field
                feel(.refused)
            }
            refresh()
            if case .success = result { done(true) } else { done(false) }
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
        // The switch this act asked for, if it is the last asked (`tap` has just noted it).
        let switchNumber = ownSwitchNumber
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
                lastProblem = CoreRules.words(error)
                feel(.refused)
            }
            refresh()
            // The act ended: refused, failed or with nothing changed, its crossing is not left
            // waiting to count a later change from elsewhere as this phone's. Only its own: a
            // later act's switch, asked while this one was under way, stays that act's.
            if key != nil, let on, case .cell(let row, let col) = target,
               ownSwitchNumber == switchNumber {
                let failed = if case .failure = result { true } else { false }
                if failed || (matrix?.route(row: row, col: col) != nil) != on { ownSwitch = [:] }
            }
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
