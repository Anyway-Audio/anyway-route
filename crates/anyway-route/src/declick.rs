// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Click-free edges on the engine's own outputs (the virtual card's, and a test's).
//!
//! The mixer fades a feed in when it is added and out when it is removed, and the playout fades
//! the edges of lost packets. A feed that stays can still break off or jump inside a block, with
//! no fade: its stream stops (a cable pulled: the audio received runs out), its interface is
//! away, playback is held, the playout resyncs (the clock stepped: a PTP leader changed, or the
//! timing moved between PTP and the stream's own packets), or its link offset moves. Each is a
//! step in what the card plays, heard as a pop.
//!
//! [`Guard`] holds the mixer's output back by [`HOLD_MS`] and reads each feed's counters after
//! every block. When a block of a feed that has played holds silence the playout did not fade, a
//! resync, or a moved offset, the outputs the feed plays on fade out over the audio held back
//! (which leads up to the block) and stay silent while it lasts; they fade in again over
//! [`HOLD_MS`] once a block of the feed is whole audio. The mixer renders each block
//! [`HOLD_MS`] before it plays, and is told so: the card stays in time with the network, and its
//! delay (so a link offset chosen automatically) is [`HOLD_MS`] more. In steady state nothing is
//! scaled: what the card plays is what the mixer rendered, sample for sample. A held output is
//! silent for every feed on it, not only the one that broke (two feeds share an output only
//! while one takes it from the other).
//!
//! A feed that waits to take an output from another is played unheard, for however long: what it
//! lacks then nobody misses. So a feed is judged from when it has begun ([`PlayerStats::start`]), and
//! no more on an output that one after it has begun on.
//!
//! The render thread asks for no memory and frees none once made: feeds come and go through
//! bounded channels used with `try_send` and `try_recv`, and a feed let go goes back out to be
//! dropped by the engine's side (see [`GuardHandle::collect`]).

use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Arc;

use anyway_stream::delivery::DeliveryLog;
use anyway_stream_audio::mixer::{Mixer, MAX_FEEDS};
use anyway_stream_audio::{FeedId, FeedStart, PlayerStats};

use crate::levels::Tap;

/// How long the output is held back, and how long each fade takes.
pub const HOLD_MS: u32 = 5;

/// Room in the guard's channels: more than the most feeds there can be.
const CHANNEL_CAPACITY: usize = 4 * MAX_FEEDS;

/// What the guard is told between blocks.
enum Command {
    Watch(Box<Watched>),
    Unwatch(FeedId),
}

/// The counters of a feed as of a block.
#[derive(Clone, Copy, PartialEq)]
struct Seen {
    audio: u64,
    silent: u64,
    resyncs: u64,
    gaps: u64,
    offset: Option<(f64, u64)>,
}

/// A feed the guard watches.
struct Watched {
    id: FeedId,
    stats: Arc<PlayerStats>,
    log: Arc<DeliveryLog>,
    /// By output channel: whether the feed plays there.
    outputs: Vec<bool>,
    last: Option<Seen>,
    /// It has begun, and is heard.
    began: bool,
    /// It has played audio since it was added: silence before that is its start.
    sounded: bool,
    /// It broke off or jumped, and has not had a whole block of audio since.
    holding: bool,
    /// It breaks its outputs in this block.
    breaks: bool,
    /// Its playout is playing a run of lost audio, which it fades itself: counted as a gap in
    /// the block that began it, not in the blocks after that carry on or end it.
    in_gap: bool,
}

impl Watched {
    fn seen(&self) -> Option<Seen> {
        let counts = self.log.try_counts()?;
        Some(Seen {
            audio: counts.audio_frames,
            silent: counts.silent_frames,
            resyncs: self.stats.read().2,
            gaps: self.stats.gaps(),
            offset: self.stats.offset(),
        })
    }

    /// Reads the counters after a block: true when the feed broke off or jumped in it.
    fn judge(&mut self) -> bool {
        let Some(now) = self.seen() else {
            return false;
        };
        if !self.began {
            self.began = self.stats.start() == FeedStart::Began;
            self.last = Some(now);
            return false;
        }
        let Some(before) = self.last.replace(now) else {
            self.sounded = now.audio > 0;
            return false;
        };
        let audio = now.audio > before.audio;
        let silent = now.silent > before.silent;
        let jumped = now.resyncs != before.resyncs || now.offset != before.offset;
        // Silence in a block with a gap counted, or in the blocks after that while the run goes
        // on, is lost audio the playout faded itself.
        let gap = now.gaps != before.gaps;
        let lost = silent && (gap || self.in_gap);
        self.in_gap = silent && lost;
        let cut = silent && !lost;
        let broke = self.sounded && (jumped || cut);
        if broke {
            self.holding = true;
        } else if self.holding && audio && !silent && !jumped {
            self.holding = false;
        }
        self.sounded |= audio;
        broke
    }
}

