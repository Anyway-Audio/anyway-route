// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Changes of what one output plays, with streams that are there, late, in a gap or never there, on a
//! device whose time is made up ([`Sim`]). Each device has played 300 ms before the first feed: one just
//! opened listens to its card first, which hides what a change does.

use super::*;
use crate::sim::{Sim, RATE};
use crate::sink::TestSink;

/// A device that is too busy for some requests to take a feed back, or for feeds.
struct Busy {
    sink: TestSink,
    /// How many times it still says no.
    unheard: u32,
    adds: u32,
}

impl Sink for Busy {
    fn channels(&self) -> usize {
        self.sink.channels()
    }
    fn rate(&self) -> u32 {
        self.sink.rate()
    }
    fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
        if self.adds > 0 {
            self.adds -= 1;
            return Err(AddError::Busy);
        }
        self.sink.add(config)
    }
    fn remove(&mut self, id: FeedId) {
        self.sink.remove(id)
    }
    fn remove_unheard(&mut self, id: FeedId) -> bool {
        if self.unheard > 0 {
            self.unheard -= 1;
            return false;
        }
        self.sink.remove_unheard(id)
    }
    fn collect(&mut self) {
        self.sink.collect()
    }
    fn failed(&self) -> Option<String> {
        None
    }
    fn feeds(&self) -> usize {
        self.sink.feeds()
    }
}

/// A map: the channel of each output.
type Map = Vec<Option<u16>>;

struct Rig {
    sim: Sim,
    sink: Busy,
    play: Play,
    table: [Output; OUTPUTS],
    /// The stream and the map chosen last.
    want: (usize, Map),
    /// The delay chosen, in microseconds; None: automatic.
    delay: Option<u32>,
}

const OUTPUTS: usize = 2;

/// Channel 0 of stream `n`, and channel 1.
fn level(n: usize, channel: u16) -> f32 {
    [0.5, 0.4, 0.3, 0.2][n] + 0.05 * f32::from(channel)
}

/// Below every level there is.
const SILENT: f32 = 0.19;

impl Rig {
    /// Streams 0 to 3, all there, and stream 0 heard on both outputs.
    fn new(guarded: bool, block: usize, seed: u64) -> Rig {
        let sink = match guarded {
            true => TestSink::guarded(OUTPUTS, RATE),
            false => TestSink::new(OUTPUTS, RATE),
        };
        let mut rig = Rig {
            sim: Sim::new(sink.clone(), OUTPUTS, block, seed),
            sink: Busy {
                sink,
                unheard: 0,
                adds: 0,
            },
            play: Play::default(),
            table: Default::default(),
            want: (0, Vec::new()),
            delay: None,
        };
        for n in 0..4 {
            rig.sim.stream(&[level(n, 0), level(n, 1)]);
        }
        rig.run(300);
        rig.choose(0, &[Some(0), Some(0)]);
        rig.run(700);
        assert_eq!(rig.plays(), [Some((0, 0)); 2]);
        rig
    }

    /// A person's choice, carried out at once.
    fn choose(&mut self, stream: usize, map: &[Option<u16>]) {
        self.want = (stream, map.to_vec());
        self.play.asked = true;
        self.settle();
        self.drive();
    }

    fn settle(&mut self) {
        let now_ns = self.sim.now_ns();
        let map = self.want.1.clone();
        self.play.look(&mut self.table);
        self.play.settle(&mut self.sink, &mut self.table, now_ns);
        self.play.trim(
            &mut self.sink,
            &mut self.table,
            &map,
            &Sessions::default(),
            now_ns,
        );
    }

    fn drive(&mut self) {
        let (n, map) = self.want.clone();
        if !plays(&map) {
            let now_ns = self.sim.now_ns();
            return self.play.silence(&mut self.sink, &mut self.table, now_ns);
        }
        let source = Source {
            session: n as u64,
            reader: self.sim.streams[n].reader.clone(),
            clock: self.sim.clock(),
            media: self.sim.media(),
            offset: match self.delay {
                Some(us) => LinkOffset::fixed(RATE, us * 48 / 1_000),
                None => LinkOffset::automatic(RATE, 480),
            },
            chosen: self.delay,
            channels: 2,
            has: Some(ChannelSet::of([0, 1])),
            running_late: self.sim.running_late(),
        };
        let now_ns = self.sim.now_ns();
        let driven = self.play.drive(
            &mut self.sink,
            &mut self.table,
            &source,
            &map,
            false,
            now_ns,
        );
        driven.unwrap();
    }

