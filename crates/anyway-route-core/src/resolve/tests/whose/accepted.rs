// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Rule 29: whom a person accepted plays on, also when the one announced under the name is back.
//! "Pulpit" is announced from host 1; host 4 sends in its place, and nothing announces it.

use super::*;

/// Host 4 played for host 1, which is off, and a person said that it is right.
fn accepted() -> Sim {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    on_air_for(&mut sim, 1_000, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
    on_air_for(&mut sim, 3_000, &[]);
    on_air_for(&mut sim, 1_000, &[4]);
    sim.call(|r, now| r.accept(now, 1));
    on_air_for(&mut sim, 1_000, &[4]);
    assert_eq!(plays(&sim), Some(host(4)));
    assert!(!sim.flags(1).unit_replaced);
    sim
}

/// The engine starts again with what the patch keeps.
fn started_again(sim: &Sim) -> Sim {
    let was = &sim.r.subs[&1];
    let mut patch = sub(1, "Pulpit", was.stored.as_ref());
    patch.identity = was.unit.as_ref().map(Unit::to_text);
    let mut sim = sim_with_device(&[patch], true);
    sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    sim
}

#[test]
fn whom_a_person_accepted_plays_on_when_the_other_is_back_and_that_is_said() {
    let mut sim = accepted();
    let acts = on_air_for(&mut sim, 60_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(4)), "{}", all_said(&acts));
    assert!(sim.flags(1).unit_replaced);
    let said = state(&sim).replaced.clone().unwrap();
    assert!(
        said.starts_with("192.0.2.4 plays, which no announcement gives, and 192.0.2.1 sends too"),
        "{said}"
    );
    assert_eq!(state(&sim).beside, Some((host(4), host(1))));
    // Said to be right once more: nothing is said of that one any more.
    sim.call(|r, now| r.accept(now, 1));
    on_air_for(&mut sim, 60_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(4)));
    assert!(!sim.flags(1).unit_replaced);
    assert_eq!(state(&sim).beside, None);
    // Nor after a start of the engine; of a third one it is.
    let mut sim = started_again(&sim);
    on_air_for(&mut sim, 60_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(4)));
    assert!(!sim.flags(1).unit_replaced);
    sim.found(&from("Pulpit", 6, 66, GROUP), 6);
    on_air_for(&mut sim, 5_000, &[4, 6]);
    assert_eq!(state(&sim).beside, Some((host(4), host(6))));
}

#[test]
fn also_over_a_gap_that_both_have() {
    let mut sim = accepted();
    on_air_for(&mut sim, 5_000, &[4, 1]);
    on_air_for(&mut sim, 5_000, &[]);
    on_air_for(&mut sim, 1_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(4)));
}

#[test]
fn while_the_accepted_one_is_silent_the_announced_one_plays_and_plays_on() {
    let mut sim = accepted();
    on_air_for(&mut sim, 5_000, &[4, 1]);
    on_air_for(&mut sim, 3_000, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
    assert!(sim.flags(1).unit_replaced, "it is not the accepted one");
    // The accepted one is back: no jump, and both are named for the press.
    on_air_for(&mut sim, 5_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(1)));
    assert_eq!(state(&sim).beside, Some((host(1), host(4))));
    assert_eq!(sim.r.subs[&1].unit.as_ref().unwrap().from, Some(host(4)));
}

#[test]
fn at_a_start_the_accepted_one_plays_where_both_send() {
    let mut first = accepted();
    on_air_for(&mut first, 5_000, &[4, 1]);
    let mut sim = started_again(&first);
    on_air_for(&mut sim, 1_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(4)));
    // Also where the announced one played last.
    on_air_for(&mut first, 5_000, &[1]);
    assert_eq!(plays(&first), Some(host(1)));
    let mut sim = started_again(&first);
    on_air_for(&mut sim, 10_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(4)));
}

#[test]
fn at_a_start_the_announced_one_alone_is_waited_with_for_a_moment() {
    let first = accepted();
    let mut sim = started_again(&first);
    on_air_for(&mut sim, 1_500, &[1]);
    assert_eq!(plays(&sim), None);
    on_air_for(&mut sim, 1_500, &[1]);
    assert_eq!(plays(&sim), Some(host(1)));
    assert!(sim.flags(1).unit_replaced);
}

#[test]
fn a_press_changes_over_both_ways() {
    let mut sim = accepted();
    on_air_for(&mut sim, 5_000, &[4, 1]);
    let press = |sim: &mut Sim| sim.call(|r, now| r.change_over(now, 1).expect("it was offered"));
    press(&mut sim);
    on_air_for(&mut sim, 1_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(1)));
    on_air_for(&mut sim, 60_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(1)));
    // To the accepted one again, which is not announced.
    let mut sim = accepted();
    on_air_for(&mut sim, 3_000, &[1]);
    on_air_for(&mut sim, 3_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(1)));
    press(&mut sim);
    on_air_for(&mut sim, 60_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(4)));
    assert!(!sim.flags(1).unit_replaced, "they have just said so");
}

/// Routed by a person like any other, and nobody asked about it: the announced one takes its place.
#[test]
fn one_that_nobody_was_asked_about_still_yields() {
    let mut sim = sim(&[sub(1, "Pulpit", None)]);
    sim.found(&from("Pulpit", 1, 11, GROUP), 1);
    on_air_for(&mut sim, 36_000, &[4]);
    assert_eq!(plays(&sim), Some(host(4)));
    on_air_for(&mut sim, 1_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(1)));
}

/// The stream moves: the yes was for the address it was given at.
#[test]
fn the_word_ends_where_the_stream_moves() {
    let mut sim = accepted();
    on_air_for(&mut sim, 1_000, &[4, 1]);
    on_air_for(&mut sim, 3_000, &[]);
    let moved = from("Pulpit", 1, 12, "239.10.0.9");
    sim.found(&moved, 1);
    on_air_for(&mut sim, 5_000, &[4, 1]);
    assert_eq!(plays(&sim), Some(host(1)));
}

#[test]
fn the_word_is_kept_in_the_patch() {
    let mut sim = accepted();
    let acts = sim.call(|r, now| r.accept(now, 1));
    let unit = kept(&acts).or_else(|| sim.r.subs[&1].unit.clone()).unwrap();
    assert_eq!(unit.accepted, Some((GROUP.parse().unwrap(), 5004)));
    let text = unit.to_text();
    assert!(text.contains("accepted=239.10.0.1:5004"), "{text}");
    assert_eq!(Unit::parse(&text), Some(unit));
    // One of an older engine says nothing of it.
    let old = Unit::parse("from=192.0.2.4;by=person").unwrap();
    assert_eq!(old.accepted, None);
}
