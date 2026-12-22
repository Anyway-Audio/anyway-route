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

    override func tearDown() async throws {
        window?.isHidden = true
        window = nil
    }

    private func model() -> (ScreenModel, FakeCore) {
        let core = FakeCore()
        let changes = CoreChanges()
        core.setObserver(changes)
        let listen = ListenModel(core: core, changes: changes)
        let suite = "a11y-\(UUID().uuidString)"
        let model = ScreenModel(core: core, listen: listen, changes: changes,
                                defaults: UserDefaults(suiteName: suite)!)
        if model.mode == .locked { model.toggleLock() }
        return (model, core)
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

    private func element(_ prefix: String) -> NSObject? {
        elements().first { ($0.accessibilityLabel ?? "").hasPrefix(prefix) }
    }

    /// A tree button activated as VoiceOver or Voice Control does goes through its accessibility
    /// action, with no finger: its trace opens, nothing is refused.
    func testATreeButtonActivatedWithNoFingerActs() async throws {
        let (model, _) = model()
        await host(TreeView(model: model))
        let line = try XCTUnwrap(element("Stage 1-8"), "no tree line found among the accessibility elements")
        XCTAssertTrue(line.accessibilityActivate())
        try? await Task.sleep(for: .milliseconds(300))
        XCTAssertNotNil(model.trace)
        XCTAssertNotEqual(model.lastSaid, Self.moved)
    }

    /// VoiceOver's focus on a grid cell is noted (@AccessibilityFocusState): read "off", made on
    /// elsewhere, activated: refused, as the state read out was off.
    func testAGridCellActsOnTheStateItsFocusReadOut() async throws {
        let (model, core) = model()
        await host(MatrixGrid(model: model).frame(width: 393, height: 700))
        let prefix = "Stage 1-8 8 → Listen Right"
        let cell = try XCTUnwrap(element(prefix), "no grid cell found among the accessibility elements")
        XCTAssertTrue(cell.accessibilityLabel?.contains(": off") == true)
        cell.accessibilityElementDidBecomeFocused()
        try? await Task.sleep(for: .milliseconds(300))
        // Another controller (here, the core directly) puts it on the right ear.
        let target = try XCTUnwrap(model.data.matrix()?.receives.flatMap(\.devices).flatMap(\.blocks)
            .flatMap(\.channels).first { $0.target == .listen(ear: .right) }?.key)
        let send = try XCTUnwrap(model.data.matrix()?.sends.flatMap(\.devices).flatMap(\.groups)
            .first { $0.name == "Stage 1-8" }?.channels.first { $0.n == 8 }?.key)
        guard case .listen(_, let source) = model.data.tap(.unlocked, .cell(row: send, col: target)) else {
            return XCTFail("not a listen crossing")
        }
        try core.setListen(CoreRules.listenWant(core.listenPatch(), .right, source, on: true))
        try? await Task.sleep(for: .seconds(1.5))
        let now = try XCTUnwrap(element(prefix))
        XCTAssertTrue(now.accessibilityActivate())
        try? await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(model.lastSaid, Self.moved, "the activate acted on the state now, not the state read out")
    }
}
