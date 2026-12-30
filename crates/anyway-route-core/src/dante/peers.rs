// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Engines of one chain pass the document to each other (design 7a), with no page between them:
//! each reads the presence of every other engine of the chain it finds by DNS-SD, as a controller
//! does (GetDantePresence), pulls a document that differs from its own (GetDanteDocument) and
//! joins it, and pushes its own (PutDanteDocument) where the other holds less. This is the pure
//! rule of whom to read, pull from and push to; the core keeps the peers
//! ([`crate::core::Core::peer_steps`]) and the engine carries the steps out over AES70.
//!
//! As the join ([`Document::merge`]) is commutative and idempotent, passing ends with every engine
//! holding the same document, the same [`Document::digest`], and from then on only reads.

use std::net::SocketAddr;

use super::document::{Document, Id, Kind, Rank, DANTE_AES67_LATENCY_MS};

/// How often each peer is read (CALL; the lab may move it).
pub const PEER_READ_MS: u64 = 1_000;
/// A peer not read for this long is not heard: three reads missed (CALL).
pub const PEER_GONE_MS: u64 = 3_500;
/// A returning engine opens nothing before it has read one peer's presence and joined its
/// document, or found no peer this long (CALL).
pub const PEER_SETTLE_MS: u64 = 2_500;
/// A document refused for a reason that passes is tried again [`PEER_GONE_MS`] later, then after
/// twice as long each time, at most this long (CALL).
pub const PEER_WAIT_MAX_MS: u64 = 30_000;
/// The most blocks a presence names as sent, and the most streams it gives a fit of: what
/// GetDantePresence carries.
pub const SENDING_MAX: usize = 16;
pub const FITS_MAX: usize = 64;

/// How well a stream arrives for a block's delay. Steps, not milliseconds, so that a little jitter
/// never changes a placement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// Not measured.
    #[default]
    Unknown,
    Within5,
    Within10,
    TooLate,
}

/// The fit of a stream measured `late_ms` late here: 0 is not measured. A Dante receiver adds its
/// own [`DANTE_AES67_LATENCY_MS`].
pub fn fit_of(late_ms: u16) -> Fit {
    let all = u32::from(late_ms) + u32::from(DANTE_AES67_LATENCY_MS);
    match late_ms {
        0 => Fit::Unknown,
        _ if all <= 5 => Fit::Within5,
        _ if all <= 10 => Fit::Within10,
        _ => Fit::TooLate,
    }
}

/// For how long nobody sends a block that a person has moved, as the page says before it is done: the
/// median of 6 in the lab was 480 ms (scripts/test-dante-lines.py take_over_now, 2026-12-30).
pub const TAKE_OVER_GAP_MS: u64 = 500;

/// What an engine of the chain tells the others: what placing a block on it needs, and which
/// document it holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Presence {
    pub id: Id,
    pub kind: Kind,
    pub rank: Rank,
    pub max_blocks: u16,
    pub max_channels: u16,
    /// The blocks it sends now, sorted; at most [`SENDING_MAX`].
    pub sending: Vec<Id>,
    /// Every stream it receives, by name, sorted; at most [`FITS_MAX`].
    pub fits: Vec<(String, Fit)>,
    /// [`Document::digest`] of the document it holds; 0 where it holds none.
    pub digest: u64,
    /// [`Document::change_total`] of it, and its count of Rebalance.
    pub changes: u64,
    pub rebalance: u64,
    /// It could send no block now: no clock to send by, or no wired network. No person's press gives
    /// it one.
    pub cannot_send: bool,
}

/// Another engine of the chain, as this one knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub id: Id,
    /// Its `_oca._tcp` address, as DNS-SD gives it.
    pub at: SocketAddr,
    /// Its presence as last read, and when that was.
    pub seen: Option<Presence>,
    pub read_ms: Option<u64>,
    /// Since when it is heard without a gap, and whether it could send at any time since.
    pub since_ms: u64,
    pub could: bool,
    /// The peer digest last pulled and joined, or read equal to this engine's own: this one holds
    /// all of that one.
    pub joined: Option<u64>,
    /// When a read was last asked for, answered or not.
    pub tried_ms: Option<u64>,
    /// `seen` was read after the last pull from it or push to it: what it says still holds.
    pub fresh: bool,
    /// The peer digest of another system's document: it is not pulled again until it changes.
    pub refused: Option<u64>,
    /// A document refused for a reason that passes, this engine's or the peer's: tried again
    /// later ([`Held`]).
    pub held: Option<Held>,
}

