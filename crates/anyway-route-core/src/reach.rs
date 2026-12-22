// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Which addresses a phone connects to, one rule for both sides: the engine lists in its
//! pairing code only what [`listed`] passes, and the phone takes from a code only what
//! [`Reach::takes`] passes, and from the devices an engine says it found only what
//! [`Reach::takes_found`] passes.
//!
//! A pairing code is a link any web page can open, and an engine's list of devices found is
//! whatever was announced on its network: neither may point the phone at the internet. From a
//! pairing code, which a person chose to open:
//!
//! - an address of a local range ([`local`]) is always taken: private (RFC 1918), shared
//!   (RFC 6598, as VPNs use), link-local, IPv6 unique-local;
//! - any other address (public IPv4, global IPv6) is taken only when the phone itself has an
//!   address on the same subnet ([`Reach::own`]): a site whose network is numbered with
//!   public addresses, or with global IPv6 alone, still pairs, and nothing beyond the phone's
//!   own link is ever connected to;
//! - loopback only where it is allowed (tests);
//! - never an unspecified or multicast address, and never a host name: a name would be
//!   resolved through DNS, which may answer anything ([`literal`]).
//!
//! From an engine's list of devices found, which nobody chose, less is taken: **only an
//! address on one of the phone's own subnets**, of whatever range, so that a hostile engine
//! (or whatever announced itself to an honest one) cannot aim the phone at a router's page on
//! another subnet or at a host of a VPN the phone is on; and a link-local IPv6 address only
//! with no zone or the zone of one of the phone's own interfaces. What is left: a device on
//! the phone's own subnet that is not an Anyway device is still connected to (a TCP
//! connection and an AES70 hello, nothing a browser would send), at most 64 of them.
//!
//! The engine, which cannot know the phone's subnets, lists its local-range addresses, and
//! its other addresses only when it has no local-range one: on an ordinary network the code
//! is not made larger by global IPv6 addresses the phone would reach the engine without.

use std::net::{IpAddr, SocketAddr};

/// An address of a range that is local wherever it is met: private (RFC 1918), shared
/// (RFC 6598), link-local (IPv4 and IPv6), IPv6 unique-local, and the documentation ranges
/// (nothing answers there; tests use them). Not loopback.
pub fn local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            v.is_private()
                || v.is_link_local()
                || (a == 100 && (64..128).contains(&b))
                || matches!((a, b, c), (192, 0, 2) | (198, 51, 100) | (203, 0, 113))
        }
        IpAddr::V6(v) => {
            let s = v.segments();
            (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0] == 0x2001 && s[1] == 0x0db8)
        }
    }
}

/// An address something could be reached at: not unspecified, multicast or loopback.
fn unicast(ip: IpAddr) -> bool {
    !(ip.is_unspecified() || ip.is_multicast() || ip.is_loopback())
}

/// Whether `a` and `b` are of one family and share their first `prefix` bits.
fn same_subnet(a: IpAddr, b: IpAddr, prefix: u8) -> bool {
    let bits = |x: &[u8], y: &[u8]| {
        let prefix = usize::from(prefix).min(x.len() * 8);
        let (whole, rest) = (prefix / 8, prefix % 8);
        x[..whole] == y[..whole] && (rest == 0 || (x[whole] ^ y[whole]) >> (8 - rest) == 0)
    };
    match (a, b) {
        (IpAddr::V4(a), IpAddr::V4(b)) => bits(&a.octets(), &b.octets()),
        (IpAddr::V6(a), IpAddr::V6(b)) => bits(&a.octets(), &b.octets()),
        _ => false,
    }
}

/// What a phone may connect to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reach {
    /// Loopback: the phone itself (tests, whose engines listen there). Never on a phone.
    pub loopback: bool,
    /// The phone's own addresses, each with its prefix length: an address outside the local
    /// ranges is taken only on one of these subnets. A prefix of 0 is passed over (it would
    /// take every address), as is a loopback address.
    pub own: Vec<(IpAddr, u8)>,
    /// The interface indexes of the phone's own (Wi-Fi or wired) interfaces: the only zones a
    /// found link-local IPv6 address may name ([`Reach::takes_found`]).
    pub zones: Vec<u32>,
}

impl Reach {
    /// Whether the phone may connect to `ip` (see the module).
    pub fn takes(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        if ip.is_loopback() {
            return self.loopback;
        }
        unicast(ip) && (local(ip) || self.on_own_subnet(ip))
    }

    /// Whether the phone may connect to `at`, an address an engine says it found.
    /// Narrower than [`Reach::takes`]: only loopback where it is allowed, and an address on
    /// one of the phone's own subnets, whatever its range; a link-local IPv6 address with no
    /// zone or with the zone of one of the phone's own interfaces.
    pub fn takes_found(&self, at: SocketAddr) -> bool {
        let ip = at.ip().to_canonical();
        if ip.is_loopback() {
            return self.loopback;
        }
        if let SocketAddr::V6(v6) = at {
            let link_local = (v6.ip().segments()[0] & 0xffc0) == 0xfe80;
            if link_local && v6.scope_id() != 0 && !self.zones.contains(&v6.scope_id()) {
                return false;
            }
        }
        unicast(ip) && self.on_own_subnet(ip)
    }

