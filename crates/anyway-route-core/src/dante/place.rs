// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Which engine sends each Dante output block (design 7a, "Placement"): one rule, computed alike
//! on every engine from the same inputs, the document and the engines heard. No engine's own ID
//! is an input, so two engines that hear the same always get the same answer.
//!
//! - **Priority** is the order of the blocks ([`Document::block_order`]), top first: what does not
//!   fit goes silent from the bottom up.
//! - **Sticky:** a block that a heard engine sends stays with it, counted against its room; it moves
//!   only off an engine that went away. A home that comes back takes nothing back, and a conductor
//!   that joins takes nothing that plays.
//! - **Best effort:** the others go, in priority order, to the first engine of their fresh order
//!   ([`fresh_order`]) that has room: [`Computer::limits`] blocks and channels. One that has them, and
//!   no room for the block's sources, is taken only where no other has: some of its channels are silent
//!   there, which is better than all of them.
//!
//! The runtime rule ([`crate::resolve::on_line`]) stays the safety net: of two that send one block,
//! the later in its fresh order stops at once.

use std::collections::{BTreeMap, BTreeSet};

use super::document::{Computer, Document, Id, Line, Rank};
use super::peers::{Fit, Presence};
use crate::profile::Profile;

/// Why a block has nobody to send it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unseated {
    /// No engine heard could carry it, even with nothing else to send. `gone`: the name of its
    /// home.
    NoEngine { gone: String },
    /// One heard could, and those that could have no room left for it.
    NoRoom { gone: String },
}

/// Who sends each block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    /// Block to engine.
    pub seats: BTreeMap<Id, Id>,
    /// The blocks nobody is to send, in priority order.
    pub silent: Vec<(Id, Unseated)>,
    /// Per block, the engines heard in its fresh order that have room for it (or send it): its
    /// seat first among them where that is the first of its order, then the backups.
    pub order: BTreeMap<Id, Vec<Id>>,
}

/// Blocks and channels an engine holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Load {
    blocks: usize,
    channels: usize,
}

/// The limits of a heard engine, as its presence tells (0: the ordinary profile's).
fn limits(p: &Presence) -> (usize, usize) {
    Computer {
        max_blocks: p.max_blocks,
        max_channels: p.max_channels,
        ..Computer::default()
    }
    .limits()
}

fn has_room(p: &Presence, load: Load, block: &Line) -> bool {
    let (blocks, channels) = limits(p);
    load.blocks < blocks && load.channels + usize::from(block.channels) <= channels
}

/// The different sources an engine receives for its blocks. Its presence does not tell; one that sends
/// fewer blocks than an ordinary engine has the small profile.
fn most_sources(p: &Presence) -> usize {
    sources_with(limits(p).0)
}

/// The same of an engine that sends `blocks` blocks at most.
pub fn sources_with(blocks: usize) -> usize {
    let small = blocks < Profile::Ordinary.blocks();
    let profile = if small {
        Profile::Small
    } else {
        Profile::Ordinary
    };
    profile.line_sources()
}

/// How well a block's sources arrive at an engine: 0 every one within the block's delay, 1 one not
/// measured, 2 one too late (or a stream it does not receive). A block with no source fits anywhere.
fn fit(block: &Line, p: &Presence) -> u8 {
    let of = |stream: &str| {
        let fit = p.fits.iter().find(|(s, _)| s == stream).map(|(_, f)| *f);
        match fit {
            Some(Fit::Within5) => 0,
            Some(Fit::Within10) if block.delay_ms >= 10 => 0,
            Some(Fit::Unknown) => 1,
            // Not received there: it is not known how it would arrive.
            None => 1,
            Some(Fit::Within10 | Fit::TooLate) => 2,
        }
    };
    block
        .routes
        .iter()
        .map(|r| of(&r.stream))
        .max()
        .unwrap_or(0)
}

fn streams(block: &Line) -> impl Iterator<Item = &str> {
    block.routes.iter().map(|r| r.stream.as_str())
}

/// How many of a block's sources an engine receives now.
fn received(block: &Line, p: &Presence) -> usize {
    let streams: BTreeSet<&str> = streams(block).collect();
    streams
        .iter()
        .filter(|s| p.fits.iter().any(|(f, _)| f == *s))
        .count()
}

