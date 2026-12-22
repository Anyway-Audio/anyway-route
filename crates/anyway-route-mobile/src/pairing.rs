// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! An engine's pairing code, as its page shows it in a QR code:
//! `anyway://engine?v=1&name=<engine name>&a=<address>:<port>&a=...`, every address its AES70
//! listener is reachable on (IPv4, or IPv6 in brackets), port 65000 when none is given. Keys
//! the phone does not know are passed over; a version other than 1 is refused, as a code a
//! newer engine made. No cloud and no internet: the phone connects to an address in the code.

use std::net::{IpAddr, SocketAddr};

use crate::api::CoreError;
use crate::control::DEFAULT_PORT;

/// The most addresses taken from one code.
pub const MOST_ADDRESSES: usize = 16;

/// The most characters of a name taken from one code: the rest is cut.
pub const MOST_NAME: usize = 64;

/// What the phone may connect to: the rule the engine's code is made by too
/// (`anyway_route::core::reach`).
pub use anyway_route::core::reach::Reach as Allow;

/// What a code says.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct EngineCode {
    /// The engine's name ("" when the code gives none).
    pub name: String,
    /// Its addresses in the code's order, as devices are keyed (`192.0.2.10:65000`,
    /// `[2001:db8::1]:65000`), each once.
    pub addresses: Vec<String>,
}

/// The value of a query part, percent-decoded (`+` is a space, as forms write it); None for
/// a bad escape or bytes that are not UTF-8.
fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// One address as a device key: `ip:port`, `[v6]:port`, or an address alone (port 65000).
fn address(s: &str, allow: &Allow) -> Option<String> {
    let a = s
        .parse::<SocketAddr>()
        .ok()
        .or_else(|| {
            s.parse::<IpAddr>()
                .ok()
                .map(|ip| SocketAddr::new(ip, DEFAULT_PORT))
        })
        .or_else(|| {
            let inner = s.strip_prefix('[')?.strip_suffix(']')?;
            inner
                .parse::<IpAddr>()
                .ok()
                .map(|ip| SocketAddr::new(ip, DEFAULT_PORT))
        })?;
    let scoped = match a {
        SocketAddr::V6(v6) => !is_link_local_v6(v6.ip()) || v6.scope_id() != 0,
        SocketAddr::V4(_) => true,
    };
    (a.port() != 0 && allow.takes(a.ip()) && scoped).then(|| a.to_string())
}

/// fe80::/10: reached only through the interface the scope id names.
fn is_link_local_v6(ip: &std::net::Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xffc0) == 0xfe80
}

/// Reads a pairing code, for a phone with no subnet of its own: only addresses of the local
/// ranges are taken.
pub fn parse(text: &str) -> Result<EngineCode, CoreError> {
    parse_with(text, &Allow::default())
}

