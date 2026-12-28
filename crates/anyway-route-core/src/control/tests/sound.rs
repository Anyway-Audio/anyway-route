// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The delay of a route, a send's address and its silent channels, and Identify, as a controller sets
//! and reads them.

use super::*;
use crate::send_state::Announced;
use anyway_control_face::numbers::device as d;
use anyway_control_face::wire::LatencyEntry;

fn latencies(p: &mut Peer, dev: &mut Device, x: u32) -> Vec<(u32, u8, u32)> {
    let all: (Vec<LatencyEntry>,) = p.call(dev, x, d::GET_LATENCIES, &()).unwrap();
    let all = all.0.into_iter();
    all.map(|l| (l.endpoint, l.kind, l.us)).collect()
}

#[test]
fn a_delay_is_chosen_kept_over_a_restart_and_automatic_again() {
    let dir = Dir::new("sound-delay");
    let core = open(&dir);
    let (mut dev, t, x, mut p, _h) = rig(&core);
    let ep = endpoint("Desk", &[(1, 1)], 0);
    add(&mut p, &mut dev, t, &ep, EpState::Running).unwrap();
    let before = saved(&dir);
    assert_eq!(latencies(&mut p, &mut dev, x), []);
    let mut set = |id: u32, us: u32| p.call(&mut dev, x, d::SET_LINK_OFFSET, &(id, us));

    // Outside what can be chosen, or of nothing: refused, and nothing changed.
    let out = Err::<(), _>(OcaStatus::ParameterOutOfRange);
    for (id, us) in [(1, 999), (1, 250_001), (1, 1), (9, 5_000)] {
        assert_eq!(set(id, us), out, "{id} {us}");
    }
    assert_eq!(saved(&dir), before);

    let () = set(1, 20_500).unwrap();
    // What plays is not joined anew for it.
    lock(&core).take_actions();
    let () = set(1, 7_000).unwrap();
    assert_eq!(lock(&core).take_actions(), []);
    assert_eq!(lock(&core).delays(), [(1, 7_000)].into());
    assert_eq!(latencies(&mut p, &mut dev, x), [(1, 1, 7_000)]);
    drop(core);

    // The program starts again.
    let core = open(&dir);
    let (mut dev, _t, x, mut p, _h) = rig(&core);
    assert_eq!(lock(&core).delays(), [(1, 7_000)].into());
    assert_eq!(latencies(&mut p, &mut dev, x), [(1, 1, 7_000)]);
    let () = p
        .call(&mut dev, x, d::SET_LINK_OFFSET, &(1u32, 0u32))
        .unwrap();
    assert_eq!(latencies(&mut p, &mut dev, x), []);
    // And the file is one that an older engine reads.
    assert_eq!(saved(&dir), before);
    assert_eq!(saved(&dir).file_version(), before.file_version());
}

fn move_send(p: &mut Peer, dev: &mut Device, t: u32, text: &str) -> Result<(), OcaStatus> {
    let data = (1u32, text.as_bytes().to_vec());
    p.call(dev, t, mta::SET_ENDPOINT_ADAPTATION_DATA, &data)
}

#[test]
fn a_sends_address_is_chosen_and_refused_where_it_is_taken() {
    let d = Dir::new("sound-address");
    let core = open_sending(&d);
    let (mut dev, t, _x, mut p, _h) = rig(&core);
    for name in ["Stage mix", "Desk"] {
        let ep = send_ep(name, &[1, 2]);
        add(&mut p, &mut dev, t, &ep, EpState::Running).unwrap();
    }
    let session = saved(&d).sends[0].session_id;
    let other = saved(&d).sends[1].group;
    let to = |at: &str| format!("anyway-route-send 1\nname: Stage mix\n{at}");

    move_send(&mut p, &mut dev, t, &to("group: 239.69.200.7:5004\n")).unwrap();
    let s = saved(&d).sends[0].clone();
    assert_eq!(
        (s.group, s.port, s.session_id),
        ("239.69.200.7".parse().unwrap(), 5004, session)
    );
    move_send(&mut p, &mut dev, t, &to("port: 5010\n")).unwrap();
    assert_eq!(saved(&d).sends[0].port, 5010);
    let before = saved(&d);

    // Another of ours, a group or port no send may have, a name not its own: refused, nothing changed.
    let range = Err(OcaStatus::ParameterOutOfRange);
    for (at, is) in [
        (to(&format!("group: {other}:5004\n")), range),
        (to("group: 224.0.1.129:5004\n"), range),
        (to("port: 319\n"), range),
        (
            "anyway-route-send 1\nname: Desk\nport: 5020\n".into(),
            Err(OcaStatus::ParameterError),
        ),
    ] {
        assert_eq!(move_send(&mut p, &mut dev, t, &at), is, "{at}");
    }
    // Another device announces a stream there.
    let taken = Announced {
        key: "sap other".into(),
        session_id: 4242,
        group: "239.69.200.9".parse().unwrap(),
        port: 5004,
    };
    lock(&core).send_announced(3, 3_000, taken);
    let at = to("group: 239.69.200.9:5004\n");
    assert_eq!(
        move_send(&mut p, &mut dev, t, &at),
        Err(OcaStatus::InvalidRequest)
    );
    assert_eq!(saved(&d), before);
}