fn rank_key(r: Rank) -> u8 {
    match r {
        Rank::Primary => 0,
        Rank::Secondary => 1,
        Rank::None => 2,
    }
}

/// The engines of the chain heard, in the order they are to take `block` (design 7a, CALL): those that
/// could send now before those that say they could not (no clock, no wired network); of these its
/// home first; then by its fit there (every source within its delay, before one not measured,
/// before one too late); then rank (primary, secondary, none); then how many of its sources the
/// engine receives, most first; then the chain's order; then the device ID.
pub fn fresh_order(doc: &Document, block: &Line, heard: &BTreeMap<Id, Presence>) -> Vec<Id> {
    let chain = &doc.chain.computers;
    let mut all: Vec<(usize, &Computer, &Presence)> = chain
        .iter()
        .enumerate()
        .filter_map(|(i, c)| Some((i, c, heard.get(&c.id)?)))
        .collect();
    all.sort_by_key(|(i, c, p)| {
        (
            p.cannot_send,
            c.id != block.home,
            fit(block, p),
            rank_key(c.rank),
            std::cmp::Reverse(received(block, p)),
            *i,
            c.id,
        )
    });
    all.into_iter().map(|(_, c, _)| c.id).collect()
}

/// Who sends each block, from the document, the engines heard (by their presence, this engine's
/// among them) and who is heard sending each block now. `fresh`: as at a Rebalance, with nothing
/// sticky.
pub fn place(
    doc: &Document,
    heard: &BTreeMap<Id, Presence>,
    sending: &BTreeMap<Id, BTreeSet<Id>>,
    fresh: bool,
) -> Placement {
    let mut load: BTreeMap<Id, Load> = BTreeMap::new();
    let mut out = Placement::default();
    let mut sources: BTreeMap<Id, BTreeSet<&str>> = BTreeMap::new();
    let blocks: Vec<&Line> = doc
        .block_order()
        .iter()
        .filter_map(|uid| doc.line(*uid))
        .collect();
    let orders: Vec<Vec<Id>> = blocks.iter().map(|b| fresh_order(doc, b, heard)).collect();
    let seat = |out: &mut Placement, load: &mut BTreeMap<Id, Load>, b: &Line, e: Id| {
        let l = load.entry(e).or_default();
        l.blocks += 1;
        l.channels += usize::from(b.channels);
        out.seats.insert(b.uid, e);
    };
    if !fresh {
        for (b, order) in blocks.iter().zip(&orders) {
            let Some(senders) = sending.get(&b.uid) else {
                continue;
            };
            let first = order.iter().find(|e| senders.contains(e));
            let room = |e: &&Id| has_room(&heard[*e], load.get(*e).copied().unwrap_or_default(), b);
            if let Some(e) = first.filter(room) {
                seat(&mut out, &mut load, b, *e);
                sources.entry(*e).or_default().extend(streams(b));
            }
        }
    }
    for (b, order) in blocks.iter().zip(&orders) {
        if out.seats.contains_key(&b.uid) {
            continue;
        }
        let room = |e: &Id| has_room(&heard[e], load.get(e).copied().unwrap_or_default(), b);
        let receives = |e: &Id| {
            let has = sources.get(e);
            let new: BTreeSet<&str> = streams(b)
                .filter(|s| !has.is_some_and(|h| h.contains(s)))
                .collect();
            new.len() + has.map_or(0, BTreeSet::len) <= most_sources(&heard[e])
        };
        let late = |e: &Id| arrives_too_late(b, &heard[e]);
        let mut able = order.iter().copied().filter(room);
        let first = able.clone().next();
        // Late is worse than without a source.
        let in_time = |e: &Id| !late(e) || first.as_ref().is_some_and(late);
        // One that cannot send is better than none, and than nothing else.
        let sends = |e: &Id| !heard[e].cannot_send || first.is_some_and(|f| heard[&f].cannot_send);
        if let Some(e) = able
            .find(|e| receives(e) && in_time(e) && sends(e))
            .or(first)
        {
            seat(&mut out, &mut load, b, e);
            sources.entry(e).or_default().extend(streams(b));
            continue;
        }
        let home = doc.chain.computers.iter().find(|c| c.id == b.home);
        let gone = home.map(|c| c.name.clone()).unwrap_or_default();
        // Not asked: whether it receives the block's sources. An engine subscribes to them once the
        // block is placed there, so nobody new would ever be able.
        let able = |e: &Id| has_room(&heard[e], Load::default(), b);
        let why = match order.iter().any(able) {
            true => Unseated::NoRoom { gone },
            false => Unseated::NoEngine { gone },
        };
        out.silent.push((b.uid, why));
    }
    for (b, order) in blocks.iter().zip(orders) {
        let seated = out.seats.get(&b.uid);
        let sends = |e: &Id| sending.get(&b.uid).is_some_and(|s| s.contains(e));
        let fits = |e: &Id| {
            let mut l = load.get(e).copied().unwrap_or_default();
            if seated == Some(e) {
                l.blocks -= 1;
                l.channels -= usize::from(b.channels);
            }
            has_room(&heard[e], l, b)
        };
        let order: Vec<Id> = order.into_iter().filter(|e| fits(e) || sends(e)).collect();
        out.order.insert(b.uid, order);
    }
    out
}

