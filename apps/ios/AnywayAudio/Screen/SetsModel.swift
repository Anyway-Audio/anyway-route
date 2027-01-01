// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Observation
import UIKit

/// The list of saved sets, as the core says it (`sets "list"`).
struct SetsList: Equatable, Sendable {
    struct Row: Equatable, Sendable, Identifiable {
        let id: String
        let name: String
        let info: String
        /// "as now", "5 differ", "Loading …".
        let state: String
        let now: Bool
    }
    var rows: [Row] = []
    /// The devices that keep them.
    var kept: [String] = []
    /// The name of the set that Undo puts back.
    var undo: String?

    init() {}

    init(_ json: [String: Any]) {
        rows = (json["rows"] as? [[Any]] ?? []).compactMap { r in
            guard r.count == 5, let id = r[0] as? String, let name = r[1] as? String,
                  let info = r[2] as? String, let state = r[3] as? String, let now = r[4] as? Bool else { return nil }
            return Row(id: id, name: name, info: info, state: state, now: now)
        }
        kept = json["kept"] as? [String] ?? []
        undo = json["undo"] as? String
    }
}

struct SetScope: Equatable, Sendable, Identifiable {
    let value: String
    let words: String
    var id: String { value }

    static func list(_ any: Any?) -> [SetScope] {
        (any as? [[String]] ?? []).compactMap { $0.count == 2 ? SetScope(value: $0[0], words: $0[1]) : nil }
    }
}

/// One set opened (`sets "one"`).
struct SetOne: Equatable, Sendable {
    struct Differs: Equatable, Sendable {
        let output: String
        let to: String
        let now: String
        let note: String
    }
    let name: String
    let sub: String
    let at: Date
    let by: String
    let protected: Bool
    let scopes: [SetScope]
    let differs: [Differs]
    let left: [String]

    init?(_ json: [String: Any]) {
        guard let name = json["name"] as? String else { return nil }
        self.name = name
        sub = json["sub"] as? String ?? ""
        at = Date(timeIntervalSince1970: (json["at"] as? Double ?? 0) / 1000)
        by = json["by"] as? String ?? ""
        protected = json["protected"] as? Bool ?? false
        scopes = SetScope.list(json["scopes"])
        differs = (json["differs"] as? [[String]] ?? []).compactMap {
            $0.count == 4 ? Differs(output: $0[0], to: $0[1], now: $0[2], note: $0[3]) : nil
        }
        left = json["left"] as? [String] ?? []
    }
}

/// What a save would hold (`sets "making"`).
struct SetMaking: Equatable, Sendable {
    let name: String
    let scopes: [SetScope]
    let on: Int
    let off: Int
    let left: [String]

    init?(_ json: [String: Any]) {
        guard let name = json["name"] as? String else { return nil }
        self.name = name
        scopes = SetScope.list(json["scopes"])
        on = json["on"] as? Int ?? 0
        off = json["off"] as? Int ?? 0
        left = json["left"] as? [String] ?? []
    }
}

/// The Sets sheet: the list, one set, or a save. The core has the sets and every word about them.
@MainActor
@Observable
final class SetsModel {
    enum Page: Equatable { case list, one(String), save, ready }

    /// A question to say yes to once more, with its words.
    enum Ask: Equatable {
        case replace(String), over(String), delete(String)
        var words: String {
            switch self { case .replace(let w), .over(let w), .delete(let w): w }
        }
        var button: String {
            switch self { case .replace, .over: "Replace"; case .delete: "Delete" }
        }
    }

    private(set) var page: Page = .list
    private(set) var list = SetsList()
    private(set) var one: SetOne?
    private(set) var making: SetMaking?
    private(set) var ask: Ask?
    private(set) var error = ""
    private(set) var reading = false
    /// "Ready check" as last asked; nil until the engines have answered.
    private(set) var ready: ReadyCheck?
    private(set) var showSet: String
    @ObservationIgnored private var readying: Task<Void, Never>?
    /// Which part of the set is recalled, or saved.
    var scope = "" { didSet { if scope != oldValue { ask = nil; error = ""; reload() } } }
    /// The name typed for a save; nil: the one offered.
    private var typed: String?
    private var first = ""

    var name: String {
        get { typed ?? making?.name ?? first }
        set { typed = newValue }
    }

    @ObservationIgnored private let core: RouteCore
    @ObservationIgnored private let mode: () -> Mode
    @ObservationIgnored private let planned: () -> Bool
    /// The status line's words.
    @ObservationIgnored private let say: (String) -> Void
    @ObservationIgnored private var tasks: [Task<Void, Never>] = []
    @ObservationIgnored private var again = false

    init(core: RouteCore, showSet: String = "", mode: @escaping () -> Mode, planned: @escaping () -> Bool, say: @escaping (String) -> Void) {
        (self.core, self.mode, self.planned, self.say) = (core, mode, planned, say)
        self.showSet = showSet
    }

    /// Why nothing can be changed; "" when it can.
    var off: String { mode() == .locked ? "Locked: unlock to edit" : "" }

