// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Engines of one chain pass the document to each other, with no page (design 7a): several cores,
//! and the AES70 between them played by hand. Each step a core asks for is carried out against the
//! other core as it is then, or is unreachable where that one is down or cut off.

use std::net::SocketAddr;

use super::*;
use crate::dante::peers::{
    PeerEvent, PeerStep, PEER_GONE_MS, PEER_READ_MS, PEER_SETTLE_MS, PEER_WAIT_MAX_MS,
};

/// A peer's device ID, its name and its control address.
fn engine(n: u8) -> (Id, String, SocketAddr) {
    let id = Id([0x60 + n; 16]);
    (id, format!("Pi {n}"), SocketAddr::from((host(n), 65000)))
}

pub(super) struct Net {
    pub(super) dirs: Vec<Dir>,
    pub(super) cores: Vec<Core>,
    /// Which are running, and which half of the network each is on.
    pub(super) up: Vec<bool>,
    half: Vec<u8>,
    pub(super) now: u64,
    /// The runners, where the test has them ([`Net::play`]): one per engine.
    runners: Vec<Runner>,
    /// Every open so far: when, the engine and the block's group.
    pub(super) opened: Vec<(u64, usize, Ipv4Addr)>,
    /// Until then nobody answers over AES70.
    pub(super) mute_ms: u64,
}

/// What an engine's runner has open and listens to, by send.
#[derive(Default)]
struct Runner {
    open: BTreeMap<u32, (SendSpec, u64)>,
    listens: BTreeMap<u32, (Ipv4Addr, Listening, u64)>,
}

impl Net {
    pub(super) fn new(tag: &str, n: u8) -> Net {
        let now = 0;
        let mut net = Net {
            dirs: Vec::new(),
            cores: Vec::new(),
            up: Vec::new(),
            half: Vec::new(),
            now,
            runners: Vec::new(),
            opened: Vec::new(),
            mute_ms: 0,
        };
        for k in 1..=n {
            let d = Dir::new(&format!("{tag}-{k}"));
            let (id, name, _) = engine(k);
            let mut c = start_named(&d, now, false, id, &name);
            c.set_own_address(host(k));
            net.cores.push(c);
            net.dirs.push(d);
            net.up.push(true);
            net.half.push(0);
        }
        net.found();
        // Past the first look for other systems' blocks.
        net.now = LOOK_FIRST_MS + 1_000;
        net
    }

    pub(super) fn id(&self, i: usize) -> Id {
        engine(i as u8 + 1).0
    }

    fn reaches(&self, i: usize, j: usize) -> bool {
        self.up[i] && self.up[j] && self.half[i] == self.half[j]
    }

    /// Each finds by DNS-SD the others it reaches.
    fn found(&mut self) {
        for i in 0..self.cores.len() {
            let found = (0..self.cores.len())
                .filter(|j| *j != i && self.reaches(i, *j))
                .map(|j| {
                    let (id, name, at) = engine(j as u8 + 1);
                    FoundEngine {
                        name,
                        address: at.to_string(),
                        aid: id.0,
                        addresses: vec![host(j as u8 + 1)],
                        ..FoundEngine::default()
                    }
                })
                .collect();
            let now = self.now;
            self.cores[i].set_engines(now, found);
        }
    }

    pub(super) fn down(&mut self, i: usize) {
        let now = self.now;
        self.cores[i].stopping(now, now);
        self.up[i] = false;
        self.found();
    }

    /// Started again on its own files.
    pub(super) fn back(&mut self, i: usize) {
        let (id, name, _) = engine(i as u8 + 1);
        let small = self.cores[i].patch.profile;
        self.cores[i] = start_named(&self.dirs[i], self.now, false, id, &name);
        self.cores[i].patch.profile = small;
        self.cores[i].set_own_address(host(i as u8 + 1));
        self.up[i] = true;
        self.found();
    }

    fn text(&self, i: usize) -> String {
        let doc = self.cores[i].lines().unwrap().document.unwrap();
        doc.to_shared_text().unwrap()
    }

