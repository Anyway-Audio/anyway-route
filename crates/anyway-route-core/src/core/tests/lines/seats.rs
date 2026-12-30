// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The placement on several engines at once, with their runners: which of them sends each block when
//! one goes or comes back, how long nobody does, and what is said where nobody can.

use super::peers::Net;
use super::*;
use crate::core::lines::Carrier;
use crate::dante::document::Rank;
use crate::dante::peers::{PEER_GONE_MS, PEER_READ_MS, PEER_SETTLE_MS};
use crate::profile::Profile;

/// The longest a block is silent when its sender's power is cut: its presence is gone, seen at the
/// next read, and the group is heard to be empty.
const FAILOVER_MS: u64 = PEER_GONE_MS + PEER_READ_MS + 600;

fn group_of(n: &Net, i: usize, b: Id) -> Ipv4Addr {
    let doc = n.cores[i].lines().unwrap().document.unwrap();
    doc.line(b).unwrap().group
}

fn senders(n: &Net, i: usize, b: Id) -> Vec<usize> {
    n.senders(group_of(n, i, b))
}

/// `n` engines that play, those of `small` with the small profile, in one chain.
fn net(tag: &str, engines: u8, small: &[usize]) -> Net {
    let mut n = Net::new(tag, engines);
    for i in small {
        n.cores[*i].patch.profile = Profile::Small;
    }
    n.play();
    n
}

/// `count` blocks whose home is engine `home`, made on the first engine.
fn blocks(n: &mut Net, home: usize, count: usize) -> Vec<Id> {
    let (now, id) = (n.now, n.id(home));
    let name = |k| format!("Zone {}-{k}", home + 1);
    (1..=count)
        .map(|k| n.cores[0].add_block(now, now, &name(k), 2, id).unwrap())
        .collect()
}

fn chain(n: &mut Net, of: &[usize]) {
    let all: Vec<(Id, Rank)> = of.iter().map(|i| (n.id(*i), Rank::None)).collect();
    let now = n.now;
    n.cores[0].set_block_chain(now, now, &all).unwrap();
}

/// The review of Task 8 (I1): a small node that backs up others' blocks sends those seated on it
/// first, or they would stay silent for good.
#[test]
fn a_block_seated_on_a_small_node_comes_before_those_it_backs_up() {
    let mut n = net("seats-small", 3, &[1, 2]);
    let zones = blocks(&mut n, 0, 6);
    chain(&mut n, &[0, 1, 2]);
    n.run(20_000);
    for z in &zones {
        assert_eq!(senders(&n, 0, *z), [0]);
    }
    n.cut(0);
    n.run(30_000);
    let by: Vec<Vec<usize>> = zones.iter().map(|z| senders(&n, 1, *z)).collect();
    assert_eq!(by, [[1], [1], [1], [1], [2], [2]]);
    // And nothing is said to be silent that another engine sends.
    for i in [1, 2] {
        let said = n.alerts_of(i, AlertKind::LineSilent, "");
        assert!(said.is_empty(), "{i}: {said:?}");
    }
}

/// The review of Task 8 (I2): the engine seated next opens as soon as the sender's presence is gone.
#[test]
fn a_backup_takes_over_as_soon_as_the_sender_is_gone() {
    for engines in [2, 3] {
        for after in (0..1_000).step_by(300) {
            let mut n = net(&format!("seats-gone-{engines}-{after}"), engines, &[]);
            let b = blocks(&mut n, 0, 1)[0];
            chain(&mut n, &(0..usize::from(engines)).collect::<Vec<_>>());
            n.run(20_000 + after);
            assert_eq!(senders(&n, 0, b), [0]);
            n.cut(0);
            let (mut none, mut both) = (0, 0);
            for _ in 0..100 {
                n.step();
                match senders(&n, 1, b).len() {
                    0 => none += 100,
                    1 => {}
                    _ => both += 100,
                }
            }
            assert_eq!(senders(&n, 1, b), [1], "{engines} engines, {after}");
            assert!(none <= FAILOVER_MS, "silent for {none} ms");
            assert_eq!(both, 0);
        }
    }
}

