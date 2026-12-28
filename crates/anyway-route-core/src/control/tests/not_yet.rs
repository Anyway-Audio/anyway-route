// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The members of 1.0 that the engine does not do yet: each says so, in the standard's own word, and
//! changes nothing. Whoever builds one takes its line out here.

use super::*;
use anyway_control_face::numbers::{device, engine, objects, routes as rt};

#[test]
fn what_is_not_built_yet_says_so_and_changes_nothing() {
    let d = Dir::new("not-yet");
    let core = open(&d);
    let (mut dev, t, x, mut p, h) = rig(&core);
    let ep = endpoint("Desk", &[(1, 1)], 0);
    add(&mut p, &mut dev, t, &ep, EpState::Running).unwrap();
    let before = saved(&d);
    let e = engine_ono(&h);
    let r = objects::ROUTES;

    let take = TakeEntry {
        format: FORMAT,
        number: [1; 8],
        set: [2; 16],
        ..TakeEntry::default()
    };
    let set = SetEntry {
        format: FORMAT,
        id: [1; 16],
        edit: [2; 16],
        name: "Show".into(),
        ..SetEntry::default()
    };
    let not = Err::<(), _>(OcaStatus::NotImplemented);
    assert_eq!(p.call(&mut dev, r, rt::TAKE, &(take,)), not);
    assert_eq!(p.call(&mut dev, r, rt::GET_SETS, &()), not);
    assert_eq!(p.call(&mut dev, r, rt::GET_SET, &([1u8; 16],)), not);
    assert_eq!(p.call(&mut dev, r, rt::PUT_SET, &(set,)), not);
    assert_eq!(p.call(&mut dev, r, rt::GET_PLACE, &()), not);
    assert_eq!(p.call(&mut dev, r, rt::GET_PLACE_STATE, &()), not);
    assert_eq!(p.call(&mut dev, r, rt::SET_PLACE_PLAYS, &(true,)), not);
    assert_eq!(p.call(&mut dev, x, device::GET_CHECKS, &()), not);
    assert_eq!(p.call(&mut dev, x, device::GET_REPORT, &()), not);
    let page = (0u32, 10u16);
    assert_eq!(p.call(&mut dev, e, engine::GET_CLOCKS_HEARD, &page), not);
    let delay = (1u32, 5_000u32);
    assert_eq!(p.call(&mut dev, x, dv::SET_LINK_OFFSET, &delay), not);
    // Nothing shows this computer, so there is no object that says it could.
    assert_eq!(dev.tree().role(objects::IDENTIFY), None);

    assert_eq!(saved(&d), before);
}
