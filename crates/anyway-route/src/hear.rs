// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! An engine's own input on its own output, without the network.
//!
//! A subscription to one of the engine's own sends is not received: the send's thread writes each
//! packet's samples, as it fills them, into a ring ([`HearSlot::put`]) and the runner plays from
//! it as it would from a received stream. The send thread locks nothing that waits (a try-lock),
//! allocates nothing, and writes only while somebody hears it: a send nobody hears here costs no
//! memory and no time beyond the try-lock.
//!
//! The ring is made by the first that hears ([`HearSlot::join`]) and given back with the last
//! ([`HearSlot::leave`]); several subscriptions may hear one send, each with its own reader.

use std::io;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use anyway_stream::clock::{ClockModel, ClockSource};
use anyway_stream::ring::{ring_of, ChannelSet, RingReader, RingWriter};

/// How much of a send is kept for those that hear it, in ms: more than the longest delay that can be
/// chosen (250 ms) and a packet.
pub(crate) const KEPT_MS: u64 = 500;

/// What a send thread has to give to those that hear it here.
#[derive(Default)]
pub struct HearSlot {
    inner: Mutex<Inner>,
    /// Paradiso's local time at the last packet written; `i64::MIN`: none yet.
    wrote_ns: AtomicI64,
}

#[derive(Default)]
struct Inner {
    writer: Option<RingWriter>,
    users: usize,
    model: Option<ClockModel>,
}

impl HearSlot {
    pub fn new() -> Arc<HearSlot> {
        let slot = HearSlot::default();
        slot.wrote_ns.store(i64::MIN, Ordering::Relaxed);
        Arc::new(slot)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts to hear the send: a reader of its ring, made if nobody hears it yet. An OutOfMemory
    /// error says that the program has no room for it ([`anyway_stream::ring::set_buffer_limit`]).
    pub fn join(&self, rate: u32, channels: u16) -> io::Result<RingReader> {
        let mut inner = self.lock();
        if let Some(reader) = inner.writer.as_ref().map(RingWriter::reader) {
            inner.users += 1;
            return Ok(reader);
        }
        let frames = u64::from(rate) * KEPT_MS / 1000;
        let (writer, reader) = ring_of(usize::from(channels), frames as usize, ChannelSet::ALL)?;
        inner.writer = Some(writer);
        inner.users = 1;
        self.wrote_ns.store(i64::MIN, Ordering::Relaxed);
        Ok(reader)
    }

    /// One that heard it has stopped; the last takes the ring with it.
    pub fn leave(&self) {
        let mut inner = self.lock();
        inner.users = inner.users.saturating_sub(1);
        if inner.users == 0 {
            inner.writer = None;
        }
    }

    /// How many hear it.
    pub fn users(&self) -> usize {
        self.lock().users
    }

    /// On the send thread: a packet's samples, whose first frame was taken at `first`. Never waits:
    /// the engine's thread holds the lock for a moment now and then, and that packet is not kept.
    pub fn put(&self, first: i64, model: &ClockModel, samples: &[f32], now_ns: i64) {
        let Ok(mut inner) = self.inner.try_lock() else {
            return;
        };
        let Some(writer) = inner.writer.as_mut() else {
            return;
        };
        // The ring counts frames as the stream's timestamps do, from a media clock with no offset.
        writer.put(first as u32, samples);
        inner.model = Some(*model);
        self.wrote_ns.store(now_ns, Ordering::Relaxed);
    }

    /// Paradiso's local time at the last packet written.
    pub fn last_ns(&self) -> Option<i64> {
        Some(self.wrote_ns.load(Ordering::Relaxed)).filter(|t| *t != i64::MIN)
    }

    /// Its time, as the send had it at the last packet.
    pub fn clock_source(self: &Arc<HearSlot>) -> Arc<dyn ClockSource> {
        Arc::new(HearClock(self.clone()))
    }
}

struct HearClock(Arc<HearSlot>);

impl ClockSource for HearClock {
    fn clock(&self) -> Option<ClockModel> {
        self.0.lock().model
    }

    fn try_clock(&self) -> Option<Option<ClockModel>> {
        match self.0.inner.try_lock() {
            Ok(inner) => Some(inner.model),
            Err(std::sync::TryLockError::Poisoned(p)) => Some(p.into_inner().model),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }
}

/// A send of this engine that may be heard here, and how to recognise a stream of it.
#[derive(Clone)]
pub struct HearOffer {
    pub origin: Ipv4Addr,
    pub session_id: u64,
    pub name: String,
    pub rate: u32,
    pub channels: u16,
    /// The send's open: another number is another send, even of the same name.
    pub generation: u64,
    pub slot: Arc<HearSlot>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> ClockModel {
        ClockModel::fixed(0, 0)
    }

    #[test]
    fn the_ring_is_made_by_the_first_and_given_back_by_the_last() {
        let slot = HearSlot::new();
        let _a = slot.join(48_000, 2).unwrap();
        let _b = slot.join(48_000, 2).unwrap();
        assert_eq!(slot.users(), 2);
        slot.leave();
        assert!(slot.lock().writer.is_some());
        slot.leave();
        assert!(slot.lock().writer.is_none());
        // Nobody hears: a packet is dropped, and nothing is said of it.
        slot.put(0, &model(), &[0.0; 96], 5);
        assert_eq!(slot.last_ns(), None);
    }

    #[test]
    fn what_the_send_writes_is_what_a_reader_reads() {
        let slot = HearSlot::new();
        let mut reader = slot.join(48_000, 2).unwrap();
        let samples: Vec<f32> = (0..96).map(|i| i as f32 / 100.0).collect();
        slot.put(1_000, &model(), &samples, 7);
        assert_eq!(slot.last_ns(), Some(7));
        let mut out = vec![0.0; 96];
        reader.read(1_000, &mut out);
        assert_eq!(out, samples);
        assert!(slot.clock_source().clock().is_some());
    }

    #[test]
    fn a_packet_while_the_lock_is_held_is_dropped_and_never_waits() {
        let slot = HearSlot::new();
        let _reader = slot.join(48_000, 1).unwrap();
        let held = slot.lock();
        slot.put(0, &model(), &[0.5; 48], 9);
        assert_eq!(slot.last_ns(), None);
        assert_eq!(slot.clock_source().try_clock(), None);
        drop(held);
    }
}
