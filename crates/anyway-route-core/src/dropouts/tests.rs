// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Simulation tests: one stream of 1 ms packets at 48 kHz, sampled every 50 ms as the engine's
//! passes sample it, with gaps of each kind put in by hand.

use super::*;
use crate::seeds::seeds;

/// 2026-12-13T14:00:00.000Z: the wall clock at `now` 0.
const BASE: u64 = 1_797_170_400_000;
/// An engine pass.
const PASS: u64 = 50;
const RATE: u32 = 48_000;
/// Paradiso's resampler reads this far past the frame it plays.
const REACH: u32 = 32;
/// The same, in ms: the margin is short by this much more than the silence played.
const REACH_MS: f64 = 32.0 / 48.0;
/// What one 50 ms pass of blocks reads beyond the frames it plays: five blocks' reach.
const OVERLAP: u64 = 5 * 64;

fn stage(id: u32) -> String {
    format!("Stage {id}")
}

struct Sim {
    d: Dropouts,
    now: u64,
    s: Sample,
    /// Every line said, oldest first.
    said: Vec<(u32, String)>,
}

/// Subscription 1, receiving from time 0 on session 1 and feed 1.
fn sim() -> Sim {
    let mut sim = Sim {
        d: Dropouts::new(),
        now: 0,
        s: Sample {
            session: 1,
            feed: 1,
            margin_ms: Some(2.0),
            reach_frames: REACH,
            rate: RATE,
            packet_frames: 48,
            ..Sample::default()
        },
        said: Vec::new(),
    };
    sim.state(Fine::Found);
    let lines = sim.d.sample(0, BASE, 1, &sim.s);
    sim.keep(lines);
    sim.state(Fine::Receiving);
    sim
}

impl Sim {
    fn keep(&mut self, lines: Vec<String>) {
        self.said.extend(lines.into_iter().map(|l| (1, l)));
    }

    /// One pass later, with the sample changed by `f`.
    fn pass(&mut self, f: impl FnOnce(&mut Sample)) {
        self.now += PASS;
        let before = self.s.underrun_frames;
        f(&mut self.s);
        let missed_ms = self.s.underrun_frames.saturating_sub(before) / 48;
        if self.s.margin_ms.is_some() {
            self.s.played_ms += PASS.saturating_sub(missed_ms) as f64;
        }
        let lines = self.d.sample(self.now, BASE + self.now, 1, &self.s);
        self.keep(lines);
    }

    /// Packets arriving in time for `ms`.
    fn play(&mut self, ms: u64) {
        for _ in 0..ms / PASS {
            self.pass(|s| {
                s.packets += PASS;
                s.margin_ms = Some(2.0);
            });
        }
    }

    /// No packets for `ms`: the player reads past the newest frame, a pass's worth at a time.
    fn outage(&mut self, ms: u64) {
        for k in 1..=ms / PASS {
            self.pass(|s| {
                s.underrun_frames += PASS * 48 + OVERLAP;
                s.margin_ms = Some(-((k * PASS) as f64) - REACH_MS);
            });
        }
    }

    /// Packets again, the `lost` that did not come counted at the first.
    fn resume(&mut self, lost: u64) {
        self.pass(|s| {
            s.lost += lost;
            s.packets += PASS;
            s.margin_ms = Some(2.0);
        });
    }

    /// `n` packets lost in one pass while the next came in time: played as faded silence.
    fn holes(&mut self, n: u64) {
        self.pass(|s| {
            s.lost += n;
            s.packets += PASS - n;
            s.margin_ms = Some(2.0);
        });
    }

    fn state(&mut self, fine: Fine) {
        let lines = self.d.state(self.now, BASE + self.now, 1, fine);
        self.keep(lines);
    }

    fn dropouts(&self) -> Vec<&str> {
        self.said
            .iter()
            .map(|(_, l)| l.as_str())
            .filter(|l| l.starts_with("dropout"))
            .collect()
    }

    fn counters(&self) -> Counters {
        self.d.counters(1).expect("counted")
    }
}

#[test]
fn a_gap_of_1_3_s_leaves_one_line_with_its_start_length_and_loss() {
    let mut sim = sim();
    sim.play(47 * 60_000);
    sim.outage(1_300);
    sim.resume(1_284);
    assert!(sim.dropouts().is_empty(), "said before it ended");
    sim.play(5_000);
    assert_eq!(
        sim.dropouts(),
        ["dropout: 1.30 s without audio from 2026-12-13T14:47:00.000Z, 1284 packets lost"]
    );
    let total = sim.counters().since_start;
    assert_eq!((total.dropouts, total.dropout_ms), (1, 1_300));
    assert_eq!(total.lost, 1_284);
    assert_eq!(total.received, 47 * 60_000 + 50 + 5_000);
    assert_eq!(sim.counters().since_receiving, total);
}

#[test]
fn a_gap_under_20_ms_leaves_none_and_is_counted() {
    let mut sim = sim();
    sim.play(1_000);
    sim.holes(19);
    sim.play(1_000);
    // 15 ms read past the newest frame.
    sim.pass(|s| {
        s.underrun_frames += 15 * 48;
        s.margin_ms = Some(-15.0);
    });
    sim.play(1_000);
    // The resampler reaching past the newest frame now and then is not silence, however long.
    for _ in 0..400 {
        sim.pass(|s| {
            s.packets += PASS;
            s.underrun_frames += 30;
            s.margin_ms = Some(-0.5);
        });
    }
    // A packet that came after a later one, in time: covered.
    sim.pass(|s| {
        s.lost += 1;
        s.packets += PASS - 1;
    });
    sim.pass(|s| {
        s.lost -= 1;
        s.reordered += 1;
        s.packets += PASS + 1;
    });
    sim.play(1_000);
    assert!(sim.dropouts().is_empty(), "{:?}", sim.said);
    let total = sim.counters().since_start;
    assert_eq!((total.lost, total.reordered, total.dropouts), (19, 1, 0));
}

#[test]
fn ten_gaps_in_a_second_leave_one_line_and_fold_the_rest() {
    let mut sim = sim();
    sim.play(1_000);
    for _ in 0..10 {
        sim.holes(30);
        sim.play(50);
    }
    assert_eq!(
        sim.dropouts(),
        ["dropout: 30 ms without audio from 2026-12-13T14:00:01.050Z, 30 packets lost"]
    );
    let total = sim.counters().since_start;
    assert_eq!((total.dropouts, total.dropout_ms), (10, 300));
    // Nothing more is said until the next gap, ten seconds after the line or later.
    sim.play(20_000);
    assert_eq!(sim.dropouts().len(), 1);
    sim.holes(40);
    sim.play(50);
    assert_eq!(
        sim.dropouts()[1],
        "dropout: 40 ms without audio from 2026-12-13T14:00:22.050Z, 40 packets lost; \
         9 more dropouts since the last such line, 270 ms without audio in all, \
         the latest from 2026-12-13T14:00:01.950Z"
    );
}

#[test]
fn gaps_folded_and_not_yet_said_are_said_at_stop() {
    let mut sim = sim();
    sim.play(1_000);
    for _ in 0..3 {
        sim.holes(30);
        sim.play(50);
    }
    let stopped = sim.d.stop(sim.now, BASE + sim.now);
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0].0, 1);
    assert!(
        stopped[0].1.ends_with(
            "3 dropouts, 90 ms without audio in all \
             (the last 2, 60 ms, not said before, the latest from 2026-12-13T14:00:01.250Z)"
        ),
        "{stopped:?}"
    );
}

