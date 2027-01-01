// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Virtual sound cards: a card whose outputs and inputs are as many as a person sets (the
//! patch's `[card]`), opened again with the new counts when they change.
//!
//! The null card is in the engine alone: its outputs are played by a thread at the card's rate
//! and heard by nothing, and its inputs are silence. Streams are still received (and counted)
//! and sent, so a machine with no sound device and no sound server (a headless Raspberry Pi)
//! can be patched and routed. The system's own virtual cards (PipeWire's on Linux, the Anyway
//! Card on macOS) are opened through the same seam: a [`Sink`] for the outputs and a
//! [`SoundSource`] for the inputs, made with the counts in force.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use anyway_stream::clock::{ClockModel, MediaClock};
use anyway_stream::net::local_now_ns;
use anyway_stream::send_session::PacketSource;
use anyway_stream_audio::{AddError, FeedConfig, FeedId, PlayerStats};

use crate::levels::SinkLevels;
use crate::mixer_front::MixerFront;
use crate::runner::SinkOpener;
use crate::sink::{Sink, AHEAD_NS};
use crate::source::{SendFeed, SoundSource, SourceOpener};

/// The rate of the null card.
pub const NULL_RATE: u32 = 48_000;
/// How often the null card's outputs are played: each pass plays the frames due since the last.
const NULL_TICK: Duration = Duration::from_millis(2);

/// The count in force of a virtual card's outputs or inputs, read each time the card is opened.
pub type Count = Arc<dyn Fn() -> usize + Send + Sync>;

/// The most the null card plays late: what it was too late for before that is skipped.
const NULL_MOST: u64 = NULL_RATE as u64 / 10;
/// The longest block it plays, 10 ms: what is due is played in blocks no longer, since a feed
/// sets its delay by the longest block it was ever asked for.
const NULL_BLOCK: u64 = NULL_RATE as u64 / 100;

/// What the null card's thread is to play: the frames due by the local clock and not yet played.
struct Due {
    began_ns: i64,
    /// Frames played or skipped since it began.
    played: u64,
}

impl Due {
    fn new(began_ns: i64) -> Due {
        Due {
            began_ns,
            played: 0,
        }
    }

    /// The local time the next block plays at, and its frames; None when none are due. After a
    /// stall (the machine asleep or overloaded) the latest [`NULL_MOST`] are played, each block
    /// at its own time, and the rest skipped: the card is not late from then on.
    fn next(&mut self, now_ns: i64) -> Option<(i64, usize)> {
        // In 128 bits: frames times 10^9 pass 64 after 107 hours.
        let elapsed = i128::from(now_ns) - i128::from(self.began_ns);
        let due = u64::try_from(elapsed * i128::from(NULL_RATE) / 1_000_000_000).unwrap_or(0);
        self.played = self.played.max(due.saturating_sub(NULL_MOST));
        let frames = due.saturating_sub(self.played).min(NULL_BLOCK);
        if frames == 0 {
            return None;
        }
        let at = i128::from(self.played) * 1_000_000_000 / i128::from(NULL_RATE);
        self.played += frames;
        Some((self.began_ns + at as i64, frames as usize))
    }
}

impl Due {
    /// One round of the card's thread: plays the next block, if any is due, and says how long to
    /// sleep before the next round (None: at once).
    fn round(&mut self, now_ns: i64, mut render: impl FnMut(i64, usize)) -> Option<Duration> {
        let Some((at, frames)) = self.next(now_ns) else {
            return Some(NULL_TICK);
        };
        render(at, frames);
        // A full block may have more due behind it; after less, nothing is, until a tick on.
        (frames < NULL_BLOCK as usize).then_some(NULL_TICK)
    }
}

