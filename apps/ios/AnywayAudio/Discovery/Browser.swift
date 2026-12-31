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
    /// Only touched on `queue`: every endpoint the browser lists now, kept or not.
    private var listing: [String: NWEndpoint] = [:]
    /// Only touched on `queue`: the endpoint of each key kept (`Browser.kept`).
    private var endpoints: [String: NWEndpoint] = [:]
    /// Only touched on `queue`: which turn of `Browser.kept` this is.
    private var turn = 0
    /// Only touched on `queue`: what each endpoint listed now resolved to last.
    private var heard: [String: Heard] = [:]
    /// Only touched on `queue`: the timer that tells the core again.
    private var timer: DispatchSourceTimer?
    static let mostResolving = 16
    /// A resolve still not done after this is given up (it is tried again at the next
    /// `refresh`): short, so that names that never answer hold a real device up little.
    static let resolveLimit: Duration = .seconds(3)
    /// The most the browser keeps of what it lists (the core keeps at most 256 heard).
    static let mostListed = 256
    /// Of one host's names, how many have a place before the names not yet heard (the core
    /// takes four at one address).
    static let mostAtOne = 4
    /// The places always left for names not yet heard, so that what has been heard never takes
    /// every one.
    static let keptForNew = 64

    /// Which of `keys` (listed now) are kept, at most `mostListed`: first what was heard, at
    /// most `mostAtOne` names for one host and never more than `mostListed - keptForNew`; then
    /// the names not yet heard, then the rest of what was heard, each in a turn that moves on
    /// at every `turn`, so that one host announcing many names cannot keep another's out, and
    /// a name left out has its turn later.
    static func kept(_ keys: [String], heard: [String: Heard], turn: Int = 0) -> Set<String> {
        var atOne: [String: Int] = [:]
        var first: [String] = [], fresh: [String] = [], surplus: [String] = []
        for key in keys.sorted() {
            guard let h = heard[key] else { fresh.append(key); continue }
            let n = atOne[h.host, default: 0]
            if n < mostAtOne {
                atOne[h.host] = n + 1
                first.append(key)
            } else {
                surplus.append(key)
            }
        }
        func turned(_ a: [String]) -> [String] {
            guard !a.isEmpty else { return a }
            let start = (turn * keptForNew) % a.count
            return Array(a[start...] + a[..<start])
        }
        let ahead = Array(first.prefix(mostListed - keptForNew))
        let rest = turned(fresh) + turned(surplus) + first.dropFirst(ahead.count)
        return Set(ahead + rest.prefix(mostListed - ahead.count))
    }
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
            if let denied = Browser.denied(state) { self?.access(denied) }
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

    /// Told when the system refuses the local network, and when it gives it. Set before `start`.
    var access: @Sendable (_ denied: Bool) -> Void = { _ in }

    /// What `state` says of the local network: refused only by the system's own refusal; nil:
    /// it says nothing about it.
    static func denied(_ state: NWBrowser.State) -> Bool? {
        switch state {
        case .ready: false
        case .waiting(.dns(let code)), .failed(.dns(let code)):
            code == DNSServiceErrorType(kDNSServiceErr_PolicyDenied) ? true : nil
        default: nil
        }
    }

    /// Browses anew.
    func restart() {
        queue.async { [self] in
            guard browser != nil else { return }
            browser?.cancel()
            begin()
        }
    }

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
            listing.removeAll()
            heard.removeAll()
        }
    }

    /// On `queue`: every endpoint the browser lists now. One no longer listed is forgotten (the
    /// core drops it in its own time); one new is resolved.
    private func listed(_ now: [NWEndpoint]) {
        var all: [String: NWEndpoint] = [:]
        for endpoint in now { all["\(endpoint)"] = endpoint }
        listing = all
        let listed = keep()
        for (key, endpoint) in listed where heard[key] == nil { resolve(endpoint, key) }
    }

    /// On `queue`, every `refresh`: tells the core again of each one still listed, and
    /// resolves each again (its address may have changed).
    private func tellAgain() {
        turn += 1
        _ = keep()
        for h in heard.values { core.foundNearby(host: h.host, port: h.port, name: h.name) }
        for (key, endpoint) in endpoints { resolve(endpoint, key, again: heard[key] != nil) }
    }

    /// On `queue`: which of the whole listing are kept now; what is not kept is forgotten.
    private func keep() -> [String: NWEndpoint] {
        let kept = Browser.kept(Array(listing.keys), heard: heard, turn: turn)
        endpoints = listing.filter { kept.contains($0.key) }
        heard = heard.filter { endpoints[$0.key] != nil }
        return endpoints
    }

    /// `again`: a refresh of one resolved before, which waits behind new names.
    private func resolve(_ endpoint: NWEndpoint, _ key: String, again: Bool = false) {
        if gate.begin(key, again: again) { open(endpoint, key) }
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
        let limit = DispatchTimeInterval.milliseconds(Int(Browser.resolveLimit / .milliseconds(1)))
        queue.asyncAfter(deadline: .now() + limit) { [weak self, weak r] in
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
final class Resolve {
    let name: String
    let type: String
    let domain: String
    let interface: UInt32
    let queue: DispatchQueue
    private var done: ((Browser.Heard?) -> Void)?
    private var service: DNSServiceRef?
    private var address: DNSServiceRef?
    private var port: UInt16 = 0
    /// The host names looked up (for tests).
    private(set) var lookedUp: [String] = []

    init(name: String, type: String, domain: String, interface: UInt32, queue: DispatchQueue,
         done: @escaping (Browser.Heard?) -> Void) {
        (self.name, self.type, self.domain, self.interface, self.queue) = (name, type, domain, interface, queue)
        self.done = done
    }

    /// On `queue`.
    func start() {
        var ref: DNSServiceRef?
        let context = Unmanaged.passUnretained(self).toOpaque()
        let multicast = DNSServiceFlags(kDNSServiceFlagsForceMulticast)
        let error = DNSServiceResolve(&ref, multicast, interface, name, type, domain, { _, _, _, error, _, host, port, _, _, context in
            guard let context else { return }
            let r = Unmanaged<Resolve>.fromOpaque(context).takeUnretainedValue()
            r.resolved(error, host.map { String(cString: $0) }, UInt16(bigEndian: port))
        }, context)
        guard error == kDNSServiceErr_NoError, let ref else { return end(nil) }
        service = ref
        DNSServiceSetDispatchQueue(ref, queue)
    }

    func resolved(_ error: DNSServiceErrorType, _ host: String?, _ port: UInt16) {
        guard address == nil else { return }
        guard error == kDNSServiceErr_NoError, let host, port != 0 else { return end(nil) }
        // Only a host on the local link, looked up by multicast: a target named elsewhere would
        // have the phone ask ordinary DNS for it, every refresh.
        guard Resolve.onLink(host) else { return end(nil) }
        self.port = port
        lookedUp.append(host)
        var ref: DNSServiceRef?
        let context = Unmanaged.passUnretained(self).toOpaque()
        let ipv4 = DNSServiceProtocol(kDNSServiceProtocol_IPv4)
        let multicast = DNSServiceFlags(kDNSServiceFlagsForceMulticast)
        let error = DNSServiceGetAddrInfo(&ref, multicast, interface, ipv4, host, { _, _, _, error, _, address, _, context in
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

    /// Whether `host` is a name in .local. (any case, with a label before it).
    static func onLink(_ host: String) -> Bool {
        let name = host.lowercased()
        return name.hasSuffix(".local.") && name.count > ".local.".count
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
/// One past the bound waits its turn (first come, first served, a new name ahead of one asked
/// again by a refresh, at most [`mostWaiting`]), so
/// a network advertising many services cannot keep a real one from being resolved for good.
struct ResolveGate {
    let most: Int
    static let mostWaiting = 256
    private(set) var pending: Set<String> = []
    private(set) var waiting: [String] = []
    /// Those of `waiting` asked again (a refresh), behind every new one.
    private var repeats: Set<String> = []

    init(most: Int) { self.most = most }

    /// True, and `key` is pending, when it is not pending already and there is room; else
    /// it waits its turn (once).
    mutating func begin(_ key: String, again: Bool = false) -> Bool {
        guard !pending.contains(key) else { return false }
        guard pending.count < most else {
            guard !waiting.contains(key), waiting.count < ResolveGate.mostWaiting else { return false }
            // A new name goes ahead of every one asked again.
            if again {
                waiting.append(key)
                repeats.insert(key)
            } else {
                waiting.insert(key, at: waiting.firstIndex { repeats.contains($0) } ?? waiting.endIndex)
            }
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
        repeats.remove(next)
        pending.insert(next)
        return next
    }
}
