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

use crate::runner::SinkOpener;
use crate::sink::{Sink, TestSink};
use crate::source::{SendFeed, SoundSource, SourceOpener};

/// The rate of the null card.
pub const NULL_RATE: u32 = 48_000;
/// How often the null card's outputs are played: each pass plays the frames due since the last.
const NULL_TICK: Duration = Duration::from_millis(2);

/// The count in force of a virtual card's outputs or inputs, read each time the card is opened.
pub type Count = Arc<dyn Fn() -> usize + Send + Sync>;

/// The null card's outputs: a mixer a thread plays at [`NULL_RATE`], keeping to the local
/// clock, into nothing. The thread stops when the sink is dropped.
pub struct NullSink {
    mixer: TestSink,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl NullSink {
    pub fn new(channels: usize) -> NullSink {
        // One start time for the mixer's clock and the thread's frames due: the thread plays at
        // the mixer's own time.
        let began = local_now_ns();
        let mixer = TestSink::starting_at(channels, NULL_RATE, began);
        let stop = Arc::new(AtomicBool::new(false));
        let (m, s) = (mixer.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("anyway-null-card".into())
            .spawn(move || {
                let mut played: u64 = 0;
                while !s.load(Ordering::Relaxed) {
                    let elapsed = u64::try_from(local_now_ns() - began).unwrap_or(0);
                    let due = elapsed * u64::from(NULL_RATE) / 1_000_000_000;
                    // A stall (the machine asleep) is not played back at once: at most 100 ms.
                    let frames = due.saturating_sub(played).min(4_800) as usize;
                    if frames > 0 && channels > 0 {
                        m.render(frames);
                    }
                    played = due;
                    std::thread::sleep(NULL_TICK);
                }
            })
            .ok();
        NullSink {
            mixer,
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
        self.mixer.channels()
    }
    fn rate(&self) -> u32 {
        NULL_RATE
    }
    fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
        self.mixer.add(config)
    }
    fn remove(&mut self, id: FeedId) {
        self.mixer.remove(id)
    }
    fn collect(&mut self) {
        self.mixer.collect()
    }
    fn failed(&self) -> Option<String> {
        if self.thread.is_none() {
            return Some("the null card's thread could not be started".into());
        }
        None
    }
    fn feeds(&self) -> usize {
        self.mixer.feeds()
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
}