/// The null card's outputs: a mixer a thread plays at [`NULL_RATE`], keeping to the local
/// clock, into nothing. The engine reaches the mixer through channels only ([`MixerFront`]): a
/// card that cannot keep up (many streams on a small machine) plays late, and holds nothing up.
/// The thread stops when the sink is dropped.
pub struct NullSink {
    front: MixerFront,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl NullSink {
    pub fn new(channels: usize) -> NullSink {
        let (front, mut mixer, mut tap) = MixerFront::unguarded(channels, NULL_RATE);
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let thread = std::thread::Builder::new()
            .name("anyway-null-card".into())
            .spawn(move || {
                let mut data = vec![0.0f32; NULL_BLOCK as usize * channels];
                let mut due = Due::new(local_now_ns());
                while !s.load(Ordering::Relaxed) {
                    let render = |at: i64, frames: usize| {
                        let block = &mut data[..frames * channels];
                        mixer.render(block, at + AHEAD_NS, AHEAD_NS);
                        tap.measure(block);
                    };
                    if let Some(wait) = due.round(local_now_ns(), render) {
                        std::thread::sleep(wait);
                    }
                }
            })
            .ok();
        NullSink {
            front,
            stop,
            thread,
        }
    }
}

impl Drop for NullSink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Sink for NullSink {
    fn channels(&self) -> usize {
        self.front.channels()
    }
    fn rate(&self) -> u32 {
        NULL_RATE
    }
    fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
        self.front.add(config)
    }
    fn remove(&mut self, id: FeedId) {
        self.front.remove(id)
    }
    fn remove_unheard(&mut self, id: FeedId) -> bool {
        self.front.remove_unheard(id)
    }
    fn collect(&mut self) {
        self.front.collect()
    }
    fn failed(&self) -> Option<String> {
        match &self.thread {
            None => Some("the null card's thread could not be started".into()),
            // It goes on until the sink is dropped, so it ended by a fault: the engine drops
            // this card and opens another.
            Some(t) if t.is_finished() => Some("the null card's thread ended by a fault".into()),
            Some(_) => None,
        }
    }
    fn feeds(&self) -> usize {
        self.front.feeds()
    }
    fn levels(&self) -> Option<SinkLevels> {
        Some(self.front.levels().into())
    }
}

/// The null card's inputs: silence, as many channels as it has.
pub struct NullSource {
    channels: usize,
}

impl NullSource {
    pub fn new(channels: usize) -> NullSource {
        NullSource { channels }
    }
}

struct Silence;

impl PacketSource for Silence {
    fn fill(&mut self, frame: i64, _: &ClockModel, _: &MediaClock, samples: &mut [f32]) -> i64 {
        samples.fill(0.0);
        frame
    }
}

impl SendFeed for Silence {}

impl SoundSource for NullSource {
    fn channels(&self) -> usize {
        self.channels
    }
    fn failed(&self) -> Option<String> {
        None
    }
    fn packet_source(&mut self, pick: &[u16]) -> Result<Box<dyn SendFeed>, String> {
        if pick.is_empty() || pick.len() > crate::core::patch::MAX_SEND_CHANNELS {
            return Err(format!("a pick of {} inputs cannot be sent", pick.len()));
        }
        if let Some(beyond) = pick.iter().find(|&&p| usize::from(p) >= self.channels) {
            return Err(format!(
                "input {} is picked and the card has {} inputs",
                beyond + 1,
                self.channels
            ));
        }
        Ok(Box::new(Silence))
    }
}

/// Why a virtual card set to no outputs has no sink: nothing is played.
pub const NO_OUTPUTS: &str = "the virtual card has no outputs";

/// Opens the null card's outputs, as many as `count` says at each open; with none, there is
/// nothing to play on ([`NO_OUTPUTS`]).
pub fn null_sink_opener(count: Count) -> SinkOpener {
    Box::new(move || match count() {
        0 => Err(NO_OUTPUTS.to_string()),
        n => Ok(Box::new(NullSink::new(n)) as Box<dyn Sink>),
    })
}

