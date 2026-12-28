// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import AnywayRouteMobile
import Foundation
import SwiftUI
import Testing
@testable import AnywayAudio

private final class Count: @unchecked Sendable {
    private let lock = NSLock()
    private var n = 0
    var value: Int { lock.withLock { n } }
    func add() { lock.withLock { n += 1 } }
}

/// The sample, with rows that can be gone and its traces counted.
private struct TestData: ScreenData {
    var base: ScreenData = RustScreenData(RouteView.sample())
    var gone: Set<String> = []
    var traces = Count()
    var noTraces = false
    /// What letting go of any crossing would do, in place of the sample's.
    var then: String?
    /// How many times the matrix, the alerts (once a refresh) and a device page were read.
    var matrices = Count()
    var alertReads = Count()
    var pages = Count()
    var crossings = Count()
    /// Routes made elsewhere (another controller), on top of the sample's: row, then column.
    var routed: [String: Set<String>] = [:]

    func matrix() -> Matrix? {
        matrices.add()
        guard let m = base.matrix(), !routed.isEmpty else { return base.matrix() }
        var routes = m.routes
        let playing = Status(kind: .playing, words: "Playing", reason: "", heardMs: nil)
        for (row, cols) in routed { for col in cols { routes[row, default: [:]][col] = playing } }
        return Matrix(byLocation: m.byLocation, sends: m.sends, receives: m.receives, routes: routes)
    }
    func rows(folds: Set<String>) -> [DrawnRow] {
        base.rows(folds: folds).filter {
            if case .channel(let key, _, _) = $0 { !gone.contains(key) } else { true }
        }
    }
    func columns(folds: Set<String>) -> [DrawnColumn] { base.columns(folds: folds) }
    func summary(rows: [String], cols: [String]) -> Summary { base.summary(rows: rows, cols: cols) }
    func focus(_ device: String) -> ScreenData {
        TestData(base: base.focus(device), gone: gone, traces: traces, then: then, routed: routed)
    }
    func trace(_ from: TraceFrom) -> TraceView? {
        traces.add()
        return noTraces ? nil : base.trace(from)
    }
    func tree(_ o: TreeOptions) -> Tree? { base.tree(o) }
    func tap(_ mode: Mode, _ target: Target) -> Tap {
        if case .cell(let row, _) = target, gone.contains(row) { return .nothing(why: "no such crossing") }
        return base.tap(mode, target)
    }
    func crossing(_ mode: Mode, row: String, col: String) -> Crossing? {
        crossings.add()
        guard !gone.contains(row), let c = base.crossing(mode, row: row, col: col) else { return nil }
        guard let then else { return c }
        return Crossing(from: c.from, to: c.to, state: c.state, then: then, label: c.label, short: c.short,
                        own: c.own)
    }
    func alerts() -> [AlertItem] {
        alertReads.add()
        return base.alerts()
    }
    func devicePage(_ id: String) -> DevicePage? {
        pages.add()
        return base.devicePage(id)
    }
    func suggest(except: String, typed: String) -> [Suggestion] { base.suggest(except: except, typed: typed) }
    func question(except: String, typed: String) -> Question? { base.question(except: except, typed: typed) }
    func owners() -> Owners { base.owners() }
    func devices() -> [Listed] { base.devices() }
    func noPage(_ id: String) -> NoPage? { base.noPage(id) }
}

@MainActor
private struct Fixture {
    let core = FakeCore()
    let changes = CoreChanges()
    let listen: ListenModel
    let defaults: UserDefaults
    let model: ScreenModel

    init(_ prepare: (UserDefaults) -> Void = { _ in }) {
        let suite = "screen-\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        prepare(defaults)
        core.setObserver(changes)
        listen = ListenModel(core: core, changes: changes, session: FakeSession(),
                             notifications: NotificationCenter())
        model = ScreenModel(core: core, listen: listen, changes: changes, defaults: defaults)
        // Each question raised comes on screen (no alert is shown in a test).
        model.alertOnScreen = { true }
    }

    /// Another model on the same core and defaults, as after a restart.
    func again() -> ScreenModel {
        ScreenModel(core: core, listen: listen, changes: changes, defaults: defaults)
    }

    func idle() async {
        await model.untilIdle()
        await listen.untilIdle()
    }

    /// The row of Stage 1-8 channel `n`.
    func row(_ n: UInt16) -> String {
        model.data.matrix()?.sends.flatMap(\.devices).flatMap(\.groups)
            .first { $0.name == "Stage 1-8" }?.channels.first { $0.n == n }?.key ?? ""
    }

    var left: String { column(0) }
    var right: String { column(1) }
    private func column(_ i: Int) -> String {
        let keys = model.columns.compactMap { if case .channel(let key, _, _) = $0 { key } else { nil } }
        return keys[i]
    }

    /// The first engine column of the Lobby speaker.
    var lobby: String {
        model.columns.compactMap {
            if case .channel(let key, "lobby", _) = $0 { key } else { nil }
        }.first ?? ""
    }

    var acts: [String] { core.calls.filter { $0.hasPrefix("act ") } }
}

/// Waits for a change to reach the model (it hops to the main actor).
@MainActor
private func until(_ done: () -> Bool) async {
    for _ in 0..<400 where !done() {
        try? await Task.sleep(for: .milliseconds(5))
    }
}

@MainActor
struct ScreenModelTests {
    @Test func theAlertsCountIsTheCoresList() async {
        let f = Fixture()
        let sample = f.core.screen().alerts()
        #expect(!sample.isEmpty)
        #expect(f.model.alerts.count == sample.count)
    }

    /// As the page: red is for what needs attention, and only a failure does.
    @Test func onlyAFailingAlertIsRed() {
        #expect(Style.levelColor("fail") == Style.attention)
        #expect(Style.levelColor("warn") == Style.mute)
        #expect(Style.levelColor("info") == Style.mute)
    }

    @Test func aDeviceChosenInTheMenuIsPushed() async {
        let f = Fixture()
        f.model.openDevice("c")
        #expect(f.model.devicePath == ["c"])
        // Chosen again while it shows: not pushed on itself.
        f.model.openDevice("c")
        #expect(f.model.devicePath == ["c"])
    }

    /// A failed Listen tap is only in the listen model's problem; the status line has both.
    @Test func aListenFailureIsOnTheStatusLineUntilTheNextAct() async {
        let f = Fixture()
        f.listen.lastProblem = "the stream is gone"
        #expect(f.model.problem == "the stream is gone")
        f.model.tap(row: "x", col: "y")
        await f.idle()
        #expect(f.model.problem == "no such crossing")
        #expect(f.listen.lastProblem == nil)
    }

    @Test func launchArgumentsOpenTheViewAndTheLockWithoutSaving() async {
        let f = Fixture {
            $0.set(true, forKey: "fake-core")
            $0.set("tree", forKey: "open-view")
            $0.set("direct", forKey: "open-lock")
        }
        #expect(f.model.pane == .tree)
        #expect(f.model.mode == .direct)
        // And again when the app is first in front.
        f.model.cameToFront()
        #expect(f.model.mode == .direct)
        #expect(f.defaults.string(forKey: "anyway-route-lock") == nil)
    }

    /// Without -fake-core they would act on a real system: not read.
    @Test func theViewAndLockArgumentsNeedTheFakeCore() async {
        let f = Fixture {
            $0.set("tree", forKey: "open-view")
            $0.set("direct", forKey: "open-lock")
        }
        #expect(f.model.pane == .matrix)
        f.model.cameToFront()
        #expect(f.model.mode == .locked)
    }

