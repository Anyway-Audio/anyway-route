// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Dante devices on the network, found by Dante's own DNS-SD services `_netaudio-arc._udp`
//! and `_netaudio-cmc._udp` (every Dante device announces both, with or without an AES67 flow), so
//! that the routing page can list each one by name. Browse and resolve only, with the engine's own
//! multicast DNS (anyway-dns): the engine sends nothing to a Dante device, and nothing of Dante's
//! own protocols. Each is listed in AnywayEngine's DevicesFound with capability bit 16
//! (`DANTE_FOUND`), no WebSocket URL, its bare address and, as its device ID, its cmc `id=`. See
//! docs/aes70.md, "AnywayEngine (role `Anyway Engine`)".
//!
//! The TXT keys read, as the devices announce them (Audinate firmware 4.0.2, recorded on the
//! bench): from either service `mf=` (the maker, `Audinate`) and `model=` (a model code,
//! `DIOUSBC` for an AVIO USB-C adapter, `DAO2` for an AVIO two-channel analogue output); from
//! arc `router_vers=` (the firmware's version); from cmc `id=` (16 hex digits, an EUI-64: the
//! device's identity, which its PTP clock takes). The maker, model and version have no place in
//! DevicesFound, so they are said in the engine's history line when a device is found, and by the object "Dante
//! Devices" ([`products`]). Every other
//! key (`router_info`, `arcp_vers`, `arcp_min`, `channels`, `server_vers`, `cmcp_vers`,
//! `cmcp_min`, `process`) is left alone.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use anyway_control_discovery::net::anyway_dns::browser::{BrowseEvent, ServiceInfo};
use anyway_control_discovery::net::anyway_dns::driver::{BrowseHandle, Mdns};
use anyway_control_discovery::net::anyway_dns::sd::ServiceType;
use anyway_control_discovery::net::anyway_dns::Txt;
use anyway_route::core::network::{FoundEngine, Product, CAP_DANTE_FOUND};
use anyway_route::core::profile::Profile;
use tokio::sync::watch;

use crate::dnssd::{Room, Say, BURST_MOST, BURST_QUIET};

/// Dante's own services, which every Dante device announces (their ports are Dante's, never
/// used here): arc and cmc.
pub const SERVICE: &str = "_netaudio-arc._udp";
pub const SERVICE_CMC: &str = "_netaudio-cmc._udp";

/// How many services a Dante device announces, of those browsed here.
pub const SERVICES: usize = 2;

/// How often the browse's events are read.
const POLL: Duration = Duration::from_millis(500);

/// How often they are read while they keep coming.
const BURST_READ: Duration = Duration::from_millis(10);

/// The longest TXT value kept, in characters; longer ones are cut.
const VALUE_MAX: usize = 64;

/// `_netaudio-arc._udp.local`.
pub fn service_type() -> ServiceType {
    ServiceType::new(SERVICE, "local").expect("a valid service type")
}

/// `_netaudio-cmc._udp.local`.
pub fn cmc_type() -> ServiceType {
    ServiceType::new(SERVICE_CMC, "local").expect("a valid service type")
}

/// One Dante device on one interface, as one of its services' records say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Its instance name: the device's name in Dante Controller.
    pub name: String,
    pub addresses: Vec<IpAddr>,
    /// `mf=`, the maker.
    pub maker: String,
    /// `model=`, Dante's model code.
    pub model: String,
    /// `router_vers=` (arc), its firmware's version.
    pub version: String,
    /// `id=` (cmc), its EUI-64.
    pub id: Option<[u8; 8]>,
}

/// A TXT value as text: UTF-8 (a value that is not is left out), control characters dropped,
/// at most `VALUE_MAX` characters.
fn value(txt: &Txt, key: &str) -> String {
    let Some(Some(bytes)) = txt.get(key) else {
        return String::new();
    };
    std::str::from_utf8(bytes)
        .map(|s| {
            s.chars()
                .filter(|c| !c.is_control())
                .take(VALUE_MAX)
                .collect()
        })
        .unwrap_or_default()
}

