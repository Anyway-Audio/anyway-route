// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;

use super::*;
use crate::dante::document::tests::{computer, numbers, source};
use crate::dante::document::{Avoid, Kind, LineError, Most};
use crate::resolve::{on_line as line, Heard, LineGroup, OnLine, Stands};

/// An engine of the chain: its number, name, kind, rank and limits (0: the ordinary profile's).
#[derive(Clone, Copy)]
struct Engine {
    n: u8,
    name: &'static str,
    kind: Kind,
    rank: Rank,
    blocks: u16,
    channels: u16,
}

fn node(n: u8, name: &'static str) -> Engine {
    Engine {
        n,
        name,
        kind: Kind::Node,
        rank: Rank::None,
        blocks: 4,
        channels: 32,
    }
}

fn conductor(n: u8, name: &'static str, rank: Rank) -> Engine {
    Engine {
        n,
        name,
        kind: Kind::Conductor,
        rank,
        blocks: 0,
        channels: 0,
    }
}

impl Engine {
    fn computer(&self) -> Computer {
        Computer {
            id: computer(self.n),
            name: self.name.into(),
            kind: self.kind,
            rank: self.rank,
            max_blocks: self.blocks,
            max_channels: self.channels,
        }
    }

    fn presence(&self) -> Presence {
        Presence {
            id: computer(self.n),
            kind: self.kind,
            rank: self.rank,
            max_blocks: self.blocks,
            max_channels: self.channels,
            ..Presence::default()
        }
    }
}

fn nothing_there() -> Avoid<'static> {
    Avoid {
        groups: BTreeSet::new(),
        sessions: Vec::new(),
        name: &|_| None,
    }
}

/// A system whose chain is `engines`, in that order, made on the first.
fn system(engines: &[Engine]) -> Document {
    let mut random = numbers(11);
    let mut d = Document::new(computer(engines[0].n), "Studio A", &mut random);
    let chain = engines.iter().map(Engine::computer).collect();
    d.chain.computers = chain;
    d
}

/// A block of `channels` whose home is `home`, at the bottom of the order.
fn block(d: &mut Document, name: &str, channels: u16, home: &Engine) -> Id {
    let most = Most {
        audio: 0,
        sources: 0,
        lines: 16,
        bytes: 0,
        blocks: 16,
        channels: 128,
    };
    let mut random = numbers(u64::from(d.last_number) + 3);
    let at = Ipv4Addr::new(192, 0, 2, home.n);
    let c = home.computer();
    let uid = d.add_block(
        c.id,
        at,
        name,
        channels,
        &c,
        most,
        &nothing_there(),
        &mut random,
    );
    uid.unwrap()
}

fn heard(engines: &[&Engine]) -> BTreeMap<Id, Presence> {
    engines
        .iter()
        .map(|e| (computer(e.n), e.presence()))
        .collect()
}

fn sent(by: &[(Id, &Engine)]) -> BTreeMap<Id, BTreeSet<Id>> {
    let mut out: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
    for (b, e) in by {
        out.entry(*b).or_default().insert(computer(e.n));
    }
    out
}

fn seat(p: &Placement, b: Id) -> Option<Id> {
    p.seats.get(&b).copied()
}

/// What each engine holds, against its limits.
fn within_limits(d: &Document, p: &Placement, all: &BTreeMap<Id, Presence>) {
    for (id, presence) in all {
        let mine = p.seats.iter().filter(|(_, e)| *e == id);
        let (n, ch) = mine.fold((0, 0), |(n, ch), (b, _)| {
            (n + 1, ch + usize::from(d.line(*b).unwrap().channels))
        });
        let (most, most_ch) = super::limits(presence);
        assert!(
            n <= most && ch <= most_ch,
            "{id:?}: {n} of {most}, {ch} of {most_ch}"
        );
    }
}

#[test]
fn two_blocks_on_two_nodes_each_sent_by_its_home() {
    let (a, b) = (node(2, "Pi 2"), node(3, "Pi 3"));
    let mut d = system(&[a, b]);
    let stage = block(&mut d, "Stage amps", 2, &a);
    let foyer = block(&mut d, "Foyer", 2, &b);
    let all = heard(&[&a, &b]);
    // Nobody sends yet: each to its home.
    let p = place(&d, &all, &BTreeMap::new(), false);
    assert_eq!(seat(&p, stage), Some(computer(2)));
    assert_eq!(seat(&p, foyer), Some(computer(3)));
    assert!(p.silent.is_empty());
    assert_eq!(p.order[&stage], [computer(2), computer(3)]);
    assert_eq!(p.order[&foyer], [computer(3), computer(2)]);
    // And so while they send.
    let sending = sent(&[(stage, &a), (foyer, &b)]);
    assert_eq!(place(&d, &all, &sending, false), p);
}

