// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The system's virtual sound card on macOS: the Anyway Card, the Core Audio plug-in of
//! Anyway Stream (`Anyway.driver`), which every program on the Mac sees as a sound device.
//!
//! The engine owns the card through Anyway Stream's card bridge ([`MacCard`]: its
//! [`CardHost`] side to take, size and keep the card, its [`CardIo`] side to read and write
//! it), on a thread of its own that a pass every [`PASS`] keeps in step with the card's frame
//! count:
//!
//! - the engine's **outputs** (the mixer, through a declick [`Guard`]) are written to the
//!   card's *inputs*, what programs record from the card, [`AHEAD_FRAMES`] beyond the lead
//!   the card asks for;
//! - the card's *outputs*, what programs play to it, are read into a capture buffer, the
//!   engine's **inputs**, which the sends are fed from.
//!
//! The card runs at 48 kHz on this Mac's own clock (ratio 1): the mixer and the sends convert
//! between it and the streams' clocks, as they do for a sound device. Its clock logic stays in
//! the card's plug-in (the layout's `CardClock`), reached only through the bridge.
//!
//! One process owns the card: `anyway card` (Anyway Stream's command) and this engine cannot
//! both run it. The plug-in has 2 to 256 channels a side, so a side the patch gives fewer is
//! sized 2, the rest silent.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use anyway_card_bridge::line::{CardIo, Reattach, Reattached};
use anyway_card_bridge::{CardHost, MacCard, OwnError};
use anyway_stream::capture::{self, CaptureReader, CaptureWriter};
use anyway_stream::net::local_now_ns;
use anyway_stream_audio::mixer::Mixer;
use anyway_stream_audio::{AddError, FeedConfig, FeedId, PlayerStats};

use crate::card::{Count, NO_OUTPUTS};
use crate::declick::Guard;
use crate::mixer_front::MixerFront;
use crate::runner::SinkOpener;
use crate::sink::Sink;
use crate::source::{SendFeed, SoundSource, SourceOpener};

/// The card's rate: the plug-in's only one.
pub const RATE: u32 = 48_000;
/// How often the card's thread makes a pass.
pub const PASS: Duration = Duration::from_millis(2);
/// How far beyond the card's input lead the engine's outputs are written: room for a late
/// pass (10 ms; the card's ring holds 170 ms).
pub const AHEAD_FRAMES: u64 = 480;
/// The most frames read or written at once.
const MOST_FRAMES: usize = 2048;
/// The card's inputs kept in the capture buffer: 2 s.
const CAPTURE_FRAMES: usize = RATE as usize * 2;
/// How often the card is told its owner is still there (it may be taken after 2 s of
/// silence).
const BEAT_NS: i64 = 100_000_000;
/// How far back an unread stretch of the card's outputs is still read; one further back (a
/// stall) is skipped to the present.
const MOST_BEHIND: u64 = 4_096;
/// The fewest channels the plug-in gives a side.
pub const FEWEST: usize = 2;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `frames` of the card, in ns.
fn frames_ns(frames: f64) -> i64 {
    (frames * 1e9 / f64::from(RATE)).round() as i64
}

/// Copies `from` (`from_width` channels a frame) into `to` (`to_width`), channel by
/// channel, as many frames as both hold: channels `to` has beyond `from` are silent, those
/// `from` has beyond `to` are left out. Each sample is kept within -1..=1 (and a NaN made
/// silence), as the card asks of what is written to it.
pub fn spread(from: &[f32], from_width: usize, to: &mut [f32], to_width: usize) {
    if to_width == 0 {
        return;
    }
    let shared = from_width.min(to_width);
    for (i, frame) in to.chunks_exact_mut(to_width).enumerate() {
        for (c, sample) in frame.iter_mut().enumerate() {
            *sample = match (c < shared).then(|| from.get(i * from_width + c)).flatten() {
                Some(s) if s.is_nan() => 0.0,
                Some(s) => s.clamp(-1.0, 1.0),
                None => 0.0,
            };
        }
    }
}

/// What the engine renders on the card's thread.
struct Render {
    mixer: Box<Mixer>,
    guard: Guard,
    channels: usize,
    id: u64,
}

