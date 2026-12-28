// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The pages let in by what is found: the origins of the engines' own pages.

use super::*;

/// The origins of the pages the devices found serve, for the web listener's list of pages that
/// may open its WebSocket: for each device but this engine, in the order of name, at each of
/// its WebSocket ways (`_ocaws._tcp`), `http://<address>:<port>` for each address, then
/// `http://<host>:<port>` for the host its SRV record names, and `http://<computer>.local:<port>`
/// when that host is anyway-dns's name for the computer (`<computer>-mdns.local`, or
/// `<computer>-mdns-<n>.local` after a conflict): the name the engine prints for its page, which
/// the computer's own responder answers. A name that is not ASCII is skipped (no IDNA conversion
/// here) and said in `skipped`. An address or host that is not of the local network by the web
/// listener's `Host` rule, or is loopback or `localhost` ([`found_address`], [`found_name`]), is
/// left out and said in `refused`: DNS-SD is answered by any host on the link, and such a page
/// is not an engine's on the local network.
pub fn origins(held: &BTreeMap<String, DeviceRecord>, own: Option<&str>) -> Origins {
    let mut out = Origins::default();
    let mut listed = BTreeSet::new();
    let mut push = |o: String, out: &mut Origins| {
        if listed.insert(o.clone()) {
            out.list.push(o);
        }
    };
    let refuse = |o: String, instance: &str, out: &mut Origins| {
        let o = format!("{o} (of \"{instance}\")");
        if !out.refused.contains(&o) {
            out.refused.push(o);
        }
    };
    for r in held
        .values()
        .filter(|r| own.is_none_or(|own| !r.instance().eq_ignore_ascii_case(own)))
    {
        for way in r
            .ways()
            .iter()
            .filter(|w| w.transport() == Transport::WebSocket)
        {
            let port = way.port();
            for a in way.addresses() {
                let o = match a {
                    IpAddr::V4(a) => format!("http://{a}:{port}"),
                    IpAddr::V6(a) => format!("http://[{a}]:{port}"),
                };
                if found_address(*a) {
                    push(o, &mut out);
                } else {
                    refuse(o, r.instance(), &mut out);
                }
            }
            let host = way.host().trim_end_matches('.').to_ascii_lowercase();
            if host.is_empty() {
                continue;
            }
            if !host.is_ascii() {
                let s = format!("{host} (of \"{}\")", r.instance());
                if !out.skipped.contains(&s) {
                    out.skipped.push(s);
                }
                continue;
            }
            if !found_name(&host) {
                refuse(format!("http://{host}:{port}"), r.instance(), &mut out);
                continue;
            }
            push(format!("http://{host}:{port}"), &mut out);
            if let Some(computer) = computer_of(&host) {
                push(format!("http://{computer}.local:{port}"), &mut out);
            }
        }
    }
    out
}

/// Whether the host of an origin (`http://host[:port]`, as the web listener's list takes it)
/// is of the local network by the web listener's `Host` rule itself, loopback and `localhost`
/// included: the rule [`found_address`] and [`found_name`] narrow for pages found.
pub fn origin_host_is_local(origin: &str) -> bool {
    let rest = origin
        .get(7..)
        .filter(|_| origin[..7].eq_ignore_ascii_case("http://"));
    let Some(rest) = rest else {
        return false;
    };
    let host = match rest.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => rest.split(':').next().unwrap_or_default(),
    };
    let host = host.to_ascii_lowercase();
    match host.parse::<IpAddr>() {
        Ok(a) => a.is_loopback() || found_address(a),
        Err(_) => host == "localhost" || found_name(&host),
    }
}

/// The computer's name in anyway-dns's host name for it: `studio` in `studio-mdns.local` and
/// `studio-mdns-2.local`; None for any other name.
pub(super) fn computer_of(host: &str) -> Option<&str> {
    let label = host.strip_suffix(".local")?;
    let base = match label.rsplit_once("-mdns-") {
        Some((base, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => label.strip_suffix("-mdns")?,
    };
    (!base.is_empty() && !base.contains('.')).then_some(base)
}

/// The origins found ([`origins`]), the names skipped (not ASCII) and the origins refused (not
/// of the local network), each with the instance it is of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origins {
    pub list: Vec<String>,
    pub skipped: Vec<String>,
    pub refused: Vec<String>,
}
