// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The place of a computer over AES70: given, taken by another engine, refused where something plays,
//! not taken while the old one is there; the old one back, silent, and playing again.

use super::*;
use crate::core::place::PlaceRefused;
use crate::core::Identity;
use crate::place::Place;
use crate::replace::{carry_out, place_of, TAKEN_FILE};
use anyway_control_device::model::OcaLongBlob;
use anyway_control_face::numbers::{device_state, objects, place_state, routes as rt};
use anyway_control_face::wire::{PlaceEntry, PlaceStateEntry};

const FOH: [u8; 16] = [0xf0; 16];
const SPARE: [u8; 16] = [0x5b; 16];
const R: u32 = objects::ROUTES;

struct Engine {
    d: Dir,
    core: Shared,
    dev: Device,
    p: Peer,
}

fn engine(d: Dir, aid: [u8; 16]) -> Engine {
    let core = open(&d);
    {
        let mut c = lock(&core);
        c.set_identity(Identity { aid, caps: 0 });
        c.set_place(place_of(&d.0, aid).0);
        c.keep_places_in(d.0.clone());
    }
    let (dev, _, _, p, _) = rig(&core);
    Engine { d, core, dev, p }
}

/// FOH, with one route.
fn foh(tag: &str) -> Engine {
    let mut e = engine(Dir::new(tag), FOH);
    let (mut dev, t, _, mut p, _) = rig(&e.core);
    let ep = endpoint("Desk", &[(1, 1)], 0);
    add(&mut p, &mut dev, t, &ep, EpState::Running).unwrap();
    (e.dev, e.p) = (dev, p);
    lock(&e.core).set_name(1_000, "FOH".into()).unwrap();
    e
}

impl Engine {
    fn place(&mut self) -> Result<PlaceEntry, OcaStatus> {
        self.p
            .call::<_, (PlaceEntry,)>(&mut self.dev, R, rt::GET_PLACE, &())
            .map(|(p,)| p)
    }

    fn state(&mut self) -> PlaceStateEntry {
        self.p
            .call::<_, (PlaceStateEntry,)>(&mut self.dev, R, rt::GET_PLACE_STATE, &())
            .unwrap()
            .0
    }

    fn take(&mut self, place: &PlaceEntry, known: u64) -> Result<(), OcaStatus> {
        self.p
            .call(&mut self.dev, R, rt::TAKE_PLACE, &(place.clone(), known))
    }

    fn plays(&mut self, plays: bool) -> Result<(), OcaStatus> {
        self.p
            .call(&mut self.dev, R, rt::SET_PLACE_PLAYS, &(plays,))
    }

    fn looked(&self, found: Option<&str>) -> bool {
        lock(&self.core).place_looked(2_000, found)
    }

    fn codes(&self) -> Vec<u16> {
        let core = lock(&self.core);
        core.face_device_states().iter().map(|s| s.code).collect()
    }

    /// Started again, as the program does it.
    fn again(self, aid: [u8; 16]) -> Engine {
        let Engine { d, core, dev, p } = self;
        drop((core, dev, p));
        carry_out(&d.file()).unwrap();
        engine(d, aid)
    }
}

#[test]
fn another_engine_takes_the_place_with_everything_in_it() {
    let mut old = foh("place-old");
    let place = old.place().unwrap();
    assert_eq!((place.device_id, place.number), (FOH, 0));
    let s = old.state();
    assert_eq!((s.device_id, s.state), (FOH, place_state::PLAYS));

    let mut new = engine(Dir::new("place-new"), SPARE);
    assert_eq!(new.take(&place, 41), Ok(()));
    assert_eq!(new.state().state, place_state::LOOKS);
    assert_eq!(new.codes().last(), Some(&device_state::PLACE_LOOKING));
    assert!(
        !new.d.0.join(TAKEN_FILE).exists(),
        "nothing before the look"
    );
    // Pressed twice.
    assert_eq!(new.take(&place, 41), Err(OcaStatus::ProcessingFailed));

    assert!(new.looked(None));
    let mut new = new.again(FOH);
    let now = new.place().unwrap();
    assert_eq!(
        (now.device_id, now.number),
        (FOH, 42),
        "above the one known"
    );
    let p = saved(&new.d);
    assert_eq!(p.name, "FOH");
    assert_eq!(p.subscriptions, saved(&old.d).subscriptions);
    assert!(new.codes().iter().all(|c| *c < device_state::PLACE_LOOKING));
}