#[test]
fn a_conductor_drops_with_no_secondary_and_its_blocks_go_to_the_nodes_in_priority_order() {
    let rack = conductor(1, "Rack PC", Rank::Primary);
    let (a, b) = (node(2, "Pi 2"), node(3, "Pi 3"));
    let mut d = system(&[rack, a, b]);
    let on_a = block(&mut d, "Stage amps", 8, &a);
    let on_b = block(&mut d, "Foyer", 8, &b);
    let mut rack_blocks: Vec<Id> = (1..=6)
        .map(|n| block(&mut d, &format!("Zone {n}"), 8, &rack))
        .collect();
    let mut sending = sent(&[(on_a, &a), (on_b, &b)]);
    for z in &rack_blocks {
        sending.entry(*z).or_default().insert(computer(1));
    }
    let with_rack = heard(&[&rack, &a, &b]);
    let p = place(&d, &with_rack, &sending, false);
    assert!(rack_blocks
        .iter()
        .all(|z| seat(&p, *z) == Some(computer(1))));
    // The rack is gone: its six go three to each node, the first in the chain first.
    for z in &rack_blocks {
        sending.remove(z);
    }
    let nodes = heard(&[&a, &b]);
    let p = place(&d, &nodes, &sending, false);
    let on = |e: u8| {
        rack_blocks
            .iter()
            .filter(|z| seat(&p, **z) == Some(computer(e)))
            .count()
    };
    assert_eq!((on(2), on(3)), (3, 3));
    assert_eq!(seat(&p, rack_blocks[0]), Some(computer(2)));
    assert_eq!(seat(&p, rack_blocks[5]), Some(computer(3)));
    assert!(p.silent.is_empty());
    within_limits(&d, &p, &nodes);
    // With eight on the rack, the bottom two are silent for want of room, in that order.
    rack_blocks.push(block(&mut d, "Zone 7", 8, &rack));
    rack_blocks.push(block(&mut d, "Zone 8", 8, &rack));
    let p = place(&d, &nodes, &sending, false);
    let gone = || "Rack PC".to_string();
    assert_eq!(
        p.silent,
        [
            (rack_blocks[6], Unseated::NoRoom { gone: gone() }),
            (rack_blocks[7], Unseated::NoRoom { gone: gone() })
        ]
    );
    within_limits(&d, &p, &nodes);
    // A person moves Zone 8 to the top: Zone 6 is the one silent at the bottom now, with Zone 7.
    let mut order = d.block_order();
    order.retain(|b| *b != rack_blocks[7]);
    order.insert(0, rack_blocks[7]);
    d.set_order(computer(2), &order).unwrap();
    let p = place(&d, &nodes, &sending, false);
    let silent: Vec<Id> = p.silent.iter().map(|s| s.0).collect();
    assert_eq!(silent, [rack_blocks[5], rack_blocks[6]]);
}

#[test]
fn with_nobody_heard_a_block_has_no_engine() {
    let a = node(2, "Pi 2");
    let mut d = system(&[a]);
    let stage = block(&mut d, "Stage amps", 2, &a);
    let p = place(&d, &BTreeMap::new(), &BTreeMap::new(), false);
    let gone = "Pi 2".to_string();
    assert_eq!(p.silent, [(stage, Unseated::NoEngine { gone })]);
    assert!(p.order[&stage].is_empty());
}

/// An engine that is heard and could not carry the block even with nothing else to send is no
/// engine for it: that is not a want of room.
#[test]
fn an_engine_too_small_for_a_block_is_no_engine_for_it() {
    let pi_1 = node(1, "Pi 1");
    let small = Engine {
        channels: 4,
        ..node(2, "Pi 2")
    };
    let mut d = system(&[pi_1, small]);
    let wide = block(&mut d, "Wide", 8, &pi_1);
    let p = place(&d, &heard(&[&small]), &BTreeMap::new(), false);
    let gone = "Pi 1".to_string();
    assert_eq!(p.silent, [(wide, Unseated::NoEngine { gone })]);
    assert_eq!(p.order[&wide], []);
}