/// The blocks that move when a person has them rebalanced, each with the engine that is to send it
/// (None: nobody any more), from who sends them `now`. All, as [`place`] puts them with nothing
/// sticky; or, with `scope`, that one block, which nobody sends: onto the engine where it displaces
/// what is lowest in the order, and of that no more than it needs the room of, for itself and for its
/// sources. Nothing goes to an engine that could not send it.
pub fn moves(
    doc: &Document,
    heard: &BTreeMap<Id, Presence>,
    now: &Placement,
    scope: Option<Id>,
) -> BTreeMap<Id, Option<Id>> {
    let mut heard = heard.clone();
    heard.retain(|_, p| !p.cannot_send);
    let heard = &heard;
    if heard.is_empty() {
        return BTreeMap::new();
    }
    let Some(uid) = scope else {
        let fresh = place(doc, heard, &BTreeMap::new(), true);
        let all = doc.lines.iter().map(|b| (b.uid, fresh.seats.get(&b.uid)));
        let away = all.filter(|(b, to)| now.seats.get(b) != *to);
        return away.map(|(b, to)| (b, to.copied())).collect();
    };
    let order = doc.block_order();
    let at = |b: Id| order.iter().position(|o| *o == b);
    let (Some(b), None) = (doc.line(uid), now.seats.get(&uid)) else {
        return BTreeMap::new();
    };
    let over = |(k, e): (usize, Id)| {
        let p = &heard[&e];
        let mut load = Load::default();
        // What it sends, top first.
        let mut its: Vec<&Line> = order
            .iter()
            .filter(|o| now.seats.get(o) == Some(&e))
            .filter_map(|o| doc.line(*o))
            .collect();
        for l in &its {
            load.blocks += 1;
            load.channels += usize::from(l.channels);
        }
        let mut out = Vec::new();
        // One that carries more sources than an engine receives has its place all the same, alone.
        let receives = |its: &[&Line]| {
            let all: BTreeSet<&str> = its
                .iter()
                .flat_map(|l| streams(l))
                .chain(streams(b))
                .collect();
            all.len() <= most_sources(p) || its.is_empty()
        };
        while !has_room(p, load, b) || !receives(&its) {
            let last = its.pop().filter(|l| at(l.uid) > at(uid))?;
            load.blocks -= 1;
            load.channels -= usize::from(last.channels);
            out.push(last.uid);
        }
        let highest = out.last().and_then(|l| at(*l)).unwrap_or(usize::MAX);
        let late = arrives_too_late(b, p);
        Some(((late, std::cmp::Reverse(highest), out.len(), k), e, out))
    };
    let all = fresh_order(doc, b, heard).into_iter().enumerate();
    let best = all.filter_map(over).min_by_key(|(key, ..)| *key);
    best.map_or(BTreeMap::new(), |(_, e, out)| {
        let gone = out.into_iter().map(|b| (b, None));
        gone.chain([(uid, Some(e))]).collect()
    })
}

/// Whether a source of the block is known to arrive too late at an engine for the block's delay.
pub fn arrives_too_late(block: &Line, p: &Presence) -> bool {
    fit(block, p) == 2
}

#[cfg(test)]
mod tests;
