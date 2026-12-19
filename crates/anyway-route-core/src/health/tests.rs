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
    for (i, k) in AlertKind::ALL.iter().enumerate() {
        assert_eq!(usize::from(k.number()), i + 1);
    }
}
