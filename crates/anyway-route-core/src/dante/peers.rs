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
    /// The peer digest last pulled and joined, or read equal to this engine's own: this one holds
    /// all of that one.
    pub joined: Option<u64>,
    /// When a read was last asked for, answered or not.
    pub tried_ms: Option<u64>,
    /// `seen` was read after the last pull from it or push to it: what it says still holds.
    pub fresh: bool,
    /// The peer digest whose document this engine refused, or that refused this one's: neither is
    /// pulled nor pushed again until it changes.
    pub refused: Option<u64>,
}

impl Peer {
    pub fn new(id: Id, at: SocketAddr) -> Peer {
        Peer {
            id,
            at,
            seen: None,
            read_ms: None,
            joined: None,
            tried_ms: None,
            fresh: false,
            refused: None,
        }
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
/// may be old (after a pull or a push, until it is read again), nor for a digest refused.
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
        if theirs == ours || p.refused == Some(theirs) {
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
