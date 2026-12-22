// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A pairing code's text (`anyway://engine?...`, the phone's `pairing::parse_with`) and the
//! rule for what the phone may connect to (`anyway_route_core::reach`), from a code and from an
//! engine's list of devices found. A code is a link any web page can open. Never panics; every address taken is an address and port written out
//! that the rule takes: never the internet for a phone with no subnet of its own, never
//! loopback, never multicast or unspecified; at most 16 addresses and 64 characters of name.

#![no_main]

use std::net::SocketAddr;

use anyway_route_core::reach::{listed, literal, local, Reach};
use anyway_route_mobile::pairing::{parse_with, MOST_ADDRESSES, MOST_NAME};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    // A found device's address is text from the network too.
    if let Some(at) = literal(text) {
        assert_ne!(at.port(), 0);
    }
    let none = Reach::default();
    if let Some(at) = none.takes_literal(text) {
        let ip = at.ip().to_canonical();
        assert!(local(ip), "{at}");
    }
    // The phone's own subnets, from the first bytes: public addresses are taken only there.
    let own = match data {
        [a, b, c, d, p, ..] => vec![(std::net::IpAddr::from([*a, *b, *c, *d]), *p % 33)],
        _ => Vec::new(),
    };
    let there = Reach {
        loopback: false,
        own,
        zones: vec![7],
    };
    // A device an engine says it found: only on the phone's own subnets, never beyond what
    // a pairing code may name, and a link-local IPv6 zone only the phone's own.
    if let Some(at) = literal(text) {
        assert!(!none.takes_found(at), "no subnet, yet taken: {at}");
        if there.takes_found(at) {
            let ip = at.ip().to_canonical();
            assert!(there.takes(ip), "{at}");
            assert!(!ip.is_loopback() && !ip.is_multicast() && !ip.is_unspecified());
            if let SocketAddr::V6(v6) = at {
                assert!(v6.scope_id() == 0 || v6.scope_id() == 7, "{at}");
            }
        }
    }
    for allow in [&none, &there] {
        let Ok(code) = parse_with(text, allow) else {
            continue;
        };
        assert!(!code.addresses.is_empty() && code.addresses.len() <= MOST_ADDRESSES);
        assert!(code.name.chars().count() <= MOST_NAME);
        for a in &code.addresses {
            let at: SocketAddr = a
                .parse()
                .unwrap_or_else(|_| panic!("not an address: {a:?}"));
            let ip = at.ip().to_canonical();
            assert_ne!(at.port(), 0);
            assert!(
                !ip.is_loopback() && !ip.is_multicast() && !ip.is_unspecified(),
                "{a}"
            );
            assert!(allow.takes(ip), "{a}");
            if allow.own.is_empty() {
                assert!(local(ip), "the internet, from a code: {a}");
            }
        }
        // What an engine with these addresses lists, a phone on its subnets takes or the
        // engine had no local-range address.
        let ips: Vec<std::net::IpAddr> = code
            .addresses
            .iter()
            .filter_map(|a| a.parse::<SocketAddr>().ok())
            .map(|a| a.ip())
            .collect();
        let shown = listed(&ips);
        if shown.iter().any(|ip| local(*ip)) {
            assert!(shown.iter().all(|ip| local(*ip)));
        }
    }
});
