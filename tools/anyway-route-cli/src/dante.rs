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
//! device's identity, which its PTP clock takes). The maker, model and version have no place on
//! the wire, so they are said in the engine's history line when a device is found. Every other
//! key (`router_info`, `arcp_vers`, `arcp_min`, `channels`, `server_vers`, `cmcp_vers`,
//! `cmcp_min`, `process`) is left alone.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::Duration;

use anyway_control_discovery::net::anyway_dns::browser::{BrowseEvent, ServiceInfo};
use anyway_control_discovery::net::anyway_dns::driver::{BrowseHandle, Mdns};
use anyway_control_discovery::net::anyway_dns::sd::ServiceType;
use anyway_control_discovery::net::anyway_dns::Txt;
use anyway_route::core::network::{FoundEngine, CAP_DANTE_FOUND};
use tokio::sync::watch;

use crate::dnssd::Say;

/// Dante's own services, which every Dante device announces (their ports are Dante's, never
/// used here): arc and cmc.
pub const SERVICE: &str = "_netaudio-arc._udp";
pub const SERVICE_CMC: &str = "_netaudio-cmc._udp";

/// How often the browse's events are read.
const POLL: Duration = Duration::from_millis(500);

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
    if bytes.len() != 16 {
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
/// seen on two interfaces, or by both services, is one device.
#[derive(Clone, Debug, Default)]
pub struct Held(BTreeMap<(String, u32, bool), Seen>);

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
                self.0.insert(key, s.clone()) != Some(s)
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
        self.0
            .remove(&(instance.to_ascii_lowercase(), interface, is_cmc(service)))
            .is_some()
    }

    /// Each device once, in the order of name, with every address it is seen at (in
    /// [`best_address`]'s order); each value from the first record (by interface, arc before
    /// cmc) that has it.
    pub fn devices(&self) -> Vec<Seen> {
        let mut out: Vec<(String, Seen)> = Vec::new();
        for ((folded, _, _), s) in &self.0 {
            match out.iter_mut().find(|(f, _)| f == folded) {
                Some((_, d)) => {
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
                None => out.push((folded.clone(), s.clone())),
            }
        }
        out.into_iter()
            .map(|(_, mut d)| {
                d.addresses.sort_by_key(|a| address_rank(*a));
                d
            })
            .collect()
    }

    /// The devices as DevicesFound lists them.
    pub fn found(&self) -> Vec<FoundEngine> {
        self.devices().iter().filter_map(found).collect()
    }
}

/// The order addresses are given in: IPv4 before IPv6, a routable one before a link-local one,
/// then the lowest.
fn address_rank(a: IpAddr) -> (u8, IpAddr) {
    let rank = match a {
        IpAddr::V4(v4) if !v4.is_link_local() => 0,
        IpAddr::V4(_) => 1,
        IpAddr::V6(v6) if (v6.segments()[0] & 0xffc0) != 0xfe80 => 2,
        IpAddr::V6(_) => 3,
    };
    (rank, a)
}

/// The address a device is listed at: the first in [`address_rank`]'s order.
pub fn best_address(addresses: &[IpAddr]) -> Option<IpAddr> {
    addresses.iter().copied().min_by_key(|a| address_rank(*a))
}

/// One device as a DevicesFound entry: its name, no WebSocket URL (it has no AES70), its bare
/// address, its cmc `id=` then 8 zero bytes as its device ID (all zero without one), capability
/// bit 16. None while no address is known.
pub fn found(d: &Seen) -> Option<FoundEngine> {
    let address = best_address(&d.addresses)?;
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
    })
}

/// What is said when a Dante device is found, moves or goes.
pub fn comings_and_goings(before: &[Seen], after: &[Seen]) -> Vec<String> {
    let mut lines = Vec::new();
    let at = |d: &Seen| best_address(&d.addresses).map_or_else(String::new, |a| a.to_string());
    for d in after {
        match before.iter().find(|b| b.name.eq_ignore_ascii_case(&d.name)) {
            Some(b) if at(b) == at(d) => {}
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
        if !after.iter().any(|d| d.name.eq_ignore_ascii_case(&b.name)) {
            lines.push(format!("gone from DNS-SD: Dante device \"{}\"", b.name));
        }
    }
    lines
}

/// Starts the browse for Dante devices on `mdns`; the list goes to the receiver returned each
/// time it changes. When the browse cannot start, it is said and the sender is dropped (the
/// receiver then reads an empty list that never changes).
pub fn start(mdns: &Mdns, say: Say) -> watch::Receiver<Vec<FoundEngine>> {
    let (tx, rx) = watch::channel(Vec::new());
    match mdns.browse(vec![service_type(), cmc_type()]) {
        Ok(handle) => {
            tokio::spawn(follow(handle, tx, say));
        }
        Err(e) => say(format!("DNS-SD: not browsing for Dante devices: {e}")),
    }
    rx
}

/// Reads the browse's events every `POLL` until no one reads the list. Each change of what is
/// held is told and said.
async fn follow(handle: BrowseHandle, tx: watch::Sender<Vec<FoundEngine>>, say: Say) {
    let mut held = Held::default();
    let mut last: Vec<Seen> = Vec::new();
    while !tx.is_closed() {
        let mut changed = false;
        while let Some(event) = handle.next_event() {
            changed |= held.take(event);
        }
        if changed {
            let now = held.devices();
            for line in comings_and_goings(&last, &now) {
                say(line);
            }
            tx.send_if_modified(|list| {
                let found = held.found();
                (*list != found).then(|| *list = found).is_some()
            });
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
    /// addresses changed to documentation ones. Instance, host, address, port, TXT.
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
            [v4, ll, v6],
            "routable IPv4, link-local, then IPv6"
        );
        assert!(held.found().iter().any(|f| f.address == "192.0.2.44"));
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
