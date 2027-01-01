// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Observation

/// A field of the device page a person can type in.
enum PageField: Hashable {
    case name, location
    /// Output (`output` true) or input `index`.
    case port(output: Bool, index: UInt16)
    /// Receive `id`'s delay and send `id`'s address: a route's, so open to who may operate.
    case delay(UInt32), address(UInt32)
}

/// A question the page asks before it acts.
struct PageAsk: Equatable {
    enum Act: Equatable { case address(UInt32, String), tone }
    let title: String
    let message: String
    let button: String
    let act: Act
}

/// What the device page holds of its own: what is typed and not yet saved, and the question
/// open on a location. The page, the suggestions and the question are the core's; a save is the
/// screen model's.
@Observable @MainActor
final class DevicePageState {
    let model: ScreenModel
    let id: String
    private var drafts: [PageField: String] = [:]
    private var asked: Question?
    /// The save under way of each field: what was typed when it was asked for, and its number.
    private var sending: [PageField: (typed: String?, number: Int)] = [:]
    private var saves = 0
    /// The model's count of lock turns when the drafts were typed: a turn since drops them.
    private var turn = 0
    /// The question up: an address to be changed, or a tone to be played.
    private(set) var ask: PageAsk?
    /// The engine can be asked to show which computer it is.
    private(set) var canIdentify = false

    init(model: ScreenModel, id: String) {
        // No side effects here: SwiftUI makes this state at every draw of the screen around the
        // page, copies it throws away included (a change made here once drew the screen again,
        // for ever). What the page takes up is taken up when it appears.
        self.model = model
        self.id = id
    }

    /// The page appears: a location typed and left with the near-duplicate question open is
    /// typed again, and asked again (nothing was saved). Removed only when it is there.
    func appear() {
        Task { canIdentify = await model.identifyBy(id) != nil }
        guard let typed = model.unsavedLocation[id] else { return }
        model.unsavedLocation[id] = nil
        turn = model.lockTurns
        type(.location, typed)
        submit(.location)
    }

    /// The page as the core drew it at the model's last refresh: decoded once a refresh, however
    /// often the view reads it.
    var page: DevicePage? {
        let generation = model.generation
        if let kept, kept.generation == generation { return kept.page }
        let page = model.shownPage(id)
        kept = (generation, page)
        return page
    }
    @ObservationIgnored private var kept: (generation: Int, page: DevicePage?)?

    /// Unlocked, and the engine lets this person rename and place it: at once.
    var editable: Bool { unlocked && page?.canAdminister == true }

    /// The page says Edit (the engine may still hold the name and location back).
    var unlocked: Bool { model.fieldsOpen }

    /// Unlocked, and the engine lets this person change its routes.
    var operable: Bool { unlocked && page?.canOperate == true }

    func canType(_ field: PageField) -> Bool {
        switch field {
        case .delay, .address: operable
        case .name, .location, .port: editable
        }
    }

    /// Only the lock holds the fields back: a touch on one points to it.
    var waitsForLock: Bool { !unlocked && page?.canAdminister == true }

    func waitsForLock(_ field: PageField) -> Bool {
        switch field {
        case .delay, .address: !unlocked && page?.canOperate == true
        case .name, .location, .port: waitsForLock
        }
    }

    /// Why there is no page, in the core's words; nil while there is one.
    var noPage: NoPage? { page == nil ? model.whole.noPage(id) : nil }

    private func live(_ field: PageField) -> Bool { canType(field) && turn == model.lockTurns }

    private func draft(_ field: PageField) -> String? { live(field) ? drafts[field] : nil }

    /// The device's value of `field`.
    private func saved(_ field: PageField) -> String {
        guard let page else { return "" }
        return switch field {
        case .name: page.name
        case .location: page.location
        case .port(let output, let index):
            // As it is read under its group's name: nothing for "Out 1", whose number says it.
            (output ? page.outputGroups : page.inputGroups).lazy.flatMap(\.shown)
                .first { $0.index == index }?.name ?? ""
        case .delay(let id): page.receives.first { $0.id == id }?.delaySet ?? ""
        case .address(let id): page.sends.first { $0.id == id }?.destination ?? ""
        }
    }

    /// What the field shows: what is typed, else the device's value.
    func text(_ field: PageField) -> String { draft(field) ?? saved(field) }

    func type(_ field: PageField, _ text: String) {
        // A field sets its own text back as it gains the focus: no edit.
        guard canType(field), text != self.text(field) else { return }
        model.typedInField()
        if turn != model.lockTurns {
            drafts = [:]
            asked = nil
            turn = model.lockTurns
        }
        drafts[field] = text
        // Typed again: the question asked of the last text goes.
        if field == .location { asked = nil }
        if case .address = field { ask = nil }
    }

    /// Saves what is typed in `field`, if it differs from the device's value. A location very
    /// nearly one in use is asked about first, and nothing is saved until that is answered.
    func submit(_ field: PageField) {
        guard let typed = draft(field) else { return }
        if field == .location, asked != nil { return }
        if let under = sending[field] {
            // Already on its way.
            if under.typed == typed { return }
        } else if typed == saved(field) {
            drafts[field] = nil
            return
        }
        if field == .location, let question = model.whole.question(except: id, typed: typed) {
            asked = question
            return
        }
        switch field {
        case .delay(let receive): saveDelay(receive, typed)
        case .address(let send): askAddress(send, typed)
        case .name, .location, .port: save(field, typed)
        }
    }