/// The engine's side of a [`Guard`]: tells it of the feeds, from outside the render thread.
pub struct GuardHandle {
    commands: SyncSender<Command>,
    returned: Receiver<Box<Watched>>,
    /// Feeds to let go that the command channel had no room for, oldest first.
    unwatch: Vec<FeedId>,
    channels: usize,
}

impl GuardHandle {
    /// Watches feed `id`, playing by `map` (an entry per output channel), whose counters are
    /// `stats`. Not watched if the channel is full: its edges are then the mixer's alone.
    pub fn watch(&mut self, id: FeedId, stats: &Arc<PlayerStats>, map: &[Option<u16>]) {
        self.collect();
        let mut outputs = vec![false; self.channels];
        for (out, used) in outputs.iter_mut().zip(map) {
            *out = used.is_some();
        }
        let watched = Box::new(Watched {
            id,
            stats: stats.clone(),
            log: stats.delivery_log(),
            outputs,
            last: None,
            began: false,
            sounded: false,
            holding: false,
            breaks: false,
            in_gap: false,
        });
        let _ = self.commands.try_send(Command::Watch(watched));
    }

    /// Stops watching feed `id` (it is being removed, and the mixer fades it).
    pub fn unwatch(&mut self, id: FeedId) {
        if !self.unwatch.contains(&id) {
            self.unwatch.push(id);
        }
        self.collect();
    }

    /// Drops the feeds the guard let go, and sends the removals waiting for room. Never blocks.
    pub fn collect(&mut self) {
        while self.returned.try_recv().is_ok() {}
        while let Some(&id) = self.unwatch.first() {
            if self.commands.try_send(Command::Unwatch(id)).is_err() {
                break;
            }
            self.unwatch.remove(0);
        }
    }
}

/// Holds a mixer's output back by [`HOLD_MS`] to fade it around the edges of its feeds.
pub struct Guard {
    channels: usize,
    /// Frames held back, and frames in a fade.
    hold: usize,
    hold_ns: i64,
    /// The frames held back, then the block being rendered, interleaved.
    line: Vec<f32>,
    /// Each output's gain, in frames of a fade: `hold` is unity.
    levels: Vec<usize>,
    /// Each output held silent this block.
    held: Vec<bool>,
    was_held: Vec<bool>,
    /// The last feed that has begun on each output, while one that broke is looked at.
    taken: Vec<Option<u32>>,
    commands: Receiver<Command>,
    returned: SyncSender<Box<Watched>>,
    // Boxed so that a feed comes and goes as the box it was made in.
    #[allow(clippy::vec_box)]
    feeds: Vec<Box<Watched>>,
    #[allow(clippy::vec_box)]
    returning: Vec<Box<Watched>>,
    /// Measures what the card is given (see [`Guard::measure_with`]).
    tap: Option<Tap>,
}

impl Guard {
    /// A guard for `channels` outputs at `rate`, with room for blocks of up to `most_frames`
    /// (a longer block is made room for, which asks for memory), and its handle.
    pub fn new(channels: usize, rate: u32, most_frames: usize) -> (Guard, GuardHandle) {
        let (commands_tx, commands) = sync_channel(CHANNEL_CAPACITY);
        let (returned, returned_rx) = sync_channel(CHANNEL_CAPACITY);
        let hold = (rate as usize * HOLD_MS as usize / 1000).max(1);
        let guard = Guard {
            channels,
            hold,
            hold_ns: hold as i64 * 1_000_000_000 / i64::from(rate),
            line: vec![0.0; (hold + most_frames) * channels],
            levels: vec![hold; channels],
            held: vec![false; channels],
            was_held: vec![false; channels],
            taken: vec![None; channels],
            commands,
            returned,
            feeds: Vec::with_capacity(MAX_FEEDS),
            returning: Vec::with_capacity(MAX_FEEDS),
            tap: None,
        };
        let handle = GuardHandle {
            commands: commands_tx,
            returned: returned_rx,
            unwatch: Vec::new(),
            channels,
        };
        (guard, handle)
    }

    /// How long the output is held back, in ns.
    pub fn hold_ns(&self) -> i64 {
        self.hold_ns
    }

    /// Measures each block's levels with `tap`, of the guard's channels, as the card gets it.
    pub fn measure_with(&mut self, tap: Tap) {
        self.tap = Some(tap);
    }

