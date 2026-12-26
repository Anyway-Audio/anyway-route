// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Finding engines on a computer: DNS-SD (`_oca._tcp`), this computer's own addresses, and the
//! name `anyway.local`. What is found is judged by [`Control::found_nearby`], as on the phone:
//! nobody chose it, so it is connected to only on a network this computer is on, and not saved.
//! No address is swept: an office network is not ours to knock on.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use anyway_control_discovery::net::anyway_dns::driver::MdnsConfig;
use anyway_control_discovery::net::{AnywayEngine, BrowseOptions, DeviceBrowser, DeviceEvent};
use anyway_control_discovery::{DeviceRecord, Transport};
use anyway_route_core::reach::Reach;

use crate::control::{Control, DEFAULT_PORT};
use crate::search;

/// How often this computer's own addresses are looked at while no engine answers there.
const OWN_EVERY: Duration = Duration::from_secs(5);
/// How often `anyway.local` is asked for.
const NAME_EVERY: Duration = Duration::from_secs(60);
/// How often what DNS-SD still holds is said again ([`Control::found_nearby`] drops what it has
/// not heard for a minute).
const SAY_EVERY: Duration = Duration::from_secs(20);
/// How long after a browse that could not start, or ended, the next one.
const BROWSE_AGAIN: Duration = Duration::from_secs(30);
/// The most devices DNS-SD may hold: a site of many hundreds.
const DEVICES_MOST: usize = 2_048;

/// An interface as the rule below reads it.
#[derive(Clone, Debug)]
pub struct Nic {
    pub name: String,
    pub ip: IpAddr,
    pub prefix: u8,
    pub index: Option<u32>,
    pub up: bool,
    /// A link to one other end: a VPN's, a modem's.
    pub p2p: bool,
}

/// What an interface of a tunnel is called, on the systems whose drivers do not say that it is
/// one. By the beginning of its name, whatever its case.
const TUNNELS: [&str; 12] = [
    "tun",
    "tap",
    "utun",
    "wg",
    "ppp",
    "ipsec",
    "gif",
    "zt",
    "tailscale",
    "wireguard",
    "openvpn",
    "zerotier",
];

/// Whether an interface leads to a network this computer is on: up, not loopback, and no
/// tunnel. The phone's rule goes by the names an iPhone gives (`en0`); no name is common to
/// Linux (`eno1`, `wlp3s0`, `eth0`), Windows (`Ethernet`, `Wi-Fi`, in the system's language)
/// and macOS, so here all count but those known not to.
fn is_lan(n: &Nic) -> bool {
    let name = n.name.to_lowercase();
    n.up && !n.p2p
        && !n.ip.is_loopback()
        && !n.ip.is_unspecified()
        && !TUNNELS.iter().any(|t| name.starts_with(t))
}

/// What a found device may be connected at: on a network of `nics`; `loopback` too when asked.
/// fe80::/64 is none: every interface has it, one that leads nowhere too (the system's list names
/// it with Anyway Base 0.1.0-beta.15 and later).
pub fn reach_of(nics: &[Nic], loopback: bool) -> Reach {
    let lan = || nics.iter().filter(|n| is_lan(n));
    let mut zones: Vec<u32> = lan().filter_map(|n| n.index).filter(|i| *i != 0).collect();
    zones.sort_unstable();
    zones.dedup();
    let own = lan().filter(|n| !matches!(n.ip, IpAddr::V6(v6) if v6.is_unicast_link_local()));
    let mut own: Vec<(IpAddr, u8)> = own.map(|n| (n.ip, n.prefix)).collect();
    own.sort_unstable();
    own.dedup();
    Reach {
        loopback,
        own,
        zones,
    }
}

/// The system's interfaces now.
pub fn nics() -> Vec<Nic> {
    let all = if_addrs::get_if_addrs().unwrap_or_default();
    let nic = |i: if_addrs::Interface| Nic {
        ip: i.ip(),
        prefix: match &i.addr {
            if_addrs::IfAddr::V4(a) => a.prefixlen,
            if_addrs::IfAddr::V6(a) => a.prefixlen,
        },
        index: i.index,
        // One whose state the system does not say counts.
        up: !matches!(
            i.oper_status,
            if_addrs::IfOperStatus::Down
                | if_addrs::IfOperStatus::LowerLayerDown
                | if_addrs::IfOperStatus::NotPresent
        ),
        p2p: i.is_p2p(),
        name: i.name,
    };
    all.into_iter().map(nic).collect()
}