    private func saveDelay(_ receive: UInt32, _ typed: String) {
        let name = page?.receives.first { $0.id == receive }?.name ?? ""
        let typed = typed.trimmingCharacters(in: .whitespaces)
        let ms = typed.isEmpty ? 0 : Double(typed) ?? -1
        guard typed.isEmpty || (1...250).contains(ms) else {
            drafts[.delay(receive)] = nil
            model.refuse("\(name) delay · not done: 1 to 250 ms, or empty for automatic")
            return
        }
        let us = UInt32((ms * 1000).rounded())
        let id = id
        send(.delay(receive), done: "\(name) delay \(typed.isEmpty ? "automatic" : "\(typed) ms")") { core throws(CoreError) in
            try core.setDelay(device: id, receive: receive, us: us)
        }
    }

    /// "a.b.c.d:port" as typed, or nil.
    private static func address(_ typed: String) -> String? {
        let typed = typed.trimmingCharacters(in: .whitespaces)
        let halves = typed.split(separator: ":", omittingEmptySubsequences: false)
        guard halves.count == 2, let port = UInt16(halves[1]), port > 0 else { return nil }
        let bytes = halves[0].split(separator: ".", omittingEmptySubsequences: false).map { UInt8($0) }
        guard bytes.count == 4, bytes.allSatisfy({ $0 != nil }) else { return nil }
        return bytes.map { String($0!) }.joined(separator: ".") + ":\(port)"
    }

    private func askAddress(_ sendId: UInt32, _ typed: String) {
        let name = page?.sends.first { $0.id == sendId }?.name ?? ""
        guard let address = Self.address(typed) else {
            drafts[.address(sendId)] = nil
            model.refuse("\(name) address · not done: a.b.c.d:port")
            return
        }
        ask = PageAsk(title: "Address",
                      message: "Send \(name) to \(address)? What receives it goes silent until it follows the new address.",
                      button: "Change", act: .address(sendId, address))
    }

    /// "Identify": at once where the computer has a screen, asked about where it plays a tone.
    func identify() async {
        guard operable, let by = await model.identifyBy(id) else { return }
        switch by {
        case "Tone":
            ask = PageAsk(title: "Identify", message: "A quiet tone for 10 s, on the outputs with no route?",
                          button: "Play the tone", act: .tone)
        case "Nothing to show":
            model.refuse("Identify · not done: that computer has no screen or free output")
        default: identifyNow()
        }
    }

    private func identifyNow() {
        let id = id
        model.save("\(id) identify", { core throws(CoreError) in try core.identify(device: id) }) { [model] done in
            if done { model.say("Identify, 10 s") }
        }
    }

    /// Yes to the question, `presented` as the alert had it: closing, it may clear `ask` first.
    func confirm(_ presented: PageAsk? = nil) {
        guard let ask = presented ?? ask else { return }
        self.ask = nil
        guard operable else { return }
        switch ask.act {
        case .tone: identifyNow()
        case .address(let sendId, let address):
            let name = page?.sends.first { $0.id == sendId }?.name ?? ""
            let id = id
            send(.address(sendId), done: "\(name) address \(address)") { core throws(CoreError) in
                try core.setSendAddress(device: id, send: sendId, address: address)
            }
        }
    }

    func cancelAsk() {
        if case .address(let sendId, _) = ask?.act { drafts[.address(sendId)] = nil }
        ask = nil
    }

    /// The page is left: every field is saved as when the focus leaves it. A location whose
    /// near-duplicate question is open is not saved (the person has not answered): it is kept,
    /// and asked again when the page opens.
    func leave() {
        // Submitted first, as the focus leaving does: what is typed may only now be asked about.
        // An address is changed only at a yes, and there is nobody to ask any more.
        for field in Array(drafts.keys) {
            if case .address = field { continue }
            submit(field)
        }
        if asked != nil, let typed = draft(.location) { model.unsavedLocation[id] = typed }
    }

    /// The locations offered for what is being typed; none while the question is open.
    var suggestions: [Suggestion] {
        guard let typed = draft(.location), asked == nil else { return [] }
        return model.whole.suggest(except: id, typed: typed)
    }

    var question: Question? { live(.location) ? asked : nil }

    /// A suggestion tapped.
    func take(_ suggestion: Suggestion) {
        type(.location, suggestion.text)
        submit(.location)
    }

    /// The question's "Use …": the location in use.
    func take() {
        guard let question else { return }
        answer(question.text)
    }

    /// The question's "Keep …": what was typed.
    func keep() {
        guard question != nil, let typed = draft(.location) else { return }
        answer(typed)
    }

    private func answer(_ location: String) {
        asked = nil
        save(.location, location)
    }

    /// Saves `text`. What is typed stays in the field until it is saved: refused, leaving the
    /// field again tries again.
    private func save(_ field: PageField, _ text: String) {
        let id = id
        let change: @Sendable (RouteCore) throws(CoreError) -> Void
        switch field {
        case .name:
            change = { core throws(CoreError) in try core.setName(device: id, name: text) }
        case .location:
            change = { core throws(CoreError) in try core.setLocation(device: id, text: text) }
        case .port(let output, let index):
            change = { core throws(CoreError) in
                try core.setPortName(device: id, output: output, index: index, name: text)
            }
        case .delay, .address: return
        }
        send(field, change)
    }

    private func send(_ field: PageField, done: String? = nil,
                      _ change: @escaping @Sendable (RouteCore) throws(CoreError) -> Void) {
        saves += 1
        let number = saves
        let typed = drafts[field]
        sending[field] = (typed, number)
        model.save("\(id) \(field)", change) { [weak self] saved in
            guard let self, sending[field]?.number == number else { return }
            sending[field] = nil
            if saved, drafts[field] == typed { drafts[field] = nil }
            if saved, let done { model.say(done) }
        }
    }
}