    /// What the engine does at each report, and what must hold at every moment.
    fn report(&mut self) {
        self.settle();
        self.drive();
        self.sink.collect();
        let asked = self.play.earlier.iter().filter(|e| e.asked.is_some());
        assert!(asked.count() <= MOST_ASKED);
        // Each of the others is heard on an output of its own.
        assert!(self.play.earlier.len() <= MOST_ASKED + OUTPUTS);
    }

    /// Plays for `ms`, with a report every 10 ms or each block.
    fn run(&mut self, ms: usize) {
        let until = self.sim.frames() + ms * 48;
        while self.sim.frames() < until {
            let next = self.sim.frames() + 480;
            while self.sim.frames() < next {
                self.sim.block();
            }
            self.report();
        }
    }

    /// The stream and the channel that each output plays; None: silence, or more than one.
    fn plays(&self) -> [Option<(usize, u16)>; OUTPUTS] {
        let at = |output| {
            let now = self.sim.plays(output);
            let all = (0..4).flat_map(|n| [(n, 0), (n, 1)]);
            all.into_iter()
                .find(|(n, c)| (level(*n, *c) - now).abs() < 1e-3)
        };
        [at(0), at(1)]
    }

    fn sessions(&self) -> Vec<u64> {
        let mut all: Vec<u64> = self.play.feeds().map(|f| f.source.session).collect();
        all.sort_unstable();
        all
    }

    /// The time until `output` plays channel 0 of `stream`, in ms.
    fn until(&mut self, output: usize, stream: usize) -> usize {
        let from = self.sim.frames();
        while self.plays()[output] != Some((stream, 0)) {
            self.run(1);
            assert!(
                self.sim.frames() < from + 48_000,
                "stream {stream} never plays"
            );
        }
        (self.sim.frames() - from) / 48
    }
}

impl Rig {
    /// Stream 4, whose samples say which frame they are, is heard on both outputs.
    fn ramp(&mut self) {
        let n = self.sim.stream(&[0.0, 0.0]);
        self.sim.streams[n].ramp = true;
        self.choose(n, &BOTH);
        self.run(1_000);
    }

    fn choose_delay(&mut self, us: Option<u32>) {
        self.delay = us;
        self.play.asked = true;
        self.settle();
        self.drive();
    }

    /// How many frames after its own time what output 0 played last was heard.
    fn delay_frames(&self) -> f64 {
        let ahead = crate::sink::AHEAD_NS * i64::from(RATE) / 1_000_000_000;
        let heard = self.sim.first_frame() + self.sim.frames() as i64 - 1 + ahead;
        heard as f64 - crate::sim::frame_of(self.sim.plays(0), heard)
    }

    /// What output 0 played since frame `from` is the ramp, never less than `most` frames late nor before
    /// its time: no gap, and nothing louder; and no step but the ramp's and that of a fade.
    fn is_whole(&self, from: usize, most: f64, what: &str) {
        let first = self.sim.first_frame();
        let out = &self.sim.out[0];
        for k in from..out.len() {
            let now = first + k as i64;
            // Where the ramp begins anew there is nothing to tell.
            if now.rem_euclid(crate::sim::RAMP) < 48 * 300 {
                continue;
            }
            let late = now as f64 + 240.0 - crate::sim::frame_of(out[k], now + 240);
            assert!(late < most, "{what}: {late} frames late at {k}");
            let step = (out[k] - out[k - 1]).abs();
            assert!(step < 5e-4, "{what}: a step of {step} at {k}");
        }
    }
}

/// The delay that was chosen is the one at the output, in samples; a change of it, longer, shorter, and
/// back to automatic, is heard as no gap and no step, on each device and with blocks of each size.
#[test]
fn a_chosen_delay_is_that_many_samples_at_the_output_and_a_change_breaks_nothing() {
    every(|rig, what| {
        rig.ramp();
        let automatic = rig.delay_frames();
        let from = rig.sim.frames();
        // Long enough for each card here: up to a block of 1,024 twice, and the guard's hold.
        for us in [60_000, 250_000, 70_250, 61_000, 200_000] {
            rig.choose_delay(Some(us));
            rig.run(400);
            let (is, asked) = (rig.delay_frames(), f64::from(us) * 48.0 / 1_000.0);
            assert!((is - asked).abs() < 0.6, "{what}: {us} us: {is} frames");
            assert_eq!(rig.play.feeds().count(), 1, "{what}: {us} us");
        }
        rig.choose_delay(None);
        rig.run(400);
        let is = rig.delay_frames();
        assert!((is - automatic).abs() < 0.6, "{what}: {is}, {automatic}");
        rig.is_whole(from, 250.5 * 48.0, what);
        assert_eq!(rig.play.feed.as_ref().unwrap().stats.gaps(), 0, "{what}");
    });
}

