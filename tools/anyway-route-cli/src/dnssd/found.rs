// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engines found: what each announces of itself, and who came and went.

use super::*;

/// What is said when the list changes: each device found, each found before that is now at
/// other addresses (a service added or withdrawn, or moved), and each gone.
pub(super) fn comings_and_goings(before: &[FoundEngine], after: &[FoundEngine]) -> Vec<String> {
    let names = |list: &[FoundEngine]| -> BTreeSet<String> {
        list.iter().map(|e| e.name.clone()).collect()
    };
    let (were, are) = (names(before), names(after));
    let shown = |e: &FoundEngine| (e.name.clone(), e.ws_url.clone(), e.address.clone());
    let same: BTreeSet<_> = before.iter().map(shown).collect();
    let mut lines = Vec::new();
    for e in after.iter().filter(|e| !same.contains(&shown(e))) {
        let at = [e.ws_url.as_str(), e.address.as_str()]
            .into_iter()
            .filter(|a| !a.is_empty())
            .collect::<Vec<_>>()
            .join(" and ");
        if were.contains(&e.name) {
            lines.push(format!("DNS-SD: \"{}\" is now at {at}", e.name));
        } else {
            lines.push(format!("found by DNS-SD: \"{}\" at {at}", e.name));
        }
    }
    for e in before.iter().filter(|e| !are.contains(&e.name)) {
        lines.push(format!("gone from DNS-SD: \"{}\"", e.name));
    }
    lines
}

/// The devices held, in the order of name, but this engine's own instance (names that differ
/// only in ASCII case are one, as anyway-control-discovery holds them): all of them; the core
/// lists the first of them ([`Profile::engines`]) and says how many more there are.
pub fn engines(held: &BTreeMap<String, DeviceRecord>, own: Option<&str>) -> Vec<FoundEngine> {
    let mut list: Vec<FoundEngine> = held
        .values()
        .filter(|r| own.is_none_or(|own| !r.instance().eq_ignore_ascii_case(own)))
        .map(found_engine)
        .collect();
    list.sort();
    list
}

/// Whether an address found by DNS-SD may be listed: of the local network by the web
/// listener's `Host` rule (anyway-control-net), loopback aside: 10/8, 172.16/12, 192.168/16
/// (RFC 1918), 169.254/16; fc00::/7, fe80::/10. Not 127/8 nor `::1`: a page at those is the
/// browser's own computer's, which no announcer serves (the Host rule keeps loopback, for this
/// engine's own page). An IPv4-mapped IPv6 address is not (the listener reads no such `Host`).
pub(super) fn found_address(a: IpAddr) -> bool {
    match a {
        IpAddr::V4(a) => {
            let [a, b, ..] = a.octets();
            a == 10
                || (a == 172 && (16..32).contains(&b))
                || (a == 192 && b == 168)
                || (a == 169 && b == 254)
        }
        IpAddr::V6(a) => {
            let first = a.segments()[0];
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// Whether a (lower-case) host name found by DNS-SD may be listed: a name under `.local` (not
/// `.local` itself), by the same rule; not `localhost`, for the same reason as loopback.
pub(super) fn found_name(name: &str) -> bool {
    name.strip_suffix(".local")
        .is_some_and(|rest| !rest.is_empty())
}

/// Where a device is reached: its first WebSocket way and its first TCP way, in
/// anyway-control-discovery's order (`DeviceRecord::candidates`).
pub fn found_engine(record: &DeviceRecord) -> FoundEngine {
    let candidates = record.candidates();
    let first = |transport: Transport| candidates.iter().find(|c| c.transport == transport);
    let host = |address: IpAddr, port: u16| match address {
        IpAddr::V4(a) => format!("{a}:{port}"),
        IpAddr::V6(a) => format!("[{a}]:{port}"),
    };
    // Its device ID and capability bits, from the first of its ways that carries the Anyway keys.
    let keys = record.ways().iter().find_map(|w| w.txt().anyway());
    FoundEngine {
        aid: keys.as_ref().map_or([0; 16], |k| k.aid),
        // Bit 16 is the engine's own mark for a Dante device, never taken from a TXT record.
        caps: keys.as_ref().map_or(0, |k| {
            k.caps & !anyway_route::core::network::CAP_DANTE_FOUND
        }),
        name: record.instance().to_string(),
        ws_url: first(Transport::WebSocket)
            .map(|c| {
                let path = c.path.as_deref().unwrap_or("/");
                format!("ws://{}{path}", host(c.address, c.port))
            })
            .unwrap_or_default(),
        address: first(Transport::Tcp)
            .map(|c| host(c.address, c.port))
            .unwrap_or_default(),
        addresses: crate::dante::ipv4(record.ways().iter().flat_map(|w| w.addresses())),
    }
}

/// The number of a device's place, from its `place=`; 0: it announces none, or no number.
#[cfg_attr(not(test), allow(dead_code))] // An engine is asked for it (GetPlaceState); a record alone decides nothing.
pub fn found_place(record: &DeviceRecord) -> u64 {
    let ways = record.ways().iter();
    let numbers = ways.filter_map(|w| w.txt().anyway()).map(|k| k.place);
    // Its two ways are updated one after the other: the newer number is the higher.
    numbers.max().unwrap_or(0)
}
