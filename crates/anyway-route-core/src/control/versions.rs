// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Whether there is a newer version, for a controller: two objects of AES70's own classes in the
//! root block, found by their roles. They need no number of the register (as the meters).

use std::time::Duration;

use anyway_control_device::controls::{BooleanActuator, StringSensor};
use anyway_control_device::{Device, Handle};
use anyway_control_net::device::DeviceHandle;

use crate::core::{lock, Shared};

use super::CoreCell;

/// The switch "Look for new versions", an OcaBooleanActuator: one for the system.
pub const SWITCH_ROLE: &str = "Version Check";
/// What is known, an OcaStringSensor: a line for each fact ([`crate::versions::Versions::facts`]).
pub const FACTS_ROLE: &str = "Newest Version";

/// How often the two are looked at.
const LOOK: Duration = Duration::from_millis(500);

#[derive(Clone, Copy)]
pub(super) struct Objects {
    pub(super) switch: Handle<BooleanActuator>,
    pub(super) facts: Handle<StringSensor>,
    /// The switch as the objects were made.
    on: bool,
}

/// None: the device has no room for them.
pub(super) fn build(device: &mut Device, core: &Shared) -> Option<Objects> {
    let on = lock(core).versions().switch().on;
    let root = device.root();
    let switch = BooleanActuator::new("Look for new versions", on);
    let switch = device.add(root, SWITCH_ROLE, switch).ok()?;
    let facts = StringSensor::new("Newest version");
    let facts = device.add(root, FACTS_ROLE, facts).ok()?;
    let objects = Objects { switch, facts, on };
    step(device, objects, core, on);
    Some(objects)
}

/// One look, on the device's own thread: a controller's press is given to the core, and what the
/// core knows is given to the objects. `was` is the switch as the last look left it; the answer is
/// that for the next.
pub(super) fn step(device: &mut Device, objects: Objects, core: &Shared, was: bool) -> bool {
    let pressed = device.with(objects.switch, |s, _| s.get());
    let (on, facts) = {
        let mut core = lock(core);
        if pressed != was {
            // Refused on a pinned engine: the switch goes back by what follows.
            core.versions_mut().set(pressed);
        }
        (core.versions().switch().on, core.version_facts())
    };
    device.with(objects.switch, |s, cx| s.set(cx, on));
    device.with(objects.facts, |f, cx| {
        // Raised only when it changes. It is never too long.
        let _ = f.set_reading(cx, facts);
    });
    on
}

pub(super) async fn task(handle: DeviceHandle, objects: Objects, cell: CoreCell) {
    let mut every = tokio::time::interval(LOOK);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // As it was made: a press before this first look is one.
    let mut was = objects.on;
    loop {
        every.tick().await;
        let core = cell.core.clone();
        match handle.with(move |d| step(d, objects, &core, was)).await {
            Some(on) => was = on,
            None => break,
        }
    }
}