/// Alone in the chain and away, on an engine outside it: the owner's words.
#[test]
fn with_nobody_able_the_block_is_silent_and_says_so() {
    let mut n = net("seats-nobody", 2, &[]);
    let (now, pi_2) = (n.now, n.id(1));
    let b = n.cores[0]
        .add_block(now, now, "Stage amps", 2, pi_2)
        .unwrap();
    chain(&mut n, &[1]);
    n.run(20_000);
    assert_eq!(senders(&n, 0, b), [1]);
    n.cut(1);
    n.run(60_000);
    assert_eq!(senders(&n, 0, b), [0; 0]);
    let said = n.alerts_of(0, AlertKind::LineSilent, "");
    let words = "Stage amps is silent: Pi 2 is offline, no other engine can carry it";
    assert!(said.iter().any(|s| s.contains(words)), "{said:?}");
}

/// Whichever engine a page asks, it tells who sends each block, and what each engine of the chain does.
#[test]
fn every_engine_tells_who_sends_each_block() {
    let mut n = net("seats-tells", 3, &[]);
    let mut all = blocks(&mut n, 0, 2);
    all.extend(blocks(&mut n, 1, 1));
    chain(&mut n, &[0, 1, 2]);
    n.run(20_000);
    let told = |n: &Net, i: usize| -> (Vec<Vec<Id>>, Vec<Carrier>) {
        let by = n.cores[i].block_senders(n.now);
        let its = |b: &Id| by.get(b).map_or(vec![], |s| s.iter().copied().collect());
        let states = n.cores[i].line_carriers(n.now);
        (
            all.iter().map(its).collect(),
            states.into_iter().map(|c| c.1).collect(),
        )
    };
    let (one, two) = (vec![n.id(0)], vec![n.id(1)]);
    use Carrier::{NotHere, Ready, Sends, Unknown};
    for i in 0..3 {
        let want = vec![one.clone(), one.clone(), two.clone()];
        assert_eq!(told(&n, i), (want, vec![Sends, Sends, Ready]), "{i}");
    }
    n.cut(0);
    n.run(20_000);
    for i in 1..3 {
        let (by, states) = told(&n, i);
        assert!(by.iter().all(|s| s.len() == 1 && *s != one), "{i}: {by:?}");
        assert!([NotHere, Unknown].contains(&states[0]), "{i}: {states:?}");
    }
}

/// Full, the engines left say that they have no room.
#[test]
fn with_no_room_left_the_block_is_silent_and_says_so() {
    let mut n = net("seats-room", 2, &[1]);
    let zones = blocks(&mut n, 0, 5);
    chain(&mut n, &[0, 1]);
    n.run(20_000);
    n.cut(0);
    n.run(60_000);
    let said = n.alerts_of(1, AlertKind::LineSilent, "");
    let words = "Zone 1-5 is silent: Pi 1 is offline, and the engines left have no room for it";
    assert!(said.iter().any(|s| s.contains(words)), "{said:?}");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(zones[..4].iter().all(|z| senders(&n, 1, *z) == [1]));
}

/// Review Focus 8.
#[test]
fn a_node_back_from_down_takes_the_new_order_before_it_opens_anything() {
    let mut n = net("seats-back", 3, &[1, 2]);
    let zones = blocks(&mut n, 0, 6);
    let own = blocks(&mut n, 1, 4);
    chain(&mut n, &[0, 1, 2]);
    n.run(20_000);
    n.down(2);
    n.cut(0);
    n.run(20_000);
    // Pi 2 is full with its own: the six are silent.
    assert!(zones.iter().all(|z| senders(&n, 1, *z).is_empty()));
    // Meanwhile the last two are put on top.
    let order = [&zones[4..], &zones[..4], &own[..]].concat();
    let now = n.now;
    n.cores[1].set_block_order(now, now, &order, false).unwrap();
    n.run(2 * PEER_READ_MS);
    let already = n.opened.len();
    n.back(2);
    let (back, digest) = (n.now, n.digest(1));
    // The others answer it only after it has listened long enough to open.
    n.mute_ms = back + 900;
    let mut agreed = None;
    for _ in 0..100 {
        n.step();
        if n.digest(2) == digest {
            // In the step just made.
            agreed = agreed.or(Some(n.now - 100));
        }
        for z in &own {
            assert_eq!(senders(&n, 1, *z), [1], "one that plays does not move");
        }
    }
    let agreed = agreed.expect("the new order is taken");
    assert!(agreed <= back + PEER_SETTLE_MS, "{agreed} {back}");
    let opened = &n.opened[already..];
    assert!(
        opened.iter().all(|o| o.1 == 2 && o.0 >= agreed),
        "{opened:?}"
    );
    // By the new order: the two on top, then the first two of the others; and never another.
    let mut got: Vec<Ipv4Addr> = opened.iter().map(|o| o.2).collect();
    let mut want: Vec<Ipv4Addr> = order[..4].iter().map(|z| group_of(&n, 1, *z)).collect();
    got.sort();
    want.sort();
    assert_eq!(got, want);
    assert!(order[..4].iter().all(|z| senders(&n, 1, *z) == [2]));
}