/// Reads a pairing code, taking the addresses `allow` takes: those of the local ranges
/// (private, shared, link-local, IPv6 unique-local), and a public one only on a subnet the
/// phone itself is on. A link any web page can open must not point the phone at the internet.
pub fn parse_with(text: &str, allow: &Allow) -> Result<EngineCode, CoreError> {
    let text = text.trim();
    let not_ours = || CoreError::refused("not an Anyway engine code");
    let (scheme, rest) = text.split_once("://").ok_or_else(not_ours)?;
    if !scheme.eq_ignore_ascii_case("anyway") {
        return Err(not_ours());
    }
    let (what, query) = rest.split_once('?').unwrap_or((rest, ""));
    if !what.trim_end_matches('/').eq_ignore_ascii_case("engine") {
        return Err(not_ours());
    }
    let mut name = String::new();
    let mut addresses: Vec<String> = Vec::new();
    for part in query.split(['&', ';']).filter(|p| !p.is_empty()) {
        let (k, v) = part.split_once('=').unwrap_or((part, ""));
        let Some(v) = decode(v) else { continue };
        match k {
            "v" if v != "1" => {
                return Err(CoreError::refused("made by a newer engine: update the app"));
            }
            "name" => name = v.chars().take(MOST_NAME).collect(),
            "a" => {
                if let Some(a) = address(v.trim(), allow) {
                    if !addresses.contains(&a) && addresses.len() < MOST_ADDRESSES {
                        addresses.push(a);
                    }
                }
            }
            _ => {}
        }
    }
    if addresses.is_empty() {
        return Err(CoreError::refused(
            "the code gives no address to connect to",
        ));
    }
    Ok(EngineCode { name, addresses })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(r: Result<EngineCode, CoreError>) -> String {
        match r {
            Err(CoreError::Refused { reason }) => reason,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_code_gives_the_name_and_every_address_in_order() {
        let c = parse("anyway://engine?v=1&name=Stage%20left%20%E2%80%94%201&a=192.0.2.10:65000&a=[2001:db8::1]:65001&a=198.51.100.7").unwrap();
        assert_eq!(c.name, "Stage left \u{2014} 1");
        assert_eq!(
            c.addresses,
            [
                "192.0.2.10:65000",
                "[2001:db8::1]:65001",
                "198.51.100.7:65000"
            ]
        );
    }

    #[test]
    fn keys_not_known_are_passed_over_and_an_address_is_kept_once() {
        let c = parse("ANYWAY://engine/?v=1&x=9&a=192.0.2.10:65000&colour=red&a=192.0.2.10:65000")
            .unwrap();
        assert_eq!(c.addresses, ["192.0.2.10:65000"]);
        assert_eq!(c.name, "");
    }

    #[test]
    fn a_code_of_another_version_is_refused() {
        assert_eq!(
            refused(parse("anyway://engine?v=2&a=192.0.2.10:65000")),
            "made by a newer engine: update the app"
        );
    }

    #[test]
    fn what_is_not_an_engine_code_is_refused() {
        for t in [
            "https://example.com/?a=192.0.2.1",
            "anyway://stream?a=192.0.2.1",
            "hello",
            "",
        ] {
            assert_eq!(refused(parse(t)), "not an Anyway engine code", "{t}");
        }
    }

    #[test]
    fn a_code_with_no_usable_address_is_refused() {
        for t in [
            "anyway://engine?v=1&name=X",
            "anyway://engine?v=1&a=nonsense&a=0.0.0.0:65000&a=239.69.1.1:5004&a=192.0.2.1:0&a=%ZZ",
        ] {
            assert_eq!(
                refused(parse(t)),
                "the code gives no address to connect to",
                "{t}"
            );
        }
    }

    #[test]
    fn only_addresses_on_the_phones_own_networks_are_taken() {
        let c = parse("anyway://engine?v=1&a=8.8.8.8:65000&a=[2606:4700::1111]:65000&a=10.0.0.1&a=192.168.0.1&a=100.64.0.1&a=169.254.0.1&a=[fd00::1]&a=[fe80::1%254]:65001&a=[fe80::1]&a=127.0.0.1:1&a=[::1]:65000").unwrap();
        assert_eq!(
            c.addresses,
            [
                "10.0.0.1:65000",
                "192.168.0.1:65000",
                "100.64.0.1:65000",
                "169.254.0.1:65000",
                "[fd00::1]:65000",
                "[fe80::1%4]:65001",
            ],
            "not loopback (a code never points the phone at itself), nor an IPv6 link-local \
             address with no interface to reach it on"
        );
        assert_eq!(
            refused(parse("anyway://engine?v=1&a=8.8.8.8:65000")),
            "the code gives no address to connect to"
        );
    }

    // System review 2026-12-22, finding 4: on a network numbered with public addresses the
    // engine showed a code and the phone answered "the code gives no address to connect to".
    #[test]
    fn a_public_address_is_taken_on_a_subnet_the_phone_is_on() {
        let code = "anyway://engine?v=1&a=198.18.4.9:65000&a=[2001:500:2::9]:65000&a=8.8.8.8:65000";
        let there = Allow {
            loopback: false,
            own: vec![
                ("198.18.4.77".parse().unwrap(), 24),
                ("2001:500:2::77".parse().unwrap(), 64),
            ],
            zones: Vec::new(),
        };
        assert_eq!(
            parse_with(code, &there).unwrap().addresses,
            ["198.18.4.9:65000", "[2001:500:2::9]:65000"]
        );
        // A phone that is not on those subnets takes none of them.
        assert!(parse_with(code, &Allow::default()).is_err());
    }

    #[test]
    fn loopback_is_taken_only_when_allowed() {
        let code = "anyway://engine?v=1&a=127.0.0.1:65001";
        assert!(parse(code).is_err());
        assert_eq!(
            parse_with(
                code,
                &Allow {
                    loopback: true,
                    ..Allow::default()
                }
            )
            .unwrap()
            .addresses,
            ["127.0.0.1:65001"]
        );
    }

    #[test]
    fn a_long_name_is_cut_to_64_characters() {
        let long = "\u{e9}".repeat(100);
        let c = parse(&format!("anyway://engine?v=1&name={long}&a=192.0.2.1")).unwrap();
        assert_eq!(c.name.chars().count(), MOST_NAME);
        assert_eq!(MOST_NAME, 64);
    }

    #[test]
    fn at_most_16_addresses_are_taken() {
        let q: String = (1..=40).map(|i| format!("&a=192.0.2.{i}")).collect();
        assert_eq!(
            parse(&format!("anyway://engine?v=1{q}"))
                .unwrap()
                .addresses
                .len(),
            16
        );
    }
}
