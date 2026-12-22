// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The fixtures every view test shares: view.test.mjs's ports, endpoints and engines.

use super::*;
use anyway_control_device::model::OcaPort;

pub(crate) fn port(dir: OcaIODirection, i: u16, role: &str) -> OcaPort {
    OcaPort {
        owner: 4096,
        id: OcaPortID {
            direction: dir,
            index: i,
        },
        role: role.to_string(),
    }
}

pub(crate) fn out(i: u16) -> OcaPort {
    port(OcaIODirection::Output, i, &format!("Out {i}"))
}

pub(crate) fn out_named(i: u16, role: &str) -> OcaPort {
    port(OcaIODirection::Output, i, role)
}

pub(crate) fn inp(i: u16) -> OcaPort {
    port(OcaIODirection::Input, i, &format!("In {i}"))
}

/// view.test.mjs's PORTS: two outputs (Speakers L and R), two inputs.
pub(crate) fn ports() -> Vec<OcaPort> {
    vec![
        out_named(1, "Speakers L"),
        out_named(2, "Speakers R"),
        inp(1),
        inp(2),
    ]
}

pub(crate) fn stereo() -> Vec<(u16, OcaPortID)> {
    vec![to_output(1, 1), to_output(2, 2)]
}

/// view.test.mjs's `sub(id, name, map)`.
pub(crate) fn sub(id: u32, name: &str, map: Vec<(u16, OcaPortID)>) -> OcaMediaStreamEndpoint {
    let mut e = new_subscription(name, map, 0);
    e.id_internal = id;
    e
}

pub(crate) fn sub_in_set(
    id: u32,
    name: &str,
    map: Vec<(u16, OcaPortID)>,
    set: u16,
) -> OcaMediaStreamEndpoint {
    let mut e = sub(id, name, map);
    e.redundant_set_id = set;
    e
}

/// view.test.mjs's `send(id, name, inputs)`.
pub(crate) fn send(id: u32, name: &str, inputs: &[u16]) -> OcaMediaStreamEndpoint {
    let mut e = new_subscription(name, Vec::new(), 0);
    e.id_internal = id;
    e.direction = OcaIODirection::Output;
    e.user_label = name.to_string();
    e.adaptation_data = Vec::new();
    e.channel_map = OcaMultiMap(
        inputs
            .iter()
            .enumerate()
            .map(|(k, &i)| from_input(k as u16 + 1, i))
            .collect(),
    );
    e
}

/// view.test.mjs's `engine(key, name, more)`: reachable, read, PORTS, no endpoints.
pub(crate) fn engine(id: &str, name: &str) -> Device {
    Device {
        id: id.to_string(),
        reachable: true,
        engine: Some(true),
        name: name.to_string(),
        ports: Some(ports()),
        endpoints: Some(Vec::new()),
        ..Device::default()
    }
}

pub(crate) fn with(mut d: Device, endpoints: Vec<OcaMediaStreamEndpoint>) -> Device {
    d.endpoints = Some(endpoints);
    d
}

pub(crate) fn with_ports(mut d: Device, ports: Vec<OcaPort>) -> Device {
    d.ports = Some(ports);
    d
}

pub(crate) fn state(id: u32, fine: u8, name: &str) -> StateEntry {
    StateEntry {
        endpoint: id,
        fine,
        name: name.to_string(),
        ..StateEntry::default()
    }
}

pub(crate) fn seen(name: &str, destination: &str, channels: u16, host: &str) -> StreamSeenEntry {
    StreamSeenEntry {
        name: name.into(),
        origin: host.into(),
        host: host.into(),
        destination: destination.into(),
        channels,
        encoding: "L24".into(),
        sample_rate: 48_000,
        packet_time_us: 1000,
        ..StreamSeenEntry::default()
    }
}
