// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Finding engines with no Bonjour (a network that does not carry multicast to the phone, as
//! many Wi-Fi networks do not): the name `anyway.local` by the system's resolver (the engine
//! that claims it, where mDNS works), then each address of the phone's own /24 tried on the
//! AES70 port, [`AT_ONCE`] at a time. What answers as an engine is mirrored, and from it the
//! devices it found.
//!
//! **A search finds, it does not choose.** What it finds is held to the rule for what an
//! engine lists ([`crate::control`]): only on one of the phone's own subnets, and never saved.
//! After a restart the same engines are there again when they are found anew on that network
//! (by a search, by Bonjour, or in another engine's list); one the person wants kept, on any
//! network, they add by its address or pair with.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use crate::control::{answers_as_engine, key, Control};

/// The name an engine claims on the network (Route docs/aes70.md, "anyway.local").
pub const WELL_KNOWN: &str = "anyway.local";

/// How long the name may take to resolve.
pub const NAME_WAIT: Duration = Duration::from_secs(2);

/// How long one address may take to answer.
pub const TRY_WAIT: Duration = Duration::from_millis(600);

/// How long what takes a connection may take to connect again, and then to say it is an engine.
pub const ENGINE_WAIT: Duration = Duration::from_secs(2);

/// The most addresses tried at once.
pub const AT_ONCE: usize = 32;

/// The addresses tried from `own`, an address of the phone's on a network whose netmask is
/// `netmask`: the rest of that subnet (cut to `own`'s /24 when it is wider; not the subnet's own
/// nor its broadcast address), nearest first. None unless `own` is a private (RFC 1918)
/// address: a carrier's or a public network is never swept.
pub fn targets(own: Ipv4Addr, netmask: Ipv4Addr) -> Vec<Ipv4Addr> {
    if !own.is_private() {
        return Vec::new();
    }
    let mask = u32::from(netmask) | 0xffff_ff00;
    let net = u32::from(own) & mask;
    let last = net | !mask;
    let me = u32::from(own);
    let mut out: Vec<Ipv4Addr> = (net + 1..last)
        .filter(|&h| h != me)
        .map(Ipv4Addr::from)
        .collect();
    out.sort_by_key(|x| u32::from(*x).abs_diff(me));
    out
}

/// The phone's own network, of `interfaces` (name, address, netmask): Wi-Fi (`en0`) first,
/// then a wired adapter (another `en`), each only with an address another device can share.
/// Never the cellular data link (`pdp_ip`), whose network is the carrier's.
pub fn lan(interfaces: &[(String, Ipv4Addr, Ipv4Addr)]) -> Option<(Ipv4Addr, Ipv4Addr)> {
    let usable = |a: &Ipv4Addr| !(a.is_loopback() || a.is_link_local() || a.is_unspecified());
    let named = |want: &dyn Fn(&str) -> bool| {
        interfaces
            .iter()
            .find(|(n, a, _)| want(n) && usable(a))
            .map(|(_, a, m)| (*a, *m))
    };
    named(&|n| n == "en0").or_else(|| {
        named(&|n| {
            n.strip_prefix("en")
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        })
    })
}

/// Whether an interface of this name is the phone's own network's: Wi-Fi or a wired adapter
/// (`en` and a number), never the cellular data link (`pdp_ip`) or a tunnel.
fn is_lan(name: &str) -> bool {
    name.strip_prefix("en")
        .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}

/// The subnets the phone is on, of `interfaces` (name, address, netmask; IPv4 and IPv6): each
/// address of a Wi-Fi or wired interface with its prefix length. Never the cellular link's,
/// whose subnet is the carrier's. What `anyway_route::core::reach::Reach::own` takes: a
/// public address is connected to only on one of these. Nor fe80::/64, which every interface has
/// (the system's list names it with Anyway Base 0.1.0-beta.15 and later).
pub fn own_subnets(interfaces: &[(String, IpAddr, IpAddr)]) -> Vec<(IpAddr, u8)> {
    let ones = |mask: &IpAddr| match mask {
        IpAddr::V4(m) => u32::from(*m).leading_ones() as u8,
        IpAddr::V6(m) => u128::from(*m).leading_ones() as u8,
    };
    interfaces
        .iter()
        .filter(|(n, a, _)| is_lan(n) && !a.is_loopback() && !a.is_unspecified())
        .filter(|(_, a, _)| !matches!(a, IpAddr::V6(v6) if v6.is_unicast_link_local()))
        .map(|(_, a, m)| (*a, ones(m)))
        .collect()
}

