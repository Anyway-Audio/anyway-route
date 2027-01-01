// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the devices of the other network are called: the names they announce there by DNS-SD, as AES70
//! devices (every Anyway engine is one) and as Dante devices. It only asks and listens: nothing of this
//! computer is announced there.

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr};

use anyway_dns::browser::{BrowseEvent, ServiceInfo};
use anyway_dns::driver::{BrowseHandle, InterfaceChoice, Mdns, MdnsConfig};
use anyway_dns::sd::ServiceType;
use anyway_stream::foot::Foot;

/// The services that are named like their device.
const SERVICES: [&str; 3] = ["_oca._tcp", "_ocaws._tcp", "_netaudio-arc._udp"];
/// The most kept.
const MOST: usize = 2048;

/// The names of the other network's devices, by what they announce.
pub struct Devices {
    browse: BrowseHandle,
    foot: Foot,
    /// By the announcement's full name: the device's, and where it is.
    held: BTreeMap<String, (String, Vec<Ipv4Addr>)>,
    /// Kept to the last: its thread ends with it.
    mdns: Mdns,
}

impl Devices {
    pub fn start(foot: &Foot) -> io::Result<Devices> {
        let mut config = MdnsConfig::default();
        config.interfaces = InterfaceChoice::Addresses(vec![foot.address]);
        let mdns = Mdns::start(config)?;
        let types = SERVICES.iter();
        let types = types.filter_map(|s| ServiceType::new(s, "local").ok());
        let browse = mdns
            .browse(types.collect())
            .map_err(|e| io::Error::other(e.to_string()))?;
        Ok(Devices {
            browse,
            foot: foot.clone(),
            held: BTreeMap::new(),
            mdns,
        })
    }

    /// Takes in what was announced; it does not wait.
    pub fn poll(&mut self) {
        while let Some(event) = self.browse.next_event() {
            match event {
                BrowseEvent::Found(s) | BrowseEvent::Updated(s) => self.found(&s),
                BrowseEvent::Lost { name, .. } => {
                    self.held.remove(&name.to_string());
                }
                _ => {}
            }
        }
    }

    fn found(&mut self, s: &ServiceInfo) {
        let at = s.addresses.iter().filter_map(|a| match a {
            IpAddr::V4(a) if self.foot.holds(*a) && *a != self.foot.address => Some(*a),
            _ => None,
        });
        let at: Vec<Ipv4Addr> = at.collect();
        let key = s.name.to_string();
        let name: String = s.instance.chars().filter(|c| !c.is_control()).collect();
        if at.is_empty() || name.is_empty() {
            self.held.remove(&key);
        } else if self.held.len() < MOST || self.held.contains_key(&key) {
            self.held.insert(key, (name, at));
        }
    }

    /// The name of the device at `address`.
    pub fn name(&self, address: Ipv4Addr) -> Option<&str> {
        let mut all = self.held.values();
        let found = all.find(|(_, at)| at.contains(&address));
        found.map(|(name, _)| name.as_str())
    }

    /// Where the devices with a name are.
    pub fn addresses(&self) -> impl Iterator<Item = Ipv4Addr> + '_ {
        self.held.values().filter_map(|(_, at)| at.first().copied())
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        self.mdns.shutdown();
    }
}
