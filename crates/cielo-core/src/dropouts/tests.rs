// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Simulation tests: one stream of 1 ms packets at 48 kHz, sampled every 50 ms as the engine's
//! passes sample it, with gaps of each kind put in by hand.

use super::*;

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
        f(&mut self.s);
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
fn a_resync_in_a_gap_takes_its_length_from_the_playout_alone() {
    let mut sim = sim();
    sim.play(1_000);
    sim.outage(100);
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
          the playout jumped to the stream (a resync)"
        ]
    );
}

#[test]
fn more_loss_than_the_time_the_gap_took_could_hold_is_a_jump_not_a_dropout() {
    let mut sim = sim();
    sim.play(1_000);
    // 120 packets counted lost in one pass of 50 ms, with packets on either side: the 100 ms
    // from the pass before the gap to the one that ended it cannot have lost 120 ms of audio.
    sim.pass(|s| {
        s.lost += 120;
        s.packets += PASS;
    });
    sim.play(50);
    assert!(sim.dropouts().is_empty(), "{:?}", sim.said);
    // A loss that fits in the time is one.
    sim.play(20_000);
    sim.pass(|s| {
        s.lost += 90;
        s.packets += PASS;
    });
    sim.play(50);
    assert_eq!(sim.dropouts().len(), 1, "{:?}", sim.said);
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
        [
            "dropout: 25 ms without audio from 2026-12-13T14:00:01.050Z, 0 packets lost, \
          25 too late to play"
        ]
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

/// A card playing `block`-frame blocks against a stream of 1 ms packets, `offset` frames
/// behind it, the packets of `outage_ms` from 1 s on never arriving: the samples an engine
/// pass would take, every 50 ms, for 3 s. Returns the lines said.
fn card(block: u64, offset: u64, outage_ms: u64) -> Vec<String> {
    let mut d = Dropouts::new();
    let gone = 1_000..1_000 + outage_ms;
    // Packet n carries frames 48n to 48n + 47 and arrives as its last frame is due.
    let arrived = |n: u64, t: u64| (n + 1) * 48 <= t && !gone.contains(&n);
    let mut s = Sample {
        session: 1,
        feed: 1,
        reach_frames: REACH,
        rate: RATE,
        packet_frames: 48,
        ..Sample::default()
    };
    d.state(0, BASE, 1, Fine::Receiving);
    let mut lines = Vec::new();
    let mut margin: Option<f64> = None;
    let mut expected = 0;
    let mut next_pass = 2_400;
    let mut t = offset + block;
    while t < 3 * 48_000 {
        // A block rendered at t plays up to t - offset, reading 31 frames before and 33 past.
        // The newest frame received: one past the last packet that came.
        let newest = (0..t / 48)
            .rev()
            .find(|n| arrived(*n, t))
            .map_or(0, |n| (n + 1) * 48);
        let end = t - offset;
        let first = end.saturating_sub(block + 31);
        s.underrun_frames += (first..end + 33).filter(|f| *f >= newest).count() as u64;
        let m = (newest as f64 - (end + 32) as f64) / 48.0;
        margin = Some(margin.map_or(m, |x: f64| x.min(m)));
        if t >= next_pass {
            let now = next_pass / 48;
            // Sequence numbers count those skipped when a later packet comes.
            let newest_n = newest / 48;
            while expected < newest_n {
                if gone.contains(&expected) {
                    s.lost += 1;
                } else {
                    s.packets += 1;
                }
                expected += 1;
            }
            s.margin_ms = margin.take();
            lines.extend(d.sample(now, BASE + now, 1, &s));
            next_pass += 2_400;
        }
        t += block;
    }
    lines
}

#[test]
fn the_threshold_holds_at_every_block_size() {
    for block in [64, 128, 512] {
        for offset in [96, 480] {
            let at = |ms| card(block, offset, ms);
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
