// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! view.test.mjs's clock cases (`clockRows`, `clockRanking`, `clockRankRows`, `clockSummary`,
//! `clockHealthRows`, `formatNs`), discover.test.mjs's idle clock and device.test.mjs's
//! `clockHistoryRows`, same fixtures, same words; and view.test.mjs's leader alarm cases
//! (`leaderAlarms`, `settledAlarms`, `trustedLeaders.now`) and the other clocks' items
//! (`otherClockItem`, as `buildView` gave them).

use super::*;
use crate::view::device_page::device_page;
use crate::view::fixtures::engine;
use anyway_control_face::numbers::clock_known as known;
use anyway_control_face::wire::{ClockEntry, ClockPointEntry, DeviceClockEntry, HealthEntry};

const NONE: &str = "—";

fn by(rows: &[Row]) -> std::collections::BTreeMap<&str, &str> {
    rows.iter()
        .map(|r| (r.label.as_str(), r.value.as_str()))
        .collect()
}

fn labelled<'a>(rows: &'a [Row], label: &str) -> Vec<&'a str> {
    rows.iter()
        .filter(|r| r.label == label)
        .map(|r| r.value.as_str())
        .collect()
}

/// A clock others follow: identity, priority1, class, accuracy, variance.
type Lead = (&'static str, u8, u8, u8, u16);

const DANTE: Lead = ("00-1D-C1-FF-FE-12-34-56", 249, 248, 0xfe, 0xffff);
const COMPUTER: [u16; 5] = [250, 248, 0xfe, 0xffff, 128];

/// view.test.mjs's `clockOf`: `own` serving with these (priority1, class, accuracy, variance,
/// priority2), or none; `leader` followed.
fn clock_of(
    id: &str,
    own: Option<[u16; 5]>,
    settings: u8,
    leader: Option<Lead>,
    domain: u8,
) -> DeviceClockEntry {
    let mut k = known::OWN_IDENTITY;
    if own.is_some() {
        k |= known::OWN_DATASET;
    }
    if leader.is_some() {
        k |= known::LEADER_IDENTITY | known::LEADER_QUALITY;
    }
    let [p1, cls, acc, v, p2] = own.unwrap_or([0; 5]);
    let (lid, lp1, lcls, lacc, lv) = leader.unwrap_or(("", 0, 0, 0, 0));
    DeviceClockEntry {
        clock: ClockEntry {
            domain,
            role: if leader.is_some() { 2 } else { 1 },
            locked: true,
            known: k,
            leader_identity: lid.into(),
            leader_priority1: lp1,
            leader_class: lcls,
            leader_accuracy: lacc,
            leader_variance: lv,
            own_identity: id.into(),
            own_priority1: p1 as u8,
            own_priority2: p2 as u8,
            own_class: cls as u8,
            own_accuracy: acc as u8,
            own_variance: v,
            timestamping: 1,
            ..ClockEntry::default()
        },
        priority1: settings,
        priority2: 128,
        never_lead: false,
    }
}

/// view.test.mjs's `engine(key, name, {clock})`.
fn clocked(key: &str, name: &str, clock: DeviceClockEntry) -> Device {
    let mut d = engine(key, name);
    d.clock = Some(clock);
    d
}

fn ranking(ds: &[&Device]) -> ClockRanking {
    clock_ranking(ds)
}

fn bare_clock(role: u8, domain: u8, locked: bool) -> ClockEntry {
    ClockEntry {
        domain,
        role,
        locked,
        ..ClockEntry::default()
    }
}

#[test]
fn each_clock_field_the_engine_does_not_know_says_unknown() {
    let rows = clock_rows(Some(&bare_clock(2, 0, false)), true, true);
    let b = by(&rows);
    assert_eq!(b["Clock"], "following, not locked yet, domain 0");
    for k in ["Follows", "Offset", "Jitter", "Steadiness", "Timestamping"] {
        assert_eq!(b[k], "unknown", "{k}");
    }
}

#[test]
fn a_following_clock_says_who_it_follows_its_jitter_and_its_timestamping() {
    let c = ClockEntry {
        known: known::LEADER_IDENTITY
            | known::LEADER_QUALITY
            | known::JITTER
            | known::TIMESTAMPING
            | known::OFFSET
            | known::STEADINESS,
        leader_identity: DANTE.0.into(),
        leader_priority1: 128,
        leader_class: 6,
        leader_accuracy: 0x21,
        leader_variance: 0x4e5d,
        offset_ns: -1500,
        jitter_ns: 830,
        steadiness: 0x4e5d,
        timestamping: 2,
        ..bare_clock(2, 0, true)
    };
    let rows = clock_rows(Some(&c), true, true);
    let b = by(&rows);
    assert_eq!(b["Clock"], "following, locked, domain 0");
    assert_eq!(
        b["Follows"],
        "00-1D-C1-FF-FE-12-34-56 (priority1 128, class 6, accuracy 0x21, variance 0x4E5D)"
    );
    assert_eq!(b["Offset"], "−1.5 µs");
    assert_eq!(b["Jitter"], "830 ns");
    assert_eq!(b["Steadiness"], "0x4E5D (offsetScaledLogVariance)");
    assert_eq!(b["Timestamping"], "hardware");
}

#[test]
fn leading_and_alone_are_said_an_engine_not_reached_says_unknown_everywhere() {
    let lead = clock_rows(Some(&bare_clock(1, 3, true)), true, true);
    assert_eq!(
        by(&lead)["Clock"],
        "leading: it serves as a PTP master, domain 3"
    );
    assert_eq!(by(&lead)["Follows"], "nobody: it leads");
    let alone = clock_rows(Some(&bare_clock(3, 3, true)), true, true);
    assert_eq!(
        by(&alone)["Clock"],
        "alone: free-running (no leader), domain 3"
    );
    let lost = clock_rows(Some(&bare_clock(2, 3, true)), false, true);
    assert!(lost.iter().all(|r| r.value.starts_with("unknown")));
    // Not reached, not reported, not read: said so on the first row.
    assert_eq!(lost[0].value, "unknown (not reachable)");
    let c = bare_clock(2, 3, true);
    assert_eq!(
        clock_rows(Some(&c), true, false)[0].value,
        "unknown (not reported by this device)"
    );
    assert_eq!(
        clock_rows(None, true, true)[0].value,
        "unknown (not read yet)"
    );
}

#[test]
fn clocks_are_ranked_as_the_best_master_clock_algorithm_ranks_them_pins_first() {
    let a = clocked(
        "ws://a/",
        "A",
        clock_of(
            "02-00-00-FF-FE-00-00-01",
            Some(COMPUTER),
            250,
            Some(DANTE),
            0,
        ),
    );
    let b = clocked(
        "ws://b/",
        "B",
        clock_of(
            "02-00-00-FF-FE-00-00-09",
            Some([1, 248, 0xfe, 0xffff, 128]),
            1,
            None,
            0,
        ),
    );
    let c = clocked(
        "ws://c/",
        "C",
        clock_of(
            "02-00-00-FF-FE-00-00-05",
            Some([2, 248, 0xfe, 0xffff, 128]),
            2,
            None,
            0,
        ),
    );
    let r = ranking(&[&a, &b, &c]);
    // B (pinned primary) beats C (backup), both beat the Dante unit (249), which beats A (250),
    // whatever the identities.
    assert_eq!(
        r.ranked.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(),
        ["B", "C", "00-1D-C1-FF-FE-12-34-56", "A"]
    );
    assert_eq!(r.total, 4);
    assert_eq!(r.by_engine("ws://a/"), Some(4));
    assert_eq!(r.others().len(), 1);
    assert!(r.others()[0]
        .hint
        .contains("Preferred Leader in Dante Controller"));
    assert_eq!(clock_role(b.clock.as_ref()), "primary");
    assert_eq!(clock_role(a.clock.as_ref()), "auto");
    let rows = clock_rank_rows(&b, &r);
    let rb = by(&rows);
    assert_eq!(rb["Role"], "pinned primary");
    assert_eq!(rb["Rank"], "1 of 4 clocks seen in domain 0");
    assert_eq!(
        rb["Quality"],
        "class 248, accuracy 0xFE, variance 0xFFFF (priority1 1, priority2 128)"
    );
    // In the Clocks tab: the engines' clocks (the other clock's item is still the page's).
    let ds = [a, b, c];
    let v = clocks(&ds);
    assert_eq!(
        v.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(),
        ["A", "B", "C"]
    );
    assert_eq!(v[1].role, "primary");
    assert!(v[1].settable);
}

#[test]
fn the_leader_is_the_grandmaster_the_engines_follow_a_clock_that_serves_beside_it_is_a_rival() {
    // A bench as it was seen: a Dante unit leads at 249; one Pi follows it; a laptop that hears no
    // PTP (its firewall drops UDP 319-320) serves at 250 beside it; another Pi follows only.
    let laptop = clocked(
        "ws://laptop/",
        "Laptop",
        clock_of("02-00-00-FF-FE-00-00-01", Some(COMPUTER), 250, None, 0),
    );
    let pi2 = clocked(
        "ws://pi2/",
        "Pi B",
        clock_of(
            "02-00-00-FF-FE-00-00-02",
            Some([250, 248, 0xfe, 0x5fae, 128]),
            250,
            Some(DANTE),
            0,
        ),
    );
    let pi1 = clocked(
        "ws://pi1/",
        "Pi A",
        clock_of("02-00-00-FF-FE-00-00-03", None, 250, Some(DANTE), 0),
    );
    let r = ranking(&[&laptop, &pi2, &pi1]);
    assert_eq!(
        r.leader(0),
        Some(&Leader {
            identity: DANTE.0.into(),
            name: DANTE.0.into(),
            rank: Some(1),
            followers: vec!["Pi B".into(), "Pi A".into()],
        })
    );
    let lap = clock_summary(&laptop, &r);
    assert_eq!(lap.state, "Rival");
    assert_eq!(lap.rank, "3/3");
    assert!(lap.warning.starts_with(
        "A second master in domain 0: Pi B, Pi A follow 00-1D-C1-FF-FE-12-34-56 (rank 1), the grandmaster"
    ));
    assert!(lap.warning.contains("UDP 319 and 320"));
    assert_eq!(clock_summary(&pi2, &r).state, "Follower");
    assert_eq!(clock_summary(&pi2, &r).rank, "2/3");
    // A clock that only follows has no dataset to rank.
    assert_eq!(
        clock_summary(&pi1, &r),
        ClockSummary {
            state: "Follower".into(),
            offset: NONE.into(),
            rank: NONE.into(),
            warning: String::new(),
            alarm: false,
            title: String::new(),
        }
    );
    // The Dante unit, which the engines follow, is the Leader, at rank 1 of 3 (its item is the
    // page's otherClockItem, from these).
    let dante = &r.others()[0];
    assert_eq!(
        (
            dante.identity.as_str(),
            dante.leads,
            dante.rank,
            dante.total
        ),
        (DANTE.0, true, 1, 3)
    );
    // In the laptop's view too.
    assert!(clock_rank_rows(&laptop, &r)
        .iter()
        .any(|x| x.label == "Warning" && x.value.contains("second master")));
    // Once the laptop hears the network it follows the Dante unit, and is no rival.
    let heard = clocked(
        "ws://laptop/",
        "Laptop",
        clock_of(
            "02-00-00-FF-FE-00-00-01",
            Some(COMPUTER),
            250,
            Some(DANTE),
            0,
        ),
    );
    let r2 = ranking(&[&heard, &pi2, &pi1]);
    assert_eq!(clock_summary(&heard, &r2).state, "Follower");
    // An engine that serves and that the others follow is the Leader, at rank 1.
    let lead = clocked(
        "ws://pi2/",
        "Pi B",
        clock_of(
            "02-00-00-FF-FE-00-00-02",
            Some([128, 248, 0xfe, 0xffff, 128]),
            250,
            None,
            0,
        ),
    );
    let follow = clocked(
        "ws://pi1/",
        "Pi A",
        clock_of(
            "02-00-00-FF-FE-00-00-03",
            None,
            250,
            Some(("02-00-00-FF-FE-00-00-02", 128, 248, 0xfe, 0xffff)),
            0,
        ),
    );
    let r3 = ranking(&[&lead, &follow]);
    assert_eq!(
        clock_summary(&lead, &r3),
        ClockSummary {
            state: "Leader".into(),
            offset: NONE.into(),
            rank: "1/1".into(),
            warning: String::new(),
            alarm: false,
            title: String::new(),
        }
    );
    // Two that serve and none followed: the better ranked leads, the other is a Rival.
    let r4 = ranking(&[&laptop, &lead]);
    assert_eq!(clock_summary(&lead, &r4).state, "Leader");
    assert_eq!(clock_summary(&laptop, &r4).state, "Rival");
    // A clock whose own identity is not known is not said to be a rival.
    let mut unknown = laptop.clone();
    if let Some(c) = unknown.clock.as_mut() {
        c.clock.known &= !known::OWN_IDENTITY;
    }
    assert_eq!(clock_summary(&unknown, &r).state, "Leader");
}

#[test]
fn a_clocks_row_has_no_details_of_its_own_its_name_opens_its_view_which_has_them_all() {
    let a = clocked(
        "ws://a/",
        "A",
        clock_of(
            "02-00-00-FF-FE-00-00-01",
            Some(COMPUTER),
            250,
            Some(DANTE),
            0,
        ),
    );
    let b = clocked(
        "ws://b/",
        "B",
        clock_of(
            "02-00-00-FF-FE-00-00-09",
            Some([1, 248, 0xfe, 0xffff, 128]),
            1,
            None,
            0,
        ),
    );
    let ds = [a, b];
    let v = clocks(&ds);
    let m = crate::view::matrix::matrix(&ds, &Default::default());
    for p in &ds {
        let item = v.iter().find(|c| c.key == p.id).unwrap();
        let page = device_page(&m, &ds, &p.id).unwrap();
        let detail: Vec<String> = page
            .clock
            .rows
            .iter()
            .map(|r| format!("{}: {}", r.label, r.value))
            .collect();
        let overview: Vec<String> = item
            .rows
            .iter()
            .filter(|r| r.label != "Role")
            .map(|r| format!("{}: {}", r.label, r.value))
            .collect();
        assert!(overview.len() >= 5, "{}", overview.join("; "));
        for row in &overview {
            assert!(detail.contains(row), "{} {row} is in its view", p.id);
        }
    }
}

#[test]
fn among_clocks_alike_the_true_quality_decides_then_the_identity() {
    let better = clocked(
        "ws://a/",
        "A",
        clock_of(
            "02-00-00-FF-FE-00-00-09",
            Some([250, 248, 0xfe, 0x4000, 128]),
            250,
            None,
            0,
        ),
    );
    let worse = clocked(
        "ws://b/",
        "B",
        clock_of("02-00-00-FF-FE-00-00-01", Some(COMPUTER), 250, None, 0),
    );
    assert_eq!(
        ranking(&[&worse, &better])
            .ranked
            .iter()
            .map(|x| x.name.as_str())
            .collect::<Vec<_>>(),
        ["A", "B"]
    );
    // An appliance at 128 that is no engine leads every automatic engine.
    let appliance: Lead = ("D8-3A-DD-FF-FE-00-00-01", 128, 248, 0xfe, 0xffff);
    let following = clocked(
        "ws://c/",
        "C",
        clock_of(
            "02-00-00-FF-FE-00-00-03",
            Some(COMPUTER),
            250,
            Some(appliance),
            0,
        ),
    );
    let r = ranking(&[&following]);
    assert_eq!(r.ranked[0].identity, appliance.0);
    assert!(r.others()[0]
        .hint
        .contains("[aes70] enabled = true in its clock.toml"));
}

#[test]
fn a_role_kept_but_not_yet_in_force_two_primaries_and_a_hand_set_pin_are_said() {
    // Kept as primary, still announcing 250 (its clock starts in the role next time).
    let a = clocked(
        "ws://a/",
        "A",
        clock_of("02-00-00-FF-FE-00-00-01", Some(COMPUTER), 1, None, 0),
    );
    let b = clocked(
        "ws://b/",
        "B",
        clock_of(
            "02-00-00-FF-FE-00-00-02",
            Some([1, 248, 0xfe, 0xffff, 128]),
            1,
            None,
            0,
        ),
    );
    let r = ranking(&[&a, &b]);
    let rows = clock_rank_rows(&a, &r);
    assert!(labelled(&rows, "Role")[0].starts_with(
        "pinned primary; its clock still announces priority1 250: the role is taken once its clock has locked"
    ));
    let warnings = labelled(&rows, "Warning");
    assert_eq!(warnings.len(), 2);
    assert!(warnings[0].contains("A and B are both pinned primary"));
    // Both serve, and B ranks first: A is a second master.
    assert!(warnings[1].starts_with("A second master in domain 0: B leads (rank 1)"));
    // A Dante unit set as Preferred Leader by hand, announcing 1 (UNVERIFIED value), beside a pin.
    let dante: Lead = (DANTE.0, 1, DANTE.2, DANTE.3, DANTE.4);
    let c = clocked(
        "ws://c/",
        "C",
        clock_of(
            "02-00-00-FF-FE-00-00-03",
            Some([2, 248, 0xfe, 0xffff, 128]),
            2,
            Some(dante),
            0,
        ),
    );
    let w = clock_rank_rows(&c, &ranking(&[&c]));
    let w = labelled(&w, "Warning");
    assert_eq!(w.len(), 1);
    assert!(w[0].contains("announces priority1 1, as a pinned clock does"));
    // An engine that only follows has no rank of its own.
    let follower = clocked(
        "ws://d/",
        "D",
        clock_of("02-00-00-FF-FE-00-00-04", None, 250, Some(DANTE), 0),
    );
    let fr = clock_rank_rows(&follower, &ranking(&[&follower]));
    assert!(by(&fr)["Rank"].starts_with("unknown"));
    assert_eq!(by(&fr)["Quality"], "unknown");
}

#[test]
fn nanoseconds_are_said_in_a_fitting_unit() {
    assert_eq!(format_ns(0, false), "0 ns");
    assert_eq!(format_ns(999, false), "999 ns");
    assert_eq!(format_ns(1500, false), "1.5 µs");
    assert_eq!(format_ns(2_500_000, true), "+2.5 ms");
    assert_eq!(format_ns(-3_000_000_000, true), "−3.00 s");
    // JavaScript's toFixed: a tie rounds up, a value just under it down.
    assert_eq!(format_ns(1250, false), "1.3 µs");
    assert_eq!(format_ns(1150, false), "1.1 µs");
    assert_eq!(format_ns(1_125_000_000, false), "1.13 s");
    assert_eq!(format_ns(-1500, false), "−1.5 µs");
    assert_eq!(format_ns(i64::MIN, true), "−9223372036.85 s");
}

#[test]
fn a_clock_in_one_row_its_state_in_a_word_its_offset_its_rank_in_its_domain() {
    // view.test.mjs's ranking by hand: "Best" first, the engine second, of three in domain 0.
    let ranked = |identity: &str, engine: Option<&str>, name: &str, rank: usize| Ranked {
        identity: identity.into(),
        engine: engine.map(Into::into),
        name: name.into(),
        domain: 0,
        tuple: [0; 5],
        rank,
    };
    let r = ClockRanking {
        ranked: vec![
            ranked("02-00-00-FF-FE-00-00-0B", None, "Best", 1),
            ranked("02-00-00-FF-FE-00-00-0C", Some("ws://a/"), "A", 2),
            ranked("02-00-00-FF-FE-00-00-0D", None, "Third", 3),
        ],
        total: 3,
        warnings: vec![("ws://a/".into(), "two pins".into())],
        ..ClockRanking::default()
    };
    let c = ClockEntry {
        known: known::OFFSET,
        offset_ns: 412,
        ..bare_clock(2, 0, true)
    };
    let p = clocked(
        "ws://a/",
        "A",
        DeviceClockEntry {
            clock: c.clone(),
            ..DeviceClockEntry::default()
        },
    );
    let with = |f: &dyn Fn(&mut Device)| {
        let mut d = p.clone();
        f(&mut d);
        clock_summary(&d, &r)
    };
    let s = |state: &str, offset: &str, rank: &str, warning: &str| ClockSummary {
        state: state.into(),
        offset: offset.into(),
        rank: rank.into(),
        warning: warning.into(),
        alarm: false,
        title: String::new(),
    };
    assert_eq!(
        clock_summary(&p, &r),
        s("Follower", "+412 ns", "2/3", "two pins")
    );
    let role = |role: u8, locked: bool| {
        move |d: &mut Device| {
            let c = &mut d.clock.as_mut().unwrap().clock;
            c.role = role;
            c.locked = locked;
        }
    };
    assert_eq!(with(&role(2, false)).state, "Locking");
    // A leader's offset is no measure of anything: a dash.
    assert_eq!(with(&role(1, true)).offset, NONE);
    assert_eq!(with(&role(3, true)).state, "Free-run");
    assert_eq!(with(&|d| d.reachable = false), s(NONE, NONE, NONE, ""));
    assert_eq!(
        with(&|d| {
            d.id = "ws://b/".into();
            d.clock.as_mut().unwrap().clock.known = 0;
        })
        .offset,
        NONE
    );
    assert_eq!(with(&|d| d.id = "ws://b/".into()).rank, NONE);
}

#[test]
fn the_clocks_health_adds_the_path_delay_the_jitters_range_and_the_leaders_changes() {
    let h = HealthEntry {
        known: 1 | 4,
        path_delay_ns: 31_000,
        jitter_min_ns: 400,
        jitter_max_ns: 900,
        leader_changes: 2,
        ..HealthEntry::default()
    };
    let rows = clock_health_rows(Some(&h), true, true);
    let b = by(&rows);
    assert_eq!(b["Path delay"], "31.0 µs");
    assert_eq!(b["Jitter, last minute"], "400 ns to 900 ns");
    assert_eq!(b["Leader changes"], "2");
    assert!(clock_health_rows(None, true, true)
        .iter()
        .all(|r| r.value == "unknown"));
    assert!(
        clock_health_rows(Some(&HealthEntry::default()), false, true)
            .iter()
            .all(|r| r.value == "unknown")
    );
    assert!(clock_health_rows(Some(&h), true, false)
        .iter()
        .all(|r| r.value == "unknown (not reported by this engine)"));
}

#[test]
fn each_ptp_domain_is_ranked_on_its_own_and_pins_in_two_domains_are_not_a_collision() {
    let pin = |key: &str, name: &str, id: &str, domain: u8| {
        clocked(
            key,
            name,
            clock_of(id, Some([1, 248, 0xfe, 0xffff, 128]), 1, None, domain),
        )
    };
    let a = pin("ws://a/", "A", "02-00-00-FF-FE-00-00-01", 0);
    let b = pin("ws://b/", "B", "02-00-00-FF-FE-00-00-02", 110);
    let c = clocked(
        "ws://c/",
        "C",
        clock_of("02-00-00-FF-FE-00-00-03", Some(COMPUTER), 250, None, 110),
    );
    // A hand-set clock at priority1 1 that an engine of domain 110 follows: domain 0's pin is not warned.
    let d = clocked(
        "ws://d/",
        "D",
        clock_of(
            "02-00-00-FF-FE-00-00-04",
            None,
            250,
            Some((DANTE.0, 1, DANTE.2, DANTE.3, DANTE.4)),
            110,
        ),
    );
    let r = ranking(&[&a, &b, &c, &d]);
    assert_eq!(r.by_engine("ws://a/"), Some(1));
    assert_eq!(r.by_engine("ws://b/"), Some(1));
    assert_eq!(r.by_engine("ws://c/"), Some(3));
    assert_eq!((r.total_of(0), r.total_of(110)), (1, 3));
    let rows = |p: &Device| clock_rank_rows(p, &r);
    assert_eq!(
        labelled(&rows(&a), "Rank"),
        ["1 of 1 clocks seen in domain 0"]
    );
    assert_eq!(
        labelled(&rows(&c), "Rank"),
        ["3 of 3 clocks seen in domain 110"]
    );
    assert_eq!(
        labelled(&rows(&a), "Warning").len(),
        0,
        "one primary per domain"
    );
    let bw = rows(&b);
    let bw = labelled(&bw, "Warning");
    assert_eq!(bw.len(), 2);
    assert!(bw[0].contains("announces priority1 1, as a pinned clock does"));
    // B serves while D follows the hand-set clock: B is a second master in domain 110.
    assert!(bw[1]
        .starts_with("A second master in domain 110: D follows 00-1D-C1-FF-FE-12-34-56 (rank 2)"));
    // Two primaries in one domain are.
    let e = pin("ws://e/", "E", "02-00-00-FF-FE-00-00-05", 110);
    let r2 = ranking(&[&a, &b, &e]);
    assert!(labelled(&clock_rank_rows(&e, &r2), "Warning")[0]
        .contains("B and E are both pinned primary in domain 110"));
    assert_eq!(labelled(&clock_rank_rows(&a, &r2), "Warning").len(), 0);
}

#[test]
fn a_clock_that_runs_no_ptp_says_it_idles_not_a_dash_and_not_unknown() {
    let idle = DeviceClockEntry {
        clock: bare_clock(0, 0, false),
        priority1: 250,
        priority2: 128,
        never_lead: false,
    };
    let pi1 = clocked("ws://192.0.2.124:8080/", "Pi 1 route engine", idle.clone());
    let r = ClockRanking::default();
    assert_eq!(
        clock_summary(&pi1, &r),
        ClockSummary {
            state: "Idle".into(),
            offset: NONE.into(),
            rank: NONE.into(),
            warning: String::new(),
            alarm: false,
            title:
                "Idle: no PTP clock runs until a stream is received or sent, or the clock is pinned"
                    .into(),
        }
    );
    let rows = clock_rows(Some(&idle.clock), true, true);
    assert_eq!(by(&rows)["Clock"], format!("idle: {CLOCK_IDLE}, domain 0"));
    assert!(
        !rows.iter().any(|r| r.value.contains("unknown")),
        "no unknown"
    );
    // Not read, or not reached: still a dash, never "Idle".
    let mut unread = pi1.clone();
    unread.clock = None;
    assert_eq!(clock_summary(&unread, &r).state, NONE);
    let mut lost = pi1.clone();
    lost.reachable = false;
    assert_eq!(clock_summary(&lost, &r).state, NONE);
    // The Clocks tab says it too, for both engines.
    let pi2 = clocked("ws://192.0.2.22:65001/", "Pi 2 route engine", idle);
    let v = clocks(&[pi1, pi2]);
    assert_eq!(
        v.iter()
            .map(|c| c.summary.state.as_str())
            .collect::<Vec<_>>(),
        ["Idle", "Idle"]
    );
}

#[test]
fn the_clocks_last_minutes_are_summed_up_locked_seconds_path_delay_and_jitter_ranges() {
    let pt = |locked: bool, delay: i64, jitter: i64, k: u16| ClockPointEntry {
        role: 2,
        locked,
        known: k,
        path_delay_ns: delay,
        jitter_ns: jitter,
        leader: "L".into(),
        ..ClockPointEntry::default()
    };
    let rows = clock_history_rows(&[
        pt(true, 12000, 300, 2 | 4),
        pt(true, 40000, 900, 2 | 4),
        pt(false, 0, 0, 0),
    ]);
    let r = |label: &str, value: &str| Row {
        label: label.into(),
        value: value.into(),
    };
    assert_eq!(
        rows,
        [
            r("Last 3 s", "locked 2 s of 3"),
            r("Path delay, last 3 s", "12.0 µs to 40.0 µs"),
            r("Jitter, last 3 s", "300 ns to 900 ns"),
        ]
    );
    assert_eq!(clock_history_rows(&[]), []);
    let idle = ClockPointEntry {
        role: 0,
        ..pt(false, 0, 0, 0)
    };
    assert_eq!(clock_history_rows(&[idle]), [], "no clock ran");
    // A range none of the points knows is a dash.
    assert_eq!(clock_history_rows(&[pt(true, 0, 0, 0)])[1].value, NONE);
}

#[test]
fn the_clocks_tab_is_each_engines_clock_by_name_its_settable_role_and_rows() {
    let mut a = clocked(
        "ws://a/",
        "Stagebox A",
        clock_of(
            "02-00-00-FF-FE-00-00-01",
            Some([2, 248, 0xfe, 0xffff, 128]),
            2,
            None,
            0,
        ),
    );
    a.health = Some(HealthEntry {
        known: 1,
        path_delay_ns: 900,
        ..HealthEntry::default()
    });
    // An AnywayDevice without the engine object (Anyway Clock): no health rows, a role to set.
    let mut amp = clocked(
        "ws://amp/",
        "Amp rack",
        clock_of("02-00-00-FF-FE-00-00-02", None, 250, None, 0),
    );
    amp.has_engine = Some(false);
    let console = engine("ws://c/", "Console");
    let mut lost = engine("ws://l/", "Laptop");
    lost.reachable = false;
    lost.unsupported = vec!["health".into()];
    let v = clocks(&[lost, console, amp, a]);
    assert_eq!(
        v.iter()
            .map(|x| (x.key.as_str(), x.name.as_str(), x.settable, x.role))
            .collect::<Vec<_>>(),
        [
            ("ws://amp/", "Amp rack", true, "auto"),
            ("ws://c/", "Console", false, "auto"),
            ("ws://l/", "Laptop", false, "auto"),
            ("ws://a/", "Stagebox A", true, "backup"),
        ]
    );
    assert!(!v[0].rows.iter().any(|r| r.label == "Path delay"));
    let a = by(&v[3].rows);
    assert_eq!(a["Role"], "pinned backup");
    assert_eq!(a["Path delay"], "900 ns");
    assert_eq!(by(&v[1].rows)["Clock"], "unknown (not read yet)");
    // Not reachable: said first; the health not reported is said so.
    assert_eq!(by(&v[2].rows)["Clock"], "unknown (not reachable)");
    assert_eq!(
        by(&v[2].rows)["Path delay"],
        "unknown (not reported by this engine)"
    );
}

// ER 1009 5.2, 5.14, 6.4 (F57): a leader that is not an engine, a Dante device found, or a clock
// trusted on this page is an "unknown leader" (fail), saying why it won; a known leader that
// wins on priority1 under 128 without being a pin is a "leader by priority" (fail).
const STRANGER: Lead = ("02-00-00-FF-FE-AA-BB-CC", 0, 248, 0xfe, 0xffff);

fn followers(leader: Lead) -> Vec<Device> {
    vec![
        clocked(
            "ws://a/",
            "A",
            clock_of(
                "02-00-00-FF-FE-00-00-01",
                Some(COMPUTER),
                250,
                Some(leader),
                0,
            ),
        ),
        clocked(
            "ws://b/",
            "B",
            clock_of("02-00-00-FF-FE-00-00-02", None, 250, Some(leader), 0),
        ),
    ]
}

fn alarms_of(ds: &[Device], known: &[&str], dante: &[&str]) -> Vec<LeaderAlarm> {
    let list: Vec<&Device> = ds.iter().collect();
    let k: Vec<String> = known.iter().map(|x| x.to_string()).collect();
    let d: Vec<String> = dante.iter().map(|x| x.to_string()).collect();
    leader_alarms(&list, &clock_ranking(&list), &k, &d)
}

fn texts(a: &[LeaderAlarm]) -> Vec<(&str, &str)> {
    a.iter().map(|x| (x.kind, x.text.as_str())).collect()
}

#[test]
fn an_unknown_leader_at_priority1_under_128_is_a_fail_saying_it_won_by_priority() {
    let ds = followers(STRANGER);
    let a = alarms_of(&ds, &[], &[]);
    assert_eq!(
        texts(&a),
        [(
            "unknown",
            "unknown leader 02-00-00-FF-FE-AA-BB-CC: won by priority (priority1 0)"
        )]
    );
    assert_eq!(a[0].clock, "clock:02-00-00-FF-FE-AA-BB-CC");
    // As an alert of its own, and on its clock's item in the Clocks tab.
    let o = ClockOptions {
        now: 5_000,
        ..ClockOptions::default()
    };
    let alert = &crate::view::alerts::alerts(&ds, &o)[0];
    assert_eq!(
        (
            alert.level.as_str(),
            alert.engine.as_str(),
            alert.about.as_str(),
            alert.since_ms
        ),
        ("fail", "Clocks", "domain 0", 5_000)
    );
    let tab = clocks_tab(&ds, &o);
    let item = tab
        .items
        .iter()
        .find(|c| c.key == "clock:02-00-00-FF-FE-AA-BB-CC")
        .unwrap();
    assert_eq!(item.summary.state, "Leader");
    assert!(item.summary.alarm);
    assert!(item.summary.warning.starts_with("unknown leader"));
    assert!(item
        .rows
        .iter()
        .any(|r| r.label == "Alarm" && r.value.contains("won by priority")));
}

#[test]
fn an_unknown_leader_that_wins_on_quality_says_so() {
    let gnss: Lead = (STRANGER.0, 128, 6, 0x21, 0x4e5d);
    assert_eq!(
        texts(&alarms_of(&followers(gnss), &[], &[])),
        [(
            "unknown",
            "unknown leader 02-00-00-FF-FE-AA-BB-CC: won by quality (class 6, accuracy 0x21, priority1 128)"
        )]
    );
}

#[test]
fn a_trusted_leader_is_known_at_priority1_under_128_and_no_pin_it_leads_by_priority() {
    let known = [STRANGER.0];
    assert_eq!(
        texts(&alarms_of(&followers(STRANGER), &known, &[])),
        [(
            "priority",
            "leader by priority 02-00-00-FF-FE-AA-BB-CC: priority1 0, not a pin"
        )]
    );
    // Hand-set as a pin (priority1 1 or 2): no alarm.
    let pinned = followers((STRANGER.0, 1, 248, 0xfe, 0xffff));
    assert_eq!(alarms_of(&pinned, &known, &[]), []);
    // But a stranger announcing a pin's priority1 is still unknown, and won by priority.
    assert_eq!(
        texts(&alarms_of(&pinned, &[], &[])),
        [(
            "unknown",
            "unknown leader 02-00-00-FF-FE-AA-BB-CC: won by priority (priority1 1)"
        )]
    );
}

#[test]
fn a_known_leader_that_wins_on_priority1_over_a_better_clock_leads_by_priority() {
    let leader: Lead = (STRANGER.0, 128, 248, 0xfe, 0xffff);
    let ds = vec![clocked(
        "ws://a/",
        "A",
        clock_of(
            "02-00-00-FF-FE-00-00-01",
            Some([250, 6, 0x21, 0x4e5d, 128]),
            250,
            Some(leader),
            0,
        ),
    )];
    assert_eq!(
        texts(&alarms_of(&ds, &[STRANGER.0], &[])),
        [(
            "priority",
            "leader by priority 02-00-00-FF-FE-AA-BB-CC: priority1 128 over A, a better clock (class 6)"
        )]
    );
}

#[test]
fn an_engine_or_a_dante_device_found_that_leads_raises_no_alarm() {
    let pin = clocked(
        "ws://p/",
        "P",
        clock_of(
            "02-00-00-FF-FE-00-00-09",
            Some([1, 248, 0xfe, 0xffff, 128]),
            1,
            None,
            0,
        ),
    );
    let f = clocked(
        "ws://f/",
        "F",
        clock_of(
            "02-00-00-FF-FE-00-00-03",
            None,
            250,
            Some(("02-00-00-FF-FE-00-00-09", 1, 248, 0xfe, 0xffff)),
            0,
        ),
    );
    assert_eq!(alarms_of(&[pin, f], &[], &[]), []);
    let mut dante = followers(DANTE);
    assert_eq!(alarms_of(&dante, &[], &[DANTE.0]), []);
    // Found by DNS-SD as a Dante device: the alerts have none of the controller's own, and its
    // item is named by the device.
    let mut aid = [0u8; 16];
    aid[..8].copy_from_slice(&[0x00, 0x1d, 0xc1, 0xff, 0xfe, 0x12, 0x34, 0x56]);
    dante[0].devices_found = vec![anyway_control_face::wire::FoundDeviceEntry {
        name: "Stagebox".into(),
        address: "192.0.2.40".into(),
        aid,
        caps: 1 << anyway_control_face::numbers::caps::DANTE_FOUND,
        ..Default::default()
    }];
    let o = ClockOptions::default();
    assert!(crate::view::alerts::alerts(&dante, &o)
        .iter()
        .all(|a| a.engine != "Clocks"));
    let tab = clocks_tab(&dante, &o);
    let item = tab.items.last().unwrap();
    assert_eq!(
        (item.key.as_str(), item.name.as_str(), item.summary.alarm),
        ("clock:00-1D-C1-FF-FE-12-34-56", "Stagebox", false)
    );
}

#[test]
fn trusting_the_leaders_seen_now_lists_each_domains_leader() {
    let tab = clocks_tab(&followers(STRANGER), &ClockOptions::default());
    assert_eq!(tab.leaders_now, [STRANGER.0]);
}

#[test]
fn a_leader_alarm_is_listed_once_it_has_stood_its_settling_time_with_a_steady_id_and_since() {
    let ds = followers(STRANGER);
    let mut seen: Vec<(String, u64)> = Vec::new();
    let mut at = |now: u64| {
        let o = ClockOptions {
            seen: seen.clone(),
            now,
            settle_ms: 10_000,
            ..ClockOptions::default()
        };
        seen = clocks_tab(&ds, &o).seen;
        crate::view::alerts::alerts(&ds, &o)
            .into_iter()
            .filter(|a| a.engine == "Clocks")
            .collect::<Vec<_>>()
    };
    assert_eq!(
        at(1_000),
        [],
        "not yet: a leading engine may be out of reach a moment"
    );
    let a = at(11_000);
    assert_eq!(
        (a[0].id.as_str(), a[0].key.as_str(), a[0].since_ms),
        (
            "clocks#unknown-0-02-00-00-FF-FE-AA-BB-CC#0",
            "clocks#unknown-0-02-00-00-FF-FE-AA-BB-CC#0",
            1_000
        )
    );
    assert_eq!(at(20_000)[0].since_ms, 1_000, "since holds across draws");
    // It opens its clock's view.
    assert_eq!(
        a[0].opens,
        crate::view::lock::Target::Value {
            of: crate::view::lock::ValueOf::Clock {
                device: "clock:02-00-00-FF-FE-AA-BB-CC".into()
            }
        }
    );
    // Gone (the leader trusted, say): forgotten, so a new one settles again.
    let o = ClockOptions {
        known: vec![STRANGER.0.into()],
        seen: vec![("clocks#unknown-0-02-00-00-FF-FE-AA-BB-CC#0".into(), 1_000)],
        now: 21_000,
        settle_ms: 10_000,
    };
    // Now a leader by priority: another alarm, which settles anew.
    let (_, now) = alarms(&ds, &o);
    assert_eq!(now.raised, []);
    assert_eq!(
        now.seen,
        [(
            "clocks#priority-0-02-00-00-FF-FE-AA-BB-CC#0".to_string(),
            21_000
        )]
    );
}

#[test]
fn the_other_clocks_are_after_the_engines_each_leader_or_rival_with_how_to_set_it() {
    let a = clocked(
        "ws://a/",
        "A",
        clock_of(
            "02-00-00-FF-FE-00-00-01",
            Some(COMPUTER),
            250,
            Some(DANTE),
            0,
        ),
    );
    let b = clocked(
        "ws://b/",
        "B",
        clock_of(
            "02-00-00-FF-FE-00-00-09",
            Some([1, 248, 0xfe, 0xffff, 128]),
            1,
            None,
            0,
        ),
    );
    let trusted = ClockOptions {
        known: vec![DANTE.0.into()],
        ..ClockOptions::default()
    };
    let tab = clocks_tab(&[a, b], &trusted);
    assert_eq!(
        tab.items
            .iter()
            .map(|x| (x.name.as_str(), x.settable))
            .collect::<Vec<_>>(),
        [
            ("A", true),
            ("B", true),
            ("Other clock 00-1D-C1-FF-FE-12-34-56", false)
        ]
    );
    // A follows the Dante unit while B serves at a pin: the Dante unit leads (most follow it).
    let d = &tab.items[2];
    assert_eq!(
        by(&d.rows),
        [
            ("Rank", "2"),
            (
                "Quality",
                "class 248, accuracy 0xFE, variance 0xFFFF (priority1 249)"
            ),
            ("Set by", "a Dante device: Anyway cannot set it. To pin it, make it Preferred Leader in Dante Controller."),
        ]
        .into_iter()
        .collect()
    );
    assert_eq!(
        (d.summary.state.as_str(), d.summary.rank.as_str()),
        ("Leader", "2/3")
    );
    // A clock followed beside the leader is a Rival, with the second master's warning.
    let laptop = clocked(
        "ws://l/",
        "Laptop",
        clock_of("02-00-00-FF-FE-00-00-01", None, 250, Some(DANTE), 0),
    );
    let pi = |k: &str, n: &str, id: &str| {
        clocked(
            k,
            n,
            clock_of(id, None, 250, Some((STRANGER.0, 128, 248, 0xfe, 0xffff)), 0),
        )
    };
    let tab = clocks_tab(
        &[
            laptop,
            pi("ws://p/", "Pi A", "02-00-00-FF-FE-00-00-02"),
            pi("ws://q/", "Pi B", "02-00-00-FF-FE-00-00-03"),
        ],
        &ClockOptions {
            known: vec![DANTE.0.into(), STRANGER.0.into()],
            ..ClockOptions::default()
        },
    );
    let rival = tab
        .items
        .iter()
        .find(|x| x.key == format!("clock:{}", DANTE.0))
        .unwrap();
    assert_eq!(rival.summary.state, "Rival");
    assert!(rival
        .summary
        .warning
        .starts_with("A second master in domain 0: Pi A, Pi B follow 02-00-00-FF-FE-AA-BB-CC"));
    assert_eq!(
        labelled(&rival.rows, "Warning"),
        [rival.summary.warning.as_str()]
    );
}

#[test]
fn a_clock_is_followed_by_the_engines_that_follow_it_in_its_domain_even_unranked() {
    // B and A follow the Dante unit in domain 0 (listed by name); C follows it in domain 110;
    // D follows a clock whose quality it has not said (not ranked); E's leader identity is not
    // known (no follower).
    let a = clocked(
        "ws://a/",
        "A",
        clock_of("02-00-00-FF-FE-00-00-01", None, 250, Some(DANTE), 0),
    );
    let mut b = clocked(
        "ws://b/",
        "",
        clock_of("02-00-00-FF-FE-00-00-02", None, 250, Some(DANTE), 0),
    );
    b.found_name = "Bench B".into();
    let c = clocked(
        "ws://c/",
        "C",
        clock_of("02-00-00-FF-FE-00-00-03", None, 250, Some(DANTE), 110),
    );
    let mut d = clocked(
        "ws://d/",
        "D",
        clock_of("02-00-00-FF-FE-00-00-04", None, 250, Some(STRANGER), 0),
    );
    if let Some(x) = d.clock.as_mut() {
        x.clock.known &= !known::LEADER_QUALITY;
    }
    let mut e = clocked(
        "ws://e/",
        "E",
        clock_of("02-00-00-FF-FE-00-00-05", None, 250, Some(STRANGER), 0),
    );
    if let Some(x) = e.clock.as_mut() {
        x.clock.known &= !known::LEADER_IDENTITY;
    }
    let tab = clocks_tab(&[d, c, b, a, e], &ClockOptions::default());
    assert_eq!(
        tab.followed_by,
        [
            (DANTE.0.to_string(), "A, Bench B".to_string()),
            (STRANGER.0.to_string(), "D".to_string()),
        ]
    );
}