/// A small node receives the sources of the blocks seated on it before those of the blocks it backs up.
#[test]
fn the_sources_of_a_seated_block_come_before_those_it_backs_up() {
    let mut n = net("seats-sources", 2, &[1]);
    let backed = blocks(&mut n, 0, 2);
    let own = blocks(&mut n, 1, 1)[0];
    chain(&mut n, &[0, 1]);
    let route = |n: &mut Net, b: Id, channel: u16, name: &str| {
        let (now, from) = (n.now, Some(source(name, 1)));
        n.cores[0].route_line(now, now, b, channel, from).unwrap();
    };
    for (k, name) in ["A", "B", "C", "D"].into_iter().enumerate() {
        route(&mut n, backed[k / 2], k as u16 % 2 + 1, name);
    }
    n.run(20_000);
    let received = |n: &Net| -> Vec<String> {
        let fits = n.cores[1].presence().fits;
        fits.into_iter().map(|(name, _)| name).collect()
    };
    assert_eq!(received(&n), ["A", "B", "C", "D"]);
    route(&mut n, own, 1, "E");
    n.run(20_000);
    assert_eq!(senders(&n, 1, own), [1]);
    let now = received(&n);
    assert!(now.len() == 4 && now.contains(&"E".to_string()), "{now:?}");
}

/// Steps on for `ms`: for how long nobody sent block `b`, as the engines that run hear it. Two never
/// send it at once.
fn never_two(n: &mut Net, b: Id, ms: u64) -> u64 {
    let mut none = 0;
    for _ in 0..ms / 100 {
        n.step();
        match senders(n, 0, b).len() {
            0 => none += 100,
            1 => {}
            _ => panic!("two send at {}", n.now),
        }
    }
    none
}

/// The longest a block is silent when a person has it moved: the engine that sends it hears of it
/// within a second, and stops; the other hears that.
const MOVE_MS: u64 = 1_500;

#[test]
fn rebalance_puts_a_block_back_on_its_home_and_never_has_two_senders() {
    for engines in [2, 3] {
        for (after, by) in [(0, 0), (300, 1), (700, 1), (900, usize::from(engines) - 1)] {
            let mut n = net(&format!("seats-again-{engines}-{after}"), engines, &[]);
            let b = blocks(&mut n, 0, 1)[0];
            chain(&mut n, &(0..usize::from(engines)).collect::<Vec<_>>());
            n.run(20_000);
            n.cut(0);
            n.run(10_000);
            n.back(0);
            n.run(20_000 + after);
            assert_eq!(
                senders(&n, 0, b),
                [1],
                "the home that is back takes nothing"
            );
            let now = n.now;
            n.cores[by].rebalance(now, now).unwrap();
            let none = never_two(&mut n, b, 20_000);
            assert_eq!(senders(&n, 0, b), [0]);
            assert!(none <= MOVE_MS, "silent for {none} ms");
        }
    }
}

