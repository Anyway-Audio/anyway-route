// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// The tree's lines: the core's words and numbers laid out in runs, each drawn in one of the
/// page's ways.
enum TreeText {
    enum Tone { case bold, plain, mute, alarm }

    struct Line {
        var runs: [(words: String, tone: Tone)]

        var text: String { runs.map(\.words).joined() }
        var problem: Bool { runs.contains { $0.tone == .alarm } }

        /// As one wrapping text; `alarm`: its names are red too.
        func drawn(alarm: Bool = false) -> Text {
            runs.reduce(Text(verbatim: "")) { line, run in
                let words = Text(verbatim: run.words)
                let next = switch run.tone {
                case .bold: words.fontWeight(.bold).foregroundStyle(alarm ? Style.attention : Color.primary)
                case .plain: words.foregroundStyle(alarm ? Style.attention : Color.primary)
                case .mute: words.foregroundStyle(Style.mute)
                case .alarm: words.fontWeight(.bold).foregroundStyle(Style.attention)
                }
                return Text("\(line)\(next)")
            }
        }
    }

    private static func prefix(_ levels: [String]) -> [(words: String, tone: Tone)] {
        let place = levels.filter { !$0.isEmpty }.joined(separator: " / ")
        return place.isEmpty ? [] : [("\(place) / ", .mute)]
    }

    static func name(_ r: Root) -> Line {
        Line(runs: prefix([r.place]) + [(r.deviceName, .bold), (" · \(r.name) · \(r.count) ch", .mute)])
    }

    static func name(_ b: Branch) -> Line {
        Line(runs: prefix([b.place]) + [(b.deviceName, .plain), (" · ch \(b.channels)", .mute)])
    }

    /// A send that feeds the device "from here": named as a receive is, with what it takes.
    static func above(_ a: HereAbove) -> Line {
        let r = a.root
        let channels = r.branches.first.map { " · ch \($0.channels)" } ?? ""
        return Line(runs: prefix([a.location, r.place]) + [(r.deviceName, .plain), (" · \(r.name)\(channels)", .mute)])
    }

    static func here(_ h: Here) -> Line {
        Line(runs: prefix([h.located]) + [(h.deviceName, .bold)])
    }

    static func hereLine(_ word: String, _ line: HereLine) -> Line {
        Line(runs: [(word, .bold), (" · \(line.words)", .mute)])
    }

    /// The state as the page words it: "after a problem" for a step the core marks so, else the
    /// core's words, red when it is the problem; then a receive's counts, "—" when not known,
    /// and its clock.
    static func state(_ step: Step) -> Line {
        let words = step.mark == .afterProblem ? "after a problem" : step.words
        var rest = ""
        if step.kind == .receive {
            rest = " · \(count(step.lost)) lost · \(count(step.late)) late"
            if !step.clock.isEmpty { rest += " · clock \(step.clock)" }
        }
        return Line(runs: [(words, step.mark == .problem ? .alarm : .mute), (rest, .mute)])
    }

    private static func count(_ n: UInt64?) -> String {
        n.map { String($0) } ?? "—"
    }

    /// The outputs of one kind, and what the core says of them; red when one of them is bad.
    static func run(_ run: LeafRun) -> Line {
        let words = run.words.isEmpty ? "" : " · \(run.words)"
        return Line(runs: [(run.labels.joined(separator: " · ") + words, run.mark == .problem ? .alarm : .mute)])
    }

    /// A send with a problem and no receive listed under it to show it.
    static func hidesProblem(_ root: Root) -> Bool {
        root.branches.isEmpty && root.problem
    }

    /// What VoiceOver reads of a send's row.
    static func spoken(_ root: Root) -> [String] {
        let name = name(root).text
        if hidesProblem(root) { return [name, root.step.words] }
        return root.branches.isEmpty ? [name] : [name, state(root.step).text]
    }
}
