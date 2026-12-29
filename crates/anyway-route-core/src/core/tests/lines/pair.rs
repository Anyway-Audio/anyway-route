// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Several computers with one document on one network, in steps of 10 ms: two of a chain, or two of
//! which one's disk is a copy of the other's. The simulation is the reviewer's of 2026-12-25: with
//! what was here then, two that started together both sent for ever (12 of 20 runs), or neither did
//! (12 of 20, with the window told before the report).

use super::*;
use crate::dante::document::tests::{computer, doc};
use crate::dante::store::DanteStore;

/// How a runner and a network behave, in milliseconds.
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// From one report on the path to the next.
    report: u64,
    /// From one window of listening to the next: where it is asked for closely, and else.
    early: u64,
    late: u64,
    /// From the open to the first packet.
    start: u64,
    /// From the join of the group to its first packet: a switch.
    join: u64,
    /// The window is told before the report of the same pass.
    heard_first: bool,
}

const USUAL: Timing = Timing {
    report: 100,
    early: 100,
    late: 1_000,
    start: 20,
    join: 0,
    heard_first: false,
};

struct Machine {
    d: Dir,
    c: Option<Core>,
    at: u8,
    id: Id,
    phase: u64,
    /// Its line's path, and when it was opened.
    open: Option<(SendSpec, u64)>,
    listens: Option<(u32, u64)>,
    how: Listening,
    /// Its ear has died: no window is told any more.
    deaf: bool,
    next_look: u64,
    next_report: u64,
    /// When its packets were on the network, from and to.
    sent: Vec<(u64, u64)>,
    /// Which half of a cut network it is on.
    half: u8,
    /// The channels it has audio for, a bit each, and from how long after the path is opened.
    has: u8,
    after: u64,
}

struct Net {
    all: Vec<Machine>,
    now: u64,
    t: Timing,
    ssrc: u32,
    /// How long nobody has sent, and more than one, in milliseconds.
    none: u64,
    both: u64,
    /// How long all that was sent was silent, though one of the computers has audio.
    silent: u64,
    /// Windows lost, in a hundred.
    loss: u64,
    random: Box<dyn FnMut() -> u64>,
}

impl Machine {
    fn sends(&self, now: u64, t: &Timing) -> bool {
        self.c.is_some() && self.open.as_ref().is_some_and(|o| now >= o.1 + t.start)
    }
    /// The channels that its packets have audio on.
    fn sounds(&self, now: u64) -> u8 {
        let open = self.open.as_ref();
        open.map_or(0, |o| if now >= o.1 + self.after { self.has } else { 0 })
    }
    fn stop(&mut self) {
        (self.c, self.open, self.listens) = (None, None, None);
    }
    fn alerts(&self) -> Vec<u8> {
        let c = self.c.as_ref().unwrap();
        c.health()
            .alerts()
            .iter()
            .map(|a| a.kind.number())
            .collect()
    }
}

impl Net {
    /// `n` computers of one chain, not started.
    fn new(tag: &str, n: u8, seed: u64, t: Timing) -> Net {
        crate::core::lines::SEVERAL.with(|s| s.set(true));
        let mut random = numbers(seed);
        let mut one = doc(1);
        one.chain.computers = (1..=n)
            .map(|k| Computer {
                id: computer(k),
                name: format!("C{k}"),
                ..Computer::default()
            })
            .collect();
        let machine = |k: u8| {
            let d = Dir::new(&format!("pair-{tag}-{seed}-{k}"));
            let mine = Document {
                own_id: Some(computer(k)),
                ..one.clone()
            };
            DanteStore::beside(&d.file(), Mode::Normal)
                .save(&mine)
                .unwrap();
            Machine {
                d,
                c: None,
                at: 10 + k,
                id: computer(k),
                phase: random() % 10 * 10,
                open: None,
                listens: None,
                how: Listening::Closely,
                deaf: false,
                next_look: 0,
                next_report: 0,
                sent: Vec::new(),
                half: 0,
                has: 3,
                after: 100,
            }
        };
        Net {
            all: (1..=n).map(machine).collect(),
            now: 0,
            t,
            ssrc: one.lines[0].ssrc(),
            none: 0,
            both: 0,
            silent: 0,
            loss: 0,
            random: Box::new(random),
        }
    }