#[test]
fn a_gap_that_runs_into_missing_is_reported_once() {
    let mut sim = sim();
    sim.play(1_000);
    sim.outage(2_050);
    // The resolver calls it missing.
    sim.state(Fine::Missing);
    assert_eq!(
        sim.dropouts(),
        ["dropout: 2.05 s without audio from 2026-12-13T14:00:01.000Z, until it stopped receiving"]
    );
    // It comes back: the packets it lost are counted, the gap is not said again.
    sim.outage(5_000);
    sim.resume(7_100);
    sim.state(Fine::Receiving);
    sim.play(20_000);
    assert_eq!(sim.dropouts().len(), 1, "{:?}", sim.said);
    let counters = sim.counters();
    assert_eq!(counters.since_start.dropouts, 1);
    assert_eq!(counters.since_start.lost, 7_100);
    assert_eq!(counters.since_receiving.lost, 0);
    assert_eq!(counters.since_receiving.dropouts, 0);
}

#[test]
fn counters_survive_a_resync_and_a_rejoin() {
    let mut sim = sim();
    sim.play(1_000);
    sim.pass(|s| {
        s.resyncs += 1;
        s.packets += PASS;
    });
    sim.holes(5);
    sim.state(Fine::Missing);
    // Joined again: a new session and a new feed, each counting from zero, the feed's player
    // having read silence before its first packet.
    sim.pass(|s| {
        *s = Sample {
            session: 2,
            feed: 2,
            underrun_frames: 5_000,
            margin_ms: Some(-100.0),
            ..s.clone()
        };
        s.packets = 0;
        s.lost = 0;
        s.resyncs = 0;
    });
    sim.state(Fine::Receiving);
    let began = BASE + sim.now;
    sim.play(500);
    sim.pass(|s| {
        s.resyncs += 1;
        s.packets += PASS;
    });
    assert!(sim.dropouts().is_empty(), "{:?}", sim.said);
    let c = sim.counters();
    assert_eq!(c.since_start.received, 1_000 + 50 + 45 + 500 + 50);
    assert_eq!(c.since_start.resyncs, 2);
    assert_eq!(c.since_start.lost, 5);
    assert_eq!(c.since_receiving.received, 550);
    assert_eq!(c.since_receiving.resyncs, 1);
    assert_eq!(c.since_receiving.lost, 0);
    assert_eq!(c.receiving_since_unix_ms, Some(began));
}

#[test]
fn final_counts_are_said_when_it_stops_receiving_and_at_stop() {
    let mut sim = sim();
    sim.play(1_000);
    sim.holes(30);
    sim.play(50);
    sim.state(Fine::Disabled);
    assert_eq!(
        sim.said.last().map(|(_, l)| l.as_str()),
        Some(
            "stopped receiving after 1 s: 1070 packets received, 30 lost, 0 late, \
             0 reordered, 0 resyncs; 1 dropout, 30 ms without audio in all"
        )
    );
    let stopped = sim.d.stop(sim.now, BASE + sim.now);
    assert_eq!(
        stopped,
        [(
            1,
            "the engine is stopping: since it started, 1070 packets received, 30 lost, 0 late, \
             0 reordered, 0 resyncs; 1 dropout, 30 ms without audio in all"
                .to_string()
        )]
    );
    // Counts stay readable after the stop.
    assert_eq!(sim.counters().since_start.received, 1_070);
}

#[test]
fn a_subscription_removed_while_receiving_says_its_counts_and_is_forgotten() {
    let mut sim = sim();
    sim.play(2_000);
    let lines = sim.d.remove(sim.now, BASE + sim.now, 1);
    assert_eq!(
        lines,
        [
            "stopped receiving after 2 s: 2000 packets received, 0 lost, 0 late, 0 reordered, \
          0 resyncs; no dropouts"
        ]
    );
    assert_eq!(sim.d.counters(1), None);
}

#[test]
fn a_pass_in_which_no_block_was_played_neither_ends_nor_splits_a_gap() {
    let mut sim = sim();
    sim.play(1_000);
    sim.outage(500);
    // The card played nothing this pass, then two passes' worth at once.
    sim.pass(|s| s.margin_ms = None);
    sim.pass(|s| {
        s.underrun_frames += 2 * (PASS * 48 + OVERLAP);
        s.margin_ms = Some(-600.0 - REACH_MS);
    });
    sim.resume(600);
    sim.play(1_000);
    assert_eq!(
        sim.dropouts(),
        ["dropout: 600 ms without audio from 2026-12-13T14:00:01.000Z, 600 packets lost"]
    );
}

#[test]
fn a_reorder_across_a_pass_boundary_that_the_playout_covered_is_no_dropout() {
    let mut sim = sim();
    sim.play(1_000);
    // 25 packets overtaken at the end of a pass: counted lost for now.
    sim.pass(|s| {
        s.lost += 25;
        s.packets += PASS - 25;
    });
    // They arrive in the next, in time.
    sim.pass(|s| {
        s.lost -= 25;
        s.reordered += 25;
        s.packets += PASS + 25;
    });
    sim.play(1_000);
    assert!(sim.dropouts().is_empty(), "{:?}", sim.said);
    let total = sim.counters().since_start;
    assert_eq!((total.lost, total.reordered, total.dropouts), (0, 25, 0));
}

#[test]
fn a_sequence_jump_is_no_loss_of_time() {
    let mut sim = sim();
    sim.play(1_000);
    // A sender restarted with a new sequence base and no gap that was heard.
    sim.pass(|s| {
        s.lost += 30_000;
        s.packets += PASS;
    });
    sim.play(1_000);
    assert!(sim.dropouts().is_empty(), "{:?}", sim.said);
    assert_eq!(sim.counters().since_start.dropouts, 0);
}

#[test]
fn a_sender_restart_with_a_gap_is_said_without_a_loss_count() {
    let mut sim = sim();
    sim.play(1_000);
    sim.outage(100);
    sim.pass(|s| {
        s.lost += 30_000;
        s.packets += PASS;
    });
    sim.play(1_000);
    assert_eq!(
        sim.dropouts(),
        [
            "dropout: 100 ms without audio from 2026-12-13T14:00:01.000Z, \
          the sender restarted (its packet numbers jumped)"
        ]
    );
    assert_eq!(sim.counters().since_start.dropout_ms, 100);
}

#[test]
fn a_restart_counted_by_paradiso_in_a_gap_is_said_as_one() {
    let mut sim = sim();
    sim.play(1_000);
    sim.outage(200);
    // Packets again, from a sender Paradiso tells restarted (a new SSRC or sequence base):
    // nothing lost.
    sim.pass(|s| {
        s.restarts += 1;
        s.packets += PASS;
        s.margin_ms = Some(2.0);
    });
    sim.play(1_000);
    assert_eq!(
        sim.dropouts(),
        ["dropout: 200 ms without audio from 2026-12-13T14:00:01.000Z, the sender restarted"]
    );
    assert_eq!(sim.counters().since_start.lost, 0);
}

#[test]
fn a_restart_with_no_gap_says_nothing() {
    let mut sim = sim();
    sim.play(1_000);
    sim.pass(|s| {
        s.restarts += 1;
        s.packets += PASS;
        s.margin_ms = Some(2.0);
    });
    sim.play(1_000);
    assert!(sim.dropouts().is_empty(), "{:?}", sim.said);
}