/// One that the device cannot do plays at the least it can, and says what that is.
#[test]
fn a_delay_too_short_for_the_device_is_the_least_it_can_do() {
    every(|rig, what| {
        rig.ramp();
        let from = rig.sim.frames();
        rig.choose_delay(Some(1_000));
        rig.run(1_000);
        let is = rig.delay_frames();
        let said = rig.play.heard().unwrap().stats.offset().unwrap().0 * 48.0;
        assert!((is - said).abs() < 1.0, "{what}: {is} frames, said {said}");
        assert!(is > 48.0, "{what}: {is}");
        rig.is_whole(from, 250.0 * 48.0, what);
    });
}

/// One that is too short for the way of the packets is as long as that takes, before it is heard.
#[test]
fn a_delay_shorter_than_the_way_covers_it_before_it_is_heard() {
    every(|rig, what| {
        rig.ramp();
        rig.choose_delay(Some(150_000));
        rig.run(400);
        let n = rig.want.0;
        rig.sim.streams[n].late_ms = 90;
        rig.run(200);
        let from = rig.sim.frames();
        rig.choose_delay(Some(50_000));
        rig.run(3_000);
        let is = rig.delay_frames();
        let said = rig.play.heard().unwrap().stats.offset().unwrap().0 * 48.0;
        assert!((is - said).abs() < 1.0, "{what}: {is} frames, said {said}");
        // The way, and a packet, a block and what the device takes.
        assert!((91.0 * 48.0..180.0 * 48.0).contains(&is), "{what}: {is}");
        rig.choose_delay(Some(190_000));
        rig.run(400);
        let is = rig.delay_frames();
        assert!((is - 190.0 * 48.0).abs() < 0.6, "{what}: {is}");
        rig.is_whole(from, 190.5 * 48.0, what);
    });
}

/// Changed at random, twenty times a second at most: never a gap.
#[test]
fn a_delay_changed_all_the_time_breaks_nothing() {
    for seed in 1..=20 {
        let mut rig = Rig::new(seed % 2 == 0, [64, 480, 1_024][seed as usize % 3], seed);
        rig.ramp();
        let from = rig.sim.frames();
        for _ in 0..40 {
            let us = 60_000 + rig.sim.random(190) as u32 * 1_000;
            rig.choose_delay((!us.is_multiple_of(7_000)).then_some(us));
            let ms = 50 + rig.sim.random(200) as usize;
            rig.run(ms);
        }
        rig.run(300);
        rig.is_whole(from, 250.5 * 48.0, &format!("seed {seed}"));
        assert_eq!(rig.play.feeds().count(), 1, "seed {seed}");
    }
}

const BOTH: [Option<u16>; 2] = [Some(0), Some(0)];

/// Each device, and blocks as short and as long as cards have them.
fn every(test: impl Fn(&mut Rig, &str)) {
    for guarded in [false, true] {
        for block in [64, 480, 1_024] {
            let mut rig = Rig::new(guarded, block, 1);
            test(&mut rig, &format!("guarded {guarded}, blocks of {block}"));
        }
    }
}

#[test]
fn what_is_heard_goes_on_until_the_next_is_there_however_long() {
    every(|rig, what| {
        for (wait, n) in [(100, 2), (5_000, 3), (60_000, 2)] {
            let from = rig.sim.frames();
            let before = rig.plays();
            rig.sim.streams[1].sends = false;
            rig.run(200);
            rig.choose(1, &BOTH);
            rig.run(wait);
            assert_eq!(rig.plays(), before, "{what}: after {wait} ms");
            // One that is there is heard at once, and nothing of the one that never came is left.
            rig.choose(n, &BOTH);
            let took = rig.until(0, n);
            assert!(took <= 60, "{what}: {took} ms");
            rig.run(50);
            assert_eq!(rig.sessions(), [n as u64], "{what}");
            assert_eq!(rig.sim.below_ms(0, from, SILENT), 0.0, "{what}");
            assert_eq!(rig.sink.sink.feeds(), 1, "{what}");
        }
    });
}