#[test]
fn a_rebalance_seen_twice_is_applied_once() {
    let mut n = net("seats-once", 2, &[]);
    let b = blocks(&mut n, 0, 1)[0];
    chain(&mut n, &[0, 1]);
    n.run(20_000);
    let now = n.now;
    n.cores[1].rebalance(now, now).unwrap();
    n.run(20_000);
    // Its home fails, and comes back with the count in its file: that was followed already.
    n.cut(0);
    n.run(10_000);
    n.back(0);
    assert_eq!(never_two(&mut n, b, 30_000), 0);
    assert_eq!(senders(&n, 0, b), [1]);
}

#[test]
fn take_over_never_has_two_senders() {
    let mut n = net("seats-over", 3, &[0]);
    let zones = blocks(&mut n, 0, 3);
    n.run(20_000);
    // The conductor is not in the chain yet.
    let (now, to) = (n.now, n.id(2));
    n.cores[0].take_over(now, now, to).unwrap();
    for _ in 0..100 {
        n.step();
        assert!(zones.iter().all(|z| senders(&n, 0, *z).len() <= 1));
    }
    assert!(zones.iter().all(|z| senders(&n, 0, *z) == [2]));
    // Back again, asked on the one that gives them up; and one that is not heard takes nothing over.
    let (now, to) = (n.now, n.id(0));
    n.cores[2].take_over(now, now, to).unwrap();
    let none = never_two(&mut n, zones[0], 20_000);
    assert!(none <= MOVE_MS, "silent for {none} ms");
    assert!(zones.iter().all(|z| senders(&n, 0, *z) == [0]));
    n.cut(2);
    n.run(10_000);
    let (now, to) = (n.now, n.id(2));
    let refused = n.cores[0].take_over(now, now, to).unwrap_err();
    assert!(matches!(refused, Refused::Line(LineError::NobodyHere)));
}

/// Two small engines, full: the last two of the first's blocks are silent since the third was cut.
fn full(tag: &str) -> (Net, Vec<Id>) {
    let mut n = net(tag, 3, &[0, 1]);
    let zones = blocks(&mut n, 2, 10);
    chain(&mut n, &[0, 1, 2]);
    n.run(20_000);
    n.cut(2);
    n.run(20_000);
    let by: Vec<usize> = zones.iter().map(|z| senders(&n, 0, *z).len()).collect();
    assert_eq!(by, [1, 1, 1, 1, 1, 1, 1, 1, 0, 0]);
    (n, zones)
}

#[test]
fn a_reorder_that_silences_a_block_moves_that_one_and_no_other() {
    let (mut n, zones) = full("seats-drag");
    let was: Vec<Vec<usize>> = zones.iter().map(|z| senders(&n, 0, *z)).collect();
    // The last is dragged to the third place.
    let mut order = zones.clone();
    let last = order.pop().unwrap();
    order.insert(2, last);
    let (now, already) = (n.now, n.opened.len());
    n.cores[1].set_block_order(now, now, &order, true).unwrap();
    for _ in 0..100 {
        n.step();
        assert!(zones.iter().all(|z| senders(&n, 0, *z).len() <= 1));
        for (z, was) in zones.iter().zip(&was).take(7) {
            assert_eq!(senders(&n, 0, *z), *was, "no other block moves");
        }
    }
    // The lowest that played makes room, on its engine.
    assert_eq!(senders(&n, 0, last), was[7]);
    assert_eq!(senders(&n, 0, zones[7]), [0; 0]);
    assert_eq!(senders(&n, 0, zones[8]), [0; 0]);
    assert_eq!(n.opened.len(), already + 1);
}

#[test]
fn a_reorder_that_silences_nothing_moves_nothing() {
    let (mut n, zones) = full("seats-order");
    let was: Vec<Vec<usize>> = zones.iter().map(|z| senders(&n, 0, *z)).collect();
    let up: Vec<Id> = zones.iter().rev().copied().collect();
    let already = n.opened.len();
    // Two that play change places, though the answer to a question is given; then all of them, without.
    let mut two = zones.clone();
    two.swap(0, 1);
    for (order, take_over) in [(two, true), (up, false)] {
        let now = n.now;
        n.cores[0]
            .set_block_order(now, now, &order, take_over)
            .unwrap();
        n.run(20_000);
        let by: Vec<Vec<usize>> = zones.iter().map(|z| senders(&n, 0, *z)).collect();
        assert_eq!(by, was);
        // Passed to every engine heard.
        for i in [0, 1] {
            let doc = n.cores[i].lines().unwrap().document.unwrap();
            assert_eq!(doc.block_order(), order);
        }
    }
    assert_eq!(n.opened.len(), already);
}

