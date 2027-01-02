// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2027 Chase Fiore

import Foundation
import Testing
@testable import AnywayAudio

/// "Report" in Alerts: the engines picked, the report made, and the two files it is handed over as.
@MainActor
struct ReportTests {
    private func made() -> (FakeCore, ReportModel) {
        let core = FakeCore()
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("report-\(UUID().uuidString)")
        let model = ReportModel(core: core, folder: folder)
        model.open()
        return (core, model)
    }

    @Test func everyEngineIsTickedAndOnlyTheTickedAreAsked() async {
        let (core, model) = made()
        #expect(model.engines.map(\.name) == ["Front of house", "Stage box", "Spare"])
        #expect(model.chosen == ["a", "b", "c"])
        model.tick("b", false)
        await model.make()
        #expect(core.calls.contains("report a c"))
    }

    @Test func noneAndAllAndNoEngineChosenMakesNothing() async {
        let (core, model) = made()
        model.tickAll()
        #expect(model.chosen.isEmpty)
        await model.make()
        #expect(!core.calls.contains { $0.hasPrefix("report ") })
        model.tickAll()
        #expect(model.chosen == ["a", "b", "c"])
    }

    @Test func theReportAndTheCodeListAreTwoFilesByTheirNames() async throws {
        let (_, model) = made()
        await model.make()
        let doc = try #require(model.doc)
        let report = try #require(model.reportFile)
        let list = try #require(model.listFile)
        #expect(report.lastPathComponent == "anyway-route-report-20270101212000.txt")
        #expect(list.lastPathComponent == "anyway-route-report-20270101212000-names-KEEP-PRIVATE.txt")
        #expect(try String(contentsOf: report, encoding: .utf8) == doc.text)
        #expect(try String(contentsOf: list, encoding: .utf8) == doc.list)
        #expect(!doc.text.contains("Front of house"))
    }

    @Test func aNewReportRemovesTheFilesAndOpeningAgainKeepsAMadeOne() async throws {
        let (_, model) = made()
        await model.make()
        let report = try #require(model.reportFile)
        model.open()
        #expect(model.doc != nil)
        model.again()
        #expect(model.doc == nil && model.reportFile == nil)
        #expect(!FileManager.default.fileExists(atPath: report.path))
    }
}
