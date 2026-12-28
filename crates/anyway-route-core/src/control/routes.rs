// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the engine shows of AnywayRoutes, and its changes: a Take, the sets it keeps, the place of
//! the computer. The object, its checks and its numbers are the face's
//! (`anyway_control_face::routes`). The place is not done yet: it answers NotImplemented.
//! What a Take does is the core's (`core::takes`).

use anyway_control_face::routes::RoutesFacts;
use anyway_control_face::wire::{PlaceEntry, SetEntry, TakeEntry};
use anyway_control_face::{Applied, Refused as FaceRefused};

use super::host::EngineHost;
use crate::core::takes::TakeRefused;
use crate::core::Core;

/// `Host::routes`: what a controller reads.
impl RoutesFacts for EngineHost<'_> {
    fn takes(&self) -> bool {
        true
    }
}

/// Several outputs' sources at once, all or none.
pub(super) fn take(
    core: &mut Core,
    now_ms: u64,
    unix_ms: u64,
    take: TakeEntry,
) -> Result<Applied, FaceRefused> {
    match core.take_routes(now_ms, unix_ms, &take) {
        Ok(answer) => Ok(Applied::Take(answer)),
        Err(TakeRefused::NoSuchSet) => Err(FaceRefused::Unknown),
        Err(TakeRefused::Refused(e)) => Err(super::host::refused(e)),
    }
}

/// Keeps a set, or the mark of a deleted one.
pub(super) fn put_set(
    _core: &mut Core,
    _unix_ms: u64,
    _set: SetEntry,
) -> Result<Applied, FaceRefused> {
    Err(FaceRefused::NotImplemented)
}

/// This computer is to take the place of another: OK is "I am looking".
pub(super) fn take_place(
    _core: &mut Core,
    _now_ms: u64,
    _unix_ms: u64,
    _place: PlaceEntry,
    _known: u64,
) -> Result<Applied, FaceRefused> {
    Err(FaceRefused::NotImplemented)
}

/// A person's word that this computer plays in its place, or is silent.
pub(super) fn set_place_plays(
    _core: &mut Core,
    _unix_ms: u64,
    _on: bool,
) -> Result<Applied, FaceRefused> {
    Err(FaceRefused::NotImplemented)
}
