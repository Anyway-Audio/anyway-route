// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The other network as this computer sees it: its port there, and the streams announced there.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr};

use anyway_route_core::join::words::cannot_cross;
use anyway_route_core::join::{Port, StreamFacts};
use anyway_stream::browse::{Browser, Lookup, SessionKey, StreamEvent};
use anyway_stream::foot::Foot;
use anyway_stream::net::{self, LinkKind};
use anyway_stream::passed_on::is_passed_on;
use anyway_stream::proto::sdp::{RefClock, StreamInfo};

use super::names::Devices;

/// The most streams kept of the other network.
const MOST: usize = 2048;

/// A foot's subnet as it is kept and shown: "192.0.2.0/24".
pub fn subnet(foot: &Foot) -> String {
    let mask = u32::from(foot.netmask);
    let net = Ipv4Addr::from(u32::from(foot.address) & mask);
    format!("{net}/{}", mask.count_ones())
}

/// Every address of this computer but the loopback's.
fn feet() -> Vec<Foot> {
    let all = net::interfaces().into_iter();
    let all = all.filter(|(_, a)| !a.is_loopback());
    all.filter_map(|(_, a)| Foot::at(a).ok()).collect()
}

/// Why `foot` cannot be joined to the network at `home`; None: it can.
pub fn why_not(home: Option<&Foot>, foot: &Foot) -> Option<String> {
    let Some(home) = home else {
        return Some("The engine’s own network port is away".into());
    };
    if home.index == foot.index {
        return Some("The engine is on this port".into());
    }
    if home.same_subnet(foot) {
        let net = subnet(foot);
        return Some(format!(
            "Both networks use {net}. One of them has to change"
        ));
    }
    match foot.link_kind() {
        LinkKind::Wired => None,
        LinkKind::Wireless => Some("Wi-Fi cannot pass the clock on: a cable is needed".into()),
        _ => Some("Not known to be a wired network port".into()),
    }
}

/// The ports of this computer that are not the engine's.
pub fn ports(home: Ipv4Addr) -> Vec<Port> {
    let feet = feet();
    let at_home = feet.iter().find(|f| f.address == home);
    let others = feet.iter().filter(|f| f.address != home);
    others
        .map(|f| Port {
            address: f.address.to_string(),
            name: f.name.clone(),
            subnet: subnet(f),
            why: why_not(at_home, f).unwrap_or_default(),
        })
        .collect()
}

/// Where the port of a join is now.
#[derive(Debug)]
pub enum Found {
    Foot(Foot),
    /// The interface is there, in this subnet.
    Elsewhere(String),
    Nowhere,
}

/// Finds the port: on the interface it was, or, when that one is in no such subnet, on another (the cables
/// were swapped). Only a hint: whether it is the network is seen there.
pub fn find(home: Ipv4Addr, name: &str, net: &str) -> Found {
    let feet = feet();
    let of = |f: &&Foot| f.address != home && subnet(f) == net;
    let same = feet.iter().filter(of).find(|f| f.name == name);
    if let Some(foot) = same.or_else(|| feet.iter().find(of)) {
        return Found::Foot(foot.clone());
    }
    match feet.iter().find(|f| f.address != home && f.name == name) {
        Some(moved) => Found::Elsewhere(subnet(moved)),
        None => Found::Nowhere,
    }
}

/// A stream announced in the other network.
#[derive(Clone, Debug)]
pub struct Heard {
    pub stream: StreamInfo,
    /// The address of the device that offers it.
    pub from: Ipv4Addr,
    /// Why it cannot be brought over.
    pub why: Option<&'static str>,
}

/// The streams announced in the other network, in lists of their own.
pub struct Streams {
    browser: Browser,
    /// None: multicast DNS could not be opened a second time there, and devices are known by address.
    devices: Option<Devices>,
    foot: Foot,
    events: Vec<StreamEvent>,
    heard: BTreeMap<String, Heard>,
}

fn timed_by_ptp(stream: &StreamInfo) -> bool {
    matches!(
        stream.ref_clock,
        RefClock::Ptp { .. } | RefClock::PtpTraceable
    )
}