#[test]
fn more_loss_than_a_silence_could_hold_is_not_said_as_loss() {
    let mut sim = sim();
    sim.play(1_000);
    sim.outage(100);
    // More than the 200 ms the gap could hold, less than a clear jump: its length is the
    // silence measured, and the count is not said to be loss.
    sim.pass(|s| {
        s.lost += 900;
        s.resyncs += 1;
        s.packets += PASS;
    });
    sim.play(1_000);
    assert_eq!(
        sim.dropouts(),
        [
            "dropout: 100 ms without audio from 2026-12-13T14:00:01.000Z, \
          900 packets not received (the sender may have restarted), and the playout resynced"
        ]
    );
}

#[test]
fn far_more_loss_than_the_time_the_gap_took_could_hold_is_a_jump_not_a_dropout() {
    let mut sim = sim();
    sim.play(1_000);
    // 2,000 packets counted lost in one pass of 50 ms, with packets on either side: the 100 ms
    // from the pass before the gap to the one that ended it cannot have lost 2 s of audio.
    sim.pass(|s| {
        s.lost += 2_000;
        s.packets += PASS;
    });
    sim.play(50);
    assert!(sim.dropouts().is_empty(), "{:?}", sim.said);
    // Loss a little beyond the time is loss, said as no longer than the time could hold.
    sim.play(20_000);
    sim.pass(|s| {
        s.lost += 120;
        s.packets += PASS;
    });
    sim.play(50);
    let lines = sim.dropouts();
    assert_eq!(lines.len(), 1, "{:?}", sim.said);
    assert!(
        lines[0].starts_with("dropout: 120 ms without audio from ")
            && lines[0].ends_with(", 120 packets lost"),
        "{lines:?}"
    );
}

#[test]
fn a_gap_of_exactly_20_ms_is_a_dropout() {
    let mut sim = sim();
    sim.play(1_000);
    sim.holes(20);
    sim.play(50);
    assert_eq!(
        sim.dropouts(),
        ["dropout: 20 ms without audio from 2026-12-13T14:00:01.050Z, 20 packets lost"]
    );
}

#[test]
fn packets_too_late_to_be_kept_are_said_as_such() {
    let mut sim = sim();
    sim.play(1_000);
    sim.pass(|s| {
        s.late += 25;
        s.packets += PASS;
    });
    sim.play(50);
    assert_eq!(
        sim.dropouts(),
        ["dropout: 25 ms without audio from 2026-12-13T14:00:01.050Z, 25 too late to play"]
    );
}

/// A dropout line at 1 100, then a gap ending `after` ms later.
fn second_gap_ending(after: u64) -> Vec<String> {
    let mut sim = sim();
    sim.play(1_000);
    sim.holes(30);
    sim.play(50);
    sim.play(after - 100);
    sim.holes(30);
    sim.play(50);
    sim.dropouts().iter().map(|l| l.to_string()).collect()
}

#[test]
fn a_dropout_ten_seconds_after_the_last_line_is_said_and_one_sooner_is_folded() {
    assert_eq!(second_gap_ending(10_000).len(), 2);
    assert_eq!(second_gap_ending(9_950).len(), 1);
}

#[test]
fn a_subscription_removed_while_not_receiving_says_its_totals_if_it_counted_any() {
    let mut sim = sim();
    sim.play(1_000);
    sim.state(Fine::Disabled);
    let lines = sim.d.remove(sim.now, BASE + sim.now, 1);
    assert_eq!(
        lines,
        [
            "removed: since the engine started, 1000 packets received, 0 lost, 0 late, \
          0 reordered, 0 resyncs; no dropouts"
        ]
    );
    // One that never counted anything goes without a word.
    let mut d = Dropouts::new();
    d.state(0, BASE, 2, Fine::Missing);
    assert!(d.remove(10, BASE + 10, 2).is_empty());
}

#[test]
fn a_flapping_stream_says_it_stopped_receiving_at_most_every_ten_seconds() {
    let mut sim = sim();
    for _ in 0..5 {
        sim.play(1_000);
        sim.state(Fine::Missing);
        sim.play(100);
        sim.state(Fine::Receiving);
    }
    let stops = |sim: &Sim| {
        sim.said
            .iter()
            .filter(|(_, l)| l.starts_with("stopped receiving"))
            .map(|(_, l)| l.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(stops(&sim).len(), 1, "{:?}", sim.said);
    sim.play(10_000);
    sim.state(Fine::Missing);
    let said = stops(&sim);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[1].ends_with("; 4 more times since the last such line"),
        "{said:?}"
    );
    // Removed straight after a stop that was not said: removal is said all the same.
    sim.state(Fine::Receiving);
    sim.play(1_000);
    sim.state(Fine::Missing);
    sim.state(Fine::Receiving);
    sim.play(1_000);
    let lines = sim.d.remove(sim.now, BASE + sim.now, 1);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("stopped receiving after 1 s: "),
        "{lines:?}"
    );
    assert!(
        lines[0].ends_with("; once more since the last such line"),
        "{lines:?}"
    );
}

/// What goes wrong with the stream, from 1 s in.
#[derive(Clone, Copy, Debug)]
enum Trouble {
    /// The packets of this many ms never arrive.
    Gone(u64),
    /// As Gone, and the playout resyncs when they come again.
    GoneResync(u64),
    /// The packets of this many ms all arrive at its end, in order: late, but kept.
    Stall(u64),
    /// The sender restarts: its packets stop for `gone` ms, and its sequence numbers come back
    /// `by` on.
    Restart { gone: u64, by: u64 },
}

