// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI
import UIKit
import XCTest
@testable import AnywayAudio

/// The assistive paths, from inside the app: the views hosted in a window, their accessibility
/// elements found and activated as VoiceOver, Switch Control and Voice Control do
/// (accessibilityActivate, accessibilityElementDidBecomeFocused). XCUITest has no public way
/// to activate an element as VoiceOver does. Run by scripts/uitest.sh, not by test.sh.
@MainActor
final class AssistiveActivationTests: XCTestCase {
    private static let moved = "The matrix moved as you pressed. Nothing changed; press again."

    private var window: UIWindow?
    /// The core holds its observer weakly: kept here, or no change reaches the model.
    private var changes: CoreChanges?

    /// SwiftUI builds its accessibility elements only for a process an assistive client reads.
    /// Turned on here as XCUITest's own automation does (libAccessibility), so that a hosted
    /// view has its elements with VoiceOver off.
    private static let accessibilityOn: Void = {
        guard let lib = dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW) else { return }
        typealias Set = @convention(c) (Int32) -> Void
        for name in ["_AXSSetAutomationEnabled", "_AXSApplicationAccessibilitySetEnabled"] {
            if let f = dlsym(lib, name) { unsafeBitCast(f, to: Set.self)(1) }
        }
    }()

    override func setUp() async throws {
        Self.accessibilityOn
    }

    override func tearDown() async throws {
        window?.isHidden = true
        window = nil
    }

    private func model() -> (ScreenModel, FakeCore) {
        let (model, core, _) = models()
        return (model, core)
    }

    private func models() -> (ScreenModel, FakeCore, ListenModel) {
        let core = FakeCore()
        let changes = CoreChanges()
        self.changes = changes
        core.setObserver(changes)
        let listen = ListenModel(core: core, changes: changes)
        let suite = "a11y-\(UUID().uuidString)"
        let model = ScreenModel(core: core, listen: listen, changes: changes,
                                defaults: UserDefaults(suiteName: suite)!)
        if model.mode == .locked { model.toggleLock() }
        return (model, core, listen)
    }

    private func host(_ view: some View) async {
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow()
        window.frame = CGRect(x: 0, y: 0, width: 393, height: 852)
        window.rootViewController = UIHostingController(rootView: view)
        window.makeKeyAndVisible()
        self.window = window
        try? await Task.sleep(for: .seconds(1))
    }

    /// Every accessibility element under the window, SwiftUI's included.
    private func elements() -> [NSObject] {
        guard let root = window else { return [] }
        var out: [NSObject] = []
        var seen: Set<ObjectIdentifier> = []
        var stack: [NSObject] = [root]
        while let e = stack.popLast() {
            guard seen.insert(ObjectIdentifier(e)).inserted else { continue }
            out.append(e)
            if let children = e.accessibilityElements as? [NSObject] { stack += children }
            let count = e.accessibilityElementCount()
            if count != NSNotFound, count > 0 {
                stack += (0..<count).compactMap { e.accessibilityElement(at: $0) as? NSObject }
            }
            if let view = e as? UIView { stack += view.subviews }
        }
        return out
    }

    /// The labels of the elements found, for a failure's message.
    private func labels() -> [String] {
        Array(elements().compactMap(\.accessibilityLabel).prefix(60))
    }

    private func element(_ prefix: String) -> NSObject? {
        elements().first { ($0.accessibilityLabel ?? "").hasPrefix(prefix) }
    }

    /// A tree button activated as VoiceOver or Voice Control does goes through its accessibility
    /// action, with no finger: its trace opens, nothing is refused.
    func testATreeButtonActivatedWithNoFingerActs() async throws {
        let (model, _) = model()
        await host(TreeView(model: model))
        let line = try XCTUnwrap(element("Stagebox A · Stage 1-8"), "no tree line found among the accessibility elements: \(labels())")
        XCTAssertTrue(line.accessibilityActivate())
        try? await Task.sleep(for: .milliseconds(300))
        XCTAssertNotNil(model.trace)
        XCTAssertNotEqual(model.lastSaid, Self.moved)
    }

    /// A grid cell activated as VoiceOver or Voice Control does, with no finger: it reaches the
    /// model's activate, which (no focus noted) acts on the state now. The activate is taken at
    /// once (what the person is told, and Listen starting); the core is asked once the audio
    /// session is up, which the first time in a process can take longer than any fixed wait
    /// (this test waited 300 ms, and failed so in a full run): it waits for the pick to be
    /// carried out instead, and says how long that took.
    func testAGridCellActivatedWithNoFingerActs() async throws {
        let (model, core, listen) = models()
        await host(MatrixGrid(model: model).frame(width: 393, height: 700))
        // A crossing in view: one scrolled out of view is not an element until scrolled to.
        let cell = try XCTUnwrap(element("Console mix 1 → Listen Right"),
                                 "no grid cell found among the accessibility elements: \(labels())")
        let activated = ContinuousClock.now
        XCTAssertTrue(cell.accessibilityActivate())
        XCTAssertEqual(model.readOut?.on, true, "the activate did not reach the model")
        XCTAssertEqual(listen.current?.starting, true, "Listen was not asked at once")
        XCTAssertNotEqual(model.lastSaid, Self.moved)
        await listen.untilIdle()
        print("A11Y the core was asked \(ContinuousClock.now - activated) after the activate")
        XCTAssertNil(listen.lastProblem)
        XCTAssertTrue(core.calls.contains { $0.hasPrefix("setListen") }, "nothing was asked: \(core.calls)")
    }

    /// VoiceOver's focus on a grid cell is noted (@AccessibilityFocusState): read "off", made on
    /// elsewhere, activated: refused, as the state read out was off. SwiftUI sets the focus state
    /// from VoiceOver's own focus; with VoiceOver off (as here) a call to
    /// accessibilityElementDidBecomeFocused does not set it, and the test is skipped, saying so.
    /// The rule itself is ScreenModelTests' (focused, then activate); the owner checks it with
    /// VoiceOver on the phone.
    func testAGridCellActsOnTheStateItsFocusReadOut() async throws {
        let (model, core) = model()
        await host(MatrixGrid(model: model).frame(width: 393, height: 700))
        let prefix = "Console mix 1 → Listen Right"
        let cell = try XCTUnwrap(element(prefix), "no grid cell found among the accessibility elements: \(labels())")
        XCTAssertTrue(cell.accessibilityLabel?.contains(": off") == true)
        cell.accessibilityElementDidBecomeFocused()
        try? await Task.sleep(for: .milliseconds(300))
        guard model.readOut != nil else {
            throw XCTSkip("SwiftUI set no accessibility focus with VoiceOver off: check with VoiceOver")
        }
        XCTAssertEqual(model.readOut?.on, false)
        // Another controller puts it on (a screen of its own: the fake core's does not follow
        // its ears).
        let target = try XCTUnwrap(model.data.matrix()?.receives.flatMap(\.devices).flatMap(\.blocks)
            .flatMap(\.channels).first { $0.target == .listen(ear: .right) }?.key)
        let send = try XCTUnwrap(model.data.matrix()?.sends.flatMap(\.devices).flatMap(\.groups)
            .first { $0.name == "Console mix" }?.channels.first { $0.n == 1 }?.key)
        core.screenData = RoutedElsewhere(base: core.screenData, row: send, col: target)
        try? await Task.sleep(for: .seconds(1.5))
        XCTAssertNotNil(model.matrix?.route(row: send, col: target), "the other controller's route is not drawn")
        let now = try XCTUnwrap(element(prefix))
        XCTAssertTrue(now.accessibilityActivate())
        try? await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(model.lastSaid, Self.moved, "the activate acted on the state now, not the state read out")
    }
}

