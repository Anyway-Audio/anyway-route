// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the Dante devices found say of their maker, model and version, for a controller: an object of
//! AES70's own class in the root block, found by its role (as the versions'). DevicesFound has no
//! field for it.

use std::time::Duration;

use anyway_control_device::controls::StringSensor;
use anyway_control_device::{Device, Handle};
use anyway_control_net::device::DeviceHandle;

use crate::core::{lock, Shared};

use super::CoreCell;

/// An OcaStringSensor: [`crate::network::product_lines`].
pub const ROLE: &str = "Dante Devices";

/// How often it is looked at.
const LOOK: Duration = Duration::from_secs(1);

/// None: the device has no room for it.
pub(super) fn build(device: &mut Device, core: &Shared) -> Option<Handle<StringSensor>> {
    let root = device.root();
    let sensor = device.add(root, ROLE, StringSensor::new("Dante devices"));
    let sensor = sensor.ok()?;
    step(device, sensor, core);
    Some(sensor)
}

fn step(device: &mut Device, sensor: Handle<StringSensor>, core: &Shared) {
    let now = lock(core).dante_products().to_string();
    device.with(sensor, |s, cx| {
        // Raised only when it changes. It is never too long.
        let _ = s.set_reading(cx, now);
    });
}

pub(super) async fn task(handle: DeviceHandle, sensor: Handle<StringSensor>, cell: CoreCell) {
    let mut every = tokio::time::interval(LOOK);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut was = String::new();
    loop {
        every.tick().await;
        if lock(&cell.core).dante_products() == was {
            continue;
        }
        was = lock(&cell.core).dante_products().to_string();
        let core = cell.core.clone();
        let done = handle.with(move |d| step(d, sensor, &core)).await;
        if done.is_none() {
            break;
        }
    }
}