#[test]
fn of_several_choices_only_the_last_is_ever_heard() {
    every(|rig, what| {
        let from = rig.sim.frames();
        (1..4).for_each(|n| rig.sim.streams[n].sends = false);
        rig.run(200);
        for n in 1..4 {
            rig.choose(n, &BOTH);
            rig.run(200);
        }
        rig.sim.streams[1].sends = true;
        rig.run(3_000);
        assert_eq!(
            rig.plays(),
            [Some((0, 0)); 2],
            "{what}: B came, and is not wanted"
        );
        assert_eq!(rig.sessions(), [0, 3], "{what}");
        rig.sim.streams[3].sends = true;
        rig.until(0, 3);
        assert_eq!(rig.sim.below_ms(0, from, SILENT), 0.0, "{what}");
    });
}

#[test]
fn an_output_switched_off_is_silent_at_once_and_the_other_goes_on() {
    every(|rig, what| {
        for wait in [0, 30, 3_000] {
            rig.sim.streams[1].sends = false;
            rig.run(200);
            let from = rig.sim.frames();
            rig.choose(1, &[Some(0), Some(0)]);
            rig.run(wait);
            assert_eq!(rig.plays(), [Some((0, 0)); 2], "{what}");
            let off = rig.sim.frames();
            rig.choose(1, &[Some(0), None]);
            rig.run(40);
            assert_eq!(rig.plays(), [Some((0, 0)), None], "{what}: after {wait} ms");
            let played = rig.sim.out[1][off..].iter().rposition(|s| *s != 0.0);
            let played = played.map_or(0, |n| n + 1).div_ceil(48);
            assert!(played <= 32, "{what}: {played} ms more");
            rig.run(2_000);
            assert_eq!(rig.sim.below_ms(0, from, SILENT), 0.0, "{what}");
            // It comes, and takes the one that is left.
            rig.sim.streams[1].sends = true;
            rig.until(0, 1);
            rig.run(50);
            assert_eq!(rig.plays(), [Some((1, 0)), None], "{what}");
            // Both off: silence.
            rig.choose(0, &[None, None]);
            rig.run(40);
            assert_eq!(rig.plays(), [None; 2], "{what}");
            assert_eq!(rig.sink.sink.feeds(), 0, "{what}");
            rig.choose(0, &BOTH);
            rig.run(300);
        }
    });
}

#[test]
fn going_back_to_what_is_heard_adds_nothing_and_breaks_nothing() {
    every(|rig, what| {
        let heard = rig.play.heard().unwrap().number;
        let from = rig.sim.frames();
        rig.sim.streams[1].sends = false;
        rig.run(200);
        rig.choose(1, &BOTH);
        rig.run(300);
        rig.choose(0, &BOTH);
        rig.run(50);
        assert_eq!(rig.play.heard().unwrap().number, heard, "{what}");
        assert_eq!(rig.sessions(), [0], "{what}");
        // As it begins: before that, in the very block, and after.
        rig.sim.streams[1].sends = true;
        rig.run(500);
        for blocks in 0..8 {
            rig.choose(1, &BOTH);
            (0..blocks).for_each(|_| rig.sim.block());
            rig.choose(0, &BOTH);
            rig.run(500);
            assert_eq!(
                rig.plays(),
                [Some((0, 0)); 2],
                "{what}: after {blocks} blocks"
            );
            assert_eq!(rig.sessions(), [0], "{what}");
        }
        assert_eq!(rig.sim.below_ms(0, from, SILENT), 0.0, "{what}");
    });
}

