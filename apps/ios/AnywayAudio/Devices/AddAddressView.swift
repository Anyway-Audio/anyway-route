// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI

/// Adds a device by its address, for one Bonjour does not find.
struct AddAddressView: View {
    let model: DevicesModel
    @Environment(\.dismiss) private var dismiss
    @State private var host = ""
    @State private var port = "65000"
    @State private var refused = false

    var body: some View {
        NavigationStack {
            Form {
                TextField("Address", text: $host)
                    .keyboardType(.numbersAndPunctuation)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                TextField("Port", text: $port)
                    .keyboardType(.numberPad)
                if refused {
                    Text("Give an address and a port from 1 to 65535.")
                        .foregroundStyle(Style.attention)
                }
            }
            .navigationTitle("Add by address")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Add") {
                        if model.addAddress(host: host, port: port) { dismiss() } else { refused = true }
                    }
                }
            }
        }
    }
}
