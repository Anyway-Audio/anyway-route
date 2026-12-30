// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The placement of the blocks ([`crate::dante::place`]) as this engine follows it: the engines
//! heard and what they send, the blocks this engine sends or backs up, what each block's send is
//! told of its place ([`crate::send_state::Placed`]), and the words of a block nobody can send.

use super::*;
use crate::dante::document::{Kind, Rank};
use crate::dante::peers::{fit_of, Fit, Presence, FITS_MAX, SENDING_MAX};
use crate::dante::place::{place, Placement, Unseated};
use crate::send_state::{Placed, SendFine};

impl Core {
    /// What kind of engine this one is ([`Kind`]): written into its presence, and into its own
    /// entry in the chain when it joins it. The program says so at the start (`--kind`).
    pub fn set_engine_kind(&mut self, kind: Kind) {
        self.engine_kind = kind;
    }

    pub fn engine_kind(&self) -> Kind {
        self.engine_kind
    }

    /// This engine as an entry of the chain: its name, kind and limits; `rank` as a person gave it.
    pub(super) fn own_computer(&self, own: Id, rank: Rank) -> Computer {
        let profile = self.patch.profile;
        let most = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        Computer {
            id: own,
            name: self.patch.name.clone(),
            kind: self.engine_kind,
            rank,
            max_blocks: most(profile.blocks()),
            max_channels: most(profile.block_channels()),
        }
    }

    /// This engine's presence, of `l`.
    pub(super) fn presence_of(&self, l: &Lines) -> Presence {
        let profile = self.patch.profile;
        let most = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        let mut p = Presence {
            id: l.own,
            kind: self.engine_kind,
            max_blocks: most(profile.blocks()),
            max_channels: most(profile.block_channels()),
            ..Presence::default()
        };
        p.sending = self.on_air(l).into_iter().take(SENDING_MAX).collect();
        p.fits = self.fits(l).into_iter().take(FITS_MAX).collect();
        if let Some(doc) = l.doc.as_ref() {
            if let Some(c) = doc.chain.computers.iter().find(|c| c.id == l.own) {
                p.rank = c.rank;
            }
            (p.digest, p.changes) = (doc.digest(), doc.change_total());
            p.rebalance = doc.order.rebalance;
        }
        p
    }

    /// The blocks this engine sends now, on the air: opened, and not standing by for another.
    pub(super) fn on_air(&self, l: &Lines) -> BTreeSet<Id> {
        let sends = |id: u32| {
            let fine = self.sends.state(id).map(|s| s.fine);
            let who = self.sends.line_who(id);
            fine == Some(SendFine::Sending) && !matches!(who, OnLine::Standby(_) | OnLine::Waits)
        };
        let sent = l
            .sent
            .iter()
            .filter(|uid| l.ids.get(uid).is_some_and(|id| sends(*id)));
        sent.copied().collect()
    }

    /// How each stream this engine receives for the blocks arrives: measured where a block it sends
    /// carries it (the most late of its channels), else not measured.
    fn fits(&self, l: &Lines) -> BTreeMap<String, Fit> {
        let mut out: BTreeMap<String, Fit> = BTreeMap::new();
        for s in l.sources.keys() {
            out.insert(s.clone(), Fit::Unknown);
        }
        let Some(doc) = l.doc.as_ref() else {
            return out;
        };
        for line in doc.lines.iter().filter(|b| l.sent.contains(&b.uid)) {
            let Some(id) = l.ids.get(&line.uid) else {
                continue;
            };
            for r in &line.routes {
                let Some(late) = self.sends.line_late_ms(*id, r.channel) else {
                    continue;
                };
                // Measured on time is within any delay.
                let fit = fit_of(u16::try_from(late.max(1)).unwrap_or(u16::MAX));
                let was = out.entry(r.stream.clone()).or_default();
                *was = match *was {
                    Fit::Unknown => fit,
                    f => f.max(fit),
                };
            }
        }
        out
    }

