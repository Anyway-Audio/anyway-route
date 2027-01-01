// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

const LEADER_A: &str = "00-1D-C1-FF-FE-12-34-56";
const LEADER_B: &str = "00-1D-C1-FF-FE-00-00-01";

fn locked(leader: &str) -> ClockState {
    ClockState {
        role: ClockRole::Following,
        locked: true,
        leader: Some(leader.into()),
        jitter_ns: Some(800),
        path_delay_ns: Some(25_000),
        ..ClockState::none(0)
    }
}

fn unlocked() -> ClockState {
    ClockState {
        role: ClockRole::Alone,
        locked: false,
        ..ClockState::none(0)
    }
}

fn link(id: u32, fine: Fine) -> LinkInput {
    LinkInput {
        id,
        enabled: true,
        explained: false,
        fine,
        flags: Flags::default(),
        since_start: Counts::default(),
    }
}

/// Runs one point a second from `from_s` to `to_s` (inclusive), returning every change.
fn run(
    h: &mut Health,
    from_s: u64,
    to_s: u64,
    clock: &ClockState,
    links: &[LinkInput],
) -> Vec<Change> {
    let mut all = Vec::new();
    for s in from_s..=to_s {
        all.extend(h.tick(s * 1000, 1_700_000_000_000 + s * 1000, clock, links));
    }
    all
}

fn raised(changes: &[Change]) -> Vec<(AlertKind, u32)> {
    changes
        .iter()
        .filter_map(|c| match c {
            Change::Raised(a) => Some((a.kind, a.endpoint)),
            _ => None,
        })
        .collect()
}

