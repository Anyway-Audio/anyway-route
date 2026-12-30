// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The placement of the blocks ([`crate::dante::place`]) as this engine follows it: the engines
//! heard and what they send, the blocks this engine sends or backs up, what each block's send is
//! told of its place ([`crate::send_state::Placed`]), and the words of a block nobody can send.

use super::*;
use crate::dante::document::{Kind, Rank};
use crate::dante::peers::{fit_of, Fit, Presence, FITS_MAX, PEER_GONE_MS, SENDING_MAX};
use crate::dante::place::{arrives_too_late, moves, place, Placement, Unseated};
use crate::send_state::{Placed, SendFine};

/// How long a block that a person had moved is kept for the engine it goes to, and out of the hands
/// of the one that sent it. It takes far less where both are heard; after this the placement goes on
/// as ever, so that a block whose new engine fails meanwhile is not silent for good.
pub const TAKE_OVER_MS: u64 = 5_000;

/// A block on its way to another engine (None: it goes silent, for one above it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Move {
    to: Option<Id>,
    until_ms: u64,
}

/// For how long the blocks of an engine that has just started wait for it to find its clock: no longer
/// than the first backup waits before it opens.
const CLOCK_FIRST_MS: u64 = 2 * LINE_WATCH_MS;
/// How often it is looked at who sends the blocks.
const WHO_EVERY_MS: u64 = 100;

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

    /// An engine of the chain as it was last read to be: who added it may have known its name alone.
    pub(super) fn as_told(&self, l: &Lines, c: &Computer) -> Computer {
        if c.id == l.own {
            return Computer {
                name: c.name.clone(),
                ..self.own_computer(l.own, c.rank)
            };
        }
        let mut c = c.clone();
        if let Some(p) = l.peers.get(&c.id).and_then(|p| p.seen.as_ref()) {
            (c.kind, c.max_blocks, c.max_channels) = (p.kind, p.max_blocks, p.max_channels);
        }
        c
    }

    /// This engine's presence, of `l`, as others read it.
    pub(super) fn presence_of(&self, l: &Lines) -> Presence {
        Presence {
            digest: l.doc.as_ref().map_or(0, Document::digest),
            ..self.presence_here(l)
        }
    }

    /// The same for this engine alone, many times a second: without the document's digest, for which all
    /// of it is written out.
    fn presence_here(&self, l: &Lines) -> Presence {
        let profile = self.patch.profile;
        let most = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        let mut p = Presence {
            id: l.own,
            kind: self.engine_kind,
            max_blocks: most(profile.blocks()),
            max_channels: most(profile.block_channels()),
            cannot_send: !self.sends.can_send_lines(),
            ..Presence::default()
        };
        p.sending = self.on_air(l).into_iter().take(SENDING_MAX).collect();
        p.fits = self.fits(l).into_iter().take(FITS_MAX).collect();
        if let Some(doc) = l.doc.as_ref() {
            if let Some(c) = doc.chain.computers.iter().find(|c| c.id == l.own) {
                p.rank = c.rank;
            }
            p.changes = doc.change_total();
            p.rebalance = doc.order.rebalance;
        }
        p
    }

    /// The blocks this engine sends now, on the air: opened, and not standing by for another.
    pub(super) fn on_air(&self, l: &Lines) -> BTreeSet<Id> {
        self.on_air_of(&l.sent, l)
    }

    /// Those of `sent`.
    pub(super) fn on_air_of(&self, sent: &BTreeSet<Id>, l: &Lines) -> BTreeSet<Id> {
        let sends = |id: u32| {
            let fine = self.sends.state(id).map(|s| s.fine);
            let who = self.sends.line_who(id);
            fine == Some(SendFine::Sending) && !matches!(who, OnLine::Standby(_) | OnLine::Waits)
        };
        let sent = sent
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
        out.insert(l.own, self.presence_here(l));
        for p in l.peers.values().filter(|p| p.is_heard(now_ms)) {
            if let Some(seen) = &p.seen {
                out.insert(p.id, seen.clone());
            }
        }
        out
    }

    /// Which engines send each block now, as far as this one knows: more than one for a moment after a
    /// block has moved, as the word of the one that sent it is up to a second old, and after a network
    /// that was cut is whole again.
    pub fn block_senders(&self, now_ms: u64) -> BTreeMap<Id, BTreeSet<Id>> {
        let Some(l) = self.lines.as_ref() else {
            return BTreeMap::new();
        };
        self.sending(l, &self.heard_of(l, now_ms))
    }

    /// Raises the blocks where who sends them has changed: no other change need come with it (another
    /// engine took one over), and a page reads them again only then. Ten times a second at most.
    pub(super) fn tell_who_sends(&mut self, now_ms: u64) {
        let Some(l) = self.lines.as_ref() else {
            return;
        };
        if l.doc.is_none() || now_ms < l.who_ms.saturating_add(WHO_EVERY_MS) {
            return;
        }
        let of = |(uid, id): (&Id, &u32)| {
            let stands_by = matches!(self.sends.line_who(*id), OnLine::Standby(_));
            (*uid, stands_by, self.sends.state(*id).map(|s| s.fine))
        };
        let heard = self.heard_of(l, now_ms);
        let now = WhoSends {
            chain: self.carriers_of(&heard),
            senders: self.sending(l, &heard),
            sends: l.ids.iter().map(of).collect(),
        };
        let Some(l) = self.lines.as_mut() else {
            return;
        };
        l.who_ms = now_ms;
        if l.who != now {
            l.who = now;
            self.notices.push(Notice::Lines);
        }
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
        let settled = self.settled_of(l, now_ms);
        let Some(doc) = l.doc.as_ref().filter(|d| d.chain.rules == RULES) else {
            l.placement = Placement::default();
            return;
        };
        let mut heard = self.heard_of(l, now_ms);
        l.could |= self.sends.can_send_lines();
        // One that has just started and has never sent yet looks for its clock: its blocks wait for it.
        let starts = |t: u64| now_ms < t.saturating_add(CLOCK_FIRST_MS);
        for (id, p) in heard.iter_mut().filter(|(_, p)| p.cannot_send) {
            let new = match l.peers.get(id) {
                Some(peer) => !peer.could && starts(peer.since_ms),
                None => !l.could && starts(l.since_ms),
            };
            p.cannot_send = !new;
        }
        let mut sending = self.sending(l, &heard);
        l.unsent
            .retain(|b, _| !sending.contains_key(b) && doc.line(*b).is_some());
        for b in doc.lines.iter().filter(|b| !sending.contains_key(&b.uid)) {
            l.unsent.entry(b.uid).or_insert(now_ms);
        }
        // A Rebalance is followed once, by every engine that runs when it is pressed. One that starts
        // finds it done. One of the chain that is found and was never read yet is waited for: it may have
        // come into the chain by this very change, to take blocks over. (One read before is gone.)
        let count = doc.order.rebalance;
        let was = l.rebalanced.or(settled.then_some(count));
        let due = was.is_some_and(|w| w < count);
        let since_ms = l.behind_ms.unwrap_or(now_ms);
        let mut found = self.engines.iter().map(|e| Id(e.aid));
        let read = |e: &Id| *e == l.own || l.peers.get(e).is_some_and(|p| p.seen.is_some());
        let comes = found.any(|e| doc.is_carried_by(e) && !read(&e));
        let waits = due && comes && now_ms < since_ms + PEER_GONE_MS;
        if due && !waits {
            let now = place(doc, &heard, &sending, false);
            let until_ms = now_ms + TAKE_OVER_MS;
            // (To one that still looks for its clock nothing is moved by hand.)
            let told = self.heard_of(l, now_ms);
            let all = moves(doc, &told, &now, doc.order.scope).into_iter();
            // A block still on its way to the engine that is to have it goes on: between its two
            // engines it looks as if it were there.
            l.moving
                .retain(|b, m| m.to.is_some() && m.to.as_ref() == now.seats.get(b));
            l.moving
                .extend(all.map(|(b, to)| (b, Move { to, until_ms })));
        }
        l.rebalanced = if waits { was } else { was.map(|_| count) };
        let ahead = heard.values().any(|p| p.rebalance > count);
        l.behind_ms = (ahead || waits).then_some(since_ms);
        // On its way a block is the engine's it goes to, whoever still sends it.
        l.moving.retain(|b, m| {
            let there = m.to.map(|e| BTreeSet::from([e]));
            let done = there.is_some() && sending.get(b) == there.as_ref();
            now_ms < m.until_ms && !done && doc.line(*b).is_some()
        });
        for (b, m) in &l.moving {
            match m.to {
                Some(e) if heard.contains_key(&e) => sending.insert(*b, BTreeSet::from([e])),
                Some(_) => None,
                None => sending.remove(b),
            };
        }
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
        // One that has not followed a Rebalance yet would take a block that is on its way elsewhere for
        // one that nobody sends. Its document comes at once; where it does not, that ends.
        let behind = l.behind_ms.is_some_and(|t| now_ms < t + TAKE_OVER_MS);
        let settled = self.settled_of(l, now_ms) && !behind;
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
                yield_until: l.moving.get(uid).and_then(|m| {
                    let there = m.to.is_none_or(|e| l.heard.contains(&e));
                    (m.to != Some(l.own) && there).then_some(m.until_ms)
                }),
                settled,
                single,
            };
            self.sends.line_placed(*id, placed);
        }
    }

    /// Why nobody sends block `line`, where the placement has nobody for it: alert 41's words. None
    /// where no engine of its is offline: then each that is full says so itself.
    pub(super) fn silent_words(&self, l: &Lines, line: &Line) -> Option<Words> {
        let (_, why) = l.placement.silent.iter().find(|(b, _)| *b == line.uid)?;
        let doc = l.doc.as_ref()?;
        // The home where it is not heard, else the last that was to send it.
        let last = l.last_seat.get(&line.uid).copied();
        let mut its = [Some(line.home), last].into_iter().flatten();
        let gone = its.find(|e| !l.heard.contains(e))?;
        let gone = doc.chain.computers.iter().find(|c| c.id == gone);
        let gone = gone.map(|c| c.name.clone()).filter(|n| !n.is_empty());
        let gone = line::name(gone.unwrap_or_else(|| "another engine".into()));
        let block = line::name(&line.name);
        Some(match why {
            Unseated::NoEngine { .. } => entry!(
                Error,
                Stream,
                "{} is silent: {} is offline, no other engine can carry it",
                block,
                gone
            ),
            Unseated::NoRoom { .. } => entry!(
                Error,
                Stream,
                "{} is silent: {} is offline, and the engines left have no room for it",
                block,
                gone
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

    /// Take over now: `to`, this engine, another of the chain or one found here, is the home of every
    /// block it can carry, and sends them from now on ([`Document::take_over`]).
    pub fn take_over(&mut self, now_ms: u64, unix_ms: u64, to: Id) -> Result<(), Refused> {
        let what = "no Dante output block was taken over";
        let its = self.one_to_take_over(now_ms, to).map_err(Refused::from);
        let (its, seen) = self.said(unix_ms, what, its)?;
        self.follows_rebalance();
        let can = |b: &Line| !seen.as_ref().is_some_and(|p| arrives_too_late(b, p));
        let done = self.edit_lines(now_ms, unix_ms, |doc, own| {
            let moved = doc.take_over(own, &its, &can)?;
            let names = moved.iter().filter_map(|b| doc.line(*b));
            Ok(names
                .map(|b| entry!(Info, Control, "{}", line::name(&b.name)))
                .collect())
        });
        let moved: Vec<Words> = self.said(unix_ms, what, done)?;
        let name = line::name(its.name);
        let text = match moved.is_empty() {
            false => entry!(Info, Control, "{} takes over {}", name, first_few(&moved)),
            true => entry!(
                Info,
                Control,
                "{} takes over: it was the home of every Dante output block it can carry",
                name
            ),
        };
        self.say(unix_ms, 0, text);
        Ok(())
    }

    /// The engine that is to take over, as the chain has it or is to have it, and its presence.
    fn one_to_take_over(
        &self,
        now_ms: u64,
        to: Id,
    ) -> Result<(Computer, Option<Presence>), LineError> {
        let l = self.lines.as_ref().ok_or(LineError::NotHere)?;
        let mut had = l.doc.iter().flat_map(|d| &d.chain.computers);
        let had = had.find(|c| c.id == to);
        let seen = self.heard_of(l, now_ms).remove(&to);
        // One of the chain that is not heard would send nothing of it.
        if had.is_some() && seen.is_none() {
            return Err(LineError::NobodyHere);
        }
        // Whoever sends them now would go silent for it.
        let cannot = seen.as_ref().is_some_and(|p| p.cannot_send);
        let rank = had.map_or(Rank::None, |c| c.rank);
        let its = self.chain_of(&[(to, rank)])?.remove(0);
        match cannot {
            true => Err(LineError::CannotSend(its.name)),
            false => Ok((its, seen)),
        }
    }

    /// Rebalance: each block goes to its home where that is heard, the rest where the placement puts
    /// them best, top first.
    pub fn rebalance(&mut self, now_ms: u64, unix_ms: u64) -> Result<(), Refused> {
        self.follows_rebalance();
        let done = self.edit_lines(now_ms, unix_ms, |doc, own| Ok(doc.rebalance(own)));
        self.said(unix_ms, "the Dante output blocks were not rebalanced", done)?;
        let text =
            "the Dante output blocks are rebalanced: each goes to its home, or where it fits best";
        self.say(unix_ms, 0, entry!(Info, Control, "{}", text));
        Ok(())
    }

    /// The order of the blocks from now on, top first. Nothing that plays moves for it. With
    /// `take_over`, the silent block that was dragged above one that plays takes its place at once, and
    /// that one goes silent: a person was asked.
    pub fn set_block_order(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        order: &[Id],
        take_over: bool,
    ) -> Result<(), Refused> {
        let over = self.dragged(order).filter(|_| take_over);
        self.follows_rebalance();
        let l = self.lines.as_ref();
        let (heard, now) = l.map_or_else(Default::default, |l| {
            (self.heard_of(l, now_ms), l.placement.clone())
        });
        let done = self.edit_lines(now_ms, unix_ms, |doc, own| {
            let changed = match over {
                Some(b) => {
                    doc.set_order_over(own, order, b)?;
                    if moves(doc, &heard, &now, over).is_empty() {
                        let name = doc.line(b).map(|b| b.name.clone());
                        return Err(LineError::NoPlaceFor(name.unwrap_or_default()));
                    }
                    Ok(true)
                }
                None => doc.set_order(own, order),
            }?;
            let all = doc.block_order().into_iter().filter_map(|b| doc.line(b));
            let names: Vec<Words> = all
                .map(|b| entry!(Info, Control, "{}", line::name(&b.name)))
                .collect();
            Ok(changed.then_some(names))
        });
        let what = "the order of the Dante output blocks was not changed";
        let Some(names) = self.said(unix_ms, what, done)? else {
            return Ok(());
        };
        let few = first_few(&names);
        let text = entry!(
            Info,
            Control,
            "the order of the Dante output blocks is {}",
            few
        );
        self.say(unix_ms, 0, text);
        if let Some(b) = over {
            self.say_line(unix_ms, b, |l| {
                entry!(Info, Control, "{} takes the place of one below it", own(l))
            });
        }
        Ok(())
    }

    /// The block that a person dragged up, of those that nobody sends: a controller gives the whole
    /// order. The first of them that moved up past a block that is sent.
    fn dragged(&self, order: &[Id]) -> Option<Id> {
        let l = self.lines.as_ref()?;
        let was = l.doc.as_ref()?.block_order();
        let sent = |b: &Id| l.placement.seats.contains_key(b);
        let above = |all: &[Id], b: Id| -> BTreeSet<Id> {
            all.iter().copied().take_while(|o| *o != b).collect()
        };
        let passed = |b: &Id| {
            let (before, now) = (above(&was, *b), above(order, *b));
            before.difference(&now).any(sent)
        };
        order.iter().copied().find(|b| !sent(b) && passed(b))
    }

    /// A person's press is followed here too where the engine has only just started.
    fn follows_rebalance(&mut self) {
        if let Some(l) = self.lines.as_mut() {
            let count = l.doc.as_ref().map(|d| d.order.rebalance);
            l.rebalanced = l.rebalanced.or(count);
        }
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
                    ..self.as_told(l, c)
                },
                None => {
                    let found = self.engines.iter().find(|e| Id(e.aid) == *id);
                    let found = found.ok_or(LineError::NobodyHere)?;
                    // Its kind and limits as it tells them, where it was read ([`Core::as_told`]).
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