/// The review of Task 8a (B): an engine with no clock takes nothing over, whoever is asked, and a
/// Rebalance leaves its blocks where they play.
#[test]
fn an_engine_without_a_clock_is_given_nothing() {
    let mut n = net("seats-no-clock", 2, &[]);
    let b = blocks(&mut n, 0, 1)[0];
    chain(&mut n, &[0, 1]);
    n.run(20_000);
    let now = n.now;
    n.cores[1].send_clock(now, now, PtpState::Unlocked);
    n.run(3_000);
    let (now, to) = (n.now, n.id(1));
    for by in [0, 1] {
        let refused = n.cores[by].take_over(now, now, to).unwrap_err();
        assert!(matches!(refused, Refused::Line(LineError::CannotSend(_))));
    }
    assert_eq!(never_two(&mut n, b, 10_000), 0);
    // Locked again it takes over; then its home has no clock.
    let now = n.now;
    n.cores[1].send_clock(now, now, PtpState::Following);
    n.run(3_000);
    let now = n.now;
    n.cores[0].take_over(now, now, to).unwrap();
    n.run(10_000);
    assert_eq!(senders(&n, 0, b), [1]);
    let (now, home) = (n.now, n.id(0));
    n.cores[0].set_block_home(now, now, b, home).unwrap();
    n.cores[0].send_clock(now, now, PtpState::Unlocked);
    n.run(3_000);
    let now = n.now;
    n.cores[1].rebalance(now, now).unwrap();
    assert_eq!(never_two(&mut n, b, 10_000), 0);
    assert_eq!(senders(&n, 0, b), [1]);
}

/// The review of Task 8a (C): a second press while a block is on its way does not leave it behind.
#[test]
fn a_second_rebalance_does_not_undo_the_first() {
    for after in [100, 300, 500, 600, 700, 800, 900, 1_100, 1_500] {
        for by in [1, 2] {
            let mut n = net(&format!("seats-twice-{after}-{by}"), 3, &[]);
            let b = blocks(&mut n, 0, 1)[0];
            chain(&mut n, &[0, 1, 2]);
            n.run(20_000);
            n.cut(0);
            n.run(10_000);
            n.back(0);
            n.run(20_000);
            assert_eq!(senders(&n, 0, b), [1]);
            let now = n.now;
            n.cores[by].rebalance(now, now).unwrap();
            let first = never_two(&mut n, b, after);
            let now = n.now;
            n.cores[by].rebalance(now, now).unwrap();
            let none = first + never_two(&mut n, b, 20_000);
            assert_eq!(senders(&n, 0, b), [0], "{after} ms, pressed on {by}");
            assert!(none <= 2 * MOVE_MS, "silent for {none} ms");
        }
    }
}

/// The review of Task 8a (A): where the dragged block could only carry silence, nobody goes silent for
/// it, and the person is told.
#[test]
fn a_drag_that_could_only_carry_silence_is_refused() {
    let (mut n, zones) = full("seats-drag-sources");
    // The large engine is back while the sources are chosen: a small one alone receives four.
    n.back(2);
    n.run(20_000);
    let now = n.now;
    for (k, z) in zones.iter().enumerate() {
        let two = match k {
            9 => ["E", "E"],
            k if k % 2 == 0 => ["A", "B"],
            _ => ["C", "D"],
        };
        for (c, name) in (1..).zip(two) {
            let from = Some(source(name, 1));
            n.cores[2].route_line(now, now, *z, c, from).unwrap();
        }
    }
    n.run(20_000);
    n.cut(2);
    n.run(20_000);
    let was: Vec<Vec<usize>> = zones.iter().map(|z| senders(&n, 0, *z)).collect();
    let playing: Vec<usize> = was.iter().map(Vec::len).collect();
    assert_eq!(playing, [1, 1, 1, 1, 1, 1, 1, 1, 0, 0]);
    let mut order = zones.clone();
    let last = order.pop().unwrap();
    order.insert(7, last);
    let now = n.now;
    let refused = n.cores[0]
        .set_block_order(now, now, &order, true)
        .unwrap_err();
    assert!(matches!(refused, Refused::Line(LineError::NoPlaceFor(name)) if name == "Zone 3-10"));
    n.run(10_000);
    let by: Vec<Vec<usize>> = zones.iter().map(|z| senders(&n, 0, *z)).collect();
    assert_eq!(by, was);
    let doc = n.cores[0].lines().unwrap().document.unwrap();
    assert_eq!(doc.block_order(), zones, "the order stays as it was");
}

