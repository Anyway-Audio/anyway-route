// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Darwin
import Network

/// The phone's own address on the network it is on, as the start screen says it.
enum LocalNetwork {
    static func words(kind: NWInterface.InterfaceType?, address: String?) -> String {
        guard let address else { return "no network" }
        return switch kind {
        case .wifi: "Wi-Fi, \(address)"
        case .wiredEthernet: "Ethernet, \(address)"
        default: address
        }
    }

    /// The words for `path`: its first Wi-Fi or wired interface with an IPv4 address.
    static func words(_ path: NWPath) -> String {
        for interface in path.availableInterfaces where interface.type == .wifi || interface.type == .wiredEthernet {
            if let address = ipv4(interface.name) { return words(kind: interface.type, address: address) }
        }
        return words(kind: nil, address: nil)
    }

    private static func ipv4(_ name: String) -> String? {
        var first: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&first) == 0 else { return nil }
        defer { freeifaddrs(first) }
        for p in sequence(first: first, next: { $0?.pointee.ifa_next }) {
            guard let entry = p?.pointee, let address = entry.ifa_addr,
                  address.pointee.sa_family == sa_family_t(AF_INET), String(cString: entry.ifa_name) == name else { continue }
            var text = [CChar](repeating: 0, count: Int(NI_MAXHOST))
            guard getnameinfo(address, socklen_t(address.pointee.sa_len), &text, socklen_t(text.count),
                              nil, 0, NI_NUMERICHOST) == 0 else { continue }
            return String(decoding: text.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
        }
        return nil
    }
}

/// Says when the phone's network changes (Wi-Fi to another network, cellular, back): each
/// update of NWPathMonitor after the first, which only says what the network is at start.
final class PathSignal: @unchecked Sendable {
    private let monitor = NWPathMonitor()
    private let queue = DispatchQueue(label: "audio.anyway.app.path")
    /// Only touched on `queue`.
    private var seen = false

    /// Calls `changed` on the main actor at each change, and `network` with the phone's own
    /// network at the start too.
    func start(_ changed: @escaping @MainActor () -> Void,
               network: @escaping @MainActor (String) -> Void = { _ in }) {
        monitor.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            let words = LocalNetwork.words(path)
            Task { @MainActor in network(words) }
            guard seen else { seen = true; return }
            Task { @MainActor in changed() }
        }
        monitor.start(queue: queue)
    }

    func stop() { monitor.cancel() }
}