/// Fits as a presence tells them.
fn fits(e: &Engine, of: &[(&str, Fit)]) -> Presence {
    let fits = of.iter().map(|(s, f)| (s.to_string(), *f)).collect();
    Presence {
        fits,
        ..e.presence()
    }
}

fn routed(d: &mut Document, b: Id, streams: &[&str]) {
    for (c, s) in (1..).zip(streams) {
        d.set_route(computer(2), b, c, Some(source(s, 1)), 32)
            .unwrap();
    }
}

/// A small node receives four sources: the third block goes to the other one, though it is later in
/// the order; and the fifth of the sources of one block alone does not leave the block silent.
#[test]
fn a_block_goes_where_there_is_room_for_its_sources() {
    let (gone, a, b) = (node(1, "Pi 1"), node(2, "Pi 2"), node(3, "Pi 3"));
    let mut d = system(&[gone, a, b]);
    let mut zones = Vec::new();
    for (n, two) in [["A", "B"], ["C", "D"], ["E", "F"], ["A", "D"]]
        .iter()
        .enumerate()
    {
        let z = block(&mut d, &format!("Zone {n}"), 2, &gone);
        routed(&mut d, z, two);
        zones.push(z);
    }
    let p = place(&d, &heard(&[&a, &b]), &BTreeMap::new(), false);
    let by: Vec<_> = zones.iter().map(|z| seat(&p, *z).unwrap()).collect();
    assert_eq!(by, [computer(2), computer(2), computer(3), computer(2)]);
    let wide = block(&mut d, "Wide", 8, &gone);
    routed(&mut d, wide, &["G", "H", "I", "J", "K"]);
    let p = place(&d, &heard(&[&a, &b]), &BTreeMap::new(), false);
    assert_eq!(seat(&p, wide), Some(computer(2)));
}

#[test]
fn a_node_that_receives_the_sources_and_fits_the_delay_is_preferred() {
    let (gone, a, b, c) = (
        node(1, "Pi 1"),
        node(2, "Pi 2"),
        node(3, "Pi 3"),
        node(4, "Pi 4"),
    );
    let mut d = system(&[gone, a, b, c]);
    let stage = block(&mut d, "Stage amps", 2, &gone);
    routed(&mut d, stage, &["Desk", "Vox"]);
    // Pi 2 is first in the chain and receives neither; Pi 3 one of them; Pi 4 both, in time.
    let mut all = heard(&[&a]);
    all.insert(computer(3), fits(&b, &[("Desk", Fit::Within5)]));
    let both = [("Desk", Fit::Within5), ("Vox", Fit::Within5)];
    all.insert(computer(4), fits(&c, &both));
    let p = place(&d, &all, &BTreeMap::new(), false);
    assert_eq!(seat(&p, stage), Some(computer(4)));
    assert_eq!(p.order[&stage], [computer(4), computer(3), computer(2)]);
    // Not measured, it ranks with the one that does not receive them, by how many it receives.
    let unknown = [("Desk", Fit::Unknown), ("Vox", Fit::Unknown)];
    all.insert(computer(4), fits(&c, &unknown));
    let p = place(&d, &all, &BTreeMap::new(), false);
    assert_eq!(p.order[&stage], [computer(4), computer(3), computer(2)]);
    // Within 10 ms fits a block of 10 ms, and not one of 5.
    let ten = [("Desk", Fit::Within10), ("Vox", Fit::Within10)];
    all.insert(computer(4), fits(&c, &ten));
    let p = place(&d, &all, &BTreeMap::new(), false);
    assert_eq!(p.order[&stage][2], computer(4));
    d.set_block_delay(computer(2), stage, 10).unwrap();
    let p = place(&d, &all, &BTreeMap::new(), false);
    assert_eq!(p.order[&stage][0], computer(4));
}

