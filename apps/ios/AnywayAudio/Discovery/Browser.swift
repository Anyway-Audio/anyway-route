// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import Foundation
import Network

/// Finds AES70 devices on the local network by Bonjour (`_oca._tcp`) and hands each one's IPv4
/// address and port to the core, which mirrors it. Browsing needs no multicast entitlement.
/// A device that goes away is left to the core: its mirror says it is unreachable.
final class Browser: @unchecked Sendable {
    private let core: RouteCore
    private let type: String
    private let queue = DispatchQueue(label: "audio.anyway.app.browser")
    /// Only touched on `queue`.
    private var browser: NWBrowser?
    private var resolving: [NWConnection] = []

    init(core: RouteCore, type: String = "_oca._tcp") {
        self.core = core
        self.type = type
    }

    func start() {
        queue.async { [self] in
            guard browser == nil else { return }
            begin()
        }
    }

    /// On `queue`. A browser that fails (the local network not yet allowed, the network gone)
    /// is started again after `retry`: the first launch asks for local network access while
    /// browsing has begun.
    private func begin() {
        let b = NWBrowser(for: .bonjour(type: type, domain: "local."), using: .tcp)
        b.browseResultsChangedHandler = { [weak self] results, _ in
            // Every result each time, so a device seen before a failure is handed on again.
            for result in results { self?.resolve(result.endpoint) }
        }
        b.stateUpdateHandler = { [weak self, weak b] state in
            guard let self, case .failed = state else { return }
            b?.cancel()
            queue.asyncAfter(deadline: .now() + Browser.retry) { [self] in
                guard browser === b else { return }
                begin()
            }
        }
        b.start(queue: queue)
        browser = b
    }

    static let retry: DispatchTimeInterval = .seconds(2)

    func stop() {
        queue.async { [self] in
            browser?.cancel()
            browser = nil
            resolving.forEach { $0.cancel() }
            resolving.removeAll()
        }
    }

    /// Opens a short connection to the service over IPv4 to learn its address and port; the
    /// connection is closed as soon as it is ready (or fails).
    private func resolve(_ endpoint: NWEndpoint) {
        let parameters = NWParameters.tcp
        if let ip = parameters.defaultProtocolStack.internetProtocol as? NWProtocolIP.Options {
            ip.version = .v4
        }
        let connection = NWConnection(to: endpoint, using: parameters)
        connection.stateUpdateHandler = { [weak self, weak connection] state in
            guard let self, let connection else { return }
            switch state {
            case .ready:
                if case .hostPort(let host, let port) = connection.currentPath?.remoteEndpoint,
                   let address = Browser.ipv4(host) {
                    core.addAddress(host: address, port: port.rawValue)
                }
                finish(connection)
            // .waiting is not given up on: it is the state while local network access is asked
            // for, and it goes on to .ready once allowed.
            case .failed, .cancelled:
                finish(connection)
            default:
                break
            }
        }
        resolving.append(connection)
        connection.start(queue: queue)
    }

    private func finish(_ connection: NWConnection) {
        connection.cancel()
        resolving.removeAll { $0 === connection }
    }

    /// The dotted IPv4 address of `host`, without the interface Network adds (`%en0`).
    static func ipv4(_ host: NWEndpoint.Host) -> String? {
        guard case .ipv4(let address) = host else { return nil }
        let text = "\(address)"
        return String(text.prefix { $0 != "%" })
    }
}