/// One added to the chain by a page, which nobody here had read yet, is not taken for a node of the
/// ordinary size: its kind and its room are what it tells.
#[test]
fn an_engine_of_the_chain_is_what_it_says_it_is() {
    use crate::dante::document::Kind;
    let mut n = net("seats-kind", 2, &[1]);
    n.cores[1].set_engine_kind(Kind::Conductor);
    let zones = blocks(&mut n, 0, 5);
    chain(&mut n, &[0, 1]);
    n.run(5_000);
    let its = |n: &Net| n.cores[0].line_carriers(n.now)[1].0.clone();
    assert_eq!((its(&n).kind, its(&n).limits()), (Kind::Conductor, (4, 32)));
    assert_eq!(n.cores[1].line_carriers(n.now)[1].0.kind, Kind::Conductor);
    // No fifth block is given it as its home.
    let (now, id) = (n.now, n.id(1));
    for z in &zones[..4] {
        n.cores[0].set_block_home(now, now, *z, id).unwrap();
    }
    assert!(n.cores[0].set_block_home(now, now, zones[4], id).is_err());
    assert!(n.cores[0].add_block(now, now, "One more", 2, id).is_err());
    // Written with the next change of the chain, so known where it is offline too.
    chain(&mut n, &[1, 0]);
    let doc = n.cores[0].lines().unwrap().document.unwrap();
    let c = &doc.chain.computers[0];
    assert_eq!((c.kind, c.max_blocks), (Kind::Conductor, 4));
}

/// Who sends a block is part of what a page reads, so a change of it is raised, on the engines that
/// neither send it now nor did before too: else a page shows the last sender for good.
#[test]
fn a_change_of_who_sends_is_raised_on_every_engine() {
    let mut n = net("seats-raised", 3, &[]);
    let zones = blocks(&mut n, 0, 1);
    chain(&mut n, &[0, 1, 2]);
    n.run(20_000);
    let raised = |n: &mut Net, i: usize| n.cores[i].take_notices().contains(&Notice::Lines);
    for i in 0..3 {
        raised(&mut n, i);
    }
    // With nothing new, nothing is raised.
    n.run(3_000);
    assert!((0..3).all(|i| !raised(&mut n, i)));
    let (now, to) = (n.now, n.id(1));
    n.cores[0].take_over(now, now, to).unwrap();
    let mut told = [None, None, None];
    for _ in 0..100 {
        n.run(100);
        for (i, last) in told.iter_mut().enumerate() {
            if raised(&mut n, i) {
                let who = n.cores[i].block_senders(n.now).remove(&zones[0]);
                *last = Some((who, n.cores[i].line_carriers(n.now)));
            }
        }
    }
    for (i, last) in told.into_iter().enumerate() {
        let now = (
            n.cores[i].block_senders(n.now).remove(&zones[0]),
            n.cores[i].line_carriers(n.now),
        );
        assert_eq!(now.0, Some([to].into()), "{i}");
        assert_eq!(last, Some(now), "{i}: what it raised last is what is so");
    }
}