    /// Two of which one's disk is a copy of the other's: one device ID, a chain of one.
    fn clones(tag: &str, seed: u64, t: Timing) -> Net {
        let mut net = Net::new(tag, 2, seed, t);
        crate::core::lines::SEVERAL.with(|s| s.set(false));
        for m in &mut net.all {
            m.id = computer(1);
            DanteStore::beside(&m.d.file(), Mode::Normal)
                .save(&doc(1))
                .unwrap();
        }
        net
    }

    fn boot(&mut self, i: usize) {
        let now = self.now;
        let m = &mut self.all[i];
        m.stop();
        let mut c = start(&m.d, now, false, m.id);
        c.set_own_address(host(m.at));
        m.c = Some(c);
    }

    fn take(&mut self, i: usize) {
        let (now, t) = (self.now, self.t);
        let m = &mut self.all[i];
        let acts = m.c.as_mut().map(Core::take_send_actions);
        for a in acts.into_iter().flatten() {
            match a {
                SendAction::Open { spec } => {
                    m.next_report = now + t.report;
                    m.open = Some((spec, now));
                }
                SendAction::Close { .. } => m.open = None,
                SendAction::Listen {
                    id,
                    at: Some(_),
                    how,
                } => {
                    // Asked for more or less closely, it goes on.
                    let since = m.listens.filter(|l| l.0 == id).map(|l| l.1);
                    m.listens = Some((id, since.unwrap_or(now)));
                    (m.how, m.next_look) = (how, now + 100);
                }
                SendAction::Listen { at: None, .. } => m.listens = None,
                _ => {}
            }
        }
    }

    fn clock(&mut self, i: usize, ptp: PtpState) {
        let now = self.now;
        if let Some(c) = self.all[i].c.as_mut() {
            c.send_clock(now, now, ptp);
        }
        self.take(i);
    }

    fn step(&mut self) {
        self.now += 10;
        let now = self.now;
        let on: Vec<bool> = self.all.iter().map(|m| m.sends(now, &self.t)).collect();
        match on.iter().filter(|on| **on).count() {
            0 => self.none += 10,
            1 => {}
            _ => self.both += 10,
        }
        let sounds = |m: &Machine| m.sounds(now) != 0;
        let could = self.all.iter().any(|m| m.c.is_some() && m.has != 0);
        if could && !self.all.iter().zip(&on).any(|(m, on)| *on && sounds(m)) {
            self.silent += 10;
        }
        for (m, on) in self.all.iter_mut().zip(on) {
            match m.sent.last_mut() {
                Some(last) if on && last.1 == now - 10 => last.1 = now,
                _ if on => m.sent.push((now, now)),
                _ => {}
            }
        }
        for i in 0..self.all.len() {
            let m = &self.all[i];
            if m.c.is_none() || !(now + m.phase).is_multiple_of(100) {
                continue;
            }
            let heard = self.window(i);
            for told in [self.t.heard_first, !self.t.heard_first] {
                match told {
                    true => self.look(i, &heard),
                    false => self.report(i),
                }
                self.take(i);
            }
            if let Some(c) = self.all[i].c.as_mut() {
                c.tick(now, now);
            }
            self.take(i);
        }
    }

    /// What machine `i` could hear in the 100 ms just past.
    fn window(&mut self, i: usize) -> Vec<LineHeard> {
        let (now, ssrc) = (self.now, self.ssrc);
        let Some((_, since)) = self.all[i].listens else {
            return Vec::new();
        };
        let from = (now - 100).max(since + self.t.join);
        let (half, own) = (self.all[i].half, self.all[i].at);
        let mut out = Vec::new();
        for m in &self.all {
            if m.half != half && m.at != own {
                continue;
            }
            let last = m.sent.iter().rev().take(3);
            let ms: u64 = last
                .map(|(a, b)| (*b).min(now).saturating_sub((*a).max(from)))
                .sum();
            if ms > 0 && (m.at == own || (self.random)() % 100 >= self.loss) {
                out.push(LineHeard {
                    heard: Heard {
                        from: host(m.at),
                        packets: ms as u32,
                        ssrc,
                        sequence: 1,
                        timestamp: now as u32 * 48,
                    },
                    sounds: m.sounds(now),
                    age: Some(60),
                });
            }
        }
        out
    }

