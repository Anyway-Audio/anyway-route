// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The other engines of the chain, as this one reads them and passes the document to them
//! ([`crate::dante::peers`]). The engine carries the steps out over AES70 and gives back what came
//! of them; nothing here waits on the network.

use super::*;
use crate::dante::peers::{
    self as rule, Fit, Peer, PeerEvent, PeerStep, Presence, FITS_MAX, PEER_SETTLE_MS, SENDING_MAX,
};

impl Core {
    /// What this engine tells the other engines of its chain (GetDantePresence).
    pub fn presence(&self) -> Presence {
        let profile = self.patch.profile;
        let most = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        let mut p = Presence {
            max_blocks: most(profile.blocks()),
            max_channels: most(profile.block_channels()),
            ..Presence::default()
        };
        let Some(l) = self.lines.as_ref() else {
            return p;
        };
        p.id = l.own;
        p.sending = l.sent.iter().copied().take(SENDING_MAX).collect();
        // Measured for each stream with the placement (Task 8); not measured yet.
        let streams = l.sources.keys().take(FITS_MAX);
        p.fits = streams.map(|s| (s.clone(), Fit::Unknown)).collect();
        if let Some(doc) = l.doc.as_ref() {
            if let Some(c) = doc.chain.computers.iter().find(|c| c.id == l.own) {
                (p.kind, p.rank) = (c.kind, c.rank);
            }
            (p.digest, p.changes) = (doc.digest(), doc.change_total());
            p.rebalance = doc.order.rebalance;
        }
        p
    }

    /// The calls due now to the other engines of the chain found by DNS-SD: reads once a second,
    /// a pull where one holds another document, a push where this one holds theirs and more.
    pub fn peer_steps(&mut self, now_ms: u64) -> Vec<PeerStep> {
        let found: BTreeMap<Id, SocketAddr> = self
            .engines
            .iter()
            .filter_map(|e| Some((Id(e.aid), e.address.parse().ok()?)))
            .collect();
        let Some(l) = self.lines.as_mut() else {
            return Vec::new();
        };
        let Some(doc) = l.doc.as_ref() else {
            l.peers.clear();
            return Vec::new();
        };
        let own = l.own;
        let chain: BTreeSet<Id> = doc.chain.computers.iter().map(|c| c.id).collect();
        l.peers
            .retain(|id, _| *id != own && chain.contains(id) && found.contains_key(id));
        for id in chain.iter().filter(|id| **id != own) {
            if let Some(at) = found.get(id) {
                let p = l.peers.entry(*id).or_insert_with(|| Peer::new(*id, *at));
                p.at = *at;
            }
        }
        let peers: Vec<Peer> = l.peers.values().cloned().collect();
        let steps = rule::peer_steps(doc, own, &peers, now_ms);
        for step in &steps {
            match *step {
                PeerStep::Read(id, _) => {
                    l.peers.entry(id).and_modify(|p| p.tried_ms = Some(now_ms));
                }
                // What it said is old once it has been given or asked for a document.
                PeerStep::Pull(id, _) | PeerStep::Push(id, _) => {
                    l.peers.entry(id).and_modify(|p| p.fresh = false);
                }
            }
        }
        steps
    }

