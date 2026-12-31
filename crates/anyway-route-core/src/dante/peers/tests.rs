// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use std::net::{Ipv4Addr, SocketAddr};

use super::*;
use crate::dante::document::tests::{computer, doc, own, source};
use crate::dante::document::Computer;

fn at(n: u8) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::new(192, 0, 2, n), 65000))
}

/// A document of two blocks whose chain is computers 1, 2 and 3.
fn chain_of_three() -> Document {
    let mut d = doc(2);
    for n in [2, 3] {
        d.chain.computers.push(Computer {
            id: computer(n),
            name: format!("Pi {n}"),
            ..Computer::default()
        });
    }
    d
}

fn seen(digest: u64) -> Presence {
    Presence {
        digest,
        ..Presence::default()
    }
}

#[test]
fn fit_of_cuts_at_5_and_10_ms_with_the_dante_latency() {
    assert_eq!(fit_of(0), Fit::Unknown);
    assert_eq!(fit_of(1), Fit::Within5);
    assert_eq!(fit_of(3), Fit::Within5);
    assert_eq!(fit_of(4), Fit::Within10);
    assert_eq!(fit_of(8), Fit::Within10);
    assert_eq!(fit_of(9), Fit::TooLate);
    assert_eq!(fit_of(u16::MAX), Fit::TooLate);
}

#[test]
fn peer_steps_read_each_found_chain_engine_once_a_second() {
    let d = chain_of_three();
    // Computer 4 is found, and is not of the chain; this engine is not its own peer.
    let mut peers: Vec<Peer> = [1, 2, 3, 4].map(|n| Peer::new(computer(n), at(n))).into();
    let reads = |peers: &[Peer], t| peer_steps(&d, own(), peers, t);
    let first = reads(&peers, 0);
    assert_eq!(
        first,
        [
            PeerStep::Read(computer(2), at(2)),
            PeerStep::Read(computer(3), at(3))
        ]
    );
    peers.iter_mut().for_each(|p| p.tried_ms = Some(0));
    assert!(reads(&peers, 999).is_empty());
    assert_eq!(reads(&peers, PEER_READ_MS), first);
    // Not found by DNS-SD: not read.
    assert_eq!(
        reads(&peers[2..], 5_000),
        [PeerStep::Read(computer(3), at(3))]
    );
}

#[test]
fn peer_steps_pull_when_digests_differ_and_push_only_after_joining() {
    let d = chain_of_three();
    let ours = d.digest();
    let mut p = Peer::new(computer(2), at(2));
    p.tried_ms = Some(0);
    let steps = |p: &Peer| peer_steps(&d, own(), std::slice::from_ref(p), 10);
    p.seen = Some(seen(77));
    assert!(steps(&p).is_empty(), "read before the last pull or push");
    p.fresh = true;
    assert_eq!(steps(&p), [PeerStep::Pull(computer(2), at(2))]);
    p.joined = Some(77);
    assert_eq!(steps(&p), [PeerStep::Push(computer(2), at(2))]);
    p.refused = Some(77);
    assert!(steps(&p).is_empty(), "refused");
    p.seen = Some(seen(0));
    assert_eq!(
        steps(&p),
        [PeerStep::Push(computer(2), at(2))],
        "it holds none"
    );
    p.seen = Some(seen(ours));
    assert!(steps(&p).is_empty(), "the same");
}

#[test]
fn a_held_document_is_tried_again_after_a_wait_that_doubles_or_at_once_when_ours_changes() {
    let d = chain_of_three();
    let ours = d.digest();
    let mut p = Peer::new(computer(2), at(2));
    (p.tried_ms, p.seen, p.fresh) = (Some(0), Some(seen(77)), true);
    let steps = |p: &Peer, t| peer_steps(&d, own(), std::slice::from_ref(p), t);
    let pull = [PeerStep::Pull(computer(2), at(2))];
    p.tried_ms = Some(u64::MAX / 2);
    p.hold(77, ours, 0, HeldBy::NotSaved);
    assert_eq!(p.held.unwrap().wait_ms, PEER_GONE_MS);
    assert!(steps(&p, PEER_GONE_MS - 1).is_empty(), "held");
    assert_eq!(steps(&p, PEER_GONE_MS), pull, "the wait is over");
    // Refused again: twice as long, and never past the most.
    p.hold(77, ours, PEER_GONE_MS, HeldBy::NotSaved);
    assert_eq!(p.held.unwrap().wait_ms, 2 * PEER_GONE_MS);
    assert!(steps(&p, 3 * PEER_GONE_MS - 1).is_empty());
    for _ in 0..8 {
        p.hold(77, ours, 0, HeldBy::NotSaved);
    }
    assert_eq!(p.held.unwrap().wait_ms, PEER_WAIT_MAX_MS);
    // Our own document or theirs changed: at once.
    p.held = p.held.map(|h| Held { ours: 1, ..h });
    assert_eq!(steps(&p, 0), pull);
    p.hold(78, ours, 0, HeldBy::Other);
    assert_eq!(steps(&p, 0), pull);
}

