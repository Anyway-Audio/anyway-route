// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The orders and the facts of two networks joined, as a plain AES70 controller uses them.

use super::super::join::{self, step};
use super::*;
use crate::join::{Facts, Order};
use anyway_control_device::model::{oca_string_actuator as sa, oca_string_sensor as ss};

#[test]
fn a_controller_orders_and_reads_the_facts() {
    let d = Dir::new("join");
    let core = open(&d);
    let Face { mut device, .. } = build(core.clone(), Arc::new(|| (5, 5_000)));
    let objects = join::build(&mut device).expect("there is room");
    let mut p = Peer::connect(&mut device);
    let (order, facts) = (objects.order.ono(), objects.facts.ono());
    let set = |p: &mut Peer, dev: &mut Device, text: &str| {
        let () = p
            .call(dev, order, sa::SET_SETTING, &(text.to_string(),))
            .unwrap();
    };
    let get = |p: &mut Peer, dev: &mut Device| -> String {
        let (text,): (String,) = p.call(dev, facts, ss::GET_READING, &()).unwrap();
        text
    };
    step(&mut device, objects, &core);
    assert_eq!(get(&mut p, &mut device), "", "nobody asked");

    // A program that gave no folder joins nothing, and says so.
    set(&mut p, &mut device, "{\"n\":1,\"do\":\"ports\"}");
    step(&mut device, objects, &core);
    let text = get(&mut p, &mut device);
    assert!(text.contains("\"n\":1,\"ok\":false"), "{text}");
    assert!(!lock(&core).join().is_wanted());

    lock(&core).join_mut().open(d.0.clone(), [3; 16], true);
    set(&mut p, &mut device, "{\"n\":2,\"do\":\"ports\"}");
    step(&mut device, objects, &core);
    let orders = lock(&core).join_mut().take_orders();
    assert!(orders.len() == 1 && orders[0].n == 2 && orders[0].order == Order::Ports);
    // It is taken once.
    step(&mut device, objects, &core);
    assert!(lock(&core).join_mut().take_orders().is_empty());

    let known = Facts {
        computer: "Rack Pi".into(),
        ..Facts::default()
    };
    lock(&core).join_mut().set_facts(&known);
    step(&mut device, objects, &core);
    assert_eq!(get(&mut p, &mut device), known.to_text());
}
