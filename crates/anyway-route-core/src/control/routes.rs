// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the engine shows of AnywayRoutes, and its changes: a Take, the sets it keeps, the place of
//! the computer. The object, its checks and its numbers are the face's
//! (`anyway_control_face::routes`). What a Take
//! does is the core's (`core::takes`), and what a place does (`core::place`).

use anyway_control_face::routes::RoutesFacts;
use anyway_control_face::wire::{PlaceEntry, PlaceStateEntry, SetEntry, SetHeadEntry, TakeEntry};
use anyway_control_face::{Applied, ChangeSource, Refused as FaceRefused};

use super::host::EngineHost;
use crate::core::place::PlaceRefused;
use crate::core::takes::TakeRefused;
use crate::core::Core;
use crate::entry;
use crate::line;

/// `Host::routes`: what a controller reads.
impl RoutesFacts for EngineHost<'_> {
    fn takes(&self) -> bool {
        true
    }

    /// A small device keeps none: its memory is the streams'. Nor one that is silent, whose files
    /// are not written.
    fn sets(&self) -> Option<(u32, Vec<SetHeadEntry>)> {
        let small = self.core.patch().profile == crate::profile::Profile::Small;
        (!small && !self.core.is_silent_place()).then(|| self.core.set_heads())
    }

    fn set(&self, id: &[u8; 16]) -> Option<SetEntry> {
        self.core.set(id)
    }

    /// The history does not say who asked: every other engine does, once a minute.
    fn place(&self, _src: &ChangeSource) -> Result<PlaceEntry, FaceRefused> {
        self.core.own_place().ok_or(FaceRefused::NotYet)
    }

    fn place_state(&self) -> Option<PlaceStateEntry> {
        Some(self.core.place_state())
    }
}

/// Several outputs' sources at once, all or none.
pub(super) fn take(
    core: &mut Core,
    now_ms: u64,
    unix_ms: u64,
    take: TakeEntry,
    refused: &mut impl FnMut(crate::core::Refused) -> FaceRefused,
) -> Result<Applied, FaceRefused> {
    match core.take_routes(now_ms, unix_ms, &take) {
        Ok(answer) => Ok(Applied::Take(answer)),
        Err(TakeRefused::NoSuchSet) => Err(FaceRefused::Unknown),
        Err(TakeRefused::Refused(e)) => Err(refused(e)),
    }
}

/// Keeps a set, or the mark of a deleted one.
pub(super) fn put_set(
    core: &mut Core,
    unix_ms: u64,
    set: SetEntry,
) -> Result<Applied, FaceRefused> {
    use crate::sets::PutError;
    match core.put_set(unix_ms, set) {
        Ok(()) => Ok(Applied::Done),
        Err(PutError::Changed | PutError::LeftAlone) => Err(FaceRefused::InTheWay),
        Err(PutError::Full) => Err(FaceRefused::TooMany),
        Err(PutError::Pinned) => Err(FaceRefused::Locked),
        Err(PutError::NotSaved(_)) => Err(FaceRefused::NotSaved),
    }
}

/// This computer is to take the place of another: OK is "I am looking".
pub(super) fn take_place(
    core: &mut Core,
    unix_ms: u64,
    place: PlaceEntry,
    known: u64,
) -> Result<Applied, FaceRefused> {
    let taken = core.take_place(unix_ms, &place, known);
    place_answer(core, unix_ms, taken)
}

/// A person's word that this computer plays in its place, or is silent.
pub(super) fn set_place_plays(
    core: &mut Core,
    unix_ms: u64,
    on: bool,
) -> Result<Applied, FaceRefused> {
    let set = core.set_place_plays(unix_ms, on);
    place_answer(core, unix_ms, set)
}

fn place_answer(
    core: &mut Core,
    unix_ms: u64,
    answer: Result<(), PlaceRefused>,
) -> Result<Applied, FaceRefused> {
    let Err(e) = answer else {
        return Ok(Applied::Done);
    };
    let (why, status) = match e {
        PlaceRefused::Pinned => (
            "the files of this engine are fixed".into(),
            FaceRefused::Locked,
        ),
        PlaceRefused::InUse(why) => (why.to_string(), FaceRefused::InTheWay),
        PlaceRefused::Looking => ("another look is on its way".into(), FaceRefused::NotYet),
        PlaceRefused::TooMany => (
            "it has more streams or sends than this engine takes".into(),
            FaceRefused::TooMany,
        ),
        PlaceRefused::Unread(why) => (why, FaceRefused::BadText),
    };
    let line = entry!(Warn, Engine, "the place is not taken: {}", line::other(why));
    core.say(unix_ms, 0, line);
    Err(status)
}