/// An engine of the simulation: its document and its peers.
struct E {
    d: Document,
    peers: Vec<Peer>,
}

fn presence(d: &Document) -> Presence {
    seen(d.digest())
}

/// Carries out every step due on every engine at `t`, each against the others as they are then.
fn round(all: &mut [E], t: u64) -> Vec<PeerStep> {
    let mut done = Vec::new();
    for i in 0..all.len() {
        let me = all[i].d.own_id.unwrap();
        for step in peer_steps(&all[i].d, me, &all[i].peers, t) {
            done.push(step);
            let (PeerStep::Read(id, _) | PeerStep::Pull(id, _) | PeerStep::Push(id, _)) = step;
            let j = all.iter().position(|e| e.d.own_id == Some(id)).unwrap();
            let theirs = all[j].d.clone();
            let p = all[i].peers.iter_mut().find(|p| p.id == id).unwrap();
            match step {
                PeerStep::Read(..) => {
                    p.tried_ms = Some(t);
                    (p.seen, p.read_ms, p.fresh) = (Some(presence(&theirs)), Some(t), true);
                    if theirs.digest() == all[i].d.digest() {
                        all[i].peers.iter_mut().find(|p| p.id == id).unwrap().joined =
                            Some(theirs.digest());
                    }
                }
                PeerStep::Pull(..) => {
                    p.fresh = false;
                    p.joined = Some(theirs.digest());
                    all[i].d = all[i].d.merge(&theirs).unwrap();
                }
                PeerStep::Push(..) => {
                    p.fresh = false;
                    let mine = all[i].d.clone();
                    all[j].d = all[j].d.merge(&mine).unwrap();
                }
            }
        }
    }
    done
}

#[test]
fn passing_ends_when_all_digests_agree() {
    let base = chain_of_three();
    let uid = |d: &Document, k: usize| d.lines[k].uid;
    let mut all: Vec<E> = (1..=3)
        .map(|n| {
            let mut d = base.clone();
            d.own_id = Some(computer(n));
            let peers = (1..=3).map(|m| Peer::new(computer(m), at(m))).collect();
            E { d, peers }
        })
        .collect();
    // Changed apart: each engine routes block 1 its own way, and engine 3 block 2 too.
    for (k, e) in all.iter_mut().enumerate() {
        let by = computer(k as u8 + 1);
        let one = uid(&e.d, 0);
        let s = format!("Desk {k}");
        e.d.set_route(by, one, 1, Some(source(&s, 1)), 32).unwrap();
    }
    let two = uid(&all[2].d, 1);
    all[2]
        .d
        .set_route(computer(3), two, 2, Some(source("Vox", 1)), 32)
        .unwrap();
    let mut t = 0;
    let mut last = Vec::new();
    for _ in 0..10 {
        last = round(&mut all, t);
        t += PEER_READ_MS;
    }
    let digests: Vec<u64> = all.iter().map(|e| e.d.digest()).collect();
    assert!(digests.iter().all(|d| *d == digests[0]), "{digests:?}");
    assert!(
        last.iter().all(|s| matches!(s, PeerStep::Read(..))),
        "{last:?}"
    );
    assert_eq!(last.len(), 6);
    let plays = |e: &E| e.d.lines[0].routes[0].stream.clone();
    assert_eq!(plays(&all[0]), plays(&all[2]));
    assert_eq!(all[0].d.kept_lines.len(), 2, "the others' versions wait");
}