#[test]
fn while_the_old_one_is_there_nothing_changes_and_its_address_is_said() {
    let place = foh("still-old").place().unwrap();
    let mut new = engine(Dir::new("still-new"), SPARE);
    let before = saved(&new.d);
    new.take(&place, 0).unwrap();
    assert!(!new.looked(Some("192.0.2.7")));
    let s = new.state();
    assert_eq!((s.device_id, s.state), (SPARE, place_state::PLAYS));
    assert_eq!(s.other, "192.0.2.7");
    assert_eq!(new.codes().last(), Some(&device_state::PLACE_OTHER_ANSWERS));
    assert_eq!(saved(&new.d), before);
    assert!(!new.d.0.join(TAKEN_FILE).exists());
    // It is off now: the same press again.
    new.take(&place, 0).unwrap();
    assert!(new.looked(None));
}

/// What plays on the new computer is not stopped for it.
#[test]
fn refused_where_something_is_routed_or_the_files_are_fixed() {
    let mut old = foh("refused-old");
    let place = old.place().unwrap();
    assert_eq!(
        old.take(&place, 0),
        Err(OcaStatus::InvalidRequest),
        "its own"
    );
    let mut busy = foh("refused-busy");
    lock(&busy.core).set_identity(Identity {
        aid: SPARE,
        caps: 0,
    });
    assert_eq!(busy.take(&place, 0), Err(OcaStatus::InvalidRequest));

    let mut new = engine(Dir::new("refused-new"), SPARE);
    let other = |patch: &str| PlaceEntry {
        patch: OcaLongBlob(patch.as_bytes().to_vec()),
        ..place.clone()
    };
    assert_eq!(
        new.take(&other("version = 99\n"), 0),
        Err(OcaStatus::ParameterError)
    );
    assert_eq!(
        new.take(&other("not a patch"), 0),
        Err(OcaStatus::ParameterError)
    );
    assert_eq!(
        new.take(&other(""), 0),
        Err(OcaStatus::InvalidRequest),
        "a new identity"
    );
    assert_eq!(new.state().state, place_state::PLAYS);

    let d = Dir::new("refused-pinned");
    let pinned = open(&d);
    lock(&pinned).set_identity(Identity {
        aid: SPARE,
        caps: 0,
    });
    let refused = lock(&pinned).take_place(1_000, &place, 0);
    assert_eq!(refused, Err(PlaceRefused::Pinned));
}

/// The old computer, silent: it gives no place, keeps no sets, says where the other one is, and
/// plays again only after a person's word and a look.
#[test]
fn a_silent_one_gives_no_place_and_plays_again_after_a_look() {
    let old = foh("silent");
    let place = Place {
        device_id: FOH,
        number: 3,
        seen: 42,
        silent: true,
    };
    place.save(&old.d.0).unwrap();
    let mut old = old.again(FOH);
    lock(&old.core).silent_place(1_000, "192.0.2.9");
    assert_eq!(old.place(), Err(OcaStatus::ProcessingFailed));
    let s = old.state();
    assert_eq!((s.device_id, s.state), (FOH, place_state::SILENT));
    assert_eq!(s.other, "192.0.2.9");
    assert_eq!(old.codes().last(), Some(&device_state::PLACE_TAKEN));
    let alert = lock(&old.core).health().alerts()[0].clone();
    assert_eq!(alert.kind.number(), 53);
    assert_eq!(lock(&old.core).health().alerts().len(), 1);
    let sets = old.p.call::<_, ()>(&mut old.dev, R, rt::GET_SETS, &());
    assert_eq!(sets, Err(OcaStatus::NotImplemented));

    assert_eq!(old.plays(false), Ok(()), "it is silent already");
    assert_eq!(old.state().state, place_state::SILENT);
    old.plays(true).unwrap();
    assert!(!old.looked(Some("192.0.2.9")), "the other one is on");
    assert!(place_of(&old.d.0, FOH).0.silent);
    old.plays(true).unwrap();
    assert!(old.looked(None));
    let old = old.again(FOH);
    let (place, _) = place_of(&old.d.0, FOH);
    assert_eq!((place.silent, place.number), (false, 43));
}

/// A person silences one of two that play; a silent one becomes a computer of its own.
#[test]
fn silenced_by_a_person_and_made_a_new_computer() {
    let mut e = foh("silenced");
    e.plays(false).unwrap();
    assert!(lock(&e.core).place_asked().unwrap().look_for.is_none());
    assert!(e.looked(None));
    let mut e = e.again(FOH);
    assert!(place_of(&e.d.0, FOH).0.silent);
    lock(&e.core).silent_place(1_000, "");
    let new = PlaceEntry {
        device_id: [7; 16],
        number: 0,
        patch: OcaLongBlob(Vec::new()),
        labels: OcaLongBlob(Vec::new()),
        ..foh("silenced-form").place().unwrap()
    };
    e.take(&new, 0).unwrap();
    assert!(e.looked(None));
    let mut e = e.again([7; 16]);
    assert!(saved(&e.d).subscriptions.is_empty());
    assert_eq!(e.place().unwrap().device_id, [7; 16]);
}
