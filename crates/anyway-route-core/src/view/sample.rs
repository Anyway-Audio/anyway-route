// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The mockups' sample system, for tests and for the app's sample view (feature `phone`):
//! generic names, addresses from 239.0.0.0/8. The page's build has none of it.

use anyway_control_device::model::OcaPort;

#[cfg(feature = "phone")]
use super::matrix::ListenOptions;
#[cfg(feature = "phone")]
use super::status::{Status, StatusKind};
use super::*;

/// The mockups' sample system: Stagebox A (`s`, at Stage), Console (`c`, at FOH Booth /
/// Rack B), Laptop (`l`, a virtual card, at FOH Booth), Amp rack (`amp`) and Lobby speaker
/// (`lobby`), both at House. Console mix to Amp rack has no sound arriving, and Amp rack
/// holds a warn alert about it; every other receive plays. And the phone's ears: Listen Left
/// plays Stage 1-8 channel 8, Listen Right Console mix channel 2, both playing. All follow one
/// clock that is no device here.
#[cfg(feature = "phone")]
pub fn mockup_devices() -> (Vec<Device>, ListenOptions) {
    use anyway_control_face::numbers::clock_known as known;
    let mut devices = mockup_engines();
    for (d, off) in devices
        .iter_mut()
        .zip([8_100, -12_300, 41_200, 9_800, -640])
    {
        let Some(c) = &mut d.clock else { continue };
        let c = &mut c.clock;
        c.known = known::LEADER_IDENTITY | known::LEADER_QUALITY | known::OFFSET;
        c.leader_identity = "00-00-5E-FF-FE-00-53-01".into();
        (c.leader_priority1, c.leader_class) = (128, 6);
        (c.leader_accuracy, c.leader_variance) = (0x21, 0x4e5d);
        c.offset_ns = off;
    }
    (devices, mockup_listen())
}

/// The mockups' sample system's devices (see [`mockup_devices`]), without the phone's ears.
pub fn mockup_engines() -> Vec<Device> {
    let eight: Vec<u16> = (1..=8).collect();
    let mut s = sending(
        named_ports(
            "s",
            "Stagebox A",
            &[
                "Kick", "Snare", "Hat", "Bass DI", "Guitar", "Keys L", "Keys R", "Vox",
            ],
            &["Wedge 1", "Wedge 2"],
        ),
        "Stage 1-8",
        8,
        "239.0.0.1:5004",
    );
    s = playing_on(
        s,
        2,
        "Console mix",
        vec![to_output(3, 1), to_output(4, 2)],
        3,
    );
    let ins: Vec<String> = eight.iter().map(|i| format!("In {i}")).collect();
    let ins: Vec<&str> = ins.iter().map(String::as_str).collect();
    let c = playing_on(
        sending(
            named_ports(
                "c",
                "Console",
                &["Main L", "Main R", "Wedge 1", "Wedge 2"],
                &ins,
            ),
            "Console mix",
            4,
            "239.0.0.2:5004",
        ),
        2,
        "Stage 1-8",
        (1..=6).map(|i| to_output(i, i)).collect(),
        3,
    );
    let l = playing_on(
        playing_on(
            sending(
                named_ports(
                    "l",
                    "Laptop",
                    &["Play L", "Play R"],
                    &["Rec 1", "Rec 2", "Rec 3", "Rec 4"],
                ),
                "Laptop play",
                2,
                "239.0.0.3:5004",
            ),
            2,
            "Stage 1-8",
            vec![to_output(7, 3), to_output(8, 4)],
            3,
        ),
        3,
        "Console mix",
        vec![to_output(1, 1), to_output(2, 2)],
        3,
    );
    let mut amp = playing_on(
        playing_on(
            named_ports(
                "amp",
                "Amp rack",
                &[],
                &["Main L", "Main R", "Fill L", "Fill R"],
            ),
            2,
            "Console mix",
            vec![to_output(1, 1), to_output(2, 2)],
            1,
        ),
        3,
        "Laptop play",
        vec![to_output(1, 3), to_output(2, 4)],
        3,
    );
    amp.alerts = vec![AlertEntry {
        seq: 5,
        level: 1,
        endpoint: 2,
        since: anyway_control_face::wire::WireTime {
            seconds: 1_766_349_666,
            source: anyway_control_face::numbers::time_source::SYSTEM,
            ..Default::default()
        },
        text: "Console mix: no sound arriving".into(),
        ..Default::default()
    }];
    let lobby = playing_on(
        named_ports("lobby", "Lobby speaker", &[], &["Lobby"]),
        2,
        "Console mix",
        vec![to_output(1, 1)],
        3,
    );
    let mut ds = vec![
        located(card(s, false), "Stage"),
        located(card(c, false), "FOH Booth / Rack B"),
        located(card(l, true), "FOH Booth"),
        located(card(amp, false), "House"),
        located(card(lobby, false), "House"),
    ];
    for d in &mut ds {
        d.clock = Some(locked_clock());
    }
    ds
}