/// A card playing `block`-frame blocks against a stream of 1 ms packets, `offset_ms` behind
/// it, with `trouble` from 1 s in; the engine samples it every `pass_ms`, give or take a few ms
/// (never on a block), for `run_ms`. Returns the lines said and the counts.
fn card(
    block: u64,
    offset_ms: u64,
    pass_ms: u64,
    trouble: Trouble,
    run_ms: u64,
) -> (Vec<String>, Counters) {
    const FROM: u64 = 1_000;
    let offset = offset_ms * 48;
    // When packet n (frames 48n to 48n + 47) arrives, if it does: as its last frame is due.
    let arrives = |n: u64| -> Option<u64> {
        let due = (n + 1) * 48;
        match trouble {
            Trouble::Gone(ms) | Trouble::GoneResync(ms) | Trouble::Restart { gone: ms, .. }
                if (FROM..FROM + ms).contains(&n) =>
            {
                None
            }
            Trouble::Stall(ms) if (FROM..FROM + ms).contains(&n) => Some((FROM + ms) * 48),
            _ => Some(due),
        }
    };
    let mut d = Dropouts::new();
    let mut s = Sample {
        session: 1,
        feed: 1,
        reach_frames: REACH,
        rate: RATE,
        packet_frames: 48,
        offset_ms: Some(offset_ms as f64),
        ..Sample::default()
    };
    d.state(0, BASE, 1, Fine::Receiving);
    let mut lines = Vec::new();
    let mut margin: Option<f64> = None;
    let jitter = [0, 3, 7, 1, 5, 2, 9, 4];
    let mut pass = 0;
    let pass_at = |i: usize| ((i as u64 + 1) * pass_ms + jitter[i % jitter.len()]) * 48 + 5;
    let mut t = offset + block;
    let end = run_ms * 48;
    while t < end || pass_at(pass) < end {
        if t <= pass_at(pass) {
            // A block rendered at t plays up to t - offset, reading 31 frames before and 33
            // past, from what has arrived: the newest frame is one past the newest packet.
            let newest = (0..=t / 48)
                .rev()
                .find(|n| arrives(*n).is_some_and(|a| a <= t))
                .map_or(0, |n| (n + 1) * 48);
            let played = t - offset;
            let first = played.saturating_sub(block + 31);
            s.underrun_frames += (first..played + 33).filter(|f| *f >= newest).count() as u64;
            s.played_ms += newest.min(played).saturating_sub(played - block) as f64 / 48.0;
            let m = (newest as f64 - (played + 32) as f64) / 48.0;
            margin = Some(margin.map_or(m, |x: f64| x.min(m)));
            t += block;
        } else {
            let at = pass_at(pass);
            let came: Vec<u64> = (0..=at / 48)
                .filter(|n| arrives(*n).is_some_and(|a| a <= at))
                .collect();
            let newest = came.last().copied().unwrap_or(0);
            s.packets = came.len() as u64;
            // Sequence numbers: those skipped are counted when a later packet comes.
            s.lost = newest + 1 - s.packets;
            if let Trouble::GoneResync(ms) = trouble {
                s.resyncs = u64::from(newest >= FROM + ms);
            }
            if let Trouble::Restart { gone, by } = trouble {
                // Its packets after the restart are not lost ones: their numbers start afresh.
                if newest >= FROM + gone {
                    s.lost = s.lost - gone + by;
                }
            }
            s.margin_ms = margin.take();
            let now = at / 48;
            lines.extend(d.sample(now, BASE + now, 1, &s));
            pass += 1;
        }
    }
    (lines, d.counters(1).unwrap())
}

#[test]
fn the_threshold_holds_at_every_block_size() {
    for block in [64, 128, 512] {
        for offset in [2, 10] {
            let at = |ms| card(block, offset, 50, Trouble::Gone(ms), 3_000).0;
            for ms in [14, 19] {
                assert!(at(ms).is_empty(), "{block}/{offset}: {ms} ms: {:?}", at(ms));
            }
            for ms in [20, 25, 300] {
                let lines = at(ms);
                assert_eq!(lines.len(), 1, "{block}/{offset}: {ms} ms: {lines:?}");
                assert!(
                    lines[0].starts_with(&format!("dropout: {} without audio", length(ms))),
                    "{block}/{offset}: {ms} ms: {lines:?}"
                );
                assert!(
                    lines[0].ends_with(&format!(", {ms} packets lost")),
                    "{block}/{offset}: {ms} ms: {lines:?}"
                );
            }
        }
    }
}

#[test]
fn an_outage_is_an_outage_whatever_the_link_offset() {
    for offset in [10, 30, 70, 120, 500] {
        for pass in [20, 50] {
            let (lines, _) = card(512, offset, pass, Trouble::Gone(1_300), 4_000);
            assert_eq!(
                lines.len(),
                1,
                "offset {offset} ms, pass {pass} ms: {lines:?}"
            );
            assert!(
                lines[0].starts_with("dropout: 1.30 s without audio from ")
                    && lines[0].ends_with(", 1300 packets lost"),
                "offset {offset} ms, pass {pass} ms: {lines:?}"
            );
        }
    }
}

#[test]
fn a_sequence_jump_is_a_restart_whatever_the_link_offset() {
    for offset in [10, 30, 70, 120, 500] {
        for pass in [20, 50] {
            // No gap in time: nothing to say.
            let restart = Trouble::Restart {
                gone: 0,
                by: 20_000,
            };
            let (lines, counted) = card(512, offset, pass, restart, 4_000);
            assert!(
                lines.is_empty(),
                "offset {offset} ms, pass {pass} ms: {lines:?}"
            );
            assert_eq!(counted.since_start.dropouts, 0);
            // Paradiso's count is passed on as it is.
            assert_eq!(counted.since_start.lost, 20_000);
            // Silent for 600 ms first: a dropout, said as a restart.
            let restart = Trouble::Restart {
                gone: 600,
                by: 20_000,
            };
            let (lines, _) = card(512, offset, pass, restart, 4_000);
            assert_eq!(
                lines.len(),
                1,
                "offset {offset} ms, pass {pass} ms: {lines:?}"
            );
            assert!(
                lines[0].ends_with(", the sender restarted (its packet numbers jumped)"),
                "offset {offset} ms, pass {pass} ms: {lines:?}"
            );
        }
    }
}

#[test]
fn a_silence_with_no_loss_says_no_loss() {
    let mut sim = sim();
    sim.play(1_000);
    sim.outage(100);
    sim.play(1_000);
    assert_eq!(
        sim.dropouts(),
        ["dropout: 100 ms without audio from 2026-12-13T14:00:01.000Z"]
    );
}

#[test]
fn a_stop_not_said_is_said_when_its_ten_seconds_are_up_if_it_did_not_come_back() {
    let mut sim = sim();
    sim.play(1_000);
    sim.state(Fine::Missing);
    sim.play(100);
    sim.state(Fine::Receiving);
    sim.play(2_000);
    // Stops within 10 s of the first line, and stays stopped.
    sim.state(Fine::Missing);
    let stops = |sim: &Sim| {
        sim.said
            .iter()
            .filter(|(_, l)| l.starts_with("stopped receiving"))
            .count()
    };
    assert_eq!(stops(&sim), 1);
    sim.play(7_000);
    let early = sim.d.tick(sim.now, BASE + sim.now, &stage);
    assert!(early.is_empty(), "{early:?}");
    sim.play(1_000);
    let due = sim.d.tick(sim.now, BASE + sim.now, &stage);
    assert_eq!(
        due,
        [(
            1,
            "stopped receiving after 2 s: 2000 packets received, 0 lost, 0 late, 0 reordered, \
             0 resyncs; no dropouts"
                .to_string()
        )]
    );
    assert!(sim
        .d
        .tick(sim.now + 20_000, BASE + sim.now + 20_000, &stage)
        .is_empty());
}