    fn look(&mut self, i: usize, heard: &[LineHeard]) {
        let (now, t) = (self.now, self.t);
        let m = &mut self.all[i];
        let Some((id, _)) = m.listens.filter(|_| now >= m.next_look && !m.deaf) else {
            return;
        };
        m.next_look = now
            + match m.how {
                Listening::Closely => t.early,
                _ => t.late,
            };
        m.c.as_mut().unwrap().line_heard(now, now, id, heard, m.has);
    }

    fn report(&mut self, i: usize) {
        let (now, t) = (self.now, self.t);
        let m = &mut self.all[i];
        let (Some((spec, opened)), true) = (&m.open, now >= m.next_report) else {
            return;
        };
        m.next_report = now + t.report;
        let report = SendReport {
            open: true,
            sent: now.saturating_sub(opened + t.start),
            failed: 0,
            resyncs: 0,
            source_gaps: 0,
            late: 0,
            sdp: None,
            died: None,
            generation: spec.generation,
        };
        let id = spec.id;
        m.c.as_mut().unwrap().send_report(now, now, id, report);
    }

    fn run(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            self.step();
        }
    }

    fn zero(&mut self) {
        (self.none, self.both, self.silent) = (0, 0, 0);
    }

    fn count(&self) -> usize {
        let on = self.all.iter().filter(|m| m.sends(self.now, &self.t));
        on.count()
    }
}

fn timings() -> Vec<Timing> {
    vec![
        USUAL,
        Timing {
            heard_first: true,
            ..USUAL
        },
        Timing { join: 700, ..USUAL },
        Timing {
            report: 1_000,
            heard_first: true,
            ..USUAL
        },
        // One that looks once a second from the start.
        Timing {
            early: 1_000,
            ..USUAL
        },
    ]
}

#[test]
fn of_two_that_start_together_one_sends() {
    for t in timings() {
        for apart in [0, 50, 100, 300, 700, 1_000, 2_000] {
            for seed in 1..=6 {
                for clones in [false, true] {
                    let mut net = match clones {
                        true => Net::clones("start", seed, t),
                        false => Net::new("start", 2, seed, t),
                    };
                    net.boot(0);
                    net.run(apart);
                    net.boot(1);
                    net.run(15_000);
                    let what = format!("{t:?}, {apart} ms apart, seed {seed}");
                    assert_eq!(net.count(), 1, "{what}");
                    assert!(net.none <= 4_000, "{what}: nobody for {} ms", net.none);
                    assert!(net.both <= 4_000, "{what}: both for {} ms", net.both);
                }
            }
        }
    }
}

/// The one grandmaster of the network was started again: every computer's clock comes back at
/// nearly the same moment.
#[test]
fn of_two_whose_clock_comes_back_one_sends() {
    for within in [1, 100, 500, 1_000, 3_000] {
        for seed in 1..=8 {
            let mut net = Net::new("clock", 2, seed, USUAL);
            net.boot(0);
            net.run(3_000);
            net.boot(1);
            net.run(5_000);
            (0..2).for_each(|i| net.clock(i, PtpState::Unlocked));
            net.run(8_000);
            assert_eq!(net.count(), 0);
            let first = (net.random)() as usize % 2;
            net.clock(first, PtpState::Following);
            let wait = (net.random)() % within;
            net.run(wait);
            net.clock(1 - first, PtpState::Following);
            net.zero();
            net.run(15_000);
            assert_eq!(net.count(), 1, "within {within} ms, seed {seed}");
            assert!(net.none <= 2_000 && net.both <= 4_000);
        }
    }
}

