// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Where the feeds play: a sound device, or a mixer a test renders by hand.

use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyway_stream::net::local_now_ns;
use anyway_stream_audio::mixer::{feed_state, FeedState, Mixer, MixerCommand, MAX_FEEDS};
use anyway_stream_audio::{AddError, FeedConfig, FeedId, Output, PlayerStats};

use crate::declick::{Guard, GuardHandle};
use crate::levels::{Levels, SinkLevels, Tap};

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
    /// Takes a feed back if nothing of it has been heard yet; one that has begun plays on. Which it was,
    /// its [`PlayerStats::start`] says once the device has played its next block, or, if it was just
    /// fading in, 5 ms and a block: until then it stays, with those before it. False: it was not asked
    /// (the device is too busy, or the feed is gone): ask again.
    fn remove_unheard(&mut self, id: FeedId) -> bool;
    /// Drops the feeds the mixer is done with; never blocks.
    fn collect(&mut self);
    /// The device's last fatal error, such as its being unplugged; `None` while it plays.
    fn failed(&self) -> Option<String>;
    /// Something the device says that is not fatal (a virtual card that refused a resize and
    /// asks again): said in the history when it changes; the sink is kept.
    fn notice(&self) -> Option<String> {
        None
    }
    /// How many errors the device got over since it was opened: its buffer ran empty, most often.
    fn passing_errors(&self) -> u64 {
        0
    }
    /// Feeds added and not yet retired (fading ones included), as of the last collect.
    fn feeds(&self) -> usize;
    /// The levels of what the device is given, measured as it is rendered; None for a sink
    /// that does not measure.
    fn levels(&self) -> Option<SinkLevels> {
        None
    }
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

    /// Opens the output the system knows by this ID, and stays there: when it goes, it fails.
    #[cfg(any(target_os = "macos", windows))]
    pub fn open_id(id: &str) -> Result<DeviceSink, String> {
        Output::open_id(id)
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
    fn remove_unheard(&mut self, id: FeedId) -> bool {
        self.0.remove_unheard(id)
    }
    fn collect(&mut self) {
        self.0.collect()
    }
    fn failed(&self) -> Option<String> {
        self.0.failed()
    }
    fn passing_errors(&self) -> u64 {
        self.0.passing_errors()
    }
    fn feeds(&self) -> usize {
        self.0.feeds()
    }
    fn levels(&self) -> Option<SinkLevels> {
        Some(SinkLevels::Device(self.0.levels()))
    }
}

/// Room in each of the mixer's channels: more than the most feeds there can be.
const CHANNEL_CAPACITY: usize = 128;
/// How far ahead of the call a rendered block is taken to play, as a card would say.
pub(crate) const AHEAD_NS: i64 = 5_000_000;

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
    began_ns: i64,
    failed: Option<String>,
    /// With [`TestSink::guarded`]: the virtual card's click guard, as it renders.
    guard: Option<(Guard, GuardHandle)>,
    levels: Arc<Levels>,
    tap: Tap,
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
                if let Some((_, handle)) = self.guard.as_mut() {
                    handle.unwatch(id);
                }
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
/// the test thread. Its local clock starts at Paradiso's local time when it is made and moves on
/// by the frames rendered, so a test that renders a block each block's worth of real time keeps
/// it with the streams' clocks.
#[derive(Clone)]
pub struct TestSink(Arc<Mutex<Inner>>);

impl TestSink {
    pub fn new(channels: usize, rate: u32) -> TestSink {
        TestSink::make(channels, rate, false)
    }

    /// [`TestSink::new`] that renders as the virtual card does: through a [`Guard`], its output
    /// held back by [`crate::declick::HOLD_MS`] and faded around a feed's breaks.
    pub fn guarded(channels: usize, rate: u32) -> TestSink {
        TestSink::make(channels, rate, true)
    }

