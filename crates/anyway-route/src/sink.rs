// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Where the feeds play: a sound device, or a mixer a test renders by hand.

use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyway_stream::net::local_now_ns;
use anyway_stream_audio::mixer::{feed_state, FeedState, Mixer, MixerCommand, MAX_FEEDS};
use anyway_stream_audio::{AddError, FeedConfig, FeedId, Output, PlayerStats};

use crate::declick::{Guard, GuardHandle};

/// One sound device playing up to [`MAX_FEEDS`] feeds, each by its map.
pub trait Sink: Send {
    /// The device's output channels.
    fn channels(&self) -> usize;
    /// The device's sample rate.
    fn rate(&self) -> u32;
    /// Starts playing a feed; its map has one entry per output channel.
    fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError>;
    /// Fades a feed out and lets it go.
    fn remove(&mut self, id: FeedId);
    /// Drops the feeds the mixer is done with; never blocks.
    fn collect(&mut self);
    /// The device's last fatal error, such as its being unplugged; `None` while it plays.
    fn failed(&self) -> Option<String>;
    /// Something the device says that is not fatal (a virtual card that refused a resize and
    /// asks again): said in the history when it changes; the sink is kept.
    fn notice(&self) -> Option<String> {
        None
    }
    /// Feeds added and not yet retired (fading ones included), as of the last collect.
    fn feeds(&self) -> usize;
}

/// A sound device, through Paradiso's [`Output`].
pub struct DeviceSink(Output);

impl DeviceSink {
    /// Opens the default output device, or the one `device_name_part` names.
    pub fn open(device_name_part: Option<&str>) -> Result<DeviceSink, String> {
        crate::alsa_quiet::quiet_this_thread();
        Output::open(device_name_part)
            .map(DeviceSink)
            .map_err(|e| e.to_string())
    }

    pub fn description(&self) -> &str {
        &self.0.description
    }
}

impl Sink for DeviceSink {
    fn channels(&self) -> usize {
        self.0.channels()
    }
    fn rate(&self) -> u32 {
        self.0.rate()
    }
    fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
        self.0.add(config)
    }
    fn remove(&mut self, id: FeedId) {
        self.0.remove(id)
    }
    fn collect(&mut self) {
        self.0.collect()
    }
    fn failed(&self) -> Option<String> {
        self.0.failed()
    }
    fn feeds(&self) -> usize {
        self.0.feeds()
    }
}

/// Room in each of the mixer's channels: more than the most feeds there can be.
const CHANNEL_CAPACITY: usize = 128;
/// How far ahead of the call a rendered block is taken to play, as a card would say.
const AHEAD_NS: i64 = 5_000_000;

struct Inner {
    mixer: Mixer,
    commands: SyncSender<MixerCommand>,
    retired: Receiver<Box<FeedState>>,
    /// Feeds sent and not yet seen retired.
    held: Vec<FeedId>,
    /// Removals the command channel had no room for, oldest first.
    removals: Vec<FeedId>,
    next_id: u32,
    channels: usize,
    rate: u32,
    /// The local time, on Paradiso's clock, at which the next block rendered plays.
    next_ns: i64,
    /// Frames rendered so far, from which `next_ns` is worked out without drift.
    frames: u64,
    /// The local time its clock started at: when the first block was rendered
    /// ([`TestSink::new`]), or the time given ([`TestSink::starting_at`]).
    began_ns: i64,
    /// The clock starts at the first render (a test's sink), not at `began_ns` as given.
    start_at_first_render: bool,
    failed: Option<String>,
    /// With [`TestSink::guarded`]: the virtual card's click guard, as it renders.
    guard: Option<(Guard, GuardHandle)>,
}

impl Inner {
    fn collect(&mut self) {
        if let Some((_, handle)) = self.guard.as_mut() {
            handle.collect();
        }
        while let Ok(feed) = self.retired.try_recv() {
            if let Some(id) = feed.id() {
                self.held.retain(|h| *h != id);
                self.removals.retain(|r| *r != id);
            }
        }
        while let Some(&id) = self.removals.first() {
            if self.commands.try_send(MixerCommand::Remove(id)).is_err() {
                break;
            }
            self.removals.remove(0);
        }
    }
}

/// A mixer with no sound device: the test renders it. Cloneable handle; render() is called from
/// the test thread. Made by [`TestSink::new`], its local clock starts at Paradiso's local time
/// when the first block is rendered and moves on by the frames rendered, so a test that renders
/// a block each block's worth of real time keeps it with the streams' clocks. (Started when it
/// is made, the time a test spends before it renders, starting an engine or joining, would put
/// it that far behind the streams for good: its feeds would then play that much silence first,
/// while reported playing.) The null card's thread, which keeps to its own start time, makes it
/// with [`TestSink::starting_at`] that time.
#[derive(Clone)]
pub struct TestSink(Arc<Mutex<Inner>>);

impl TestSink {
    pub fn new(channels: usize, rate: u32) -> TestSink {
        TestSink::make(channels, rate, false, None)
    }

    /// A sink whose clock starts at `began_ns` (Paradiso's local clock), for a thread that
    /// renders the frames due since that time (the null card).
    pub fn starting_at(channels: usize, rate: u32, began_ns: i64) -> TestSink {
        TestSink::make(channels, rate, false, Some(began_ns))
    }

