// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// One device: what each of its outputs plays, what each send channel carries, its alerts.
struct DeviceDetailView: View {
    let model: DevicesModel
    let id: String

    var body: some View {
        if let d = model.detail(id) {
            let editable = model.canEdit(id)
            List {
                Section {
                    LabeledContent("Clock", value: "\(d.row.clockRole) · \(d.row.clockState)")
                    if !d.row.reachable {
                        Text("Not reachable: showing what it last said").foregroundStyle(Style.attention)
                    }
                    if model.applying > 0 {
                        Text("applying… (asking the engine)").foregroundStyle(Style.quiet)
                    }
                    if let problem = model.lastProblem {
                        Text(problem).foregroundStyle(Style.attention)
                    }
                }
                if !d.outputs.isEmpty {
                    Section {
                        ForEach(d.outputs) { o in
                            Picker(o.label, selection: Binding(
                                get: { o.current },
                                set: { model.pickFeed(device: id, output: o.output, option: $0) }
                            )) {
                                Text("—").tag(FeedOption?.none)
                                ForEach(o.groups, id: \.stream) { g in
                                    Section(model.displayName(g.stream)) {
                                        ForEach(g.options, id: \.self) { opt in
                                            Text(opt.label).tag(FeedOption?.some(opt))
                                        }
                                    }
                                }
                            }
                            .disabled(!editable)
                        }
                    } header: { Text("Receive").sectionTitle() }
                }
                if !d.sends.isEmpty {
                    Section {
                        ForEach(d.sends) { s in
                            Picker("\(model.displayName(s.sendName)) · \(s.channel)", selection: Binding(
                                get: { s.current },
                                set: { model.pickInput(device: id, send: s.send, channel: s.channel, input: $0) }
                            )) {
                                Text("—").tag(UInt16?.none)
                                ForEach(s.inputs, id: \.self) { i in
                                    Text("in \(i)").tag(UInt16?.some(i))
                                }
                            }
                            .disabled(!editable)
                        }
                    } header: { Text("Sends").sectionTitle() }
                }
                if d.row.kind == .dante && d.outputs.isEmpty {
                    Section {
                        Text("Dante only: turn on AES67 in Dante Controller to listen to it here.")
                            .foregroundStyle(Style.quiet)
                    }
                }
                Section {
                    if d.alerts.isEmpty {
                        Text("none").foregroundStyle(Style.quiet)
                    } else {
                        ForEach(d.alerts, id: \.self) { Text($0).foregroundStyle(Style.attention) }
                    }
                } header: { Text("Alerts").sectionTitle() }
            }
            .listStyle(.plain)
            .navigationTitle(d.row.displayName)
            .navigationBarTitleDisplayMode(.inline)
        } else {
            Text("This device is gone").foregroundStyle(Style.quiet)
        }
    }
}
