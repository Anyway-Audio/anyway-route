// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Observation

/// A field of the device page a person can type in.
enum PageField: Hashable {
    case name, location
    /// Output (`output` true) or input `index`.
    case port(output: Bool, index: UInt16)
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
        let page = model.whole.devicePage(id)
        kept = (generation, page)
        return page
    }
    @ObservationIgnored private var kept: (generation: Int, page: DevicePage?)?

    /// Unlocked, and the engine lets this person rename and place it: at once.
    var editable: Bool { unlocked && page?.canAdminister == true }

    /// The page says Edit (the engine may still hold the name and location back).
    var unlocked: Bool { model.fieldsOpen }

    /// Only the lock holds the fields back: a touch on one points to it.
    var waitsForLock: Bool { !unlocked && page?.canAdminister == true }

    /// Why there is no page, in the core's words; nil while there is one.
    var noPage: NoPage? { page == nil ? model.whole.noPage(id) : nil }

    private var live: Bool { editable && turn == model.lockTurns }

    private func draft(_ field: PageField) -> String? { live ? drafts[field] : nil }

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
        }
    }

    /// What the field shows: what is typed, else the device's value.
    func text(_ field: PageField) -> String { draft(field) ?? saved(field) }

    func type(_ field: PageField, _ text: String) {
        // A field sets its own text back as it gains the focus: no edit.
        guard editable, text != self.text(field) else { return }
        model.typedInField()
        if turn != model.lockTurns {
            drafts = [:]
            asked = nil
            turn = model.lockTurns
        }
        drafts[field] = text
        // Typed again: the question asked of the last text goes.
        if field == .location { asked = nil }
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
        save(field, typed)
    }

    /// The page is left: every field is saved as when the focus leaves it. A location whose
    /// near-duplicate question is open is not saved (the person has not answered): it is kept,
    /// and asked again when the page opens.
    func leave() {
        // Submitted first, as the focus leaving does: what is typed may only now be asked about.
        for field in Array(drafts.keys) { submit(field) }
        if asked != nil, let typed = draft(.location) { model.unsavedLocation[id] = typed }
    }

    /// The locations offered for what is being typed; none while the question is open.
    var suggestions: [Suggestion] {
        guard let typed = draft(.location), asked == nil else { return [] }
        return model.whole.suggest(except: id, typed: typed)
    }

    var question: Question? { live ? asked : nil }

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
        let change: @Sendable (RouteCore) throws(CoreError) -> Void = switch field {
        case .name:
            { core throws(CoreError) in try core.setName(device: id, name: text) }
        case .location:
            { core throws(CoreError) in try core.setLocation(device: id, text: text) }
        case .port(let output, let index):
            { core throws(CoreError) in
                try core.setPortName(device: id, output: output, index: index, name: text)
            }
        }
        saves += 1
        let number = saves
        let typed = drafts[field]
        sending[field] = (typed, number)
        model.save("\(id) \(field)", change) { [weak self] saved in
            guard let self, sending[field]?.number == number else { return }
            sending[field] = nil
            if saved, drafts[field] == typed { drafts[field] = nil }
        }
    }
}