    /// Why the open set cannot be recalled; "" when it can.
    var recallWhy: String {
        if !off.isEmpty { return off }
        if mode() == .direct { return "Recall is planned in Edit, not in Direct" }
        return one?.differs.isEmpty == false ? "" : "Nothing differs"
    }

    /// Reads what is new of the engines' sets, then shows it: as the sheet opens and at each change.
    func read() {
        reload()
        guard !reading else { again = true; return }
        reading = true
        let core = core
        tasks.append(Task {
            repeat {
                again = false
                await Task.detached { core.readSets() }.value
                reload()
            } while again
            reading = false
            reload()
        })
    }

    /// For tests: until everything asked of the core is done.
    func untilIdle() async {
        while !tasks.isEmpty { await tasks.removeFirst().value }
    }

    /// "Ready check", asked of every engine again every 4 s while it is shown, as the page does.
    func startReady() {
        (page, ask, error, ready) = (.ready, nil, "", nil)
        readying?.cancel()
        let (core, set) = (core, showSet)
        readying = Task { [weak self] in
            while !Task.isCancelled {
                let said = await Task.detached { core.readyCheck(set: set) }.value
                guard !Task.isCancelled, self?.page == .ready else { return }
                self?.ready = ReadyCheck(said)
                try? await Task.sleep(for: .seconds(4))
            }
        }
    }

    func stopReady() { readying?.cancel() }

    func showList() {
        stopReady()
        (page, ask, error) = (.list, nil, "")
        reload()
    }

    func open(_ row: SetsList.Row) {
        (page, ask, error, one) = (.one(row.id), nil, "", nil)
        showSet = row.id
        scope = ""
        reload()
    }

    func startSave() {
        (page, ask, error, typed) = (.save, nil, "", nil)
        first = Date().formatted(.dateTime.day().month(.abbreviated).hour(.twoDigits(amPM: .omitted)).minute(.twoDigits))
        scope = planned() ? "planned" : ""
        reload()
    }

    func save() { change("save", ["name": name, "scope": scope, "over": false], to: .list) }

    func askOver() {
        guard let one else { return }
        ask = .over("Replace \(one.name) with what plays now\(planned() ? " and what is planned" : "")?")
    }

    func askDelete() {
        guard let one else { return }
        ask = .delete("Delete \(one.name)?")
    }

    func cancelAsk() { ask = nil }

    /// Yes to the question.
    func confirm() {
        switch (ask, page) {
        case (.replace, _): change("save", ["name": name, "scope": scope, "over": true], to: .list)
        case (.over, .one(let id)): change("over", ["id": id], to: page)
        case (.delete, .one(let id)): change("delete", ["id": id], to: .list)
        default: ask = nil
        }
    }

    func rename(_ name: String) {
        guard case .one(let id) = page, name != one?.name else { return }
        change("rename", ["id": id, "name": name], to: page)
    }

    /// The set saved over or deleted last is put back.
    func undoChange() { change("undo", [:], to: .list) }

    /// What a recall of the open set plans; nil and the error shown when nothing is planned.
    func planRecall() -> (name: String, planned: Int, notAvailable: Int)? {
        guard case .one(let id) = page, let one else { return nil }
        let r = Self.object(core.sets("recall", Self.text(["id": id, "scope": scope])))
        let n = r["planned"] as? Int ?? 0
        guard r["error"] == nil, n > 0 else {
            error = r["error"] as? String ?? "Nothing planned"
            return nil
        }
        return (one.name, n, (r["left"] as? [String])?.count ?? 0)
    }

    private func change(_ what: String, _ arg: [String: any Sendable], to: Page) {
        var arg = arg
        arg["by"] = UIDevice.current.name
        let (core, text) = (core, Self.text(arg))
        error = ""
        tasks.append(Task {
            let r = Self.object(await Task.detached { core.changeSets(what, text) }.value)
            if let question = r["ask"] as? String {
                ask = .replace(question)
            } else if let why = r["error"] as? String {
                (ask, error) = (nil, why)
            } else {
                ask = nil
                if let said = r["said"] as? String { say(said) }
                page = if case .one = to, let id = r["id"] as? String { .one(id) } else { to }
                read()
            }
        })
    }

    /// The page as the core has it now.
    private func reload() {
        list = SetsList(Self.object(core.sets("list", "{}")))
        switch page {
        case .list, .ready: break
        case .one(let id):
            let r = Self.object(core.sets("one", Self.text(["id": id, "scope": scope])))
            one = SetOne(r)
            if one == nil { (page, error) = (.list, r["error"] as? String ?? "") }
        case .save:
            making = SetMaking(Self.object(core.sets("making", Self.text(["name": first, "scope": scope]))))
        }
    }

    nonisolated static func text(_ object: [String: any Sendable]) -> String {
        let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])
        return data.map { String(decoding: $0, as: UTF8.self) } ?? "{}"
    }

    nonisolated static func object(_ text: String) -> [String: Any] {
        (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any] ?? [:]
    }
}
