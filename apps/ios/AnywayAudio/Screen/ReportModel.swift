// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2027 Chase Fiore

import Foundation

/// "Report": which engines are ticked, the report made of them, and its two files.
@MainActor @Observable
final class ReportModel {
    private(set) var engines: [ReportChoice] = []
    private(set) var doc: ReportDoc?
    private(set) var reportFile: URL?
    private(set) var listFile: URL?
    /// "N of M engines answered" while a report is made; nil when none is.
    private(set) var busy: String?

    private let core: RouteCore
    private let folder: URL
    private var unticked: Set<String> = []

    init(core: RouteCore, folder: URL = FileManager.default.temporaryDirectory.appendingPathComponent("report")) {
        self.core = core
        self.folder = folder
    }

    var chosen: [String] { engines.map(\.id).filter { !unticked.contains($0) } }

    func open() { engines = core.reportEngines() }

    func tick(_ id: String, _ on: Bool) {
        if on { unticked.remove(id) } else { unticked.insert(id) }
    }

    /// "None" when any is ticked, else "All".
    func tickAll() { unticked = chosen.isEmpty ? [] : Set(engines.map(\.id)) }

    func make() async {
        let (core, ids) = (core, chosen)
        guard busy == nil, !ids.isEmpty else { return }
        busy = ""
        let watch = Task { [weak self] in
            while !Task.isCancelled {
                self?.said(core.reportProgress())
                try? await Task.sleep(for: .milliseconds(200))
            }
        }
        let made = await Task.detached { core.report(ids: ids) }.value
        watch.cancel()
        keep(made)
        busy = nil
    }

    /// "New report": the one made, and its files, go.
    func again() {
        (doc, reportFile, listFile) = (nil, nil, nil)
        try? FileManager.default.removeItem(at: folder)
        open()
    }

    private func said(_ words: String) {
        if busy != nil, !words.isEmpty { busy = words }
    }

    private func keep(_ made: ReportDoc) {
        try? FileManager.default.removeItem(at: folder)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        reportFile = written(made.text, made.name)
        listFile = written(made.list, made.listName)
        doc = made
    }

    private func written(_ text: String, _ name: String) -> URL? {
        let url = folder.appendingPathComponent(name)
        do { try Data(text.utf8).write(to: url, options: .atomic) } catch { return nil }
        return url
    }
}