    /// Whether `ip` (canonical) is on one of the phone's own subnets.
    fn on_own_subnet(&self, ip: IpAddr) -> bool {
        self.own.iter().any(|(mine, prefix)| {
            *prefix > 0 && !mine.is_loopback() && same_subnet(ip, mine.to_canonical(), *prefix)
        })
    }

    /// [`literal`], when the phone may connect to it.
    pub fn takes_literal(&self, address: &str) -> Option<SocketAddr> {
        literal(address).filter(|a| self.takes(a.ip()))
    }
}

/// `address` as an IP address and port written out (`a.b.c.d:port`, `[v6]:port`), with a port
/// that is not 0. A host name is None: it is never resolved.
pub fn literal(address: &str) -> Option<SocketAddr> {
    address.parse::<SocketAddr>().ok().filter(|a| a.port() != 0)
}

/// Of an engine's addresses, the ones its pairing code lists, in the order given: those of a
/// local range, but no link-local one (IPv4's is not routed and IPv6's needs the phone's own
/// interface, which the engine cannot name); or, when it has none, its other unicast
/// addresses, which a phone on the same subnet takes ([`Reach::takes`]).
pub fn listed(addresses: &[IpAddr]) -> Vec<IpAddr> {
    let link_local = |ip: &IpAddr| match ip {
        IpAddr::V4(v) => v.is_link_local(),
        IpAddr::V6(v) => (v.segments()[0] & 0xffc0) == 0xfe80,
    };
    let usable: Vec<IpAddr> = addresses
        .iter()
        .map(IpAddr::to_canonical)
        .filter(|ip| unicast(*ip) && !link_local(ip))
        .collect();
    let of_local: Vec<IpAddr> = usable.iter().copied().filter(|ip| local(*ip)).collect();
    if of_local.is_empty() {
        usable
    } else {
        of_local
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    // The local ranges are written as numbers, so that no address of a real network is
    // spelled out here (scripts/privacy-scan.sh reads this file too).
    fn v4(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
        IpAddr::V4(std::net::Ipv4Addr::new(a, b, c, d))
    }

    /// An IPv6 address of the /16 `first`, ending in `last`.
    fn v6(first: u16, last: u16) -> IpAddr {
        IpAddr::V6(std::net::Ipv6Addr::new(first, 0, 0, 0, 0, 0, 0, last))
    }

    #[test]
    fn local_ranges_are_taken_and_the_internet_is_not() {
        let reach = Reach::default();
        let mapped = match v4(172, 16, 0, 1) {
            IpAddr::V4(a) => IpAddr::V6(a.to_ipv6_mapped()),
            other => other,
        };
        for yes in [
            v4(10, 0, 0, 1),
            v4(172, 16, 0, 1),
            v4(192, 168, 0, 1),
            v4(100, 64, 0, 1),
            v4(169, 254, 0, 1),
            v6(0xfd00, 1),
            v6(0xfe80, 1),
            mapped,
        ] {
            assert!(reach.takes(yes), "{yes}");
        }
        for no in [
            "8.8.8.8",
            "100.128.0.1",
            "172.32.0.1",
            "2606:4700::1111",
            "0.0.0.0",
            "::",
            "239.69.1.1",
            "ff02::1",
            "127.0.0.1",
            "::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!reach.takes(ip(no)), "{no}");
        }
    }

    #[test]
    fn a_public_address_is_taken_only_on_a_subnet_the_phone_is_on() {
        // A site numbered with public IPv4, and one with global IPv6 alone.
        let reach = Reach {
            loopback: false,
            own: vec![(ip("198.18.4.20"), 23), (ip("2001:500:2::20"), 64)],
            zones: Vec::new(),
        };
        assert!(reach.takes(ip("198.18.5.9")));
        assert!(!reach.takes(ip("198.18.6.9")), "the next subnet");
        assert!(reach.takes(ip("2001:500:2::9")));
        assert!(!reach.takes(ip("2001:500:3::9")));
        assert!(!reach.takes(ip("8.8.8.8")));
        // A prefix of 0 (a default route read as an address) takes nothing more.
        let all = Reach {
            loopback: false,
            own: vec![(ip("198.18.4.20"), 0), (ip("::"), 0)],
            zones: Vec::new(),
        };
        assert!(!all.takes(ip("8.8.8.8")) && !all.takes(ip("2606:4700::1111")));
        // Nor does the phone's own loopback address make loopback taken.
        let own_loop = Reach {
            loopback: false,
            own: vec![(ip("127.0.0.1"), 8)],
            zones: Vec::new(),
        };
        assert!(!own_loop.takes(ip("127.0.0.5")));
        // A prefix that is not whole bytes.
        let odd = Reach {
            loopback: false,
            own: vec![(ip("198.18.4.129"), 25)],
            zones: Vec::new(),
        };
        assert!(odd.takes(ip("198.18.4.200")) && !odd.takes(ip("198.18.4.100")));
    }

    /// What an engine says it found is whatever announced itself on the engine's network: a
    /// hostile one must not aim the phone at a router's page on another subnet, or at a host
    /// of a VPN the phone is on. Only the phone's own subnets.
    #[test]
    fn a_found_device_is_taken_only_on_a_subnet_the_phone_is_on() {
        let at = |s: &str| -> SocketAddr { s.parse().unwrap() };
        let on = |ip: IpAddr| SocketAddr::new(ip, 65000);
        let reach = Reach {
            loopback: false,
            own: vec![
                (v4(10, 20, 0, 7), 24),
                (v6(0xfe80, 7), 64),
                (ip("2001:db8:5::7"), 64),
            ],
            zones: vec![12],
        };
        assert!(reach.takes_found(on(v4(10, 20, 0, 50))));
        assert!(reach.takes_found(at("[2001:db8:5::50]:65000")));
        for no in [
            on(v4(10, 20, 1, 1)),   // the next subnet: a router's page
            on(v4(192, 168, 0, 1)), // a local range the phone is not on
            on(v4(100, 64, 0, 9)),  // a VPN's host
            on(v6(0xfd00, 9)),
            at("8.8.8.8:65000"),
            at("127.0.0.1:65000"),
            at("[::1]:65000"),
            at("0.0.0.0:65000"),
            at("239.69.1.1:65000"),
            at("[2001:db8:6::50]:65000"),
        ] {
            assert!(!reach.takes_found(no), "{no}");
            // The pairing code's rule is the wider one, and is not changed.
        }
        assert!(reach.takes(v4(192, 168, 0, 1)));
        // Link-local IPv6: with no zone, or the zone of the phone's own interface; never
        // another interface's (a tunnel's).
        let ll = |zone: u32| match v6(0xfe80, 0x50) {
            IpAddr::V6(a) => SocketAddr::V6(std::net::SocketAddrV6::new(a, 65000, 0, zone)),
            IpAddr::V4(_) => unreachable!(),
        };
        assert!(reach.takes_found(ll(0)) && reach.takes_found(ll(12)));
        assert!(!reach.takes_found(ll(31)));
        // A phone with no interface up takes none; loopback only where it is allowed.
        assert!(!Reach::default().takes_found(on(v4(10, 20, 0, 50))));
        assert!(!Reach::default().takes_found(ll(0)));
        let test = Reach {
            loopback: true,
            ..Reach::default()
        };
        assert!(test.takes_found(at("127.0.0.1:65000")));
    }

    #[test]
    fn loopback_is_taken_only_when_allowed() {
        let reach = Reach {
            loopback: true,
            own: Vec::new(),
            zones: Vec::new(),
        };
        assert!(reach.takes(ip("127.0.0.1")) && reach.takes(ip("::1")));
    }

    #[test]
    fn only_an_address_written_out_is_an_address() {
        assert_eq!(literal("192.0.2.1:65000"), "192.0.2.1:65000".parse().ok());
        assert_eq!(
            literal("[2001:db8::1]:65000"),
            "[2001:db8::1]:65000".parse().ok()
        );
        for no in [
            "localhost:65000",
            "amp.example.net:65000",
            "192.0.2.1",
            "192.0.2.1:0",
            "",
        ] {
            assert_eq!(literal(no), None, "{no}");
        }
        let reach = Reach::default();
        assert!(reach.takes_literal("192.0.2.1:65000").is_some());
        assert!(reach.takes_literal("8.8.8.8:65000").is_none());
        assert!(reach.takes_literal("example.com:65000").is_none());
    }

    #[test]
    fn an_engine_lists_its_local_addresses_and_public_ones_only_when_it_has_no_other() {
        let all = [
            ip("2606:4700::1111"),
            v4(192, 168, 1, 5),
            ip("8.8.8.8"),
            v6(0xfd00, 5),
            v6(0xfe80, 5),
            v4(169, 254, 3, 4),
            ip("127.0.0.1"),
        ];
        assert_eq!(listed(&all), [v4(192, 168, 1, 5), v6(0xfd00, 5)]);
        // Public addressing alone: listed, for a phone on the same subnet.
        assert_eq!(
            listed(&[
                ip("198.18.4.9"),
                ip("2001:500:2::9"),
                v6(0xfe80, 5),
                ip("::1")
            ]),
            [ip("198.18.4.9"), ip("2001:500:2::9")]
        );
        assert!(listed(&[ip("127.0.0.1"), v6(0xfe80, 5), ip("0.0.0.0")]).is_empty());
        // Everything an engine lists from local ranges, a phone takes with no subnet of its own.
        for a in listed(&all) {
            assert!(Reach::default().takes(a), "{a}");
        }
    }
}