/// Where an engine of this computer's own may listen: its addresses, and loopback when asked.
fn own_hosts(nics: &[Nic], loopback: bool) -> Vec<Ipv4Addr> {
    let v4 = |n: &Nic| match n.ip {
        IpAddr::V4(a) => Some(a),
        IpAddr::V6(_) => None,
    };
    let lan = nics.iter().filter(|n| is_lan(n)).filter_map(v4);
    let mut out: Vec<Ipv4Addr> = loopback
        .then_some(Ipv4Addr::LOCALHOST)
        .into_iter()
        .chain(lan)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Whether `ip` is this computer.
pub fn is_here(nics: &[Nic], ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    ip.is_loopback() || nics.iter().any(|n| n.ip == ip)
}

/// Looks for an engine of this computer's own, for as long as it runs.
pub async fn own(control: Control, loopback: bool, port: u16) {
    loop {
        let answering: BTreeSet<IpAddr> = {
            let engines = control.engines().into_iter().filter(|e| e.up);
            engines.filter_map(|e| Some(e.at?.ip())).collect()
        };
        let mut hosts = own_hosts(&nics(), loopback);
        hosts.retain(|h| !answering.contains(&IpAddr::V4(*h)));
        search::find(control.clone(), hosts, port).await;
        tokio::time::sleep(OWN_EVERY).await;
    }
}

/// Asks for `anyway.local`, for as long as it runs.
pub async fn by_name(control: Control) {
    loop {
        let hosts = search::well_known(DEFAULT_PORT).await;
        search::find(control.clone(), hosts, DEFAULT_PORT).await;
        tokio::time::sleep(NAME_EVERY).await;
    }
}

/// Where a device DNS-SD found is connected to over TCP: every host that claims its name (which
/// of them it is, each says itself), at its first address each.
fn ways(r: &DeviceRecord) -> Vec<SocketAddr> {
    let hosts = r.hosts().into_iter().map(str::to_string);
    let one = |host: String| {
        let c = r.pick_host(&host).ok()?;
        (c.transport == Transport::Tcp).then(|| SocketAddr::new(c.address, c.port))
    };
    hosts.filter_map(one).collect()
}

/// Whether its announcement says that it is an Anyway device.
fn is_anyway(r: &DeviceRecord) -> bool {
    r.ways().iter().any(|w| w.txt().anyway().is_some())
}

/// Browses by DNS-SD for as long as it runs.
pub async fn by_dns_sd(control: Control) {
    loop {
        // Started off the runtime's threads: it opens a socket and a thread of its own.
        let engine =
            tokio::task::spawn_blocking(|| AnywayEngine::start(MdnsConfig::default())).await;
        if let Ok(Ok(engine)) = engine {
            browse(&control, &engine).await;
            // Its end waits for its thread: off the runtime's too.
            let _ = tokio::task::spawn_blocking(move || drop(engine)).await;
        }
        tokio::time::sleep(BROWSE_AGAIN).await;
    }
}

async fn browse(control: &Control, engine: &AnywayEngine) {
    let mut options = BrowseOptions::default();
    options.types = vec![Transport::Tcp];
    options.limits.max_devices = DEVICES_MOST;
    let mut browser = DeviceBrowser::start(engine, options);
    let mut held: BTreeMap<String, DeviceRecord> = BTreeMap::new();
    let mut again = tokio::time::interval(SAY_EVERY);
    again.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            event = browser.next() => match event {
                Ok(DeviceEvent::Found(r) | DeviceEvent::Updated(r)) => {
                    let name = r.instance().to_string();
                    let new = held.insert(name, r.clone());
                    if is_anyway(&r) != new.is_some_and(|r| is_anyway(&r)) {
                        control.hears_anyway(anyways(&held));
                    }
                    say(control, &r);
                }
                Ok(DeviceEvent::Lost { instance }) => {
                    held.remove(&instance);
                }
                Ok(_) => {}
                Err(_) => return,
            },
            _ = again.tick() => {
                control.hears_anyway(anyways(&held));
                for r in held.values() {
                    say(control, r);
                }
            }
        }
    }
}