/// The interface indexes of the phone's own interfaces, of `interfaces` (name, index): Wi-Fi
/// or wired, as [`own_subnets`] has it. The only zones a found link-local IPv6 address may
/// name (`Reach::zones`).
pub fn own_zones(interfaces: &[(String, Option<u32>)]) -> Vec<u32> {
    let mut zones: Vec<u32> = interfaces
        .iter()
        .filter(|(n, _)| is_lan(n))
        .filter_map(|(_, i)| *i)
        .filter(|i| *i != 0)
        .collect();
    zones.sort_unstable();
    zones.dedup();
    zones
}

/// Each of `hosts` that takes a connection on `port` within [`TRY_WAIT`], [`AT_ONCE`] at a
/// time, handed to `found` as it does; ends when all that `found` started has. `may` is asked
/// for each right before it is connected to.
pub async fn sweep<F: Future<Output = ()> + Send>(
    hosts: Vec<Ipv4Addr>,
    port: u16,
    may: impl Fn(Ipv4Addr) -> bool + Send + Sync + 'static,
    found: impl Fn(Ipv4Addr) -> F + Send + Sync + 'static,
) {
    let (may, found) = (std::sync::Arc::new(may), std::sync::Arc::new(found));
    let room = std::sync::Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
    let mut tries = tokio::task::JoinSet::new();
    for host in hosts {
        let Ok(permit) = room.clone().acquire_owned().await else {
            break;
        };
        let (may, found) = (may.clone(), found.clone());
        tries.spawn(async move {
            if !may(host) {
                return;
            }
            let open =
                tokio::time::timeout(TRY_WAIT, tokio::net::TcpStream::connect((host, port))).await;
            if let Ok(Ok(stream)) = open {
                drop(stream);
                found(host).await;
            }
            drop(permit);
        });
    }
    while tries.join_next().await.is_some() {}
}

/// Tries `hosts` on `port` and mirrors each that answers as an Anyway engine, as a device
/// found ([`Control::found_nearby`]). A host the rule for found devices refuses is not
/// connected to at all, by the network the phone is on as its turn comes: [`WELL_KNOWN`] is a
/// name, and DNS may answer it with anything.
pub async fn find(control: Control, hosts: Vec<Ipv4Addr>, port: u16) {
    let asks = control.clone();
    let may = move |h: Ipv4Addr| asks.reach().takes_found(SocketAddr::from((h, port)));
    let again = may.clone();
    sweep(hosts, port, may, move |h| {
        let (control, may) = (control.clone(), again.clone());
        async move {
            let host = h.to_string();
            if may(h) && answers_as_engine(&key(&host, port), ENGINE_WAIT).await {
                control.found_nearby(&host, port, String::new());
            }
        }
    })
    .await;
}

