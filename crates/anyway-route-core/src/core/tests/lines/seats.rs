// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The placement on several engines at once, with their runners: which of them sends each block when
//! one goes or comes back, how long nobody does, and what is said where nobody can.

use super::peers::Net;
use super::*;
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
            for _ in 0..200 {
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
    n.cores[1].set_order_by_hand(now, &order).unwrap();
    n.run(2 * PEER_READ_MS);
    let already = n.opened.len();
    n.back(2);
    let (back, digest) = (n.now, n.digest(1));
    let mut agreed = None;
    for _ in 0..200 {
        n.step();
        if n.digest(2) == digest {
            agreed = agreed.or(Some(n.now));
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
