// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

import dnssd
import Foundation
import Network

/// Finds AES70 devices on the local network by Bonjour (`_oca._tcp`) and tells the core of
/// each one heard, by its service name, IPv4 address and port (`RouteCore.foundNearby`). Nobody
/// chose these: the core holds each to the rule for what an engine lists, and saves none.
///
/// The address is learnt by DNS-SD (the service's SRV record, then its host's A record), never
/// by connecting: a connection of the app's own would reach a device before the core's rule is
/// asked. What is still heard is told to the core again every `refresh` (the core drops one a
/// minute after it was last told; NWBrowser reports only changes). Browsing needs no multicast
/// entitlement.
final class Browser: @unchecked Sendable {
    private let core: RouteCore
    private let type: String
    private let every: DispatchTimeInterval
    private let queue = DispatchQueue(label: "audio.anyway.app.browser")
    /// Only touched on `queue`.
    private var browser: NWBrowser?
    /// Only touched on `queue`: the resolves under way, by key.
    private var resolving: [String: Resolve] = [:]
    /// Only touched on `queue`: which endpoints are being resolved, so each is resolved once at
    /// a time and only so many at once, whatever the network advertises.
    private var gate = ResolveGate(most: Browser.mostResolving)
    /// Only touched on `queue`: the endpoint of each key the browser lists now.
    private var endpoints: [String: NWEndpoint] = [:]
    /// Only touched on `queue`: what each endpoint listed now resolved to last.
    private var heard: [String: Heard] = [:]
    /// Only touched on `queue`: the timer that tells the core again.
    private var timer: DispatchSourceTimer?
    static let mostResolving = 16
    /// A resolve still not done after this is given up (it is tried again at the next
    /// `refresh`).
    static let resolveLimit: DispatchTimeInterval = .seconds(10)
    /// How often what is still heard is told to the core again: under the minute after which
    /// the core drops one no longer told.
    static let refresh: Duration = .seconds(20)

    struct Heard: Equatable {
        let host: String
        let port: UInt16
        let name: String
    }

    init(core: RouteCore, type: String = "_oca._tcp", refresh: Duration = Browser.refresh) {
        self.core = core
        self.type = type
        every = .milliseconds(Int(refresh / .milliseconds(1)))
    }

    func start() {
        queue.async { [self] in
            guard browser == nil else { return }
            begin()
            let t = DispatchSource.makeTimerSource(queue: queue)
            t.schedule(deadline: .now() + every, repeating: every)
            t.setEventHandler { [weak self] in self?.tellAgain() }
            t.resume()
            timer = t
        }
    }

    /// On `queue`. A browser that fails (the local network not yet allowed, the network gone)
    /// is started again after `retry`: the first launch asks for local network access while
    /// browsing has begun.
    private func begin() {
        let b = NWBrowser(for: .bonjour(type: type, domain: "local."), using: .tcp)
        b.browseResultsChangedHandler = { [weak self] results, _ in
            self?.listed(results.map(\.endpoint))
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
            timer?.cancel()
            timer = nil
            resolving.values.forEach { $0.cancel() }
            resolving.removeAll()
            gate = ResolveGate(most: Browser.mostResolving)
            endpoints.removeAll()
            heard.removeAll()
        }
    }

    /// On `queue`: every endpoint the browser lists now. One no longer listed is forgotten (the
    /// core drops it in its own time); one new is resolved.
    private func listed(_ now: [NWEndpoint]) {
        var listed: [String: NWEndpoint] = [:]
        for endpoint in now { listed["\(endpoint)"] = endpoint }
        endpoints = listed
        heard = heard.filter { listed[$0.key] != nil }
        for (key, endpoint) in listed where heard[key] == nil { resolve(endpoint, key) }
    }

    /// On `queue`, every `refresh`: tells the core again of each one still listed, and
    /// resolves each again (its address may have changed).
    private func tellAgain() {
        for h in heard.values { core.foundNearby(host: h.host, port: h.port, name: h.name) }
        for (key, endpoint) in endpoints { resolve(endpoint, key) }
    }

    private func resolve(_ endpoint: NWEndpoint, _ key: String) {
        if gate.begin(key) { open(endpoint, key) }
    }

    /// Resolves the service by DNS-SD: no connection is made to it.
    private func open(_ endpoint: NWEndpoint, _ key: String) {
        guard case .service(let name, let type, let domain, let interface) = endpoint else {
            finish(key, nil)
            return
        }
        let r = Resolve(name: name, type: type, domain: domain,
                        interface: UInt32(interface?.index ?? 0), queue: queue) { [weak self] heard in
            self?.finish(key, heard)
        }
        resolving[key] = r
        r.start()
        queue.asyncAfter(deadline: .now() + Browser.resolveLimit) { [weak self, weak r] in
            guard let self, let r, resolving[key] === r else { return }
            finish(key, nil)
        }
    }

    /// On `queue`: the resolve of `key` ended, with what it heard or nothing.
    private func finish(_ key: String, _ found: Heard?) {
        resolving.removeValue(forKey: key)?.cancel()
        // Told at once when new or changed; else at the next `refresh`, with the rest.
        if let found, endpoints[key] != nil, heard[key] != found {
            heard[key] = found
            core.foundNearby(host: found.host, port: found.port, name: found.name)
        }
        var next = gate.end(key)
        while let n = next {
            if let endpoint = endpoints[n] { return open(endpoint, n) }
            next = gate.end(n)
        }
    }

