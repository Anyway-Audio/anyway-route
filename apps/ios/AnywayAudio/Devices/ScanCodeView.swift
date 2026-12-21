// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI
import VisionKit

/// Scans an engine's pairing code (the QR code its page shows) with the camera and pairs with
/// it. Where the camera cannot scan (the Simulator, no permission), says so.
struct ScanCodeView: View {
    let model: DevicesModel
    @Environment(\.dismiss) private var dismiss
    @State private var pairing = false
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            Group {
                if DataScannerViewController.isSupported && DataScannerViewController.isAvailable {
                    CodeScanner { text in
                        guard !pairing, text.lowercased().hasPrefix("anyway://") else { return }
                        pairing = true
                        Task {
                            if await model.pair(code: text) {
                                dismiss()
                            } else {
                                problem = model.lastProblem
                                pairing = false
                            }
                        }
                    }
                    .ignoresSafeArea()
                } else {
                    Text("This phone cannot scan codes here: allow the camera for Anyway Audio in Settings.")
                        .foregroundStyle(Style.quiet).padding()
                }
            }
            .overlay(alignment: .bottom) {
                if pairing {
                    ProgressView("Connecting…").padding().background(.regularMaterial)
                } else if let problem {
                    Text(problem).padding().background(.regularMaterial)
                }
            }
            .navigationTitle("Scan engine code")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { Button("Cancel") { dismiss() } }
        }
    }
}

/// VisionKit's scanner, for QR codes, handing on each code's text as it is recognised.
private struct CodeScanner: UIViewControllerRepresentable {
    let found: (String) -> Void

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])],
            qualityLevel: .balanced,
            isHighlightingEnabled: true
        )
        scanner.delegate = context.coordinator
        try? scanner.startScanning()
        return scanner
    }

    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {}

    static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Coordinator) {
        scanner.stopScanning()
    }

    func makeCoordinator() -> Coordinator { Coordinator(found: found) }

    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        let found: (String) -> Void
        init(found: @escaping (String) -> Void) { self.found = found }

        func dataScanner(_ scanner: DataScannerViewController, didAdd items: [RecognizedItem], allItems: [RecognizedItem]) {
            for case .barcode(let code) in items {
                if let text = code.payloadStringValue { found(text) }
            }
        }
    }
}
