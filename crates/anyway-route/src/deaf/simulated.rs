// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Engines on one simulated network, in simulated time: each has Anyway Stream's real clock state
//! machine and this module's guard, as the engine puts them together (engine.rs, judge_hearing),
//! and announces the grandmaster it is timed by. Announcements stand when their sender is gone.

use anyway_stream::browse::{SessionKey, Via};
use anyway_stream::clock::ClockModel;
use anyway_stream::ordinary_clock::{ClockConfig, OrdinaryClock, Role, Transmit};
use anyway_stream::proto::ptp::{self, Message, PortIdentity};
use anyway_stream::proto::sdp::Sdp;

use super::*;

const DOMAIN: u8 = 110;
const STEP_MS: u64 = 5;
const MS: i64 = 1_000_000;

fn gm(n: usize) -> ClockIdentity {
    ClockIdentity([0x02, 0, 0, 0, 0, 0, 0, n as u8])
}

fn port(n: usize) -> PortIdentity {
    PortIdentity {
        clock: gm(n),
        port: 1,
    }
}

/// What a machine's firewall lets through of PTP.
#[derive(Clone, Copy, PartialEq)]
enum Firewall {
    Open,
    /// Nothing, its own messages looped back included (Linux).
    DropsAll,
    /// Only its own messages.
    DropsOthers,
}

struct Station {
    clock: OrdinaryClock,
    /// An engine with a guard, or another maker's grandmaster.
    engine: bool,
    alive: bool,
    cable: bool,
    firewall: Firewall,
    service: usize,
    counts: ReceiveCounts,
    guard: Guard,
    timed_by: TimedBy,
    /// The grandmaster its announcement names.
    named: Option<ClockIdentity>,
    lines: Vec<(u64, String)>,
    /// How long it has had no time to send by now, and the longest it had none.
    no_clock_ms: u64,
    longest_no_clock_ms: u64,
    /// Its PTP time less the simulation's, and the largest change of that seen in one step.
    offset_ns: Option<i64>,
    largest_jump_ns: i64,
}

struct Network {
    now: u64,
    stations: Vec<Station>,
    /// Who led, each time that changed, among the stations that are up and on the cable.
    leaders: Vec<(u64, Vec<usize>)>,
}

fn announcement(from: usize, names: ClockIdentity) -> StreamEvent {
    let sdp = format!(
        "v=0\r\no=- 1 1 IN IP4 192.0.2.{from}\r\ns=a\r\nc=IN IP4 239.69.0.1/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 96\r\na=rtpmap:96 L24/48000/2\r\na=ptime:1\r\na=ts-refclk:ptp=IEEE1588-2008:{names}:{DOMAIN}\r\na=mediaclk:direct=0\r\n"
    );
    let from = IpAddr::V4(Ipv4Addr::new(192, 0, 2, from as u8));
    StreamEvent::Found {
        stream: Sdp::parse(&sdp).unwrap().streams().remove(0),
        from,
        via: Via::Sap,
        key: SessionKey::Sap {
            origin: from,
            session_id: 1,
        },
    }
}

/// An engine's clock as runner.rs starts it, each with a time of its own (`n` ms ahead).
fn clock(n: usize, serve: bool, now: u64) -> OrdinaryClock {
    let config = if serve {
        ClockConfig::by_quality(DOMAIN, port(n), false)
    } else {
        ClockConfig::follow_only(DOMAIN, port(n))
    };
    let ns = now as i64 * MS;
    OrdinaryClock::new(config, ClockModel::fixed(ns, ns + n as i64 * MS))
}

impl Station {
    fn new(clock: OrdinaryClock, engine: bool) -> Station {
        Station {
            clock,
            engine,
            alive: true,
            cable: true,
            firewall: Firewall::Open,
            service: 1,
            counts: ReceiveCounts::default(),
            guard: Guard::default(),
            timed_by: TimedBy::default(),
            named: None,
            lines: Vec::new(),
            no_clock_ms: 0,
            longest_no_clock_ms: 0,
            offset_ns: None,
            largest_jump_ns: 0,
        }
    }

    fn hear(&mut self, bytes: &[u8], own: bool, at_ns: i64) -> Vec<Transmit> {
        let shut = match self.firewall {
            Firewall::Open => false,
            Firewall::DropsAll => true,
            Firewall::DropsOthers => !own,
        };
        if !self.alive || shut || (!own && !self.cable) {
            return Vec::new();
        }
        // As PtpService counts them.
        let c = &mut self.counts;
        c.received += 1;
        match ptp::parse(bytes).unwrap().1 {
            Message::Announce(_) if own => c.own_announces += 1,
            _ if own => {}
            Message::Announce(_) => c.announces_heard += 1,
            Message::Sync { .. } => c.syncs_heard += 1,
            Message::FollowUp { .. } => c.follow_ups_heard += 1,
            Message::DelayResp { .. } => c.delay_resps_heard += 1,
            _ => {}
        }
        self.clock.handle_message(bytes, at_ns)
    }
}

