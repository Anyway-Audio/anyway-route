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
                        Text(Self.detail(s))
                            .font(.caption).foregroundStyle(Style.quiet).lineLimit(1)
                    }
                    Spacer()
                    Menu {
                        ForEach(1...max(1, Int(s.channels)), id: \.self) { ch in
                            Button("Listen to ch \(ch)") { model.listen(s, channel: UInt16(ch)) }
                        }
                    } label: {
                        Image(systemName: !Self.plays(model.current?.patch, s.id) ? "play.fill"
                              : model.current?.starting == true ? "hourglass" : "speaker.wave.2.fill")
                            .accessibilityLabel("Listen to \(s.displayName)")
                    } primaryAction: {
                        model.listen(s, channel: 1)
                    }
                    .disabled(s.stale || s.off)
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

    /// Either ear plays the stream.
    static func plays(_ patch: ListenPatch?, _ stream: String) -> Bool {
        guard let patch else { return false }
        return patch.left?.stream == stream || patch.right?.stream == stream
    }

    /// The line under a stream's name: where it comes from and what it is, the parts not
    /// known left out; "off" or "not sent now" when it cannot be listened to.
    static func detail(_ s: StreamRow) -> String {
        let parts = [s.origin, s.format].filter { !$0.isEmpty } + ["\(s.channels) ch"]
        let state = s.off ? ["off"] : s.stale ? ["not sent now"] : []
        return (state + parts).joined(separator: " · ")
    }
}
