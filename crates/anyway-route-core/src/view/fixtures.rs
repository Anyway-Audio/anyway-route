// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The fixtures every view test shares: view.test.mjs's ports, endpoints and engines.

pub(crate) use super::sample::{
    card, engine, inp, located, mockup_engines, out_named, playing_on, port, ports, send,
    send_state, state, sub, with_ports,
};
use super::*;
use anyway_control_device::model::OcaPort;

pub(crate) fn out(i: u16) -> OcaPort {
    port(OcaIODirection::Output, i, &format!("Out {i}"))
}

pub(crate) fn stereo() -> Vec<(u16, OcaPortID)> {
    vec![to_output(1, 1), to_output(2, 2)]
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

pub(crate) fn with(mut d: Device, endpoints: Vec<OcaMediaStreamEndpoint>) -> Device {
    d.endpoints = Some(endpoints);
    d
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

/// A send and a receive named right to left (Hebrew), routed: the send's channel 1 to the
/// receive's output 1, "ראשי".
#[cfg(feature = "phone")]
pub(crate) fn right_to_left_route() -> (crate::view::matrix::Matrix, Vec<Device>) {
    use crate::view::sample::{named_ports, playing_on, sending};
    let tx = sending(
        named_ports("tx", "מקור", &[], &[]),
        "שידור",
        2,
        "239.0.0.9:5004",
    );
    let rx = named_ports("rx", "מגבר", &[], &["ראשי", "צד"]);
    drawn(vec![tx, playing_on(rx, 2, "שידור", stereo(), 3)])
}

/// As [`right_to_left_route`], its ports named with bidi controls that would break out of an
/// isolate: an input "קלט" with U+202E, outputs with U+2069 and U+202E.
#[cfg(feature = "phone")]
pub(crate) fn hostile_port_route() -> (crate::view::matrix::Matrix, Vec<Device>) {
    use crate::view::sample::{named_ports, playing_on, sending};
    let tx = named_ports("tx", "מקור", &["קלט\u{202e}", "ב"], &[]);
    let tx = sending(tx, "שידור", 2, "239.0.0.9:5004");
    let rx = named_ports("rx", "מגבר", &[], &["ראשי\u{2069}\u{202e}", "צד\u{2069}"]);
    drawn(vec![tx, playing_on(rx, 2, "שידור", stereo(), 3)])
}

/// Words `s` hold no bidi control but whole isolates (U+2068 … U+2069, each closed, none closed
/// twice): nothing in them can break out and reorder the words around it.
#[cfg(feature = "phone")]
pub(crate) fn isolates_hold(s: &str) -> bool {
    let mut depth = 0i32;
    for c in s.chars() {
        match c {
            '\u{2068}' => depth += 1,
            '\u{2069}' if depth == 0 => return false,
            '\u{2069}' => depth -= 1,
            '\u{202a}'..='\u{202e}' | '\u{2066}' | '\u{2067}' => return false,
            _ => {}
        }
    }
    depth == 0
}

/// `s` names the send ("שידור") before the receive's output ("ראשי"), in its isolates whole.
#[cfg(feature = "phone")]
pub(crate) fn reads_send_first(s: &str) -> bool {
    let at = |w: &str| s.find(w);
    isolates_hold(s) && matches!((at("שידור"), at("ראשי")), (Some(a), Some(b)) if a < b)
}

/// `s` as a route's words hold each name: isolated (U+2068 … U+2069) in the apps, as it is on the
/// routing page.
pub(crate) fn iso(s: &str) -> String {
    if cfg!(feature = "phone") {
        format!("\u{2068}{s}\u{2069}")
    } else {
        s.to_string()
    }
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

/// The mockups' sample system (see [`mockup_devices`]) and its matrix, grouped by location
/// and by channel kind, without the phone's Listen columns.
pub(crate) fn mockup_system() -> (crate::view::matrix::Matrix, Vec<Device>) {
    let ds = mockup_engines();
    let m = crate::view::matrix::matrix(
        &ds,
        &crate::view::matrix::MatrixOptions {
            by_location: true,
            split_kind: true,
            home: None,
            #[cfg(feature = "phone")]
            listen: None,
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