fn cleared(changes: &[Change]) -> Vec<(AlertKind, u32)> {
    changes
        .iter()
        .filter_map(|c| match c {
            Change::Cleared(a) => Some((a.kind, a.endpoint)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_ring_keeps_the_newest_points_and_never_grows() {
    let mut r: Ring<u32> = Ring::new(3);
    assert!(r.is_empty());
    for v in 1..=5 {
        r.push(v);
    }
    assert_eq!(r.len(), 3);
    assert_eq!(r.capacity(), 3);
    assert_eq!(r.newest_first().copied().collect::<Vec<_>>(), [5, 4, 3]);
    assert_eq!(r.newest(), Some(&5));
}

#[test]
fn a_clock_identity_reads_back_to_its_bytes() {
    let b = identity_bytes(LEADER_A).unwrap();
    assert_eq!(identity_text(&b), LEADER_A);
    assert_eq!(identity_bytes("00-1D"), None);
    assert_eq!(identity_bytes("00-1D-C1-FF-FE-12-34-56-78"), None);
    assert_eq!(identity_bytes("zz-1D-C1-FF-FE-12-34-56"), None);
}

#[test]
fn a_point_is_taken_once_a_second_into_a_bounded_history() {
    let mut h = Health::new();
    for ms in (0..(HISTORY_POINTS as u64 + 50) * 1000).step_by(100) {
        h.tick(ms, ms, &locked(LEADER_A), &[]);
    }
    assert_eq!(h.clock_history().count(), HISTORY_POINTS);
    let newest = h.clock_history().next().unwrap();
    assert_eq!(newest.path_delay_ns, Some(25_000));
    assert_eq!(newest.leader, identity_bytes(LEADER_A));
}

#[test]
fn clock_unlocked_waits_10_s_both_ways() {
    let mut h = Health::new();
    assert!(raised(&run(&mut h, 0, 5, &locked(LEADER_A), &[])).is_empty());
    let c = run(&mut h, 6, 15, &unlocked(), &[]);
    assert!(raised(&c).is_empty(), "9 s unlocked is not yet an alert");
    let c = run(&mut h, 16, 16, &unlocked(), &[]);
    assert_eq!(raised(&c), [(AlertKind::ClockUnlocked, 0)]);
    assert_eq!(h.alerts().len(), 1);
    assert_eq!(h.alerts()[0].kind.level(), Level::Fail);
    // A lock that comes and goes does not clear it.
    run(&mut h, 17, 21, &locked(LEADER_A), &[]);
    run(&mut h, 22, 22, &unlocked(), &[]);
    let c = run(&mut h, 23, 32, &locked(LEADER_A), &[]);
    assert!(cleared(&c).is_empty());
    let c = run(&mut h, 33, 33, &locked(LEADER_A), &[]);
    assert_eq!(cleared(&c), [(AlertKind::ClockUnlocked, 0)]);
    assert!(h.alerts().is_empty());
}

#[test]
fn no_clock_running_is_no_alert() {
    let mut h = Health::new();
    let c = run(&mut h, 0, 60, &ClockState::none(0), &[]);
    assert!(c.is_empty());
}

#[test]
fn a_new_leader_is_raised_at_once_and_held_60_s_after_the_last_change() {
    let mut h = Health::new();
    assert!(
        run(&mut h, 0, 3, &locked(LEADER_A), &[]).is_empty(),
        "the first leader is no change"
    );
    let c = run(&mut h, 4, 4, &locked(LEADER_B), &[]);
    assert_eq!(raised(&c), [(AlertKind::LeaderChanged, 0)]);
    assert!(c.iter().any(|x| matches!(x, Change::LeaderChanged { .. })));
    assert!(h.alerts()[0].text.contains(LEADER_B));
    // Back again 30 s later: still one alert, held from the newest change.
    let c = run(&mut h, 5, 34, &locked(LEADER_B), &[]);
    assert!(cleared(&c).is_empty());
    let c = run(&mut h, 35, 35, &locked(LEADER_A), &[]);
    assert!(raised(&c).is_empty());
    assert_eq!(h.alerts().len(), 1);
    assert!(h.alerts()[0].text.contains(&format!("to {LEADER_A}")));
    let c = run(&mut h, 36, 94, &locked(LEADER_A), &[]);
    assert!(cleared(&c).is_empty());
    let c = run(&mut h, 95, 95, &locked(LEADER_A), &[]);
    assert_eq!(cleared(&c), [(AlertKind::LeaderChanged, 0)]);
    assert_eq!(h.clock_summary().leader_changes, 2);
}

#[test]
fn silence_is_5_s_missing_and_clears_after_5_s_receiving_or_at_once_when_disabled() {
    let mut h = Health::new();
    let clock = locked(LEADER_A);
    run(&mut h, 0, 2, &clock, &[link(3, Fine::Receiving)]);
    let c = run(&mut h, 3, 7, &clock, &[link(3, Fine::Missing)]);
    assert!(raised(&c).is_empty());
    let c = run(&mut h, 8, 8, &clock, &[link(3, Fine::Missing)]);
    assert_eq!(raised(&c), [(AlertKind::Silence, 3)]);
    assert_eq!(h.link_summary(3).unwrap().grade, Some(Grade::Fail));
    let c = run(&mut h, 9, 13, &clock, &[link(3, Fine::Receiving)]);
    assert!(cleared(&c).is_empty());
    let c = run(&mut h, 14, 14, &clock, &[link(3, Fine::Receiving)]);
    assert_eq!(cleared(&c), [(AlertKind::Silence, 3)]);
    assert_eq!(h.link_summary(3).unwrap().missing_total, 1);

    run(&mut h, 15, 25, &clock, &[link(3, Fine::Missing)]);
    assert_eq!(h.alerts().len(), 1);
    let off = LinkInput {
        enabled: false,
        fine: Fine::Disabled,
        ..link(3, Fine::Disabled)
    };
    let c = run(&mut h, 26, 26, &clock, &[off]);
    assert_eq!(cleared(&c), [(AlertKind::Silence, 3)]);
    assert_eq!(h.link_summary(3).unwrap().grade, Some(Grade::Off));
}

#[test]
fn a_subscription_removed_has_its_alerts_cleared() {
    let mut h = Health::new();
    let clock = locked(LEADER_A);
    run(&mut h, 0, 10, &clock, &[link(3, Fine::Missing)]);
    assert_eq!(h.alerts().len(), 1);
    let c = run(&mut h, 11, 11, &clock, &[]);
    assert_eq!(cleared(&c), [(AlertKind::Silence, 3)]);
    assert!(h.link_summary(3).is_none());
}

#[test]
fn sync_lost_and_resyncing_follow_the_flags() {
    let mut h = Health::new();
    let clock = locked(LEADER_A);
    let mut l = link(4, Fine::Receiving);
    run(&mut h, 0, 1, &clock, std::slice::from_ref(&l));
    l.flags.clock_holdover = true;
    l.flags.resyncing = true;
    let c = run(&mut h, 2, 2, &clock, std::slice::from_ref(&l));
    assert_eq!(
        raised(&c),
        [(AlertKind::Resyncing, 4)],
        "resyncing has its own hysteresis"
    );
    let c = run(&mut h, 3, 4, &clock, std::slice::from_ref(&l));
    assert_eq!(raised(&c), [(AlertKind::SyncLost, 4)]);
    assert_eq!(h.link_summary(4).unwrap().grade, Some(Grade::Warn));
    l.flags = Flags::default();
    let c = run(&mut h, 5, 5, &clock, std::slice::from_ref(&l));
    assert_eq!(cleared(&c), [(AlertKind::Resyncing, 4)]);
    let c = run(&mut h, 6, 15, &clock, std::slice::from_ref(&l));
    assert_eq!(cleared(&c), [(AlertKind::SyncLost, 4)]);
}

#[test]
fn margin_low_is_headroom_under_1_ms_for_3_s_and_clears_at_2_ms_for_10_s() {
    let mut h = Health::new();
    let clock = locked(LEADER_A);
    let l = [link(5, Fine::Receiving)];
    run(&mut h, 0, 0, &clock, &l);
    let mut all = Vec::new();
    for s in 1..=4 {
        // A margin of -1.5 ms with a reach of 96 frames at 48 kHz (2 ms): 0.5 ms of headroom.
        h.margin(5, Some(-1.5), 96, 48_000);
        all.extend(run(&mut h, s, s, &clock, &l));
    }
    assert_eq!(raised(&all), [(AlertKind::MarginLow, 5)]);
    let s = h.link_summary(5).unwrap();
    assert!((s.headroom_ms.unwrap() - 0.5).abs() < 1e-9);
    // 1.5 ms is between the two: it holds.
    for s in 5..=20 {
        h.margin(5, Some(-0.5), 96, 48_000);
        assert!(cleared(&run(&mut h, s, s, &clock, &l)).is_empty());
    }
    let mut all = Vec::new();
    for s in 21..=31 {
        h.margin(5, Some(1.0), 96, 48_000);
        all.extend(run(&mut h, s, s, &clock, &l));
    }
    assert_eq!(cleared(&all), [(AlertKind::MarginLow, 5)]);
}

#[test]
fn a_link_is_graded_from_its_state_its_alerts_and_its_recent_counts() {
    let mut h = Health::new();
    let clock = locked(LEADER_A);
    let mut l = link(6, Fine::Receiving);
    run(&mut h, 0, 3, &clock, std::slice::from_ref(&l));
    assert_eq!(h.link_summary(6).unwrap().grade, Some(Grade::Ok));
    l.since_start.lost = 7;
    l.since_start.late = 2;
    run(&mut h, 4, 4, &clock, std::slice::from_ref(&l));
    let s = h.link_summary(6).unwrap();
    assert_eq!((s.lost, s.late), (7, 2));
    assert_eq!(s.grade, Some(Grade::Warn), "loss in the last 10 s");
    run(&mut h, 5, 15, &clock, std::slice::from_ref(&l));
    let s = h.link_summary(6).unwrap();
    assert_eq!(s.grade, Some(Grade::Ok), "the loss is older than 10 s");
    assert_eq!(s.lost, 7, "and still within the minute");
    run(&mut h, 16, 80, &clock, std::slice::from_ref(&l));
    assert_eq!(h.link_summary(6).unwrap().lost, 0);
    run(&mut h, 81, 81, &clock, &[link(6, Fine::Found)]);
    assert_eq!(h.link_summary(6).unwrap().grade, Some(Grade::Warn));
    run(&mut h, 82, 82, &clock, &[link(6, Fine::Conflict)]);
    assert_eq!(h.link_summary(6).unwrap().grade, Some(Grade::Fail));
}

#[test]
fn the_clock_summary_gives_the_ranges_of_the_last_minute() {
    let mut h = Health::new();
    for s in 0..100u64 {
        let c = ClockState {
            jitter_ns: Some(s as i64),
            ..locked(LEADER_A)
        };
        h.tick(s * 1000, s * 1000, &c, &[]);
    }
    let s = h.clock_summary();
    assert_eq!(s.jitter_range_ns, Some((40, 99)));
    assert_eq!(s.offset_range_ns, None);
    assert_eq!(s.path_delay_ns, Some(25_000));
}

#[test]
fn alerts_are_counted_by_kind_and_numbered() {
    let mut h = Health::new();
    let clock = locked(LEADER_A);
    run(
        &mut h,
        0,
        10,
        &clock,
        &[link(3, Fine::Missing), link(4, Fine::Missing)],
    );
    assert_eq!(h.raised_total(AlertKind::Silence), 2);
    assert_eq!(h.raised_total(AlertKind::MarginLow), 0);
    let seqs: Vec<u64> = h.alerts().iter().map(|a| a.seq).collect();
    assert_eq!(seqs, [1, 2]);
    let numbers: Vec<u8> = AlertKind::ALL.iter().map(|k| k.number()).collect();
    assert_eq!(numbers, (1..=56).collect::<Vec<u8>>());
}

#[test]
fn margin_low_needs_its_whole_time_held_a_second_between_the_thresholds_breaks_it() {
    let mut h = Health::new();
    let clock = locked(LEADER_A);
    let l = [link(5, Fine::Receiving)];
    run(&mut h, 0, 0, &clock, &l);
    // Headroom = margin + 2 ms of reach (96 frames at 48 kHz).
    let step = |h: &mut Health, s: u64, headroom_ms: f64| {
        h.margin(5, Some(headroom_ms - 2.0), 96, 48_000);
        run(h, s, s, &clock, &l)
    };
    let mut all = Vec::new();
    for (s, ms) in [(1, 0.5), (2, 1.5), (3, 0.5), (4, 0.5)] {
        all.extend(step(&mut h, s, ms));
    }
    assert!(
        raised(&all).is_empty(),
        "1.5 ms in the second second broke the 3 s"
    );
    for (s, ms) in [(5, 0.5), (6, 0.5)] {
        all.extend(step(&mut h, s, ms));
    }
    assert_eq!(
        raised(&all),
        [(AlertKind::MarginLow, 5)],
        "3 s held from second 3"
    );
    // Raised: 2.5 ms, then 1.5 ms for 9 s, then 2.5 ms: marginal all along, not cleared.
    let mut all = step(&mut h, 7, 2.5);
    for s in 8..=16 {
        all.extend(step(&mut h, s, 1.5));
    }
    all.extend(step(&mut h, 17, 2.5));
    assert!(cleared(&all).is_empty());
    // A second with no block played gives no reading and breaks nothing.
    for s in 18..=26 {
        all.extend(step(&mut h, s, 2.5));
    }
    all.extend(run(&mut h, 27, 27, &clock, &l));
    all.extend(step(&mut h, 28, 2.5));
    assert_eq!(cleared(&all), [(AlertKind::MarginLow, 5)]);
}

#[test]
fn a_found_second_breaks_silence_on_its_way() {
    let mut h = Health::new();
    let clock = locked(LEADER_A);
    let mut c = run(&mut h, 0, 2, &clock, &[link(7, Fine::Missing)]);
    c.extend(run(&mut h, 3, 3, &clock, &[link(7, Fine::Found)]));
    c.extend(run(&mut h, 4, 7, &clock, &[link(7, Fine::Missing)]));
    assert!(raised(&c).is_empty(), "missing again from 4 s: not yet 5 s");
    c.extend(run(&mut h, 8, 9, &clock, &[link(7, Fine::Missing)]));
    assert_eq!(raised(&c), [(AlertKind::Silence, 7)]);
}

#[test]
fn a_second_leader_change_while_raised_says_the_newest() {
    let mut h = Health::new();
    run(&mut h, 0, 1, &locked(LEADER_A), &[]);
    let c = run(&mut h, 2, 2, &locked(LEADER_B), &[]);
    assert_eq!(raised(&c), [(AlertKind::LeaderChanged, 0)]);
    let c = run(&mut h, 3, 3, &locked(LEADER_A), &[]);
    assert!(raised(&c).is_empty(), "still the one alert");
    assert!(matches!(c[..], [Change::LeaderChanged { .. }]));
    let a = &h.alerts()[0];
    assert!(
        a.text.ends_with(&format!("from {LEADER_B} to {LEADER_A}")),
        "{}",
        a.text
    );
}

#[test]
fn the_summaries_are_windowed_on_the_monotonic_clock_not_the_wall_clock() {
    let mut h = Health::new();
    let mut l = link(8, Fine::Receiving);
    let clock = locked(LEADER_A);
    h.tick(0, 1_700_000_000_000, &clock, std::slice::from_ref(&l));
    l.since_start.lost = 3;
    h.tick(1_000, 1_700_000_001_000, &clock, std::slice::from_ref(&l));
    // The wall clock steps back an hour: the points are still a second apart.
    h.tick(2_000, 1_699_996_402_000, &clock, std::slice::from_ref(&l));
    assert_eq!(h.link_summary(8).unwrap().lost, 3);
    assert_eq!(h.clock_summary().jitter_range_ns, Some((800, 800)));
    // And stepped forward a day: the minute is still the last 60 points' worth.
    h.tick(3_000, 1_700_086_403_000, &clock, std::slice::from_ref(&l));
    assert_eq!(h.link_summary(8).unwrap().lost, 3);
}

#[test]
fn a_point_is_due_once_a_second_and_a_link_point_stays_small() {
    let mut h = Health::new();
    assert!(h.due(0));
    h.tick(0, 0, &locked(LEADER_A), &[]);
    assert!(!h.due(999));
    assert!(h.due(1_000));
    // A margin given before the first point opens the subscription's ring.
    h.margin(9, Some(1.0), 0, 48_000);
    h.tick(1_000, 1_000, &locked(LEADER_A), &[link(9, Fine::Receiving)]);
    assert_eq!(h.link_summary(9).unwrap().headroom_ms, Some(1.0));
    assert!(std::mem::size_of::<LinkPoint>() <= 32);
    assert!(std::mem::size_of::<ClockPoint>() <= 80);
}

// ER 1009 5.11 (BMCA thrashing): three leader changes within 10 minutes is a fail, naming the
// clocks; it clears once 10 minutes pass with no change.
#[test]
fn three_leader_changes_in_ten_minutes_raise_thrashing_naming_the_clocks() {
    let mut h = Health::new();
    run(&mut h, 0, 1, &locked(LEADER_A), &[]);
    run(&mut h, 2, 100, &locked(LEADER_B), &[]);
    let c = run(&mut h, 101, 200, &locked(LEADER_A), &[]);
    assert!(
        !raised(&c).contains(&(AlertKind::LeaderThrashing, 0)),
        "two changes are not thrashing"
    );
    let c = run(&mut h, 201, 201, &locked(LEADER_B), &[]);
    assert!(raised(&c).contains(&(AlertKind::LeaderThrashing, 0)));
    let a = h
        .alerts()
        .iter()
        .find(|a| a.kind == AlertKind::LeaderThrashing)
        .unwrap();
    assert_eq!(a.level(), Level::Fail);
    assert!(a.text.contains("3 changes in 10 min"), "{}", a.text);
    assert!(
        a.text.contains(LEADER_A) && a.text.contains(LEADER_B),
        "{}",
        a.text
    );
    // Held while no 10 minutes pass without a change.
    let c = run(&mut h, 202, 800, &locked(LEADER_B), &[]);
    assert!(!cleared(&c).contains(&(AlertKind::LeaderThrashing, 0)));
    let c = run(&mut h, 801, 801, &locked(LEADER_B), &[]);
    assert_eq!(cleared(&c), [(AlertKind::LeaderThrashing, 0)]);
}

#[test]
fn three_changes_spread_over_more_than_ten_minutes_are_not_thrashing() {
    let mut h = Health::new();
    run(&mut h, 0, 1, &locked(LEADER_A), &[]);
    run(&mut h, 2, 400, &locked(LEADER_B), &[]);
    run(&mut h, 401, 700, &locked(LEADER_A), &[]);
    let c = run(&mut h, 701, 701, &locked(LEADER_B), &[]);
    assert!(!raised(&c).contains(&(AlertKind::LeaderThrashing, 0)));
}

// ER 1009 5.4, 5.5: Stream's LeaderContested is a fail, held 10 minutes from the newest.
#[test]
fn a_contested_leader_is_a_fail_held_ten_minutes_from_the_newest() {
    let mut h = Health::new();
    run(&mut h, 0, 1, &locked(LEADER_A), &[]);
    let c = h.clock_event(
        1_700_000_002_000,
        &ClockEvent::Contested {
            leader: format!("{LEADER_A}/1"),
        },
    );
    assert_eq!(raised(&c), [(AlertKind::LeaderContested, 0)]);
    let a = h.alerts().last().unwrap();
    assert_eq!(a.level(), Level::Fail);
    assert!(a.text.contains(&format!("{LEADER_A}/1")), "{}", a.text);
    run(&mut h, 2, 300, &locked(LEADER_A), &[]);
    // Again 5 minutes on: the one alert, held again.
    let c = h.clock_event(
        1_700_000_301_000,
        &ClockEvent::Contested {
            leader: format!("{LEADER_A}/1"),
        },
    );
    assert!(raised(&c).is_empty());
    let c = run(&mut h, 301, 900, &locked(LEADER_A), &[]);
    assert!(cleared(&c).is_empty(), "held from the newest");
    let c = run(&mut h, 901, 902, &locked(LEADER_A), &[]);
    assert_eq!(cleared(&c), [(AlertKind::LeaderContested, 0)]);
}

// ER 1009 5.12, 5.13: the leader's time stepped, or the path delay jumped, are warnings that
// say by how much.
#[test]
fn a_step_of_the_same_leader_and_a_path_delay_jump_are_warnings_saying_how_much() {
    let mut h = Health::new();
    run(&mut h, 0, 1, &locked(LEADER_A), &[]);
    let c = h.clock_event(
        1_700_000_002_000,
        &ClockEvent::Stepped {
            leader: LEADER_A.into(),
            by_ns: -120_500_000,
        },
    );
    assert_eq!(raised(&c), [(AlertKind::LeaderStepped, 0)]);
    let a = h.alerts().last().unwrap();
    assert_eq!(a.level(), Level::Warn);
    assert!(
        a.text.contains("-120.5 ms") && a.text.contains(LEADER_A),
        "{}",
        a.text
    );
    let c = h.clock_event(
        1_700_000_003_000,
        &ClockEvent::PathDelayChanged {
            leader: LEADER_A.into(),
            from_ns: 25_000,
            to_ns: 2_025_000,
        },
    );
    assert_eq!(raised(&c), [(AlertKind::PathDelayJumped, 0)]);
    let a = h.alerts().last().unwrap();
    assert_eq!(a.level(), Level::Warn);
    assert!(
        a.text.contains("25 µs") && a.text.contains("2025 µs"),
        "{}",
        a.text
    );
    let c = run(&mut h, 2, 601, &locked(LEADER_A), &[]);
    assert!(cleared(&c).is_empty());
    let c = run(&mut h, 602, 604, &locked(LEADER_A), &[]);
    assert_eq!(
        cleared(&c),
        [
            (AlertKind::LeaderStepped, 0),
            (AlertKind::PathDelayJumped, 0)
        ]
    );
}

// ER 1009 5.14 (via AES70): a clock role set from another host is a warning naming who and
// from where, held an hour.
#[test]
fn a_clock_role_set_from_another_host_is_a_warning_held_an_hour() {
    let mut h = Health::new();
    run(&mut h, 0, 1, &locked(LEADER_A), &[]);
    let c = h.role_changed(
        1_700_000_002_000,
        "pinned primary by anonymous from 192.0.2.7:50000"
            .to_string()
            .into(),
    );
    assert_eq!(raised(&c), [(AlertKind::ClockRoleChanged, 0)]);
    let a = h.alerts().last().unwrap();
    assert_eq!(a.level(), Level::Warn);
    assert!(a.text.contains("192.0.2.7:50000"), "{}", a.text);
    let c = run(&mut h, 2, 3601, &locked(LEADER_A), &[]);
    assert!(cleared(&c).is_empty());
    let c = run(&mut h, 3602, 3603, &locked(LEADER_A), &[]);
    assert_eq!(cleared(&c), [(AlertKind::ClockRoleChanged, 0)]);
}

#[test]
fn every_alert_kind_has_its_own_number_and_name() {
    let numbers: BTreeSet<u8> = AlertKind::ALL.iter().map(|k| k.number()).collect();
    let names: BTreeSet<&str> = AlertKind::ALL.iter().map(|k| k.name()).collect();
    assert_eq!(numbers.len(), AlertKind::ALL.len());
    assert_eq!(names.len(), AlertKind::ALL.len());
    assert_eq!(AlertKind::LeaderThrashing.number(), 15);
    assert_eq!(AlertKind::ClockRoleChanged.number(), 19);
}

// A large step of the leader followed, within the hold, by a small one (a second relock just
// over the 1 ms slew limit): the standing alert keeps the largest and says how many, so a
// 200 ms step is not shown as the 1.5 ms after it.
#[test]
fn a_standing_step_alert_keeps_the_largest_step_and_counts_them() {
    let mut h = Health::new();
    run(&mut h, 0, 1, &locked(LEADER_A), &[]);
    for (at, by_ns) in [(2_000, 200_000_000), (3_000, 1_500_000)] {
        h.clock_event(
            1_700_000_000_000 + at,
            &ClockEvent::Stepped {
                leader: LEADER_A.into(),
                by_ns,
            },
        );
    }
    let a = h.alerts().last().unwrap();
    assert_eq!(a.kind, AlertKind::LeaderStepped);
    assert!(a.text.contains("by 200.0 ms"), "{}", a.text);
    assert!(a.text.contains("2 steps"), "{}", a.text);
    assert!(a.text.contains("last 1.5 ms"), "{}", a.text);
    // A larger one later is the largest.
    h.clock_event(
        1_700_000_004_000,
        &ClockEvent::Stepped {
            leader: LEADER_A.into(),
            by_ns: -300_000_000,
        },
    );
    let a = h.alerts().last().unwrap();
    assert!(a.text.contains("by -300.0 ms"), "{}", a.text);
    assert!(a.text.contains("3 steps"), "{}", a.text);
    // Once it clears, the next step starts afresh.
    run(&mut h, 2, 700, &locked(LEADER_A), &[]);
    assert!(h
        .alerts()
        .iter()
        .all(|a| a.kind != AlertKind::LeaderStepped));
    h.clock_event(
        1_700_000_800_000,
        &ClockEvent::Stepped {
            leader: LEADER_A.into(),
            by_ns: 1_500_000,
        },
    );
    let a = h.alerts().last().unwrap();
    assert!(a.text.contains("by 1.5 ms"), "{}", a.text);
    assert!(!a.text.contains("steps"), "{}", a.text);
}

/// The PTP counts after `s` seconds of Syncs from the leader at `per_s` a second, stated at
/// `log` (log2 seconds).
fn counts(s: u64, per_s: u64, log: i8) -> crate::network::PtpCounts {
    crate::network::PtpCounts {
        leader_syncs: s * per_s,
        leader_sync_log_interval: Some(log),
        ..crate::network::PtpCounts::default()
    }
}

/// Feeds one PtpCounts a second from `from_s` to `to_s`, made by `at`.
fn ptp_run(
    h: &mut Health,
    from_s: u64,
    to_s: u64,
    at: impl Fn(u64) -> Option<crate::network::PtpCounts>,
) -> Vec<Change> {
    let mut all = Vec::new();
    for s in from_s..=to_s {
        all.extend(h.ptp(s * 1000, 1_700_000_000_000 + s * 1000, at(s).as_ref()));
    }
    all
}

// ER 1009 5.4, 5.5 (F65): Syncs from the leader at more than 1.5 times the rate it states are
// excess traffic (forged or flooded Syncs), a warning; the measured ratio is kept for /metrics.
#[test]
fn syncs_beyond_one_and_a_half_times_the_stated_rate_raise_excess_traffic() {
    let mut h = Health::new();
    // 8 a second, as stated (-3): no alert; the ratio reads 1.
    let c = ptp_run(&mut h, 0, 30, |s| Some(counts(s, 8, -3)));
    assert!(raised(&c).is_empty());
    let ratio = h.sync_ratio().unwrap();
    assert!((ratio - 1.0).abs() < 0.01, "{ratio}");
    // 12 a second (1.5 times) is still within.
    let base = 30 * 8;
    let c = ptp_run(&mut h, 31, 60, |s| {
        Some(crate::network::PtpCounts {
            leader_syncs: base + (s - 30) * 12,
            ..counts(0, 0, -3)
        })
    });
    assert!(raised(&c).is_empty());
    // 64 a second: raised, saying the rates.
    let base = base + 30 * 12;
    let c = ptp_run(&mut h, 61, 90, |s| {
        Some(crate::network::PtpCounts {
            leader_syncs: base + (s - 60) * 64,
            ..counts(0, 0, -3)
        })
    });
    assert_eq!(raised(&c), [(AlertKind::PtpExcessTraffic, 0)]);
    let a = h.alerts().last().unwrap();
    assert_eq!(a.level(), Level::Warn);
    assert!(
        a.text.contains("64.0 a second") && a.text.contains("8.0 stated"),
        "{}",
        a.text
    );
    assert!((h.sync_ratio().unwrap() - 8.0).abs() < 0.1);
    // Back to 8: cleared after a minute as stated.
    let base = base + 30 * 64;
    let c = ptp_run(&mut h, 91, 130, |s| {
        Some(crate::network::PtpCounts {
            leader_syncs: base + (s - 90) * 8,
            ..counts(0, 0, -3)
        })
    });
    assert!(cleared(&c).is_empty(), "held a minute");
    let c = ptp_run(&mut h, 131, 170, |s| {
        Some(crate::network::PtpCounts {
            leader_syncs: base + (s - 90) * 8,
            ..counts(0, 0, -3)
        })
    });
    assert_eq!(cleared(&c), [(AlertKind::PtpExcessTraffic, 0)]);
}

#[test]
fn no_stated_interval_or_a_restarted_clock_gives_no_ratio_and_no_alert() {
    let mut h = Health::new();
    let c = ptp_run(&mut h, 0, 30, |s| {
        Some(crate::network::PtpCounts {
            leader_syncs: s * 64,
            ..crate::network::PtpCounts::default()
        })
    });
    assert!(raised(&c).is_empty());
    assert_eq!(h.sync_ratio(), None);
    // A clock started again counts from 0: not a negative rate.
    let c = ptp_run(&mut h, 31, 60, |s| Some(counts(s - 31, 8, -3)));
    assert!(raised(&c).is_empty());
    // No clock: nothing.
    ptp_run(&mut h, 61, 70, |_| None);
    assert_eq!(h.sync_ratio(), None);
}

// ER 1009 5.8, 5.9 (F65): management messages refused for their rate are excess traffic too.
#[test]
fn management_messages_refused_for_their_rate_raise_excess_traffic() {
    let mut h = Health::new();
    let at = |s: u64, limited: u64| {
        Some(crate::network::PtpCounts {
            management_received: s * 100,
            management_rate_limited: limited,
            ..counts(s, 8, -3)
        })
    };
    let c = ptp_run(&mut h, 0, 20, |s| at(s, 0));
    assert!(raised(&c).is_empty());
    let c = ptp_run(&mut h, 21, 40, |s| at(s, (s - 20) * 30));
    assert_eq!(raised(&c), [(AlertKind::PtpExcessTraffic, 0)]);
    let a = h.alerts().last().unwrap();
    assert!(a.text.contains("management"), "{}", a.text);
}

// ER 1009 5.12 (F66): a step the opt-in step guard holds is a fail that stands while it is
// held, one alert for each domain whose clock holds one, naming the domain and the size.
#[test]
fn a_held_step_is_a_fail_for_each_domain_while_it_is_held() {
    let mut h = Health::new();
    let unix = |s: u64| 1_700_000_000_000 + s * 1000;
    assert!(raised(&h.steps_held(unix(0), &[])).is_empty());
    let c = h.steps_held(unix(1), &[(1, 200_000_000)]);
    assert_eq!(raised(&c), [(AlertKind::StepHeld, 0)]);
    let a = h.alerts().last().unwrap();
    assert_eq!(a.level(), Level::Fail);
    assert!(
        a.text.contains("200.0 ms") && a.text.contains("domain 1"),
        "{}",
        a.text
    );
    // Held still: nothing new. A second domain: its own alert.
    assert!(h.steps_held(unix(2), &[(1, 200_000_000)]).is_empty());
    let c = h.steps_held(unix(3), &[(1, 200_000_000), (110, -5_000_000)]);
    assert_eq!(raised(&c), [(AlertKind::StepHeld, 0)]);
    let texts: Vec<&str> = h
        .alerts()
        .iter()
        .filter(|a| a.kind == AlertKind::StepHeld)
        .map(|a| a.text.as_str())
        .collect();
    assert_eq!(texts.len(), 2);
    assert!(texts[1].contains("domain 110") && texts[1].contains("-5.0 ms"));
    // Domain 1's step accepted: its alert alone clears.
    let c = h.steps_held(unix(4), &[(110, -5_000_000)]);
    assert_eq!(cleared(&c).len(), 1);
    let left: Vec<&Alert> = h
        .alerts()
        .iter()
        .filter(|a| a.kind == AlertKind::StepHeld)
        .collect();
    assert_eq!(left.len(), 1);
    assert!(left[0].text.contains("domain 110"));
    // None held: cleared.
    let c = h.steps_held(unix(5), &[]);
    assert_eq!(cleared(&c), [(AlertKind::StepHeld, 0)]);
}

// The rate a leader states: -7 (128 a second) to 4 (one each 16 s) is a rate; 127 (none
// stated) and anything else (out of what any profile uses, or forged) give no verdict.
#[test]
fn only_a_stated_interval_from_minus_seven_to_four_is_held_against_the_syncs() {
    for (log, judged) in [
        (0i8, true),
        (-3, true),
        (-7, true),
        (4, true),
        (127, false),
        (-128, false),
        (5, false),
        (-8, false),
    ] {
        let mut h = Health::new();
        let stated = if judged {
            2f64.powi(-i32::from(log))
        } else {
            1.0
        };
        // Ten times the stated rate (or 10 a second when none is judged).
        let per_10s = (stated * 100.0).round() as u64;
        let c = ptp_run(&mut h, 0, 30, |s| {
            Some(crate::network::PtpCounts {
                leader_syncs: s * per_10s / 10,
                leader_sync_log_interval: Some(log),
                ..crate::network::PtpCounts::default()
            })
        });
        if judged {
            assert!(h.sync_ratio().is_some(), "{log}");
            if per_10s >= 10 {
                assert_eq!(raised(&c), [(AlertKind::PtpExcessTraffic, 0)], "{log}");
            }
        } else {
            assert_eq!(h.sync_ratio(), None, "{log}");
            assert!(raised(&c).is_empty(), "{log}");
        }
    }
}

// The Syncs counted span leaders, but the rate stated is the leader's now: a change of leader
// or of its stated interval starts the window again, with no verdict on the one it cut.
#[test]
fn a_change_of_leader_or_of_its_interval_starts_the_window_again() {
    let mut h = Health::new();
    const A: [u8; 8] = [0, 0x1D, 0xC1, 0xFF, 0xFE, 0x12, 0x34, 0x56];
    const B: [u8; 8] = [0, 0x1D, 0xC1, 0xFF, 0xFE, 0, 0, 1];
    // 8 a second from A, stated -3, to 35 s; then 1 a second from B, stated 0.
    let at = |s: u64| {
        let (leader, syncs, log) = if s <= 35 {
            (A, s * 8, -3)
        } else {
            (B, 35 * 8 + (s - 35), 0)
        };
        Some(crate::network::PtpCounts {
            leader: Some(leader),
            leader_syncs: syncs,
            leader_sync_log_interval: Some(log),
            ..crate::network::PtpCounts::default()
        })
    };
    let c = ptp_run(&mut h, 0, 120, at);
    assert!(raised(&c).is_empty(), "{c:?}");
    assert!((h.sync_ratio().unwrap() - 1.0).abs() < 0.01);
    // The interval alone changing (same leader, -3 to 0 at 1 a second): no verdict either.
    let mut h = Health::new();
    let c = ptp_run(&mut h, 0, 120, |s| {
        let (syncs, log) = if s <= 35 {
            (s * 8, -3)
        } else {
            (35 * 8 + (s - 35), 0)
        };
        Some(crate::network::PtpCounts {
            leader: Some(A),
            leader_syncs: syncs,
            leader_sync_log_interval: Some(log),
            ..crate::network::PtpCounts::default()
        })
    });
    assert!(raised(&c).is_empty(), "{c:?}");
}

// A real second step whose text rounds to the first's is still its own event, and the
// standing alert names the leader of the largest step.
#[test]
fn a_second_step_that_reads_the_same_is_news_and_the_largest_names_its_leader() {
    let mut h = Health::new();
    run(&mut h, 0, 1, &locked(LEADER_A), &[]);
    let first = ClockEvent::Stepped {
        leader: LEADER_A.into(),
        by_ns: 5_030_000,
    };
    h.clock_event(1_700_000_002_000, &first);
    let again = ClockEvent::Stepped {
        leader: LEADER_A.into(),
        by_ns: 5_040_000,
    };
    assert!(h.is_news(&again), "a step is news, whatever its text");
    // Contested said again is not.
    let contested = ClockEvent::Contested {
        leader: format!("{LEADER_A}/1"),
    };
    h.clock_event(1_700_000_003_000, &contested);
    assert!(!h.is_news(&contested));
    // The largest step was LEADER_B's; a smaller one of LEADER_A's after it.
    h.clock_event(
        1_700_000_004_000,
        &ClockEvent::Stepped {
            leader: LEADER_B.into(),
            by_ns: 90_000_000,
        },
    );
    h.clock_event(1_700_000_005_000, &again);
    let a = h
        .alerts()
        .iter()
        .find(|a| a.kind == AlertKind::LeaderStepped)
        .unwrap();
    assert!(
        a.text.contains(&format!("by 90.0 ms, leader {LEADER_B}")),
        "{}",
        a.text
    );
    assert!(
        a.text.contains(&format!("last 5.0 ms, leader {LEADER_A}")),
        "{}",
        a.text
    );
}

#[test]
fn a_path_delay_in_microseconds_is_rounded_not_cut_toward_zero() {
    let e = ClockEvent::PathDelayChanged {
        leader: LEADER_A.into(),
        from_ns: -999,
        to_ns: 1_499,
    };
    assert!(e.text().contains("-1 µs to 1 µs"), "{}", e.text());
    let e = ClockEvent::PathDelayChanged {
        leader: LEADER_A.into(),
        from_ns: -1_500,
        to_ns: 2_500,
    };
    assert!(e.text().contains("-2 µs to 3 µs"), "{}", e.text());
}

// While the path-delay alert stands, a further change is held in it: the text says the newest
// change, how many, and the lowest and highest delay moved to.
#[test]
fn a_standing_path_delay_alert_keeps_the_range_and_counts_the_changes() {
    let mut h = Health::new();
    run(&mut h, 0, 1, &locked(LEADER_A), &[]);
    for (at, from_ns, to_ns) in [
        (2_000, 25_000, 2_025_000),
        (12_000, 2_025_000, 400_000),
        (22_000, 400_000, 5_000_000),
    ] {
        h.clock_event(
            1_700_000_000_000 + at,
            &ClockEvent::PathDelayChanged {
                leader: LEADER_A.into(),
                from_ns,
                to_ns,
            },
        );
    }
    let a = h.alerts().last().unwrap();
    assert_eq!(a.kind, AlertKind::PathDelayJumped);
    assert!(a.text.contains("400 µs to 5000 µs"), "{}", a.text);
    assert!(a.text.contains("3 changes"), "{}", a.text);
    assert!(a.text.contains("between 400 µs and 5000 µs"), "{}", a.text);
}

// ER 1009 5.2 (F61): while the trusted-leader list refuses a grandmaster heard, one warning
// stands and names the clocks refused; it follows the list read and clears when none is.
#[test]
fn a_refused_leader_is_a_warning_that_names_it_while_it_is_heard() {
    let mut h = Health::new();
    let unix = |s: u64| 1_700_000_000_000 + s * 1000;
    let a = "00-1D-C1-FF-FE-12-34-56".to_string();
    let b = "AC-DE-48-FF-FE-00-00-01".to_string();
    assert!(h.leaders_refused(unix(0), &[]).is_empty());
    let c = h.leaders_refused(unix(1), std::slice::from_ref(&a));
    assert_eq!(raised(&c), [(AlertKind::LeaderRefused, 0)]);
    let alert = h.alerts().last().unwrap().clone();
    assert_eq!(alert.level(), Level::Warn);
    assert!(alert.text.contains(&a), "{}", alert.text);
    // Another refused too: the same alert says both, and nothing is raised again.
    let c = h.leaders_refused(unix(2), &[a.clone(), b.clone()]);
    assert!(raised(&c).is_empty() && cleared(&c).is_empty());
    let now = h.alerts().last().unwrap();
    assert_eq!(now.seq, alert.seq);
    assert!(
        now.text.contains(&a) && now.text.contains(&b),
        "{}",
        now.text
    );
    // None heard for a minute (Stream forgets them), or the list turned off: cleared.
    let c = h.leaders_refused(unix(70), &[]);
    assert_eq!(cleared(&c), [(AlertKind::LeaderRefused, 0)]);
    assert!(h
        .alerts()
        .iter()
        .all(|a| a.kind != AlertKind::LeaderRefused));
}

/// The alert of `kind`, whose text must be the English of its number and details.
fn numbered(h: &Health, kind: AlertKind) -> (String, Said) {
    let a = h.alerts().iter().rfind(|a| a.kind == kind).unwrap();
    let said = a.said.clone().expect("a number");
    assert_eq!(said.english().as_ref(), Some(&a.text));
    assert!(a.text.starts_with(kind.words()), "{}", a.text);
    (a.text.clone(), said)
}

/// Milliseconds and microseconds as these alerts wrote them before the table (0.1.0-beta.7).
fn ms(ns: i64) -> String {
    format!("{:.1}", ns as f64 / 1e6)
}

fn us(ns: i64) -> String {
    format!("{}", (ns as f64 / 1e3).round() as i64)
}

/// Negative, 0, about a half, and the ends.
const DURATIONS: [i64; 21] = [
    0,
    1,
    -1,
    499,
    500,
    -500,
    1_499,
    1_500,
    -2_500,
    49_999,
    50_000,
    -50_000,
    150_000,
    250_000,
    1_500_010,
    -120_500_000,
    999_950_000,
    i64::MAX,
    i64::MAX - 1,
    i64::MIN,
    i64::MIN + 1,
];

// Each clock alert, in each of its forms, reads byte for byte as it did before the table, and is
// the English of its number and details.
#[test]
fn a_step_reads_as_before_and_as_its_details_say() {
    let kind = AlertKind::LeaderStepped;
    for by_ns in DURATIONS {
        for last_ns in DURATIONS {
            let mut h = Health::new();
            let step = |leader: &str, by_ns| ClockEvent::Stepped {
                leader: leader.into(),
                by_ns,
            };
            h.clock_event(0, &step(LEADER_A, by_ns));
            let one = format!(
                "PTP leader's time jumped: by {} ms, same leader {LEADER_A}",
                ms(by_ns)
            );
            assert_eq!(step(LEADER_A, by_ns).text(), one);
            let (text, said) = numbered(&h, kind);
            assert_eq!(text, one);
            assert_eq!((said.message, said.details[0].number), (1004, by_ns));
            h.clock_event(0, &step(LEADER_B, last_ns));
            let (largest, its) = if last_ns.unsigned_abs() > by_ns.unsigned_abs() {
                (last_ns, LEADER_B)
            } else {
                (by_ns, LEADER_A)
            };
            let (text, said) = numbered(&h, kind);
            assert_eq!(
                text,
                format!(
                    "PTP leader's time jumped: by {} ms, leader {its} (the largest of 2 steps; \
                     last {} ms, leader {LEADER_B})",
                    ms(largest),
                    ms(last_ns)
                )
            );
            assert_eq!((said.message, said.details[0].number), (1005, largest));
        }
    }
}

#[test]
fn a_path_delay_reads_as_before_and_as_its_details_say() {
    let kind = AlertKind::PathDelayJumped;
    for from_ns in DURATIONS {
        for to_ns in DURATIONS {
            let mut h = Health::new();
            let event = ClockEvent::PathDelayChanged {
                leader: LEADER_A.into(),
                from_ns,
                to_ns,
            };
            // is_news adds the log step to what stands, so the ends are only sentences here.
            let one = format!(
                "PTP path delay jumped: {} µs to {} µs, leader {LEADER_A}",
                us(from_ns),
                us(to_ns)
            );
            assert_eq!(event.text(), one);
            if from_ns.unsigned_abs().max(to_ns.unsigned_abs()) > 1 << 60 {
                continue;
            }
            h.clock_event(0, &event);
            let (text, said) = numbered(&h, kind);
            assert_eq!((text, said.message), (one.clone(), 1006));
            h.clock_event(
                0,
                &ClockEvent::PathDelayChanged {
                    leader: LEADER_A.into(),
                    from_ns: to_ns,
                    to_ns: 777_777,
                },
            );
            let (text, said) = numbered(&h, kind);
            assert_eq!(
                text,
                format!(
                    "PTP path delay jumped: {} µs to 778 µs, leader {LEADER_A} (2 changes, \
                     between {} µs and {} µs)",
                    us(to_ns),
                    us(to_ns.min(777_777)),
                    us(to_ns.max(777_777))
                )
            );
            assert_eq!(said.message, 1007);
        }
    }
}

#[test]
fn a_held_step_reads_as_before_and_as_its_details_say() {
    for by_ns in DURATIONS {
        for domain in [0, 110, 255] {
            let mut h = Health::new();
            h.steps_held(0, &[(domain, by_ns)]);
            let (text, said) = numbered(&h, AlertKind::StepHeld);
            assert_eq!(
                text,
                format!(
                    "PTP step held: the leader's time moved beyond --ptp-max-step, and the old \
                     time is kept: by {} ms, domain {domain}",
                    ms(by_ns)
                )
            );
            assert_eq!(said.message, 1010);
        }
    }
}

#[test]
fn an_unlocked_contested_changed_or_thrashing_leader_reads_as_before() {
    let mut h = Health::new();
    run(&mut h, 0, 30, &unlocked(), &[]);
    let (text, said) = numbered(&h, AlertKind::ClockUnlocked);
    assert_eq!(text, "the PTP clock is not locked");
    assert_eq!((said.message, said.details.len()), (1000, 0));
    let leader = format!("{LEADER_A}/1");
    h.clock_event(0, &ClockEvent::Contested { leader });
    let (text, said) = numbered(&h, AlertKind::LeaderContested);
    assert_eq!(
        text,
        format!(
            "PTP leader contested: another host sends as it: {LEADER_A}/1: one numbering with \
             two contents, or two at once; the time may be pulled"
        )
    );
    assert_eq!(said.message, 1003);
    let mut h = Health::new();
    run(&mut h, 0, 1, &locked(LEADER_A), &[]);
    for (s, from, to) in [
        (2, LEADER_A, LEADER_B),
        (4, LEADER_B, LEADER_A),
        (6, LEADER_A, LEADER_B),
        (8, LEADER_B, LEADER_A),
    ] {
        run(&mut h, s, s + 1, &locked(to), &[]);
        // The alert that stands says the newest, its details too.
        let (text, said) = numbered(&h, AlertKind::LeaderChanged);
        assert_eq!(text, format!("the PTP leader changed: from {from} to {to}"));
        assert_eq!(said, Said::leader_changed(from, to));
    }
    let (text, said) = numbered(&h, AlertKind::LeaderThrashing);
    assert_eq!(
        text,
        format!("PTP leader thrashing: 4 changes in 10 min, between {LEADER_B}, {LEADER_A}")
    );
    assert_eq!(said.message, 1002);
}

#[test]
fn excess_traffic_reads_as_before_and_as_its_details_say() {
    let kind = AlertKind::PtpExcessTraffic;
    // Windows of 10 s and a little, as the engine's passes make them.
    for late_ms in [0u64, 1, 7, 333, 499, 500, 501, 999, 1_500] {
        let span_ms = PTP_WINDOW_MS + late_ms;
        let seconds = span_ms as f64 / 1000.0;
        for n in [5u64, 121, 123, 1_235, 6_433, 99_999] {
            let mut h = Health::new();
            let at = |syncs, limited| crate::network::PtpCounts {
                leader_syncs: syncs,
                management_rate_limited: limited,
                ..counts(0, 0, 4)
            };
            h.ptp(0, 0, Some(&at(0, 0)));
            h.ptp(span_ms, 0, Some(&at(n, 0)));
            let rate = n as f64 / seconds;
            let (text, said) = numbered(&h, kind);
            assert_eq!(
                text,
                format!(
                    "PTP traffic beyond what the leader states: Syncs from the leader at \
                     {rate:.1} a second, 0.1 stated"
                )
            );
            assert_eq!(said.message, 1008);
            // The same alert, now for the other reason: number and details go with the text.
            h.ptp(2 * span_ms, 0, Some(&at(n, n)));
            let (text, said) = numbered(&h, kind);
            assert_eq!(
                text,
                format!(
                    "PTP traffic beyond what the leader states: {n} management messages refused \
                     for their rate in {seconds:.0} s"
                )
            );
            assert_eq!(said.message, 1009);
        }
    }
}

#[test]
fn refused_leaders_have_details_while_they_fit() {
    let mut h = Health::new();
    let kind = AlertKind::LeaderRefused;
    let clocks: Vec<String> = (0..14u8)
        .map(|n| identity_text(&[0, 0x1D, 0xC1, 0xFF, 0xFE, 0, 0, n]))
        .collect();
    // Up to past what a message holds, and back.
    for n in [1, 12, 13, 14, 12, 2] {
        h.leaders_refused(0, &clocks[..n]);
        let text = format!(
            "PTP leader refused: not in the trusted-leader list, so it is not followed: {}",
            clocks[..n].join(", ")
        );
        if n <= 12 {
            let (now, said) = numbered(&h, kind);
            assert_eq!((now, said.message, said.details.len()), (text, 1011, n));
        } else {
            let a = &h.alerts()[0];
            assert_eq!((&a.text, &a.said), (&text, &None));
        }
    }
    assert_eq!(h.alerts().len(), 1);
}

// Nanoseconds that read the same are no change: nothing raised, and the alert as it was.
#[test]
fn a_figure_that_reads_the_same_is_no_change() {
    let mut h = Health::new();
    h.steps_held(0, &[(1, 1_500_000)]);
    let before = h.alerts().to_vec();
    assert!(h.steps_held(1, &[(1, 1_500_010)]).is_empty());
    assert_eq!(h.alerts(), before);
    assert!(h.steps_held(2, &[(1, 1_600_000)]).is_empty());
    assert_ne!(h.alerts(), before);
    let (text, said) = numbered(&h, AlertKind::StepHeld);
    assert!(text.contains("by 1.6 ms"), "{text}");
    assert_eq!(said.details[0].number, 1_600_000);
}

#[test]
fn an_alert_without_a_number_says_so() {
    let mut h = Health::new();
    h.stand(AlertKind::Pinned, 0, "".into());
    h.hold(
        AlertKind::StreamsSeenFull,
        true,
        0,
        "200".to_string().into(),
    );
    h.hold(
        AlertKind::StreamsSeenFull,
        true,
        0,
        "201".to_string().into(),
    );
    h.role_changed(0, "pinned primary by anonymous".to_string().into());
    run(&mut h, 0, 30, &locked(LEADER_A), &[link(7, Fine::Missing)]);
    assert_eq!(h.alerts().len(), 4);
    assert!(h.alerts().iter().all(|a| a.said.is_none()));
}

// A leader's name in an event is text like any other.
#[test]
fn a_hostile_name_in_an_event_is_written_once_and_as_it_is() {
    for name in [
        "{by}",
        "{by:ms1}",
        "<img src=x>",
        "\u{202e}\u{2069}",
        "a\nb",
    ] {
        let mut h = Health::new();
        h.clock_event(
            0,
            &ClockEvent::Stepped {
                leader: name.into(),
                by_ns: 1,
            },
        );
        let (text, _) = numbered(&h, AlertKind::LeaderStepped);
        assert_eq!(
            text,
            format!("PTP leader's time jumped: by 0.0 ms, same leader {name}")
        );
    }
}
