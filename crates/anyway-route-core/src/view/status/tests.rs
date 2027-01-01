// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The page's cases for a channel's live state (`page/tests/view.test.mjs`: the counter rises,
//! the dropout rule and `playerStatus`), with the same numbers and the same words.

use super::*;
use crate::view::fixtures::*;
use crate::view::{orphan_ids, subscriptions_of, Device};
use anyway_control_device::model::{
    OcaMediaStreamEndpointState as EpState, OcaMediaStreamEndpointStatus,
};

fn resyncs(id: u32, n: u64) -> CounterEntry {
    CounterEntry {
        id,
        resyncs: n,
        ..CounterEntry::default()
    }
}

/// view.test.mjs's COUNTS_1 and COUNTS_2.
fn counts_1() -> Vec<CounterEntry> {
    vec![resyncs(2, 790)]
}
fn counts_2() -> Vec<CounterEntry> {
    vec![resyncs(2, 1230)]
}

/// An engine with one subscription to `name` (id 2, on two outputs) whose fine state is `fine`.
fn playing(name: &str, fine: u8) -> Device {
    let mut d = with(engine("ws://a/", "A"), vec![sub(2, name, stereo())]);
    d.states = vec![state(2, fine, name)];
    d
}

fn status_of_sub(d: &Device) -> Status {
    let s = subscriptions_of(d);
    player_status(d, s.first())
}

fn read(at_ms: u64, entries: Vec<CounterEntry>) -> CounterRead {
    CounterRead { at_ms, entries }
}

fn entry(id: u32, resyncs: u64, lost: u64, gaps: u64) -> CounterEntry {
    CounterEntry {
        id,
        lost,
        late: 0,
        gaps,
        resyncs,
    }
}

/// "the counts that rose between two reads are the rise, per subscription"
#[test]
fn the_counts_that_rose_are_the_rise() {
    let rises = counter_rises(&counts_1(), &counts_2(), 2_000);
    let r = &rises[&2];
    assert_eq!(r.resyncs, 1230 - 790);
    assert_eq!(r.lost_or_late(), 0);
    assert_eq!(r.gaps, 0);
    assert_eq!(r.ms, 2_000);
    assert!(meets_dropout_rule(r));
    assert!(counter_rises(&[], &counts_2(), 2_000).is_empty());
    assert!(counter_rises(&counts_2(), &counts_1(), 2_000).is_empty());
}

/// "the window's rises add up read by read, a reset losing only its own interval"
#[test]
fn the_window_s_rises_add_up_read_by_read() {
    let at = |t: u64, r: u64, gaps: u64| read(t, vec![entry(2, r, 0, gaps)]);
    let w = window_rises(&[
        at(0, 5, 0),
        at(2_000, 7, 0),
        at(4_000, 1, 0),
        at(6_000, 2, 4),
    ]);
    assert_eq!(
        w[&2],
        Counts {
            resyncs: 3,
            lost: 0,
            late: 0,
            gaps: 4,
            ms: 4_000
        }
    );
}

/// "with dropouts: any resync, or gaps, or lost and late packets past the threshold"
#[test]
fn with_dropouts_past_the_threshold() {
    let rise = |e: CounterEntry| {
        counter_rises(
            &[CounterEntry {
                id: 7,
                ..Default::default()
            }],
            &[e],
            2_000,
        )[&7]
            .clone()
    };
    let e = |resyncs, lost, late, gaps| CounterEntry {
        id: 7,
        lost,
        late,
        gaps,
        resyncs,
    };
    assert!(!meets_dropout_rule(&rise(e(0, 0, 0, 0))));
    assert!(meets_dropout_rule(&rise(e(DROPOUT_RESYNCS, 0, 0, 0))));
    assert!(!meets_dropout_rule(&rise(e(0, 0, 0, DROPOUT_GAPS - 1))));
    assert!(meets_dropout_rule(&rise(e(0, 0, 0, DROPOUT_GAPS))));
    assert!(!meets_dropout_rule(&rise(e(
        0,
        DROPOUT_LOST_OR_LATE - 1,
        0,
        0
    ))));
    let both = rise(e(0, DROPOUT_LOST_OR_LATE - 2, 2, 0));
    assert!(meets_dropout_rule(&both));
    assert_eq!(both.lost_or_late(), DROPOUT_LOST_OR_LATE);
}