#[test]
fn of_two_spares_one_takes_over() {
    for seed in 1..=20 {
        let mut net = Net::new("dies", 3, seed, USUAL);
        net.boot(0);
        net.run(3_000);
        net.boot(1);
        net.boot(2);
        net.run(5_000);
        assert_eq!(net.count(), 1);
        // Standing by is no fault, and is said as what it is.
        for m in &net.all[1..] {
            assert_eq!(m.alerts(), [0; 0]);
            let now = m.c.as_ref().unwrap().lines().unwrap();
            let line = &now.lines[0];
            let from = (line.standby, line.why.clone(), line.shared);
            assert_eq!(from, (Some(host(11)), None, None));
        }
        net.all[0].stop();
        net.zero();
        net.run(20_000);
        assert_eq!(net.count(), 1, "seed {seed}");
        assert!(net.none <= 600, "silent for {} ms", net.none);
        assert!(net.both <= 500, "both for {} ms", net.both);
    }
}

/// The second review: the listening of one that stood by ended, then the one that sent died. Nobody
/// sent for good, and nothing said so.
#[test]
fn one_that_stands_by_and_hears_nothing_says_so() {
    for clones in [false, true] {
        let mut net = match clones {
            true => Net::clones("deaf", 1, USUAL),
            false => Net::new("deaf", 2, 1, USUAL),
        };
        net.boot(0);
        net.run(3_000);
        net.boot(1);
        net.run(5_000);
        assert_eq!(net.count(), 1);
        net.all[1].deaf = true;
        net.run(20_000);
        let said = |net: &Net| -> String {
            let c = net.all[1].c.as_ref().unwrap();
            let all = c.health().alerts().iter();
            all.map(|a| a.text.clone()).collect::<Vec<_>>().join("; ")
        };
        assert!(
            said(&net).contains("nothing listens there"),
            "{}",
            said(&net)
        );
        assert!(!said(&net).contains("a copy of this one"), "{}", said(&net));
        net.all[0].stop();
        net.run(20_000);
        assert!(said(&net).contains("nothing listens there"));
        // It hears again: it takes over, and the word goes.
        net.all[1].deaf = false;
        net.run(20_000);
        assert_eq!((net.count(), said(&net)), (1, String::new()));
    }
}

/// The review of 2026-12-26: a port deaf to the source is enough, and two computers that start together
/// after a power cut. The one that hears it stood by, and the line was silent for good.
#[test]
fn the_one_that_has_the_audio_sends_whoever_starts_first() {
    for t in timings().into_iter().take(4) {
        for deaf in 0..2 {
            for apart in [0, 100, 700, 5_000] {
                for seed in 1..=4 {
                    let mut net = Net::new("hears", 2, seed, t);
                    net.all[deaf].has = 0;
                    net.boot(0);
                    net.run(apart);
                    net.boot(1);
                    net.run(12_000);
                    let what = format!("{t:?}, {deaf} deaf, {apart} ms apart, seed {seed}");
                    assert_eq!(net.count(), 1, "{what}");
                    assert!(net.all[1 - deaf].sends(net.now, &t), "{what}");
                    assert!(net.silent <= 6_500 + apart, "{what}: {} ms", net.silent);
                    net.zero();
                    net.run(60_000);
                    assert_eq!((net.count(), net.silent, net.both), (1, 0, 0), "{what}");
                }
            }
        }
    }
}