    /// The dotted IPv4 address of `host`, without the interface Network adds (`%en0`).
    static func ipv4(_ host: NWEndpoint.Host) -> String? {
        guard case .ipv4(let address) = host else { return nil }
        let text = "\(address)"
        return String(text.prefix { $0 != "%" })
    }
}

/// One service resolved by DNS-SD on `queue`: its SRV record (host and port), then the host's
/// IPv4 address. Ends once, with what it heard or nothing (an error, the Local Network
/// permission refused: `kDNSServiceErr_PolicyDenied`).
private final class Resolve {
    let name: String
    let type: String
    let domain: String
    let interface: UInt32
    let queue: DispatchQueue
    private var done: ((Browser.Heard?) -> Void)?
    private var service: DNSServiceRef?
    private var address: DNSServiceRef?
    private var port: UInt16 = 0

    init(name: String, type: String, domain: String, interface: UInt32, queue: DispatchQueue,
         done: @escaping (Browser.Heard?) -> Void) {
        (self.name, self.type, self.domain, self.interface, self.queue) = (name, type, domain, interface, queue)
        self.done = done
    }

    /// On `queue`.
    func start() {
        var ref: DNSServiceRef?
        let context = Unmanaged.passUnretained(self).toOpaque()
        let error = DNSServiceResolve(&ref, 0, interface, name, type, domain, { _, _, _, error, _, host, port, _, _, context in
            guard let context else { return }
            let r = Unmanaged<Resolve>.fromOpaque(context).takeUnretainedValue()
            r.resolved(error, host.map { String(cString: $0) }, UInt16(bigEndian: port))
        }, context)
        guard error == kDNSServiceErr_NoError, let ref else { return end(nil) }
        service = ref
        DNSServiceSetDispatchQueue(ref, queue)
    }

    private func resolved(_ error: DNSServiceErrorType, _ host: String?, _ port: UInt16) {
        guard address == nil else { return }
        guard error == kDNSServiceErr_NoError, let host, port != 0 else { return end(nil) }
        self.port = port
        var ref: DNSServiceRef?
        let context = Unmanaged.passUnretained(self).toOpaque()
        let ipv4 = DNSServiceProtocol(kDNSServiceProtocol_IPv4)
        let error = DNSServiceGetAddrInfo(&ref, 0, interface, ipv4, host, { _, _, _, error, _, address, _, context in
            guard let context else { return }
            let r = Unmanaged<Resolve>.fromOpaque(context).takeUnretainedValue()
            r.addressed(error, address.flatMap(Resolve.dotted))
        }, context)
        guard error == kDNSServiceErr_NoError, let ref else { return end(nil) }
        address = ref
        DNSServiceSetDispatchQueue(ref, queue)
    }

    private func addressed(_ error: DNSServiceErrorType, _ host: String?) {
        guard error == kDNSServiceErr_NoError, let host else { return end(nil) }
        end(Browser.Heard(host: host, port: port, name: name))
    }

    /// The dotted text of an IPv4 socket address; nil for any other.
    private static func dotted(_ address: UnsafePointer<sockaddr>) -> String? {
        guard address.pointee.sa_family == sa_family_t(AF_INET) else { return nil }
        var text = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
        var a = address.withMemoryRebound(to: sockaddr_in.self, capacity: 1) { $0.pointee.sin_addr }
        guard inet_ntop(AF_INET, &a, &text, socklen_t(text.count)) != nil else { return nil }
        return String(cString: text)
    }

    private func end(_ heard: Browser.Heard?) {
        let done = self.done
        self.done = nil
        cancel()
        done?(heard)
    }

    /// Stops both lookups; no callback comes after (they run on `queue`, as this does).
    func cancel() {
        if let service { DNSServiceRefDeallocate(service) }
        if let address { DNSServiceRefDeallocate(address) }
        service = nil
        address = nil
    }
}

/// Which endpoints are being resolved: each one once at a time, and at most `most` at once.
/// One past the bound waits its turn (first come, first served, at most [`mostWaiting`]), so
/// a network advertising many services cannot keep a real one from being resolved for good.
struct ResolveGate {
    let most: Int
    static let mostWaiting = 256
    private(set) var pending: Set<String> = []
    private(set) var waiting: [String] = []

    init(most: Int) { self.most = most }

    /// True, and `key` is pending, when it is not pending already and there is room; else
    /// it waits its turn (once).
    mutating func begin(_ key: String) -> Bool {
        guard !pending.contains(key) else { return false }
        guard pending.count < most else {
            if !waiting.contains(key), waiting.count < ResolveGate.mostWaiting { waiting.append(key) }
            return false
        }
        pending.insert(key)
        return true
    }

    /// Lets `key` go; the next waiting, now pending, to be resolved by the caller.
    @discardableResult
    mutating func end(_ key: String) -> String? {
        pending.remove(key)
        guard pending.count < most, !waiting.isEmpty else { return nil }
        let next = waiting.removeFirst()
        pending.insert(next)
        return next
    }
}