/// Anything chosen at any moment, of streams that come and go: an output that was given something never
/// falls silent while the last choice's stream is there, and what is chosen last is what plays.
#[test]
fn random_changes_end_with_the_last_choice() {
    let runs = if cfg!(debug_assertions) { 150 } else { 1_000 };
    for seed in 0..runs {
        let block = [32, 64, 128, 480, 1_024][seed as usize % 5];
        let mut rig = Rig::new(seed % 2 == 0, block, seed + 1);
        for step in 0..30 {
            let n = rig.sim.random(4) as usize;
            if rig.sim.random(4) == 0 {
                let sends = rig.sim.random(3) > 0;
                rig.sim.streams[n].sends = sends;
            }
            rig.sink.unheard = [0, 0, 0, 3][rig.sim.random(4) as usize];
            rig.sink.adds = [0, 0, 0, 2][rig.sim.random(4) as usize];
            let channel = |rig: &mut Rig| [None, Some(0), Some(1)][rig.sim.random(3) as usize];
            let map = [channel(&mut rig), channel(&mut rig)];
            rig.choose(n, &map);
            let blocks = [0, 1, 2, 3, 10, 40][rig.sim.random(6) as usize];
            for b in 0..blocks {
                rig.sim.block();
                if b % 2 == 0 || rig.sim.random(3) == 0 {
                    rig.report();
                }
            }
            if step % 10 == 9 {
                (0..4).for_each(|n| rig.sim.streams[n].sends = true);
                rig.run(400);
                let wanted = [0, 1].map(|o| map[o].map(|c| (n, c)));
                assert_eq!(rig.plays(), wanted, "seed {seed}, step {step}: {map:?}");
                let left = usize::from(plays(&map));
                assert_eq!(rig.sink.sink.feeds(), left, "seed {seed}, step {step}");
                assert_eq!(rig.play.feeds().count(), left, "seed {seed}, step {step}");
                assert!(!rig.play.pending && rig.play.earlier.is_empty());
            }
        }
    }
}

/// With all streams there, no choice is heard as a break, whichever sort of change it is.
#[test]
fn a_change_between_streams_that_are_there_is_never_silent() {
    for seed in 0..60 {
        let block = [32, 64, 128, 480, 1_024][seed as usize % 5];
        let mut rig = Rig::new(seed % 2 == 0, block, seed + 1);
        let from = rig.sim.frames();
        for _ in 0..40 {
            let n = rig.sim.random(4) as usize;
            let c = rig.sim.random(2) as u16;
            let second = [None, Some(0), Some(1)][rig.sim.random(3) as usize];
            rig.choose(n, &[Some(c), second]);
            for _ in 0..rig.sim.random(12) {
                rig.sim.block();
                rig.report();
            }
        }
        // Three changes within one fade may cross at a little less than the quieter of two.
        let low = 0.8 * level(3, 0);
        assert_eq!(rig.sim.below_ms(0, from, low), 0.0, "seed {seed}");
    }
}

#[test]
fn a_request_the_device_is_too_busy_for_is_made_again() {
    every(|rig, what| {
        let from = rig.sim.frames();
        (1..3).for_each(|n| rig.sim.streams[n].sends = false);
        rig.run(200);
        rig.choose(1, &BOTH);
        rig.run(100);
        rig.sink.unheard = 3;
        rig.choose(2, &BOTH);
        rig.choose(3, &BOTH);
        rig.until(0, 3);
        rig.run(50);
        assert_eq!(rig.sessions(), [3], "{what}");
        assert_eq!(rig.sim.below_ms(0, from, SILENT), 0.0, "{what}");
    });
}

#[test]
fn a_device_that_stands_still_holds_a_few_feeds_and_then_plays_the_last_choice() {
    every(|rig, what| {
        for n in 0..100 {
            rig.choose(n % 4, &[Some(0), (n % 3 == 0).then_some(1)]);
            rig.report();
            // One heard, the newest, those the device has not answered for, and before each of these one
            // that made room for it.
            let held = rig.sink.sink.feeds();
            assert!(held <= 2 * MOST_ASKED + 2, "{what}: {held} feeds");
        }
        rig.run(200);
        assert_eq!(rig.plays(), [Some((3, 0)), Some((3, 1))], "{what}");
    });
}

#[test]
fn only_what_is_heard_is_counted_as_played() {
    every(|rig, what| {
        rig.play.take_frames();
        let from = rig.sim.frames();
        rig.sim.streams[1].sends = false;
        rig.run(200);
        let mut played = 0;
        rig.choose(1, &BOTH);
        for _ in 0..50 {
            rig.run(100);
            played += rig.play.take_frames();
            assert_eq!(rig.play.shown().unwrap().source.session, 0, "{what}");
        }
        rig.sim.streams[1].sends = true;
        rig.run(1_000);
        rig.choose(2, &BOTH);
        rig.run(1_000);
        played += rig.play.take_frames();
        let all = (rig.sim.frames() - from) as u64;
        // Where one follows another, a block and a look more or less.
        assert!(played.abs_diff(all) <= 4_800, "{what}: {played} of {all}");
        assert_eq!(rig.play.shown().unwrap().source.session, 2, "{what}");
        // What a feed lacked while nobody heard it is no gap of the output.
        let feed = rig.play.shown().unwrap();
        assert_eq!(feed.stats.gaps() - feed.uncounted.gaps, 0, "{what}");
    });
}