    /// Renders `mixer` into `data` (interleaved, the guard's channels), as [`Mixer::render`]
    /// would for a block whose first frame reaches the converter at `play_local_ns`, `ahead_ns`
    /// from now: the mixer renders for [`HOLD_MS`] later, and `data` gets what it rendered
    /// [`HOLD_MS`] before, faded around any feed's break.
    pub fn render(
        &mut self,
        mixer: &mut Mixer,
        data: &mut [f32],
        play_local_ns: i64,
        ahead_ns: i64,
    ) {
        self.take_commands();
        let channels = self.channels;
        let frames = data.len() / channels;
        let (held_len, len) = (self.hold * channels, (self.hold + frames) * channels);
        if self.line.len() < len {
            self.line.resize(len, 0.0);
        }
        mixer.render(
            &mut self.line[held_len..len],
            play_local_ns + self.hold_ns,
            ahead_ns + self.hold_ns,
        );
        self.held.fill(false);
        let mut any = false;
        for feed in &mut self.feeds {
            feed.breaks = feed.judge() || feed.holding;
            any |= feed.breaks;
        }
        if any {
            self.hold();
        }
        let hold = self.hold;
        for channel in 0..channels {
            let held = self.held[channel];
            if held && !self.was_held[channel] {
                // Fades out over what is held back, which leads up to this block.
                for (index, frame) in self.line[..held_len].chunks_exact_mut(channels).enumerate() {
                    frame[channel] *= (hold - 1 - index) as f32 / hold as f32;
                }
            }
            self.was_held[channel] = held;
            let level = &mut self.levels[channel];
            if held {
                *level = 0;
                for frame in self.line[held_len..len].chunks_exact_mut(channels) {
                    frame[channel] = 0.0;
                }
            } else if *level < hold {
                for frame in self.line[held_len..len].chunks_exact_mut(channels) {
                    if *level >= hold {
                        break;
                    }
                    *level += 1;
                    frame[channel] *= *level as f32 / hold as f32;
                }
            }
        }
        data.copy_from_slice(&self.line[..frames * channels]);
        self.line.copy_within(frames * channels..len, 0);
        if let Some(tap) = &mut self.tap {
            tap.measure(data);
        }
    }

    /// Holds the outputs of the feeds that break, but for those on which a later one has begun: what
    /// breaks there is not heard any more. (Feeds are numbered as they are added, and take outputs only
    /// from those before them.)
    fn hold(&mut self) {
        self.taken.fill(None);
        for feed in self.feeds.iter().filter(|f| f.began) {
            for (taken, used) in self.taken.iter_mut().zip(&feed.outputs) {
                if *used {
                    *taken = (*taken).max(Some(feed.id.0));
                }
            }
        }
        for feed in self.feeds.iter().filter(|f| f.breaks) {
            let taken = self.taken.iter().zip(&feed.outputs);
            for (held, (taken, used)) in self.held.iter_mut().zip(taken) {
                *held |= *used && *taken == Some(feed.id.0);
            }
        }
    }

    /// What a feed has taken from those before it they have lost for good, also once it has gone: until the
    /// one that goes on in its place has begun, no other is heard there.
    fn keep_taken(&mut self, gone: &Watched) {
        for feed in self.feeds.iter_mut().filter(|f| f.id.0 < gone.id.0) {
            for (own, taken) in feed.outputs.iter_mut().zip(&gone.outputs) {
                *own &= !taken;
            }
        }
    }

    fn take_commands(&mut self) {
        self.send_returned();
        while self.returning.len() < self.returning.capacity() {
            match self.commands.try_recv() {
                Ok(Command::Watch(feed)) => {
                    if self.feeds.len() < self.feeds.capacity()
                        && feed.outputs.len() == self.channels
                        && !self.feeds.iter().any(|f| f.id == feed.id)
                    {
                        self.feeds.push(feed);
                    } else {
                        self.give_back(feed);
                    }
                }
                Ok(Command::Unwatch(id)) => {
                    if let Some(index) = self.feeds.iter().position(|f| f.id == id) {
                        let feed = self.feeds.swap_remove(index);
                        if feed.began || feed.stats.start() == FeedStart::Began {
                            self.keep_taken(&feed);
                        }
                        self.give_back(feed);
                    }
                }
                Err(_) => break,
            }
        }
    }

    fn give_back(&mut self, feed: Box<Watched>) {
        if !self.returning.is_empty() {
            self.returning.push(feed);
            return;
        }
        if let Err(TrySendError::Full(feed) | TrySendError::Disconnected(feed)) =
            self.returned.try_send(feed)
        {
            self.returning.push(feed);
        }
    }

