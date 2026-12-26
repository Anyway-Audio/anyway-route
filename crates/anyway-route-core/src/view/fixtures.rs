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

/// `d` sees stream `name` (2 channels, at 239.69.0.50:5004) from `host`.
pub(crate) fn seeing(mut d: Device, name: &str, host: &str) -> Device {
    d.streams_seen.push(seen(name, "239.69.0.50:5004", 2, host));
    d
}

/// An AES70 device that is no engine, at `id` (`host:port`), named `name`.
pub(crate) fn aes70(id: &str, name: &str) -> Device {
    Device {
        id: id.to_string(),
        reachable: true,
        engine: Some(false),
        name: name.to_string(),
        ..Device::default()
    }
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

/// view.test.mjs's `network()`: Studio Mac (served), Desk PC, Kitchen (one output, HDMI), and
/// Amp, an AES70 device that is no engine and is out of reach.
pub(crate) fn network() -> [Device; 4] {
    let mut a = with(
        engine("ws://192.0.2.10:8080/", "Studio Mac"),
        vec![send(1, "Studio Mac", &[1, 2]), sub(2, "Desk PC", stereo())],
    );
    a.states = vec![StateEntry {
        flags: 16,
        ..state(2, 3, "Desk PC")
    }];
    a.send_states = vec![send_state(1, 1, "Studio Mac", "239.69.0.10:5004")];
    a.streams_seen = vec![
        seen("Desk PC", "239.69.0.11:5004", 2, "192.0.2.11"),
        StreamSeenEntry {
            own: true,
            ..seen("Studio Mac", "239.69.0.10:5004", 2, "192.0.2.10")
        },
        seen("Mono mic", "239.69.0.20:5004", 1, "192.0.2.20"),
    ];
    let mut b = with(
        engine("ws://192.0.2.11:8080/", "Desk PC"),
        vec![
            send(1, "Desk PC", &[1, 2]),
            sub(3, "Studio Mac", vec![to_output(2, 1)]),
            sub(4, "Gone away", vec![to_output(1, 2)]),
        ],
    );
    b.states = vec![state(3, 3, "Studio Mac"), state(4, 1, "Gone away")];
    b.send_states = vec![send_state(1, 1, "Desk PC", "239.69.0.11:5004")];
    let c = with_ports(
        engine("ws://192.0.2.12:8080/", "Kitchen"),
        vec![out_named(1, "HDMI")],
    );
    let mut amp = aes70("ws://192.0.2.30:80/", "Amp");
    amp.reachable = false;
    [a, b, c, amp]
}

/// An engine `id` named `name` that sends 2 channels (send 1, inputs 1 and 2), named as it,
/// to `destination`.
pub(crate) fn sender(id: &str, name: &str, destination: &str) -> Device {
    let mut d = with(engine(id, name), vec![send(1, name, &[1, 2])]);
    d.send_states = vec![send_state(1, 1, name, destination)];
    d
}

/// Console (`c`) and Stagebox A (`s`) each send 2 channels; Console plays Stagebox A.
pub(crate) fn two_engines_one_route() -> Vec<Device> {
    vec![
        playing_on(
            sender("c", "Console", "239.0.0.2:5004"),
            2,
            "Stagebox A",
            stereo(),
            3,
        ),
        sender("s", "Stagebox A", "239.0.0.1:5004"),
    ]
}

/// Console plays Stagebox A, with no sound arriving.
pub(crate) fn one_route_without_sound() -> Vec<Device> {
    vec![
        playing_on(engine("c", "Console"), 2, "Stagebox A", stereo(), 1),
        sender("s", "Stagebox A", "239.0.0.1:5004"),
    ]
}

/// Console at "FOH Booth" plays Stagebox A, at "Stage".
pub(crate) fn located_console_and_stagebox() -> Vec<Device> {
    vec![
        located(
            playing_on(engine("c", "Console"), 2, "Stagebox A", stereo(), 3),
            "FOH Booth",
        ),
        located(sender("s", "Stagebox A", "239.0.0.1:5004"), "Stage"),
    ]
}

/// Stagebox A → Console; Laptop → nothing; Console → House amp.
pub(crate) fn chain() -> Vec<Device> {
    vec![
        sender("s", "Stagebox A", "239.0.0.1:5004"),
        sender("l", "Laptop", "239.0.0.3:5004"),
        playing_on(
            sender("c", "Console", "239.0.0.2:5004"),
            2,
            "Stagebox A",
            stereo(),
            3,
        ),
        playing_on(engine("h", "House amp"), 2, "Console", stereo(), 3),
    ]
}

/// Stagebox A (`s`), sending 2 channels (send 1, inputs 1 and 2) to 239.0.0.1:5004.
pub(crate) fn stagebox() -> Device {
    sender("s", "Stagebox A", "239.0.0.1:5004")
}

/// The destination of the first send of `ds` that has a state.
pub(crate) fn dest(ds: &[Device]) -> String {
    ds.iter()
        .flat_map(|d| &d.send_states)
        .map(|s| s.destination.clone())
        .next()
        .expect("a send")
}

/// `devices` and their matrix, as the page draws it.
pub(crate) fn drawn(devices: Vec<Device>) -> (crate::view::matrix::Matrix, Vec<Device>) {
    let m = crate::view::matrix::matrix(&devices, &Default::default());
    (m, devices)
}

/// ports(), with three outputs.
pub(crate) fn three_outputs() -> Vec<OcaPort> {
    vec![out(1), out(2), out(3), inp(1), inp(2)]
}

/// Stagebox A's channel 1 → Console (`c`) out 3 and House amp (`h`) out 1, both playing.
pub(crate) fn stagebox_to_console_and_amp() -> (crate::view::matrix::Matrix, Vec<Device>) {
    drawn(vec![
        stagebox(),
        playing_on(
            with_ports(engine("c", "Console"), three_outputs()),
            5,
            "Stagebox A",
            vec![to_output(1, 3)],
            3,
        ),
        playing_on(
            engine("h", "House amp"),
            2,
            "Stagebox A",
            vec![to_output(1, 1)],
            3,
        ),
    ])
}

/// Stagebox A's send turned off; Console plays its channel 1 on out 1, no sound arriving.
pub(crate) fn send_turned_off_receive_without_sound() -> (crate::view::matrix::Matrix, Vec<Device>)
{
    let mut s = stagebox();
    s.send_states[0].fine = 0;
    drawn(vec![
        s,
        playing_on(
            engine("c", "Console"),
            2,
            "Stagebox A",
            vec![to_output(1, 1)],
            1,
        ),
    ])
}

/// Stagebox A → Console out 1, Console out of reach.
pub(crate) fn route_into_unreachable_console() -> (crate::view::matrix::Matrix, Vec<Device>) {
    let mut c = playing_on(
        engine("c", "Console"),
        2,
        "Stagebox A",
        vec![to_output(1, 1)],
        3,
    );
    c.reachable = false;
    drawn(vec![stagebox(), c])
}

/// Two engines named Stagebox A, sending to 239.0.0.1:5004 and 239.0.0.2:5004; Console plays
/// one on out 1 with no description to say which.
pub(crate) fn two_streams_named_stagebox_a() -> (crate::view::matrix::Matrix, Vec<Device>) {
    drawn(vec![
        sender("s2", "Stagebox A", "239.0.0.2:5004"),
        sender("s1", "Stagebox A", "239.0.0.1:5004"),
        playing_on(
            engine("c", "Console"),
            2,
            "Stagebox A",
            vec![to_output(1, 1)],
            3,
        ),
    ])
}

/// Console plays Stagebox A on out 1, a stream it sees from 192.0.2.20 (no engine).
pub(crate) fn seen_stagebox_to_console() -> (crate::view::matrix::Matrix, Vec<Device>) {
    let mut c = playing_on(
        engine("c", "Console"),
        2,
        "Stagebox A",
        vec![to_output(1, 1)],
        3,
    );
    c.streams_seen = vec![seen("Stagebox A", "239.0.0.1:5004", 2, "192.0.2.20")];
    drawn(vec![c])
}

/// Console's send 1 channel 1 → Console out 1.
pub(crate) fn loopback_console() -> (crate::view::matrix::Matrix, Vec<Device>) {
    drawn(vec![playing_on(
        sender("c", "Console", "239.0.0.2:5004"),
        2,
        "Console",
        vec![to_output(1, 1)],
        3,
    )])
}

/// Laptop (`l`, a virtual card) kept a route of Stagebox A's channel 1 on out 3; it has 2
/// outputs now.
pub(crate) fn route_on_missing_output() -> (crate::view::matrix::Matrix, Vec<Device>) {
    drawn(vec![
        stagebox(),
        card(
            playing_on(
                engine("l", "Laptop"),
                2,
                "Stagebox A",
                vec![to_output(1, 3)],
                3,
            ),
            true,
        ),
    ])
}

/// Stagebox A sending, Console playing nothing.
pub(crate) fn stagebox_unrouted() -> (crate::view::matrix::Matrix, Vec<Device>) {
    drawn(vec![stagebox(), engine("c", "Console")])
}

/// Stagebox A at "Stage" sends channels 1-8 → Console at "FOH Booth" outs 1-8, by location.
pub(crate) fn located_stage_to_foh() -> (crate::view::matrix::Matrix, Vec<Device>) {
    let eight: Vec<u16> = (1..=8).collect();
    let mut s = with(
        with_ports(
            engine("s", "Stagebox A"),
            eight.iter().map(|&i| inp(i)).collect(),
        ),
        vec![send(1, "Stagebox A", &eight)],
    );
    s.send_states = vec![send_state(1, 1, "Stagebox A", "239.0.0.1:5004")];
    let c = playing_on(
        with_ports(
            engine("c", "Console"),
            eight.iter().map(|&i| out(i)).collect(),
        ),
        2,
        "Stagebox A",
        eight.iter().map(|&i| to_output(i, i)).collect(),
        3,
    );
    let ds = vec![located(s, "Stage"), located(c, "FOH Booth")];
    let m = crate::view::matrix::matrix(
        &ds,
        &crate::view::matrix::MatrixOptions {
            by_location: true,
            ..Default::default()
        },
    );
    (m, ds)
}

/// Stagebox A → Console (playing) and → House amp (no sound); Laptop → Console (playing).
pub(crate) fn one_good_one_bad_receive() -> (crate::view::matrix::Matrix, Vec<Device>) {
    let c = playing_on(
        playing_on(
            engine("c", "Console"),
            2,
            "Stagebox A",
            vec![to_output(1, 1)],
            3,
        ),
        3,
        "Laptop",
        vec![to_output(1, 2)],
        3,
    );
    drawn(vec![
        stagebox(),
        sender("l", "Laptop", "239.0.0.3:5004"),
        c,
        playing_on(
            engine("h", "House amp"),
            2,
            "Stagebox A",
            vec![to_output(1, 1)],
            1,
        ),
    ])
}

/// Stagebox A → Console; Console → House amp (and Laptop, connected to nothing).
pub(crate) fn chain_with_routes() -> (crate::view::matrix::Matrix, Vec<Device>) {
    drawn(chain())
}

/// The key of the row of the stream named `name` (as shown), channel `ch`.
pub(crate) fn row_of(m: &crate::view::matrix::Matrix, name: &str, ch: u16) -> String {
    m.sends
        .iter()
        .flat_map(|l| &l.devices)
        .flat_map(|d| &d.groups)
        .filter(|g| g.name == name)
        .flat_map(|g| &g.channels)
        .find(|c| c.n == ch)
        .map(|c| c.key.clone())
        .expect("a row")
}

/// Console's (`c`) first subscription.
pub(crate) fn sub_id(ds: &[Device]) -> u32 {
    let c = ds.iter().find(|d| d.id == "c").expect("Console");
    subscriptions_of(c)[0].id
}

/// The first send's destination of device `id`.
pub(crate) fn dest_of(ds: &[Device], id: &str) -> String {
    ds.iter()
        .find(|d| d.id == id)
        .and_then(|d| d.send_states.first())
        .map(|s| s.destination.clone())
        .expect("a send")
}

/// An engine `id` named `name`, its inputs and outputs named as given (1-based).
fn named_ports(id: &str, name: &str, inputs: &[&str], outputs: &[&str]) -> Device {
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
fn sending(mut d: Device, name: &str, n: u16, destination: &str) -> Device {
    let inputs: Vec<u16> = (1..=n).collect();
    d.endpoints
        .get_or_insert_with(Vec::new)
        .push(send(1, name, &inputs));
    d.send_states = vec![send_state(1, 1, name, destination)];
    d
}

/// A locked follower clock.
fn locked_clock() -> DeviceClockEntry {
    DeviceClockEntry {
        clock: anyway_control_face::wire::ClockEntry {
            role: clock_role::FOLLOWING,
            locked: true,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The mockups' sample system, grouped by location and by channel kind: Stagebox A (`s`, at
/// Stage), Console (`c`, at FOH Booth / Rack B), Laptop (`l`, a virtual card, at FOH Booth),
/// Amp rack (`amp`) and Lobby speaker (`lobby`), both at House. Console mix to Amp rack has no
/// sound arriving, and Amp rack holds a warn alert about it; every other receive plays.
pub(crate) fn mockup_system() -> (crate::view::matrix::Matrix, Vec<Device>) {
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
    let m = crate::view::matrix::matrix(
        &ds,
        &crate::view::matrix::MatrixOptions {
            by_location: true,
            split_kind: true,
            home: None,
        },
    );
    (m, ds)
}

/// An engine with a virtual card (`App`, two outputs) whose computer has the Speakers, a USB
/// device in state `usb` and a television; it plays Stagebox A's (two channels) first on
/// Speakers 1 and its second on USB 2.
pub(crate) fn with_outputs(id: &str, usb: u8) -> Device {
    let group = |first, kind, name: &str, now: &str, state| OutputGroupEntry {
        first,
        channels: 2,
        kind,
        name: name.into(),
        now: now.into(),
        state,
        next: if kind == 1 { "TV" } else { "" }.into(),
        next_id: if kind == 1 { "id tv" } else { "" }.into(),
    };
    let map = vec![to_output(1, 257), to_output(2, 514)];
    let mut d = with(engine(id, "Booth Mac"), vec![sub(1, "Stagebox A", map)]);
    d.states = vec![state(1, 3, "Stagebox A")];
    let named = [
        (513, "USB 1"),
        (514, "USB 2"),
        (769, "Lobby"),
        (770, "TV 2"),
    ];
    let mut ports = vec![out(1), out(2)];
    ports.push(out_named(257, "Speakers 1"));
    ports.push(out_named(258, "Speakers 2"));
    ports.extend(named.map(|(i, name)| out_named(i, name)));
    d.output_groups = vec![
        group(1, 0, "App", "", 1),
        group(257, 1, "Speakers", "Laptop", 1),
        group(513, 2, "USB", "", usb),
        group(769, 2, "TV", "", 0),
    ];
    card(with_ports(d, ports), true)
}
