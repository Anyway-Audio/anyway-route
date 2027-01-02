// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a controller sets and reads of how the engine sounds: the delay chosen for a route, a send's
//! address, a channel of a send with no input, and what shows the computer (Identify).

use anyway_control_device::controls::IdentificationActuator;
use anyway_control_device::{Device, Handle};
use anyway_control_face::{Applied, EndpointId, Latency, Refused as FaceRefused, SendAt};
use anyway_control_net::device::DeviceHandle;

use super::host::CoreCell;
use crate::core::identify::ENDS_AFTER_MS;
use crate::core::AddressTaken;
use crate::core::{lock, Core, Shared};
use crate::patch::DELAY_US;

/// The delays people chose, one for each such receiver (an automatic one is not listed), and how long
/// after its capture each send's audio leaves, while the input is open.
pub(super) fn latencies(core: &Core, f: &mut dyn FnMut(EndpointId, Latency)) {
    for (id, us) in core.delays() {
        f(EndpointId(id), Latency::LinkOffset(us));
    }
    let Some(us) = core.input_delay_us else {
        return;
    };
    for s in &core.patch().sends {
        f(EndpointId(s.id), Latency::Input(us));
    }
}

/// The delay of a received stream: 0 automatic, else microseconds.
pub(super) fn set_delay(
    core: &mut Core,
    now_ms: u64,
    unix_ms: u64,
    id: u32,
    us: u32,
    refused: &mut impl FnMut(crate::core::Refused) -> FaceRefused,
) -> Result<Applied, FaceRefused> {
    let chosen = (us != 0).then_some(us);
    if chosen.is_some_and(|us| !DELAY_US.contains(&us)) {
        return Err(FaceRefused::OutOfRange);
    }
    let set = core.set_delay(now_ms, unix_ms, id, chosen);
    set.map(|()| Applied::Done).map_err(refused)
}

/// Whether a send's address may be set ([`set_send_address`]).
pub(super) const MOVES_SENDS: bool = true;

/// The group, the port or both of a send. Its session stays.
pub(super) fn set_send_address(
    core: &mut Core,
    now_ms: u64,
    unix_ms: u64,
    id: u32,
    at: SendAt,
    refused: &mut impl FnMut(crate::core::Refused) -> FaceRefused,
) -> Result<Applied, FaceRefused> {
    match core.set_send_address(now_ms, unix_ms, id, at.group, at.port) {
        Ok(Ok(())) => Ok(Applied::Done),
        Ok(Err(AddressTaken::Ours)) => Err(FaceRefused::OutOfRange),
        Ok(Err(AddressTaken::Announced)) => Err(FaceRefused::InTheWay),
        Err(e) => Err(refused(e)),
    }
}

/// Whether a controller may leave a channel of a send without an input: silent, the others keep
/// their numbers. (A patch file may hold one already: version 7.)
pub(super) const TAKES_SEND_GAPS: bool = true;

/// What shows this computer when a controller asks for it: the Label of the Identify object.
pub(super) fn identifies(core: &Core) -> Option<String> {
    Some(core.identify_label().to_string())
}

/// How often the Identify object is looked at: a tone starts and ends within this.
pub(super) const IDENTIFY_LOOK: std::time::Duration = std::time::Duration::from_millis(200);

/// One look at the Identify object, on the device's own thread: what a controller switched on or off is
/// said to the core, and what has lasted [`ENDS_AFTER_MS`] is switched off (a controller is told, as
/// when another switched it). `since` is when it was switched on, in the clock's milliseconds.
pub(super) fn identify_step(
    device: &mut Device,
    object: Handle<IdentificationActuator>,
    core: &Shared,
    now_ms: u64,
    since: &mut Option<u64>,
) {
    let active = device.with(object, |a, _| a.active());
    match (active, *since) {
        (true, None) => {
            *since = Some(now_ms);
            lock(core).set_identifying(true);
        }
        (true, Some(at)) if now_ms.saturating_sub(at) >= ENDS_AFTER_MS => {
            device.with(object, |a, cx| a.set_active(cx, false));
            *since = None;
            lock(core).set_identifying(false);
        }
        (false, Some(_)) => {
            *since = None;
            lock(core).set_identifying(false);
        }
        _ => {}
    }
}

/// Looks at the Identify object every [`IDENTIFY_LOOK`] until the server stops.
pub(super) async fn identify_task(
    handle: DeviceHandle,
    object: Handle<IdentificationActuator>,
    cell: CoreCell,
) {
    let mut every = tokio::time::interval(IDENTIFY_LOOK);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut since = None;
    loop {
        every.tick().await;
        let (core, clock) = (cell.core.clone(), cell.clock.clone());
        let step = handle
            .with(move |d| {
                identify_step(d, object, &core, (clock)().0, &mut since);
                since
            })
            .await;
        match step {
            Some(next) => since = next,
            // The server has stopped; and the tone with it.
            None => {
                lock(&cell.core).set_identifying(false);
                break;
            }
        }
    }
}