/// "a route whose stream has dropouts says so with the count, and is not drawn as a clean one"
#[test]
fn a_stream_with_dropouts_says_so_with_the_count() {
    let mut d = playing("Kitchen line", 3);
    d.counter_reads = vec![read(0, counts_1()), read(2_000, counts_2())];
    let st = status_of_sub(&d);
    assert_eq!(st.kind, StatusKind::Dropouts);
    // The page has read for 2 s only: it says so, not "the last minute".
    assert_eq!(st.words, "Playing with dropouts · 440 in the last 2 s");
    assert_eq!(st.reason, "Kitchen line: 440 resyncs");
    d.counter_reads = vec![read(0, counts_2()), read(2_000, counts_2())];
    assert_eq!(status_of_sub(&d).kind, StatusKind::Playing);
}

/// "the count beside it is the last minute's, each counter in words"
#[test]
fn the_count_beside_it_is_the_last_minute_s() {
    let mut d = playing("Desk", 3);
    // Last read: one resync; the minute: 4 resyncs, 8 packets lost, 1 gap played.
    d.counter_reads = vec![
        read(0, vec![entry(2, 0, 0, 0)]),
        read(58_000, vec![entry(2, 3, 8, 1)]),
        read(60_000, vec![entry(2, 4, 8, 1)]),
    ];
    let st = status_of_sub(&d);
    assert_eq!(st.kind, StatusKind::Dropouts);
    assert_eq!(st.words, "Playing with dropouts · 13 in the last minute");
    assert_eq!(st.reason, "Desk: 4 resyncs, 8 packets lost, 1 gap played");
    d.counter_reads = vec![
        read(0, vec![entry(2, 0, 0, 0)]),
        read(58_000, vec![entry(2, 0, 1, 0)]),
        read(60_000, vec![entry(2, 1, 1, 0)]),
    ];
    assert_eq!(status_of_sub(&d).reason, "Desk: 1 resync, 1 packet lost");
    // Risen earlier in the minute, not in the last read: still with dropouts (no flicker).
    d.counter_reads = vec![
        read(0, vec![entry(2, 0, 0, 0)]),
        read(58_000, vec![entry(2, 4, 8, 1)]),
        read(60_000, vec![entry(2, 4, 8, 1)]),
    ];
    let held = status_of_sub(&d);
    assert_eq!(held.kind, StatusKind::Dropouts);
    assert_eq!(held.words, "Playing with dropouts · 13 in the last minute");
    // A minute that no longer meets the rule: playing again; gaps and lost packets are judged
    // per read only.
    for (lost, gaps) in [(DROPOUT_LOST_OR_LATE - 1, 0), (50, 50), (0, 0)] {
        d.counter_reads = vec![
            read(0, vec![entry(2, 0, 0, 0)]),
            read(58_000, vec![entry(2, 0, lost, gaps)]),
            read(60_000, vec![entry(2, 0, lost, gaps)]),
        ];
        assert_eq!(status_of_sub(&d).kind, StatusKind::Playing, "{lost} {gaps}");
    }
    // Only a receiving subscription is judged by its counts.
    let mut off = playing("x", 1);
    off.counter_reads = vec![read(0, counts_1()), read(2_000, counts_2())];
    assert_eq!(status_of_sub(&off).kind, StatusKind::NoSound);
}