/// Packets late but kept: the player is silent for as long as they were later than the link
/// offset, and what is said is pinned here, by block size, for silences of 14, 19, 23, 26, 30
/// and 300 ms (stalls of that plus the offset), at offsets of 2, 10 and 70 ms and passes of 20
/// and 50 ms, jittered. It reads short by up to a block, never long; docs/aes70.md says so.
#[test]
fn a_silence_with_no_loss_reads_short_by_up_to_a_block_never_long() {
    let silences = [14, 19, 23, 26, 30, 300];
    let said: [(u64, [u64; 6]); 3] = [
        (64, [0, 0, 23, 25, 29, 299]),
        (128, [0, 0, 21, 24, 29, 299]),
        (512, [0, 0, 0, 24, 24, 291]),
    ];
    for (block, expected) in said {
        for offset in [2, 10, 70] {
            for pass in [20, 50] {
                for (silent, ms) in silences.into_iter().zip(expected) {
                    let at = format!("{block} frames, offset {offset}, pass {pass}: {silent} ms");
                    let stall = Trouble::Stall(silent + offset);
                    let (lines, counted) = card(block, offset, pass, stall, 3_000);
                    let c = counted.since_start;
                    assert_eq!((c.lost, c.late), (0, 0), "{at}");
                    assert_eq!(c.dropout_ms, ms, "{at}: {lines:?}");
                    if ms == 0 {
                        assert!(lines.is_empty(), "{at}: {lines:?}");
                    } else {
                        assert_eq!(lines.len(), 1, "{at}: {lines:?}");
                        assert!(
                            lines[0].starts_with(&format!("dropout: {ms} ms without audio from "))
                                && !lines[0].contains("lost"),
                            "{at}: {lines:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_forward_sequence_jump_with_no_gap_in_time_is_no_dropout() {
    for by in [300, 1_000, 1_500, 20_000] {
        for offset in [10, 500] {
            for pass in [20, 50] {
                let restart = Trouble::Restart { gone: 0, by };
                let (lines, counted) = card(512, offset, pass, restart, 4_000);
                let at = format!("{by} on, offset {offset} ms, pass {pass} ms");
                assert!(lines.is_empty(), "{at}: {lines:?}");
                assert_eq!(counted.since_start.dropouts, 0, "{at}");
                assert_eq!(counted.since_start.dropout_ms, 0, "{at}");
                assert_eq!(counted.since_start.lost, by, "{at}");
            }
        }
    }
}

#[test]
fn a_resync_in_an_outage_keeps_its_length_and_loss() {
    for ms in [1_300, 5_000] {
        for offset in [10, 70, 500] {
            for pass in [20, 50] {
                let (lines, counted) = card(512, offset, pass, Trouble::GoneResync(ms), 8_000);
                let at = format!("{ms} ms, offset {offset} ms, pass {pass} ms");
                assert_eq!(counted.since_start.resyncs, 1, "{at}");
                assert_eq!(lines.len(), 1, "{at}: {lines:?}");
                assert!(
                    lines[0].starts_with(&format!("dropout: {} without audio from ", length(ms)))
                        && lines[0]
                            .ends_with(&format!(", {ms} packets lost, and the playout resynced")),
                    "{at}: {lines:?}"
                );
            }
        }
    }
}

/// Packets stopping for a pass or more is an outage, whatever the offset and whether or not
/// the player has yet played past the newest frame: it is said in full.
#[test]
fn an_outage_is_said_in_full_at_any_offset_once_packets_stop_for_a_pass() {
    for ms in [30, 60, 200, 300, 450, 600, 1_300] {
        for offset in [10, 70, 500] {
            for pass in [20, 50] {
                let at = format!("{ms} ms, offset {offset} ms, pass {pass} ms");
                let (lines, counted) = card(512, offset, pass, Trouble::Gone(ms), 4_000);
                assert_eq!(lines.len(), 1, "{at}: {lines:?}");
                assert!(
                    lines[0].starts_with(&format!("dropout: {} without audio from ", length(ms)))
                        && lines[0].ends_with(&format!(", {ms} packets lost")),
                    "{at}: {lines:?}"
                );
                assert_eq!(counted.since_start.dropouts, 1, "{at}");
                assert_eq!(counted.since_start.dropout_ms, ms, "{at}");
            }
        }
    }
}

/// Outages shorter than a pass may stop no pass of packets: those are measured as before
/// (the packets lost, if they fit the time the samples around them span, and a pass), and
/// every one from 20 to 50 ms is said in full at passes of 20 and 50 ms and any offset.
#[test]
fn outages_of_20_to_50_ms_are_said_in_full() {
    for ms in 20..=50 {
        for offset in [10, 70, 500] {
            for pass in [20, 50] {
                let at = format!("{ms} ms, offset {offset} ms, pass {pass} ms");
                let (lines, _) = card(512, offset, pass, Trouble::Gone(ms), 3_000);
                assert_eq!(lines.len(), 1, "{at}: {lines:?}");
                assert!(
                    lines[0].starts_with(&format!("dropout: {ms} ms without audio from "))
                        && lines[0].ends_with(&format!(", {ms} packets lost")),
                    "{at}: {lines:?}"
                );
            }
        }
    }
}

/// A sender that restarts after its packets stopped for 600 ms: the stop is the outage, said
/// no longer than the packets were seen to have stopped, never longer than it was.
#[test]
fn a_jump_after_packets_stopped_says_the_outage() {
    for offset in [10, 70, 500] {
        for pass in [20, 50] {
            let at = format!("offset {offset} ms, pass {pass} ms");
            let restart = Trouble::Restart {
                gone: 600,
                by: 20_000,
            };
            let (lines, counted) = card(512, offset, pass, restart, 4_000);
            assert_eq!(lines.len(), 1, "{at}: {lines:?}");
            assert!(
                lines[0].ends_with(", the sender restarted (its packet numbers jumped)"),
                "{at}: {lines:?}"
            );
            let ms = counted.since_start.dropout_ms;
            assert!(
                (600 - 2 * pass..=600).contains(&ms),
                "{at}: {ms} ms: {lines:?}"
            );
        }
    }
}

// ---- Packets arrive, nothing of them is played: said while it lasts. ----

impl Sim {
    /// A pass's time passes: what is due is said.
    fn tick(&mut self) {
        let lines = self.d.tick(self.now, BASE + self.now, &stage);
        self.said.extend(lines);
    }

    /// Packets for `ms`, and no block of the card finished (its thread is stuck in one).
    fn stuck(&mut self, ms: u64) {
        for _ in 0..ms / PASS {
            self.pass(|s| {
                s.packets += PASS;
                s.margin_ms = None;
            });
            self.tick();
        }
    }

    /// Packets for `ms`, each block played before its audio is there: silence.
    fn behind(&mut self, ms: u64) {
        for _ in 0..ms / PASS {
            self.pass(|s| {
                s.packets += PASS;
                s.underrun_frames += PASS * 48 + OVERLAP;
                s.margin_ms = Some(-300.0);
            });
            self.tick();
        }
    }

    fn unplayed(&self) -> Vec<(u32, &str)> {
        let all = self.said.iter().map(|(id, l)| (*id, l.as_str()));
        all.filter(|(_, l)| l.contains("played")).collect()
    }
}

#[test]
fn what_arrives_and_is_not_played_is_said_after_2_s_and_when_it_ends() {
    for how in [Sim::stuck, Sim::behind] {
        let mut sim = sim();
        sim.play(1_000);
        how(&mut sim, 1_900);
        assert!(sim.unplayed().is_empty(), "{:?}", sim.said);
        assert_eq!(sim.counters().longest_unplayed_ms, 1_900, "it goes on");
        how(&mut sim, 1_400);
        let line = "nothing of it is played, though its packets arrive";
        assert_eq!(sim.unplayed(), [(1, line)]);
        sim.play(1_000);
        assert_eq!(
            sim.unplayed(),
            [(1, line), (1, "played again, after 3.30 s")]
        );
        assert_eq!(sim.counters().longest_unplayed_ms, 3_300);
        // Counted, and once.
        let counts = sim.counters().since_receiving;
        assert_eq!(counts.dropouts, 1, "{:?}", sim.said);
        assert!((3_200..=3_400).contains(&counts.dropout_ms), "{counts:?}");
    }
}

#[test]
fn what_is_silent_for_another_reason_is_not_said() {
    // No packets: that is its own state, and the dropout line's.
    let mut a = sim();
    a.play(1_000);
    for _ in 0..200 {
        a.outage(PASS);
        a.tick();
    }
    assert!(a.unplayed().is_empty(), "{:?}", a.said);
    // Losses all the time, and most of it played.
    let mut b = sim();
    for _ in 0..200 {
        b.holes(5);
        b.tick();
    }
    assert!(b.unplayed().is_empty(), "{:?}", b.said);
    // Not receiving, by the engine's own word: off, waiting, disputed.
    let mut c = sim();
    c.play(1_000);
    c.state(Fine::Conflict);
    c.stuck(5_000);
    assert!(c.unplayed().is_empty(), "{:?}", c.said);
    // Passes with no block, one here and there, as a card with long blocks has.
    let mut d = sim();
    for _ in 0..100 {
        d.stuck(PASS);
        d.play(PASS);
    }
    assert!(d.unplayed().is_empty(), "{:?}", d.said);
}

/// What one dropout of about `ms` left, and no line that its packets arrived all along.
fn a_dropout_and_nothing_of_arriving(sim: &Sim, ms: u64) {
    let said = sim.said.iter().any(|(_, l)| l.contains("nothing of it"));
    assert!(!said, "{:?}", sim.said);
    let counts = sim.counters().since_receiving;
    assert_eq!(counts.dropouts, 1, "{:?}", sim.said);
    let about = ms - 200..=ms + 200;
    assert!(about.contains(&counts.dropout_ms), "{counts:?}");
}

/// Its packets are back and it stays silent: said, but 2 s from then.
fn said_2_s_after(sim: &mut Sim) {
    sim.stuck(1_900);
    assert!(sim.unplayed().is_empty(), "{:?}", sim.said);
    assert!(!sim.d.is_unplayed(1));
    sim.stuck(300);
    assert_eq!(sim.unplayed().len(), 1, "{:?}", sim.said);
    assert!(sim.d.is_unplayed(1));
}

#[test]
fn packets_that_come_back_after_a_pause_have_2_s_to_be_played() {
    let paused = |ms: u64| {
        let mut sim = sim();
        sim.play(1_000);
        sim.outage(ms);
        sim
    };
    for ms in [1_950, 2_000, 2_500, 6_000] {
        let mut sim = paused(ms);
        sim.stuck(200);
        assert!(!sim.d.is_unplayed(1), "{ms}");
        sim.play(1_000);
        a_dropout_and_nothing_of_arriving(&sim, ms + 200);
        said_2_s_after(&mut paused(ms));
    }
}

#[test]
fn a_session_after_4_s_of_none_has_2_s_to_be_played() {
    let none = || {
        let mut sim = sim();
        sim.play(1_000);
        for _ in 0..4_000 / PASS {
            sim.pass(|s| (s.session, s.feed, s.packets, s.margin_ms) = (0, 0, 0, None));
            sim.tick();
        }
        sim.pass(|s| (s.session, s.feed) = (2, 2));
        sim
    };
    let mut sim = none();
    sim.stuck(200);
    assert!(!sim.d.is_unplayed(1));
    sim.play(1_000);
    a_dropout_and_nothing_of_arriving(&sim, 4_250);
    said_2_s_after(&mut none());
}

#[test]
fn a_card_made_again_has_2_s_to_play() {
    // The pass stands while the card is made: 300 ms, or 3 s; the packets came all along.
    for stood in [300, 3_000] {
        let made = || {
            let mut sim = sim();
            sim.play(1_000);
            sim.stuck(1_500);
            sim.now += stood;
            sim.d.card_made(sim.now);
            sim.pass(|s| {
                (s.packets, s.feed) = (s.packets + stood, 2);
                s.margin_ms = None;
            });
            sim.tick();
            sim
        };
        let mut sim = made();
        sim.stuck(1_000);
        assert!(!sim.d.is_unplayed(1), "{stood}");
        sim.play(1_000);
        a_dropout_and_nothing_of_arriving(&sim, 2_550 + stood);
        said_2_s_after(&mut made());
    }
}

#[test]
fn a_stream_just_begun_has_5_s_to_be_heard_first() {
    let mut sim = sim();
    sim.stuck(4_900);
    assert!(sim.unplayed().is_empty(), "{:?}", sim.said);
    sim.stuck(200);
    assert_eq!(sim.unplayed().len(), 1);
    // It stops receiving before anything is played: closed with that.
    sim.state(Fine::Missing);
    assert_eq!(
        sim.unplayed().last().unwrap().1,
        "it stopped receiving; nothing of it was played for 5.10 s"
    );
}

#[test]
fn a_new_session_that_is_silent_too_goes_on_in_the_same_line() {
    let mut sim = sim();
    sim.play(1_000);
    sim.stuck(2_500);
    sim.pass(|s| (s.session, s.feed, s.packets) = (2, 2, 0));
    sim.stuck(1_000);
    assert_eq!(sim.unplayed().len(), 1, "{:?}", sim.said);
    sim.play(500);
    assert_eq!(
        sim.unplayed().last().unwrap().1,
        "played again, after 3.55 s"
    );
}

#[test]
fn one_that_comes_and_goes_does_not_turn_the_history_over() {
    let mut sim = sim();
    sim.play(1_000);
    for _ in 0..20 {
        sim.stuck(2_500);
        sim.play(500);
    }
    // 60 s of it: said, ended, said once more, and that stands until it is played steadily.
    assert_eq!(sim.unplayed().len(), 3, "{:?}", sim.unplayed());
    sim.play(10_000);
    let last = sim.unplayed().last().unwrap().1.to_string();
    assert_eq!(last, "played again, after 47.50 s in 19 times");
}

#[test]
fn many_at_once_are_one_line_of_the_engine() {
    let mut d = Dropouts::new();
    let mut said = Vec::new();
    let mut heard = [0; 33];
    let sample = |k: u64, played: bool, heard: u64| Sample {
        session: 1,
        feed: 1,
        packets: k * PASS,
        played_ms: heard as f64,
        margin_ms: played.then_some(2.0),
        reach_frames: REACH,
        rate: RATE,
        packet_frames: 48,
        ..Sample::default()
    };
    for id in 1..=32 {
        d.sample(0, BASE, id, &sample(0, true, 0));
        d.state(0, BASE, id, Fine::Receiving);
    }
    // The card stands still from 1 s to 4 s; one stream comes back a second later than the rest,
    // and one was last heard two passes before them.
    for k in 1..=200u64 {
        let now = k * PASS;
        for id in 1..=32 {
            let until = if id == 7 { 5_000 } else { 4_000 };
            let last = if id == 3 { 900 } else { 1_000 };
            let played = now <= last || now > until;
            let heard = &mut heard[id as usize];
            *heard += if played { PASS } else { 0 };
            said.extend(
                d.sample(now, BASE + now, id, &sample(k, played, *heard))
                    .into_iter()
                    .map(|l| (id, l)),
            );
        }
        said.extend(d.tick(now, BASE + now, &stage));
    }
    let said: Vec<_> = said.iter().map(|(id, l)| (*id, l.as_str())).collect();
    assert_eq!(
        said,
        [
            (
                0,
                "nothing of 32 streams is played, though their packets arrive: Stage 1, Stage 2, Stage 3 and 29 more"
            ),
            (0, "31 of 32 streams are played again; 1 is not: Stage 7"),
            (0, "the last of 32 streams is played again, after 4.00 s: Stage 7"),
        ]
    );
}

#[test]
fn the_longest_time_unplayed_is_kept_also_when_it_is_too_short_to_be_said() {
    let mut sim = sim();
    // Before anything is played, and with no packets, it is not one.
    sim.stuck(1_000);
    sim.play(1_000);
    sim.outage(1_500);
    sim.play(1_000);
    assert_eq!(sim.counters().longest_unplayed_ms, 0);
    sim.stuck(700);
    sim.play(1_000);
    sim.stuck(400);
    sim.play(1_000);
    assert_eq!(sim.counters().longest_unplayed_ms, 700);
    assert!(sim.unplayed().is_empty(), "{:?}", sim.said);
}

#[test]
fn the_longest_time_unplayed_goes_on_and_is_kept_however_it_ends() {
    // A stream of which nothing is ever played: its first 5 s are not in it.
    let mut a = sim();
    a.stuck(4_900);
    assert_eq!(a.counters().longest_unplayed_ms, 0);
    a.stuck(1_100);
    assert_eq!(a.counters().longest_unplayed_ms, 6_000);
    // It stops receiving while its packets still come (a disputed address, say).
    a.state(Fine::Conflict);
    assert_eq!(a.counters().longest_unplayed_ms, 6_000);
    // And one in which packets stopped is the network's.
    let mut b = sim();
    b.play(1_000);
    b.stuck(1_000);
    (0..20).for_each(|_| b.pass(|s| s.margin_ms = None));
    b.stuck(3_000);
    assert_eq!(b.counters().longest_unplayed_ms, 0);
}

// ---- Several streams, each stuck at times of its own (found in review, 2026-12-23). ----

/// Streams 1 to `n` from time 0 to `until_ms`; `stuck` says which plays nothing when. What is
/// said, with the time.
fn many(
    n: u32,
    until_ms: u64,
    stuck: impl Fn(u32, u64) -> bool,
) -> (Dropouts, Vec<(u64, u32, String)>) {
    let mut d = Dropouts::new();
    let mut said = Vec::new();
    let mut heard = vec![0; n as usize + 1];
    let sample = |now: u64, played: bool, heard: u64| Sample {
        session: 1,
        feed: 1,
        packets: now,
        played_ms: heard as f64,
        margin_ms: played.then_some(2.0),
        reach_frames: REACH,
        rate: RATE,
        packet_frames: 48,
        ..Sample::default()
    };
    for id in 1..=n {
        d.sample(0, BASE, id, &sample(0, true, 0));
        d.state(0, BASE, id, Fine::Receiving);
    }
    for now in (PASS..=until_ms).step_by(PASS as usize) {
        for id in 1..=n {
            let played = !stuck(id, now);
            let heard = &mut heard[id as usize];
            *heard += if played { PASS } else { 0 };
            let s = sample(now, played, *heard);
            said.extend(
                d.sample(now, BASE + now, id, &s)
                    .into_iter()
                    .map(|l| (now, id, l)),
            );
        }
        said.extend(
            d.tick(now, BASE + now, &stage)
                .into_iter()
                .map(|(id, l)| (now, id, l)),
        );
    }
    (d, said)
}

#[test]
fn one_that_stays_silent_hides_no_later_one() {
    // 1 and 2 stuck from 5 s; 2 plays again at 10 s, 1 never. 3 alone is stuck from 30 to 45 s.
    let (_, said) = many(3, 60_000, |id, now| match id {
        1 => now > 5_000,
        2 => now > 5_000 && now <= 10_000,
        _ => now > 30_000 && now <= 45_000,
    });
    let of_3: Vec<_> = said.iter().filter(|(_, id, _)| *id == 3).collect();
    assert_eq!(of_3.len(), 2, "{said:?}");
    assert_eq!(of_3[0].0, 32_000);
    assert_eq!(of_3[1].2, "played again, after 15.00 s");
    // And 2, which was said together with 1, is back: that is said too, and that 1 is not.
    let of_all: Vec<_> = said.iter().filter(|(_, id, _)| *id == 0).collect();
    let of_all: Vec<_> = of_all.iter().map(|(_, _, l)| l.as_str()).collect();
    assert_eq!(
        of_all,
        [
            "nothing of 2 streams is played, though their packets arrive: Stage 1, Stage 2",
            "1 of 2 streams is played again; 1 is not: Stage 1",
        ]
    );
}

#[test]
fn one_that_fails_twice_while_another_stays_silent_is_not_two_streams() {
    let (_, said) = many(2, 60_000, |id, now| match id {
        1 => now > 5_000 && now <= 50_000,
        _ => (now > 5_000 && now <= 10_000) || (now > 25_000 && now <= 30_000),
    });
    let of_2: Vec<_> = said
        .iter()
        .filter(|(_, id, _)| *id == 2)
        .map(|(_, _, l)| l.as_str())
        .collect();
    assert_eq!(
        of_2,
        [
            "nothing of it is played, though its packets arrive",
            "played again, after 5.00 s"
        ]
    );
    let last = &said.last().unwrap().2;
    assert_eq!(
        last, "the last of 2 streams is played again, after 45.00 s: Stage 1",
        "{said:?}"
    );
}

#[test]
fn it_is_counted_once_however_it_ends() {
    for how in [Sim::stuck, Sim::behind] {
        // It goes missing during it.
        let mut a = sim();
        a.play(1_000);
        how(&mut a, 5_000);
        a.state(Fine::Missing);
        let c = a.counters().since_start;
        assert_eq!((c.dropouts, c.dropout_ms), (1, 5_000), "{:?}", a.said);
        // The engine stops during it.
        let mut b = sim();
        b.play(1_000);
        how(&mut b, 5_000);
        let lines = b.d.stop(b.now, BASE + b.now);
        let last = &lines.last().unwrap().1;
        assert!(
            last.contains("1 dropout, 5.00 s without audio in all"),
            "{lines:?}"
        );
        // It is removed during it.
        let mut c = sim();
        c.play(1_000);
        how(&mut c, 5_000);
        let lines = c.d.remove(c.now, BASE + c.now, 1);
        let last = lines.last().unwrap();
        assert!(
            last.contains("1 dropout, 5.00 s without audio in all"),
            "{lines:?}"
        );
    }
}

#[test]
fn one_too_short_to_be_said_while_it_lasts_has_a_dropout_line() {
    let mut sim = sim();
    sim.play(1_000);
    sim.stuck(1_300);
    sim.play(1_000);
    assert_eq!(
        sim.dropouts(),
        ["dropout: 1.30 s without audio from 2026-12-13T14:00:01.000Z, while its packets arrived"]
    );
    let c = sim.counters().since_start;
    assert_eq!((c.dropouts, c.dropout_ms), (1, 1_300));
    // Shorter still, it may be the time between two blocks of a card.
    sim.stuck(400);
    sim.play(1_000);
    assert_eq!(sim.counters().since_start.dropouts, 1);
}

#[test]
fn a_pass_without_packets_does_not_take_a_standstill_back() {
    // What holds up the card may hold up the receiving too, for a moment.
    let mut sim = sim();
    sim.play(1_000);
    sim.stuck(2_500);
    sim.pass(|s| s.margin_ms = None);
    sim.tick();
    sim.stuck(2_450);
    sim.play(1_000);
    let c = sim.counters();
    assert_eq!(
        (c.since_start.dropouts, c.since_start.dropout_ms),
        (1, 5_000)
    );
    assert_eq!(c.longest_unplayed_ms, 5_000);
    // Packets that stay away for longer are the network's; the silence is counted all the same.
    sim.stuck(1_000);
    (0..30).for_each(|_| sim.pass(|s| s.margin_ms = None));
    sim.play(1_000);
    let c = sim.counters();
    assert_eq!(
        (c.since_start.dropouts, c.since_start.dropout_ms),
        (2, 7_500)
    );
    assert_eq!(c.longest_unplayed_ms, 5_000);
}

#[test]
fn a_new_map_is_no_silence_while_the_replaced_feed_plays_on() {
    // A new feed at each pass, and none of them gets to finish a block.
    let mut sim = sim();
    sim.play(1_000);
    for _ in 0..200 {
        sim.pass(|s| {
            s.packets += PASS;
            s.feed += 1;
            s.margin_ms = None;
            s.played_ms += PASS as f64;
        });
        sim.tick();
    }
    // One pass that took long, all of it played.
    sim.now += 600;
    sim.pass(|s| {
        s.packets += 650;
        s.feed += 1;
        s.played_ms += 650.0;
    });
    sim.tick();
    sim.play(1_000);
    let c = sim.counters();
    assert_eq!((c.since_start.dropouts, c.longest_unplayed_ms), (0, 0));
    assert!(sim.said.is_empty(), "{:?}", sim.said);
}

#[test]
fn what_is_counted_is_what_was_silent_whatever_else_happens() {
    for seed in seeds(1, 300) {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut dice = |below: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % below
        };
        let n = 1 + dice(8) as usize;
        let mut d = Dropouts::new();
        let mut streams: Vec<Sample> = Vec::new();
        for id in 1..=n as u32 {
            let s = Sample {
                session: 1,
                feed: 1,
                reach_frames: REACH,
                rate: RATE,
                packet_frames: 48,
                ..Sample::default()
            };
            d.sample(0, BASE, id, &s);
            d.state(0, BASE, id, Fine::Receiving);
            streams.push(s);
        }
        // Of each stream: whether it plays; since when its present feed is there; since when it is
        // silent, and whether it was ever heard; how often and how long it was silent.
        let mut plays = vec![true; n];
        let mut feed_since = vec![0; n];
        let mut silent = vec![Some(0u64); n];
        let mut heard = vec![false; n];
        let mut counted = vec![(0u64, 0u64); n];
        let (mut now, mut card_until) = (0, 0);
        let mut end = |i: usize, since: Option<u64>, now: u64, heard: bool| {
            let ms = since.map_or(0, |t| now - t);
            if ms >= if heard { UNCOUNTED_MS } else { FIRST_MS } {
                counted[i].0 += 1;
                counted[i].1 += ms;
            }
        };
        while now < 120_000 {
            // Passes come late now and then, on a busy machine.
            let last = now;
            now += if dice(100) == 0 {
                50 * (1 + dice(12))
            } else {
                PASS
            };
            if dice(400) == 0 {
                card_until = now + dice(7_000);
            }
            let all_new = dice(60) == 0;
            for (i, s) in streams.iter_mut().enumerate() {
                if dice(100) == 0 {
                    plays[i] = dice(3) != 0;
                }
                // A new map: its feed has nothing to say for a while, the old one plays on.
                if all_new || dice(40) == 0 {
                    s.feed += 1;
                    feed_since[i] = now;
                }
                // A pass without packets, now and then.
                s.packets += if dice(30) == 0 { 0 } else { now - last };
                let played = plays[i] && now > card_until;
                let told = played && now - feed_since[i] >= 100;
                s.margin_ms = told.then_some(2.0);
                if played {
                    s.played_ms += (now - last) as f64;
                    end(i, silent[i].take(), last, heard[i]);
                    heard[i] = true;
                } else {
                    silent[i].get_or_insert(last);
                }
                d.sample(now, BASE + now, i as u32 + 1, s);
            }
            d.tick(now, BASE + now, &stage);
        }
        d.stop(now, BASE + now);
        for i in 0..n {
            end(i, silent[i].take(), now, heard[i]);
        }
        for (i, counted) in counted.iter().enumerate() {
            let c = d.counters(i as u32 + 1).unwrap().since_start;
            assert_eq!(
                (c.dropouts, c.dropout_ms),
                *counted,
                "seed {seed}, stream {i}"
            );
        }
    }
}

#[test]
fn a_gap_the_player_ends_a_pass_before_audio_is_heard_is_one_dropout() {
    // The packets are back, and what is due next is there; of this pass nearly nothing played.
    let back = |s: &mut Sample| {
        s.packets += PASS;
        s.lost += 1_300;
        s.margin_ms = Some(2.0);
        s.played_ms -= PASS as f64 - 2.0;
    };
    let mut sim = sim();
    sim.play(1_000);
    sim.outage(1_300);
    sim.pass(back);
    sim.play(1_000);
    let c = sim.counters().since_start;
    assert_eq!((c.dropouts, c.dropout_ms), (1, 1_300), "{:?}", sim.said);
    // The card stands still from there: the rest of the time is added to it.
    sim.outage(1_300);
    sim.pass(back);
    sim.stuck(2_950);
    sim.play(1_000);
    let c = sim.counters().since_start;
    assert_eq!(
        (c.dropouts, c.dropout_ms),
        (2, 1_300 + 4_300),
        "{:?}",
        sim.said
    );
}

#[test]
fn a_silence_of_several_causes_is_one_dropout_of_its_length() {
    // The network, the card and the player's lateness, one after the other in any order.
    for seed in seeds(1, 2_000) {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut dice = |below: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % below
        };
        let mut sim = sim();
        sim.play(1_000);
        let (mut times, mut silent_ms, mut what) = (0, 0, Vec::new());
        for _ in 0..4 {
            times += 1;
            for _ in 0..1 + dice(3) {
                let ms = PASS * (10 + dice(30));
                silent_ms += ms;
                match dice(3) {
                    0 => {
                        sim.outage(ms);
                        // What did not come is known with the next packet, soon or later.
                        sim.s.lost += ms;
                        what.push(("outage", ms));
                    }
                    1 => {
                        sim.stuck(ms);
                        what.push(("stuck", ms));
                    }
                    _ => {
                        sim.behind(ms);
                        what.push(("behind", ms));
                    }
                }
            }
            sim.play(2_000);
            what.push(("play", 2_000));
        }
        let c = sim.counters().since_start;
        let wrong = c.dropout_ms.abs_diff(silent_ms);
        assert!(
            c.dropouts == times && wrong <= silent_ms / 10,
            "seed {seed}: {times} silences of {silent_ms} ms, counted {c:?}: {what:?}\n{:#?}",
            sim.said
        );
    }
}

#[test]
fn a_gap_before_it_received_again_is_no_part_of_the_next_silence() {
    // An outage that ran into missing; received again, and the card is stuck from the first pass.
    let again = |ms: u64| {
        let mut sim = sim();
        sim.play(1_000);
        sim.outage(1_900);
        sim.state(Fine::Missing);
        sim.now += 5_000;
        sim.state(Fine::Receiving);
        sim.stuck(ms);
        sim.play(1_000);
        let c = sim.counters().since_receiving;
        (c.dropouts, c.dropout_ms)
    };
    assert_eq!(again(6_000), (1, 6_000));
    // Its first 5 s are none, as for any stream that begins.
    assert_eq!(again(3_000), (0, 0));
}
