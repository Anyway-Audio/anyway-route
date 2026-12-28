// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The delay of a route, a send's address and its silent channels, and Identify, as a controller sets
//! and reads them.

use super::*;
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
