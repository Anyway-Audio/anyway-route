// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// What the app is under, where its source is, and the notices of the software its core is
/// built with (ThirdPartyNotices.txt, written by scripts/third-party-notices.py for the
/// app's core, anyway-route-mobile). Plain words, no advice.
enum Licence {
    static let title = "Licence"
    static let statement = "Anyway Audio is free software under the GNU Affero General Public License, version 3 or later (AGPL-3.0-or-later)."
    static let sourceLine = "Its source code is at"
    static let source = URL(string: "https://github.com/Anyway-Audio/anyway-route")!
    static let noticesHeading = "Third-party notices"
    static let noticesLine = "The app's core is built with the software below, each under its own licence."

    /// The notices bundled with the app, in paragraphs (a long text is drawn a piece at a time);
    /// nil when the file is missing.
    static func notices(in bundle: Bundle = .main) -> [String]? {
        guard let url = bundle.url(forResource: "ThirdPartyNotices", withExtension: "txt"),
              let text = try? String(contentsOf: url, encoding: .utf8)
        else { return nil }
        return text.components(separatedBy: "\n\n").filter { !$0.isEmpty }
    }
}

/// The licence screen, from the Devices menu: scrolls, closes.
struct LicenceView: View {
    @Environment(\.dismiss) private var dismiss
    private let notices = Licence.notices() ?? []

    var body: some View {
        // The title and Close stay put; what is under them scrolls.
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(Licence.title).smallCaps(weight: .bold).accessibilityAddTraits(.isHeader)
                Spacer()
                Button { dismiss() } label: {
                    Text("Close").smallCaps().frame(minWidth: Style.target, minHeight: Style.target)
                        .contentShape(Rectangle())
                }
                .accessibilityIdentifier("licence-close")
            }
            .padding(.horizontal, Style.margin)
            .padding(.top, Style.unit)
            Rectangle().fill(Style.ruleColor).frame(height: Style.rule).padding(.horizontal, Style.margin)
            scroll
        }
        .buttonStyle(.plain)
    }

    private var scroll: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                Text(Licence.statement).pageText().padding(.top, Style.unit)
                    .accessibilityIdentifier("licence-statement")
                Text(Licence.sourceLine).pageText().padding(.top, Style.unit)
                Link(Licence.source.absoluteString, destination: Licence.source).pageText()
                    .frame(minHeight: Style.target, alignment: .leading)
                Text(Licence.noticesHeading).smallCaps(weight: .bold).accessibilityAddTraits(.isHeader)
                    .padding(.top, Style.unit * 2)
                Rectangle().fill(Style.lineColor).frame(height: Style.line)
                Text(Licence.noticesLine).pageText().padding(.vertical, Style.unit)
                ForEach(Array(notices.enumerated()), id: \.offset) { _, paragraph in
                    Text(verbatim: paragraph)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(Style.mute)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.bottom, Style.unit)
                }
            }
            .padding(.horizontal, Style.margin)
        }
        .accessibilityIdentifier("licence")
    }
}