    /// [`TestSink::new`] that renders as the virtual card does: through a [`Guard`], its output
    /// held back by [`crate::declick::HOLD_MS`] and faded around a feed's breaks.
    pub fn guarded(channels: usize, rate: u32) -> TestSink {
        TestSink::make(channels, rate, true, None)
    }

    fn make(channels: usize, rate: u32, guarded: bool, began_ns: Option<i64>) -> TestSink {
        let (commands, command_rx) = sync_channel(CHANNEL_CAPACITY);
        let (retired_tx, retired) = sync_channel(CHANNEL_CAPACITY);
        let now = began_ns.unwrap_or_else(local_now_ns);
        TestSink(Arc::new(Mutex::new(Inner {
            mixer: Mixer::new(channels, rate, command_rx, retired_tx),
            commands,
            retired,
            held: Vec::new(),
            removals: Vec::new(),
            next_id: 0,
            channels,
            rate,
            next_ns: now,
            frames: 0,
            began_ns: now,
            start_at_first_render: began_ns.is_none(),
            failed: None,
            guard: guarded.then(|| Guard::new(channels, rate, 8192)),
        })))
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Renders `frames` frames, interleaved; advances its clock by frames.
    pub fn render(&self, frames: usize) -> Vec<f32> {
        let mut inner = self.inner();
        if inner.frames == 0 && inner.start_at_first_render {
            let now = local_now_ns();
            inner.began_ns = now;
            inner.next_ns = now;
        }
        let mut data = vec![0.0f32; frames * inner.channels];
        let play = inner.next_ns + AHEAD_NS;
        let Inner { mixer, guard, .. } = &mut *inner;
        match guard {
            Some((guard, _)) => guard.render(mixer, &mut data, play, AHEAD_NS),
            None => mixer.render(&mut data, play, AHEAD_NS),
        }
        inner.frames += frames as u64;
        inner.next_ns =
            inner.began_ns + (inner.frames * 1_000_000_000 / u64::from(inner.rate)) as i64;
        data
    }

    /// failed() returns it from then on.
    pub fn fail(&self, error: &str) {
        self.inner().failed = Some(error.to_string());
    }
}

impl Sink for TestSink {
    fn channels(&self) -> usize {
        self.inner().channels
    }

    fn rate(&self) -> u32 {
        self.inner().rate
    }

    fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
        let mut inner = self.inner();
        inner.collect();
        if inner.held.len() >= MAX_FEEDS {
            return Err(AddError::Full);
        }
        let map = config.map.clone();
        let state = feed_state(config, inner.rate, inner.channels).map_err(AddError::Map)?;
        let stats = state.stats();
        let id = FeedId(inner.next_id);
        inner.next_id = inner.next_id.checked_add(1).ok_or(AddError::Full)?;
        if let Some((_, handle)) = inner.guard.as_mut() {
            handle.watch(id, &stats, &map);
        }
        if inner
            .commands
            .try_send(MixerCommand::Add(id, state))
            .is_err()
        {
            if let Some((_, handle)) = inner.guard.as_mut() {
                handle.unwatch(id);
            }
            return Err(AddError::Busy);
        }
        inner.held.push(id);
        Ok((id, stats))
    }

    fn remove(&mut self, id: FeedId) {
        let mut inner = self.inner();
        if inner.held.contains(&id) && !inner.removals.contains(&id) {
            inner.removals.push(id);
            if let Some((_, handle)) = inner.guard.as_mut() {
                handle.unwatch(id);
            }
        }
        inner.collect();
    }

    fn collect(&mut self) {
        self.inner().collect();
    }

    fn failed(&self) -> Option<String> {
        self.inner().failed.clone()
    }

    fn feeds(&self) -> usize {
        self.inner().held.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sink_started_at_a_time_keeps_to_it_and_a_test_sink_starts_at_its_first_render() {
        // The null card's: the clock is the time given plus the frames rendered, however late
        // the first render comes.
        let began = local_now_ns();
        let given = TestSink::starting_at(2, 48_000, began);
        std::thread::sleep(std::time::Duration::from_millis(20));
        given.render(480);
        assert_eq!(given.inner().next_ns, began + 10_000_000);
        // A test's: from its first render.
        let test = TestSink::new(2, 48_000);
        std::thread::sleep(std::time::Duration::from_millis(20));
        let first = local_now_ns();
        test.render(480);
        let next = test.inner().next_ns;
        assert!(next >= first + 10_000_000, "{next} {first}");
    }

    #[test]
    fn a_test_sink_renders_silence_with_no_feeds() {
        let sink = TestSink::new(4, 48_000);
        assert_eq!(sink.channels(), 4);
        assert_eq!(sink.rate(), 48_000);
        for _ in 0..3 {
            let block = sink.render(480);
            assert_eq!(block.len(), 480 * 4);
            assert!(block.iter().all(|s| *s == 0.0));
        }
        assert_eq!(sink.failed(), None);
        sink.fail("unplugged");
        assert_eq!(sink.failed().as_deref(), Some("unplugged"));
    }
}