/// It also stops to hear it while it sends, or the source comes back for the other one alone. A third
/// computer changes nothing; and one that lacks a channel of two keeps the line, which is said.
#[test]
fn one_that_goes_deaf_gives_the_line_to_one_that_hears() {
    for n in [2, 3] {
        for seed in 1..=10 {
            let mut net = Net::new("goes-deaf", n, seed, USUAL);
            (0..usize::from(n)).for_each(|i| net.boot(i));
            net.run(10_000);
            net.zero();
            net.all[0].has = 0;
            net.run(10_000);
            assert!(net.count() == 1 && !net.all[0].sends(net.now, &USUAL));
            assert!(net.silent <= 4_000 && net.none == 0, "{} ms", net.silent);
            // Nobody hears it for a while.
            let last = usize::from(n) - 1;
            net.all.iter_mut().for_each(|m| m.has = 0);
            net.run(20_000);
            net.zero();
            net.all[last].has = 3;
            net.run(10_000);
            assert!(net.count() == 1 && net.all[last].sends(net.now, &USUAL));
            assert!(net.silent <= 4_000, "{} ms", net.silent);
        }
    }
    let mut net = Net::new("one-channel", 2, 1, USUAL);
    net.boot(0);
    net.run(3_000);
    net.boot(1);
    net.run(5_000);
    net.all[0].has = 1;
    net.run(20_000);
    assert!(net.count() == 1 && net.all[0].sends(net.now, &USUAL));
    let c = net.all[1].c.as_ref().unwrap();
    let said = &c.health().alerts()[0].text;
    let of = "a Dante line loses audio: 192.0.2.11 sends Anyway Out 1 (";
    assert!(said.starts_with(of), "{said}");
    assert!(said.contains("channel 2 silent"), "{said}");
}

/// Nothing is taken over from one that sends, however long it goes on and however many windows are
/// lost by chance. PAIRS_HOURS=100 for more.
#[test]
fn a_line_that_is_sent_is_not_taken_over() {
    let hours: u64 = std::env::var("PAIRS_HOURS").map_or(1, |v| v.parse().unwrap());
    for (seed, loss) in [(1, 0), (2, 1), (3, 5)] {
        let mut net = Net::new("quiet", 2, seed, USUAL);
        net.boot(0);
        net.run(3_000);
        net.boot(1);
        net.run(5_000);
        net.loss = loss;
        net.zero();
        net.run(hours * 3_600_000);
        // Four windows in a row lost by chance: one time in 160,000 where one in twenty is.
        let opens = net.both / 100;
        println!(
            "{hours} h, {loss} % of the windows lost: both sent for {} ms",
            net.both
        );
        assert!(
            opens <= if loss == 5 { 4 * hours } else { 0 },
            "{} ms",
            net.both
        );
        assert_eq!(net.none, 0);
    }
}

/// Both halves sent, as they should. Joined again, both did so for ever.
#[test]
fn of_two_halves_of_a_network_that_join_one_sends() {
    for seed in 1..=10 {
        let mut net = Net::new("cut", 2, seed, USUAL);
        net.boot(0);
        net.run(3_000);
        net.boot(1);
        net.run(5_000);
        net.all[1].half = 1;
        net.run(20_000);
        assert_eq!(net.count(), 2);
        net.all[1].half = 0;
        net.zero();
        net.run(10_000);
        assert_eq!(net.count(), 1, "seed {seed}");
        assert_eq!(net.none, 0, "without a gap");
        net.run(60_000);
        assert_eq!((net.count(), net.none), (1, 0));
        for m in &net.all {
            assert_eq!(m.alerts(), [0; 0]);
        }
    }
}

/// Joined again, the one without the audio covers the other's with silence until it gives way: its
/// packets have the same numbers. How long that is follows from the rule's own times (docs/dante-lines-file.md).
#[test]
fn one_without_the_audio_gives_way_soon_after_two_halves_join() {
    let mut worst = 0;
    for lacks in 0..2 {
        for after in (0..1_000).step_by(70) {
            let mut net = Net::new("heal", 2, 1 + after, USUAL);
            net.boot(0);
            net.run(3_000);
            net.boot(1);
            net.run(5_000);
            let now = net.now;
            for m in &mut net.all {
                let c = m.c.as_mut().unwrap();
                let uid = c.lines().unwrap().lines[0].line.uid;
                let to = Some(source("Mic", 1));
                c.route_line(now, now, uid, 1, to).unwrap();
            }
            net.all[1].half = 1;
            net.all[lacks].has = 0;
            net.run(20_000 + after);
            assert_eq!(net.count(), 2);
            net.all[1].half = 0;
            net.zero();
            net.run(5_000);
            assert!(net.count() == 1 && !net.all[lacks].sends(net.now, &USUAL));
            worst = worst.max(net.both);
        }
    }
    println!("both sent for {worst} ms at worst");
    assert!(worst <= 700, "both sent for {worst} ms");
}