/// "a subscription's state says playing only while the engine says it receives"
#[test]
fn playing_only_while_the_engine_says_it_receives() {
    assert_eq!(
        status_of_sub(&playing("Stage", 3)).kind,
        StatusKind::Playing
    );
    for fine in [1, 2, 4, 5, 6] {
        let st = status_of_sub(&playing("Stage", fine));
        assert_eq!(st.kind, StatusKind::NoSound, "fine {fine}");
        assert_eq!(st.words, "No sound arriving");
        assert!(!st.reason.is_empty());
    }
    // On no output: nothing is wrong.
    let st = status_of_sub(&playing("Stage", 7));
    assert_eq!((st.kind, &*st.words), (StatusKind::Silent, "No outputs"));
    assert!(status_of_sub(&playing("Stage", 1))
        .reason
        .contains("not found on the network"));
    // Announced, and nothing comes: a cable, a switch. The matrix shows the stream as found.
    let announced = seeing(playing("Stage", 1), "Stage", "192.0.2.20");
    assert_eq!(
        status_of_sub(&announced).reason,
        "the stream is found, not playing yet"
    );
    let other = seeing(playing("Stage", 1), "Stage 2", "192.0.2.20");
    assert!(status_of_sub(&other).reason.contains("not found"));
    let mut heard = playing("Stage", 1);
    heard.states[0].last_heard_unix_ms = 1_797_625_169_000;
    // The time it was last heard is its own field: each screen says it in its own local time.
    let st = status_of_sub(&heard);
    assert!(!st.reason.contains("last heard"), "{}", st.reason);
    assert_eq!(st.heard_ms, Some(1_797_625_169_000));
    assert_eq!(
        status_of_sub(&playing("Stage", 1)).heard_ms,
        None,
        "never heard"
    );
    assert!(status_of_sub(&playing("Stage", 6))
        .reason
        .contains("no sound device"));
    assert_eq!(status_of_sub(&playing("Stage", 0)).kind, StatusKind::Silent);
    assert_eq!(
        player_status(&playing("Stage", 3), None).kind,
        StatusKind::Silent
    );
    assert_eq!(
        player_status(&playing("Stage", 3), None).reason,
        "nothing connected"
    );
}

/// "a subscription the page cannot reach is unknown, never playing"
#[test]
fn a_subscription_out_of_reach_is_unknown() {
    let mut d = playing("Stage", 3);
    d.reachable = false;
    let st = status_of_sub(&d);
    assert_eq!(st.kind, StatusKind::Unknown);
    assert_eq!(st.words, "State unknown");
}

/// "without the extension, the standard state decides, and only Running plays"
#[test]
fn without_the_extension_the_standard_state_decides() {
    let with_status = |state: EpState, error_code: u16| {
        let mut d = with(engine("ws://a/", "A"), vec![sub(2, "Stage", stereo())]);
        d.statuses = vec![(2, OcaMediaStreamEndpointStatus { state, error_code })];
        status_of_sub(&d)
    };
    assert_eq!(with_status(EpState::Running, 0).kind, StatusKind::Playing);
    assert_eq!(with_status(EpState::Connected, 0).kind, StatusKind::NoSound);
    assert_eq!(with_status(EpState::Ready, 0).kind, StatusKind::NoSound);
    assert_eq!(with_status(EpState::NotReady, 0).kind, StatusKind::Silent);
    assert!(with_status(EpState::ErrorHalt, 1)
        .reason
        .contains("two sources"));
    assert!(with_status(EpState::ErrorHalt, 2).reason.contains("format"));
    let none = with(engine("ws://a/", "A"), vec![sub(2, "x", stereo())]);
    assert_eq!(status_of_sub(&none).kind, StatusKind::Unknown);
}

/// buildView's rule for a turned-off subscription: off, or unknown when out of reach.
#[test]
fn a_turned_off_subscription_is_off_or_unknown() {
    let d = playing("Stage", 0);
    let s = subscriptions_of(&d).remove(0);
    assert!(!s.on);
    let off = Status {
        kind: StatusKind::Off,
        words: "Off".into(),
        reason: "turned off".into(),
        heard_ms: None,
    };
    assert_eq!(sub_status(&d, &s), off);
    let mut lost = d.clone();
    lost.reachable = false;
    assert_eq!(
        sub_status(&lost, &s),
        Status {
            kind: StatusKind::Unknown,
            ..off
        }
    );
}