/// Where the card's outputs go, for the engine's inputs.
struct Capture {
    writer: CaptureWriter,
    channels: usize,
    id: u64,
}

#[derive(Default)]
struct Slots {
    render: Option<Render>,
    capture: Option<Capture>,
}

/// What the openers, the sink and the source share with the card's thread.
#[derive(Default)]
struct Shared {
    slots: Mutex<Slots>,
    /// The card's (inputs, outputs) the engine wants.
    want: Mutex<(usize, usize)>,
    /// Why the card stopped, once it did.
    trouble: Mutex<Option<String>>,
    stop: AtomicBool,
    next_id: AtomicU64,
}

type Own = Box<dyn FnMut((usize, usize), Arc<Shared>) -> Result<JoinHandle<()>, String> + Send>;

/// The card, owned on a thread of its own from the first open on, while any of the engine's
/// openers, sinks or sources holds it.
pub struct Card {
    shared: Arc<Shared>,
    outputs: Count,
    inputs: Count,
    own: Mutex<Own>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Card {
    /// The Anyway Card, with the patch's `outputs` and `inputs` counted at each open.
    pub fn mac(outputs: Count, inputs: Count) -> Arc<Card> {
        Card::with_host(outputs, inputs, MacCard::own)
    }

    /// A card taken with `own` (a test's fake), with the patch's counts.
    pub fn with_host<H: CardHost>(
        outputs: Count,
        inputs: Count,
        mut own: impl FnMut() -> Result<H, OwnError> + Send + 'static,
    ) -> Arc<Card> {
        let own: Own = Box::new(move |want, shared| {
            let mut host = own().map_err(|e| own_words(&e))?;
            if host.channels() != want {
                host.set_channels(want.0, want.1)
                    .map_err(|e| format!("the Anyway Card could not be sized: {e}"))?;
            }
            let io = host.io().map_err(|e| e.to_string())?;
            std::thread::Builder::new()
                .name("anyway-mac-card".into())
                .spawn(move || run(host, io, &shared))
                .map_err(|e| e.to_string())
        });
        Arc::new(Card {
            shared: Arc::new(Shared::default()),
            outputs,
            inputs,
            own: Mutex::new(own),
            thread: Mutex::new(None),
        })
    }

    /// The card's (inputs, outputs) for the patch's counts now: its inputs are the engine's
    /// outputs, its outputs the engine's inputs.
    fn wanted(&self) -> (usize, usize) {
        ((self.outputs)().max(FEWEST), (self.inputs)().max(FEWEST))
    }

    /// Takes the card if its thread is not running (again, after it stopped), sized as the
    /// patch says; else asks the running thread for that size.
    fn ensure(&self) -> Result<(), String> {
        let want = self.wanted();
        *lock(&self.shared.want) = want;
        let mut thread = lock(&self.thread);
        if thread.as_ref().is_some_and(|t| !t.is_finished()) {
            return Ok(());
        }
        if let Some(t) = thread.take() {
            let _ = t.join();
        }
        *lock(&self.shared.trouble) = None;
        self.shared.stop.store(false, Ordering::Relaxed);
        *thread = Some((lock(&self.own))(want, self.shared.clone())?);
        Ok(())
    }

    fn id(&self) -> u64 {
        self.shared.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn trouble(&self) -> Option<String> {
        lock(&self.shared.trouble).clone()
    }

    /// Opens the engine's outputs, `channels` wide, on the card.
    fn open_sink(self: &Arc<Card>, channels: usize) -> Result<MacSink, String> {
        if channels == 0 {
            return Err(NO_OUTPUTS.to_string());
        }
        self.ensure()?;
        let (front, mixer, guard) = MixerFront::new(channels, RATE, MOST_FRAMES);
        let id = self.id();
        lock(&self.shared.slots).render = Some(Render {
            mixer,
            guard,
            channels,
            id,
        });
        Ok(MacSink {
            front,
            card: self.clone(),
            id,
        })
    }

    /// Opens the engine's inputs, `channels` wide, on the card; with none, nothing is read.
    fn open_source(self: &Arc<Card>, channels: usize) -> Result<MacSource, String> {
        self.ensure()?;
        let id = self.id();
        let reader = (channels > 0).then(|| {
            let (writer, reader) = capture::buffer(channels, RATE, CAPTURE_FRAMES);
            lock(&self.shared.slots).capture = Some(Capture {
                writer,
                channels,
                id,
            });
            reader
        });
        Ok(MacSource {
            reader,
            channels,
            card: self.clone(),
            id,
        })
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = lock(&self.thread).take() {
            let _ = t.join();
        }
    }
}

/// The words for why the card could not be taken.
fn own_words(error: &OwnError) -> String {
    match error {
        OwnError::Missing => "the Anyway Card is not installed on this Mac (its driver, \
            Anyway.driver, comes with the Anyway Route package)"
            .to_string(),
        OwnError::Owned { pid: Some(pid), .. } => format!(
            "the Anyway Card is in use by another program (process {pid}; an \
             `anyway card`, say): only one program can run it"
        ),
        error => format!("the Anyway Card could not be taken: {error}"),
    }
}

/// The card's thread: a pass every [`PASS`] until told to stop, or until the card is lost
/// for good (taken by another program).
fn run<H: CardHost>(mut host: H, mut io: H::Io, shared: &Shared) {
    let pass_ns = PASS.as_nanos() as u64;
    anyway_stream::realtime::promote_current_thread(pass_ns, pass_ns / 4);
    let mut pass = Pass::default();
    let mut asked = io.channels();
    let mut beat_at: Option<i64> = None;
    while !shared.stop.load(Ordering::Relaxed) {
        let now = local_now_ns();
        let want = *lock(&shared.want);
        if want != asked {
            asked = want;
            if want != io.channels() {
                if let Err(e) = host.set_channels(want.0, want.1) {
                    eprintln!("the Anyway Card was not resized to {want:?}: {e}");
                }
            }
        }
        if beat_at.is_none_or(|at| now - at >= BEAT_NS) {
            io.publish_line(now, io.frame_at(now), 1.0);
            beat_at = Some(now);
        }
        let stale = {
            let mut slots = lock(&shared.slots);
            pass.run(&io, &mut slots, now).is_err()
        };
        if stale {
            match io.reattach() {
                Reattached::Busy(pid) => {
                    *lock(&shared.trouble) = Some(own_words(&OwnError::owned(pid)));
                    break;
                }
                // Attached again (its counts are io's from now on), or not reachable for now:
                // either way the pass starts afresh.
                _ => pass = Pass::default(),
            }
        }
        std::thread::sleep(PASS);
    }
    drop(io);
    drop(host);
}

/// Where the card's thread is in the card's frames, and its buffers.
#[derive(Default)]
struct Pass {
    /// The next card input frame to write.
    written: Option<u64>,
    /// The next card output frame to read.
    read: Option<u64>,
    block: Vec<f32>,
    card: Vec<f32>,
}

/// `v` at least `len` long; grows (allocates) only when a side grew.
fn room(v: &mut Vec<f32>, len: usize) -> &mut [f32] {
    if v.len() < len {
        v.resize(len, 0.0);
    }
    &mut v[..len]
}

impl Pass {
    /// One pass at local time `now`: writes the engine's outputs up to [`AHEAD_FRAMES`]
    /// beyond the card's lead, and reads the card's outputs up to its lag. `Err` when the
    /// card went stale (attach again).
    fn run(
        &mut self,
        io: &impl CardIo,
        slots: &mut Slots,
        now: i64,
    ) -> Result<(), anyway_card_bridge::line::Stale> {
        io.tick(now.max(0) as u64);
        let at = io.frame_at(now);
        if !at.is_finite() || at < 0.0 {
            return Ok(());
        }
        let present = at as u64;
        let (card_inputs, card_outputs) = io.channels();

        let first = present + u64::from(io.input_lead());
        let last = first + AHEAD_FRAMES;
        let mut from = match self.written {
            Some(w) if (first..=last).contains(&w) => w,
            _ => first,
        };
        while from < last && card_inputs > 0 {
            let frames = ((last - from) as usize).min(MOST_FRAMES);
            let out = room(&mut self.card, frames * card_inputs);
            match &mut slots.render {
                Some(r) => {
                    let block = room(&mut self.block, frames * r.channels);
                    let play_ns = now + frames_ns(from as f64 - at);
                    r.guard.render(&mut r.mixer, block, play_ns, play_ns - now);
                    spread(block, r.channels, out, card_inputs);
                }
                None => out.fill(0.0),
            }
            io.write_input(from, out)?;
            from += frames as u64;
        }
        self.written = Some(from);

        let lag = u64::from(io.output_lag());
        if card_outputs == 0 || present < lag {
            return Ok(());
        }
        let ready = present - lag;
        let mut from = match self.read {
            Some(r) if r <= ready && ready - r <= MOST_BEHIND => r,
            _ => ready,
        };
        while from < ready {
            let frames = ((ready - from) as usize).min(MOST_FRAMES);
            let read = room(&mut self.card, frames * card_outputs);
            io.read_output(from, read)?;
            if let Some(c) = &mut slots.capture {
                let picked = room(&mut self.block, frames * c.channels);
                spread(read, card_outputs, picked, c.channels);
                c.writer.write(picked, now - frames_ns(at - from as f64));
            }
            from += frames as u64;
        }
        self.read = Some(from);
        Ok(())
    }
}

/// The engine's outputs on the card.
pub struct MacSink {
    front: MixerFront,
    card: Arc<Card>,
    id: u64,
}

impl Sink for MacSink {
    fn channels(&self) -> usize {
        self.front.channels()
    }
    fn rate(&self) -> u32 {
        RATE
    }
    fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
        self.front.add(config)
    }
    fn remove(&mut self, id: FeedId) {
        self.front.remove(id);
    }
    fn collect(&mut self) {
        self.front.collect();
    }
    fn failed(&self) -> Option<String> {
        self.card.trouble()
    }
    fn feeds(&self) -> usize {
        self.front.feeds()
    }
}

impl Drop for MacSink {
    fn drop(&mut self) {
        let mut slots = lock(&self.card.shared.slots);
        if slots.render.as_ref().is_some_and(|r| r.id == self.id) {
            slots.render = None;
        }
    }
}

/// The engine's inputs on the card.
pub struct MacSource {
    reader: Option<CaptureReader>,
    channels: usize,
    card: Arc<Card>,
    id: u64,
}

impl SoundSource for MacSource {
    fn channels(&self) -> usize {
        self.channels
    }
    fn failed(&self) -> Option<String> {
        self.card.trouble()
    }
    fn packet_source(&mut self, pick: &[u16]) -> Result<Box<dyn SendFeed>, String> {
        let Some(reader) = &self.reader else {
            return Err("the card has no inputs".into());
        };
        crate::source::captured(reader.clone(), self.channels, RATE, pick)
    }
}

impl Drop for MacSource {
    fn drop(&mut self) {
        let mut slots = lock(&self.card.shared.slots);
        if slots.capture.as_ref().is_some_and(|c| c.id == self.id) {
            slots.capture = None;
        }
    }
}

/// Opens the engine's outputs on `card`, as many as the patch has at each open; with none
/// there is no sink ([`NO_OUTPUTS`]), as with the null card.
pub fn sink_opener(card: Arc<Card>) -> SinkOpener {
    Box::new(move || {
        let n = (card.outputs)();
        card.open_sink(n).map(|s| Box::new(s) as Box<dyn Sink>)
    })
}

/// Opens the engine's inputs on `card`, as many as the patch has at each open.
pub fn source_opener(card: Arc<Card>) -> SourceOpener {
    Box::new(move || {
        let n = (card.inputs)();
        card.open_source(n)
            .map(|s| Box::new(s) as Box<dyn SoundSource>)
    })
}

/// The openers of the Anyway Card, the engine's outputs and inputs as the patch counts them.
pub fn openers(outputs: Count, inputs: Count) -> (SinkOpener, SourceOpener) {
    let card = Card::mac(outputs, inputs);
    (sink_opener(card.clone()), source_opener(card))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_card_bridge::fake::{FakeCardHandle, FakeHost};

    fn count(n: usize) -> Count {
        Arc::new(move || n)
    }

    /// A card on a fake, taken once, and the handle on the fake.
    fn fake(outputs: usize, inputs: usize) -> (Arc<Card>, FakeCardHandle) {
        let (host, handle) = FakeHost::new();
        let mut host = Some(host);
        let card = Card::with_host(count(outputs), count(inputs), move || {
            host.take().ok_or(OwnError::Missing)
        });
        (card, handle)
    }

    fn wait_for(what: impl Fn() -> bool) {
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while !what() {
            assert!(std::time::Instant::now() < until, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn spread_copies_the_shared_channels_and_silences_the_rest() {
        let mut to = [9.0; 4];
        spread(&[0.1, 0.2], 1, &mut to, 2);
        assert_eq!(to, [0.1, 0.0, 0.2, 0.0]);
        let mut to = [9.0; 4];
        spread(&[0.1, 0.2, 0.3, 0.4, 0.5, 0.6], 3, &mut to, 2);
        assert_eq!(to, [0.1, 0.2, 0.4, 0.5]);
    }

    #[test]
    fn spread_keeps_samples_in_full_scale_and_makes_nan_silence() {
        let mut to = [9.0; 3];
        spread(&[1.5, -2.0, f32::NAN], 3, &mut to, 3);
        assert_eq!(to, [1.0, -1.0, 0.0]);
    }

    #[test]
    fn spread_is_unity_gain() {
        // -20 dBFS stays -20 dBFS: no scaling on the way to or from the card.
        let level = 10f32.powf(-20.0 / 20.0);
        let mut to = [0.0; 2];
        spread(&[level, -level], 2, &mut to, 2);
        assert_eq!(to, [level, -level]);
    }

    #[test]
    fn no_outputs_is_no_sink() {
        let (card, _handle) = fake(0, 2);
        assert_eq!(card.open_sink(0).err(), Some(NO_OUTPUTS.to_string()));
    }

    #[test]
    fn a_missing_card_says_it_is_not_installed() {
        let card = Card::with_host(count(2), count(2), || {
            Err::<FakeHost, _>(OwnError::Missing)
        });
        let error = card.open_sink(2).err().unwrap();
        assert!(error.contains("not installed"), "{error}");
    }

    #[test]
    fn the_card_is_sized_to_the_patch_and_at_least_two_a_side() {
        let (card, handle) = fake(4, 1);
        let _sink = card.open_sink(4).unwrap();
        assert_eq!(handle.channels(), (4, 2));
    }

    #[test]
    fn outputs_are_written_without_a_gap_ahead_of_the_lead() {
        let (card, handle) = fake(2, 2);
        let _sink = card.open_sink(2).unwrap();
        // (Taking the writes clears the fake's record of them.)
        std::thread::sleep(Duration::from_millis(100));
        let writes = handle.written_inputs();
        assert!(writes.len() >= 10, "{} writes", writes.len());
        for pair in writes.windows(2) {
            let (frame, samples) = &pair[0];
            assert_eq!(pair[1].0, frame + (samples.len() / 2) as u64);
        }
        // Nothing playing: silence.
        assert!(writes.iter().all(|(_, s)| s.iter().all(|x| *x == 0.0)));
    }

    #[test]
    fn the_card_outputs_are_captured_for_the_inputs() {
        let (card, handle) = fake(2, 2);
        handle.play_outputs(|_, c| if c == 0 { 0.1 } else { -0.1 });
        let source = card.open_source(2).unwrap();
        let reader = source.reader.clone().unwrap();
        wait_for(|| reader.head() > 480);
    }

    #[test]
    fn a_card_taken_by_another_program_is_said() {
        let (card, handle) = fake(2, 2);
        let sink = card.open_sink(2).unwrap();
        handle.reattach_answers(vec![Reattached::Busy(Some(42))]);
        handle.make_stale();
        wait_for(|| sink.failed().is_some());
        assert!(sink.failed().unwrap().contains("process 42"));
    }

    #[test]
    fn letting_go_of_the_card_releases_it() {
        let (card, handle) = fake(2, 2);
        let (mut sinks, mut sources) = (sink_opener(card.clone()), source_opener(card));
        let (sink, source) = (sinks().unwrap(), sources().unwrap());
        drop((sink, source, sinks, sources));
        assert_eq!(handle.release_order(), ["io", "host"]);
    }
}