/// The phone's ears in the mockups: Listen Left plays Stage 1-8 channel 8, Listen Right
/// Console mix channel 2, both playing.
#[cfg(feature = "phone")]
fn mockup_listen() -> ListenOptions {
    let source = |name: &str, destination: &str, channel| ListenSource {
        stream: stream_key(name, destination),
        channel,
    };
    let patch = ListenPatch {
        left: Some(source("Stage 1-8", "239.0.0.1:5004", 8)),
        right: Some(source("Console mix", "239.0.0.2:5004", 2)),
    };
    let playing = Status {
        kind: StatusKind::Playing,
        words: "Playing".to_string(),
        reason: String::new(),
        heard_ms: None,
    };
    ListenOptions {
        columns: listen_columns(&patch, &[]),
        left: Some(playing.clone()),
        right: Some(playing),
        heard: Vec::new(),
    }
}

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

/// view.test.mjs's `sub(id, name, map)`.
pub(crate) fn sub(id: u32, name: &str, map: Vec<(u16, OcaPortID)>) -> OcaMediaStreamEndpoint {
    let mut e = new_subscription(name, map, 0);
    e.id_internal = id;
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

/// A send's state: fine `fine`, named `name`, sent to `destination`.
pub(crate) fn send_state(id: u32, fine: u8, name: &str, destination: &str) -> SendStateEntry {
    SendStateEntry {
        endpoint: id,
        fine,
        name: name.into(),
        destination: destination.into(),
        ..SendStateEntry::default()
    }
}

/// An engine whose info is read, with or without bit SETTABLE_PORTS (a virtual card's
/// settable ports, or a sound device's).
pub(crate) fn card(mut d: Device, settable: bool) -> Device {
    d.info = Some(DeviceInfoEntry {
        caps: if settable {
            1 << caps::SETTABLE_PORTS
        } else {
            0
        },
        ..DeviceInfoEntry::default()
    });
    d
}

/// `d` at location `role`.
pub(crate) fn located(mut d: Device, role: &str) -> Device {
    d.role = Some(role.into());
    d
}

/// `d` plays stream `name` with subscription `id` on `map`, in fine state `fine`.
pub(crate) fn playing_on(
    mut d: Device,
    id: u32,
    name: &str,
    map: Vec<(u16, OcaPortID)>,
    fine: u8,
) -> Device {
    d.endpoints
        .get_or_insert_with(Vec::new)
        .push(sub(id, name, map));
    d.states.push(state(id, fine, name));
    d
}

/// An engine `id` named `name`, its inputs and outputs named as given (1-based).
pub(crate) fn named_ports(id: &str, name: &str, inputs: &[&str], outputs: &[&str]) -> Device {
    let mut p: Vec<OcaPort> = outputs
        .iter()
        .enumerate()
        .map(|(i, n)| out_named(i as u16 + 1, n))
        .collect();
    p.extend(
        inputs
            .iter()
            .enumerate()
            .map(|(i, n)| port(OcaIODirection::Input, i as u16 + 1, n)),
    );
    with_ports(engine(id, name), p)
}

/// `d` sends `name` ("n" channels, from inputs 1 to n) to `destination`, sending.
pub(crate) fn sending(mut d: Device, name: &str, n: u16, destination: &str) -> Device {
    let inputs: Vec<u16> = (1..=n).collect();
    d.endpoints
        .get_or_insert_with(Vec::new)
        .push(send(1, name, &inputs));
    d.send_states = vec![send_state(1, 1, name, destination)];
    d
}

/// A locked follower clock.
pub(crate) fn locked_clock() -> DeviceClockEntry {
    DeviceClockEntry {
        clock: anyway_control_face::wire::ClockEntry {
            role: clock_role::FOLLOWING,
            locked: true,
            ..Default::default()
        },
        ..Default::default()
    }
}