impl Network {
    /// Engines 1 to `engines` (1 ranks best: alike but for the identity).
    fn new(engines: usize) -> Network {
        Network {
            now: 0,
            stations: (1..=engines)
                .map(|n| Station::new(clock(n, true, 0), true))
                .collect(),
            leaders: Vec::new(),
        }
    }

    fn at(&mut self, n: usize) -> &mut Station {
        &mut self.stations[n - 1]
    }

    fn deliver(&mut self, from: usize, sent: Vec<Transmit>) {
        let mut queue: Vec<(usize, Transmit)> = sent.into_iter().map(|t| (from, t)).collect();
        while let Some((from, t)) = queue.pop() {
            let at_ns = self.now as i64 * MS;
            if let Message::Announce(a) = ptp::parse(&t.bytes).unwrap().1 {
                if self.stations[from].engine {
                    // Never a better clock than it is: IEEE 1588-2019 7.6.2.5.
                    assert_eq!((a.priority1, a.clock_class), (250, 248), "{a:?}");
                }
            }
            if let Some(report) = t.report {
                let next = self.stations[from].clock.sent(report, at_ns);
                queue.extend(next.into_iter().map(|t| (from, t)));
            }
            let out = self.stations[from].cable;
            for to in 0..self.stations.len() {
                if to == from || out {
                    let next = self.stations[to].hear(&t.bytes, to == from, at_ns + 1_000);
                    queue.extend(next.into_iter().map(|t| (to, t)));
                }
            }
        }
    }

    /// Station `from` announces its stream to station `to`, if both are on the network.
    fn announce(&mut self, from: usize, to: usize) {
        let (a, b, now) = (&self.stations[from], &self.stations[to], self.now);
        if from == to || !(a.alive && a.cable && b.alive && b.cable) {
            return;
        }
        if let Some(names) = a.named {
            let own = Ipv4Addr::new(192, 0, 2, to as u8 + 1);
            self.stations[to]
                .timed_by
                .note(&[announcement(from + 1, names)], own, now);
        }
    }

    fn step(&mut self) {
        self.now += STEP_MS;
        let (now, ns) = (self.now, self.now as i64 * MS);
        for n in 0..self.stations.len() {
            if self.stations[n].alive {
                let sent = self.stations[n].clock.poll(ns);
                self.deliver(n, sent);
            }
        }
        for n in 0..self.stations.len() {
            let s = &mut self.stations[n];
            if !s.alive {
                continue;
            }
            let model = s.clock.clock();
            s.no_clock_ms = if model.is_none() {
                s.no_clock_ms + STEP_MS
            } else {
                0
            };
            s.longest_no_clock_ms = s.longest_no_clock_ms.max(s.no_clock_ms);
            let offset = model.map(|m| m.ptp_ns(ns) - ns);
            if let (Some(was), Some(is)) = (s.offset_ns, offset) {
                s.largest_jump_ns = s.largest_jump_ns.max((is - was).abs());
            }
            s.offset_ns = offset.or(s.offset_ns);
            // Once in 100 ms, as the engine's pass does it.
            if now % 100 != 0 || !s.engine {
                continue;
            }
            let status = s.clock.status();
            let reading = Reading {
                service: s.service,
                counts: s.counts,
                identity: gm(n + 1),
                master: status.role == Role::Master,
            };
            let linux = s.firewall != Firewall::DropsOthers;
            if let Some(line) = s
                .guard
                .judge(&reading, &s.timed_by, DOMAIN, linux, false, now)
            {
                s.lines.push((now, line));
                s.service += 1;
                s.counts = ReceiveCounts::default();
                s.clock = clock(n + 1, !s.guard.kept(), now);
            }
            // Its stream is announced anew when its grandmaster changes.
            let names = status.locked().then(|| status.grandmaster()).flatten();
            if names.is_some() && names != s.named {
                s.named = names;
                for to in 0..self.stations.len() {
                    self.announce(n, to);
                }
            }
        }
        let leaders = self.leading();
        if self.leaders.last().map(|(_, l)| l) != Some(&leaders) {
            self.leaders.push((now, leaders));
        }
    }

    fn leading(&self) -> Vec<usize> {
        let leads = |s: &Station| s.alive && s.cable && s.clock.status().role == Role::Master;
        (1..=self.stations.len())
            .filter(|n| leads(&self.stations[n - 1]))
            .collect()
    }