    /// What came of a step: a presence read, a document pulled (joined here as any other
    /// computer's, [`Core::take_lines`]: what it changes is said, what it takes away is alert 46,
    /// what was changed apart alert 47), a push answered, or a peer that did not answer.
    pub fn peer_event(&mut self, now_ms: u64, unix_ms: u64, e: PeerEvent) {
        match e {
            PeerEvent::Presence(id, seen) => {
                let Some(l) = self.lines.as_mut() else {
                    return;
                };
                let ours = l.doc.as_ref().map_or(0, Document::digest);
                let Some(p) = l.peers.get_mut(&id) else {
                    return;
                };
                if ours != 0 && seen.digest == ours {
                    p.joined = Some(ours);
                    l.peer_joined = true;
                }
                if p.refused.is_some_and(|r| r != seen.digest) {
                    p.refused = None;
                }
                (p.seen, p.read_ms, p.fresh) = (Some(seen), Some(now_ms), true);
            }
            PeerEvent::Document(id, text) => {
                if !self
                    .lines
                    .as_ref()
                    .is_some_and(|l| l.peers.contains_key(&id))
                {
                    return;
                }
                let from = entry!(Info, Control, "{}", line::name(self.peer_name(id)));
                let taken = self.take_lines_from(now_ms, unix_ms, &text, from);
                let theirs = Document::parse(&text).map(|d| d.digest()).ok();
                let Some(l) = self.lines.as_mut() else {
                    return;
                };
                let Some(p) = l.peers.get_mut(&id) else {
                    return;
                };
                match taken {
                    Ok(_) => {
                        p.joined = theirs;
                        l.peer_joined = true;
                    }
                    // Said once by the refusal itself; not pulled again while it holds that one.
                    Err(_) => p.refused = theirs.or(p.seen.as_ref().map(|s| s.digest)),
                }
            }
            PeerEvent::Pushed(_, Ok(())) => {}
            PeerEvent::Pushed(id, Err(why)) => {
                let name = self.peer_name(id);
                let Some(p) = self.lines.as_mut().and_then(|l| l.peers.get_mut(&id)) else {
                    return;
                };
                let theirs = p.seen.as_ref().map(|s| s.digest);
                if theirs.is_some() && p.refused == theirs {
                    return;
                }
                p.refused = theirs;
                let text = entry!(
                    Warn,
                    Control,
                    "{} did not take this engine's Dante output blocks: {}",
                    line::name(name),
                    line::other(why)
                );
                self.say(unix_ms, 0, text);
            }
            PeerEvent::Unreachable(id) => {
                if let Some(p) = self.lines.as_mut().and_then(|l| l.peers.get_mut(&id)) {
                    p.fresh = false;
                }
            }
        }
    }

    /// The engines of the chain heard now, by their presence: this one, and the others read within
    /// [`crate::dante::peers::PEER_GONE_MS`].
    pub fn peers_heard(&self, now_ms: u64) -> BTreeMap<Id, Presence> {
        let mut out = BTreeMap::new();
        let Some(l) = self.lines.as_ref() else {
            return out;
        };
        out.insert(l.own, self.presence());
        for p in l.peers.values().filter(|p| p.is_heard(now_ms)) {
            if let Some(seen) = &p.seen {
                out.insert(p.id, seen.clone());
            }
        }
        out
    }

    /// Whether this engine may act on its document: it has joined one other engine's (or read it
    /// to be the same) since it started, or [`PEER_SETTLE_MS`] have passed, or its chain has no
    /// other engine.
    pub fn settled_with_peers(&self, now_ms: u64) -> bool {
        let Some(l) = self.lines.as_ref() else {
            return true;
        };
        let alone = l
            .doc
            .as_ref()
            .is_none_or(|d| d.chain.computers.iter().all(|c| c.id == l.own));
        alone || l.peer_joined || now_ms >= l.since_ms.saturating_add(PEER_SETTLE_MS)
    }

    /// A peer by its name; by its address where it has none.
    fn peer_name(&self, id: Id) -> String {
        let name = self.computer_name(id);
        if !name.is_empty() {
            return name;
        }
        let at = self.lines.as_ref().and_then(|l| l.peers.get(&id));
        at.map_or_else(|| "another engine".into(), |p| p.at.ip().to_string())
    }
}

#[cfg(test)]
impl Core {
    /// The order of the blocks, set as a person will (Task 8a builds the call).
    pub(crate) fn set_order_by_hand(&mut self, now_ms: u64, blocks: &[Id]) -> Result<(), Refused> {
        let done = self.edit_lines(now_ms, now_ms, |doc, own| doc.set_order(own, blocks));
        done.map(|_| ())
    }
}