/// For how long each block had no sender, from now on for `ms`; None: it has none at the end.
fn silent_ms(n: &mut Net, all: &[Id], ms: u64) -> Vec<Option<u64>> {
    let groups: Vec<Ipv4Addr> = all.iter().map(|b| group_of(n, 0, *b)).collect();
    let mut out = vec![Some(0); all.len()];
    let mut last = vec![true; all.len()];
    for _ in 0..ms / 100 {
        n.run(100);
        for (k, g) in groups.iter().enumerate() {
            let on = n.senders(*g);
            assert!(on.len() < 2, "two send block {k}: {on:?}");
            last[k] = !on.is_empty();
            out[k] = out[k].map(|t| t + if last[k] { 0 } else { 100 });
        }
    }
    let ends = |(t, on): (Option<u64>, bool)| t.filter(|_| on);
    out.into_iter().zip(last).map(ends).collect()
}

fn no_clock(n: &mut Net, i: usize) {
    let now = n.now;
    n.cores[i].send_clock(now, now, PtpState::Unlocked);
}

/// The review of the whole (critical): an engine that runs and has lost its clock, or its wired network,
/// had its blocks still: they were silent, and those past what one node backs up for good.
#[test]
fn an_engine_that_can_send_no_more_loses_its_blocks_to_those_that_can() {
    type Loss = fn(&mut Net);
    let wireless: Loss = |n| {
        let now = n.now;
        n.cores[0].send_link(now, now, LinkKind::Wireless);
    };
    let unlocked: Loss = |n| no_clock(n, 0);
    for (tag, count, nodes, does) in [
        ("clock", 8, 2, unlocked),
        ("wireless", 8, 2, wireless),
        ("full", 16, 4, unlocked),
    ] {
        let small: Vec<usize> = (1..=nodes).collect();
        let mut n = net(&format!("seats-{tag}"), nodes as u8 + 1, &small);
        let all = blocks(&mut n, 0, count);
        let of: Vec<usize> = (0..=nodes).collect();
        chain(&mut n, &of);
        n.run(40_000);
        does(&mut n);
        for (k, t) in silent_ms(&mut n, &all, 30_000).into_iter().enumerate() {
            assert!(t.is_some_and(|t| t <= 3_000), "{tag}, block {k}: {t:?}");
        }
    }
}

/// Nor does a block of an engine that is gone go first to those that could not send it.
#[test]
fn a_block_goes_past_engines_that_cannot_send_it() {
    let mut n = net("seats-past", 5, &[]);
    let all = blocks(&mut n, 0, 1);
    chain(&mut n, &[0, 1, 2, 3, 4]);
    n.run(20_000);
    (1..4).for_each(|i| no_clock(&mut n, i));
    n.run(3_000);
    n.cut(0);
    let t = silent_ms(&mut n, &all, 40_000)[0];
    assert!(t.is_some_and(|t| t <= FAILOVER_MS), "{t:?}");
    assert_eq!(senders(&n, 1, all[0]), [4]);
}

/// After a power cut the home may find its clock a few seconds after the others: it has its blocks still.
#[test]
fn a_home_that_starts_and_finds_its_clock_last_has_its_blocks() {
    let mut n = net("seats-late-clock", 3, &[]);
    let all = blocks(&mut n, 0, 2);
    chain(&mut n, &[0, 1, 2]);
    n.run(20_000);
    (0..3).for_each(|i| n.down(i));
    n.run(5_000);
    (0..3).for_each(|i| n.back(i));
    no_clock(&mut n, 0);
    n.run(6_000);
    let now = n.now;
    n.cores[0].send_clock(now, now, PtpState::Following);
    n.run(20_000);
    for b in &all {
        assert_eq!(senders(&n, 1, *b), [0]);
    }
}

/// An engine of the chain whose power went is found by DNS-SD for minutes: Take over now does not wait
/// for it, as it does for one that has just been added.
#[test]
fn take_over_does_not_wait_for_an_engine_that_is_gone() {
    let mut n = net("seats-gone", 4, &[]);
    let all = blocks(&mut n, 0, 1);
    chain(&mut n, &[0, 1, 2, 3]);
    n.run(20_000);
    n.cut(3);
    n.run(20_000);
    let (now, to) = (n.now, n.id(1));
    n.cores[0].take_over(now, now, to).unwrap();
    n.run(2_500);
    assert_eq!(senders(&n, 0, all[0]), [1]);
}