    fn run(&mut self, secs: u64) {
        for _ in 0..secs * 1_000 / STEP_MS {
            self.step();
        }
    }

    /// Runs until one leads and all have a clock, then starts the figures over.
    fn settle(&mut self) {
        self.run(60);
        assert_eq!(self.leading().len(), 1, "{:?}", self.leaders);
        self.leaders.clear();
        for s in &mut self.stations {
            assert!(!s.guard.kept(), "{:?}", s.lines);
            assert!(s.lines.is_empty(), "{:?}", s.lines);
            (s.longest_no_clock_ms, s.largest_jump_ns) = (0, 0);
        }
    }

    /// The program is started: a new clock, a new guard, and every announcement that stands.
    fn start(&mut self, n: usize) {
        let now = self.now;
        *self.at(n) = Station::new(clock(n, true, now), true);
        self.hear_announcements(n);
    }

    fn cable(&mut self, n: usize, on: bool) {
        self.at(n).cable = on;
        if on {
            self.hear_announcements(n);
            for to in 0..self.stations.len() {
                self.announce(n - 1, to);
            }
        }
    }

    fn hear_announcements(&mut self, n: usize) {
        for from in 0..self.stations.len() {
            self.announce(from, n - 1);
        }
    }

    /// The engines `who` never started their clock again, never saw their time jump by more than
    /// `jump_us`, and were never without a clock for longer than it takes to lock to the next
    /// leader: 1 to 2 s, which the sends are held through (PTP_LOSS_HOLD_MS).
    fn undisturbed(&self, who: &[usize], jump_us: i64) {
        for n in who {
            let s = &self.stations[n - 1];
            assert!(s.lines.is_empty(), "engine {n}: {:?}", s.lines);
            assert!(
                s.longest_no_clock_ms < crate::engine::PTP_LOSS_HOLD_MS,
                "engine {n} without a clock for {} ms",
                s.longest_no_clock_ms
            );
            assert!(
                s.largest_jump_ns <= jump_us * 1_000,
                "engine {n}'s time jumped by {} ns",
                s.largest_jump_ns
            );
        }
    }

    /// How often the lead went to another that kept it for 5 s: where several take over from one
    /// that is gone, the standard's comparison settles it within two of their Announces.
    fn changes(&self) -> usize {
        let ends = self.leaders.iter().skip(1).map(|(at, _)| *at);
        let mut sole = Vec::new();
        for ((from, l), to) in self.leaders.iter().zip(ends.chain([self.now])) {
            if l.len() == 1 && to - from >= 5_000 && sole.last() != Some(&l[0]) {
                sole.push(l[0]);
            }
        }
        sole.len()
    }
}

#[test]
fn the_leader_is_killed_and_another_leads_and_keeps_the_lead() {
    for engines in 2..=7 {
        let mut net = Network::new(engines);
        net.settle();
        let lead = net.leading()[0];
        net.at(lead).alive = false;
        net.run(300);
        let left: Vec<usize> = (1..=engines).filter(|n| *n != lead).collect();
        net.undisturbed(&left, 1);
        assert_eq!(net.changes(), 1, "{:?}", net.leaders);
        assert_eq!(net.leading().len(), 1);
        // It comes back as a new program, hears the one that leads now, and may take over.
        net.leaders.clear();
        net.start(lead);
        net.run(120);
        net.undisturbed(&left, 1);
        assert!(net.at(lead).lines.is_empty());
        let silent = net.at(lead).longest_no_clock_ms;
        assert!(silent < 5_000, "{silent}");
        assert_eq!(net.leading().len(), 1);
        assert!(net.changes() <= 2, "{:?}", net.leaders);
    }
}

#[test]
fn the_leaders_cable_is_out_for_five_minutes() {
    for engines in 2..=7 {
        let mut net = Network::new(engines);
        net.settle();
        let lead = net.leading()[0];
        net.cable(lead, false);
        net.run(300);
        let all: Vec<usize> = (1..=engines).collect();
        net.undisturbed(&all, 1);
        assert_eq!(net.changes(), 1, "{:?}", net.leaders);
        // Two lead for a moment; the standard's comparison settles it.
        net.leaders.clear();
        net.cable(lead, true);
        net.run(120);
        net.undisturbed(&all, 1);
        assert_eq!(net.leading().len(), 1);
        assert!(net.changes() <= 1, "{:?}", net.leaders);
    }
}