    pub(super) fn digest(&self, i: usize) -> u64 {
        self.cores[i]
            .lines()
            .unwrap()
            .document
            .map_or(0, Document::digest)
    }

    /// Every step every running engine asks for now, carried out; then 100 ms on.
    pub(super) fn step(&mut self) -> Vec<(usize, PeerStep)> {
        let mut done = Vec::new();
        let now = self.now;
        for i in 0..self.cores.len() {
            if !self.up[i] {
                continue;
            }
            for step in self.cores[i].peer_steps(now) {
                done.push((i, step));
                let (PeerStep::Read(id, _) | PeerStep::Pull(id, _) | PeerStep::Push(id, _)) = step;
                let j = (0..self.cores.len()).find(|j| self.id(*j) == id);
                // One found that is not of this network answers nothing either.
                let Some(j) = j.filter(|j| self.reaches(i, *j) && now >= self.mute_ms) else {
                    self.cores[i].peer_event(now, now, PeerEvent::Unreachable(id));
                    continue;
                };
                let e = if !self.reaches(i, j) {
                    PeerEvent::Unreachable(id)
                } else {
                    match step {
                        PeerStep::Read(..) => PeerEvent::Presence(id, self.cores[j].presence()),
                        PeerStep::Pull(..) => PeerEvent::Document(id, self.text(j)),
                        PeerStep::Push(..) => {
                            let text = self.text(i);
                            let taken = self.cores[j].take_lines(now, now, &text);
                            PeerEvent::Pushed(id, taken.map(|_| ()).map_err(|e| format!("{e:?}")))
                        }
                    }
                };
                self.cores[i].peer_event(now, now, e);
            }
        }
        self.play_sends();
        self.now += 100;
        done
    }

    /// From here on the blocks are sent: every engine has a runner, and hears the others' packets.
    pub(super) fn play(&mut self) {
        self.runners = self.cores.iter().map(|_| Runner::default()).collect();
    }

    /// The power of engine `i` is cut: nothing is said, and it is still found by DNS-SD.
    pub(super) fn cut(&mut self, i: usize) {
        self.up[i] = false;
        self.runners[i] = Runner::default();
    }

    /// The engines whose packets are on `group` now.
    pub(super) fn senders(&self, group: Ipv4Addr) -> Vec<usize> {
        let on = |r: &Runner| r.open.values().any(|(s, _)| s.group == group);
        let all = self.runners.iter().enumerate();
        all.filter(|(_, r)| on(r)).map(|(i, _)| i).collect()
    }

    fn play_sends(&mut self) {
        let now = self.now;
        for i in 0..self.runners.len() {
            if !self.up[i] {
                self.runners[i] = Runner::default();
                continue;
            }
            self.cores[i].tick(now, now);
            self.carry_out(i);
            let open: Vec<(SendSpec, u64)> = self.runners[i].open.values().cloned().collect();
            for (spec, since) in open {
                let report = SendReport {
                    open: true,
                    sent: now - since,
                    failed: 0,
                    resyncs: 0,
                    source_gaps: 0,
                    late: 0,
                    sdp: None,
                    died: None,
                    generation: spec.generation,
                };
                self.cores[i].send_report(now, now, spec.id, report);
            }
            let due: Vec<(u32, Ipv4Addr)> = self.runners[i]
                .listens
                .iter()
                .filter(|(_, l)| now >= l.2)
                .map(|(id, l)| (*id, l.0))
                .collect();
            for (id, group) in due {
                let heard = self.on_group(i, group);
                if let Some(l) = self.runners[i].listens.get_mut(&id) {
                    l.2 = now
                        + match l.1 {
                            Listening::Seldom => LINE_WATCH_MS,
                            Listening::Steadily => 1_000,
                            Listening::Closely => 100,
                        };
                }
                self.cores[i].line_heard(now, now, id, &heard, 3);
            }
            self.carry_out(i);
        }
    }