#[test]
fn a_too_late_engine_is_used_only_when_no_other_has_room() {
    let (gone, a, b) = (node(1, "Pi 1"), node(2, "Pi 2"), node(3, "Pi 3"));
    let mut d = system(&[gone, a, b]);
    let stage = block(&mut d, "Stage amps", 8, &gone);
    routed(&mut d, stage, &["Desk"]);
    let mut all = heard(&[&b]);
    all.insert(computer(2), fits(&a, &[("Desk", Fit::TooLate)]));
    let p = place(&d, &all, &BTreeMap::new(), false);
    assert_eq!(seat(&p, stage), Some(computer(3)));
    // Pi 3 is full with four of its own that it sends.
    let own: Vec<Id> = (1..=4)
        .map(|n| block(&mut d, &format!("Pi 3 zone {n}"), 8, &b))
        .collect();
    let sending = sent(&own.iter().map(|z| (*z, &b)).collect::<Vec<_>>());
    let p = place(&d, &all, &sending, false);
    assert_eq!(seat(&p, stage), Some(computer(2)));
    assert!(own.iter().all(|z| seat(&p, *z) == Some(computer(3))));
}

#[test]
fn a_sent_block_stays_where_it_is_while_its_engine_is_heard() {
    let (a, b) = (node(2, "Pi 2"), node(3, "Pi 3"));
    let mut d = system(&[a, b]);
    let stage = block(&mut d, "Stage amps", 2, &a);
    // The home was away, Pi 3 took it; the home is back and heard: Pi 3 keeps it.
    let sending = sent(&[(stage, &b)]);
    let p = place(&d, &heard(&[&a, &b]), &sending, false);
    assert_eq!(seat(&p, stage), Some(computer(3)));
    // Fresh (Rebalance), the home has it.
    let p = place(&d, &heard(&[&a, &b]), &sending, true);
    assert_eq!(seat(&p, stage), Some(computer(2)));
}

#[test]
fn a_conductor_added_to_the_chain_takes_nothing_while_the_home_sends() {
    let a = node(2, "Pi 2");
    let rack = conductor(1, "Rack PC", Rank::Primary);
    let mut d = system(&[a]);
    let stage = block(&mut d, "Stage amps", 2, &a);
    let sending = sent(&[(stage, &a)]);
    d.chain.computers.insert(0, rack.computer());
    let p = place(&d, &heard(&[&rack, &a]), &sending, false);
    assert_eq!(seat(&p, stage), Some(computer(2)));
    assert_eq!(p.order[&stage], [computer(2), computer(1)]);
}

#[test]
fn a_home_that_comes_back_while_the_backup_sends_waits() {
    let (a, b) = (node(2, "Pi 2"), node(3, "Pi 3"));
    let mut d = system(&[a, b]);
    let stage = block(&mut d, "Stage amps", 2, &a);
    let sending = sent(&[(stage, &b)]);
    let p = place(&d, &heard(&[&a, &b]), &sending, false);
    assert_eq!(seat(&p, stage), Some(computer(3)));
    // The home is first in the order: it is the backup now, and opens nothing while Pi 3 sends.
    assert_eq!(p.order[&stage], [computer(2), computer(3)]);
    let ours = [Ipv4Addr::new(192, 0, 2, 2)];
    let g = group(&ours, &p, stage, computer(2), Stands::Waits, 60_000);
    assert_eq!(line(g, &copy_from(&[3])), OnLine::Standby(at(3)));
}

#[test]
fn a_joining_engine_with_room_takes_a_silent_block() {
    let (a, b) = (node(2, "Pi 2"), node(3, "Pi 3"));
    let mut d = system(&[a, b]);
    let zones: Vec<Id> = (1..=5)
        .map(|n| block(&mut d, &format!("Zone {n}"), 2, &a))
        .collect();
    let sending = sent(&zones[..4].iter().map(|z| (*z, &a)).collect::<Vec<_>>());
    let p = place(&d, &heard(&[&a]), &sending, false);
    assert_eq!(p.silent.len(), 1);
    assert!(matches!(p.silent[0], (z, Unseated::NoRoom { .. }) if z == zones[4]));
    let p = place(&d, &heard(&[&a, &b]), &sending, false);
    assert_eq!(seat(&p, zones[4]), Some(computer(3)));
    assert!(zones[..4].iter().all(|z| seat(&p, *z) == Some(computer(2))));
}