#[test]
fn two_leaders_die_one_after_the_other() {
    let mut net = Network::new(5);
    net.settle();
    let first = net.leading()[0];
    net.at(first).alive = false;
    net.run(60);
    let second = net.leading()[0];
    net.at(second).alive = false;
    net.run(300);
    let left: Vec<usize> = (1..=5).filter(|n| *n != first && *n != second).collect();
    net.undisturbed(&left, 1);
    assert_eq!(net.changes(), 2, "{:?}", net.leaders);
}

/// And a device that only sends goes on announcing a stream timed by it.
#[test]
fn a_grandmaster_of_another_make_dies_among_engines_only() {
    for engines in 1..=6 {
        let mut net = Network::new(engines);
        let dead = engines + 1;
        let config = ClockConfig::preferred(DOMAIN, port(dead), 128, 128);
        let own_time = ClockModel::fixed(0, 40 * MS);
        net.stations
            .push(Station::new(OrdinaryClock::new(config, own_time), false));
        net.settle();
        assert_eq!(net.leading(), [dead]);
        for n in 0..engines {
            let (own, now) = (Ipv4Addr::new(192, 0, 2, n as u8 + 1), net.now);
            let stands = announcement(20, gm(dead));
            net.stations[n].timed_by.note(&[stands], own, now);
        }
        net.at(dead).alive = false;
        net.run(600);
        let left: Vec<usize> = (1..=engines).collect();
        net.undisturbed(&left, 1);
        assert_eq!(net.changes(), 1, "{:?}", net.leaders);
    }
}

/// A living grandmaster times the streams, and one engine's firewall drops PTP: from its start,
/// it leads for the 5 s it takes to find out, each time it is tried again.
fn behind_a_firewall(firewall: Firewall) {
    let mut net = Network::new(3);
    net.settle();
    let deaf = 4;
    net.stations
        .push(Station::new(clock(deaf, true, net.now), true));
    net.at(deaf).firewall = firewall;
    net.hear_announcements(deaf);
    net.run(600);
    let (mut led, mut since) = (0, None);
    for (at, l) in &net.leaders {
        match (l.contains(&deaf), since) {
            (true, None) => since = Some(*at),
            (false, Some(from)) => (led, since) = (led + at - from, None),
            _ => {}
        }
    }
    assert!(since.is_none(), "it leads at the end: {:?}", net.leaders);
    let tries = net
        .at(deaf)
        .lines
        .iter()
        .filter(|(_, l)| l.contains("does not lead"))
        .count();
    assert!((1..=6).contains(&tries), "{:?}", net.at(deaf).lines);
    assert!(
        led <= tries as u64 * 6_000,
        "it led for {led} ms in {tries} tries"
    );
    assert!(net.at(deaf).lines[0].1.contains("firewall"));
    // The firewall is opened: it hears the leader, and follows it.
    net.at(deaf).firewall = Firewall::Open;
    net.run(400);
    assert!(!net.at(deaf).guard.kept());
    assert_eq!(net.leading().len(), 1);
    net.undisturbed(&[1, 2, 3], 1);
}

#[test]
fn a_firewall_that_drops_everything_keeps_the_engine_from_leading() {
    behind_a_firewall(Firewall::DropsAll);
}

#[test]
fn a_firewall_that_drops_only_the_others_keeps_the_engine_from_leading() {
    behind_a_firewall(Firewall::DropsOthers);
}

/// The firewall shuts while the engine runs. Linux tells it by its own messages, which stop too.
/// Elsewhere nothing tells it from a leader that died, and it leads, until a stream begins to
/// name the grandmaster it does not hear.
#[test]
fn a_firewall_that_shuts_while_the_engine_follows() {
    for firewall in [Firewall::DropsAll, Firewall::DropsOthers] {
        let mut net = Network::new(4);
        net.settle();
        let lead = net.leading()[0];
        let deaf = if lead == 4 { 3 } else { 4 };
        net.at(deaf).firewall = firewall;
        net.run(25);
        if firewall == Firewall::DropsAll {
            let lines = net.at(deaf).lines.clone();
            assert!(!lines.is_empty(), "{deaf} deaf: {:?}", net.leaders);
            assert!(lines[0].1.contains("not even its own"));
        } else {
            assert_eq!(net.leading().len(), 2, "{:?}", net.leaders);
            net.run(60);
            let late = Station::new(clock(5, true, net.now), true);
            net.stations.push(late);
            net.hear_announcements(5);
            net.run(30);
            assert!(net.at(deaf).lines[0].1.contains(&gm(lead).to_string()));
        }
        assert_eq!(net.leading(), [lead], "{:?}", net.leaders);
        // Nobody who hears both was ever drawn to the deaf one, which ranks behind.
        net.at(deaf).lines.clear();
        assert!(net.stations.iter().all(|s| s.lines.is_empty()));
    }
}