/// It kept a healthy one from taking over, and nobody sent for 38 to 88 % of the time.
#[test]
fn one_that_restarts_again_and_again_loses_its_place() {
    for (up, down) in [
        (3_000, 1_000),
        (3_000, 3_000),
        (2_000, 4_000),
        (1_200, 4_500),
    ] {
        let mut net = Net::new("restarts", 2, 3, USUAL);
        net.boot(0);
        net.run(5_000);
        net.boot(1);
        net.run(5_000);
        net.zero();
        let from = net.now;
        for _ in 0..120_000 / (up + down) {
            net.all[0].stop();
            net.run(down);
            net.boot(0);
            net.run(up);
        }
        let all = net.now - from;
        assert!(
            net.none * 100 <= all * 3 && net.both * 100 <= all * 3,
            "up {up}, down {down}: nobody for {} ms, both for {} ms of {all}",
            net.none,
            net.both
        );
    }
}

/// Computers stop, start, are cut off and lose their clock, and windows of listening are lost; then
/// there is peace.
fn history(seed: u64) -> Result<(), String> {
    let mut random = numbers(seed * 7 + 1);
    let mut pick = |of: &[u64]| of[(random() % of.len() as u64) as usize];
    let t = Timing {
        report: pick(&[100, 300, 1_000]),
        early: pick(&[100, 200, 500]),
        late: pick(&[100, 1_000]),
        start: pick(&[0, 20, 200]),
        join: pick(&[0, 0, 200, 700]),
        heard_first: pick(&[0, 1]) == 1,
    };
    let n = 2 + u8::from(seed.is_multiple_of(3));
    let mut net = match seed % 4 {
        1 => Net::clones("random", seed, t),
        _ => Net::new("random", n, seed, t),
    };
    net.loss = pick(&[0, 0, 5, 30]);
    let k = net.all.len();
    for _ in 0..25 {
        let i = (random() % k as u64) as usize;
        match random() % 6 {
            0 => net.all[i].stop(),
            1 | 2 => net.boot(i),
            3 => net.all[i].half = 1,
            4 => net.all.iter_mut().for_each(|m| m.half = 0),
            _ => {
                net.clock(i, PtpState::Unlocked);
                net.run(random() % 2_000);
                net.clock(i, PtpState::Following);
            }
        }
        net.run(random() % 9_000);
    }
    net.all.iter_mut().for_each(|m| m.half = 0);
    net.loss = 0;
    for i in 0..k {
        if net.all[i].c.is_none() {
            net.boot(i);
        }
    }
    net.run(20_000);
    net.zero();
    net.run(40_000);
    let end = (net.count(), net.none, net.both);
    // One of two with a copied disk that both sent on two sides of a cut goes on, and so does the other:
    // nobody takes a line from the only computer that is to carry it. Both say so.
    let told = || net.all.iter().all(|m| m.alerts() == [39]);
    match end {
        (1, 0, 0) => Ok(()),
        (2, 0, _) if seed % 4 == 1 && told() => Ok(()),
        _ => Err(format!("seed {seed}, {t:?}: {end:?}")),
    }
}

#[test]
fn after_any_history_exactly_one_sends() {
    // By hand: PAIRS_FROM=1 PAIRS=1000 cargo test --release -p anyway-route-core exactly_one_sends
    let of = |n: &str, d| {
        let given = std::env::var(n).ok().and_then(|v| v.parse().ok());
        given.unwrap_or(d)
    };
    let first = of("PAIRS_FROM", 1u64);
    let wrong: Vec<String> = (first..first + of("PAIRS", 40))
        .filter_map(|seed| history(seed).err())
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}
