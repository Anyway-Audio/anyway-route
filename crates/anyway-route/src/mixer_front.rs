// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine's side of a mixer that a virtual card renders on its own thread: feeds are added
//! and removed through channels, never by locking the thread that renders, so that the engine's
//! pass never waits for a render. The PipeWire card and the Mac card play through one with the
//! declick guard, which watches the feeds; the null card, heard by nothing, has no guard.

use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;

use anyway_stream_audio::mixer::{feed_state, FeedState, Mixer, MixerCommand, MAX_FEEDS};
use anyway_stream_audio::{AddError, FeedConfig, FeedId, PlayerStats};

use crate::declick::{Guard, GuardHandle};
use crate::levels::{Levels, Tap};

/// Room in the channels to and from the rendering thread.
const CHANNEL_CAPACITY: usize = 128;

/// The engine's side of a mixer rendered elsewhere.
pub struct MixerFront {
    commands: SyncSender<MixerCommand>,
    retired: Receiver<Box<FeedState>>,
    held: Vec<FeedId>,
    removals: Vec<FeedId>,
    next_id: u32,
    channels: usize,
    rate: u32,
    guard: Option<GuardHandle>,
    levels: Arc<Levels>,
}

impl MixerFront {
    /// A mixer of `channels` outputs at `rate`, its guard (blocks of up to `most_frames`), and
    /// the engine's side of both. The mixer and the guard go to the thread that renders.
    pub fn new(channels: usize, rate: u32, most_frames: usize) -> (MixerFront, Box<Mixer>, Guard) {
        let (mut front, mixer, tap) = MixerFront::unguarded(channels, rate);
        let (mut guard, handle) = Guard::new(channels, rate, most_frames);
        guard.measure_with(tap);
        front.guard = Some(handle);
        (front, mixer, guard)
    }

    /// [`MixerFront::new`] with no guard: for a card nobody hears. The tap goes with the mixer,
    /// to measure each block it renders.
    pub fn unguarded(channels: usize, rate: u32) -> (MixerFront, Box<Mixer>, Tap) {
        let (levels, tap) = Levels::new(channels);
        let (commands, command_rx) = sync_channel(CHANNEL_CAPACITY);
        let (retired_tx, retired) = sync_channel(CHANNEL_CAPACITY);
        let mixer = Box::new(Mixer::new(channels, rate, command_rx, retired_tx));
        let front = MixerFront {
            commands,
            retired,
            held: Vec::new(),
            removals: Vec::new(),
            next_id: 0,
            channels,
            rate,
            guard: None,
            levels,
        };
        (front, mixer, tap)
    }

    /// The levels of what the card is given.
    pub fn levels(&self) -> Arc<Levels> {
        self.levels.clone()
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Starts playing a feed (see [`crate::sink::Sink::add`]).
    pub fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
        self.collect();
        if self.held.len() >= MAX_FEEDS {
            return Err(AddError::Full);
        }
        let map = config.map.clone();
        let state = feed_state(config, self.rate, self.channels).map_err(AddError::Map)?;
        let stats = state.stats();
        let id = FeedId(self.next_id);
        self.next_id = self.next_id.checked_add(1).ok_or(AddError::Full)?;
        if let Some(guard) = self.guard.as_mut() {
            guard.watch(id, &stats, &map);
        }
        if self
            .commands
            .try_send(MixerCommand::Add(id, state))
            .is_err()
        {
            if let Some(guard) = self.guard.as_mut() {
                guard.unwatch(id);
            }
            return Err(AddError::Busy);
        }
        self.held.push(id);
        Ok((id, stats))
    }

    /// Fades a feed out and lets it go.
    pub fn remove(&mut self, id: FeedId) {
        if self.held.contains(&id) && !self.removals.contains(&id) {
            self.removals.push(id);
            if let Some(guard) = self.guard.as_mut() {
                guard.unwatch(id);
            }
        }
        self.collect();
    }

    /// Asks the mixer to take a feed back if nobody has heard it yet (see
    /// [`crate::sink::Sink::remove_unheard`]). It is held, and watched, until the mixer lets go of it.
    pub fn remove_unheard(&mut self, id: FeedId) -> bool {
        self.collect();
        // In the order they were called, or not at all.
        let command = MixerCommand::RemoveUnheard(id);
        self.removals.is_empty()
            && self.held.contains(&id)
            && self.commands.try_send(command).is_ok()
    }

    /// Drops the feeds the mixer is done with and sends the removals that did not fit before;
    /// never blocks.
    pub fn collect(&mut self) {
        if let Some(guard) = self.guard.as_mut() {
            guard.collect();
        }
        while let Ok(feed) = self.retired.try_recv() {
            if let Some(id) = feed.id() {
                self.held.retain(|h| *h != id);
                self.removals.retain(|r| *r != id);
                if let Some(guard) = self.guard.as_mut() {
                    guard.unwatch(id);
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

    /// Feeds added and not yet retired.
    pub fn feeds(&self) -> usize {
        self.held.len()
    }
}