/// Opens the null card's inputs, as many as `count` says at each open.
pub fn null_source_opener(count: Count) -> SourceOpener {
    Box::new(move || Ok(Box::new(NullSource::new(count())) as Box<dyn SoundSource>))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_stream::clock::ClockSource;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn a_null_card_opens_with_the_count_in_force() {
        let n = Arc::new(AtomicUsize::new(4));
        let c = n.clone();
        let mut open = null_sink_opener(Arc::new(move || c.load(Ordering::Relaxed)));
        let sink = open().unwrap();
        assert_eq!(
            (sink.channels(), sink.rate(), sink.failed()),
            (4, 48_000, None)
        );
        drop(sink);
        n.store(0, Ordering::Relaxed);
        assert_eq!(open().err().as_deref(), Some(NO_OUTPUTS));
        let c = n.clone();
        n.store(2, Ordering::Relaxed);
        let mut source = null_source_opener(Arc::new(move || c.load(Ordering::Relaxed)))().unwrap();
        assert_eq!(source.channels(), 2);
        let mut feed = source.packet_source(&[1, 0]).unwrap();
        let mut samples = vec![1.0f32; 96];
        let model = ClockModel::fixed(0, 0);
        let media = MediaClock {
            sample_rate: 48_000,
            offset: 0,
        };
        assert_eq!(feed.fill(48, &model, &media, &mut samples), 48);
        assert!(samples.iter().all(|s| *s == 0.0), "silence");
        assert!(source.packet_source(&[2]).is_err(), "input 3 of 2");
    }

    /// A feed's clock that holds the thread that renders it until it is let go.
    struct Holding {
        reached: std::sync::mpsc::SyncSender<()>,
        go: Arc<AtomicBool>,
    }

    impl ClockSource for Holding {
        fn clock(&self) -> Option<ClockModel> {
            None
        }
        fn try_clock(&self) -> Option<Option<ClockModel>> {
            let _ = self.reached.try_send(());
            while !self.go.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1));
            }
            Some(None)
        }
    }

    /// A mono feed to the first of two outputs, of a stream nothing has come of.
    fn feed(clock: Arc<dyn ClockSource>) -> FeedConfig {
        FeedConfig::new(
            anyway_stream::ring::ring(1, 4_800).1,
            clock,
            MediaClock {
                sample_rate: 48_000,
                offset: 0,
            },
            anyway_stream::playout::LinkOffset::fixed(48_000, 480),
            1,
            vec![Some(0), None],
        )
    }

    /// The engine's pass never waits for the card's thread, however long that takes to render:
    /// with one lock for both, a card that could not keep up held the pass until the watchdog
    /// ended the engine.
    #[test]
    fn the_engine_does_not_wait_for_a_null_card_that_is_rendering() {
        let (reached, at_render) = std::sync::mpsc::sync_channel(1);
        let go = Arc::new(AtomicBool::new(false));
        let clock = Arc::new(Holding {
            reached,
            go: go.clone(),
        });
        let mut sink = NullSink::new(2);
        let (id, _) = sink.add(feed(clock.clone())).unwrap();
        at_render
            .recv_timeout(Duration::from_secs(60))
            .expect("the card never rendered the feed");
        // All a pass asks of its sink, while the card's thread is in the middle of a block.
        let (done, passed) = std::sync::mpsc::channel();
        let pass = std::thread::spawn(move || {
            sink.collect();
            let seen = (sink.channels(), sink.rate(), sink.failed(), sink.feeds());
            let added = sink.add(feed(clock)).is_ok();
            sink.remove(id);
            done.send((seen, added)).unwrap();
            sink
        });
        let answered = passed.recv_timeout(Duration::from_secs(10));
        go.store(true, Ordering::Relaxed);
        drop(pass.join().unwrap());
        assert_eq!(
            answered.expect("the pass waited for the card's thread"),
            ((2, NULL_RATE, None, 1), true)
        );
    }

    /// A feed's clock that faults the thread that renders it.
    struct Faulting;

    impl ClockSource for Faulting {
        fn clock(&self) -> Option<ClockModel> {
            None
        }
        fn try_clock(&self) -> Option<Option<ClockModel>> {
            panic!("a fault in the null card's thread (this test's own)");
        }
    }

    /// Else the engine would keep a card nothing plays: every feed refused, for good.
    #[test]
    fn a_null_card_whose_thread_faulted_says_so_and_the_engine_opens_another() {
        let mut sink = NullSink::new(2);
        assert_eq!(sink.failed(), None);
        sink.add(feed(Arc::new(Faulting))).unwrap();
        let began = std::time::Instant::now();
        while sink.failed().is_none() {
            assert!(began.elapsed() < Duration::from_secs(60), "never said");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            sink.failed().as_deref(),
            Some("the null card's thread ended by a fault")
        );
        // As the engine's pass sees it.
        let mut cards = vec![NullSink::new(2), sink];
        let mut runner = crate::runner::Runner::new(
            std::net::Ipv4Addr::LOCALHOST,
            Box::new(move || match cards.pop() {
                Some(card) => Ok(Box::new(card) as Box<dyn Sink>),
                None => Err("no more cards".into()),
            }),
        );
        assert_eq!(
            runner.drop_failed().as_deref(),
            Some("the null card's thread ended by a fault")
        );
        assert!(runner.open_if_missing(), "another card is opened");
        assert_eq!(runner.drop_failed(), None);
    }

    #[test]
    fn a_null_card_plays_what_is_due_and_skips_what_it_was_too_late_for() {
        let ns = |frames: u64| frames as i64 * 1_000_000_000 / i64::from(NULL_RATE);
        // On time: every frame due, once, at its own time.
        let mut due = Due::new(1_000);
        assert_eq!(due.next(1_000), None);
        assert_eq!(due.next(1_000 + ns(96)), Some((1_000, 96)));
        assert_eq!(due.next(1_000 + ns(96)), None);
        assert_eq!(due.next(1_000 + ns(192)), Some((1_000 + ns(96), 96)));
        // Away for a second: the last 100 ms, in blocks of 10, each at the time it was due, so
        // the card is not behind the streams for good.
        let mut now = 1_000 + ns(192 + 48_000);
        let late = |due: &mut Due, now: i64| {
            for block in 0..10 {
                assert_eq!(due.next(now), Some((now - ns(4_800 - 480 * block), 480)));
            }
            assert_eq!(due.next(now), None);
        };
        late(&mut due, now);
        assert_eq!(due.next(now + ns(96)), Some((now, 96)));
        // A clock that went back plays nothing until it is past where it was.
        assert_eq!(due.next(0), None);
        // Still at its time after five days (64 bits of frames times 10^9 last 107 hours).
        now = 1_000 + 5 * 86_400 * 1_000_000_000;
        late(&mut due, now);
        assert_eq!(due.next(now + ns(96)), Some((now, 96)));
    }

    /// Runs the card's rounds over `span_ns` of simulated time from `from_ns`, a render taking
    /// `render_ns`; the frames of each block rendered.
    fn rounds(due: &mut Due, from_ns: i64, span_ns: i64, render_ns: i64) -> Vec<usize> {
        let (mut now, mut blocks) = (from_ns, Vec::new());
        while now < from_ns + span_ns {
            let before = blocks.len();
            let wait = due.round(now, |_, frames| blocks.push(frames));
            now += render_ns * (blocks.len() - before) as i64;
            // A round costs something itself: a loop that never sleeps still ends.
            now += wait.map_or(1_000, |w| w.as_nanos() as i64);
        }
        blocks
    }

    /// Rendering a block costs much the same for one frame as for a hundred, so the card sleeps
    /// a tick after what is due is played. Going round at once instead, it found the few frames
    /// that came due during the render, and played those, and so on: on a Raspberry Pi 63 % of a
    /// core for 8 streams, not 23 %.
    #[test]
    fn a_null_card_renders_at_most_once_a_tick() {
        const SECOND: i64 = 1_000_000_000;
        let ticks = SECOND / NULL_TICK.as_nanos() as i64;
        for render_ns in [20_000, 300_000, 1_500_000] {
            let blocks = rounds(&mut Due::new(0), 0, SECOND, render_ns);
            let frames: usize = blocks.iter().sum();
            assert!(
                blocks.len() as i64 <= ticks,
                "{} renders in {ticks} ticks, each taking {render_ns} ns",
                blocks.len()
            );
            // And all that was due is played, but the last round's.
            assert!((47_500..=48_000).contains(&frames), "{frames} frames");
        }
        // Behind, it catches up in full blocks with no sleep between them.
        let mut due = Due::new(0);
        let blocks = rounds(&mut due, SECOND, 20_000_000, 300_000);
        assert_eq!(blocks[..10], [480; 10], "{blocks:?}");
        assert!(blocks.len() <= 20, "{blocks:?}");
    }

    /// After a stall a block's time jumps by the whole gap. The feed jumps with it, once, and
    /// plays the stream's present: never what was missed, late, and with the delay it had.
    #[test]
    fn after_a_stall_a_feed_plays_the_present() {
        const PTP: i64 = 1_797_000_000_000_000_000;
        const MS: i64 = 1_000_000;
        /// How far behind the stream the feed plays: 50 ms.
        const OFFSET: u32 = 2_400;
        let media = MediaClock {
            sample_rate: NULL_RATE,
            offset: 0,
        };
        // The stream's sample at a frame, so that what is played says which frame it was.
        let tone = |frame: f64| {
            let cycles = frame.rem_euclid(f64::from(NULL_RATE)) * 441.0 / f64::from(NULL_RATE);
            (0.5 * (std::f64::consts::TAU * cycles).sin()) as f32
        };
        // Shorter than the feed's ring (1 s), longer, and far longer.
        for gap_ms in [150, 700, 3_000, 10_000] {
            let clock = Arc::new(anyway_stream::stream_clock::SharedStreamClock::new());
            clock.publish(Some(ClockModel::fixed(0, PTP)));
            let (mut writer, reader) = anyway_stream::ring::ring(1, NULL_RATE as usize);
            let (mut front, mut mixer, _tap) = MixerFront::unguarded(1, NULL_RATE);
            let offset = anyway_stream::playout::LinkOffset::fixed(NULL_RATE, OFFSET);
            let config = FeedConfig::new(reader, clock, media, offset, 1, vec![Some(0)]);
            let (_, stats) = front.add(config).unwrap();
            let mut due = Due::new(0);
            let mut data = vec![0.0f32; NULL_MOST as usize];
            let mut sent = media.frame(PTP);
            assert_eq!(sent % i64::from(NULL_RATE), 0);
            // The card's thread looks every 2 ms, but not in the gap; the stream goes on.
            let stall = 1_000..1_000 + gap_ms;
            let mut heard_wrong = 0;
            for now_ms in (0..stall.end + 1_000).filter(|t| t % 2 == 0) {
                let now = now_ms * MS;
                while sent + 48 <= media.frame(PTP + now) {
                    let block: Vec<f32> = (sent..sent + 48).map(|f| tone(f as f64)).collect();
                    writer.put(media.timestamp(sent), &block);
                    sent += 48;
                }
                if stall.contains(&now_ms) {
                    continue;
                }
                while let Some((at, frames)) = due.next(now) {
                    let resyncs = stats.read().2;
                    mixer.render(&mut data[..frames], at + AHEAD_NS, AHEAD_NS);
                    assert!(
                        now_ms == stall.end || stats.read().2 == resyncs,
                        "a resync at {now_ms} ms, away from the stall's end"
                    );
                    // From half a second on, each side of the stall: the frame due at its time.
                    if (500..1_000).contains(&now_ms) || now_ms > stall.end + 20 {
                        for (n, played) in data[..frames].iter().enumerate() {
                            let local = (at + AHEAD_NS) as f64 / 1e9;
                            // From the stream's first frame, a whole number of seconds in.
                            let frame = local * f64::from(NULL_RATE) - f64::from(OFFSET) + n as f64;
                            if (played - tone(frame)).abs() > 0.02 {
                                heard_wrong += 1;
                            }
                        }
                    }
                }
            }
            let (_, error_ms, resyncs) = stats.read();
            let offset = stats.offset();
            eprintln!("a stall of {gap_ms} ms: {resyncs} resyncs, {error_ms:.3} ms off, {heard_wrong} frames wrong, {offset:?}");
            assert_eq!(heard_wrong, 0, "after {gap_ms} ms");
            assert_eq!(resyncs, 1, "after {gap_ms} ms");
            assert_eq!(offset, Some((50.0, 0)), "the delay after {gap_ms} ms");
        }
    }
}