    /// The engines of the chain heard now, by their presence: this one, and the others read
    /// within [`crate::dante::peers::PEER_GONE_MS`].
    pub(super) fn heard_of(&self, l: &Lines, now_ms: u64) -> BTreeMap<Id, Presence> {
        let mut out = BTreeMap::new();
        out.insert(l.own, self.presence_of(l));
        for p in l.peers.values().filter(|p| p.is_heard(now_ms)) {
            if let Some(seen) = &p.seen {
                out.insert(p.id, seen.clone());
            }
        }
        out
    }

    /// An engine found here by one of its addresses.
    fn engine_at(&self, a: Ipv4Addr) -> Option<Id> {
        let e = self
            .engines
            .iter()
            .find(|e| e.aid != [0; 16] && e.addresses.contains(&a));
        e.map(|e| Id(e.aid))
    }

    /// The addresses an engine is found at.
    fn addresses_of(&self, id: Id) -> Vec<Ipv4Addr> {
        let e = self.engines.iter().filter(|e| Id(e.aid) == id);
        e.flat_map(|e| e.addresses.iter().copied()).collect()
    }

    /// Who sends each block now: each engine heard by its presence, this one by what it sends, and
    /// another heard on a block's group that this one stands by for.
    fn sending(&self, l: &Lines, heard: &BTreeMap<Id, Presence>) -> BTreeMap<Id, BTreeSet<Id>> {
        let mut out: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
        for (id, p) in heard.iter().filter(|(id, _)| **id != l.own) {
            for b in &p.sending {
                out.entry(*b).or_default().insert(*id);
            }
        }
        for b in self.on_air(l) {
            out.entry(b).or_default().insert(l.own);
        }
        for (uid, id) in l.ids.iter().filter(|(uid, _)| l.sent.contains(uid)) {
            if let OnLine::Standby(a) = self.sends.line_who(*id) {
                if let Some(e) = self.engine_at(a).filter(|e| heard.contains_key(e)) {
                    out.entry(*uid).or_default().insert(e);
                }
            }
        }
        out
    }

    /// The placement of the blocks now, as every engine that hears the same computes it.
    pub(super) fn place_blocks(&self, l: &mut Lines, now_ms: u64) {
        let Some(doc) = l.doc.as_ref().filter(|d| d.chain.rules == RULES) else {
            l.placement = Placement::default();
            return;
        };
        let heard = self.heard_of(l, now_ms);
        let sending = self.sending(l, &heard);
        let p = place(doc, &heard, &sending, false);
        for (b, e) in &p.seats {
            l.last_seat.insert(*b, *e);
        }
        l.last_seat.retain(|b, _| doc.line(*b).is_some());
        l.heard = heard.into_keys().collect();
        l.placement = p;
    }

    /// Whether this engine is to send block `uid`, or stand by for it: it is seated here, or in the
    /// block's order.
    pub(super) fn is_placed_here(l: &Lines, uid: Id) -> bool {
        let p = &l.placement;
        p.seats.get(&uid) == Some(&l.own) || p.order.get(&uid).is_some_and(|o| o.contains(&l.own))
    }

    /// What each block this engine sends or backs up is told of its place.
    pub(super) fn give_places(&mut self, l: &Lines, now_ms: u64) {
        let settled = self.settled_of(l, now_ms);
        let single = l.doc.as_ref().is_none_or(|d| d.chain.computers.len() <= 1);
        for uid in &l.sent {
            let Some(id) = l.ids.get(uid) else {
                continue;
            };
            let order = l.placement.order.get(uid).map_or(&[][..], Vec::as_slice);
            let mut places = BTreeMap::new();
            for (k, e) in order.iter().enumerate().filter(|(_, e)| **e != l.own) {
                for a in self.addresses_of(*e) {
                    places.insert(a, k);
                }
            }
            let placed = Placed {
                seated: l.placement.seats.get(uid) == Some(&l.own),
                place: order.iter().position(|e| *e == l.own),
                places,
                yield_until: l.yields.get(uid).copied(),
                forced: l.forced.contains(uid),
                settled,
                single,
            };
            self.sends.line_placed(*id, placed);
        }
    }

