// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// Every stream the phone knows of, each with a play button. A long press picks the channel.
struct StreamsView: View {
    let model: ListenModel

    var body: some View {
        NavigationStack {
            List(model.streams) { s in
                HStack(alignment: .firstTextBaseline) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(s.displayName).lineLimit(1).truncationMode(.middle)
                        Text(s.stale ? "last seen before · \(s.channels) ch" : "\(s.origin) · \(s.format) · \(s.channels) ch")
                            .font(.caption).foregroundStyle(Style.quiet).lineLimit(1)
                    }
                    Spacer()
                    Menu {
                        ForEach(1...max(1, Int(s.channels)), id: \.self) { ch in
                            Button("Listen to ch \(ch)") { model.listen(s, channel: UInt16(ch)) }
                        }
                    } label: {
                        Image(systemName: model.current?.stream.id == s.id ? "speaker.wave.2.fill" : "play.fill")
                            .accessibilityLabel("Listen to \(s.displayName)")
                    } primaryAction: {
                        model.listen(s, channel: 1)
                    }
                    .disabled(s.stale)
                }
            }
            .listStyle(.plain)
            .navigationTitle("Streams")
            .overlay {
                if model.streams.isEmpty {
                    Text("No streams yet").foregroundStyle(Style.quiet)
                }
            }
        }
    }
}
