// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a controller sets and reads of how the engine sounds: the delay chosen for a route, a send's
//! address, a channel of a send with no input, and what shows the computer (Identify). Nothing of it
//! is done yet.

use anyway_control_face::{Applied, EndpointId, Latency, Refused as FaceRefused, SendAt};

use super::host::refused;
use crate::core::Core;
use crate::patch::DELAY_US;

/// The delays people chose, one for each such receiver; an automatic one is not listed.
pub(super) fn latencies(core: &Core, f: &mut dyn FnMut(EndpointId, Latency)) {
    for (id, us) in core.delays() {
        f(EndpointId(id), Latency::LinkOffset(us));
    }
}

/// The delay of a received stream: 0 automatic, else microseconds.
pub(super) fn set_delay(
    core: &mut Core,
    now_ms: u64,
    unix_ms: u64,
    id: u32,
    us: u32,
) -> Result<Applied, FaceRefused> {
    let chosen = (us != 0).then_some(us);
    if chosen.is_some_and(|us| !DELAY_US.contains(&us)) {
        return Err(FaceRefused::OutOfRange);
    }
    let set = core.set_delay(now_ms, unix_ms, id, chosen);
    set.map(|()| Applied::Done).map_err(refused)
}

/// Whether a send's address may be set ([`set_send_address`]).
pub(super) const MOVES_SENDS: bool = false;

/// The group, the port or both of a send. Its session stays.
pub(super) fn set_send_address(
    _core: &mut Core,
    _now_ms: u64,
    _unix_ms: u64,
    _id: u32,
    _at: SendAt,
) -> Result<Applied, FaceRefused> {
    Err(FaceRefused::NotImplemented)
}

/// Whether a controller may leave a channel of a send without an input: silent, the others keep
/// their numbers. (A patch file may hold one already: version 7.)
pub(super) const TAKES_SEND_GAPS: bool = false;

/// What shows this computer when a controller asks for it; `None`: nothing, and there is no such
/// object.
pub(super) fn identifies(_core: &Core) -> Option<String> {
    None
}