/// What was heard has died, and the next loses packets all the time.
#[test]
fn a_poor_stream_soon_takes_the_place_of_one_that_died() {
    every(|rig, what| {
        rig.sim.streams[0].sends = false;
        rig.run(6_000);
        rig.sim.streams[1].loses = 10;
        rig.choose(1, &BOTH);
        let from = rig.sim.frames();
        let heard = |rig: &Rig| rig.play.heard().is_some_and(|f| f.source.session == 1);
        while !heard(rig) {
            rig.run(10);
            let ms = (rig.sim.frames() - from) / 48;
            assert!(ms <= 300, "{what}: {ms} ms");
        }
    });
}

/// What goes on in the place of another is taken back before it has begun, on an output where a third began
/// meanwhile: that one is heard there, and is silent once the output is switched off, though it stays on
/// another.
#[test]
fn an_output_switched_off_is_silent_though_another_was_to_go_on_there() {
    for guarded in [false, true] {
        let sink = match guarded {
            true => TestSink::guarded(3, RATE),
            false => TestSink::new(3, RATE),
        };
        let mut sim = Sim::new(sink.clone(), 3, 480, 1);
        for n in 0..3 {
            sim.stream(&[level(n, 0)]);
        }
        sim.streams[2].sends = false;
        let mut sink = sink;
        let mut table = [Output::default(); 3];
        let [mut a, mut b, mut c] = [0; 3].map(|_| Play::default());
        let source = |sim: &Sim, n: usize| Source {
            session: n as u64,
            reader: sim.streams[n].reader.clone(),
            clock: sim.clock(),
            media: sim.media(),
            offset: LinkOffset::automatic(RATE, 480),
            chosen: None,
            channels: 1,
            has: Some(ChannelSet::of([0])),
            running_late: sim.running_late(),
        };
        let (none, on) = (Sessions::default(), Some(0));
        let wants = |table: &mut [Output; 3], by: [Option<u32>; 3]| {
            table.iter_mut().zip(by).for_each(|(o, by)| o.wanted = by);
        };
        (0..30).for_each(|_| sim.block());

        // A is heard on 0 and 2, and B, which is on 0 and 1, begins. Nobody has looked yet.
        wants(&mut table, [Some(1), Some(1), Some(0)]);
        let of_a = [on, None, on];
        let now = sim.now_ns();
        let driven = a.drive(&mut sink, &mut table, &source(&sim, 0), &of_a, false, now);
        driven.unwrap();
        (0..100).for_each(|_| sim.block());
        a.look(&mut table);
        assert_eq!(a.feed.as_ref().unwrap().heard_on(&table).count(), 2);
        let (of_b, now) = ([on, on, None], sim.now_ns());
        let driven = b.drive(&mut sink, &mut table, &source(&sim, 1), &of_b, false, now);
        driven.unwrap();
        (0..100).for_each(|_| sim.block());
        assert_eq!(b.feed.as_ref().unwrap().stats.start(), FeedStart::Began);

        // 2 is switched off: A is to go on for 0 alone, and before a block has passed on none.
        wants(&mut table, [Some(1), Some(1), None]);
        a.silence(&mut sink, &mut table, now);
        assert_eq!(a.feeds().count(), 1, "one that is to go on for 0");
        b.look(&mut table);
        a.look(&mut table);
        a.trim(&mut sink, &mut table, &[], &none, now);
        wants(&mut table, [None, Some(1), None]);
        a.trim(&mut sink, &mut table, &[], &none, now);
        assert_eq!(a.feeds().count(), 0);
        let heard = b
            .feed
            .as_ref()
            .unwrap()
            .heard_on(&table)
            .collect::<Vec<_>>();
        assert_eq!(heard, [0, 1], "guarded {guarded}");

        // B gives both to C, which never comes, and then 0 is switched off.
        wants(&mut table, [Some(2), Some(2), None]);
        b.silence(&mut sink, &mut table, now);
        let driven = c.drive(&mut sink, &mut table, &source(&sim, 2), &of_b, false, now);
        driven.unwrap();
        (0..10).for_each(|_| sim.block());
        wants(&mut table, [None, Some(2), None]);
        b.look(&mut table);
        b.trim(&mut sink, &mut table, &[], &none, sim.now_ns());
        (0..10).for_each(|_| sim.block());
        let plays = [0, 1, 2].map(|o| sim.plays(o));
        assert_eq!(plays, [0.0, level(1, 0), 0.0], "guarded {guarded}");
    }
}