/// Why a document was not taken, where that passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldBy {
    /// This engine is pinned: tried again at once when it no longer is.
    Pinned,
    /// It could not be saved here: tried again at once when a save works.
    NotSaved,
    /// The file here is newer than this program: tried again at once when it has been read.
    Newer,
    /// Any other reason here, or the peer's own when it refused this engine's.
    Other,
}

/// A pull or push refused for a reason that passes: neither is tried again for `wait_ms` while
/// both digests stay as they were, then it is; at once where this engine's document changes or
/// the reason ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub theirs: u64,
    pub ours: u64,
    pub since_ms: u64,
    pub wait_ms: u64,
    pub by: HeldBy,
}

impl Held {
    /// Whether nothing is to be tried now, of `theirs` with `ours`.
    pub fn holds(&self, theirs: u64, ours: u64, now_ms: u64) -> bool {
        let waiting = now_ms < self.since_ms.saturating_add(self.wait_ms);
        self.theirs == theirs && self.ours == ours && waiting
    }
}

impl Peer {
    pub fn new(id: Id, at: SocketAddr) -> Peer {
        Peer {
            id,
            at,
            seen: None,
            read_ms: None,
            since_ms: 0,
            could: false,
            joined: None,
            tried_ms: None,
            fresh: false,
            refused: None,
            held: None,
        }
    }

    /// A document refused for a reason that passes: held [`PEER_GONE_MS`], or twice as long as
    /// the last time where it was held already, at most [`PEER_WAIT_MAX_MS`].
    pub fn hold(&mut self, theirs: u64, ours: u64, now_ms: u64, by: HeldBy) {
        let wait_ms = self.held.map_or(PEER_GONE_MS, |h| {
            h.wait_ms.saturating_mul(2).min(PEER_WAIT_MAX_MS)
        });
        let since_ms = now_ms;
        self.held = Some(Held {
            theirs,
            ours,
            since_ms,
            wait_ms,
            by,
        });
    }

    /// Read within [`PEER_GONE_MS`].
    pub fn is_heard(&self, now_ms: u64) -> bool {
        let read = self.read_ms.filter(|_| self.seen.is_some());
        read.is_some_and(|t| now_ms.saturating_sub(t) < PEER_GONE_MS)
    }
}

/// One call to a peer, over AES70.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerStep {
    /// GetDantePresence.
    Read(Id, SocketAddr),
    /// GetDanteDocument, to be joined here.
    Pull(Id, SocketAddr),
    /// PutDanteDocument of this engine's document.
    Push(Id, SocketAddr),
}

/// What came of a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeerEvent {
    Presence(Id, Presence),
    Document(Id, String),
    Pushed(Id, Result<(), String>),
    /// It did not answer within [`PEER_READ_MS`], or could not be reached.
    Unreachable(Id),
}

/// The steps due now, for each engine of `doc`'s chain but `own` that DNS-SD found (`peers`):
/// a read when it was not asked for one for [`PEER_READ_MS`]; a pull where its digest differs from
/// ours and is not the one last joined; a push where it differs and is the one last joined, as
/// this engine holds theirs and more, or where it holds none. Neither while what was read of it
/// may be old (after a pull or a push, until it is read again), nor for another system's digest,
/// nor while one is held ([`Held`]).
pub fn peer_steps(doc: &Document, own: Id, peers: &[Peer], now_ms: u64) -> Vec<PeerStep> {
    let ours = doc.digest();
    let in_chain = |id: Id| id != own && doc.chain.computers.iter().any(|c| c.id == id);
    let mut out = Vec::new();
    for p in peers.iter().filter(|p| in_chain(p.id)) {
        let due = p
            .tried_ms
            .is_none_or(|t| now_ms.saturating_sub(t) >= PEER_READ_MS);
        if due {
            out.push(PeerStep::Read(p.id, p.at));
        }
        let Some(seen) = p.seen.as_ref().filter(|_| p.fresh) else {
            continue;
        };
        let theirs = seen.digest;
        let held = p.held.is_some_and(|h| h.holds(theirs, ours, now_ms));
        if theirs == ours || p.refused == Some(theirs) || held {
            continue;
        }
        if theirs == 0 || p.joined == Some(theirs) {
            out.push(PeerStep::Push(p.id, p.at));
        } else {
            out.push(PeerStep::Pull(p.id, p.at));
        }
    }
    out
}

#[cfg(test)]
mod tests;
