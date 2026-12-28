// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! For tests: streams and a sound device in a time of their own, so that minutes take no time and
//! every sample is known. A stream's channel is a level that never changes, another for each: from what
//! a device plays one can tell which stream it is, and nothing but silence is silent.

use std::sync::atomic::AtomicU32;
use std::sync::Arc;

use anyway_stream::clock::{ClockModel, ClockSource, MediaClock};
use anyway_stream::net::local_now_ns;
use anyway_stream::ring::{ring, RingReader, RingWriter};

use crate::sink::TestSink;

pub(crate) const RATE: u32 = 48_000;
const PTP_NS: i64 = 1_797_000_000_000_000_000;
const MEDIA: MediaClock = MediaClock {
    sample_rate: RATE,
    offset: 0,
};

struct Fixed(ClockModel);

impl ClockSource for Fixed {
    fn clock(&self) -> Option<ClockModel> {
        Some(self.0)
    }
    fn try_clock(&self) -> Option<Option<ClockModel>> {
        Some(Some(self.0))
    }
}

/// A sender, and the buffer its packets of 1 ms are received into.
pub(crate) struct Stream {
    writer: RingWriter,
    pub reader: RingReader,
    /// The level of each channel.
    levels: Vec<f32>,
    /// Every channel is the number of its frame instead ([`ramp`]).
    pub ramp: bool,
    next: i64,
    pub sends: bool,
    /// How long its packets are on the way.
    pub late_ms: i64,
    /// Of 100 packets, how many are lost.
    pub loses: u64,
}

/// After as many frames a [`ramp`] begins anew.
pub(crate) const RAMP: i64 = 96_000;

/// A frame as a level that says which it is.
pub(crate) fn ramp(frame: i64) -> f32 {
    0.2 + 0.6 * frame.rem_euclid(RAMP) as f32 / RAMP as f32
}

/// Which frame a level is, of the last [`RAMP`] before `now`.
pub(crate) fn frame_of(level: f32, now: i64) -> f64 {
    let at = f64::from(level - 0.2) / 0.6 * RAMP as f64;
    let behind = (now as f64 - at).rem_euclid(RAMP as f64);
    now as f64 - behind
}

pub(crate) struct Sim {
    pub sink: TestSink,
    pub streams: Vec<Stream>,
    clock: Arc<Fixed>,
    outputs: usize,
    block: usize,
    began_ns: i64,
    frames: u64,
    /// What each output has played.
    pub out: Vec<Vec<f32>>,
    random: u64,
}

impl Sim {
    pub fn new(sink: TestSink, outputs: usize, block: usize, seed: u64) -> Sim {
        let began_ns = local_now_ns();
        sink.start_clock_at(began_ns);
        Sim {
            sink,
            streams: Vec::new(),
            clock: Arc::new(Fixed(ClockModel::fixed(began_ns, PTP_NS))),
            outputs,
            block,
            began_ns,
            frames: 0,
            out: vec![Vec::new(); outputs],
            random: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1,
        }
    }

    /// Up to `most`, and not that.
    pub fn random(&mut self, most: u64) -> u64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random % most
    }

    /// The frames of the device's blocks.
    pub fn block_frames(&self) -> usize {
        self.block
    }

    pub fn now_ns(&self) -> i64 {
        self.began_ns + (self.frames * 1_000_000_000 / u64::from(RATE)) as i64
    }

    fn frame(&self) -> i64 {
        MEDIA.frame(PTP_NS + self.now_ns() - self.began_ns)
    }

    /// The frame of the streams' clock at which the device began.
    pub fn first_frame(&self) -> i64 {
        MEDIA.frame(PTP_NS)
    }

    /// A stream that sends from now on, a channel for each level. Its number.
    pub fn stream(&mut self, levels: &[f32]) -> usize {
        let (writer, reader) = ring(levels.len(), RATE as usize * 2);
        self.streams.push(Stream {
            writer,
            reader,
            levels: levels.to_vec(),
            ramp: false,
            next: self.frame(),
            sends: true,
            late_ms: 0,
            loses: 0,
        });
        self.streams.len() - 1
    }

    pub fn clock(&self) -> Arc<dyn ClockSource> {
        self.clock.clone()
    }

    pub fn media(&self) -> MediaClock {
        MEDIA
    }

    pub fn running_late(&self) -> Arc<AtomicU32> {
        Arc::default()
    }

    /// The device plays one block, of what has come by then.
    pub fn block(&mut self) {
        let now = self.frame();
        for n in 0..self.streams.len() {
            loop {
                let s = &self.streams[n];
                let (next, loses, sends) = (s.next, s.loses, s.sends);
                if next + 48 > now - s.late_ms * 48 {
                    break;
                }
                let lost = loses > 0 && self.random(100) < loses;
                let s = &mut self.streams[n];
                if sends && !lost {
                    let samples = s.levels.iter().copied().cycle();
                    let mut samples: Vec<f32> = samples.take(48 * s.levels.len()).collect();
                    if s.ramp {
                        for (n, frame) in samples.chunks_mut(s.levels.len()).enumerate() {
                            frame.fill(ramp(next + n as i64));
                        }
                    }
                    s.writer.put(MEDIA.timestamp(next), &samples);
                }
                s.next += 48;
            }
        }
        let block = self.sink.render(self.block);
        for (n, out) in self.out.iter_mut().enumerate() {
            out.extend(block.iter().skip(n).step_by(self.outputs));
        }
        self.frames += self.block as u64;
    }

    /// What `output` has played last.
    pub fn plays(&self, output: usize) -> f32 {
        *self.out[output].last().unwrap()
    }

    pub fn frames(&self) -> usize {
        self.out[0].len()
    }

    /// How many ms of what `output` played since frame `from` were below `level`.
    pub fn below_ms(&self, output: usize, from: usize, level: f32) -> f64 {
        let low = self.out[output][from..].iter().filter(|s| **s < level);
        low.count() as f64 * 1_000.0 / f64::from(RATE)
    }
}