#[test]
fn of_two_conductors_the_primary_is_first() {
    let gone = node(9, "Pi 9");
    let second = conductor(1, "Rack PC", Rank::Secondary);
    let first = conductor(2, "Desk PC", Rank::Primary);
    let (a, b) = (node(3, "Pi 3"), node(4, "Pi 4"));
    let mut d = system(&[gone, second, a, first, b]);
    let stage = block(&mut d, "Stage amps", 2, &gone);
    let p = place(
        &d,
        &heard(&[&second, &a, &first, &b]),
        &BTreeMap::new(),
        false,
    );
    assert_eq!(seat(&p, stage), Some(computer(2)));
    // The chain's order otherwise.
    let ids = [2, 1, 3, 4].map(computer);
    assert_eq!(p.order[&stage], ids);
}

/// A small random number generator, for the orders the maps are built in.
fn shuffle<T>(all: &mut [T], random: &mut dyn FnMut() -> u64) {
    for i in (1..all.len()).rev() {
        all.swap(i, (random() % (i as u64 + 1)) as usize);
    }
}

#[test]
fn every_engine_computes_the_same_placement_from_the_same_inputs() {
    for seed in 0..200 {
        let mut random = numbers(seed + 1);
        let engines = [
            conductor(1, "Rack PC", Rank::Primary),
            conductor(2, "Desk PC", Rank::Secondary),
            node(3, "Pi 3"),
            node(4, "Pi 4"),
            node(5, "Pi 5"),
        ];
        let mut d = system(&engines);
        let mut blocks = Vec::new();
        let streams = ["Desk", "Vox", "Band", "Click"];
        for n in 0..(random() % 12 + 1) {
            let home = &engines[(random() % 5) as usize];
            let size = [1, 2, 4, 8][(random() % 4) as usize];
            let b = block(&mut d, &format!("Zone {n}"), size, home);
            let s = streams[(random() % 4) as usize];
            routed(&mut d, b, &[s]);
            blocks.push(b);
        }
        let fit = [Fit::Unknown, Fit::Within5, Fit::Within10, Fit::TooLate];
        let mut presences: Vec<(Id, Presence)> = Vec::new();
        for e in &engines {
            if random().is_multiple_of(4) {
                continue;
            }
            let mut of: Vec<(&str, Fit)> = Vec::new();
            for s in streams {
                if random().is_multiple_of(2) {
                    of.push((s, fit[(random() % 4) as usize]));
                }
            }
            presences.push((computer(e.n), fits(e, &of)));
        }
        let mut sending: Vec<(Id, Id)> = Vec::new();
        for b in &blocks {
            for (id, _) in &presences {
                if random().is_multiple_of(5) {
                    sending.push((*b, *id));
                }
            }
        }
        let fresh = random().is_multiple_of(3);
        let mut first: Option<Placement> = None;
        for _engine in 0..5 {
            shuffle(&mut presences, &mut random);
            shuffle(&mut sending, &mut random);
            let all: BTreeMap<Id, Presence> = presences.iter().cloned().collect();
            let mut by: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
            for (b, e) in &sending {
                by.entry(*b).or_default().insert(*e);
            }
            let p = place(&d, &all, &by, fresh);
            within_limits(&d, &p, &all);
            assert_eq!(p.seats.len() + p.silent.len(), blocks.len(), "seed {seed}");
            match &first {
                None => first = Some(p),
                Some(f) => assert_eq!(f, &p, "seed {seed}"),
            }
        }
    }
}

fn at(n: u8) -> Ipv4Addr {
    Ipv4Addr::new(192, 0, 2, n)
}

/// The block's own packets, heard from these hosts.
fn copy_from(hosts: &[u8]) -> Vec<Heard> {
    hosts
        .iter()
        .map(|n| Heard {
            from: at(*n),
            packets: 100,
            ssrc: SSRC,
            sequence: 1,
            timestamp: 48,
        })
        .collect()
}

const SSRC: u32 = 77;

/// The group of block `b` on engine `me` (at 192.0.2.`me`'s last byte), as the core would give it
/// from placement `p`, nobody else heard for `quiet_ms`.
fn group<'a>(
    ours: &'a [Ipv4Addr],
    p: &'a Placement,
    b: Id,
    me: Id,
    stands: Stands,
    quiet_ms: u64,
) -> LineGroup<'a> {
    let order = &p.order[&b];
    LineGroup {
        ours,
        ssrc: SSRC,
        stands,
        seated: p.seats.get(&b) == Some(&me),
        place: order.iter().position(|e| *e == me),
        yield_until: None,
        alone: false,
        settled: true,
        now_ms: 100_000,
        quiet_ms: Some(quiet_ms),
        place_of: Box::leak(Box::new(move |a: Ipv4Addr| {
            order.iter().position(|e| e.0[0] == a.octets()[3])
        })),
    }
}