fn anyways(held: &BTreeMap<String, DeviceRecord>) -> BTreeSet<String> {
    let anyway = held.values().filter(|r| is_anyway(r));
    anyway.flat_map(ways).map(|at| at.to_string()).collect()
}

fn say(control: &Control, r: &DeviceRecord) {
    for at in ways(r) {
        control.found_nearby(&at.ip().to_string(), at.port(), r.instance().to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nic(name: &str, ip: &str, prefix: u8) -> Nic {
        Nic {
            name: name.into(),
            ip: ip.parse().unwrap(),
            prefix,
            index: Some(3),
            up: true,
            p2p: false,
        }
    }

    #[test]
    fn a_computers_networks_count_whatever_their_interfaces_are_called() {
        for name in [
            "enp5s0",
            "wlp3s0",
            "eth0",
            "eno1",
            "Ethernet",
            "Wi-Fi",
            "WLAN",
            "Drahtlos 2",
            "en0",
            "bridge0",
        ] {
            let r = reach_of(&[nic(name, "192.0.2.5", 24)], false);
            assert!(r.takes_found("192.0.2.9:65000".parse().unwrap()), "{name}");
            assert!(!r.takes_found("198.51.100.9:65000".parse().unwrap()));
            assert!(!r.takes_found("127.0.0.1:65000".parse().unwrap()));
        }
    }

    #[test]
    fn a_tunnel_and_what_is_down_do_not_count() {
        let mut p2p = nic("something", "192.0.2.5", 24);
        p2p.p2p = true;
        let mut down = nic("eth0", "192.0.2.5", 24);
        down.up = false;
        let tunnels = [
            "tun0",
            "wg0",
            "utun4",
            "tailscale0",
            "Tailscale",
            "ZeroTier One",
        ];
        let tunnels = tunnels.map(|n| nic(n, "192.0.2.5", 24));
        for n in tunnels
            .into_iter()
            .chain([p2p, down, nic("lo", "127.0.0.1", 8)])
        {
            assert_eq!(reach_of(std::slice::from_ref(&n), false).own, [], "{n:?}");
            assert_eq!(own_hosts(&[n], false), [Ipv4Addr::LOCALHOST; 0]);
        }
    }

    #[test]
    fn a_link_local_address_is_no_network() {
        let at = |host: u128| IpAddr::V6((0xfe80_u128 << 112 | host).into());
        let link = Nic {
            ip: at(5),
            ..nic("eth0", "192.0.2.5", 64)
        };
        let there = SocketAddr::new(at(9), 65_000);
        // The only one: this computer is on no network.
        let r = reach_of(std::slice::from_ref(&link), false);
        assert_eq!(r.own, []);
        assert!(!r.takes_found(there));
        // Beside others: those count.
        let global = nic("eth0", "2001:db8:5::5", 64);
        let r = reach_of(&[link, nic("eth0", "192.0.2.5", 24), global], false);
        assert_eq!(r.own.len(), 2);
        assert!(!r.takes_found(there));
        assert!(r.takes_found("192.0.2.9:65000".parse().unwrap()));
        assert!(r.takes_found("[2001:db8:5::9]:65000".parse().unwrap()));
    }

    #[test]
    fn this_computers_own_engine_is_looked_for_at_each_address_and_at_loopback_when_asked() {
        let all = [
            nic("lo", "127.0.0.1", 8),
            nic("eth0", "192.0.2.5", 24),
            nic("eth0", "fe80::5", 64),
        ];
        let own = Ipv4Addr::new(192, 0, 2, 5);
        assert_eq!(own_hosts(&all, false), [own]);
        assert_eq!(own_hosts(&all, true), [Ipv4Addr::LOCALHOST, own]);
        assert!(is_here(&all, "192.0.2.5".parse().unwrap()));
        assert!(is_here(&all, "127.0.0.1".parse().unwrap()));
        assert!(!is_here(&all, "192.0.2.6".parse().unwrap()));
    }
}