    /// The packets on `group` in the 100 ms just past, as engine `i` hears them.
    fn on_group(&self, i: usize, group: Ipv4Addr) -> Vec<LineHeard> {
        let mut out = Vec::new();
        for (j, r) in self.runners.iter().enumerate() {
            if !self.reaches(i, j) {
                continue;
            }
            let its = r.open.values();
            for (spec, _) in its.filter(|(s, since)| s.group == group && *since < self.now) {
                let Feed::Line { ssrc, .. } = spec.feed else {
                    continue;
                };
                out.push(LineHeard {
                    heard: Heard {
                        from: host(j as u8 + 1),
                        packets: 100,
                        ssrc,
                        sequence: 1,
                        timestamp: self.now as u32 * 48,
                    },
                    sounds: 3,
                    age: Some(60),
                });
            }
        }
        out
    }

    fn carry_out(&mut self, i: usize) {
        let now = self.now;
        for a in self.cores[i].take_send_actions() {
            let r = &mut self.runners[i];
            match a {
                SendAction::Open { spec } => {
                    self.opened.push((now, i, spec.group));
                    r.open.insert(spec.id, (spec, now));
                }
                SendAction::Close { id, .. } => {
                    r.open.remove(&id);
                }
                SendAction::Listen { id, at, how } => match at {
                    Some((group, _)) => {
                        r.listens.insert(id, (group, how, now + 100));
                    }
                    None => {
                        r.listens.remove(&id);
                    }
                },
                _ => {}
            }
        }
    }

    pub(super) fn run(&mut self, ms: u64) -> Vec<(usize, PeerStep)> {
        let mut all = Vec::new();
        for _ in 0..ms / 100 {
            all.extend(self.step());
        }
        all
    }

    /// A chain of all of them, made on the first: a block for each, at home there.
    pub(super) fn chain(&mut self) -> Vec<Id> {
        let now = self.now;
        let mut blocks = Vec::new();
        for k in 0..self.cores.len() {
            let home = self.id(k);
            let name = ["Stage amps", "Foyer", "Lobby", "Bar"][k];
            blocks.push(self.cores[0].add_block(now, now, name, 2, home).unwrap());
        }
        blocks
    }

    pub(super) fn all_alike(&self) -> bool {
        let up = (0..self.cores.len()).filter(|i| self.up[*i]);
        let digests: Vec<u64> = up.map(|i| self.digest(i)).collect();
        digests.iter().all(|d| *d == digests[0] && *d != 0)
    }

    pub(super) fn alerts_of(&self, i: usize, kind: AlertKind, what: &str) -> Vec<String> {
        let all = self.cores[i].health().alerts().iter();
        let all = all.filter(|a| a.kind == kind && a.text.contains(what));
        all.map(|a| a.text.clone()).collect()
    }
}