#[test]
fn a_channel_taken_out_of_a_send_leaves_the_others_at_their_numbers() {
    let d = Dir::new("sound-gap");
    let core = open_sending(&d);
    let (mut dev, t, _x, mut p, _h) = rig(&core);
    add(
        &mut p,
        &mut dev,
        t,
        &send_ep("Stage mix", &[3, 4, 5, 6]),
        EpState::Running,
    )
    .unwrap();
    let ports = |n: u16| OcaMultiMap(vec![(n, input(n + 2))]);
    let change = |p: &mut Peer, dev: &mut Device, set: OcaMultiMap<u16, OcaPortID>, clear| {
        let r = dev.tree().children(dev.root().ono()).iter().copied();
        let r: Vec<u32> = r.collect();
        let ono = r
            .into_iter()
            .find(|&o| dev.tree().role(o) == Some(anyway_control_face::numbers::roles::ROUTES));
        let inputs = (1u32, set, clear);
        p.call(
            dev,
            ono.unwrap(),
            anyway_control_face::numbers::routes::CHANGE_ENDPOINT_CHANNEL_MAP,
            &inputs,
        )
    };
    let none = OcaMultiMap(Vec::new());
    // Channel 2 out: 1, 3 and 4 stay where they are.
    let () = change(&mut p, &mut dev, none.clone(), ports(2)).unwrap();
    assert_eq!(saved(&d).sends[0].sources, [3, 0, 5, 6]);
    assert_eq!(saved(&d).file_version(), crate::patch::CHOICES_VERSION);
    let map = &get_endpoints(&mut p, &mut dev, t)[0].channel_map;
    assert_eq!(map.0.iter().map(|(c, _)| *c).collect::<Vec<_>>(), [1, 3, 4]);
    // The last out makes it shorter; and the gap before it with it.
    let () = change(&mut p, &mut dev, none.clone(), ports(4)).unwrap();
    assert_eq!(saved(&d).sends[0].sources, [3, 0, 5]);
    let () = change(&mut p, &mut dev, none.clone(), ports(3)).unwrap();
    assert_eq!(saved(&d).sends[0].sources, [3]);
    // Back in: at its number.
    let () = change(&mut p, &mut dev, ports(3), none.clone()).unwrap();
    assert_eq!(saved(&d).sends[0].sources, [3, 0, 5]);
    // Not all of them.
    let before = saved(&d);
    let all = OcaMultiMap(vec![(1, input(3)), (3, input(5))]);
    assert!(change(&mut p, &mut dev, none, all).is_err());
    assert_eq!(saved(&d), before);
    drop(core);
    // Kept over a restart.
    let core = open(&d);
    assert_eq!(lock(&core).patch().sends[0].sources, [3, 0, 5]);
}

/// A plain AES70 client switches Identify on; the core is told; it ends by itself after 10 s, and a
/// controller that switches it off ends it at once.
#[test]
fn identify_is_a_standard_object_that_ends_after_ten_seconds() {
    use anyway_control_device::model::oca_identification_actuator as ia;
    let d = Dir::new("sound-identify");
    let core = open(&d);
    let Face {
        mut device,
        objects,
        ..
    } = build(core.clone(), Arc::new(|| (5, 5_000)));
    let mut p = Peer::connect(&mut device);
    let identify = objects.identify.expect("a computer shows itself");
    assert_eq!(
        identify.ono(),
        anyway_control_face::numbers::objects::IDENTIFY
    );
    let active = |p: &mut Peer, dev: &mut Device| -> bool {
        let (on,): (bool,) = p.call(dev, identify.ono(), ia::GET_ACTIVE, &()).unwrap();
        on
    };
    let mut since = None;
    let mut look = |dev: &mut Device, now: u64| {
        super::super::sound::identify_step(dev, identify, &core, now, &mut since);
    };

    assert!(!active(&mut p, &mut device));
    look(&mut device, 1_000);
    assert!(!lock(&core).identifying());
    let () = p
        .call(&mut device, identify.ono(), ia::SET_ACTIVE, &(true,))
        .unwrap();
    look(&mut device, 2_000);
    assert!(lock(&core).identifying());
    look(&mut device, 11_999);
    assert!(active(&mut p, &mut device) && lock(&core).identifying());
    look(&mut device, 12_000);
    assert!(!active(&mut p, &mut device) && !lock(&core).identifying());

    // Switched on again, and off by the controller.
    let () = p
        .call(&mut device, identify.ono(), ia::SET_ACTIVE, &(true,))
        .unwrap();
    look(&mut device, 13_000);
    assert!(lock(&core).identifying());
    let () = p
        .call(&mut device, identify.ono(), ia::SET_ACTIVE, &(false,))
        .unwrap();
    look(&mut device, 14_000);
    assert!(!lock(&core).identifying());
    // The ten seconds are counted from the switching on: the old start is forgotten.
    let () = p
        .call(&mut device, identify.ono(), ia::SET_ACTIVE, &(true,))
        .unwrap();
    look(&mut device, 20_000);
    look(&mut device, 29_000);
    assert!(lock(&core).identifying());
}

/// What the Label says, and that a tone is for outputs with no route at all.
#[test]
fn identify_says_what_shows_and_a_tone_keeps_off_every_routed_output() {
    let d = Dir::new("sound-identify-label");
    let core = open(&d);
    let (mut dev, t, x, mut p, h) = rig(&core);
    assert_eq!(lock(&core).identify_label(), "Tone");
    let (all, routed) = (lock(&core).unrouted_outputs(4), 4);
    assert_eq!(all, [0, 1, 2, 3]);
    let ep = endpoint("Desk", &[(1, 1), (2, 3)], 0);
    add(&mut p, &mut dev, t, &ep, EpState::Running).unwrap();
    let _ = (x, h, routed);
    // A route to output 1 and 3 takes them out, whether it is on or not.
    assert_eq!(lock(&core).unrouted_outputs(4), [1, 3]);
    lock(&core).set_shows_screen(true);
    assert_eq!(lock(&core).identify_label(), "Screen");
}