    fn make(channels: usize, rate: u32, guarded: bool) -> TestSink {
        let (commands, command_rx) = sync_channel(CHANNEL_CAPACITY);
        let (retired_tx, retired) = sync_channel(CHANNEL_CAPACITY);
        let now = local_now_ns();
        let (levels, tap) = Levels::new(channels);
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
            failed: None,
            guard: guarded.then(|| Guard::new(channels, rate, 8192)),
            levels,
            tap,
        })))
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Renders `frames` frames, interleaved; advances its clock by frames.
    pub fn render(&self, frames: usize) -> Vec<f32> {
        let mut inner = self.inner();
        let mut data = vec![0.0f32; frames * inner.channels];
        let play = inner.next_ns + AHEAD_NS;
        let Inner { mixer, guard, .. } = &mut *inner;
        match guard {
            Some((guard, _)) => guard.render(mixer, &mut data, play, AHEAD_NS),
            None => mixer.render(&mut data, play, AHEAD_NS),
        }
        inner.tap.measure(&data);
        inner.frames += frames as u64;
        inner.next_ns =
            inner.began_ns + (inner.frames * 1_000_000_000 / u64::from(inner.rate)) as i64;
        data
    }

    /// Starts its clock at `began_ns` (Paradiso's local clock) in place of when it was made, if
    /// nothing is rendered yet. A test's card that renders the blocks due since it began gives
    /// its start here: the time a test spends between making the sink and rendering it (starting
    /// an engine, joining) would otherwise put the clock that far behind the streams for good,
    /// and its feeds would play that much silence first while reported playing. Started at the
    /// card's start, not at its first render, it is not put ahead either.
    pub fn start_clock_at(&self, began_ns: i64) {
        let mut inner = self.inner();
        if inner.frames == 0 {
            inner.began_ns = began_ns;
            inner.next_ns = began_ns;
        }
    }

    /// Where its clock started.
    #[cfg(test)]
    pub(crate) fn began_ns(&self) -> i64 {
        self.inner().began_ns
    }

    /// Moves its clock on by `frames` with nothing rendered: the callbacks a card missed. A
    /// real card's next callback is for the time it is then, not for the blocks it did not
    /// play; a test's card that fell behind skips them so, rather than playing them late.
    pub fn skip(&self, frames: usize) {
        let mut inner = self.inner();
        inner.frames += frames as u64;
        inner.next_ns =
            inner.began_ns + (inner.frames * 1_000_000_000 / u64::from(inner.rate)) as i64;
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

    fn remove_unheard(&mut self, id: FeedId) -> bool {
        let mut inner = self.inner();
        inner.collect();
        // In the order they were called, or not at all.
        let command = MixerCommand::RemoveUnheard(id);
        inner.removals.is_empty()
            && inner.held.contains(&id)
            && inner.commands.try_send(command).is_ok()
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

    fn levels(&self) -> Option<SinkLevels> {
        Some(self.inner().levels.clone().into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sinks_clock_starts_when_made_or_at_the_time_given_before_it_renders() {
        let made = local_now_ns();
        let sink = TestSink::new(2, 48_000);
        sink.render(480);
        let next = sink.inner().next_ns;
        assert!(
            (made..made + 10_000_000 + 5_000_000).contains(&next),
            "{next} {made}"
        );
        let sink = TestSink::new(2, 48_000);
        let card = local_now_ns() + 50_000_000;
        sink.start_clock_at(card);
        sink.render(480);
        assert_eq!(sink.inner().next_ns, card + 10_000_000);
        // Once rendered, it keeps its clock.
        sink.start_clock_at(card + 1_000_000_000);
        sink.render(480);
        assert_eq!(sink.inner().next_ns, card + 20_000_000);
        // Callbacks missed move the clock on, as they would a card's.
        sink.skip(4800);
        assert_eq!(sink.inner().next_ns, card + 120_000_000);
        sink.render(480);
        assert_eq!(sink.inner().next_ns, card + 130_000_000);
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