#[test]
fn two_halves_each_seat_what_they_cannot_hear_and_agree_after_healing() {
    let engines = [
        conductor(1, "Rack PC", Rank::Primary),
        node(2, "Pi 2"),
        node(3, "Pi 3"),
        node(4, "Pi 4"),
        node(5, "Pi 5"),
    ];
    let mut d = system(&engines);
    let homes = [0, 1, 1, 2, 3, 4, 0];
    let blocks: Vec<Id> = homes
        .iter()
        .enumerate()
        .map(|(n, h)| block(&mut d, &format!("Zone {n}"), 4, &engines[*h]))
        .collect();
    let (left, right) = (&engines[..3], &engines[3..]);
    let half = |side: &[Engine]| side.iter().map(|e| (computer(e.n), e.presence())).collect();
    // Before: each block on its home.
    let all: BTreeMap<Id, Presence> = half(&engines);
    let before = place(&d, &all, &BTreeMap::new(), false);
    let mut sending: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
    for (b, e) in &before.seats {
        sending.entry(*b).or_default().insert(*e);
    }
    // Apart: each half seats every block once within itself, from what it sends.
    let mut both: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
    for side in [left, right] {
        let heard: BTreeMap<Id, Presence> = half(side);
        let theirs: BTreeMap<Id, BTreeSet<Id>> = sending
            .iter()
            .map(|(b, s)| {
                (
                    *b,
                    s.iter()
                        .filter(|e| heard.contains_key(e))
                        .copied()
                        .collect(),
                )
            })
            .collect();
        let p = place(&d, &heard, &theirs, false);
        assert_eq!(p.seats.len() + p.silent.len(), blocks.len());
        assert!(p.seats.values().all(|e| heard.contains_key(e)));
        within_limits(&d, &p, &heard);
        for (b, e) in &p.seats {
            both.entry(*b).or_default().insert(*e);
        }
    }
    // Some blocks have a sender on each side now.
    assert!(both.values().any(|s| s.len() == 2));
    // Healed, with the joined document: every engine computes one placement.
    let p = place(&d, &all, &both, false);
    within_limits(&d, &p, &all);
    // And of two copies, the later in the order stops at once, the earlier goes on.
    for (b, senders) in both.iter().filter(|(_, s)| s.len() == 2) {
        let mut left_on = 0;
        for me in senders {
            let ours = [at(me.0[0])];
            let other: Vec<u8> = senders
                .iter()
                .filter(|e| *e != me)
                .map(|e| e.0[0])
                .collect();
            let g = group(&ours, &p, *b, *me, Stands::Settled(0), 0);
            match line(g, &copy_from(&other)) {
                OnLine::Standby(_) => {}
                _ => {
                    left_on += 1;
                    assert_eq!(seat(&p, *b), Some(*me));
                }
            }
        }
        assert_eq!(left_on, 1, "one sender of {b:?}");
    }
    // Nothing moves for the join alone once each has one sender.
    let mut after: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
    for (b, e) in &p.seats {
        after.entry(*b).or_default().insert(*e);
    }
    assert_eq!(place(&d, &all, &after, false), p);
}

#[test]
fn an_engine_that_is_home_of_a_block_cannot_leave_the_chain() {
    let (a, b) = (node(2, "Pi 2"), node(3, "Pi 3"));
    let mut d = system(&[a, b]);
    block(&mut d, "Stage amps", 2, &a);
    let was = d.clone();
    let refused = d.set_chain(computer(3), vec![b.computer()]);
    assert_eq!(
        refused,
        Err(LineError::HomeOfBlocks(vec!["Stage amps".into()]))
    );
    assert_eq!(d, was, "nothing changed");
    // Up to 16, with ranks.
    let rack = conductor(1, "Rack PC", Rank::Primary);
    let chain = vec![rack.computer(), a.computer(), b.computer()];
    assert_eq!(d.set_chain(computer(3), chain), Ok(true));
}

