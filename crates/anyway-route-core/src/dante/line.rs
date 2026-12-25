// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a Dante line's channels carry now, and what is seen of its receiver. Pure.
//!
//! Whose audio a source is, the resolver decides, and nothing is added to that here: a line
//! carries a subscription's stream only while that subscription may play it (`resolve.rs`, rules 20
//! to 26). On top of that a line needs the source to be on its own clock, since each sample leaves
//! with its source's timestamp.

use std::net::Ipv4Addr;

use anyway_stream_proto::sdp::{RefClock, StreamInfo};

use super::document::{Id, Receiver};
use crate::network::{FoundEngine, CAP_DANTE_FOUND};
use crate::patch::{Follow, Subscription};
use crate::resolve::Fine;
use crate::unit::{Likeness, Unit};

/// How long after the engine's own leader changed a source that was on the line's clock may go on
/// naming another: a sender describes itself anew only with its next announcement (about every
/// 30 s).
pub const LEADER_SAID_MS: u64 = 60_000;
/// The same for one that names a new leader before the engine follows it: the clocks of a network
/// do not all change over in one moment.
pub const LEADER_FIRST_MS: u64 = 10_000;
/// How long a receiver is not found before it is said to be gone.
pub const GONE_MS: u64 = 60_000;
/// How long an engine listens for other systems' lines before it numbers one of its own (SAP is
/// repeated about every 30 s).
pub const LOOK_FIRST_MS: u64 = 35_000;

/// What a channel of a line carries, and why nothing. A silent one's subscription says why in the
/// words it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceState {
    /// This engine does not send the line, so it does not know.
    Unknown,
    /// No source is chosen: silence.
    None,
    /// Its source arrives and is sent on.
    Sent,
    /// Silence: its source is not received, or not told to be its own.
    Silent,
    /// Silence: the stream has no such channel now.
    NoChannel,
    /// Silence: it follows another PTP leader, or is in another PTP domain.
    OtherClock,
    /// Silence: it is not timed by PTP.
    NoClock,
    /// Silence: it is one of the lines.
    Loop,
}

/// What is known of a source's subscription.
#[derive(Clone, Copy, Debug)]
pub struct Received<'a> {
    pub fine: Fine,
    /// What it is joined to; None while it has no session, or only listens yet.
    pub stream: Option<&'a StreamInfo>,
    /// Its clock, as the sender played describes it.
    pub clock: Option<&'a RefClock>,
    /// Whether its session is timed by PTP; None before it says.
    pub ptp: Option<bool>,
    /// It has named another leader than the line's for this long, after it named the same.
    pub other_leader_ms: Option<u64>,
}

/// The clock a line is sent by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineClock {
    pub domain: u8,
    /// The leader's identity, when it is known.
    pub leader: Option<[u8; 8]>,
    /// How long ago it became that, after another; None: it was never another.
    pub leader_ms: Option<u64>,
}

/// Whether a stream is timed by the line's own leader, in its domain, as far as it says.
pub fn names_our_leader(its: &RefClock, clock: LineClock) -> bool {
    match (its, clock.leader) {
        (
            RefClock::Ptp {
                grandmaster,
                domain,
            },
            Some(leader),
        ) => (grandmaster.0, *domain) == (leader, clock.domain),
        _ => false,
    }
}

/// Whether a stream names another leader than the line's, in the line's own domain. False where
/// either is not known.
pub fn names_another_leader(its: &RefClock, clock: LineClock) -> bool {
    match (its, clock.leader) {
        (RefClock::Ptp { grandmaster, .. }, Some(leader)) => grandmaster.0 != leader,
        _ => false,
    }
}

