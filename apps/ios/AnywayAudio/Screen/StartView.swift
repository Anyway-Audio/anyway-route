// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import SwiftUI
import UIKit

/// In the matrix's place while no device is known: how devices come to be listed, or that the
/// system refuses the local network.
struct StartView: View {
    let devices: DevicesModel
    let scan: () -> Void
    let add: () -> Void
    let licences: () -> Void
    @Environment(\.openURL) private var openURL

    /// "phone", "iPad" or "Mac": what the app runs on.
    static var here: String {
        if ProcessInfo.processInfo.isiOSAppOnMac || ProcessInfo.processInfo.isMacCatalystApp { return "Mac" }
        return UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "phone"
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if devices.accessDenied { denied } else { none }
                // The licences stay in reach with no Devices menu.
                Button(action: licences) {
                    Text(verbatim: "LICENCES").smallCaps().textCase(nil).foregroundStyle(Style.mute)
                        .frame(minWidth: Style.target, minHeight: Style.target, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(Text(verbatim: "Licences"))
                .padding(.top, Style.unit * 3)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, Style.unit * 4)
            .padding(.bottom, Style.unit * 2)
        }
        .buttonStyle(.plain)
    }

    private func title(_ words: String) -> some View {
        Text(verbatim: words).font(.title.bold()).accessibilityAddTraits(.isHeader)
    }

    private func quiet(_ words: String) -> some View {
        Text(verbatim: words).pageText().foregroundStyle(Style.mute)
    }

    @ViewBuilder private var denied: some View {
        title("Local Network access is off")
        quiet("Required to find devices and receive audio.").padding(.top, Style.unit)
        Button {
            if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
        } label: {
            Text("Open Settings").smallCaps(weight: .bold)
                .foregroundStyle(Style.background)
                .frame(maxWidth: .infinity, minHeight: 48)
                .background(Color.primary)
                .contentShape(Rectangle())
        }
        .padding(.top, Style.unit * 3)
        quiet("Privacy & Security > Local Network > Anyway Audio").padding(.top, Style.unit * 2)
    }

    @ViewBuilder private var none: some View {
        title("No devices found")
        quiet("Anyway Route must run on at least one computer on this network.").padding(.top, Style.unit)
        VStack(alignment: .leading, spacing: Style.unit * 2) {
            step(1, "Install Anyway Route", "Mac, Windows, Linux, Raspberry Pi · anyway.audio")
            step(2, "Use the same network", "This \(Self.here): \(devices.network)")
            step(3, "Devices are listed automatically", lastSearch)
        }
        .padding(.top, Style.unit * 4)
        VStack(spacing: 0) {
            rule
            action("Scan code", "QR code on the engine’s page", scan)
            action("Add by address", "IP address or host name", add)
            action("Search again", "mDNS and subnet") { devices.search() }
        }
        .padding(.top, Style.unit * 4)
    }

    private var lastSearch: String {
        if devices.searching { return "Searching" }
        guard let at = devices.lastSearch else { return "Not searched yet" }
        return "Last search \(at.formatted(.dateTime.hour().minute())), none found"
    }

    private var rule: some View { Rectangle().fill(Style.lineColor).frame(height: Style.line) }

    private func step(_ n: Int, _ head: String, _ under: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            Text(verbatim: "\(n)").pageText(weight: .bold).foregroundStyle(Style.mute)
                .frame(width: 28, alignment: .leading)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: head).pageText(weight: .bold)
                quiet(under)
            }
        }
        .accessibilityElement(children: .combine)
    }

    private func action(_ head: String, _ what: String, _ act: @escaping () -> Void) -> some View {
        VStack(spacing: 0) {
            Button(action: act) {
                ViewThatFits(in: .horizontal) {
                    HStack {
                        Text(verbatim: head).pageText(weight: .bold)
                        Spacer(minLength: Style.unit)
                        quiet(what).fixedSize()
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: head).pageText(weight: .bold)
                        quiet(what)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.vertical, Style.unit)
                .frame(minHeight: Style.target)
                .contentShape(Rectangle())
            }
            rule
        }
    }
}
