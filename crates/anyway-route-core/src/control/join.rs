// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Two networks joined by this computer, for a controller: two objects of AES70's own classes in the
//! root block, found by their roles. They need no number of the register (as the meters). A controller
//! sets an order ([`crate::join::read_order`]) and reads the facts ([`crate::join::Facts`]), among them
//! the answer under the order's number.

use std::time::Duration;

use anyway_control_device::controls::{StringActuator, StringSensor};
use anyway_control_device::{Device, Handle};
use anyway_control_net::device::DeviceHandle;

use crate::core::{lock, Shared};

use super::CoreCell;

/// What a person orders, an OcaStringActuator: empty again once it was taken.
pub const ORDER_ROLE: &str = "Networks Order";
/// What is known, an OcaStringSensor: JSON; empty until something was ordered or is joined.
pub const FACTS_ROLE: &str = "Networks";

/// How often the two are looked at.
const LOOK: Duration = Duration::from_millis(250);

#[derive(Clone, Copy)]
pub(super) struct Objects {
    pub(super) order: Handle<StringActuator>,
    pub(super) facts: Handle<StringSensor>,
}

/// None: the device has no room for them.
pub(super) fn build(device: &mut Device) -> Option<Objects> {
    let root = device.root();
    let order = StringActuator::new("Networks order", "");
    let order = device.add(root, ORDER_ROLE, order).ok()?;
    let facts = StringSensor::new("Networks");
    let facts = device.add(root, FACTS_ROLE, facts).ok()?;
    Some(Objects { order, facts })
}

/// One look, on the device's own thread.
pub(super) fn step(device: &mut Device, objects: Objects, core: &Shared) {
    let order = device.with(objects.order, |o, cx| {
        let order = o.get().to_string();
        if !order.is_empty() {
            let _ = o.set(cx, "");
        }
        order
    });
    let known = device.with(objects.facts, |f, _| f.reading().to_string());
    let facts = {
        let mut core = lock(core);
        if !order.is_empty() {
            core.join_mut().order(&order);
        }
        let facts = core.join().facts();
        (facts != known).then(|| facts.to_string())
    };
    if let Some(facts) = facts {
        device.with(objects.facts, |f, cx| {
            // It is never too long.
            let _ = f.set_reading(cx, facts);
        });
    }
}

pub(super) async fn task(handle: DeviceHandle, objects: Objects, cell: CoreCell) {
    let mut every = tokio::time::interval(LOOK);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let core = cell.core.clone();
        let done = handle.with(move |d| step(d, objects, &core)).await;
        if done.is_none() {
            break;
        }
    }
}