/// A screen with one route more than `base` draws (made by another controller): row `row` to
/// column `col`, playing.
private struct RoutedElsewhere: ScreenData {
    let base: ScreenData
    let row: String
    let col: String

    func matrix() -> Matrix? {
        guard let m = base.matrix() else { return nil }
        var routes = m.routes
        routes[row, default: [:]][col] = Status(kind: .playing, words: "Playing", reason: "", heardMs: nil)
        return Matrix(byLocation: m.byLocation, sends: m.sends, receives: m.receives, routes: routes)
    }
    func rows(folds: Set<String>) -> [DrawnRow] { base.rows(folds: folds) }
    func columns(folds: Set<String>) -> [DrawnColumn] { base.columns(folds: folds) }
    func summary(rows: [String], cols: [String]) -> Summary { base.summary(rows: rows, cols: cols) }
    func focus(_ device: String) -> ScreenData { RoutedElsewhere(base: base.focus(device), row: row, col: col) }
    func trace(_ from: TraceFrom) -> TraceView? { base.trace(from) }
    func tree(_ o: TreeOptions) -> Tree? { base.tree(o) }
    func tap(_ mode: Mode, _ target: Target) -> Tap { base.tap(mode, target) }
    func crossing(_ mode: Mode, row: String, col: String) -> Crossing? { base.crossing(mode, row: row, col: col) }
    func alerts() -> [AlertItem] { base.alerts() }
    func devicePage(_ id: String) -> DevicePage? { base.devicePage(id) }
    func suggest(except: String, typed: String) -> [Suggestion] { base.suggest(except: except, typed: typed) }
    func question(except: String, typed: String) -> Question? { base.question(except: except, typed: typed) }
    func owners() -> Owners { base.owners() }
    func devices() -> [Listed] { base.devices() }
    func noPage(_ id: String) -> NoPage? { base.noPage(id) }
}