/// cmc's `id=`: exactly 16 hex digits, any case; anything else is none.
fn eui64(txt: &Txt) -> Option<[u8; 8]> {
    let Some(Some(bytes)) = txt.get("id") else {
        return None;
    };
    if bytes.len() != 16 || !bytes.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut out = [0u8; 8];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// Whether `info` is of the cmc service (else arc).
fn is_cmc(service: &ServiceType) -> bool {
    *service == cmc_type()
}

/// What one resolved instance says.
pub fn seen(info: &ServiceInfo) -> Seen {
    let cmc = is_cmc(&info.service);
    Seen {
        name: info.instance.clone(),
        addresses: info.addresses.clone(),
        maker: value(&info.txt, "mf"),
        model: value(&info.txt, "model"),
        version: if cmc {
            String::new()
        } else {
            value(&info.txt, "router_vers")
        },
        id: if cmc { eui64(&info.txt) } else { None },
    }
}

/// The Dante devices held, by instance name (ASCII case folded), interface and service: one
/// seen on two interfaces, or by both services, is one device (two of one name with different
/// cmc `id=`s are two). `near` is the engine's own interface address, which a device's addresses
/// are ranked by ([`address_rank`]).
#[derive(Clone, Debug, Default)]
pub struct Held {
    records: BTreeMap<(String, u32, bool), Seen>,
    pub near: Option<Ipv4Addr>,
}

impl Held {
    /// Takes one event of the browse. Returns whether anything held changed.
    pub fn take(&mut self, event: BrowseEvent) -> bool {
        match event {
            BrowseEvent::Found(info) | BrowseEvent::Updated(info) => {
                let key = (
                    info.instance.to_ascii_lowercase(),
                    info.interface.0,
                    is_cmc(&info.service),
                );
                let s = seen(&info);
                self.records.insert(key, s.clone()) != Some(s)
            }
            BrowseEvent::Lost {
                instance,
                interface,
                service,
                ..
            } => self.lost(&instance, interface.0, &service),
            _ => false,
        }
    }

    /// `instance` of `service` is no longer reached on `interface`. Returns whether it was held.
    pub fn lost(&mut self, instance: &str, interface: u32, service: &ServiceType) -> bool {
        self.records
            .remove(&(instance.to_ascii_lowercase(), interface, is_cmc(service)))
            .is_some()
    }

    /// Each device once, in the order of name, with every address it is seen at (in
    /// [`address_rank`]'s order, an IPv6 link-local one left out: it has no scope a browser can
    /// use); each value from the first record (by interface, arc before cmc) that has it. Records
    /// are one device by their cmc `id=` where one on that interface gives it, else by name.
    pub fn devices(&self) -> Vec<Seen> {
        // The id each (name, interface) gives, from its cmc record.
        let ids: BTreeMap<(&str, u32), [u8; 8]> = self
            .records
            .iter()
            .filter_map(|((n, i, _), s)| s.id.map(|id| ((n.as_str(), *i), id)))
            .collect();
        let mut out: BTreeMap<String, Seen> = BTreeMap::new();
        for ((folded, interface, _), s) in &self.records {
            let key = match ids.get(&(folded.as_str(), *interface)) {
                Some(id) => format!("id:{id:02x?}"),
                None => format!("name:{folded}"),
            };
            match out.get_mut(&key) {
                Some(d) => {
                    for a in &s.addresses {
                        if !d.addresses.contains(a) {
                            d.addresses.push(*a);
                        }
                    }
                    for (mine, theirs) in [
                        (&mut d.maker, &s.maker),
                        (&mut d.model, &s.model),
                        (&mut d.version, &s.version),
                    ] {
                        if mine.is_empty() {
                            mine.clone_from(theirs);
                        }
                    }
                    d.id = d.id.or(s.id);
                }
                None => {
                    out.insert(key, s.clone());
                }
            }
        }
        let mut devices: Vec<Seen> = out
            .into_values()
            .map(|mut d| {
                d.addresses.retain(|a| !is_v6_link_local(*a));
                d.addresses.sort_by_key(|a| address_rank(*a, self.near));
                d
            })
            .collect();
        devices.sort_by(|a, b| a.name.cmp(&b.name));
        devices
    }

    /// The devices as DevicesFound lists them.
    pub fn found(&self) -> Vec<FoundEngine> {
        self.devices().iter().filter_map(found).collect()
    }
}

fn is_v6_link_local(a: IpAddr) -> bool {
    matches!(a, IpAddr::V6(v6) if (v6.segments()[0] & 0xffc0) == 0xfe80)
}

/// The order addresses are given in: IPv4 before IPv6, a routable one before a link-local one;
/// among IPv4 ones, the one sharing the most leading bits with `near` (the engine's own
/// interface address: a redundant Dante device's primary address, not its secondary one, when
/// the engine is on the primary network); then the lowest.
fn address_rank(a: IpAddr, near: Option<Ipv4Addr>) -> (u8, std::cmp::Reverse<u32>, IpAddr) {
    let (rank, shared) = match a {
        IpAddr::V4(v4) => {
            let shared = near.map_or(0, |n| (u32::from(v4) ^ u32::from(n)).leading_zeros());
            (u8::from(v4.is_link_local()), shared)
        }
        IpAddr::V6(_) => (2, 0),
    };
    (rank, std::cmp::Reverse(shared), a)
}

/// The IPv4 ones of `addresses`, each once, in order.
pub fn ipv4<'a>(addresses: impl IntoIterator<Item = &'a IpAddr>) -> Vec<Ipv4Addr> {
    let v4 = addresses.into_iter().filter_map(|a| match a {
        IpAddr::V4(a) => Some(*a),
        IpAddr::V6(_) => None,
    });
    v4.collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// One device as a DevicesFound entry: its name, no WebSocket URL (it has no AES70), its bare
/// address, its cmc `id=` then 8 zero bytes as its device ID (all zero without one), capability
/// bit 16. None while no address is known.
pub fn found(d: &Seen) -> Option<FoundEngine> {
    let address = d.addresses.first()?;
    let mut aid = [0u8; 16];
    if let Some(id) = d.id {
        aid[..8].copy_from_slice(&id);
    }
    Some(FoundEngine {
        name: d.name.clone(),
        ws_url: String::new(),
        address: address.to_string(),
        aid,
        caps: CAP_DANTE_FOUND,
        addresses: ipv4(&d.addresses),
    })
}

/// What each device says of its maker, model and version, as it says it; one that says nothing is left out.
pub fn products(devices: &[Seen]) -> Vec<Product> {
    let each = devices.iter().filter_map(|d| {
        let silent = d.maker.is_empty() && d.model.is_empty() && d.version.is_empty();
        let address = d.addresses.first().filter(|_| !silent)?;
        Some(Product {
            maker: d.maker.clone(),
            model: d.model.clone(),
            version: d.version.clone(),
            address: address.to_string(),
        })
    });
    each.collect()
}

/// What is said when a Dante device is found, moves or goes.
pub fn comings_and_goings(before: &[Seen], after: &[Seen]) -> Vec<String> {
    let by_name = |list: &[Seen]| -> BTreeMap<String, String> {
        let at = |d: &Seen| d.addresses.first().map(IpAddr::to_string);
        let each = list.iter().rev();
        each.map(|d| (d.name.to_ascii_lowercase(), at(d).unwrap_or_default()))
            .collect()
    };
    let (were, are) = (by_name(before), by_name(after));
    let mut lines = Vec::new();
    let at = |d: &Seen| {
        d.addresses
            .first()
            .map_or_else(String::new, |a| a.to_string())
    };
    for d in after {
        match were.get(&d.name.to_ascii_lowercase()) {
            Some(was) if *was == at(d) => {}
            Some(_) => lines.push(format!("Dante device \"{}\" is now at {}", d.name, at(d))),
            None => {
                let what: Vec<&str> = [d.maker.as_str(), d.model.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                let mut about = what.join(" ");
                if !d.version.is_empty() {
                    if !about.is_empty() {
                        about.push_str(", ");
                    }
                    about.push_str("version ");
                    about.push_str(&d.version);
                }
                let about = if about.is_empty() {
                    String::new()
                } else {
                    format!(" ({about})")
                };
                lines.push(format!(
                    "found by DNS-SD: Dante device \"{}\"{about} at {}",
                    d.name,
                    at(d)
                ));
            }
        }
    }
    for b in before {
        if !are.contains_key(&b.name.to_ascii_lowercase()) {
            lines.push(format!("gone from DNS-SD: Dante device \"{}\"", b.name));
        }
    }
    lines
}

/// Starts the browse for Dante devices on `mdns`; the list goes to the receiver returned each
/// time it changes. When the browse cannot start, it is said and the sender is dropped (the
/// receiver then reads an empty list that never changes).
///
/// `near` is the engine's own interface address, by which a device's addresses are ranked.
/// The browse holds both services of as many devices as the engine counts
/// (`dnssd::mdns_config`), so past what it lists the engine says how many there are.
pub fn start(
    mdns: &Mdns,
    profile: Profile,
    near: Option<Ipv4Addr>,
    say: Say,
    told: impl FnMut(Vec<Product>) + Send + 'static,
) -> watch::Receiver<Vec<FoundEngine>> {
    let (tx, rx) = watch::channel(Vec::new());
    match mdns.browse(vec![service_type(), cmc_type()]) {
        Ok(handle) => {
            let room = Room::new("Dante devices", profile);
            tokio::spawn(follow(handle, room, near, (tx, told), say));
        }
        Err(e) => say(format!("DNS-SD: not browsing for Dante devices: {e}")),
    }
    rx
}

/// Reads the browse's events every `POLL` until no one reads the list. Each change of what is
/// held is told and said. When multicast DNS stops, the handle gives no more events (the same
/// as none waiting): the list is kept until the AES70 browse, which ends then, drops the
/// receiver, and this ends within one poll.
async fn follow(
    handle: BrowseHandle,
    mut room: Room,
    near: Option<Ipv4Addr>,
    (tx, mut told): (watch::Sender<Vec<FoundEngine>>, impl FnMut(Vec<Product>)),
    say: Say,
) {
    let mut held = Held {
        near,
        ..Held::default()
    };
    let mut last: Vec<Seen> = Vec::new();

    while !tx.is_closed() {
        // A burst (a site that powers up) is read as it comes and told once: the browse hands
        // over a few events at a time, so one read each POLL would take long for thousands.
        let mut changed = false;
        let since = tokio::time::Instant::now();
        let mut last_event = since;
        loop {
            // For as long as a burst may last: a flood may refill it as fast as it is read.
            while since.elapsed() < BURST_MOST {
                let Some(event) = handle.next_event() else {
                    break;
                };
                room.take(&event);
                changed |= held.take(event);
                last_event = tokio::time::Instant::now();
            }
            if !changed || last_event.elapsed() >= BURST_QUIET || since.elapsed() >= BURST_MOST {
                break;
            }
            tokio::time::sleep(BURST_READ).await;
        }
        if let Some(line) = room.said(held.records.len()) {
            say(line);
        }
        if changed {
            let now = held.devices();
            for line in crate::dnssd::said_at_once(comings_and_goings(&last, &now)) {
                say(line);
            }
            tx.send_if_modified(|list| {
                let found = held.found();
                (*list != found).then(|| *list = found).is_some()
            });
            let (were, are) = (products(&last), products(&now));
            if were != are {
                told(are);
            }
            last = now;
        }
        tokio::time::sleep(POLL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_control_discovery::net::anyway_dns::sd::IfIndex;
    use anyway_control_discovery::net::anyway_dns::Name;
    use std::net::Ipv4Addr;

    /// The `_netaudio-arc._udp` records of three Dante AVIO adapters, as recorded on the bench
    /// (Audinate firmware 4.0.2; `avahi-browse -rpt _netaudio-arc._udp`), their names and
    /// addresses changed to documentation ones.
    /// Instance, host, address, port, TXT.
    type Record = (
        &'static str,
        &'static str,
        [u8; 4],
        u16,
        &'static [&'static str],
    );

    const RECORDED: [Record; 3] = [
        (
            "AVIOAO2-0a0b0c",
            "avio-1.example",
            [192, 0, 2, 116],
            4440,
            &[
                "model=DAO2",
                "mf=Audinate",
                "router_info=DAO2",
                "router_vers=4.0.2",
                "arcp_min=0.2.4",
                "arcp_vers=2.7.41",
            ],
        ),
        (
            "AVIOUSBC-0d0e0f",
            "avio-2.example",
            [192, 0, 2, 44],
            4440,
            &[
                "model=DIOUSBC",
                "mf=Audinate",
                "router_info=DIOUSBC",
                "router_vers=4.0.2",
                "arcp_min=0.2.4",
                "arcp_vers=2.7.41",
            ],
        ),
        // Renamed in Dante Controller (its host name keeps the factory name).
        (
            "Desk left",
            "avio-3.example",
            [192, 0, 2, 26],
            4440,
            &[
                "model=DIOUSBC",
                "mf=Audinate",
                "router_info=DIOUSBC",
                "router_vers=4.0.2",
                "arcp_min=0.2.4",
                "arcp_vers=2.7.41",
            ],
        ),
    ];

    /// The `_netaudio-cmc._udp` record of the first one, likewise; its `id=` is made up (the
    /// maker's OUI kept, the device's own bytes invented).
    const RECORDED_CMC: Record = (
        "AVIOAO2-0a0b0c",
        "avio-1.example",
        [192, 0, 2, 116],
        8800,
        &[
            "model=DAO2",
            "mf=Audinate",
            "channels=0x6000004d",
            "server_vers=4.0.2",
            "cmcp_min=1.0.0",
            "cmcp_vers=1.2.0",
            "process=0",
            "id=001dc1fffe0a0b0c",
        ],
    );

    fn cmc(interface: u32) -> ServiceInfo {
        let (n, h, a, p, t) = RECORDED_CMC;
        let mut i = info(n, h, &[IpAddr::V4(Ipv4Addr::from(a))], p, t, interface);
        i.service = cmc_type();
        i
    }

    fn info(
        instance: &str,
        host: &str,
        addresses: &[IpAddr],
        port: u16,
        txt: &[&str],
        interface: u32,
    ) -> ServiceInfo {
        let name = Name::new(&format!("{instance}.{SERVICE}.local")).unwrap();
        let mut i = ServiceInfo::new(
            name,
            service_type(),
            IfIndex(interface),
            Name::new(host).unwrap(),
            port,
        );
        i.addresses = addresses.to_vec();
        i.txt = Txt::new(txt.iter().map(|s| s.as_bytes())).unwrap();
        i
    }

    fn recorded(interface: u32) -> Vec<ServiceInfo> {
        RECORDED
            .iter()
            .map(|(n, h, a, p, t)| info(n, h, &[IpAddr::V4(Ipv4Addr::from(*a))], *p, t, interface))
            .collect()
    }

    #[test]
    fn the_recorded_avios_are_read_as_they_announce_themselves() {
        let s = seen(&recorded(2)[0]);
        assert_eq!(s.name, "AVIOAO2-0a0b0c");
        assert_eq!(s.maker, "Audinate");
        assert_eq!(s.model, "DAO2");
        assert_eq!(s.version, "4.0.2");
        assert_eq!(s.addresses, [IpAddr::V4(Ipv4Addr::new(192, 0, 2, 116))]);
    }

    #[test]
    fn every_recorded_avio_is_a_device_found_with_the_dante_bit_and_its_bare_address() {
        let mut held = Held::default();
        for i in recorded(2) {
            assert!(held.take(BrowseEvent::Found(i)));
        }
        let found = held.found();
        let rows: Vec<(&str, &str, &str, u32)> = found
            .iter()
            .map(|f| {
                (
                    f.name.as_str(),
                    f.ws_url.as_str(),
                    f.address.as_str(),
                    f.caps,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("AVIOAO2-0a0b0c", "", "192.0.2.116", 1 << 16),
                ("AVIOUSBC-0d0e0f", "", "192.0.2.44", 1 << 16),
                ("Desk left", "", "192.0.2.26", 1 << 16),
            ]
        );
        assert!(found.iter().all(|f| f.aid == [0; 16]), "no device ID");
    }

    #[test]
    fn one_device_on_two_interfaces_is_listed_once_at_its_best_address() {
        let mut held = Held::default();
        let v4 = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 44));
        let ll = IpAddr::V4(Ipv4Addr::new(169, 254, 9, 9));
        let v6: IpAddr = "fe80::1".parse().unwrap();
        let t = RECORDED[1].4;
        held.take(BrowseEvent::Found(info(
            "AVIOUSBC-0d0e0f",
            "avio-2.example",
            &[v6, ll],
            4440,
            t,
            3,
        )));
        held.take(BrowseEvent::Found(info(
            "AVIOUSBC-other",
            "avio-4.example",
            &[v4],
            4440,
            t,
            2,
        )));
        held.take(BrowseEvent::Found(info(
            "aviousbc-0D0E0F",
            "avio-2.example",
            &[v4],
            4440,
            t,
            2,
        )));
        let devices = held.devices();
        assert_eq!(devices.len(), 2, "{devices:?}");
        let d = devices
            .iter()
            .find(|d| d.name.eq_ignore_ascii_case("AVIOUSBC-0d0e0f"))
            .unwrap();
        assert_eq!(
            d.addresses,
            [v4, ll],
            "routable IPv4, then link-local; an IPv6 link-local one left out"
        );
        assert!(held.found().iter().any(|f| f.address == "192.0.2.44"));
    }

    #[test]
    fn a_device_on_two_networks_is_listed_at_its_address_nearest_the_engines() {
        // A redundant device: primary 198.51.100.44, secondary 192.0.2.44 (numerically lower).
        let primary = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 44));
        let secondary = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 44));
        let t = RECORDED[1].4;
        let mut held = Held {
            near: Some(Ipv4Addr::new(198, 51, 100, 10)),
            ..Held::default()
        };
        held.take(BrowseEvent::Found(info(
            "Stage",
            "s.example",
            &[primary],
            4440,
            t,
            2,
        )));
        held.take(BrowseEvent::Found(info(
            "Stage",
            "s.example",
            &[secondary],
            4440,
            t,
            3,
        )));
        assert_eq!(held.found()[0].address, "198.51.100.44");
        held.near = None;
        assert_eq!(
            held.found()[0].address,
            "192.0.2.44",
            "with none near: the lowest"
        );
    }

    #[test]
    fn two_devices_of_one_name_with_different_ids_are_two() {
        let mut held = Held::default();
        let mut a = cmc(2);
        let mut b = cmc(3);
        b.addresses = vec![IpAddr::V4(Ipv4Addr::new(192, 0, 2, 200))];
        b.txt = Txt::new([&b"id=001dc1fffe0a0b0d"[..]]).unwrap();
        held.take(BrowseEvent::Found(a.clone()));
        held.take(BrowseEvent::Found(b));
        assert_eq!(held.found().len(), 2);
        // The same id on both interfaces: one.
        a.interface = IfIndex(3);
        let mut held2 = Held::default();
        held2.take(BrowseEvent::Found(cmc(2)));
        held2.take(BrowseEvent::Found(a));
        assert_eq!(held2.found().len(), 1);
    }

    #[test]
    fn a_device_lost_on_its_only_interface_goes_and_one_unchanged_is_no_change() {
        let mut held = Held::default();
        let [a, ..] = <[ServiceInfo; 3]>::try_from(recorded(2)).unwrap();
        assert!(held.take(BrowseEvent::Found(a.clone())));
        assert!(
            !held.take(BrowseEvent::Updated(a.clone())),
            "the same records"
        );
        assert!(held.lost(&a.instance, 2, &service_type()));
        assert!(
            !held.lost(&a.instance, 2, &service_type()),
            "not held twice"
        );
        assert!(held.found().is_empty());
    }

    #[test]
    fn a_device_with_no_address_yet_is_not_listed() {
        let d = Seen {
            name: "X".into(),
            ..Seen::default()
        };
        assert_eq!(found(&d), None);
    }

    #[test]
    fn txt_values_are_text_cut_and_cleaned_and_a_bad_one_is_left_out() {
        let long = format!("model={}", "M".repeat(200));
        let i = info(
            "X",
            "x.example",
            &[IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1))],
            4440,
            &[&long, "mf=Au\u{7}dinate"],
            1,
        );
        let s = seen(&i);
        assert_eq!(s.model.len(), VALUE_MAX);
        assert_eq!(s.maker, "Audinate");
        assert_eq!(s.version, "", "no router_vers");
        let mut bad = i.clone();
        bad.txt = Txt::new([&b"mf=\xff\xfe"[..]]).unwrap();
        assert_eq!(seen(&bad).maker, "");
    }

    #[test]
    fn what_is_said_names_the_maker_model_and_version_and_each_move_and_going() {
        let mut held = Held::default();
        for i in recorded(2) {
            held.take(BrowseEvent::Found(i));
        }
        let now = held.devices();
        let lines = comings_and_goings(&[], &now);
        assert_eq!(
            lines[0],
            "found by DNS-SD: Dante device \"AVIOAO2-0a0b0c\" (Audinate DAO2, version 4.0.2) at 192.0.2.116"
        );
        let mut moved = now.clone();
        moved[0].addresses = vec![IpAddr::V4(Ipv4Addr::new(192, 0, 2, 117))];
        assert_eq!(
            comings_and_goings(&now, &moved[..1]),
            [
                "Dante device \"AVIOAO2-0a0b0c\" is now at 192.0.2.117",
                "gone from DNS-SD: Dante device \"AVIOUSBC-0d0e0f\"",
                "gone from DNS-SD: Dante device \"Desk left\"",
            ]
        );
        let bare = Seen {
            name: "Bare".into(),
            addresses: vec![IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9))],
            ..Seen::default()
        };
        assert_eq!(
            comings_and_goings(&[], &[bare]),
            ["found by DNS-SD: Dante device \"Bare\" at 192.0.2.9"]
        );
    }

    #[test]
    fn the_cmc_record_gives_the_device_id_and_joins_the_arc_record() {
        let s = seen(&cmc(2));
        assert_eq!(s.id, Some([0x00, 0x1d, 0xc1, 0xff, 0xfe, 0x0a, 0x0b, 0x0c]));
        assert_eq!(s.version, "", "router_vers is arc's");
        let mut held = Held::default();
        assert!(held.take(BrowseEvent::Found(cmc(2))));
        // cmc alone: listed, with its id, with no version.
        let only = held.devices();
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].model, "DAO2");
        held.take(BrowseEvent::Found(recorded(2).remove(0)));
        let devices = held.devices();
        assert_eq!(devices.len(), 1, "arc and cmc are one device");
        assert_eq!(devices[0].version, "4.0.2");
        let f = held.found();
        assert_eq!(
            &f[0].aid[..8],
            &[0x00, 0x1d, 0xc1, 0xff, 0xfe, 0x0a, 0x0b, 0x0c]
        );
        assert_eq!(&f[0].aid[8..], &[0; 8]);
        // cmc lost: the device stays (arc), without the id.
        assert!(held.lost(&cmc(2).instance, 2, &cmc_type()));
        assert_eq!(held.found()[0].aid, [0; 16]);
    }

    #[test]
    fn an_id_that_is_not_16_hex_digits_is_none() {
        for bad in [
            "id=001dc1fffe0a0b0",
            "id=001dc1fffe0a0b0c0",
            "id=001dc1fffe0a0b0g",
            "id",
        ] {
            let mut i = cmc(1);
            i.txt = Txt::new([bad.as_bytes()]).unwrap();
            assert_eq!(seen(&i).id, None, "{bad}");
        }
        let mut i = cmc(1);
        i.txt = Txt::new([&b"id=001DC1FFFE0A0B0C"[..]]).unwrap();
        assert!(seen(&i).id.is_some(), "upper case");
    }
}