#[test]
fn a_send_s_state_is_said_as_the_page_says_it() {
    assert_eq!(send_text(1), "sending");
    assert_eq!(send_text(11), "another device announces its name");
    assert_eq!(send_text(12), "held: over this device's limit");
    assert_eq!(fine_words(8), Some("held: over this device's limit"));
    assert_eq!(send_text(42), "state 42");
}

#[test]
fn kinds_rank_by_severity_and_two_are_problems() {
    use StatusKind::*;
    let mut v = [Playing, Silent, Off, Unknown, Dropouts, NoSound];
    v.sort_by_key(|k| std::cmp::Reverse(k.severity()));
    assert_eq!(v, [NoSound, Dropouts, Unknown, Off, Silent, Playing]);
    assert_eq!(
        v.map(|k| k.is_problem()),
        [true, true, false, false, false, false]
    );
    assert_eq!(serde_json::to_string(&NoSound).unwrap(), "\"nosound\"");
}

#[test]
fn counts_that_fell_are_no_rise() {
    let a = [CounterEntry {
        id: 7,
        lost: 5,
        late: 0,
        gaps: 0,
        resyncs: 0,
    }];
    let b = [CounterEntry {
        id: 7,
        lost: 1,
        late: 0,
        gaps: 0,
        resyncs: 0,
    }];
    assert!(counter_rises(&a, &b, 2_000).is_empty());
}

#[test]
fn lost_and_late_are_kept_apart_and_judged_together() {
    let a = [CounterEntry {
        id: 7,
        lost: 0,
        late: 0,
        gaps: 0,
        resyncs: 0,
    }];
    let b = [CounterEntry {
        id: 7,
        lost: 6,
        late: 4,
        gaps: 0,
        resyncs: 0,
    }];
    let r = &counter_rises(&a, &b, 2_000)[&7];
    assert_eq!((r.lost, r.late, r.lost_or_late()), (6, 4, 10));
    assert!(meets_dropout_rule(r));
}

#[test]
fn the_window_keeps_one_read_at_or_before_its_start() {
    let mut reads = Vec::new();
    for at_ms in [0, 2_000, 61_000, 63_000] {
        take_read(
            &mut reads,
            CounterRead {
                at_ms,
                entries: vec![],
            },
        );
    }
    assert_eq!(
        reads.iter().map(|r| r.at_ms).collect::<Vec<_>>(),
        [2_000, 61_000, 63_000]
    );
}

#[test]
fn a_read_before_a_window_has_passed_drops_none() {
    let mut reads = Vec::new();
    for at_ms in [0, 2_000, 4_000] {
        take_read(
            &mut reads,
            CounterRead {
                at_ms,
                entries: vec![],
            },
        );
    }
    assert_eq!(reads.len(), 3);
    assert!(rises(&reads[..1]).is_empty());
}

#[test]
fn an_orphan_is_a_subscription_on_no_output() {
    let d = with(
        engine("a", "Console"),
        vec![sub(3, "Stagebox A", vec![]), sub(4, "Laptop", stereo())],
    );
    assert_eq!(orphan_ids(&d), [3]);
}

#[test]
fn a_redundant_set_s_second_path_is_its_second() {
    let mut a = sub_in_set(2, "Stage", stereo(), 5);
    a.user_label = "Main".into();
    let b = sub_in_set(9, "Stage", stereo(), 5);
    let d = with(
        engine("a", "Console"),
        vec![b, a, sub(3, "Other", stereo())],
    );
    let s = subscriptions_of(&d);
    assert_eq!(s.len(), 2);
    assert_eq!((s[0].id, s[0].set_id, s[0].label.as_str()), (2, 5, "Main"));
    assert_eq!(s[0].second.as_ref().map(|x| x.id), Some(9));
    assert!(!s[0].adaptation.is_empty());
    assert_eq!((s[1].set_id, s[1].second.clone()), (0, None));
}