    /// Why nobody sends block `line`, where the placement has nobody for it: alert 41's words.
    pub(super) fn silent_words(&self, l: &Lines, line: &Line) -> Option<Words> {
        let (_, why) = l.placement.silent.iter().find(|(b, _)| *b == line.uid)?;
        let doc = l.doc.as_ref()?;
        let name_of = |id: Id| {
            doc.chain
                .computers
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.name.clone())
        };
        // The home where it is not heard, else the last that sent it.
        let gone = match l.heard.contains(&line.home) {
            false => name_of(line.home),
            true => l.last_seat.get(&line.uid).and_then(|e| name_of(*e)),
        };
        let gone = gone.filter(|g| !g.is_empty()).or_else(|| match why {
            Unseated::NoEngine { gone } | Unseated::NoRoom { gone } => Some(gone.clone()),
        });
        let block = line::name(&line.name);
        // Not offline: those heard are full.
        let gone = gone.filter(|g| {
            !doc.chain
                .computers
                .iter()
                .any(|c| c.name == *g && l.heard.contains(&c.id))
        });
        Some(match (why, gone) {
            (Unseated::NoEngine { .. }, Some(gone)) => entry!(
                Error,
                Stream,
                "{} is silent: {} is offline, no other engine can carry it",
                block,
                line::name(gone)
            ),
            (Unseated::NoRoom { .. }, Some(gone)) => entry!(
                Error,
                Stream,
                "{} is silent: {} is offline, and the engines left have no room for it",
                block,
                line::name(gone)
            ),
            (_, None) => entry!(
                Error,
                Stream,
                "{} is silent: the engines heard have no room for it",
                block
            ),
        })
    }

    /// The chain from now on, first to last, with each engine's rank (SetDanteChain, and
    /// SetDanteBlockChain with ranks): this engine as it writes itself in, the others as the chain
    /// has them, or as they are found here. Refused where it would leave out the home of a block, or
    /// the only engine that can carry one ([`Document::set_chain`]). Nothing moves for it: a block
    /// stays where it is sent.
    pub fn set_block_chain(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        chain: &[(Id, Rank)],
    ) -> Result<(), Refused> {
        let computers = self.chain_of(chain).map_err(Refused::from);
        let computers = self.said(
            unix_ms,
            "the chain of the Dante output blocks was not changed",
            computers,
        )?;
        let names: Vec<Words> = computers
            .iter()
            .map(|c| entry!(Info, Control, "{}", line::name(c.name.clone())))
            .collect();
        let done = self.edit_lines(now_ms, unix_ms, |doc, own| doc.set_chain(own, computers));
        if self.said(
            unix_ms,
            "the chain of the Dante output blocks was not changed",
            done,
        )? {
            let text = entry!(
                Info,
                Control,
                "the chain of the Dante output blocks is {}",
                first_few(&names)
            );
            self.say(unix_ms, 0, text);
        }
        Ok(())
    }

    fn chain_of(&self, chain: &[(Id, Rank)]) -> Result<Vec<Computer>, LineError> {
        let l = self.lines.as_ref().ok_or(LineError::NotHere)?;
        let had = l.doc.iter().flat_map(|d| &d.chain.computers);
        let mut out = Vec::with_capacity(chain.len());
        for (id, rank) in chain {
            let c = match had.clone().find(|c| c.id == *id) {
                _ if *id == l.own => self.own_computer(l.own, *rank),
                Some(c) => Computer {
                    rank: *rank,
                    ..c.clone()
                },
                None => {
                    let found = self.engines.iter().find(|e| Id(e.aid) == *id);
                    let found = found.ok_or(LineError::NobodyHere)?;
                    // Its kind and limits as it tells them, till it writes itself in.
                    let seen = l.peers.get(id).and_then(|p| p.seen.as_ref());
                    Computer {
                        id: *id,
                        name: found.name.clone(),
                        kind: seen.map_or(Kind::Node, |p| p.kind),
                        rank: *rank,
                        max_blocks: seen.map_or(0, |p| p.max_blocks),
                        max_channels: seen.map_or(0, |p| p.max_channels),
                    }
                }
            };
            out.push(c);
        }
        Ok(out)
    }
}
