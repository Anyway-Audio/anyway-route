// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a subscription plays from: a received stream, or one of the engine's own sends, heard
//! without the network ([`crate::hear`]). The runner asks a [`Session`] what it needs of either; what
//! only a received stream has (its counts, its paths, its timing) is asked of [`Session::net`].

use std::sync::atomic::AtomicU32;

use super::*;
use crate::hear::{HearOffer, HearSlot};

/// A send of this engine, heard here.
pub(super) struct Local {
    slot: Arc<HearSlot>,
    reader: RingReader,
    late: Arc<AtomicU32>,
    /// The open of the send that it hears.
    pub generation: u64,
    rate: u32,
    channels: u16,
}

impl Local {
    /// Starts to hear `offer`; OutOfMemory where the program has no room for its ring.
    pub fn join(offer: &HearOffer) -> std::io::Result<Local> {
        let reader = offer.slot.join(offer.rate, offer.channels)?;
        Ok(Local {
            slot: offer.slot.clone(),
            reader,
            late: Arc::default(),
            generation: offer.generation,
            rate: offer.rate,
            channels: offer.channels,
        })
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        self.slot.leave();
    }
}

// A received stream's session is the larger by far, and is what nearly every one is.
#[allow(clippy::large_enum_variant)]
pub(super) enum Session {
    Net(ReceiveSession),
    Local(Local),
}

impl From<ReceiveSession> for Session {
    fn from(session: ReceiveSession) -> Session {
        Session::Net(session)
    }
}

impl Session {
    /// The received stream, if it is one.
    pub fn net(&self) -> Option<&ReceiveSession> {
        match self {
            Session::Net(s) => Some(s),
            Session::Local(_) => None,
        }
    }

    /// The send that it hears: the open's number.
    pub fn hears(&self) -> Option<u64> {
        match self {
            Session::Net(_) => None,
            Session::Local(l) => Some(l.generation),
        }
    }

    pub fn reader(&self) -> RingReader {
        match self {
            Session::Net(s) => s.reader(),
            Session::Local(l) => l.reader.clone(),
        }
    }

    pub fn clock(&self) -> Arc<dyn ClockSource> {
        match self {
            Session::Net(s) => s.clock(),
            Session::Local(l) => l.slot.clock_source(),
        }
    }

    pub fn media(&self) -> MediaClock {
        match self {
            Session::Net(s) => s.media(),
            // The ring is numbered by the send's frames as they are.
            Session::Local(l) => MediaClock {
                sample_rate: l.rate,
                offset: 0,
            },
        }
    }

    /// Whether its time is the stream's own, recovered from its packets.
    pub fn stream_timed(&self) -> bool {
        self.net().is_some_and(ReceiveSession::stream_timed)
    }

    pub fn leg_count(&self) -> usize {
        self.net().map_or(1, ReceiveSession::leg_count)
    }

    pub fn running_late(&self) -> Arc<AtomicU32> {
        match self {
            Session::Net(s) => s.running_late(),
            Session::Local(l) => l.late.clone(),
        }
    }

    pub fn last_packet_ns(&self) -> Option<i64> {
        match self {
            Session::Net(s) => s.last_packet_ns(),
            Session::Local(l) => l.slot.last_ns(),
        }
    }

    pub fn used_channels(&self) -> ChannelSet {
        match self {
            Session::Net(s) => s.used_channels(),
            Session::Local(_) => ChannelSet::ALL,
        }
    }

    /// Local keeps its ring whole, whatever is played: it is one for every that hears the send.
    pub fn use_channels(&self, used: ChannelSet) -> std::io::Result<()> {
        match self {
            Session::Net(s) => s.use_channels(used),
            Session::Local(_) => Ok(()),
        }
    }

    pub fn leg_state(&self, leg: usize) -> Option<LegState> {
        match self {
            Session::Net(s) => s.leg_state(leg),
            Session::Local(_) => (leg == 0).then_some(LegState::Active),
        }
    }

    pub fn counts(&self) -> Option<ReceiveCounts> {
        self.net().map(ReceiveSession::counts)
    }

    pub fn health(&self) -> Health {
        self.net().map_or(Health::Running, ReceiveSession::health)
    }

    pub fn buffer_bytes(&self) -> usize {
        match self {
            Session::Net(s) => s.buffer_bytes(),
            Session::Local(l) => {
                let frames = (u64::from(l.rate) / 2).max(64).next_power_of_two();
                (frames * (u64::from(l.channels) + 2) * 4) as usize
            }
        }
    }

    /// It has begun to play from a clock, as far as this one tells: a received stream's anchor says
    /// that; what is heard here has no other time than its send's.
    pub fn is_settled(&self) -> bool {
        self.net()
            .is_none_or(|s| s.stream_timed() || s.anchor().read().playing)
    }
}