/// The IPv4 addresses `anyway.local` resolves to by the system's resolver, within
/// [`NAME_WAIT`]; none when it does not.
pub async fn well_known(port: u16) -> Vec<Ipv4Addr> {
    let lookup = tokio::net::lookup_host((WELL_KNOWN, port));
    match tokio::time::timeout(NAME_WAIT, lookup).await {
        Ok(Ok(addrs)) => addrs
            .filter_map(|a| match a.ip() {
                std::net::IpAddr::V4(v4) => Some(v4),
                std::net::IpAddr::V6(_) => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_zones_are_those_of_wifi_and_wired_interfaces_only() {
        let all = [
            ("en0".to_string(), Some(12)),
            ("en0".to_string(), Some(12)),
            ("en3".to_string(), Some(15)),
            ("pdp_ip0".to_string(), Some(4)),
            ("utun2".to_string(), Some(31)),
            ("lo0".to_string(), Some(1)),
            ("en9".to_string(), None),
        ];
        assert_eq!(super::own_zones(&all), [12, 15]);
    }

    #[test]
    fn the_phones_subnets_are_its_wifi_and_wired_ones_never_the_carriers() {
        let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
        let all = [
            ("lo0".to_string(), ip("127.0.0.1"), ip("255.0.0.0")),
            (
                "pdp_ip0".to_string(),
                ip("198.18.200.7"),
                ip("255.255.255.252"),
            ),
            (
                "pdp_ip0".to_string(),
                ip("2001:500:9::7"),
                ip("ffff:ffff:ffff:ffff::"),
            ),
            ("en0".to_string(), ip("198.18.4.77"), ip("255.255.254.0")),
            (
                "en0".to_string(),
                ip("2001:500:2::77"),
                ip("ffff:ffff:ffff:ffff::"),
            ),
            // Every interface has one: no network of the phone's.
            (
                "en0".to_string(),
                std::net::Ipv6Addr::from(0xfe80_u128 << 112 | 7).into(),
                ip("ffff:ffff:ffff:ffff::"),
            ),
            ("en2".to_string(), ip("203.0.113.2"), ip("255.255.255.0")),
            (
                "utun3".to_string(),
                ip("198.51.100.9"),
                ip("255.255.255.255"),
            ),
            ("ens".to_string(), ip("198.18.9.9"), ip("255.255.255.0")),
        ];
        assert_eq!(
            super::own_subnets(&all),
            [
                (ip("198.18.4.77"), 23),
                (ip("2001:500:2::77"), 64),
                (ip("203.0.113.2"), 24)
            ]
        );
    }

    use super::*;

    const SLASH_24: Ipv4Addr = Ipv4Addr::new(255, 255, 255, 0);

    #[test]
    fn only_a_private_network_is_swept() {
        // 192.0.2.0/24 is documentation space, not RFC 1918: a carrier's or a public network
        // looks the same to the phone, and is never swept.
        assert!(targets(Ipv4Addr::new(192, 0, 2, 10), SLASH_24).is_empty());
        assert!(
            targets(Ipv4Addr::new(100, 64, 0, 10), SLASH_24).is_empty(),
            "carrier-grade NAT"
        );
        assert!(!targets(Ipv4Addr::new(10, 1, 2, 3), SLASH_24).is_empty());
        assert!(!targets(Ipv4Addr::new(172, 16, 0, 5), SLASH_24).is_empty());
    }

    #[test]
    fn a_narrower_netmask_is_kept_and_a_wider_one_is_cut_to_a_24() {
        let t = targets(
            Ipv4Addr::new(10, 77, 7, 70),
            Ipv4Addr::new(255, 255, 255, 192),
        );
        // 10.77.7.64/26: .65 to .126, less the phone's own.
        assert_eq!(t.len(), 61);
        assert!(
            t.iter().all(|a| (65..=126).contains(&a.octets()[3])),
            "{t:?}"
        );
        let wide = targets(Ipv4Addr::new(10, 0, 3, 9), Ipv4Addr::new(255, 255, 0, 0));
        assert_eq!(wide.len(), 253);
        assert!(wide.iter().all(|a| a.octets()[..3] == [10, 0, 3]));
    }

    #[test]
    fn the_sweep_is_from_wifi_or_ethernet_never_cellular() {
        let up = |n: &str, a: [u8; 4]| (n.to_string(), Ipv4Addr::from(a), SLASH_24);
        let cell_first = [up("pdp_ip0", [10, 20, 30, 40]), up("en0", [10, 77, 1, 20])];
        assert_eq!(
            lan(&cell_first),
            Some((Ipv4Addr::new(10, 77, 1, 20), SLASH_24))
        );
        let wired = [up("pdp_ip0", [10, 20, 30, 40]), up("en5", [172, 20, 5, 20])];
        assert_eq!(
            lan(&wired).map(|l| l.0),
            Some(Ipv4Addr::new(172, 20, 5, 20))
        );
        let cell_only = [up("pdp_ip0", [10, 20, 30, 40]), up("lo0", [127, 0, 0, 1])];
        assert_eq!(lan(&cell_only), None);
        let link_local = [up("en0", [169, 254, 3, 4])];
        assert_eq!(lan(&link_local), None);
    }

    #[test]
    fn the_rest_of_the_phones_24_is_tried_nearest_first() {
        let t = targets(Ipv4Addr::new(172, 20, 5, 10), SLASH_24);
        assert_eq!(t.len(), 253);
        assert!(
            !t.contains(&Ipv4Addr::new(172, 20, 5, 10)),
            "not the phone's own"
        );
        assert!(!t.contains(&Ipv4Addr::new(172, 20, 5, 0)));
        assert!(!t.contains(&Ipv4Addr::new(172, 20, 5, 255)));
        assert_eq!(
            &t[..2],
            [Ipv4Addr::new(172, 20, 5, 9), Ipv4Addr::new(172, 20, 5, 11)]
        );
        assert!(t.iter().all(|a| a.octets()[..3] == [172, 20, 5]));
    }

    #[test]
    fn no_addresses_from_one_no_other_device_shares() {
        assert!(targets(Ipv4Addr::LOCALHOST, SLASH_24).is_empty());
        assert!(targets(Ipv4Addr::new(169, 254, 1, 2), SLASH_24).is_empty());
        assert!(targets(Ipv4Addr::UNSPECIFIED, SLASH_24).is_empty());
    }

    #[test]
    fn only_what_answers_is_found() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .await
                .unwrap();
            let port = listener.local_addr().unwrap().port();
            let got = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let into = got.clone();
            sweep(
                vec![Ipv4Addr::new(127, 0, 0, 1), Ipv4Addr::new(192, 0, 2, 1)],
                port,
                |_| true,
                move |h| {
                    into.lock().unwrap().push(h);
                    std::future::ready(())
                },
            )
            .await;
            assert_eq!(*got.lock().unwrap(), [Ipv4Addr::LOCALHOST]);
        });
    }
}
