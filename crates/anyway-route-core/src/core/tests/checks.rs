// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine's checks of itself: each with its fault, and none good that nobody looked at.

use anyway_control_face::numbers::{check, check_result as is};
use anyway_control_face::SystemInterface;

use super::*;
use crate::network::{ClockRole, ClockState, PtpCounts};

/// Check `kind` at `now_ms`, as a reader goes by it, and its text.
fn of(c: &Core, kind: u16, now_ms: u64) -> (u8, String) {
    let all = c.checks(now_ms);
    let its = all.into_iter().find(|c| c.kind == kind).unwrap();
    (check::result(kind, its.result, its.age), its.text)
}

#[test]
fn an_engine_just_opened_says_every_check_and_none_is_good_that_nobody_looked_at() {
    let d = Dir::new("checks-new");
    let c = open(&d);
    let all = c.checks(5_000);
    let kinds: Vec<u16> = all.iter().map(|c| c.kind).collect();
    assert_eq!(kinds, check::KINDS.map(|k| k.0));
    for x in &all {
        assert!(!x.text.is_empty());
        // There is no address to try; a patch file made at the start was saved.
        let may_be_good = [check::MESSAGE, check::FILES].contains(&x.kind);
        assert!(may_be_good || x.result == is::NOT_CHECKED, "{x:?}");
    }
}

#[test]
fn the_clock_is_good_only_while_it_is_locked_and_read() {
    let d = Dir::new("checks-clock");
    let mut c = open(&d);
    let mut set = |role, locked| {
        c.tick(20_000, 20_000);
        c.set_clock(ClockState {
            role,
            locked,
            ..ClockState::default()
        });
        (
            of(&c, check::CLOCK, 20_000).0,
            of(&c, check::CLOCK, 31_000).0,
        )
    };
    assert_eq!(set(ClockRole::Leading, false), (is::GOOD, is::NOT_CHECKED));
    assert_eq!(set(ClockRole::Following, true), (is::GOOD, is::NOT_CHECKED));
    assert_eq!(set(ClockRole::Following, false).0, is::FAIL);
    assert_eq!(set(ClockRole::Alone, false).0, is::WARN);
    assert_eq!(set(ClockRole::None, false).0, is::NOT_CHECKED);
}

#[test]
fn multicast_is_good_while_ptp_from_others_comes() {
    let d = Dir::new("checks-multicast");
    let mut c = open(&d);
    let mut counts = |now, syncs| {
        let n = PtpCounts {
            syncs,
            ..PtpCounts::default()
        };
        c.set_ptp_counts(now, now, Some(n));
        of(&c, check::MULTICAST, now).0
    };
    assert_eq!(counts(1_000, 0), is::NOT_CHECKED);
    assert_eq!(counts(2_000, 5), is::GOOD);
    assert_eq!(counts(61_000, 5), is::GOOD);
    assert_eq!(counts(63_000, 5), is::NOT_CHECKED);
    // Another clock's count, begun again, is no packet.
    assert_eq!(counts(64_000, 2), is::NOT_CHECKED);
    assert_eq!(counts(65_000, 3), is::GOOD);
}

#[test]
fn the_cable() {
    let d = Dir::new("checks-cable");
    let mut c = open(&d);
    let mut with = |link_up, mbits: u64, wireless| {
        c.set_control_interfaces(vec![SystemInterface {
            link_up,
            speed_bps: mbits * 1_000_000,
            wireless,
            ..SystemInterface::default()
        }]);
        of(&c, check::CABLE, 0).0
    };
    assert_eq!(with(false, 1000, false), is::FAIL);
    assert_eq!(with(true, 100, false), is::WARN);
    assert_eq!(with(true, 0, true), is::WARN);
    assert_eq!(with(true, 0, false), is::NOT_CHECKED);
    // Its energy saving is not read.
    assert_eq!(with(true, 1000, false), is::NOT_CHECKED);
}

#[test]
fn the_sound_goes_round_or_stands_still_or_is_not_known() {
    let d = Dir::new("checks-sound");
    let mut c = open(&d);
    c.sound_goes_round(1_000, true);
    assert_eq!(of(&c, check::SOUND, 2_000).0, is::GOOD);
    assert_eq!(of(&c, check::SOUND, 12_000).0, is::NOT_CHECKED);
    c.sound_goes_round(12_000, false);
    c.tick(12_000, 12_000);
    assert_eq!(of(&c, check::SOUND, 12_000).0, is::FAIL);
    c.sound_goes_round(13_000, true);
    c.sound_given_up(13_000, true);
    c.tick(13_000, 13_000);
    assert_eq!(of(&c, check::SOUND, 13_000).0, is::FAIL);
}

#[test]
fn the_patch_file_is_good_once_saved_and_not_where_changes_are_lost() {
    let d = Dir::new("checks-files");
    let mut c = open(&d);
    c.tick(1_000, 1_000);
    c.set_name(2_000, "Another name".into()).unwrap();
    assert_eq!(of(&c, check::FILES, 2_000).0, is::GOOD);
    assert_eq!(of(&c, check::FILES, 4_000_000).0, is::NOT_CHECKED);
    c.save_failing = true;
    c.tick(3_000, 3_000);
    assert_eq!(of(&c, check::FILES, 3_000).0, is::FAIL);
    drop(c);
    let c = open_in(&d, Mode::ReadOnly);
    assert_eq!(of(&c, check::FILES, 0).0, is::WARN);
}

#[test]
fn others_found_and_a_message_address() {
    let d = Dir::new("checks-others");
    let mut c = open(&d);
    assert_eq!(of(&c, check::DISCOVERY, 0).0, is::NOT_CHECKED);
    c.set_engines(1_000, vec![FoundEngine::default()]);
    assert_eq!(of(&c, check::DISCOVERY, 0).0, is::GOOD);
    // The engine's pass stands: what it knew is old.
    assert_eq!(of(&c, check::DISCOVERY, 61_000).0, is::NOT_CHECKED);
    assert_eq!(of(&c, check::MESSAGE, 0).0, is::GOOD);
    c.patch.message = Some(crate::patch::Message {
        to: "http://192.0.2.1/".into(),
        level: crate::patch::MessageLevel::Fail,
    });
    assert_eq!(of(&c, check::MESSAGE, 0).0, is::NOT_CHECKED);
}

#[test]
fn controllers_are_told_when_a_check_changed_and_not_as_it_ages() {
    let d = Dir::new("checks-told");
    let mut c = open(&d);
    let mut told = |now, f: fn(&mut Core)| {
        f(&mut c);
        c.tick(now, now);
        c.take_notices().contains(&Notice::Checks)
    };
    assert!(told(1_000, |_| {}));
    assert!(!told(5_000, |_| {}));
    assert!(told(9_000, |c| c.sound_goes_round(8_000, true)));
    assert!(!told(12_000, |c| c.sound_goes_round(11_000, true)));
}
