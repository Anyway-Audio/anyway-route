// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The switch and the facts of the newest version, as a plain AES70 controller uses them.

use super::super::versions::{self, step};
use super::*;
use crate::versions::{Asks, Newest, Versions};
use anyway_control_device::model::{oca_boolean_actuator as ba, oca_string_sensor as ss};

#[test]
fn a_controller_reads_what_is_known_and_switches_the_question_off() {
    let d = Dir::new("versions");
    let core = open(&d);
    let pinned = |pinned| Versions::start(Asks::Yes, None, pinned, "sudo apt".into(), 0, 0);
    lock(&core).set_versions(pinned(false));
    let Face { mut device, .. } = build(core.clone(), Arc::new(|| (5, 5_000)));
    let objects = versions::build(&mut device, &core).expect("there is room");
    let mut p = Peer::connect(&mut device);
    let (switch, facts) = (objects.switch.ono(), objects.facts.ono());
    let get = |p: &mut Peer, dev: &mut Device| -> (bool, String) {
        let (on,): (bool,) = p.call(dev, switch, ba::GET_SETTING, &()).unwrap();
        let (text,): (String,) = p.call(dev, facts, ss::GET_READING, &()).unwrap();
        (on, text)
    };
    let first = (true, "look=on\nasks=yes\nupdate=sudo apt".to_string());
    assert_eq!(get(&mut p, &mut device), first);

    let () = p
        .call(&mut device, switch, ba::SET_SETTING, &(false,))
        .unwrap();
    let was = step(&mut device, objects, &core, true);
    assert!(!was && !lock(&core).versions().switch().on);
    assert!(get(&mut p, &mut device).1.starts_with("look=off"));

    // Another engine's press, and an answer, reach the controller by the next look.
    lock(&core).versions_mut().set(true);
    let answer = Newest {
        version: "0.1.0".into(),
        day: 7,
        by: [3; 16],
    };
    lock(&core).versions_mut().answered(answer, 0, 0);
    assert!(step(&mut device, objects, &core, was));
    let (on, text) = get(&mut p, &mut device);
    assert!(on && text.contains("newest=0.1.0\nday=7\nupdate"), "{text}");

    // Pinned: the press is undone.
    lock(&core).set_versions(pinned(true));
    let () = p
        .call(&mut device, switch, ba::SET_SETTING, &(false,))
        .unwrap();
    assert!(step(&mut device, objects, &core, true));
    assert!(get(&mut p, &mut device).0);
}