    fn send_returned(&mut self) {
        while !self.returning.is_empty() {
            let feed = self.returning.remove(0);
            if let Err(TrySendError::Full(feed) | TrySendError::Disconnected(feed)) =
                self.returned.try_send(feed)
            {
                self.returning.insert(0, feed);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;
    use std::sync::atomic::AtomicU32;

    use anyway_stream::anchor::AnchorWriter;
    use anyway_stream::clock::{ClockModel, MediaClock};
    use anyway_stream::playout::LinkOffset;
    use anyway_stream::ring::{ring, RingWriter};
    use anyway_stream::stream_clock::SharedStreamClock;
    use anyway_stream_audio::mixer::{feed_state, FeedState, MixerCommand};
    use anyway_stream_audio::FeedConfig;

    use super::*;
    use crate::sim::Sim;
    use crate::sink::{Sink, TestSink};

    const RATE: u32 = 48_000;
    const PTP_START: i64 = 1_797_000_000_000_000_000;
    const MEDIA: MediaClock = MediaClock {
        sample_rate: RATE,
        offset: 0,
    };
    /// 50 ms: well beyond what this card needs.
    const OFFSET: u32 = 2400;
    /// A tone that lands on every phase at a block's edge.
    const FREQ: f64 = 441.0;
    const LEVEL: f32 = 0.5;

    /// The largest change between samples of the tone: what it does by itself.
    fn tone_step() -> f32 {
        (f64::from(LEVEL) * 2.0 * (std::f64::consts::PI * FREQ / f64::from(RATE)).sin()) as f32
    }

    /// The most a fade may add to the tone's own step: its level over a fade's frames.
    fn allowed() -> f32 {
        tone_step() + LEVEL / (RATE * HOLD_MS / 1000) as f32 + 1e-4
    }

    fn largest_step(samples: &[f32]) -> (f32, usize) {
        samples
            .windows(2)
            .enumerate()
            .map(|(at, pair)| ((pair[1] - pair[0]).abs(), at))
            .fold(
                (0.0, 0),
                |most, step| if step.0 > most.0 { step } else { most },
            )
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |p, s| p.max(s.abs()))
    }

    /// A sender of a sine, writing a ring as packets would, a millisecond at a time.
    struct Tone {
        writer: RingWriter,
        next: i64,
        sending: bool,
        /// Packets still to lose on the way.
        lose: u32,
    }

    /// A one-output card rendering one feed, with exact timing, through a guard or not.
    struct Bench {
        mixer: Mixer,
        commands: SyncSender<MixerCommand>,
        _retired: Receiver<Box<FeedState>>,
        guard: Option<(Guard, GuardHandle)>,
        clock: Arc<SharedStreamClock>,
        /// The PTP time the clock gives at local time 0.
        ptp_at_zero: i64,
        tone: Tone,
        block: usize,
        rendered: u64,
        out: Vec<f32>,
        /// With no guard: render [`HOLD_MS`] later and hold it back by hand, as the guard
        /// does, scaling nothing.
        by_hand: Option<std::collections::VecDeque<f32>>,
        /// Says whether the stream's interface is away.
        anchor: AnchorWriter,
    }

    impl Bench {
        fn new(guarded: bool, block: usize) -> Bench {
            let (commands, command_rx) = sync_channel(16);
            let (retired_tx, retired) = sync_channel(16);
            let clock = Arc::new(SharedStreamClock::new());
            clock.publish(Some(ClockModel::fixed(0, PTP_START)));
            let (writer, reader) = ring(1, RATE as usize);
            let mut config = FeedConfig::new(
                reader,
                clock.clone(),
                MEDIA,
                LinkOffset::fixed(RATE, OFFSET),
                1,
                vec![Some(0)],
            );
            config.running_late = Arc::new(AtomicU32::new(0));
            let map = config.map.clone();
            let mut feed = feed_state(config, RATE, 1).unwrap();
            let anchor = AnchorWriter::new(0);
            feed.anchor_to(anchor.reader());
            let mut guard = guarded.then(|| Guard::new(1, RATE, 4096));
            if let Some((_, handle)) = guard.as_mut() {
                handle.watch(FeedId(1), &feed.stats(), &map);
            }
            commands
                .try_send(MixerCommand::Add(FeedId(1), feed))
                .unwrap();
            Bench {
                mixer: Mixer::new(1, RATE, command_rx, retired_tx),
                commands,
                _retired: retired,
                guard,
                clock,
                ptp_at_zero: PTP_START,
                tone: Tone {
                    writer,
                    next: MEDIA.frame(PTP_START),
                    sending: true,
                    lose: 0,
                },
                block,
                rendered: 0,
                out: Vec::new(),
                by_hand: None,
                anchor,
            }
        }

        fn local_ns(&self) -> i64 {
            (self.rendered * 1_000_000_000 / u64::from(RATE)) as i64
        }

        /// The sender's frame now: its clock is the true one, whatever the receiver's says.
        fn now_frame(&self) -> i64 {
            MEDIA.frame(PTP_START + self.local_ns())
        }

        fn send_until(&mut self, end: i64) {
            let tone = &mut self.tone;
            if !tone.sending {
                tone.next = end;
                return;
            }
            while tone.next + 48 <= end {
                let samples: Vec<f32> = (tone.next..tone.next + 48)
                    .map(|frame| {
                        let cycles =
                            frame.rem_euclid(i64::from(RATE)) as f64 * FREQ / f64::from(RATE);
                        (cycles * TAU).sin() as f32 * LEVEL
                    })
                    .collect();
                if tone.lose > 0 {
                    tone.lose -= 1;
                } else {
                    tone.writer.put(MEDIA.timestamp(tone.next), &samples);
                }
                tone.next += 48;
            }
        }

        /// Renders for `ms` milliseconds of the card's time.
        fn run_ms(&mut self, ms: u64) {
            let end = self.rendered + ms * u64::from(RATE) / 1000;
            let mut data = vec![0.0f32; self.block];
            while self.rendered < end {
                self.send_until(self.now_frame());
                let local = self.local_ns();
                let ahead = 2_000_000;
                data.fill(1.0);
                match (self.guard.as_mut(), self.by_hand.as_mut()) {
                    (Some((guard, _)), _) => {
                        guard.render(&mut self.mixer, &mut data, local + ahead, ahead);
                        self.out.extend_from_slice(&data);
                    }
                    (None, Some(line)) => {
                        let hold = 5_000_000;
                        self.mixer
                            .render(&mut data, local + ahead + hold, ahead + hold);
                        line.extend(data.iter());
                        self.out.extend(line.drain(..data.len()));
                    }
                    (None, None) => {
                        self.mixer.render(&mut data, local + ahead, ahead);
                        self.out.extend_from_slice(&data);
                    }
                }
                self.rendered += self.block as u64;
            }
        }

        /// The receiver's clock steps by `ns` (a new PTP leader, or a jump in the media clock).
        fn step_clock(&mut self, ns: i64) {
            self.ptp_at_zero += ns;
            self.clock
                .publish(Some(ClockModel::fixed(0, self.ptp_at_zero)));
        }

        fn remove(&mut self) {
            if let Some((_, handle)) = self.guard.as_mut() {
                handle.unwatch(FeedId(1));
            }
            self.commands
                .try_send(MixerCommand::Remove(FeedId(1)))
                .unwrap();
        }
    }

    /// Plays 400 ms, does `event`, plays `after_ms`; the output from 300 ms on.
    fn around(guarded: bool, block: usize, event: impl Fn(&mut Bench), after_ms: u64) -> Vec<f32> {
        played(Bench::new(guarded, block), event, after_ms)
    }

    /// [`around`] with no guard, rendered later and held back by hand as the guard does.
    fn by_hand(block: usize, event: impl Fn(&mut Bench), after_ms: u64) -> Vec<f32> {
        let mut bench = Bench::new(false, block);
        let hold = (RATE * HOLD_MS / 1000) as usize;
        bench.by_hand = Some(std::iter::repeat_n(0.0, hold).collect());
        played(bench, event, after_ms)
    }

    fn played(mut bench: Bench, event: impl Fn(&mut Bench), after_ms: u64) -> Vec<f32> {
        bench.run_ms(400);
        assert!(
            peak(&bench.out[bench.out.len() - 4800..]) > 0.45,
            "the tone is not playing"
        );
        event(&mut bench);
        bench.run_ms(after_ms);
        bench.out.split_off(300 * 48)
    }

    fn unplug(bench: &mut Bench) {
        bench.tone.sending = false;
    }

    fn unplug_and_replug(bench: &mut Bench) {
        bench.tone.sending = false;
        bench.run_ms(700);
        bench.tone.sending = true;
    }

    /// The cable pulled and put back, as the receive session says it: the interface away (the
    /// audio still in the ring is not played), and back.
    fn away_and_back(bench: &mut Bench) {
        bench.tone.sending = false;
        bench.anchor.set_away(true);
        bench.run_ms(700);
        bench.anchor.set_away(false);
        bench.tone.sending = true;
    }

    fn assert_click_free(out: &[f32], what: &str) {
        let (step, at) = largest_step(out);
        assert!(
            step <= allowed(),
            "{what}: a step of {step} at {at}, {} allowed",
            allowed()
        );
    }

    #[test]
    fn steady_audio_is_the_mixers_sample_for_sample() {
        for block in [128, 256, 1024] {
            let guarded = around(true, block, |_| {}, 600);
            assert_eq!(by_hand(block, |_| {}, 600), guarded, "block {block}");
            // Told to render that much later, it stays in time with a card with no guard
            // (within the resampler's rounding).
            let plain = around(false, block, |_| {}, 600);
            for (at, (a, b)) in plain.iter().zip(&guarded).enumerate() {
                assert!(
                    (a - b).abs() < 1e-6,
                    "block {block}, at {at}: {a} against {b}"
                );
            }
        }
    }

    #[test]
    fn the_stream_stopping_is_a_cut_unguarded_and_a_fade_guarded() {
        // The audio received runs out: unguarded, the card stops dead.
        let plain = around(false, 256, unplug, 600);
        let (step, _) = largest_step(&plain);
        assert!(step > 2.0 * allowed(), "no cut to guard against: {step}");
        for block in [128, 256, 1024] {
            let out = around(true, block, unplug, 600);
            assert_click_free(&out, &format!("stopping, block {block}"));
            assert_eq!(peak(&out[out.len() - 4800..]), 0.0, "sound after the stop");
        }
    }

    #[test]
    fn the_stream_coming_back_fades_in() {
        for block in [128, 256, 1024] {
            let out = around(true, block, unplug_and_replug, 600);
            assert_click_free(&out, &format!("back, block {block}"));
            assert!(
                peak(&out[out.len() - 4800..]) > 0.45,
                "not back at full level, block {block}"
            );
        }
    }

    #[test]
    fn the_interface_going_away_and_back_fades_out_and_in() {
        let plain = around(false, 256, away_and_back, 600);
        let (step, _) = largest_step(&plain);
        assert!(step > 2.0 * allowed(), "no cut to guard against: {step}");
        for block in [128, 256, 1024] {
            let out = around(true, block, away_and_back, 600);
            assert_click_free(&out, &format!("away, block {block}"));
            assert!(
                peak(&out[out.len() - 4800..]) > 0.45,
                "not back, block {block}"
            );
        }
    }

    #[test]
    fn lost_packets_keep_the_playouts_own_fades_wherever_they_fall() {
        // A hole behind the newest frame received is faded by the playout, and counted as a gap
        // only in the block that begins it: the guard leaves it alone however the blocks fall.
        for block in [128, 256, 1024] {
            for packets in [1, 3, 30] {
                for ms in 0..6 {
                    let lose = |bench: &mut Bench| {
                        bench.run_ms(ms);
                        bench.tone.lose = packets;
                    };
                    let guarded = around(true, block, lose, 300);
                    let what = format!("block {block}, {packets} lost, {ms} ms on");
                    let whole = by_hand(block, |bench: &mut Bench| bench.run_ms(ms), 300);
                    assert!(whole != guarded, "{what}: nothing was lost");
                    assert!(
                        by_hand(block, lose, 300) == guarded,
                        "{what}: the guard changed it"
                    );
                }
            }
        }
    }

    #[test]
    fn a_clock_step_is_faded_out_and_in() {
        // A new PTP leader, or the switch between PTP and the stream's own timing, steps the
        // receiver's clock; the playout resyncs to it, which unguarded splices the audio.
        for ms in [3, 30] {
            let step_by = |bench: &mut Bench| bench.step_clock(ms * 1_000_000);
            let plain = around(false, 256, step_by, 600);
            let (step, _) = largest_step(&plain);
            assert!(
                step > 2.0 * allowed(),
                "{ms} ms: no splice to guard against: {step}"
            );
            for block in [128, 256, 1024] {
                let out = around(true, block, step_by, 600);
                assert_click_free(&out, &format!("{ms} ms step, block {block}"));
                assert!(
                    peak(&out[out.len() - 4800..]) > 0.45,
                    "not back, block {block}"
                );
            }
        }
    }

    #[test]
    fn a_removed_feed_keeps_the_mixers_own_fade() {
        let guarded = around(true, 256, Bench::remove, 200);
        assert_eq!(by_hand(256, Bench::remove, 200), guarded);
        assert_click_free(&guarded, "removed");
    }

    /// Two streams on one output behind a guard that has played for 300 ms: 0 is heard, at 0.5, and 1 is
    /// at 0.25.
    fn two(block: usize, seed: u64) -> (Sim, impl Fn(&mut Sim, usize) -> Arc<PlayerStats>) {
        let mut sim = Sim::new(TestSink::guarded(1, RATE), 1, block, seed);
        for level in [0.5, 0.25] {
            sim.stream(&[level]);
        }
        let run =
            |sim: &mut Sim, ms: usize| (0..ms * 48 / sim.block_frames()).for_each(|_| sim.block());
        let add = |sim: &mut Sim, n: usize| {
            let reader = sim.streams[n].reader.clone();
            let offset = LinkOffset::automatic(RATE, 480);
            let (clock, media) = (sim.clock(), sim.media());
            let config = FeedConfig::new(reader, clock, media, offset, 1, vec![Some(0)]);
            sim.sink.clone().add(config).unwrap().1
        };
        run(&mut sim, 300);
        add(&mut sim, 0);
        run(&mut sim, 500);
        assert!((sim.plays(0) - 0.5).abs() < 1e-5);
        (sim, add)
    }

    #[test]
    fn a_feed_that_waits_silences_nothing_whatever_its_stream_does() {
        for block in [128, 480, 1_024] {
            for seed in 0..20 {
                let (mut sim, add) = two(block, seed);
                sim.streams[1].sends = false;
                (0..100 * 48 / block).for_each(|_| sim.block());
                let from = sim.frames();
                let stats = add(&mut sim, 1);
                // Its stream comes and goes, comes too late to be heard, and stops for good.
                let mut ms = 0;
                while ms < 4_000 && stats.start() == FeedStart::Waiting {
                    sim.streams[1].sends = ms < 3_000 && sim.random(2) == 0;
                    sim.streams[1].late_ms = [0, 700][sim.random(2) as usize];
                    let some = 1 + sim.random(40) as usize;
                    (0..some * 48 / block + 1).for_each(|_| {
                        if stats.start() == FeedStart::Waiting {
                            sim.block()
                        }
                    });
                    ms += some;
                }
                assert_eq!(
                    sim.below_ms(0, from, 0.249),
                    0.0,
                    "blocks of {block}, {seed}"
                );
            }
        }
    }

    #[test]
    fn what_a_feed_that_was_replaced_does_is_not_heard() {
        for block in [128, 480, 1_024] {
            for before in 0..12 {
                let (mut sim, add) = two(block, before);
                // Its audio ends a moment before the other begins, in that block, or after.
                sim.streams[0].sends = false;
                let stats = add(&mut sim, 1);
                while stats.start() == FeedStart::Waiting {
                    sim.block();
                }
                let from = sim.frames();
                // The first is not taken out: the engine looks only now and then.
                (0..600 * 48 / block).for_each(|_| sim.block());
                // What is held back plays first, and the end of the fade.
                let low = sim.below_ms(0, from + 2 * 240, 0.249);
                assert_eq!(low, 0.0, "blocks of {block}");
                assert!((sim.plays(0) - 0.25).abs() < 1e-5);
            }
        }
    }

    /// Outputs that change streams at random, many at once, while feeds come and go in every order: one
    /// whose stream goes on is never quieter than the quieter of the two, whatever the streams do that it
    /// has lost; and one whose stream stops is faded out.
    #[test]
    fn outputs_that_change_at_random_dip_for_no_stream_they_have_lost() {
        const OUTPUTS: usize = 4;
        const LEVELS: [f32; 4] = [0.3, 0.4, 0.5, 0.6];
        struct Fed {
            id: FeedId,
            stats: Arc<PlayerStats>,
            stream: usize,
            map: Vec<bool>,
            /// It has lost some of them.
            lost: bool,
        }
        let runs = std::env::var("GUARD_RUNS").map_or(20, |n| n.parse().unwrap());
        let (mut changes, mut stops) = (0, 0);
        for seed in 1..=runs {
            let block = [128, 256, 480, 1_024][seed as usize % 4];
            let mut sim = Sim::new(TestSink::guarded(OUTPUTS, RATE), OUTPUTS, block, seed);
            LEVELS.iter().for_each(|l| {
                sim.stream(&[*l]);
            });
            let mut feeds: Vec<Fed> = Vec::new();
            // What each output is to play.
            let mut plays: [Option<usize>; OUTPUTS] = [None; OUTPUTS];
            (0..300 * 48 / block).for_each(|_| sim.block());
            for _ in 0..40 {
                // What each output is heard to play now.
                let heard = |n: usize| {
                    let is = |s: &usize| (sim.plays(n) - LEVELS[*s]).abs() < 1e-3;
                    plays[n].filter(|s| sim.streams[*s].sends && is(s))
                };
                let was: Vec<Option<usize>> = (0..OUTPUTS).map(heard).collect();
                // One stream for some outputs, which may have it already on others.
                let stream = sim.random(4) as usize;
                if !sim.streams[stream].sends {
                    sim.streams[stream].sends = true;
                    (0..200 * 48 / block).for_each(|_| sim.block());
                }
                let some = 1 + sim.random((1 << OUTPUTS) - 1);
                let off = sim.random(4) == 0;
                for (n, plays) in plays
                    .iter_mut()
                    .enumerate()
                    .filter(|(n, _)| some >> n & 1 == 1)
                {
                    match off {
                        true if n % 2 == 0 => *plays = None,
                        _ => *plays = Some(stream),
                    }
                }
                let from = sim.frames();
                // Each stream whose outputs are others now has a new feed, and its old one goes at once, or once
                // the new one has begun, or a little later.
                let mut late = Vec::new();
                for s in 0..4 {
                    let map: Vec<bool> = plays.iter().map(|p| *p == Some(s)).collect();
                    let old = feeds.iter().position(|f| f.stream == s);
                    if old.map_or(!map.contains(&true), |o| {
                        !feeds[o].lost && feeds[o].map == map
                    }) {
                        continue;
                    }
                    // One that is silent may stay as it is, with outputs that it has lost.
                    if let Some(o) = old.filter(|_| map.contains(&true) && !sim.streams[s].sends) {
                        feeds[o].lost = true;
                        continue;
                    }
                    let old = old.map(|o| feeds.remove(o));
                    if map.contains(&true) {
                        let reader = sim.streams[s].reader.clone();
                        let offset = LinkOffset::automatic(RATE, 480);
                        let channels = map.iter().map(|m| m.then_some(0)).collect();
                        let (clock, media) = (sim.clock(), sim.media());
                        let config =
                            FeedConfig::new(reader, clock, media, offset, OUTPUTS, channels);
                        let (id, stats) = sim.sink.clone().add(config).unwrap();
                        feeds.push(Fed {
                            id,
                            stats,
                            stream: s,
                            map,
                            lost: false,
                        });
                    }
                    let Some(old) = old else { continue };
                    let gives =
                        (0..OUTPUTS).any(|n| old.map[n] && plays[n].is_some_and(|p| p != s));
                    match sim.random(2) {
                        // (Not where another stream is to follow: it has yet to begin.)
                        0 if !gives => sim.sink.clone().remove(old.id),
                        _ => late.push((old, sim.random(3))),
                    }
                }
                let mut blocks = 0;
                let begun = |sim: &Sim, feeds: &[Fed]| {
                    let mut heard = feeds.iter().filter(|f| sim.streams[f.stream].sends);
                    heard.all(|f| f.stats.start() == FeedStart::Began)
                };
                while !late.is_empty() || !begun(&sim, &feeds) {
                    sim.block();
                    blocks += 1;
                    assert!(blocks < 48_000 / block, "seed {seed}: not begun");
                    if begun(&sim, &feeds) {
                        late.retain_mut(|(old, after)| {
                            let goes = *after == 0;
                            if goes {
                                sim.sink.clone().remove(old.id);
                            }
                            *after = after.saturating_sub(1);
                            !goes
                        });
                    }
                }
                changes += 1;
                // Streams stop, whether anybody hears them or not, for a moment or for good.
                for s in 0..4 {
                    if sim.random(4) == 0 {
                        sim.streams[s].sends = false;
                    }
                }
                // (What is held back is of the change before, for 5 ms.)
                let more = 15 + sim.random(120) as usize;
                (0..more * 48 / block + 1).for_each(|_| sim.block());
                for n in 0..OUTPUTS {
                    let (Some(before), Some(now)) = (was[n], plays[n]) else {
                        continue;
                    };
                    if !sim.streams[before].sends || !sim.streams[now].sends {
                        continue;
                    }
                    let least = LEVELS[before].min(LEVELS[now]) - 0.001;
                    let low = sim.below_ms(n, from, least);
                    assert_eq!(
                        low, 0.0,
                        "seed {seed}, blocks of {block}: output {n}, {before} to {now}"
                    );
                }
            }
            // All streams stop: each output fades, whoever has gone before.
            let from = sim.frames();
            let sent: Vec<bool> = sim.streams.iter().map(|s| s.sends).collect();
            sim.streams.iter_mut().for_each(|s| s.sends = false);
            (0..200 * 48 / block).for_each(|_| sim.block());
            for (n, out) in sim.out.iter().enumerate() {
                let (step, _) = largest_step(&out[from..]);
                assert!(
                    step <= 0.6 / 240.0 + 1e-4,
                    "seed {seed}: output {n} has a step of {step}"
                );
                assert_eq!(*out.last().unwrap(), 0.0);
                stops += usize::from(plays[n].is_some_and(|p| sent[p]));
            }
        }
        assert!(changes >= 40 * runs as usize && stops > runs as usize);
    }

    /// One that never began has taken nothing: what it was to replace is heard on, and is faded when it
    /// breaks off. So it is when its stream sends, and it was taken out before it was heard.
    #[test]
    fn what_a_feed_that_never_began_was_to_take_is_still_faded() {
        for block in [128, 480, 1_024] {
            for sends in [false, true] {
                let (mut sim, _) = two(block, 1);
                sim.streams[1].sends = sends;
                (0..100 * 48 / block).for_each(|_| sim.block());
                let reader = sim.streams[1].reader.clone();
                let offset = LinkOffset::automatic(RATE, 480);
                let (clock, media) = (sim.clock(), sim.media());
                let config = FeedConfig::new(reader, clock, media, offset, 1, vec![Some(0)]);
                let (id, stats) = sim.sink.clone().add(config).unwrap();
                if !sends {
                    (0..200 * 48 / block).for_each(|_| sim.block());
                }
                sim.sink.clone().remove(id);
                (0..100 * 48 / block).for_each(|_| sim.block());
                assert_eq!(stats.start(), FeedStart::Never);
                assert!((sim.plays(0) - 0.5).abs() < 1e-5, "it is heard on");
                let from = sim.frames();
                sim.streams[0].sends = false;
                (0..300 * 48 / block).for_each(|_| sim.block());
                let (step, _) = largest_step(&sim.out[0][from..]);
                assert!(
                    step <= 0.5 / 240.0 + 1e-4,
                    "blocks of {block}: a step of {step}"
                );
                assert_eq!(sim.plays(0), 0.0);
            }
        }
    }
}