impl Streams {
    pub fn start(foot: &Foot) -> std::io::Result<Streams> {
        Ok(Streams {
            browser: Browser::start(foot.address, &Lookup::Multicast)?,
            devices: Devices::start(foot).ok(),
            foot: foot.clone(),
            events: Vec::new(),
            heard: BTreeMap::new(),
        })
    }

    pub fn is_on(&self, foot: &Foot) -> bool {
        self.foot.address == foot.address && self.foot.index == foot.index
    }

    /// Waits up to 50 ms, and takes in what was announced.
    pub fn poll(&mut self) {
        if let Some(devices) = &mut self.devices {
            devices.poll();
        }
        // An error is said to have waited as well; what it is about comes again.
        let _ = self.browser.poll(&mut self.events);
        for event in std::mem::take(&mut self.events) {
            match event {
                StreamEvent::Found {
                    stream, from, key, ..
                } => self.found(stream, from, &key),
                StreamEvent::Lost { key, .. } => {
                    let its = format!("{key} #");
                    self.heard.retain(|k, _| !k.starts_with(&its));
                }
                _ => {}
            }
        }
    }

    fn found(&mut self, stream: StreamInfo, from: IpAddr, key: &SessionKey) {
        // A device of this network, speaking for itself. This computer's own, and one beyond the
        // subnet, are no streams of it.
        let IpAddr::V4(from) = from else { return };
        if !self.foot.holds(from) || from == self.foot.address {
            return;
        }
        if key.announced_by_another().is_some() {
            return;
        }
        let sdp = self.browser.description_of(key).unwrap_or_default();
        let why = cannot_cross(stream.sample_rate, timed_by_ptp(&stream), is_passed_on(sdp));
        // The streams of one session are told apart by where they go.
        let of = format!("{key} #{}:{}", stream.destination, stream.port);
        let heard = Heard { stream, from, why };
        // A session with one stream that is described anew takes its own place, also at a new address.
        let its = format!("{key} #");
        let version = heard.stream.session_version;
        self.heard
            .retain(|k, h| !k.starts_with(&its) || h.stream.session_version == version);
        if self.heard.len() < MOST || self.heard.contains_key(&of) {
            self.heard.insert(of, heard);
        }
    }

    pub fn get(&self, key: &str) -> Option<&Heard> {
        self.heard.get(key)
    }

    pub fn all(&self) -> impl Iterator<Item = (&String, &Heard)> {
        self.heard.iter()
    }

    /// Where the devices are that announce something.
    fn from(&self) -> BTreeSet<Ipv4Addr> {
        self.heard.values().map(|h| h.from).collect()
    }

    pub fn senders(&self) -> usize {
        self.from().len()
    }

    /// How many devices are known: those, and the ones that announce a name.
    pub fn devices(&self) -> usize {
        let mut all = self.from();
        all.extend(self.devices.iter().flat_map(Devices::addresses));
        all.len()
    }

    /// The name of the device at `address`, where it announces one.
    pub fn device(&self, address: Ipv4Addr) -> Option<&str> {
        self.devices.as_ref()?.name(address)
    }

    pub fn facts(&self) -> Vec<StreamFacts> {
        let mut all: Vec<StreamFacts> = self
            .heard
            .iter()
            .map(|(key, h)| StreamFacts {
                key: key.clone(),
                name: h.stream.name.clone(),
                from: h.from.to_string(),
                channels: h.stream.channels,
                why: h.why.unwrap_or_default().into(),
            })
            .collect();
        all.sort_by(|a, b| (&a.from, &a.name, &a.key).cmp(&(&b.from, &b.name, &b.key)));
        // One that is announced both ways, over SAP and by RAVENNA's listing, is one.
        let mut seen = BTreeSet::new();
        all.retain(|f| {
            let s = self.heard.get(&f.key).map(|h| &h.stream);
            s.is_none_or(|s| seen.insert((s.origin, s.session_id, s.destination, s.port)))
        });
        all
    }
}