#[test]
fn the_only_engine_that_can_carry_a_block_cannot_leave() {
    let (a, b) = (node(2, "Pi 2"), node(3, "Pi 3"));
    let gone = node(9, "Pi 9");
    let mut d = system(&[gone, a, b]);
    let stage = block(&mut d, "Stage amps", 8, &gone);
    // Its home has left the chain (a document from apart); Pi 3 alone takes 8 channels.
    d.chain.computers.remove(0);
    d.chain.computers[0].max_channels = 4;
    let was = d.clone();
    let refused = d.set_chain(computer(2), vec![d.chain.computers[0].clone()]);
    assert_eq!(
        refused,
        Err(LineError::OnlyCarrier(vec!["Stage amps".into()]))
    );
    assert_eq!(d, was);
    assert_eq!(d.line(stage).unwrap().home, computer(9));
    let words = LineError::OnlyCarrier(vec!["Stage amps".into()]).to_string();
    assert_eq!(
        words,
        "it is the only engine that can carry Stage amps: add another first"
    );
}

/// The review of Task 8a (A): the block that a person drags up gets room for its sources too, or
/// nothing goes silent for it.
#[test]
fn a_block_dragged_over_another_gets_its_sources_too() {
    let a = node(1, "Pi 1");
    let mut d = system(&[a, node(2, "Pi 2")]);
    let zones: Vec<Id> = (0..5)
        .map(|n| block(&mut d, &format!("Zone {n}"), 2, &a))
        .collect();
    // The last two that play share their sources with the first two; the silent one has another.
    for (z, two) in zones
        .iter()
        .zip([["A", "B"], ["C", "D"], ["A", "B"], ["C", "D"]])
    {
        routed(&mut d, *z, &two);
    }
    routed(&mut d, zones[4], &["E"]);
    let all = heard(&[&a]);
    let sending = sent(&zones[..4].iter().map(|z| (*z, &a)).collect::<Vec<_>>());
    let now = place(&d, &all, &sending, false);
    assert_eq!(seat(&now, zones[4]), None);
    let drag = |d: &mut Document, to: usize| {
        let mut order = zones.clone();
        order.rotate_right(1);
        order[..=to].rotate_left(1);
        d.set_order(computer(1), &order).unwrap();
        moves(d, &all, &now, Some(zones[4]))
    };
    // To the top: C and D are left out with both blocks that have them.
    let gone = |b: usize| (zones[b], None);
    let moved = drag(&mut d, 0);
    let want = [gone(1), gone(2), gone(3), (zones[4], Some(computer(1)))];
    assert_eq!(moved, want.into_iter().collect());
    // Above the last alone, the sources of those that stay leave no room: nothing moves.
    assert_eq!(drag(&mut d, 3), BTreeMap::new());
}

/// The review of Task 8a (B): a press gives no block to an engine that could not send it.
#[test]
fn no_block_is_moved_to_an_engine_that_cannot_send() {
    let (a, b) = (node(1, "Pi 1"), node(2, "Pi 2"));
    let mut d = system(&[a, b]);
    let z = block(&mut d, "Stage amps", 2, &a);
    let mut all = heard(&[&a, &b]);
    let now = place(&d, &all, &sent(&[(z, &b)]), false);
    assert_eq!(moves(&d, &all, &now, None)[&z], Some(computer(1)));
    all.get_mut(&computer(1)).unwrap().cannot_send = true;
    assert_eq!(moves(&d, &all, &now, None), BTreeMap::new());
    all.get_mut(&computer(2)).unwrap().cannot_send = true;
    assert_eq!(moves(&d, &all, &now, None), BTreeMap::new());
}

/// The review of Task 8a (D): with room for the sources, and too late, is no better.
#[test]
fn an_engine_in_time_without_room_for_the_sources_comes_before_a_late_one() {
    let (gone, a, b) = (node(1, "Pi 1"), node(2, "Pi 2"), node(3, "Pi 3"));
    let mut d = system(&[gone, a, b]);
    let full = block(&mut d, "Full", 4, &a);
    routed(&mut d, full, &["A", "B", "C", "D"]);
    let z = block(&mut d, "Stage amps", 2, &gone);
    routed(&mut d, z, &["E"]);
    let mut all = heard(&[&a]);
    all.insert(computer(3), fits(&b, &[("E", Fit::TooLate)]));
    let p = place(&d, &all, &BTreeMap::new(), false);
    assert_eq!(seat(&p, z), Some(computer(2)));
}