    @Test func aLaunchArgumentNamesAStreamAndChannel() {
        #expect(ListenSource(argument: "239.0.0.1:5004|Stage 1-8:3")
            == ListenSource(stream: "239.0.0.1:5004|Stage 1-8", channel: 3))
        #expect(ListenSource(argument: "Stage") == nil)
        #expect(ListenSource(argument: "Stage:x") == nil)
        #expect(ListenSource(argument: ":1") == nil)
    }

    /// Building the device page's state changes nothing the screen reads. SwiftUI builds one at
    /// each draw of the screen around the page (a `@State` initial value is made at every
    /// init); it removed a location that was not there, a change of `unsavedLocation`, which
    /// drew the screen again, for ever: with the real core, whose changes draw the screen, the
    /// app hung on a device's page (found on the loopback walk).
    @Test func aDevicePagesStateChangesNothingWhenNothingWasLeftTyped() async {
        let f = Fixture()
        final class Told: @unchecked Sendable { var changed = false }
        let told = Told()
        withObservationTracking { _ = f.model.unsavedLocation } onChange: { told.changed = true }
        _ = DevicePageState(model: f.model, id: "amp")
        #expect(!told.changed)
    }

    /// Review of 923738f5: making the state has no side effects at all (SwiftUI also makes
    /// copies it throws away); a location left typed is taken up when the page appears. A page
    /// pushed over another's takes up only its own, and the copies made of the one under it
    /// while it is covered take nothing.
    @Test func aLocationLeftTypedIsTakenUpWhenItsPageAppearsAndOnlyByIt() async {
        let f = Fixture()
        f.model.unsavedLocation["amp"] = "Stage left"
        let amp = DevicePageState(model: f.model, id: "amp")
        #expect(f.model.unsavedLocation["amp"] == "Stage left", "taken up by init")
        // Another page pushed over it, appearing; copies of the one under it made meanwhile.
        let other = DevicePageState(model: f.model, id: "lobby")
        other.appear()
        _ = DevicePageState(model: f.model, id: "amp")
        #expect(f.model.unsavedLocation["amp"] == "Stage left", "taken up by another page or a copy")
        amp.appear()
        #expect(f.model.unsavedLocation["amp"] == nil)
    }

    /// Opens locked, and unlocked is not remembered: the next start is locked again (review of
    /// 73c34d23; ViewModelsTests.eachStartOpensLocked too).
    @Test func opensLockedAndDoesNotRememberUnlocked() async {
        let f = Fixture()
        #expect(f.model.mode == .locked)
        #expect(f.model.pane == .matrix)
        #expect(!f.model.rows.isEmpty && !f.model.columns.isEmpty)
        #expect(f.model.tree != nil && !f.model.alerts.isEmpty)
        #expect(f.model.link == "Live" && f.model.listenNote == "")
        f.model.holdLock()
        #expect(f.model.mode == .direct)
        #expect(f.defaults.string(forKey: "anyway-route-lock") == nil)
        #expect(f.again().mode == .locked)
    }

    /// A held Direct ends when the app goes to the background; a mere .inactive (the notification
    /// centre, a call's banner) changes nothing.
    @Test func aHeldDirectEndsInTheBackgroundOnly() async {
        let f = Fixture()
        f.model.holdLock()
        #expect(f.model.mode == .direct)
        f.model.touchesLost()
        f.model.cameToFront()
        #expect(f.model.mode == .direct)
        f.model.wentToBackground()
        #expect(f.model.mode == .locked)
        f.model.cameToFront()
        #expect(f.model.mode == .locked)
    }

    /// A press on the lock goes to Edit: a tap is planned, marked and listed, and changes nothing;
    /// Cancel drops it and locks.
    @Test func inEditATapIsPlannedAndCancelDropsIt() async {
        let f = Fixture()
        f.model.pressLock()
        #expect(f.model.mode == .edit && f.model.lockState.word == "Edit")
        f.model.tap(row: f.row(8), col: f.lobby)
        await f.idle()
        #expect(f.model.lockState.planned && f.model.lockState.word == "Take 1")
        #expect(f.model.lockState.marks.contains { $0.row == f.row(8) && $0.kind == .coming })
        f.model.lockListShown = true
        #expect(f.model.lockList?.steps.count == 1)
        f.model.cancelEdits()
        #expect(f.model.mode == .locked && f.model.lockState.marks.isEmpty)
    }

    /// The owner, 2026-12-28: the lock said Edit, and a tap on "This phone" played at once. There
    /// too a tap is planned, and TAKE plays it.
    @Test func inEditAnEarWaitsForTake() async {
        let f = Fixture()
        var felt: [Feel] = []
        f.model.feel = { felt.append($0) }
        f.model.pressLock()
        f.model.tap(row: f.row(3), col: f.left)
        await f.idle()
        #expect(f.core.listenPatch() == ListenPatch() && f.listen.current == nil)
        #expect(f.model.lockState.word == "Take 1")
        #expect(f.model.lockState.marks.contains { $0.row == f.row(3) && $0.col == f.left })
        f.model.pressLock()
        await f.idle()
        #expect(f.model.mode == .locked)
        #expect(f.core.listenPatch().left?.channel == 3)
        #expect(felt == [.press, .press, .press, .taken])
    }

    /// The owner, build 3: This phone's Left played; in EDIT, Left off and Right on; TAKE 2 left
    /// both on. TAKE gives the ears one patch. (The fake core's grid draws Vox, Stage 1-8 channel 8,
    /// on Left and nothing on Right, whatever plays: the taps are planned against that, so Left plays
    /// channel 8 here first. Swapping the ears and both off are in ListenModelTests.)
    @Test func takeOnThisPhoneIsWhatWasPlanned() async throws {
        // Taps (row, on the Left column) and what plays after TAKE (Left, Right).
        let cases: [(name: String, taps: [(UInt16, Bool)], end: (UInt16?, UInt16?))] = [
            ("left off, right on", [(8, true), (4, false)], (nil, 4)),
            ("right on, left off", [(4, false), (8, true)], (nil, 4)),
            ("left elsewhere, right on", [(5, true), (4, false)], (5, 4)),
            ("left off alone", [(8, true)], (nil, nil)),
            ("right on alone", [(4, false)], (8, 4)),
        ]
        for c in cases {
            let f = Fixture()
            func source(_ n: UInt16?) -> AnywayAudio.ListenSource? {
                n.map { ListenSource(stream: "239.0.0.1:5004|Stage 1-8", channel: $0) }
            }
            f.listen.setEar(.left, source(8))
            await f.idle()
            f.model.pressLock()
            #expect(f.model.mode == .edit, "\(c.name)")
            for (row, left) in c.taps { f.model.tap(row: f.row(row), col: left ? f.left : f.right) }
            await f.idle()
            #expect(f.model.lockState.word == "Take \(c.taps.count)", "\(c.name)")
            #expect(f.core.listenPatch() == ListenPatch(left: source(8), right: nil), "\(c.name): nothing before TAKE")
            let before = f.core.calls.count
            f.model.pressLock()
            await f.idle()
            #expect(f.core.listenPatch() == ListenPatch(left: source(c.end.0), right: source(c.end.1)), "\(c.name)")
            // One patch, or one stop: nothing in between.
            let steps = f.core.calls.dropFirst(before).filter { $0.hasPrefix("setListen") || $0 == "stop" }
            #expect(steps.count == 1, "\(c.name): \(steps)")
        }
    }

    /// Held, the lock says so to the finger; a press it does not take is a warning.
    @Test func theLockIsFelt() async {
        let f = Fixture()
        var felt: [Feel] = []
        f.model.feel = { felt.append($0) }
        f.model.holdLock()
        f.model.holdLock()
        f.model.pressLock()
        f.model.tap(row: f.row(8), col: f.lobby)
        await f.idle()
        // Not with an edit that waits.
        f.model.holdLock()
        #expect(felt == [.direct, .press, .press, .press, .refused])
        f.model.cancelEdits()
    }

    /// What was planned is there at the next start (the core keeps it), in Edit, and waits for TAKE;
    /// Edit with nothing planned is not remembered.
    @Test func aPlanIsThereAtTheNextStart() async {
        let f = Fixture()
        f.model.pressLock()
        #expect(f.model.mode == .edit)
        #expect(f.again().mode == .locked)
        // The same core, so the same lock: locked now.
        f.model.lockBeat()
        f.model.pressLock()
        f.model.tap(row: f.row(8), col: f.lobby)
        await f.idle()
        let again = f.again()
        #expect(again.mode == .edit && again.lockState.word == "Take 1")
        #expect(again.lockState.marks == f.model.lockState.marks)
        again.cancelEdits()
        #expect(f.again().mode == .locked)
    }

    @Test func foldsAndFocusAreRemembered() async {
        let f = Fixture()
        let all = f.model.rows
        let location = all.lazy.compactMap {
            if case .location(let key, _, _) = $0 { key } else { nil }
        }.first ?? ""
        f.model.toggleFold(location)
        #expect(f.model.folds == [location])
        #expect(f.model.rows.count < all.count)
        #expect(f.again().rows == f.model.rows)
        f.model.toggleFold(location)
        #expect(f.model.folds.isEmpty && f.model.rows == all)

        let columns = f.model.columns.count
        f.model.setFocus("lobby")
        #expect(f.model.focus == "lobby")
        #expect(f.model.columns.count < columns)
        let again = f.again()
        #expect(again.focus == "lobby" && again.columns == f.model.columns)
        f.model.setFocus(nil)
        #expect(f.model.focus == nil && f.model.columns.count == columns)
        #expect(f.again().focus == nil)
    }

    @Test func aFocusOnAGoneDeviceIsAllDevices() async {
        let f = Fixture { $0.set("gone", forKey: "anyway-route-focus") }
        #expect(f.model.focus == nil)
        #expect(f.model.rows == f.core.screen().rows(folds: []))
        #expect(f.model.columns == f.core.screen().columns(folds: []))
        // Kept: a device not found yet may still come.
        #expect(f.defaults.string(forKey: "anyway-route-focus") == "gone")
    }

    /// The focus narrows the matrix only: a trace and the tree are of the whole system.
    @Test func theFocusNarrowsOnlyTheMatrix() async {
        let f = Fixture()
        let tree = f.model.tree
        f.model.open(Said(words: "", opens: .value(of: .receive(device: "amp", output: 1)), atMs: nil))
        await f.idle()
        let trace = f.model.trace
        #expect(trace != nil)
        f.model.setFocus("lobby")
        #expect(f.model.trace == trace && f.model.tree == tree)
    }

    @Test func lockedTapOpensTheTraceAndChangesNothing() async {
        let f = Fixture()
        f.model.tap(row: f.row(8), col: f.left)
        await f.idle()
        #expect(f.model.traced == .listen(ear: .left))
        #expect(f.model.trace != nil)
        #expect(f.core.listenPatch().isEmpty)
        #expect(!f.core.calls.contains { $0.hasPrefix("setListen") })
        #expect(f.acts.count == 1 && f.acts[0].hasPrefix("act locked"))
        f.model.closeTrace()
        #expect(f.model.traced == nil && f.model.trace == nil)
    }

    @Test func listenTraceHasTheMeasuredLabelsInOrder() async throws {
        let f = Fixture()
        f.listen.setEar(.left, ListenSource(stream: "239.0.0.1:5004|Stage 1-8", channel: 8))
        await f.idle()
        f.model.tap(row: f.row(8), col: f.left)
        await f.idle()
        f.listen.refreshReport()
        let trace = try #require(f.model.trace)
        #expect(TraceSheet.ear(of: trace) == .left)
        let report = try #require(f.listen.report?.left)
        #expect(TraceSheet.measuredLabels(report: report) == [
            "State", "Delay", "Margin", "Received", "Lost", "Late", "Duplicated", "Reordered", "Jitter",
            "Dropouts", "Longest", "Rate", "Underruns", "Resyncs",
        ])
        let values = TraceSheet.measured(report.stats).map(\.value)
        #expect(values[0] == "receiving" && values[1] == "92 ms" && values[2] == "31 ms")
        #expect(values[8] == "0.4 ms" && values[11] == "\u{2212}3.2 ppm")
    }

    @Test func onlyATraceEndingAtListenHasAnEar() async throws {
        let f = Fixture()
        let data = f.model.whole
        let left = try #require(data.trace(.listen(ear: .left)))
        let right = try #require(data.trace(.listen(ear: .right)))
        #expect(TraceSheet.ear(of: left) == .left)
        #expect(TraceSheet.ear(of: right) == .right)
        let receive = try #require(data.trace(.receive(device: "amp", output: 1)))
        #expect(TraceSheet.ear(of: receive) == nil)
    }

    @Test func theSheetDrawsTheCoresToolsInOrder() throws {
        let f = Fixture()
        let data = f.model.whole
        let receive = try #require(data.trace(.receive(device: "amp", output: 1)))
        #expect(TraceSheet.toolWords(receive) == ["Open Amp rack", "Alert"])
        #expect(receive.tools.allSatisfy { $0.opens != nil })
        let ear = try #require(data.trace(.listen(ear: .left)))
        #expect(TraceSheet.toolWords(ear).isEmpty)
    }

    @Test func aLineIsSpokenAsPhrasesAndItsLinks() {
        let link = Target.deviceName(device: "amp")
        let parts = [
            Said(words: "0 received · since ", opens: nil, atMs: nil), Said(words: "—", opens: link, atMs: 0),
            Said(words: " in ", opens: nil, atMs: nil), Said(words: "2 s", opens: nil, atMs: nil),
        ]
        let spoken = TraceSheet.spoken(parts)
        #expect(spoken.map(\.words) == ["0 received · since", TraceSheet.clockTime(ms: 0), "in 2 s"])
        #expect(spoken.map { $0.link?.opens } == [nil, link, nil])
        #expect(TraceSheet.spoken([Said(words: "level —", opens: nil, atMs: nil)]).map(\.words) == ["level —"])
    }

    @Test func aTraceThatIsGoneClosesTheSheet() async {
        let f = Fixture()
        f.model.tap(row: f.row(8), col: f.left)
        await f.idle()
        #expect(f.model.trace != nil)
        f.core.screenData = TestData(noTraces: true)
        await until { f.model.traced == nil }
        #expect(f.model.traced == nil && f.model.trace == nil && f.model.tracedCell == nil)
    }

    @Test func aTraceLinesWordsBreakOnlyAtSpaces() {
        let link = Target.deviceName(device: "amp")
        let words = TraceSheet.words([
            Said(words: "clock ", opens: nil, atMs: nil), Said(words: "Rack B", opens: link, atMs: nil),
            Said(words: ", then", opens: nil, atMs: nil),
        ])
        // A link is one word, so that its underline is one line.
        #expect(words.map { $0.map(\.words) } == [["clock"], ["Rack B", ","], ["then"]])
        #expect(words[1][0].said.opens == link && words[1][1].said.opens == nil)
    }

    @Test func aTimeIsDrawnOnTheDayClock() throws {
        let utc = try #require(TimeZone(identifier: "UTC"))
        #expect(TraceSheet.clockTime(ms: 14 * 3_600_000 + 5 * 60_000 + 9_000, timeZone: utc) == "14:05:09")
    }

    @Test func aDeviceOpenedFromTheTraceClosesTheSheet() async {
        let f = Fixture()
        f.model.tap(row: f.row(8), col: f.left)
        await f.idle()
        f.model.open(Said(words: "Amp", opens: .deviceName(device: "amp"), atMs: nil))
        await f.idle()
        #expect(f.model.devicePath == ["amp"])
        #expect(f.model.traced == nil && f.model.trace == nil)
    }

    @Test func theTracedCellIsTheOneThatOpenedTheTraceShown() async {
        let f = Fixture()
        let (row, left) = (f.row(8), f.left)
        f.model.tap(row: row, col: left)
        await f.idle()
        #expect(f.model.tracedCell?.row == row && f.model.tracedCell?.col == left)
        // Another trace, not opened from a cell: no cell is its own.
        f.model.open(Said(words: "", opens: .value(of: .send(name: "Stage 1-8", destination: "239.0.0.1:5004", channel: 1)),
                          atMs: nil))
        await f.idle()
        #expect(f.model.traced == .send(name: "Stage 1-8", destination: "239.0.0.1:5004", channel: 1))
        #expect(f.model.tracedCell == nil)
        f.model.tap(row: row, col: left)
        await f.idle()
        f.model.closeTrace()
        #expect(f.model.tracedCell == nil)
    }

    private func roots(_ model: ScreenModel) -> [Root] {
        model.tree?.locations.flatMap(\.roots) ?? []
    }

    @Test func problemsOnlyIsTheCoresFilter() {
        let f = Fixture()
        #expect(roots(f.model).count > 1)
        f.model.treeOptions.problemsOnly = true
        #expect(roots(f.model).map(\.name) == ["Console mix"])
    }

    @Test func aBranchOpensItsTrace() async throws {
        let f = Fixture()
        let branch = try #require(roots(f.model).flatMap(\.branches).first { $0.device == "amp" })
        f.model.showTrace(branch.from)
        #expect(f.model.traced == .receive(device: "amp", output: 1) && f.model.trace != nil)
    }

    @Test func aRootOpensTheTraceOfItsFirstChannel() async throws {
        let f = Fixture()
        let root = try #require(roots(f.model).first { $0.name == "Stage 1-8" })
        f.model.showTrace(root.from)
        #expect(f.model.traced == .send(name: "Stage 1-8", destination: "239.0.0.1:5004", channel: 1))
    }

    /// The core's "Sends" line names its own trace.
    @Test func aSendsLineFromHereOpensItsSendsTrace() throws {
        let f = Fixture()
        f.model.treeOptions.fromHere = "c"
        let line = try #require(f.model.tree?.here?.sends.first)
        f.model.showTrace(try #require(line.from))
        #expect(f.model.traced == .send(name: "Console mix", destination: "239.0.0.2:5004", channel: 1))
    }

    @Test func aTreeFoldIsTheCoresAndIsRemembered() throws {
        let f = Fixture()
        let location = try #require(f.model.tree?.locations.first)
        f.model.toggleFold("t:\(location.key)")
        #expect(f.model.tree?.locations.first?.folded == true)
        #expect(f.model.tree?.locations.first?.roots.isEmpty == true)
        #expect(f.again().tree == f.model.tree)
    }

    @Test func fromHereOffersTheMatrixsDevicesAndShowsThatOnesHead() {
        let f = Fixture()
        #expect(f.model.hereDevices.map(\.key).sorted() == ["amp", "c", "l", "lobby", "s"])
        // A folded location would hide what feeds the device: "from here" takes no folds.
        for location in f.model.tree?.locations ?? [] { f.model.toggleFold("t:\(location.key)") }
        f.model.treeOptions.fromHere = "c"
        #expect(f.model.tree?.here?.deviceName == "Console")
        // What feeds it and what it feeds are the core's two lists.
        #expect(f.model.tree?.here?.above.map(\.root.device) == ["s"])
        #expect(f.model.tree?.here?.below.contains { $0.branch.device == "amp" } == true)
        // A device that is not there: the whole tree, not an empty one.
        f.model.treeOptions.fromHere = "gone"
        #expect(f.model.tree?.here == nil && f.model.tree?.locations.isEmpty == false)
    }

    private func step(
        _ kind: StepKind, _ words: String, _ mark: Mark, lost: UInt64? = nil, late: UInt64? = nil, clock: String = ""
    ) -> Step {
        Step(kind: kind, device: "amp", deviceName: "Amp rack", label: "", index: 1, row: "", channelKind: nil,
             words: words, reason: "", heardMs: nil, mark: mark, lost: lost, late: late, clock: clock)
    }

    private func root(_ words: String, _ mark: Mark, problem: Bool) -> Root {
        Root(key: "k", device: "c", deviceName: "Console", channels: "1-4", name: "Console mix", count: 4,
             place: "", folded: false, step: step(.send, words, mark), square: nil, side: .all,
             problem: problem, branches: [], from: .unknown)
    }

    @Test func theTreesRowsReadAsTheMockups() throws {
        let f = Fixture()
        let all = roots(f.model)
        let stage = try #require(all.first { $0.name == "Stage 1-8" })
        #expect(TreeText.name(stage).text == "Stagebox A · Stage 1-8 · 8 ch")
        // The core's words as they are: "Sending", as a receive's "Playing" (the mockup words its
        // clock "locked").
        #expect(TreeText.state(stage.step).text == "Sending")
        let console = try #require(stage.branches.first { $0.device == "c" })
        #expect(TreeText.name(console).text == "FOH Booth / Rack B / Console · ch 1-6")
        #expect(!console.step.clock.isEmpty)
        #expect(TreeText.state(console.step).text == "Playing · — lost · — late · clock \(console.step.clock)")
        #expect(console.runs.map(\.kind) == ["Jack"])
        #expect(TreeText.run(console.runs[0]).text == "In 1 · In 2 · In 3 · In 4 · In 5 · In 6")
        let amp = try #require(all.flatMap(\.branches).first { $0.device == "amp" && $0.problem })
        #expect(TreeText.state(amp.step).problem)
        #expect(TreeText.run(amp.runs[0]).text == "Main L · Main R · after a problem")
        // After the problem: said, not red again.
        #expect(!TreeText.run(amp.runs[0]).problem)
    }

    @Test func aReceivesCountsAreShownKnownOrNot() {
        #expect(TreeText.state(step(.receive, "Playing", .ok)).text == "Playing · — lost · — late")
        #expect(TreeText.state(step(.receive, "Playing", .ok, lost: 0, late: 3)).text == "Playing · 0 lost · 3 late")
        #expect(TreeText.state(step(.send, "sending", .ok)).text == "sending")
    }

    @Test func aStepAfterAProblemSaysSoAndIsNotRed() {
        let line = TreeText.state(step(.receive, "Playing", .afterProblem))
        #expect(line.text == "after a problem · — lost · — late")
        #expect(!line.problem)
    }

    @Test func aFailedOutputsRunIsRedWithTheCoresWords() {
        let line = TreeText.run(LeafRun(kind: "Jack", labels: ["Out 1", "Out 3"],
                                        words: "the card no longer has this output", mark: .problem))
        #expect(line.text == "Out 1 · Out 3 · the card no longer has this output")
        #expect(line.problem)
    }

    @Test func aSendThatListsNoReceivesShowsAndSpeaksItsProblem() {
        let failed = root("not seen on the network", .problem, problem: true)
        #expect(TreeText.hidesProblem(failed))
        #expect(TreeText.spoken(failed) == ["Console · Console mix · 4 ch", "not seen on the network"])
        let quiet = root("sending", .ok, problem: false)
        #expect(!TreeText.hidesProblem(quiet))
        #expect(TreeText.spoken(quiet) == ["Console · Console mix · 4 ch"])
    }

    @Test func unlockedTapSetsListenToWhatWasDrawn() async throws {
        let f = Fixture()
        f.model.holdLock()
        let (row, right) = (f.row(3), f.right)
        f.model.tap(row: row, col: right)
        await f.idle()
        #expect(f.core.calls.contains("setListen L=— R=239.0.0.1:5004|Stage 1-8:3"))
        #expect(f.listen.current?.patch.right?.channel == 3)
        // Through the listen model's worker, not `act`.
        #expect(f.acts.isEmpty)
        // Drawn on (Vox on the left ear): a tap takes it off.
        let (vox, left) = (f.row(8), f.left)
        guard case .listen(_, let source) = f.model.data.tap(.direct, .cell(row: vox, col: left)) else {
            Issue.record("not a listen crossing"); return
        }
        f.listen.setEar(.left, source)
        await f.idle()
        f.model.tap(row: vox, col: left)
        await f.idle()
        #expect(f.core.listenPatch().left == nil)
        #expect(f.core.listenPatch().right?.channel == 3)
    }

    // MARK: Review 2 of #129

    /// I1: own is two values compared a cell, never the core's whole crossing.
    @Test func ownIsComparedNotAskedOfTheCoreACell() {
        let data = TestData()
        let f = Fixture()
        f.core.screenData = data
        let content = GridContent(rows: f.model.rows, columns: f.model.columns, data: data)
        var own = 0
        for r in f.model.rows.indices {
            for c in f.model.columns.indices where content.isOwn(row: r, col: c) { own += 1 }
        }
        #expect(own > 0)
        #expect(data.crossings.value == 0)
    }

    /// I2: a tap asks for the state the person saw; a second tap before the first has ended asks
    /// the same again, and the crossing shows pending until its act ends.
    @Test func aSecondTapBeforeTheFirstEndsAsksTheSameAgain() async {
        let f = Fixture()
        f.model.holdLock()
        let (row, col) = (f.row(8), f.lobby)
        f.model.tap(row: row, col: col)
        #expect(f.model.pending.contains(ScreenModel.cellKey(row, col)))
        #expect(f.model.lastSaid.hasSuffix(" …"))
        f.model.tap(row: row, col: col)
        await f.idle()
        #expect(f.acts.count == 2)
        #expect(f.acts.allSatisfy { $0.hasSuffix(" to on") })
        #expect(f.model.pending.isEmpty)
        #expect(f.model.lastSaid.hasSuffix(" · done"))
    }

    /// I2: letting go asks for what the callout said when the finger came down.
    @Test func lettingGoAsksForWhatTheCalloutSaid() async {
        let f = Fixture()
        f.model.holdLock()
        let (row, col) = (f.row(8), f.lobby)
        f.model.touchDown(row: row, col: col)
        f.model.press(row: row, col: col)
        #expect(f.model.callout?.crossing.then == "let go to connect")
        f.model.letGo()
        await f.idle()
        #expect(f.acts.count == 1 && f.acts[0].hasSuffix(" to on"))
    }

    /// I3: a Listen tap is built on the core's patch, the one the grid draws, not the listen
    /// model's own memory of it.
    @Test func aListenTapIsBuiltOnTheCoresPatch() async throws {
        let f = Fixture()
        f.model.holdLock()
        let (row, right) = (f.row(3), f.right)
        f.model.tap(row: row, col: right)
        await f.idle()
        #expect(f.listen.current?.patch.right?.channel == 3)
        // The core dropped the ear (its stream went): the listen model still remembers it.
        try f.core.setListen(ListenPatch())
        #expect(f.listen.current?.patch.right?.channel == 3)
        // Drawn off, so the tap connects it again; it does not turn the remembered ear off.
        f.model.tap(row: row, col: right)
        await f.idle()
        #expect(f.core.listenPatch().right?.channel == 3)
    }

    /// I4: a device with no page says why, in the core's words.
    @Test func aDeviceWithNoPageSaysWhyInTheCoresWords() {
        let f = Fixture()
        let page = DevicePageState(model: f.model, id: "gone")
        #expect(page.page == nil)
        #expect(page.noPage == NoPage(kind: .gone, words: "This device is gone"))
        #expect(DevicePageState(model: f.model, id: "amp").noPage == nil)
    }

    /// I5: a location left with the near-duplicate question open is kept, not saved, and asked
    /// again when the page opens.
    @Test func aLocationLeftWithTheQuestionOpenIsKeptAndAskedAgain() async {
        let f = Fixture()
        let page = laptop(f)
        page.type(.location, "FohBooth")
        // As on the phone: the page is left (Matrix tapped) with the field still focused, so it
        // was never submitted.
        page.leave()
        await f.idle()
        #expect(f.core.calls.isEmpty)
        let again = DevicePageState(model: f.model, id: "l")
        again.appear()
        #expect(again.text(.location) == "FohBooth")
        #expect(again.question?.ask == "Use FOH Booth?")
        again.keep()
        await f.idle()
        #expect(f.core.calls == ["setLocation l FohBooth"])
    }

    /// I6: a clock link opens the device page at its clock, which the page draws.
    @Test func aClockLinkOpensTheDevicePageAtItsClock() async throws {
        let f = Fixture()
        f.model.open(.value(of: .clock(device: "c")))
        await f.idle()
        #expect(f.model.devicePath == ["c"])
        #expect(f.model.clockShown == "c")
        #expect(try #require(f.model.whole.devicePage("c")).clock.rows.isEmpty == false)
    }

    // MARK: Presses: nothing acts on what slid under the finger

    /// A row above went: the crossings under it slid up, and a tap on one within 800 ms of the
    /// rebuild does nothing and says so; one above it, which stood, is pressed at once; after
    /// 800 ms the one that slid is pressed too.
    @Test func aTapOnACrossingThatSlidUnderTheFingerDoesNothing() async throws {
        let f = Fixture()
        f.model.holdLock()
        var t = ContinuousClock.now
        f.model.now = { t }
        let (above, gone, below, col) = (f.row(1), f.row(2), f.row(8), f.lobby)
        let count = f.model.rows.count
        f.core.screenData = TestData(gone: [gone])
        await until { f.model.rows.count < count }
        f.model.touchDown(row: below, col: col)
        f.model.press(tapped: below, col: col)
        await f.idle()
        #expect(f.acts.isEmpty)
        #expect(f.model.lastSaid == "The matrix moved as you pressed. Nothing changed; press again.")
        // Held: no callout either.
        f.model.touchDown(row: below, col: col)
        f.model.press(row: below, col: col)
        #expect(f.model.callout == nil)
        f.model.touchDown(row: above, col: col)
        f.model.press(tapped: above, col: col)
        await f.idle()
        #expect(f.acts.count == 1)
        t += .milliseconds(800)
        f.model.touchDown(row: below, col: col)
        f.model.press(tapped: below, col: col)
        await f.idle()
        #expect(f.acts.count == 2)
    }

    /// Rows that come or go above what is in view move the scroll by as much, so that what is
    /// in view stays where it was.
    @Test func aRowGoneAboveWhatIsInViewMovesTheScrollByItsHeight() async throws {
        let f = Fixture()
        let gone = f.row(2)
        let i = try #require(f.model.rows.firstIndex { if case .channel(gone, _, _) = $0 { true } else { false } })
        try #require(f.model.rows.count > i + 3)
        let geometry = GridGeometry(rows: f.model.rows, columns: f.model.columns)
        // The first row in view is two below the one that goes (the pinned headers cover the
        // viewport's top).
        f.model.viewport = CGRect(x: 0, y: geometry.y(i + 3) - geometry.head.height, width: 390, height: 600)
        let count = f.model.rows.count
        f.core.screenData = TestData(gone: [gone])
        await until { f.model.rows.count < count }
        #expect(f.model.shift.count == 1)
        #expect(f.model.shift.by == CGPoint(x: 0, y: -(geometry.y(i + 1) - geometry.y(i))))
    }

    /// The tree: a press on a send that slid when one above it folded does nothing; after
    /// 800 ms it is done.
    @Test func aPressOnATreeLineThatSlidDoesNothing() throws {
        let f = Fixture()
        var t = ContinuousClock.now
        f.model.now = { t }
        let roots = try #require(f.model.tree).locations.flatMap(\.roots)
        try #require(roots.count >= 2)
        f.model.toggleFold("t:\(roots[0].key)")
        var done = 0
        f.model.touchDown()
        f.model.press(tree: TreeView.id(roots[roots.count - 1])) { done += 1 }
        #expect(done == 0)
        #expect(f.model.lastSaid == "The matrix moved as you pressed. Nothing changed; press again.")
        // No touch-down: refused (VoiceOver and the rest come by the button's accessibility
        // action, not this way).
        f.model.press(tree: TreeView.id(roots[roots.count - 1])) { done += 1 }
        #expect(done == 0)
        t += .milliseconds(800)
        f.model.touchDown()
        f.model.press(tree: TreeView.id(roots[roots.count - 1])) { done += 1 }
        #expect(done == 1)
        // A touch-down left over from long ago (a scroll that took it): refused.
        f.model.touchDown()
        f.model.touchReset()
        t += .seconds(3)
        f.model.press(tree: TreeView.id(roots[roots.count - 1])) { done += 1 }
        #expect(done == 1)
    }

    // MARK: Review 3: the press guard

    private static let moved = "The matrix moved as you pressed. Nothing changed; press again."

    /// (b) Another controller makes the route aimed at between touch-down and lift: the press
    /// is on what was drawn at touch-down, and it changed, so nothing is done.
    @Test func aRouteMadeElsewhereWhileTheFingerIsDownIsNotSwitchedBack() async {
        let f = Fixture()
        f.model.holdLock()
        let (row, col) = (f.row(8), f.lobby)
        f.model.touchDown(row: row, col: col)
        f.core.screenData = TestData(routed: [row: [col]])
        await until { f.model.matrix?.route(row: row, col: col) != nil }
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.isEmpty)
        #expect(f.model.lastSaid == Self.moved)
    }

    /// (b) A crossing switched elsewhere less than 800 ms before the touch-down does nothing;
    /// after 800 ms it is pressed, toward the other state than the one drawn.
    @Test func aCrossingSwitchedElsewhereJustBeforeThePressDoesNothing() async {
        let f = Fixture()
        f.model.holdLock()
        var t = ContinuousClock.now
        f.model.now = { t }
        let (row, col) = (f.row(8), f.lobby)
        f.core.screenData = TestData(routed: [row: [col]])
        await until { f.model.matrix?.route(row: row, col: col) != nil }
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.isEmpty)
        #expect(f.model.lastSaid == Self.moved)
        t += .milliseconds(800)
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1 && f.acts[0].hasSuffix(" to off"))
    }

    /// (b) A callout said "connect" when the finger came down; switched elsewhere while held,
    /// letting go does nothing rather than what the callout no longer says.
    @Test func lettingGoOfACrossingSwitchedWhileHeldDoesNothing() async {
        let f = Fixture()
        f.model.holdLock()
        let (row, col) = (f.row(8), f.lobby)
        f.model.touchDown(row: row, col: col)
        f.model.press(row: row, col: col)
        #expect(f.model.callout?.crossing.then == "let go to connect")
        f.core.screenData = TestData(routed: [row: [col]])
        await until { f.model.matrix?.route(row: row, col: col) != nil }
        f.model.letGo()
        await f.idle()
        #expect(f.acts.isEmpty)
        #expect(f.model.lastSaid == Self.moved)
    }

    /// (c) Two rebuilds before the view applies the scroll: their shifts add up.
    @Test func twoRebuildsBeforeAFrameShiftTheScrollByBoth() async throws {
        let f = Fixture()
        let (one, two) = (f.row(2), f.row(3))
        let i = try #require(f.model.rows.firstIndex { if case .channel(one, _, _) = $0 { true } else { false } })
        try #require(f.model.rows.count > i + 4)
        let geometry = GridGeometry(rows: f.model.rows, columns: f.model.columns)
        f.model.viewport = CGRect(x: 0, y: geometry.y(i + 4) - geometry.head.height, width: 390, height: 600)
        let count = f.model.rows.count
        f.core.screenData = TestData(gone: [one])
        await until { f.model.rows.count == count - 1 }
        f.core.screenData = TestData(gone: [one, two])
        await until { f.model.rows.count == count - 2 }
        #expect(f.model.shift.count == 2)
        #expect(f.model.shift.by.y == -(geometry.y(i + 2) - geometry.y(i)))
        f.model.shiftApplied()
        #expect(f.model.shift.by == .zero)
    }

    /// (f) No touch-down recorded, no press: a finger's tap with none fails closed, and so does
    /// a tree button pressed with no finger seen while the phone is used with fingers.
    @Test func aPressWithNoTouchDownDoesNothing() async {
        let f = Fixture()
        f.model.holdLock()
        f.model.press(tapped: f.row(8), col: f.lobby)
        await f.idle()
        #expect(f.acts.isEmpty)
        #expect(f.model.lastSaid == Self.moved)
        var done = false
        f.model.press(tree: "r\u{1}x") { done = true }
        #expect(!done)
    }

    /// (a) Rows move when they move, a finger down or not, and the press on one that slid is
    /// refused; the scroll moving at touch-down, or the screen around the grid moving, holds the
    /// press back.
    @Test func rowsMoveUnderAFingerAndAMovingScreenHoldsThePressBack() async {
        let f = Fixture()
        f.model.holdLock()
        var t = ContinuousClock.now
        f.model.now = { t }
        let (gone, row, col) = (f.row(2), f.row(8), f.lobby)
        let rows = f.model.rows
        f.model.touchDown(row: row, col: col)
        f.core.screenData = TestData(gone: [gone])
        await until { f.model.generation > 1 }
        #expect(f.model.rows.count == rows.count - 1)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.isEmpty && f.model.lastSaid == Self.moved)
        t += .seconds(1)
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1)
        f.model.touchDown(row: row, col: col, still: false)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1 && f.model.lastSaid == Self.moved)
        f.model.screenMoved()
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1 && f.model.lastSaid == Self.moved)
    }

    /// (e) VoiceOver acts on the state read out when its focus came to the crossing: read "off",
    /// connected elsewhere, activated 2 s later through refreshes, it does nothing and says so.
    @Test func voiceOverActsOnTheStateReadOutWhenItsFocusCame() async {
        let f = Fixture()
        f.model.holdLock()
        var t = ContinuousClock.now
        f.model.now = { t }
        let (row, col) = (f.row(8), f.lobby)
        f.model.focused(row: row, col: col)
        f.core.screenData = TestData(routed: [row: [col]])
        await until { f.model.matrix?.route(row: row, col: col) != nil }
        t += .seconds(2)
        f.core.screenData = TestData(then: "Anything", routed: [row: [col]])
        await until { f.model.generation > 2 }
        f.model.activate(row: row, col: col)
        await f.idle()
        #expect(f.acts.isEmpty)
        #expect(f.model.lastSaid == Self.moved)
        // Read out again (on): it disconnects.
        f.model.focused(row: row, col: col)
        f.model.activate(row: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1 && f.acts[0].hasSuffix(" to off"))
    }

    // MARK: Review 4

    /// 1. The touch-down is forgotten when UIKit resets the touch (a scroll took it), on every
    /// way out of a hold, and when the scene goes inactive: a later tap with none is refused.
    @Test func aTouchDownIsForgottenOnResetLetGoAndInactive() async {
        let f = Fixture()
        f.model.holdLock()
        let (row, col) = (f.row(8), f.lobby)
        var t = ContinuousClock.now
        f.model.now = { t }
        f.model.touchDown(row: row, col: col)
        f.model.touchReset()
        t += .milliseconds(600)
        f.model.press(tapped: row, col: col)
        // A hold whose callout never came: letting go still forgets it.
        f.model.touchDown(row: row, col: col)
        f.model.letGo()
        f.model.press(tapped: row, col: col)
        f.model.touchDown(row: row, col: col)
        f.model.touchesLost()
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.isEmpty)
        // The tap of the touch itself, judged in the same turn as its reset, still acts.
        f.model.touchDown(row: row, col: col)
        f.model.touchReset()
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1)
    }

    /// 3. Scrolled to the grid's end, a row gone below the first in view gives no shift, yet
    /// what is in view slides down as the end comes up: a press on it is refused.
    @Test func aSlideAtTheGridsEndWithNoShiftIsMarked() async throws {
        let f = Fixture()
        f.model.holdLock()
        let geometry = GridGeometry(rows: f.model.rows, columns: f.model.columns)
        let height: CGFloat = 400
        try #require(geometry.size.height > height + 100)
        f.model.viewport = CGRect(x: 0, y: geometry.size.height - height, width: 390, height: height)
        let last = try #require(f.model.rows.last { if case .channel = $0 { true } else { false } })
        guard case .channel(let gone, _, _) = last else { return }
        let (row, col) = (f.row(1) == gone ? f.row(2) : f.row(1), f.lobby)
        let count = f.model.rows.count
        f.core.screenData = TestData(gone: [gone])
        await until { f.model.rows.count < count }
        #expect(f.model.shift.by == .zero)
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.isEmpty && f.model.lastSaid == Self.moved)
    }

    /// 5. Undoing one's own route at once is not refused: the crossing this phone switched, in
    /// the state it asked, is no switch from elsewhere.
    @Test func undoingOnesOwnRouteAtOnceIsNotRefused() async {
        let f = Fixture()
        f.model.holdLock()
        let (row, col) = (f.row(8), f.lobby)
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        // The engine does it before its act ends: the route comes on.
        f.core.screenData = TestData(routed: [row: [col]])
        await f.idle()
        #expect(f.acts.count == 1 && f.acts[0].hasSuffix(" to on"))
        await until { f.model.matrix?.route(row: row, col: col) != nil }
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 2 && f.acts[1].hasSuffix(" to off"))
        #expect(f.model.lastSaid != Self.moved)
    }

    /// 5. Locked, a tap only looks: on a crossing that slid it says nothing about a move.
    @Test func aLockedLookSaysNothingAboutAMove() async {
        let f = Fixture()
        let (gone, row, col) = (f.row(2), f.row(8), f.lobby)
        let count = f.model.rows.count
        f.core.screenData = TestData(gone: [gone])
        await until { f.model.rows.count < count }
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.model.mode == .locked)
        #expect(f.model.lastSaid != Self.moved)
    }

    // MARK: Review 5

    /// 1. Each touch-down is used once, by its tap or lift, until 500 ms after UIKit says the
    /// touch ended: a tap judged after the reset still acts; used, or too old, it is refused.
    @Test func aTouchDownIsUsedOnceUntilHalfASecondAfterItsEnd() async {
        let f = Fixture()
        f.model.holdLock()
        var t = ContinuousClock.now
        f.model.now = { t }
        let (row, col) = (f.row(8), f.lobby)
        f.model.touchDown(row: row, col: col)
        f.model.touchReset()
        try? await Task.sleep(for: .milliseconds(50))
        t += .milliseconds(300)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1 && f.model.lastSaid == Self.moved)
        t += .seconds(1)
        f.model.touchDown(row: row, col: col)
        f.model.touchReset()
        t += .milliseconds(600)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1)
    }

    /// 2. VoiceOver activating one crossing twice, focus never moving: the second acts on the
    /// state its own act made; after another controller's change it is refused once, said, and
    /// then acts.
    @Test func voiceOverActivatingOneCrossingTwiceActsBothTimes() async {
        let f = Fixture()
        f.model.holdLock()
        var t = ContinuousClock.now
        f.model.now = { t }
        let (row, col) = (f.row(8), f.lobby)
        f.model.focused(row: row, col: col)
        f.model.activate(row: row, col: col)
        f.core.screenData = TestData(routed: [row: [col]])
        await f.idle()
        await until { f.model.matrix?.route(row: row, col: col) != nil }
        #expect(f.acts.count == 1 && f.acts[0].hasSuffix(" to on"))
        t += .seconds(1)
        f.model.activate(row: row, col: col)
        f.core.screenData = TestData()
        await f.idle()
        await until { f.model.matrix?.route(row: row, col: col) == nil }
        #expect(f.acts.count == 2 && f.acts[1].hasSuffix(" to off"))
        // Another controller connects it: refused once, then on what it is now.
        t += .seconds(1)
        f.core.screenData = TestData(routed: [row: [col]])
        await until { f.model.matrix?.route(row: row, col: col) != nil }
        t += .seconds(1)
        f.model.activate(row: row, col: col)
        await f.idle()
        #expect(f.acts.count == 2 && f.model.lastSaid == Self.moved)
        f.model.activate(row: row, col: col)
        await f.idle()
        #expect(f.acts.count == 3 && f.acts[2].hasSuffix(" to off"))
    }

    /// 3. An act that ends with nothing changed leaves no "own" switch behind: the same route
    /// made elsewhere afterwards is a switch from elsewhere, and a press at once is refused.
    @Test func anActThatChangedNothingLeavesNoOwnSwitch() async {
        let f = Fixture()
        f.model.holdLock()
        let (row, col) = (f.row(8), f.lobby)
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1)
        f.core.screenData = TestData(routed: [row: [col]])
        await until { f.model.matrix?.route(row: row, col: col) != nil }
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1 && f.model.lastSaid == Self.moved)
    }

    /// The end of an act clears only its own "own" switch: one that ends with nothing changed
    /// while a later act is under way leaves the later one's, so that route coming on is no
    /// switch from elsewhere and undoing it at once is not refused.
    @Test func anActsEndClearsOnlyItsOwnSwitch() async {
        let f = Fixture()
        f.model.holdLock()
        // The model's clock, held: no run is slow enough to pass the 3 s an own switch is kept.
        let t = ContinuousClock.now
        f.model.now = { t }
        f.core.holdActs = true
        let (a, b, col) = (f.row(7), f.row(8), f.lobby)
        f.model.touchDown(row: a, col: col)
        f.model.press(tapped: a, col: col)
        // The fake engine numbers its acts as they begin, each on a thread of its own: the
        // second pressed only once the first has begun, so that act 0 is the first's.
        await until { f.core.begun == 1 }
        f.model.touchDown(row: b, col: col)
        f.model.press(tapped: b, col: col)
        await until { f.core.begun == 2 }
        // The first ends with nothing changed; then the engine makes the second.
        f.core.letAct(0)
        await until { f.acts.count == 1 }
        f.core.screenData = TestData(routed: [b: [col]])
        await until { f.model.matrix?.route(row: b, col: col) != nil }
        f.core.letAct(1)
        await until { f.acts.count == 2 }
        await f.idle()
        f.model.touchDown(row: b, col: col)
        f.model.press(tapped: b, col: col)
        f.core.letAct(2)
        await f.idle()
        #expect(f.acts.count == 3 && f.acts[2].hasSuffix(" to off"))
        #expect(f.model.lastSaid != Self.moved)
    }

    // MARK: Forget, and another device in the place of one that was used

    /// "Forget" asks first, naming the device as it is saved, and forgets the one asked about;
    /// with another saved there by then, nothing is done and the core says why.
    @Test func forgetAsksThenForgetsTheDeviceAskedAbout() async {
        let f = Fixture()
        #expect(f.model.canForget("d-amp"))
        f.model.openDevice("d-amp")
        f.model.askForget("d-amp")
        let ask = f.model.trustAsk!
        #expect(ask.button == "Remove")
        #expect(ask.title == "Remove \(CoreRules.shortName(f.core.savedDevice(device: "d-amp")!.name))?")
        #expect(ask.message == "It comes back if it answers again.")
        // The alert's closing may clear the question first: the button holds it.
        f.model.cancelTrust()
        f.model.confirmTrust(ask)
        #expect(f.core.calls.filter { $0.hasPrefix("forget") } == ["forget d-amp"])
        #expect(!f.core.devices().contains { $0.id == "d-amp" })
        #expect(!f.model.devicePath.contains("d-amp"))
        #expect(f.model.problem == nil)
    }

    /// The link panel's "Remove all not reachable": one question for all of them, each removed, the
    /// count is "N of N live", and after a restart they are still gone. A route is not touched.
    @Test func removeAllNotReachable() async throws {
        let f = Fixture()
        f.core.addGone(2)
        await until { f.model.linkRows.count == 7 }
        #expect(f.model.linkSummary.title == "5 of 7 live")
        #expect(f.model.removableGone == ["d-gone-1", "d-gone-2"])
        let acts = f.acts.count
        f.model.askRemove(f.model.removableGone)
        let ask = try #require(f.model.trustAsk)
        #expect(ask.title == "Remove 2 devices?")
        #expect(ask.button == "Remove" && ask.message == "It comes back if it answers again.")
        f.model.confirmTrust(ask)
        await until { f.model.linkRows.count == 5 }
        #expect(f.core.calls.filter { $0.hasPrefix("forget") } == ["forget d-gone-1", "forget d-gone-2"])
        #expect(f.model.linkSummary.title == "5 of 5 live")
        #expect(f.model.removableGone.isEmpty)
        #expect(f.acts.count == acts)
        let again = f.again()
        #expect(!again.linkRows.contains { $0.id.hasPrefix("d-gone") })
    }

    /// "Remove all not reachable": one that answers again before the press is kept.
    @Test func removeAllKeepsOneThatAnswersAgain() async throws {
        let f = Fixture()
        f.core.addGone(2)
        await until { f.model.linkRows.count == 7 }
        f.model.askRemove(f.model.removableGone, goneOnly: true)
        let ask = try #require(f.model.trustAsk)
        f.core.answersAgain("d-gone-2")
        f.model.confirmTrust(ask)
        await until { f.model.linkRows.count == 6 }
        #expect(f.core.calls.filter { $0.hasPrefix("forget") } == ["forget d-gone-1"])
        #expect(f.model.linkRows.contains { $0.id == "d-gone-2" })
    }

    /// One row swiped: only that one; Cancel keeps it.
    @Test func removeOneRowAndCancelKeepsIt() async throws {
        let f = Fixture()
        f.core.addGone(2)
        await until { f.model.linkRows.count == 7 }
        f.model.askRemove(["d-gone-1"])
        #expect(f.model.trustAsk?.title == "Remove \(CoreRules.shortName("Old engine 1"))?")
        f.model.cancelTrust()
        #expect(f.model.linkRows.contains { $0.id == "d-gone-1" })
        f.model.askRemove(["d-gone-1"])
        f.model.confirmTrust(try #require(f.model.trustAsk))
        await until { f.model.linkRows.count == 6 }
        #expect(!f.model.linkRows.contains { $0.id == "d-gone-1" })
        #expect(f.model.linkRows.contains { $0.id == "d-gone-2" })
        #expect(f.model.linkSummary.title == "5 of 6 live")
        // A live one can be removed too, where the core lets it go.
        #expect(f.model.canForget("d-amp"))
    }

    /// A question about a device that iOS did not show is taken back 2 s later, with a line: its
    /// buttons do not go dead, and the next tap asks again.
    @Test func aDeviceQuestionNotOnScreenIsTakenBack() {
        let f = Fixture()
        var waits: [Duration] = []
        f.model.later = { d, then in waits.append(d); then() }
        f.model.alertOnScreen = { false }
        f.model.askForget("d-amp")
        #expect(waits == [DevicesModel.shownWithin])
        #expect(f.model.trustAsk == nil)
        #expect(f.model.problem == CoreRules.notAsked)
        f.model.alertOnScreen = { true }
        f.model.askForget("d-amp")
        #expect(f.model.trustAsk != nil)
    }

    /// One kept from an earlier version's list (not said to be the person's) can be forgotten:
    /// the core says so, not the row's trust.
    @Test func oneKeptFromAnOldListCanBeForgotten() async {
        let f = Fixture()
        f.core.keptFromOldList("d-amp")
        #expect(f.core.trust().first { $0.id == "d-amp" }?.own == false)
        #expect(f.model.canForget("d-amp"))
        #expect(!f.model.canForget("d-nowhere"))
    }

    @Test func forgetDoesNothingWhenAnotherIsSavedThereByThen() async {
        let f = Fixture()
        f.model.askForget("d-amp")
        let ask = f.model.trustAsk!
        f.core.swapDevice("d-amp")
        f.model.confirmTrust(ask)
        #expect(f.core.devices().contains { $0.id == "d-amp" })
        #expect(f.model.problem?.hasPrefix("Not done:") == true)
    }

    /// Another device answers in the place of one that was used: a press on its crossing asks first,
    /// in the core's words, and plans nothing. "Use it" goes on with the press.
    @Test func aPressOnAnotherDeviceAsksFirstAndUseItGoesOn() async {
        let f = Fixture()
        let (row, id) = (f.row(8), "lobby")
        f.model.holdLock()
        f.core.otherAnswers(id, name: "Monitors")
        let acts = f.acts.count
        f.model.tap(row: row, col: f.lobby)
        await f.idle()
        let ask = f.model.deviceAsk!
        #expect(ask.question.ask.hasSuffix("Use it?"))
        #expect(f.acts.count == acts + 1 && f.model.problem == nil)
        // The alert's closing may clear the question first: the button holds it.
        f.model.dropAsk()
        f.model.use(ask)
        await f.idle()
        #expect(f.core.calls.contains("useThisOne \(id)"))
        #expect(f.acts.count == acts + 2 && f.model.deviceAsk == nil)
        #expect(f.model.question(id) == nil)
    }

    /// "Not now" is not asked again: the next press says what is there, whole, with the button that
    /// takes it beside it; any other press takes the button away.
    @Test func notNowIsNotAskedAgainAndOffersItBesideTheLine() async {
        let f = Fixture()
        let row = f.row(8)
        f.model.holdLock()
        f.core.otherAnswers("lobby", name: "Monitors")
        f.model.tap(row: row, col: f.lobby)
        await f.idle()
        f.model.notNow(f.model.deviceAsk!)
        #expect(f.core.calls.contains("notNow lobby") && f.model.deviceAsk == nil)
        f.model.tap(row: row, col: f.lobby)
        await f.idle()
        #expect(f.model.deviceAsk == nil, "asked twice")
        #expect(f.model.problem == f.model.question("lobby")?.said)
        let offer = f.model.deviceOffer!
        #expect(offer.question.yes == "Use it")
        f.model.use(offer)
        await f.idle()
        #expect(f.model.deviceOffer == nil && f.model.question("lobby") == nil && f.model.problem == nil)
    }

    /// Listening to a sender that is another by now is asked about too, and stopping never is.
    @Test func listeningToAnotherDeviceAsksFirst() async {
        let f = Fixture()
        f.model.holdLock()
        let sender = f.model.owners.rows[f.row(1)]!
        f.core.otherAnswers(sender, name: "Monitors")
        f.model.tap(row: f.row(1), col: f.left)
        await f.idle()
        #expect(f.model.deviceAsk != nil)
        #expect(!f.core.calls.contains { $0.hasPrefix("setListen") })
    }

    // MARK: The lock of a device's page

    /// Come with Direct on, a device's page says Edit and can be written in; back in the matrix it is
    /// Direct again. Locked there, only the page is.
    @Test func aDevicesPageSaysEditNeverDirect() {
        let f = Fixture()
        f.model.holdLock()
        f.model.openDevice("l")
        f.model.pageOpened()
        #expect(f.model.pageLock?.word == "Edit" && f.model.fieldsOpen && f.model.mode == .direct)
        f.model.pressPageLock()
        #expect(f.model.pageLock?.word == "Locked" && !f.model.fieldsOpen && f.model.mode == .direct)
        f.model.pageLeft()
        #expect(f.model.pageLock != nil, "a page is still open")
        f.model.devicePath = []
        f.model.pageLeft()
        #expect(f.model.pageLock == nil && f.model.mode == .direct && f.model.lockState.word == "Direct")
    }

    /// A touch on a field while the page is locked points to the lock: a quiet line, no refusal; it
    /// goes by itself, and as the lock is pressed.
    @Test func aTouchOnALockedFieldPointsToTheLock() {
        let f = Fixture()
        var then: [@MainActor () -> Void] = []
        f.model.later = { _, act in then.append(act) }
        f.model.openDevice("l")
        f.model.pageOpened()
        let page = DevicePageState(model: f.model, id: "l")
        #expect(page.waitsForLock && !page.editable)
        f.model.pointToLock()
        #expect(f.model.fieldHint == "Press LOCKED to edit" && f.model.problem == nil && f.model.lockPointed == 1)
        f.model.pointToLock()
        then[0]()
        #expect(!f.model.fieldHint.isEmpty, "the second touch keeps it")
        then[1]()
        #expect(f.model.fieldHint.isEmpty)
        f.model.pointToLock()
        f.model.pressPageLock()
        #expect(f.model.fieldHint.isEmpty && page.editable && !page.waitsForLock)
        f.model.pointToLock()
        #expect(f.model.fieldHint.isEmpty, "nothing to point to")
    }

    /// What is typed on a page unlocked there is saved as it is left, though the matrix is locked.
    @Test func whatIsTypedIsSavedAsThePageIsLeft() async {
        let f = Fixture()
        f.model.openDevice("l")
        f.model.pageOpened()
        f.model.pressPageLock()
        let page = DevicePageState(model: f.model, id: "l")
        page.type(.name, "Laptop two")
        f.model.devicePath = []
        page.leave()
        f.model.pageLeft()
        await f.idle()
        #expect(f.core.calls.contains("setName l Laptop two"))
        #expect(f.model.mode == .locked && !f.model.fieldsOpen)
    }

    // MARK: Live badge

    /// Every device reachable: a dot and "Live"; VoiceOver hears how many.
    @Test func theHeaderSignsAllLiveWithADot() async {
        let f = Fixture()
        let s = f.model.linkSummary
        #expect(s.state == .live && s.sign == .dot && s.header == "Live")
        #expect(s.label == "Live, all 5 devices")
    }

    /// Some missing: a cross in place of the dot, and how many are there.
    @Test func theHeaderSignsSomeMissingWithACross() async {
        let f = Fixture()
        f.core.setReachable(id: "d-amp", false)
        await until { f.model.linkSummary.state == .degraded }
        let s = f.model.linkSummary
        #expect(s.sign == .cross && s.header == "4 of 5 live" && s.short == "4 of 5")
        #expect(s.label == "Degraded, 4 of 5 devices live. Shows the devices.")
    }

    /// None of those known: a cross and "Lost".
    @Test func theHeaderSignsNoneReachableAsLost() async {
        let f = Fixture()
        for d in f.core.devices() { f.core.setReachable(id: d.id, false) }
        await until { f.model.linkSummary.state == .lost }
        let s = f.model.linkSummary
        #expect(s.sign == .cross && s.header == "Lost")
        #expect(s.title == "0 of 5 live")
    }

    /// One that is connected and does not answer is not live: a cross in the header, and the
    /// core's line in the panel, before those that are.
    @Test func theHeaderSignsOneThatDoesNotAnswerWithACross() async {
        let f = Fixture()
        let line = "Not answering. Shown as of 14:05."
        f.core.setOld(id: "d-booth", line)
        await until { f.model.linkSummary.state == .degraded }
        let s = f.model.linkSummary
        #expect(s.sign == .cross && s.header == "4 of 5 live" && s.short == "4 of 5")
        #expect(s.label == "Degraded, 4 of 5 devices live. Shows the devices.")
        #expect(s.title == "4 of 5 live")
        #expect(s.rows.first?.id == "d-booth" && s.rows.first?.words == line)
        #expect(s.rows.first?.reachable == false, "marked as not live")
        f.core.setOld(id: "d-booth", nil)
        await until { f.model.linkSummary.state == .live }
        #expect(f.model.linkSummary.sign == .dot)
    }

    /// All connected and none answers: "No answer", not "Live" and not "Lost". One that answers
    /// now and then does answer.
    @Test func theHeaderSaysNoAnswerWhenNoneAnswers() async {
        let f = Fixture()
        for d in f.core.devices() { f.core.setOld(id: d.id, "Not answering. Shown as of 14:05.") }
        await until { f.model.linkSummary.state == .lost }
        let s = f.model.linkSummary
        #expect(s.sign == .cross && s.header == "No answer")
        #expect(s.label == "No answer, 0 of 5 devices live. Shows the devices.")
        #expect(s.title == "0 of 5 live")
        f.core.setOld(id: "d-amp", "Answers only now and then. Shown as of 14:05.", nowAndThen: true)
        await until { f.model.linkSummary.state == .degraded }
        #expect(f.model.linkSummary.sign == .cross && f.model.linkSummary.header == "0 of 5 live")
        #expect(f.model.linkSummary.title == "0 of 5 live")
    }

    /// No device yet: "Searching" while a search is under way, else "No devices"; both as today.
    @Test func theHeaderSaysSearchingOrNoDevices() async {
        let f = Fixture()
        f.core.searching = true
        f.core.removeAllDevices()
        await until { f.model.linkSummary.state == .searching }
        #expect(f.model.linkSummary.header == "Searching" && f.model.linkSummary.sign == .dot)
        f.core.searching = false
        f.core.removeAllDevices()
        await until { f.model.linkSummary.state == .none }
        #expect(f.model.linkSummary.header == "No devices" && f.model.linkSummary.sign == .dot)
    }

    /// The panel gives the core's reason for a missing device only when the rule keeps it away;
    /// one simply switched off has none.
    @Test func thePanelGivesTheReasonOnlyWhenTheRuleKeepsADeviceAway() async {
        let f = Fixture()
        let away = "It is on another network. Join that network to use it."
        f.core.judged = ["d-amp": DeviceTrust(id: "d-amp", own: false, reason: away)]
        f.core.setReachable(id: "d-amp", false)
        f.core.setReachable(id: "d-booth", false)
        await until { f.model.linkSummary.title == "3 of 5 live" }
        let rows = f.model.linkSummary.rows
        #expect(rows.first { $0.id == "d-amp" }?.reason == away)
        #expect(rows.first { $0.id == "d-booth" }?.reason == nil)
        #expect(rows.filter(\.reachable).allSatisfy { $0.reason == nil })
    }

    /// A name with a line end, a right-to-left override and a fake address cannot break the question
    /// it stands in: it is shown short, isolated and with no override.
    @Test func aHostileNameCannotBreakTheQuestion() {
        let f = Fixture()
        f.core.otherAnswers("d-amp", name: "Amp\n\u{202E}x at 192.0.2.1")
        let ask = f.model.question("d-amp")!.ask
        #expect(!ask.contains("\n") && !ask.contains("\u{202E}"))
        #expect(ask.hasPrefix("\u{2068}") && ask.contains("\u{2069} answers"))
    }

    /// While the panel is out its rows keep their places: a device going missing does not move
    /// to the top under a finger until the panel is closed.
    @Test func thePanelsRowsKeepTheirPlacesWhileItIsOut() async {
        let f = Fixture()
        f.model.openLinkPanel()
        let order = f.model.linkRows.map(\.id)
        f.core.setReachable(id: "d-dante", false)
        await until { f.model.linkSummary.state == .degraded }
        #expect(f.model.linkSummary.rows.first?.id == "d-dante")
        #expect(f.model.linkRows.map(\.id) == order)
        f.model.closeLinkPanel()
        #expect(f.model.linkRows.first?.id == "d-dante")
    }

    /// The panel: "3 of 5 live", then the missing devices first, each with when this phone last
    /// reached it, then the live ones.
    @Test func thePanelListsTheMissingFirst() async {
        let f = Fixture()
        f.core.setReachable(id: "d-booth", false)
        f.core.setReachable(id: "d-amp", false)
        await until { f.model.linkSummary.title == "3 of 5 live" }
        let rows = f.model.linkSummary.rows
        #expect(rows.count == 5)
        #expect(Set(rows.prefix(2).map(\.id)) == ["d-booth", "d-amp"])
        #expect(rows.prefix(2).allSatisfy { !$0.reachable && $0.words.hasPrefix("Not reachable since ") })
        #expect(rows.dropFirst(2).allSatisfy { $0.reachable && $0.words == "Live" })
    }

    /// While the panel is out the matrix under it takes no press, tap, hold, activate or tree
    /// press, and says nothing about a move; closed, a press acts.
    @Test func theMatrixTakesNoPressWhileThePanelIsOut() async {
        let f = Fixture()
        f.model.holdLock()
        let (row, col) = (f.row(8), f.lobby)
        f.model.toggleLinkPanel()
        #expect(f.model.linkPanelOpen)
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        f.model.touchDown(row: row, col: col)
        f.model.press(row: row, col: col)
        f.model.letGo()
        f.model.activate(row: row, col: col)
        var treePressed = false
        f.model.touchDown()
        f.model.press(tree: "x") { treePressed = true }
        await f.idle()
        #expect(f.acts.isEmpty && !treePressed && f.model.callout == nil)
        #expect(f.model.lastSaid != Self.moved)
        f.model.toggleLinkPanel()
        #expect(!f.model.linkPanelOpen)
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1)
    }

    /// Locked, a tap only looks; under the panel it does not even look.
    @Test func aLockedTapUnderThePanelOpensNothing() async {
        let f = Fixture()
        f.model.openLinkPanel()
        f.model.touchDown(row: f.row(8), col: f.lobby)
        f.model.press(tapped: f.row(8), col: f.lobby)
        await f.idle()
        #expect(f.model.traced == nil && f.acts.isEmpty)
    }

    /// The panel lies over the matrix: opening and closing it stamps no move, so a press
    /// straight after acts, and nothing is shifted.
    @Test func thePanelNeverMovesTheGrid() async {
        let f = Fixture()
        f.model.holdLock()
        let (row, col) = (f.row(8), f.lobby)
        let rows = f.model.rows
        f.model.toggleLinkPanel()
        f.model.toggleLinkPanel()
        #expect(f.model.rows == rows && f.model.shift.by == .zero)
        f.model.touchDown(row: row, col: col)
        f.model.press(tapped: row, col: col)
        await f.idle()
        #expect(f.acts.count == 1 && f.model.lastSaid != Self.moved)
    }

    /// I7: "From here" offers the core's list.
    @Test func fromHereIsTheCoresList() {
        let f = Fixture()
        #expect(f.model.hereDevices == f.model.whole.devices())
        #expect(!f.model.hereDevices.isEmpty)
    }

    @Test(.timeLimit(.minutes(1))) func quickListenTapsEndOnTheLast() async {
        let f = Fixture()
        f.model.holdLock()
        let left = f.left
        f.core.holdListens = true
        f.model.tap(row: f.row(1), col: left)
        await until { f.core.calls.contains { $0.hasPrefix("setListen") } }
        f.model.tap(row: f.row(2), col: left)
        f.model.tap(row: f.row(3), col: left)
        #expect(f.listen.current?.patch.left?.channel == 3)
        f.core.holdListens = false
        await f.idle()
        #expect(f.core.calls.contains("interrupt"))
        #expect(f.core.listenPatch().left?.channel == 3)
        #expect(f.listen.current?.patch.left?.channel == 3)
        #expect(!f.core.calls.contains { $0.contains("Stage 1-8:2") })
    }

    @Test func anUnlockedTapOnAnEngineActsAndSaysWhatItDid() async {
        let f = Fixture()
        f.model.holdLock()
        f.model.tap(row: f.row(8), col: f.lobby)
        await f.idle()
        #expect(f.acts.count == 1 && f.acts[0].hasPrefix("act direct"))
        #expect(f.model.lastSaid.hasSuffix(" · done"))
        #expect(f.model.lastProblem == nil && f.model.traced == nil)
    }

    @Test func aRefusalIsTheLastProblem() async {
        let f = Fixture()
        f.model.tap(row: "x", col: "y")
        await f.idle()
        #expect(f.model.lastProblem == "no such crossing")
        #expect(f.model.lastSaid == "")
    }

    @Test func pressShowsTheCrossingAndLettingGoTapsIt() async {
        let f = Fixture()
        let (row, col) = (f.row(8), f.left)
        f.model.touchDown(row: row, col: col)
        f.model.press(row: row, col: col)
        #expect(f.model.callout?.row == row && f.model.callout?.col == col)
        #expect(f.model.callout?.crossing.then == "playing · let go to trace")
        #expect(f.acts.isEmpty)
        f.model.letGo()
        #expect(f.model.callout == nil)
        await f.idle()
        #expect(f.model.traced == .listen(ear: .left))

        f.model.touchDown(row: row, col: col)

        f.model.press(row: row, col: col)
        f.model.cancelPress()
        f.model.letGo()
        await f.idle()
        #expect(f.model.callout == nil && f.acts.count == 1)
    }

    @Test func letGoAfterTheCrossingWentDoesNothing() async {
        let f = Fixture()
        f.model.holdLock()
        let (row, col) = (f.row(8), f.lobby)
        f.model.touchDown(row: row, col: col)
        f.model.press(row: row, col: col)
        #expect(f.model.callout != nil)
        // Gone, and let go before the change has reached the model.
        f.core.screenData = TestData(gone: [row])
        f.model.letGo()
        #expect(f.model.callout == nil)
        await f.idle()
        #expect(f.acts.isEmpty && f.model.lastProblem == nil)
    }

    @Test func aHeldCalloutIsReadAgainOnEveryChange() async {
        let f = Fixture()
        f.model.holdLock()
        let (row, col) = (f.row(8), f.lobby)
        f.model.touchDown(row: row, col: col)
        f.model.press(row: row, col: col)
        #expect(f.model.callout != nil && f.model.callout?.crossing.then != "Something else")
        // What letting go will do changed while the finger is held: the callout says so.
        f.core.screenData = TestData(then: "Something else")
        await until { f.model.callout?.crossing.then == "Something else" }
        #expect(f.model.callout?.crossing.then == "Something else")
        #expect(f.model.callout?.row == row && f.model.callout?.col == col)
        // The crossing went: the callout closes, and letting go does nothing.
        f.core.screenData = TestData(gone: [row])
        await until { f.model.callout == nil }
        #expect(f.model.callout == nil)
        f.model.letGo()
        await f.idle()
        #expect(f.acts.isEmpty)
    }

    /// Every engine read is a change: those that come together are one refresh.
    @Test func manyChangesInARowAreOneRefresh() async {
        let f = Fixture()
        let data = TestData()
        f.core.screenData = data
        for _ in 0..<49 { f.changes.coreChanged() }
        await until { data.alertReads.value > 0 }
        try? await Task.sleep(for: .milliseconds(200))
        #expect(data.alertReads.value == 1)
    }

    /// The whole matrix is decoded once a refresh, focused or not.
    @Test func theMatrixIsReadOnceARefresh() async {
        let f = Fixture()
        f.model.setFocus("lobby")
        #expect(f.model.focus == "lobby")
        let data = TestData()
        f.core.screenData = data
        await until { data.alertReads.value > 0 }
        #expect(data.matrices.value == 1)
    }

    @Test func aTraceIsDrawnAgainOnEveryChange() async {
        let f = Fixture()
        f.model.tap(row: f.row(8), col: f.left)
        await f.idle()
        let data = TestData()
        f.core.screenData = data
        await until { data.traces.value == 1 }
        #expect(data.traces.value == 1)
        f.core.screenData = data
        await until { data.traces.value == 2 }
        #expect(data.traces.value == 2 && f.model.trace != nil)
    }

    @Test func aDeviceNameAndAnAlertOpenTheirViews() async {
        let f = Fixture()
        f.model.holdLock()
        f.model.open(Said(words: "Amp", opens: .deviceName(device: "amp"), atMs: nil))
        await f.idle()
        #expect(f.model.devicePath == ["amp"])
        f.model.open(Said(words: "plain", opens: nil, atMs: nil))
        await f.idle()
        #expect(f.acts.count == 1)

        f.model.devicePath = []
        f.model.alertsShown = true
        f.model.openAlert(f.model.alerts[0])
        await f.idle()
        #expect(f.acts.count == 2)
        #expect(!f.model.alertsShown)
        #expect(f.model.traced != nil || !f.model.devicePath.isEmpty)
    }

    // MARK: The device page

    /// Laptop's page, unlocked.
    private func laptop(_ f: Fixture) -> DevicePageState {
        if f.model.mode == .locked { f.model.holdLock() }
        return DevicePageState(model: f.model, id: "l")
    }

    /// The page is read from the core once a change, however often the view asks.
    @Test func theDevicePageIsReadOnceAChange() async {
        let f = Fixture()
        let data = TestData()
        f.core.screenData = data
        await until { data.alertReads.value > 0 }
        let page = laptop(f)
        for _ in 0..<5 {
            _ = page.page
            _ = page.editable
            _ = page.text(.name)
        }
        #expect(page.page?.name == "Laptop")
        #expect(data.pages.value == 1)
        let next = TestData()
        f.core.screenData = next
        await until { next.alertReads.value > 0 }
        _ = page.page
        _ = page.text(.location)
        #expect(next.pages.value == 1)
    }

    @Test func aNearDuplicateIsAskedBeforeSaving() async {
        let f = Fixture()
        let page = laptop(f)
        page.type(.location, "FohBooth")
        page.submit(.location)
        await f.idle()
        #expect(page.question?.ask == "Use FOH Booth?")
        #expect(page.text(.location) == "FohBooth")
        #expect(f.core.calls.isEmpty)
        // Leaving the field asks nothing anew and saves nothing.
        page.submit(.location)
        page.leave()
        await f.idle()
        #expect(f.core.calls.isEmpty)
        page.take()
        await f.idle()
        #expect(f.core.calls.last == "setLocation l FOH Booth")
        #expect(page.question == nil)
    }

    @Test func keepSavesWhatWasTyped() async {
        let f = Fixture()
        let page = laptop(f)
        page.type(.location, "FohBooth")
        page.submit(.location)
        page.keep()
        await f.idle()
        #expect(f.core.calls == ["setLocation l FohBooth"])
        #expect(page.question == nil)
    }

    @Test func typingAgainDropsTheQuestion() async {
        let f = Fixture()
        let page = laptop(f)
        page.type(.location, "FohBooth")
        page.submit(.location)
        page.type(.location, "Green room")
        #expect(page.question == nil)
        page.submit(.location)
        await f.idle()
        #expect(f.core.calls == ["setLocation l Green room"])
    }

    @Test func aSuggestionIsSavedAsItIs() async throws {
        let f = Fixture()
        let page = laptop(f)
        #expect(page.suggestions.isEmpty)
        page.type(.location, "Fo")
        let offer = try #require(page.suggestions.first)
        #expect(offer.last == "FOH Booth")
        page.take(offer)
        await f.idle()
        // The laptop's own location already: nothing to save.
        #expect(f.core.calls.isEmpty)
        page.type(.location, "Ho")
        page.take(try #require(page.suggestions.first))
        await f.idle()
        #expect(f.core.calls == ["setLocation l House"])
    }

    @Test func namesAndPortNamesAreSavedOnceWhenChanged() async {
        let f = Fixture()
        let page = laptop(f)
        page.type(.name, "Laptop")
        page.submit(.name)
        page.type(.name, "Laptop 2")
        page.submit(.name)
        page.submit(.name)
        await f.idle()
        page.type(.port(output: true, index: 2), "Main")
        page.leave()
        await f.idle()
        #expect(f.core.calls == ["setName l Laptop 2", "setPortName l out 2 Main"])
    }

    @Test func aRefusedSaveShowsWhyAndKeepsWhatWasTyped() async {
        let f = Fixture()
        let page = laptop(f)
        f.core.refusal = .refused("the name is too long")
        page.type(.name, "Laptop 2")
        page.submit(.name)
        await f.idle()
        #expect(f.model.problem == "the name is too long")
        #expect(page.text(.name) == "Laptop 2")
        // Leaving the field again tries again.
        f.core.refusal = nil
        page.submit(.name)
        await f.idle()
        #expect(f.core.calls == ["setName l Laptop 2", "setName l Laptop 2"])
        #expect(f.model.problem == nil)
        // Saved: the field shows the device's value again.
        #expect(page.text(.name) == "Laptop")
    }

    @Test func anotherFieldsSuccessLeavesTheRefusalShown() async {
        let f = Fixture()
        let page = laptop(f)
        f.core.refusal = .refused("the name is too long")
        page.type(.name, "Laptop 2")
        page.submit(.name)
        await f.idle()
        f.core.refusal = nil
        page.type(.port(output: true, index: 1), "Main")
        page.submit(.port(output: true, index: 1))
        await f.idle()
        #expect(f.model.problem == "the name is too long")
    }

    @Test func savesLandInTheOrderMade() async {
        let f = Fixture()
        let page = laptop(f)
        f.core.slowEdit = "setName l First"
        page.type(.name, "First")
        page.submit(.name)
        // Asked again while under way: not sent twice.
        page.submit(.name)
        page.type(.name, "Second")
        page.submit(.name)
        // Back to the device's value while saves are under way: still to be saved.
        page.type(.name, "Laptop")
        page.submit(.name)
        await f.idle()
        #expect(f.core.calls == ["setName l First", "setName l Second", "setName l Laptop"])
    }

    @Test func lockedPagesAreReadOnlyAndLockingDropsAnEdit() async {
        let f = Fixture()
        let page = laptop(f)
        #expect(page.editable)
        page.type(.name, "Lapt")
        #expect(page.text(.name) == "Lapt")
        page.type(.location, "FohBooth")
        page.submit(.location)
        f.model.holdLock()
        #expect(!page.editable)
        #expect(page.text(.name) == "Laptop")
        #expect(page.text(.location) == "FOH Booth")
        #expect(page.question == nil && page.suggestions.isEmpty)
        page.submit(.name)
        page.take()
        page.keep()
        page.type(.name, "Other")
        page.submit(.name)
        await f.idle()
        #expect(f.core.calls.isEmpty)
        // Unlocked again: the dropped edit does not come back.
        f.model.holdLock()
        #expect(page.text(.name) == "Laptop")
        #expect(page.question == nil)
    }

    /// A device's name in the grid opens its page; the phone's ears have none.
    @Test func theGridsDeviceNamesNameTheirPages() {
        let f = Fixture()
        let content = GridContent(rows: f.model.rows, columns: f.model.columns, data: f.model.data)
        let rows = f.model.rows.indices.compactMap { content.rowLabel($0).page }
        #expect(rows.sorted() == ["amp", "c", "l", "lobby", "s"])
        #expect(content.deviceRuns.compactMap(\.page).sorted() == ["amp", "c", "l", "lobby", "s"])
        for page in rows { #expect(f.model.whole.devicePage(page) != nil) }
    }
}

/// Notices that come before the main actor has handled the first are one; one after it is
/// handled again.
@Test @MainActor func coreChangesThatComeTogetherAreOne() async {
    let changes = CoreChanges()
    let told = Count()
    changes.add { told.add() }
    for _ in 0..<50 { changes.coreChanged() }
    await until { told.value > 0 }
    try? await Task.sleep(for: .milliseconds(100))
    #expect(told.value == 1)
    changes.coreChanged()
    await until { told.value > 1 }
    #expect(told.value == 2)
}
