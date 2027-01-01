// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Levels measured from the audio as it passes: the peak and the RMS of each channel of the
//! card's inputs and outputs, of what is sent, and of what is received for each output
//! (docs/design/live-levels.md).
//!
//! On an audio thread ([`Tap::measure`]) nothing is allocated, no lock is taken and no system
//! call is made: a count and one relaxed load while nobody watches; while somebody does, one pass over the
//! block and two atomic operations a channel. The inputs and the received streams are not
//! measured there at all: their buffers have readers that never wait for the writer and are
//! never waited for, and [`LevelReader`] reads them from the control side.

use std::collections::BTreeMap;
use std::sync::atomic::{fence, AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use anyway_route_core::levels::{Level, LevelPlan, LevelSource, MeterFrame};
use anyway_stream::capture::CaptureReader;
use anyway_stream::clock::{ClockModel, MediaClock};
use anyway_stream::delivery::FrameState;
use anyway_stream::levels::LevelWatch;
use anyway_stream::playout::FrameSource;
use anyway_stream::ring::RingReader;
use anyway_stream::send_session::PacketSource;

use crate::source::SendFeed;
use anyway_route_core::patch::BLOCK_OUTPUTS;

/// The sum of squares is kept in steps of 2^-36 of full scale squared: a 64-bit count of them
/// wraps after more than an hour at full scale, and is only ever read as a difference.
const STEP: f64 = (1u64 << 36) as f64;

/// A smaller sample is taken as zero: -200 dBFS, far below a step of 24-bit audio. The square of
/// one much smaller is a denormal number, which costs a processor several times an ordinary one
/// (measured: 3.5 times for a block of them on an AMD Ryzen AI 5 340), and a fade's or a filter's
/// tail is full of them.
const FLOOR: f32 = 1e-10;

/// One channel, written by one audio thread and read by the control side.
#[derive(Default)]
struct Channel {
    /// The largest sample since last read, as the bits of a non-negative f32: their order is
    /// the numbers' own.
    peak: AtomicU32,
    /// The squares summed since the start, in [`STEP`]s, wrapping.
    squares: AtomicU64,
    /// A sample since last read was no number, or past what can be summed.
    unsound: AtomicBool,
}

/// The levels of some channels that one thread measures.
pub struct Levels {
    watched: AtomicBool,
    channels: Box<[Channel]>,
    /// Frames measured since the start, wrapping.
    frames: AtomicU64,
    /// Odd while a block's sums are being written: the reader then looks again, so that it
    /// never divides one block's squares by another's frames. The writer never waits.
    writing: AtomicU32,
    /// Blocks the thread has come to, measured or not, wrapping: that it goes round.
    blocks: AtomicU64,
}

impl Levels {
    /// How many blocks its audio thread has come to since the start, whether anybody watches the
    /// levels or not. One that does not rise is a thread that does not go round.
    pub fn blocks(&self) -> u64 {
        self.blocks.load(Ordering::Relaxed)
    }

    /// Levels of `channels` channels, and the audio thread's side of them. Not measured until
    /// watched.
    pub fn new(channels: usize) -> (Arc<Levels>, Tap) {
        let levels = Arc::new(Levels {
            watched: AtomicBool::new(false),
            channels: (0..channels).map(|_| Channel::default()).collect(),
            frames: AtomicU64::new(0),
            writing: AtomicU32::new(0),
            blocks: AtomicU64::new(0),
        });
        let tap = Tap {
            levels: levels.clone(),
            sums: Sums::new(channels),
            rest: vec![0.0; channels],
            blocks: 0,
        };
        (levels, tap)
    }

    /// Turns the measuring on or off.
    fn watch(&self, on: bool) {
        self.watched.store(on, Ordering::Relaxed);
    }

    /// The frames and each channel's squares so far, of whole blocks; None if every look met a
    /// block being written (its thread was held up in the middle of one). Never on an audio
    /// thread: it looks again, and gives up the processor to do it.
    fn totals(&self) -> Option<(u64, Vec<u64>)> {
        for look in 0..1_000 {
            let before = self.writing.load(Ordering::Acquire);
            let frames = self.frames.load(Ordering::Relaxed);
            let squares = self
                .channels
                .iter()
                .map(|c| c.squares.load(Ordering::Relaxed))
                .collect();
            fence(Ordering::Acquire);
            if before.is_multiple_of(2) && before == self.writing.load(Ordering::Relaxed) {
                return Some((frames, squares));
            }
            if look < 100 {
                std::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
        None
    }
}

/// The audio thread's side of [`Levels`].
pub struct Tap {
    levels: Arc<Levels>,
    sums: Sums,
    /// By channel: what the last block's squares left over a whole step.
    rest: Vec<f64>,
    blocks: u64,
}

impl Tap {
    /// Measures a block (interleaved, the tap's channels) while somebody watches.
    #[inline]
    pub fn measure(&mut self, block: &[f32]) {
        self.blocks = self.blocks.wrapping_add(1);
        self.levels.blocks.store(self.blocks, Ordering::Relaxed);
        if self.levels.watched.load(Ordering::Relaxed) {
            self.measure_block(block);
        }
    }

    fn measure_block(&mut self, block: &[f32]) {
        self.sums.clear();
        self.sums.add(block);
        let writing = self.levels.writing.load(Ordering::Relaxed);
        self.levels
            .writing
            .store(writing.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        let each = self.levels.channels.iter().zip(&self.sums.peaks);
        for (((channel, peak), sum), rest) in each.zip(&self.sums.squares).zip(&mut self.rest) {
            channel.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
            let steps = f64::from(*sum) * STEP + *rest;
            if steps.is_finite() {
                let whole = steps as u64;
                *rest = steps - whole as f64;
                channel.squares.fetch_add(whole, Ordering::Relaxed);
            } else {
                // A broken stream's samples: the channel has no level until the next read.
                channel.unsound.store(true, Ordering::Relaxed);
            }
        }
        self.levels
            .frames
            .fetch_add(self.sums.frames, Ordering::Relaxed);
        self.levels
            .writing
            .store(writing.wrapping_add(2), Ordering::Release);
    }
}

/// The peaks and squares of interleaved audio, by channel.
struct Sums {
    peaks: Vec<f32>,
    squares: Vec<f32>,
    frames: u64,
}

impl Sums {
    fn new(channels: usize) -> Sums {
        Sums {
            peaks: vec![0.0; channels],
            squares: vec![0.0; channels],
            frames: 0,
        }
    }

    fn clear(&mut self) {
        self.peaks.fill(0.0);
        self.squares.fill(0.0);
        self.frames = 0;
    }

    fn add(&mut self, block: &[f32]) {
        let channels = self.peaks.len();
        if channels == 0 {
            return;
        }
        for frame in block.chunks_exact(channels) {
            let sums = self.peaks.iter_mut().zip(self.squares.iter_mut());
            for (sample, (peak, square)) in frame.iter().zip(sums) {
                let size = sample.abs();
                // Not a number is not below it, and is kept, to be found in the sum.
                let size = if size < FLOOR { 0.0 } else { size };
                if size > *peak {
                    *peak = size;
                }
                *square += size * size;
            }
        }
        self.frames += (block.len() / channels) as u64;
    }
}

/// The level of `frames` frames whose largest sample is `peak` and whose squares sum to
/// `squares`; None when a sample was not a finite number: what the level was is not known.
fn level(peak: f32, squares: f64, frames: u64) -> Option<Level> {
    if !squares.is_finite() {
        return None;
    }
    let rms_db = (10.0 * (squares / frames as f64).log10()) as f32;
    // A peak is taken apart from the squares, so that of a block which ends between the two may be
    // told a period early: never below the RMS that goes with it.
    Some(Level::new((20.0 * peak.log10()).max(rms_db), rms_db))
}

/// A send's audio, measured as it goes into its packets.
pub struct MeteredFeed {
    feed: Box<dyn SendFeed>,
    tap: Tap,
}

impl MeteredFeed {
    /// `feed` of `channels` channels, and its levels.
    pub fn new(feed: Box<dyn SendFeed>, channels: usize) -> (MeteredFeed, Arc<Levels>) {
        let (levels, tap) = Levels::new(channels);
        (MeteredFeed { feed, tap }, levels)
    }
}

impl PacketSource for MeteredFeed {
    fn fill(
        &mut self,
        frame: i64,
        model: &ClockModel,
        media: &MediaClock,
        samples: &mut [f32],
    ) -> i64 {
        let first = self.feed.fill(frame, model, media, samples);
        self.tap.measure(samples);
        first
    }

    fn format(&self) -> Option<(u32, u16)> {
        self.feed.format()
    }

    fn left_out(&self) -> bool {
        self.feed.left_out()
    }
}

impl SendFeed for MeteredFeed {
    fn source_gaps(&self) -> u64 {
        self.feed.source_gaps()
    }
}

/// The card's captured inputs, for reading beside the sends.
#[derive(Clone)]
pub struct InputPoint {
    pub reader: CaptureReader,
    pub channels: usize,
    pub rate: u32,
}

/// A received stream's ring.
#[derive(Clone)]
pub struct ReceivePoint {
    pub reader: RingReader,
    pub channels: usize,
    pub rate: u32,
}

/// Where the levels are to be read, as the engine's thread last said. A number names one
/// opening of a source or one session: another number is other audio.
#[derive(Clone, Default)]
pub struct Points {
    pub inputs: Option<(u64, InputPoint)>,
    pub outputs: Option<SinkLevels>,
    /// Those of the other sound outputs, by block.
    pub others: Vec<(usize, SinkLevels)>,
    pub sends: Vec<(u32, Arc<Levels>)>,
    pub receives: Vec<(u32, u64, ReceivePoint)>,
}

/// What the engine's thread and the reader share. No audio thread sees it.
#[derive(Default)]
pub struct LevelHub {
    watched: AtomicBool,
    points: Mutex<Points>,
}

impl LevelHub {
    /// Whether somebody watches: the engine's thread says the points only then.
    pub fn watched(&self) -> bool {
        self.watched.load(Ordering::Relaxed)
    }

    /// The audio threads that should go round now, each with the blocks it has come to: the
    /// sound card's (None) while something is received, where it is a card that counts, and each
    /// send's by its number. As the engine's pass last said, which is each second.
    pub fn threads(&self) -> Vec<(Option<u32>, u64)> {
        let points = self.points.lock().unwrap_or_else(PoisonError::into_inner);
        let playing = !points.receives.is_empty();
        let card = points.outputs.iter().filter(|_| playing);
        let card = card.filter_map(|l| Some((None, l.blocks()?)));
        let sends = points.sends.iter().map(|(id, l)| (Some(*id), l.blocks()));
        card.chain(sends).collect()
    }

    /// The engine's thread says where the levels are now.
    pub fn set_points(&self, points: Points) {
        let old = std::mem::replace(
            &mut *self.points.lock().unwrap_or_else(PoisonError::into_inner),
            points,
        );
        drop(old);
    }
}

/// How far behind the newest frame a received stream is read: packets a little out of order
/// are in by then.
const BEHIND_MS: u32 = 10;
/// The most read of a buffer at once; after a longer wait the older audio is passed over.
const MOST_MS: u32 = 300;
/// Frames read of a buffer at a time.
const CHUNK: usize = 480;

/// Reads a buffer's new frames by its own reader, from where it last ended.
struct Follow<R> {
    number: u64,
    reader: R,
    channels: usize,
    rate: u32,
    /// The next frame to read; None before the first look.
    next: Option<u32>,
    sums: Sums,
    levels: Option<Vec<Option<Level>>>,
}

/// A buffer that is followed.
trait Buffer {
    /// One past the newest frame that is there for good.
    fn end(&mut self, rate: u32) -> Option<u32>;
    /// Reads whole frames from `from` into `out`; `present` says which were audio.
    fn take(&mut self, from: u32, out: &mut [f32], present: &mut [FrameState]);
}

impl Buffer for CaptureReader {
    fn end(&mut self, _: u32) -> Option<u32> {
        // A card's audio comes in order and without gaps.
        self.newest()
    }
    fn take(&mut self, from: u32, out: &mut [f32], present: &mut [FrameState]) {
        self.read_frames(from, out);
        present.fill(FrameState::Audio);
    }
}

impl Buffer for RingReader {
    fn end(&mut self, rate: u32) -> Option<u32> {
        Some(self.head()?.wrapping_sub(rate * BEHIND_MS / 1000))
    }
    fn take(&mut self, from: u32, out: &mut [f32], present: &mut [FrameState]) {
        self.read_marked(from, out, present);
    }
}

impl<R: Buffer> Follow<R> {
    fn new(number: u64, reader: R, channels: usize, rate: u32) -> Follow<R> {
        Follow {
            number,
            reader,
            channels,
            rate,
            next: None,
            sums: Sums::new(channels),
            levels: None,
        }
    }

    /// Measures what has come since the last call.
    fn read(&mut self, scratch: &mut Vec<f32>, marks: &mut Vec<FrameState>) {
        self.levels = None;
        let Some(end) = self.reader.end(self.rate) else {
            return;
        };
        let most = self.rate * MOST_MS / 1000;
        let mut from = match self.next.replace(end) {
            // The first look: what is there already may be from before anybody watched.
            None => return,
            Some(next) => next,
        };
        let new = end.wrapping_sub(from);
        // Back, or far on: the stream started again.
        if new > most {
            if new as i32 <= 0 {
                return;
            }
            from = end.wrapping_sub(most);
        }
        self.sums.clear();
        let mut left = end.wrapping_sub(from) as usize;
        let mut squares = vec![0.0f64; self.channels];
        while left > 0 {
            let n = left.min(CHUNK);
            scratch.resize(n * self.channels, 0.0);
            marks.resize(n, FrameState::Lost);
            self.reader.take(from, scratch, marks);
            if marks.iter().all(|m| *m == FrameState::Audio) {
                self.sums.add(scratch);
            } else {
                let frames = scratch.chunks_exact(self.channels).zip(marks.iter());
                for (frame, _) in frames.filter(|(_, m)| **m == FrameState::Audio) {
                    self.sums.add(frame);
                }
            }
            for (all, chunk) in squares.iter_mut().zip(&mut self.sums.squares) {
                *all += f64::from(std::mem::take(chunk));
            }
            from = from.wrapping_add(n as u32);
            left -= n;
        }
        if self.sums.frames > 0 {
            let of = self.sums.peaks.iter().zip(&squares);
            self.levels = Some(of.map(|(p, s)| level(*p, *s, self.sums.frames)).collect());
        }
    }
}

/// Who measures what a sound output is given.
#[derive(Clone)]
pub enum SinkLevels {
    /// This engine, which renders it.
    Own(Arc<Levels>),
    /// Anyway Stream, whose `Output` renders a sound device opened directly in a callback of its
    /// own. It does not count its blocks.
    Device(Arc<anyway_stream::levels::Levels>),
}

impl From<Arc<Levels>> for SinkLevels {
    fn from(levels: Arc<Levels>) -> SinkLevels {
        SinkLevels::Own(levels)
    }
}

impl SinkLevels {
    fn same(&self, other: &SinkLevels) -> bool {
        match (self, other) {
            (SinkLevels::Own(a), SinkLevels::Own(b)) => Arc::ptr_eq(a, b),
            (SinkLevels::Device(a), SinkLevels::Device(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// As [`Levels::blocks`], where they are counted.
    fn blocks(&self) -> Option<u64> {
        match self {
            SinkLevels::Own(l) => Some(l.blocks()),
            SinkLevels::Device(_) => None,
        }
    }
}

/// The reading side of a [`SinkLevels`].
struct SinkTaken {
    of: SinkLevels,
    reads: Reads,
}

enum Reads {
    Own(Taken),
    /// None while another reader still holds them: one at a time.
    Device(Option<LevelWatch>),
}

impl SinkTaken {
    fn new(of: SinkLevels) -> SinkTaken {
        let reads = match &of {
            SinkLevels::Own(l) => Reads::Own(Taken::new(l.clone())),
            SinkLevels::Device(l) => Reads::Device(l.watch()),
        };
        SinkTaken { of, reads }
    }

    /// As [`Taken::read`].
    fn read(&mut self) -> Option<Vec<Option<Level>>> {
        let watch = match &mut self.reads {
            Reads::Own(taken) => return taken.read(),
            Reads::Device(watch) => watch,
        };
        if let (None, SinkLevels::Device(l)) = (&watch, &self.of) {
            *watch = l.watch();
        }
        let levels = watch.as_mut()?.read()?.into_iter();
        let level = |l: anyway_stream::levels::Level| {
            let rms_db = l.rms_db();
            Level::new(l.peak_db().max(rms_db), rms_db)
        };
        Some(levels.map(|l| l.map(level)).collect())
    }
}

/// The reading side of a [`Levels`].
struct Taken {
    levels: Arc<Levels>,
    /// The frames and squares at the last read; None until whole blocks have been read once, for
    /// the reads after to be counted from.
    last: Option<(u64, Vec<u64>)>,
}

impl Taken {
    /// Starts watching: what was measured before counts for nothing.
    fn new(levels: Arc<Levels>) -> Taken {
        let mut taken = Taken { levels, last: None };
        taken.read();
        taken
    }

    /// The levels since the last read; None if nothing was measured since.
    fn read(&mut self) -> Option<Vec<Option<Level>>> {
        // Said at each read: another that watched the same levels turned them off as it went.
        self.levels.watch(true);
        let now = self.levels.totals()?;
        let last = self.last.replace(now.clone());
        let taken = self.levels.channels.iter().map(|c| {
            let peak = f32::from_bits(c.peak.swap(0, Ordering::Relaxed));
            (peak, c.unsound.swap(false, Ordering::Relaxed))
        });
        let taken: Vec<(f32, bool)> = taken.collect();
        let ((frames, squares), (before, squares_before)) = (now, last?);
        let new = frames.wrapping_sub(before);
        if new == 0 {
            return None;
        }
        let sums = squares.iter().zip(&squares_before);
        let levels = taken.iter().zip(sums).map(|((peak, unsound), (now, was))| {
            let steps = now.wrapping_sub(*was) as f64 / STEP;
            level(*peak, if *unsound { f64::NAN } else { steps }, new)
        });
        Some(levels.collect())
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        self.levels.watch(false);
    }
}

/// Reads every level of an engine for its AES70 face.
pub struct LevelReader {
    hub: Arc<LevelHub>,
    inputs: Option<Follow<CaptureReader>>,
    outputs: Option<SinkTaken>,
    others: BTreeMap<usize, SinkTaken>,
    sends: BTreeMap<u32, Taken>,
    receives: BTreeMap<u32, Follow<RingReader>>,
    scratch: Vec<f32>,
    marks: Vec<FrameState>,
}

impl LevelReader {
    pub fn new(hub: Arc<LevelHub>) -> LevelReader {
        LevelReader {
            hub,
            inputs: None,
            outputs: None,
            others: BTreeMap::new(),
            sends: BTreeMap::new(),
            receives: BTreeMap::new(),
            scratch: Vec::new(),
            marks: Vec::new(),
        }
    }

    /// Follows what the engine's thread last said is there, and lets go of the rest.
    fn follow_points(&mut self) {
        // A copy (a few shared pointers a send and a stream): the engine's thread, which says the
        // points at each pass, is never kept waiting for what is read from them.
        let points = {
            let held = self.hub.points.lock();
            held.unwrap_or_else(PoisonError::into_inner).clone()
        };
        match &points.inputs {
            None => self.inputs = None,
            Some((number, p)) if self.inputs.as_ref().map(|f| f.number) != Some(*number) => {
                self.inputs = Some(Follow::new(*number, p.reader.clone(), p.channels, p.rate));
            }
            Some(_) => {}
        }
        let same = |taken: Option<&Taken>, l: &Arc<Levels>| {
            taken.is_some_and(|t| Arc::ptr_eq(&t.levels, l))
        };
        let same_sink =
            |taken: Option<&SinkTaken>, l: &SinkLevels| taken.is_some_and(|t| t.of.same(l));
        match &points.outputs {
            None => self.outputs = None,
            Some(l) if !same_sink(self.outputs.as_ref(), l) => {
                self.outputs = Some(SinkTaken::new(l.clone()));
            }
            Some(_) => {}
        }
        self.others
            .retain(|block, _| points.others.iter().any(|(b, _)| b == block));
        for (block, l) in &points.others {
            if !same_sink(self.others.get(block), l) {
                self.others.insert(*block, SinkTaken::new(l.clone()));
            }
        }
        self.sends
            .retain(|id, _| points.sends.iter().any(|(s, _)| s == id));
        for (id, l) in &points.sends {
            if !same(self.sends.get(id), l) {
                self.sends.insert(*id, Taken::new(l.clone()));
            }
        }
        self.receives
            .retain(|id, _| points.receives.iter().any(|(s, _, _)| s == id));
        for (id, number, p) in &points.receives {
            if self.receives.get(id).map(|f| f.number) != Some(*number) {
                let follow = Follow::new(*number, p.reader.clone(), p.channels, p.rate);
                self.receives.insert(*id, follow);
            }
        }
    }
}

impl LevelSource for LevelReader {
    fn watch(&mut self, on: bool) {
        self.hub.watched.store(on, Ordering::Relaxed);
        if !on {
            self.inputs = None;
            self.outputs = None;
            self.others.clear();
            self.sends.clear();
            self.receives.clear();
            self.hub.set_points(Points::default());
            // Up to 120 KB for 64 channels: not kept for nobody.
            self.scratch = Vec::new();
            self.marks = Vec::new();
        }
    }

    fn read(&mut self, plan: &LevelPlan) -> MeterFrame {
        // Said at each read: the reader of a server that ended may have turned it off since.
        self.hub.watched.store(true, Ordering::Relaxed);
        self.follow_points();
        let fit = |levels: Option<Vec<Option<Level>>>, n: usize| -> Vec<Option<Level>> {
            let mut all = levels.unwrap_or_default();
            all.resize(n, None);
            all
        };
        if let Some(f) = &mut self.inputs {
            f.read(&mut self.scratch, &mut self.marks);
        }
        let wanted = |id: &u32| plan.receives.iter().flatten().any(|(s, _)| s == id);
        for (_, f) in self.receives.iter_mut().filter(|(id, _)| wanted(id)) {
            f.read(&mut self.scratch, &mut self.marks);
        }
        let inputs = self.inputs.as_mut().and_then(|f| f.levels.take());
        let mut frame = MeterFrame::default();
        frame.inputs = fit(inputs, plan.inputs);
        frame.outputs = fit(
            self.outputs.as_mut().and_then(SinkTaken::read),
            plan.outputs,
        );
        for (first, n) in &plan.more {
            let block = usize::from(first / BLOCK_OUTPUTS);
            let levels = self.others.get_mut(&block).and_then(SinkTaken::read);
            frame.outputs.extend(fit(levels, *n));
        }
        frame.receives = plan
            .receives
            .iter()
            .map(|r| {
                let (id, channel) = (*r)?;
                let levels = self.receives.get(&id)?.levels.as_ref()?;
                levels.get(usize::from(channel)).copied().flatten()
            })
            .collect();
        frame.sends = plan
            .sends
            .iter()
            .map(|(id, n)| fit(self.sends.get_mut(id).and_then(Taken::read), *n))
            .collect();
        frame
    }
}

impl Drop for LevelReader {
    fn drop(&mut self) {
        self.watch(false);
    }
}

#[cfg(test)]
mod tests;