/// What a channel of a line whose source is channel `from` of the stream received does, and
/// whether that channel is to be sent on. It is given to the runner before it is heard
/// (`Fine::Found`), and while it is silent (`Fine::Missing`) for as long as its session stays with
/// its senders: nothing else would say that its audio has come, or has come back.
pub fn source_state(
    r: &Received<'_>,
    from: u16,
    clock: LineClock,
    lines: &dyn Fn(Ipv4Addr) -> bool,
) -> (SourceState, bool) {
    let stream = match (r.fine, r.stream) {
        (Fine::Found | Fine::Receiving | Fine::Missing, Some(s)) => s,
        _ => return (SourceState::Silent, false),
    };
    if lines(stream.destination) {
        return (SourceState::Loop, false);
    }
    if from == 0 || from > stream.channels {
        return (SourceState::NoChannel, false);
    }
    let its = r.clock.unwrap_or(&stream.ref_clock);
    match its {
        RefClock::Ptp { domain, .. } if *domain != clock.domain => {
            return (SourceState::OtherClock, false)
        }
        RefClock::Ptp { .. } if names_another_leader(its, clock) => {
            // Only one that was on the line's clock before may be on its way to the new leader.
            let on_its_way = r.other_leader_ms.is_some_and(|ms| {
                ms < LEADER_FIRST_MS || clock.leader_ms.is_some_and(|ms| ms < LEADER_SAID_MS)
            });
            if !on_its_way {
                return (SourceState::OtherClock, false);
            }
        }
        RefClock::Ptp { .. } | RefClock::PtpTraceable => {}
        _ => return (SourceState::NoClock, false),
    }
    match (r.ptp, r.fine) {
        (Some(false), _) => (SourceState::NoClock, false),
        (Some(true), Fine::Receiving) => (SourceState::Sent, true),
        (Some(true), _) => (SourceState::Silent, true),
        (None, _) => (SourceState::Silent, false),
    }
}

/// Whether a person's own subscription may stand for a line's source `stream`, of which `unit` was
/// accepted: it is on, follows that name (not an address, whoever sends there), and is not known by
/// another unit.
pub fn may_share(sub: &Subscription, stream: &str, unit: Option<&str>) -> bool {
    let of = |t: Option<&str>| t.and_then(Unit::parse);
    let other = match (of(unit), of(sub.identity.as_deref())) {
        (Some(a), Some(b)) => a.like(&b) == Likeness::Other,
        _ => false,
    };
    sub.enabled && sub.name == stream && sub.follow == Some(Follow::Name) && !other
}

/// What is seen of a line's receiver on the network. Never whether it plays the line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReceiverState {
    Here,
    /// The same device, found under another name than it was chosen by.
    Renamed {
        was: String,
    },
    /// Another device answers to its name: this one.
    OtherUnit {
        device: Id,
        model: String,
    },
    /// A device of its name, which announces no device ID.
    ByNameOnly,
    /// Not found, since then (unix milliseconds) as far as this run of the engine knows.
    Gone {
        since_unix_ms: Option<u64>,
    },
    Unknown,
}

impl ReceiverState {
    /// Its words, for a line whose receiver is `name`. None: there is nothing to say.
    pub fn words(&self, name: &str) -> Option<String> {
        match self {
            ReceiverState::Here | ReceiverState::Unknown => None,
            ReceiverState::Renamed { was } => Some(format!("Renamed: was {was}")),
            ReceiverState::OtherUnit { .. } => Some(format!(
                "Another unit answers to {name}. Check its subscription"
            )),
            ReceiverState::ByNameOnly => Some("By name only: check".to_string()),
            ReceiverState::Gone { .. } => Some(format!("{name}: not here")),
        }
    }
}

/// How a receiver is found among the Dante devices: by its identity, and by its name only when that
/// is not there. Never by an address: another device may have it by now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen<'a> {
    /// The device itself, under this name.
    Itself(&'a str),
    Other(Id),
    ByName,
    No,
}

pub fn seen<'a>(receiver: &Receiver, found: &'a [FoundEngine]) -> Seen<'a> {
    let dante = || found.iter().filter(|f| f.caps & CAP_DANTE_FOUND != 0);
    if let Some(f) = dante().find(|f| Id(f.aid) == receiver.device) {
        return Seen::Itself(&f.name);
    }
    let mut named = dante().filter(|f| f.name == receiver.name);
    match named.clone().find(|f| f.aid != [0; 16]) {
        Some(f) => Seen::Other(Id(f.aid)),
        None if named.next().is_some() => Seen::ByName,
        None => Seen::No,
    }
}

#[cfg(test)]
mod tests;