#[test]
fn a_change_on_the_page_engine_is_pushed_to_every_engine_heard() {
    let mut n = Net::new("peers-push", 3);
    n.chain();
    n.run(3 * PEER_READ_MS);
    assert!(n.all_alike(), "the chain is passed on");
    let now = n.now;
    let a = n.id(0);
    n.cores[0].add_block(now, now, "Bar", 2, a).unwrap();
    // Within one read, with nothing read since.
    let steps = n.cores[0].peer_steps(now);
    let pushed: Vec<Id> = steps
        .iter()
        .filter_map(|s| match s {
            PeerStep::Push(id, _) => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(pushed, [n.id(1), n.id(2)], "{steps:?}");
}

#[test]
fn a_backup_offline_at_a_change_gets_the_newest_document_from_any_engine_when_back() {
    let mut n = Net::new("peers-backup", 3);
    let blocks = n.chain();
    n.run(3 * PEER_READ_MS);
    assert!(n.all_alike());
    n.down(2);
    let now = n.now;
    n.cores[0]
        .rename_block(now, now, blocks[0], "Main")
        .unwrap();
    n.run(2 * PEER_READ_MS);
    assert_eq!(n.digest(0), n.digest(1));
    n.down(0);
    n.back(2);
    assert!(
        !n.cores[2].settled_with_peers(n.now),
        "it has read nobody yet"
    );
    let steps = n.run(2 * PEER_READ_MS);
    let pulled = steps
        .iter()
        .any(|(i, s)| *i == 2 && matches!(s, PeerStep::Pull(id, _) if *id == n.id(1)));
    assert!(pulled, "{steps:?}");
    assert_eq!(n.digest(2), n.digest(1));
    let doc = n.cores[2].lines().unwrap().document.unwrap();
    assert_eq!(doc.line(blocks[0]).unwrap().name, "Main");
    assert!(n.cores[2].settled_with_peers(n.now));
}

#[test]
fn two_engines_changed_apart_end_with_one_document_and_one_report() {
    let mut n = Net::new("peers-apart", 2);
    let blocks = n.chain();
    n.run(3 * PEER_READ_MS);
    assert!(n.all_alike());
    let one = blocks[0];
    n.cores[0].rename_block(n.now, n.now, one, "Amp 1").unwrap();
    n.run(2 * PEER_READ_MS);
    // Apart.
    n.half[1] = 1;
    n.found();
    let now = n.now;
    n.cores[0]
        .rename_block(now, now, one, "Stage amps")
        .unwrap();
    n.cores[0]
        .set_block_order(now, now, &[blocks[1], blocks[0]], false)
        .unwrap();
    n.cores[1]
        .rename_block(now, now, one, "Stage left")
        .unwrap();
    // An engine added to the chain on the other side, by a block at home there.
    let c = engine(3);
    n.cores[1].set_engines(
        now,
        vec![FoundEngine {
            name: c.1.clone(),
            address: c.2.to_string(),
            aid: c.0 .0,
            ..FoundEngine::default()
        }],
    );
    n.cores[1].add_block(now, now, "Lobby", 2, c.0).unwrap();
    n.run(PEER_READ_MS);
    assert!(!n.all_alike());
    // Healed: equal within two reads on both.
    n.half[1] = 0;
    n.found();
    n.run(2 * PEER_READ_MS + 100);
    assert!(n.all_alike(), "{} {}", n.digest(0), n.digest(1));
    let doc = |i: usize| n.cores[i].lines().unwrap().document.unwrap().clone();
    let (a, b) = (doc(0), doc(1));
    assert_eq!(a.line(one).unwrap().name, b.line(one).unwrap().name);
    assert_eq!(
        a.line(one).unwrap().name,
        "Stage amps",
        "the engine first in the chain"
    );
    assert_eq!(
        a.chain.computers.len(),
        3,
        "the engine added on the other side"
    );
    assert_eq!(a.block_order(), b.block_order());
    for i in 0..2 {
        let alerts = n.alerts_of(i, AlertKind::LineVersions, "Stage amps");
        assert_eq!(alerts.len(), 1, "{i}: {alerts:?}");
        // The order was changed on one side alone (both orders: two_engines_both_ordering_...).
        assert!(a.kept_orders.is_empty());
        let order = n.alerts_of(i, AlertKind::LineVersions, "the order of blocks");
        assert!(order.is_empty(), "{i}: {order:?}");
    }
    // Nothing more is passed once they agree.
    let steps = n.run(2 * PEER_READ_MS);
    assert!(
        steps.iter().all(|(_, s)| matches!(s, PeerStep::Read(..))),
        "{steps:?}"
    );
}

#[test]
fn a_document_of_another_system_is_refused_once_and_not_pulled_again() {
    let mut n = Net::new("peers-other", 2);
    n.chain();
    n.run(3 * PEER_READ_MS);
    // The second engine's folder is replaced by another system's, with the same chain.
    let mut other = n.cores[1].lines().unwrap().document.unwrap().clone();
    other.system = Id([0x77; 16]);
    n.down(1);
    let store = crate::dante::store::DanteStore::beside(&n.dirs[1].file(), Mode::Normal);
    store.save(&other).unwrap();
    n.back(1);
    // Never again, however long: not held to be tried again as a passing refusal is.
    let steps = n.run(PEER_WAIT_MAX_MS + 5 * PEER_READ_MS);
    let pulls = |by: usize| {
        let s = steps.iter().filter(|(i, _)| *i == by);
        s.filter(|(_, s)| !matches!(s, PeerStep::Read(..))).count()
    };
    assert_eq!(pulls(0), 1, "{steps:?}");
    assert_eq!(pulls(1), 1, "{steps:?}");
    let said: Vec<String> = n.cores[0]
        .history()
        .since(0)
        .iter()
        .map(|e| e.line.clone())
        .collect();
    let refused = said.iter().filter(|l| l.contains("another system")).count();
    assert_eq!(refused, 1, "{said:?}");
    assert_ne!(n.digest(0), n.digest(1));
}

#[test]
fn a_returning_engine_is_not_settled_until_it_has_joined_one_peer_or_waited_2500_ms() {
    let mut n = Net::new("peers-settle", 2);
    n.chain();
    n.run(3 * PEER_READ_MS);
    n.down(1);
    n.back(1);
    let back = n.now;
    assert!(!n.cores[1].settled_with_peers(back));
    n.step();
    assert!(
        n.cores[1].settled_with_peers(n.now),
        "it read the same document"
    );
    // With nobody to read.
    n.down(0);
    n.down(1);
    n.back(1);
    let back = n.now;
    n.run(PEER_SETTLE_MS - 100);
    assert!(!n.cores[1].settled_with_peers(back + PEER_SETTLE_MS - 1));
    assert!(n.cores[1].settled_with_peers(back + PEER_SETTLE_MS));
}

/// The steps of `by` other than reads.
fn passes(steps: &[(usize, PeerStep)], by: usize) -> usize {
    let s = steps.iter().filter(|(i, _)| *i == by);
    s.filter(|(_, s)| !matches!(s, PeerStep::Read(..))).count()
}

fn history_with(c: &Core, what: &str) -> Vec<String> {
    let said = c.history().since(0).into_iter().map(|e| e.line);
    said.filter(|l| l.contains(what)).collect()
}

/// Found by the Task 7 review: a refusal for a reason that passes stopped passing for good.
#[test]
fn a_document_not_saved_once_is_tried_again_and_joined() {
    let mut n = Net::new("peers-not-saved", 2);
    let blocks = n.chain();
    n.run(3 * PEER_READ_MS);
    assert!(n.all_alike());
    let good = n.cores[1].break_dante_file(None).unwrap();
    let now = n.now;
    n.cores[0]
        .rename_block(now, now, blocks[0], "Main")
        .unwrap();
    // Refused, and tried again after a wait that doubles: 3.5 s, then 7 s.
    let steps = n.run(2 * PEER_GONE_MS + PEER_READ_MS);
    assert!(!n.all_alike());
    assert!(passes(&steps, 1) >= 2, "{steps:?}");
    assert!(passes(&steps, 1) <= 3, "{steps:?}");
    // Pulled again without a word; the pushes say theirs as any document given does.
    let said = history_with(&n.cores[1], "from Pi 1 was not taken");
    assert_eq!(said.len(), 1, "said once: {said:?}");
    n.cores[1].break_dante_file(Some(good));
    n.run(PEER_WAIT_MAX_MS + 2 * PEER_READ_MS);
    assert!(n.all_alike(), "{} {}", n.digest(0), n.digest(1));
    let doc = n.cores[1].lines().unwrap().document.unwrap();
    assert_eq!(doc.line(blocks[0]).unwrap().name, "Main");
}

#[test]
fn a_pinned_engine_joins_at_once_when_it_is_no_longer_pinned() {
    let mut n = Net::new("peers-pinned", 2);
    let blocks = n.chain();
    n.run(3 * PEER_READ_MS);
    n.cores[1].set_pinned_by_hand(true);
    let now = n.now;
    n.cores[0]
        .rename_block(now, now, blocks[0], "Main")
        .unwrap();
    n.run(2 * PEER_GONE_MS);
    assert!(!n.all_alike());
    n.cores[1].set_pinned_by_hand(false);
    // Within two reads: sooner than the wait.
    n.run(2 * PEER_READ_MS);
    assert!(n.all_alike(), "{} {}", n.digest(0), n.digest(1));
}

/// Alert 47 of the order: kept beside the one that holds where both sides changed it apart.
#[test]
fn two_engines_both_ordering_blocks_apart_keep_one_order_and_name_the_other() {
    let mut n = Net::new("peers-orders", 2);
    let mut blocks = n.chain();
    let (now, a) = (n.now, n.id(0));
    blocks.push(n.cores[0].add_block(now, now, "Lobby", 2, a).unwrap());
    n.run(3 * PEER_READ_MS);
    assert!(n.all_alike());
    n.half[1] = 1;
    n.found();
    let now = n.now;
    let (first, second) = (
        [blocks[2], blocks[0], blocks[1]],
        [blocks[1], blocks[2], blocks[0]],
    );
    n.cores[0].set_block_order(now, now, &first, false).unwrap();
    n.cores[1]
        .set_block_order(now, now, &second, false)
        .unwrap();
    n.run(PEER_READ_MS);
    n.half[1] = 0;
    n.found();
    n.run(2 * PEER_READ_MS + 100);
    assert!(n.all_alike(), "{} {}", n.digest(0), n.digest(1));
    for i in 0..2 {
        let doc = n.cores[i].lines().unwrap().document.unwrap();
        assert_eq!(
            doc.block_order(),
            first,
            "{i}: the engine first in the chain"
        );
        assert_eq!(doc.kept_orders.len(), 1, "{i}");
        let order = n.alerts_of(i, AlertKind::LineVersions, "the order of blocks");
        assert_eq!(order.len(), 1, "{i}: {order:?}");
        assert!(
            order[0].contains("In use: Lobby, Stage amps, Foyer"),
            "{order:?}"
        );
        assert!(
            order[0].contains(
                "The other version: Foyer, Lobby, Stage amps. The other version is from Pi 2"
            ),
            "{i}: {order:?}"
        );
    }
}

/// Alert 47 of the order: one made here on an old copy, past what the document that came names.
#[test]
fn an_order_made_on_an_old_copy_and_lost_is_told() {
    use crate::dante::document::MAX_BEFORE;
    let mut n = Net::new("peers-order-lost", 2);
    let blocks = n.chain();
    n.run(3 * PEER_READ_MS);
    let file = crate::dante::store::DanteStore::beside(&n.dirs[1].file(), Mode::Normal);
    let old = n.cores[1].lines().unwrap().document.unwrap().clone();
    // Far ahead, from the second engine itself, and passed on.
    for k in 0..=MAX_BEFORE + 4 {
        let order = match k % 2 {
            0 => [blocks[1], blocks[0]],
            _ => [blocks[0], blocks[1]],
        };
        n.cores[1]
            .set_block_order(n.now, n.now, &order, false)
            .unwrap();
        n.step();
    }
    n.run(2 * PEER_READ_MS);
    assert!(n.all_alike());
    let far = n.cores[0].lines().unwrap().document.unwrap().block_order();
    // Its old copy back, apart, and ordered there once more.
    n.down(1);
    file.save(&old).unwrap();
    n.half[1] = 1;
    n.back(1);
    let lost = [blocks[1], blocks[0]];
    let lost = if far == lost {
        [blocks[0], blocks[1]]
    } else {
        lost
    };
    n.cores[1]
        .set_block_order(n.now, n.now, &lost, false)
        .unwrap();
    n.run(PEER_READ_MS);
    n.half[1] = 0;
    n.found();
    n.run(2 * PEER_READ_MS + 100);
    assert!(n.all_alike(), "{} {}", n.digest(0), n.digest(1));
    let doc = n.cores[1].lines().unwrap().document.unwrap();
    assert_eq!(doc.block_order(), far);
    assert!(doc.kept_orders.is_empty(), "too far behind to be kept");
    let told = n.alerts_of(1, AlertKind::LineVersions, "the order of blocks was");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains(&format!("more than {MAX_BEFORE} changes ahead")),
        "{told:?}"
    );
    let here = n.alerts_of(0, AlertKind::LineVersions, "the order of blocks");
    assert!(here.is_empty(), "nothing was lost there: {here:?}");
}
