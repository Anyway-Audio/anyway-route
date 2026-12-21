// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// Every device the phone can see, flush left, one hairline between each.
struct DevicesView: View {
    let model: DevicesModel
    /// Opened at launch with `-open-device <id>` (screenshots and hand checks).
    @State private var path: [String] = UserDefaults.standard.string(forKey: "open-device").map { [$0] } ?? []
    @State private var adding = false
    @State private var scanning = false
    @State private var connecting = false

    var body: some View {
        NavigationStack(path: $path) {
            List(model.rows) { row in
                NavigationLink(value: row.id) {
                    DeviceRowView(model: model, row: row)
                }
            }
            .listStyle(.plain)
            .navigationTitle("Devices")
            .toolbar {
                if model.searching || connecting {
                    ProgressView().accessibilityLabel(connecting ? "Connecting" : "Searching")
                } else {
                    Button("Search the network", systemImage: "magnifyingglass") { model.search() }
                }
                Button("Scan engine code", systemImage: "qrcode.viewfinder") { scanning = true }
                Button("Add by address", systemImage: "plus") { adding = true }
            }
            .sheet(isPresented: $scanning) { ScanCodeView(model: model) }
            .alert(
                "Connect to \(model.offered.map { $0.name.isEmpty ? "this engine" : CoreRules.displayName($0.name) } ?? "")?",
                isPresented: Binding(get: { model.offered != nil }, set: { if !$0 { model.declineOffered() } }),
                presenting: model.offered
            ) { shown in
                Button("Connect") {
                    connecting = true
                    Task { _ = await model.connect(shown); connecting = false }
                }
                Button("Cancel", role: .cancel) { model.declineOffered() }
            } message: { o in
                Text("The code points to \(o.addresses.joined(separator: ", ")).")
            }
            .refreshable { model.search() }
            .task {
                // Bonjour first; with nothing reachable after a few seconds (a network that
                // does not carry it to the phone), the phone looks itself.
                try? await Task.sleep(for: .seconds(4))
                model.searchIfNothingReachable()
            }
            .sheet(isPresented: $adding) { AddAddressView(model: model) }
            .navigationDestination(for: String.self) { id in
                DeviceDetailView(model: model, id: id)
            }
            .overlay {
                if model.rows.isEmpty {
                    Text(model.searching ? "Searching the network…" : "No devices yet").foregroundStyle(Style.quiet)
                }
            }
        }
    }
}

struct DeviceRowView: View {
    let model: DevicesModel
    let row: DeviceRow

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(row.displayName).lineLimit(1).truncationMode(.middle)
            if row.kind == .dante {
                Text("Dante").font(.caption).foregroundStyle(Style.quiet)
            }
            Spacer()
            if !row.reachable {
                Text("unreachable").font(.caption).foregroundStyle(Style.attention)
            } else {
                Text(row.clockRole).font(.caption.monospaced()).foregroundStyle(Style.quiet)
            }
            if let dot = model.dotColor(row) {
                Circle().fill(dot).frame(width: 8, height: 8).accessibilityLabel("needs attention")
            }
        }
    }
}
