// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Dante lines in the core: by hand first, then over random networks. The runner is played by
//! a small model: units send to groups, a session takes the packets of the one sender it was told
//! to, and a line sends on what it was told to take from where.

use super::*;
use crate::dante::document::tests::{device, numbers, receiver, source};
use crate::dante::document::{Computer, Document, Holds, Id, LineError, BLOCK_KEYWORDS};
use crate::dante::line::{ReceiverState, SourceState, GONE_MS, LEADER_FIRST_MS, LOOK_FIRST_MS};
use crate::dante::store::DANTE_FILE;
use crate::network::{ClockState, FoundEngine, CAP_DANTE_FOUND};
use crate::resolve::{Heard, LineHeard, Look, StreamClockWhy, LISTEN_MS};
use crate::send_state::{Carried, Feed, Listening, SendSpec, LINE_WATCH_MS};

const HOST: u8 = 200;
const OWN: Id = Id([0x5a; 16]);

fn host(n: u8) -> Ipv4Addr {
    Ipv4Addr::new(192, 0, 2, n)
}

fn group(n: u8) -> Ipv4Addr {
    Ipv4Addr::new(239, 10, 0, n)
}

/// Which clock a unit follows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Clock {
    Ours,
    OtherLeader,
    OtherDomain,
    Its,
}

#[derive(Clone, Debug)]
struct Unit {
    name: String,
    host: u8,
    group: u8,
    session: u64,
    clock: Clock,
    /// When it left the engine's clock for another leader.
    left_ms: Option<u64>,
    on: bool,
    /// Its rate, and the frames of a packet.
    format: (u32, u32),
    /// The gateway that announces it.
    by: Option<u8>,
}

impl Unit {
    fn new(name: &str, n: u8) -> Unit {
        Unit {
            name: name.into(),
            host: n,
            group: n,
            session: u64::from(n),
            clock: Clock::Ours,
            left_ms: None,
            on: true,
            format: (48_000, 48),
            by: None,
        }
    }
    fn stream(&self) -> StreamInfo {
        let ptp = |last, domain| RefClock::Ptp {
            grandmaster: ClockIdentity([0x02, 0, 0, 0xff, 0xfe, 0, 0, last]),
            domain,
        };
        StreamInfo {
            origin: host(self.host),
            session_id: self.session,
            destination: group(self.group),
            ref_clock: match self.clock {
                Clock::Ours => ptp(1, 0),
                Clock::OtherLeader => ptp(9, 0),
                Clock::OtherDomain => ptp(1, 5),
                Clock::Its => RefClock::Local,
            },
            sample_rate: self.format.0,
            frames_per_packet: self.format.1,
            ..super::stream(&self.name)
        }
    }
    fn key(&self) -> String {
        let by = self
            .by
            .map_or(String::new(), |g| format!(" by {}", host(g)));
        format!("sap {} {}{by}", host(self.host), self.session)
    }
}

/// What becomes of the audio that a line is to send on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Relay {
    Goes,
    Late,
    Lost,
    NotHeld,
    NoTap,
    /// The runner says nothing of the channels.
    NoWord,
    /// One packet in fifty is late.
    SomeLate,
    /// One frame in two hundred is late.
    FewLate,
    /// One packet in fifty is not.
    MostLate,
    /// It stays with the source it had.
    Old,
}

struct Session {
    at: Ipv4Addr,
    from: Option<Ipv4Addr>,
    listening: bool,
    by_ptp: bool,
    last_ms: Option<u64>,
}

struct Rig {
    d: Dir,
    c: Core,
    now: u64,
    units: Vec<Unit>,
    /// Others that send to a group without a word.
    strangers: Vec<(u8, Ipv4Addr)>,
    announced: BTreeMap<String, (StreamInfo, u64)>,
    sessions: BTreeMap<u32, Session>,
    /// Where else a source is listened to, beside what plays.
    beside: BTreeMap<u32, Ipv4Addr>,
    joins: usize,
    /// The sends that are open, with how many packets left.
    open: BTreeMap<u32, (SendSpec, u64)>,
    opened: usize,
    listens: BTreeMap<u32, (Ipv4Addr, Listening)>,
    /// Other computers that send a line: from where, to where, its SSRC.
    others: Vec<(u8, Ipv4Addr, u32)>,
    /// The channels that those have sound on, a bit each.
    others_sound: u8,
    routes: BTreeMap<u32, Vec<Option<(u32, u16)>>>,
    device: bool,
    looks: u64,
    /// What a report says of the session's clock, where a test has it otherwise than the units.
    clock_why: Option<StreamClockWhy>,
    /// Announcements are not repeated.
    quiet: bool,
    /// Nothing listens on the lines' groups; no path opens.
    deaf: bool,
    broken: bool,
    /// Of a hundred packets, how many leave late.
    late: u64,
    /// The path of the lines leaves from an address the engine was not given.
    odd_address: bool,
    relay: Relay,
    /// How late the sources' audio is measured to be, in ms.
    source_late_ms: Option<u32>,
    /// The channels of each open line, as the runner counts them.
    carried: BTreeMap<u32, Vec<Carried>>,
    /// Why no session can run.
    failed: Option<String>,
}

/// The log, as every test here has it: whatever is said names a device, a stream or an address in a
/// marked part alone, and knows where it is filed.
struct Marks;

impl Sink for Marks {
    fn line(&self, _id: u32, l: crate::line::Line) {
        let (mut open, mut at) = (String::new(), 0);
        for m in l.marks() {
            open += &l[at..m.start];
            // What stood on both sides of it is no word.
            open.push('|');
            at = m.end;
        }
        open += &l[at..];
        let words: Vec<&str> = open
            .split(|c: char| !(c.is_alphanumeric() || "-.".contains(c)))
            .map(|w| w.trim_matches('.'))
            .collect();
        for w in &words {
            let named = [
                "X", "Y", "Z", "Mic", "Stage", "Desk", "Box", "Amp", "Studio", "Booth", "Out",
            ];
            let address = w.parse::<Ipv4Addr>().is_ok_and(|a| !a.is_multicast());
            let id = w.len() == 32 || w.matches('-').count() == 7;
            assert!(!named.contains(w) && !address && !id, "{w:?} in {l:?}");
        }
        let whole = |m: &crate::line::Mark| {
            m.kind == crate::line::Kind::Other && m.end - m.start == l.len()
        };
        assert!(!l.marks().iter().any(whole), "nobody marked {l:?}");
        assert!(l.area != Area::Engine || l.starts_with("engine "), "{l:?}");
    }
}

fn start(d: &Dir, now: u64, device: bool, aid: Id) -> Core {
    let mut c = Core::open(
        Store::at(d.file()),
        Some(Arc::new(Marks)),
        "Studio A",
        None,
        (1..=4).map(|n| format!("Out {n}")).collect(),
        device,
        now,
        now,
    );
    c.set_clock(ClockState {
        locked: true,
        leader: Some("02-00-00-FF-FE-00-00-01".into()),
        ..ClockState::default()
    });
    c.send_link(now, now, LinkKind::Wired);
    c.send_clock(now, now, PtpState::Following);
    let identity = Identity {
        aid: aid.0,
        caps: ENGINE_CAPS,
    };
    c.carry_lines(now, now, identity, host(HOST));
    c
}

impl Rig {
    /// An engine with no sound device, on a network of these units, past its first look for other
    /// systems' lines.
    fn new(tag: &str, units: &[Unit]) -> Rig {
        let d = Dir::new(tag);
        let c = start(&d, 0, false, OWN);
        let mut r = Rig {
            d,
            c,
            now: 0,
            units: Vec::new(),
            strangers: Vec::new(),
            announced: BTreeMap::new(),
            sessions: BTreeMap::new(),
            beside: BTreeMap::new(),
            joins: 0,
            open: BTreeMap::new(),
            opened: 0,
            listens: BTreeMap::new(),
            others: Vec::new(),
            others_sound: 0,
            routes: BTreeMap::new(),
            device: false,
            looks: 0,
            clock_why: None,
            quiet: false,
            deaf: false,
            broken: false,
            late: 0,
            odd_address: false,
            relay: Relay::Goes,
            source_late_ms: Some(6),
            carried: BTreeMap::new(),
            failed: None,
        };
        for u in units {
            r.come(u.clone());
        }
        r.run(LOOK_FIRST_MS);
        r
    }

    /// The engine is started again on the same files; the announcements come at once.
    fn restart(&mut self) {
        let now = self.now;
        self.c.stopping(now, now);
        self.sessions.clear();
        self.beside.clear();
        self.open.clear();
        self.listens.clear();
        self.routes.clear();
        self.announced.clear();
        self.c = start(&self.d, now, self.device, OWN);
        for i in 0..self.units.len() {
            self.announce(i);
        }
    }

    fn come(&mut self, u: Unit) -> usize {
        self.units.push(u);
        self.announce(self.units.len() - 1);
        self.units.len() - 1
    }

    fn announce(&mut self, i: usize) {
        let u = self.units[i].clone();
        if !u.on {
            return;
        }
        let (key, stream) = (u.key(), u.stream());
        let known = self.announced.get(&key).is_some_and(|(s, _)| *s == stream);
        self.announced
            .insert(key.clone(), (stream.clone(), self.now));
        if !known {
            let sighting = Sighting {
                keywords: None,
                stream,
                key,
                heard_from: Some(host(u.by.unwrap_or(u.host))),
                second: None,
                addresses: Vec::new(),
            };
            self.c.found(self.now, self.now, sighting);
        }
    }

    fn withdraw(&mut self, key: &str) {
        if self.announced.remove(key).is_some() {
            self.c.lost(self.now, self.now, key);
        }
    }

    fn take(&mut self) {
        for act in self.c.take_actions() {
            match act {
                Action::Join {
                    id,
                    stream,
                    from,
                    listen,
                    stream_clock,
                    ..
                } => {
                    self.joins += 1;
                    let last_ms = self.sessions.get(&id).and_then(|s| s.last_ms);
                    let session = Session {
                        at: stream.destination,
                        from: from[0],
                        listening: listen,
                        by_ptp: !stream_clock,
                        last_ms,
                    };
                    self.sessions.insert(id, session);
                }
                Action::Leave { id } => {
                    self.sessions.remove(&id);
                    self.beside.remove(&id);
                }
                Action::Beside { id, stream } => {
                    self.beside.remove(&id);
                    if let Some(s) = stream {
                        self.beside.insert(id, s.destination);
                    }
                }
                _ => {}
            }
        }
        for act in self.c.take_send_actions() {
            match act {
                SendAction::Open { spec } => {
                    self.opened += 1;
                    self.routes.remove(&spec.id);
                    let Feed::Line { channels, .. } = spec.feed else {
                        panic!("no line");
                    };
                    let none = vec![Carried::default(); channels.into()];
                    self.carried.insert(spec.id, none);
                    self.open.insert(spec.id, (spec, 0));
                }
                SendAction::Close { id, .. } => {
                    self.open.remove(&id);
                }
                SendAction::Listen {
                    id,
                    at: Some(at),
                    how,
                } => {
                    self.listens.insert(id, (at.0, how));
                }
                SendAction::Listen { id, at: None, .. } => {
                    self.listens.remove(&id);
                }
                SendAction::Routes(r) => {
                    self.routes.insert(r.line, r.channels);
                }
                _ => {}
            }
        }
    }

    /// The unit whose audio session `id` takes now.
    fn taken(&self, id: u32) -> Option<usize> {
        let s = self.sessions.get(&id).filter(|s| !s.listening)?;
        let is = |u: &Unit| u.on && group(u.group) == s.at && s.from == Some(host(u.host));
        self.units.iter().position(is)
    }

    /// What each channel of a line puts on the network now: a unit's audio, and which channel.
    fn audio(&self, line: u32) -> Vec<Option<(usize, u16)>> {
        if !self.open.contains_key(&line) {
            return Vec::new();
        }
        let routes = self.routes.get(&line).cloned().unwrap_or_default();
        let of = |r: Option<(u32, u16)>| {
            let (id, channel) = r?;
            Some((self.taken(id)?, channel))
        };
        routes.into_iter().map(of).collect()
    }

    fn heard_at(&self, at: Ipv4Addr) -> Vec<Heard> {
        let units = self.units.iter().enumerate();
        let units = units.filter(|(_, u)| u.on && group(u.group) == at);
        let units = units.map(|(i, u)| (host(u.host), i as u32));
        let others = self.strangers.iter().filter(|(_, g)| *g == at);
        let copies = self.others.iter().filter(|(_, g, _)| *g == at);
        units
            .chain(others.map(|(h, _)| (host(*h), 1_000)))
            .chain(copies.map(|(h, _, ssrc)| (host(*h), *ssrc)))
            .map(|(from, ssrc)| Heard {
                from,
                packets: LISTEN_MS as u32,
                ssrc,
                sequence: self.now as u16,
                timestamp: (self.now as u32).wrapping_mul(48),
            })
            .collect()
    }

    /// 100 ms: the audio side's reports, then the tick.
    fn step(&mut self) {
        self.now += 100;
        let now = self.now;
        self.take();
        if now.is_multiple_of(30_000) && !self.quiet {
            for i in 0..self.units.len() {
                self.announce(i);
            }
        }
        let old = |t: &u64| now - t > 300_000;
        let old = self.announced.iter().filter(|(_, (_, t))| old(t));
        let old: Vec<String> = old.map(|(k, _)| k.clone()).collect();
        old.iter().for_each(|k| self.withdraw(k));
        self.take();
        let ids: Vec<u32> = self.sessions.keys().copied().collect();
        for id in ids {
            let plays = self.taken(id).is_some();
            let routed = self.routes.iter().any(|(line, r)| {
                self.open.contains_key(line) && r.iter().flatten().any(|(s, _)| *s == id)
            });
            let mapped = self.device && self.c.patch().get(id).is_some_and(|s| !s.map.is_empty());
            let Some(s) = self.sessions.get_mut(&id) else {
                continue;
            };
            if plays {
                s.last_ms = Some(now);
            }
            let (at, by_ptp, last) = (s.at, s.by_ptp, s.last_ms);
            self.looks += 1;
            let why = (!by_ptp)
                .then_some(StreamClockWhy::Other)
                .or(self.clock_why);
            let report = Report {
                playing: plays && (routed || mapped),
                packet_age_ms: last.map(|t| now - t),
                ptp: Some(why.is_none()),
                stream_clock_why: why,
                look: Look {
                    number: self.looks,
                    paths: [self.heard_at(at), Vec::new()],
                },
                failed: self.failed.clone(),
                beside: self.beside.get(&id).map(|at| crate::resolve::Window {
                    number: self.looks,
                    heard: self.heard_at(*at),
                }),
                ..heard(0)
            };
            self.c.report(now, now, id, report);
            self.take();
        }
        self.relay();
        for (id, (spec, sent)) in &mut self.open {
            *sent += if self.broken { 0 } else { 100 };
            let report = SendReport {
                open: true,
                sent: *sent,
                failed: 0,
                resyncs: 0,
                source_gaps: 0,
                late: *sent * self.late / 100,
                sdp: None,
                died: None,
                generation: spec.generation,
            };
            self.c.send_report(now, now, *id, report);
        }
        for (id, (at, how)) in self.listens.clone() {
            if self.deaf {
                break;
            }
            let every = match how {
                Listening::Closely => 100,
                Listening::Steadily => 1_000,
                Listening::Seldom => LINE_WATCH_MS,
            };
            if !now.is_multiple_of(every) {
                continue;
            }
            let mut heard = self.heard_at(at);
            if let Some((spec, _)) = self.open.get(&id) {
                let Feed::Line { ssrc, .. } = spec.feed else {
                    panic!("no line");
                };
                heard.push(Heard {
                    from: host(if self.odd_address { 201 } else { HOST }),
                    packets: 100,
                    ssrc,
                    sequence: 0,
                    timestamp: 0,
                });
            }
            let of = |heard: Heard| LineHeard {
                heard,
                sounds: match self.others.iter().any(|o| host(o.0) == heard.from) {
                    true => self.others_sound,
                    false => 0,
                },
                age: None,
            };
            let heard: Vec<LineHeard> = heard.into_iter().map(of).collect();
            self.c.line_heard(now, now, id, &heard, 0);
        }
        self.c.tick(now, now);
        self.take();
    }

    /// 100 ms of each open line's channels.
    fn relay(&mut self) {
        const FRAMES: u64 = 4_800;
        let lines: Vec<(u32, u64)> = self
            .open
            .iter()
            .map(|(i, (s, _))| (*i, s.generation))
            .collect();
        for (id, generation) in lines {
            let routes = self.routes.get(&id).cloned().unwrap_or_default();
            let audio = self.audio(id);
            let Some(all) = self.carried.get_mut(&id) else {
                continue;
            };
            for (n, c) in all.iter_mut().enumerate() {
                let to = routes.get(n).copied().flatten();
                c.no_tap = None;
                c.late_ms = self.source_late_ms;
                if self.relay == Relay::Old && c.from.is_some() {
                    c.audio += FRAMES;
                    continue;
                }
                c.from = to;
                if to.is_none() {
                    continue;
                }
                match self.relay {
                    Relay::Late => c.late += FRAMES,
                    Relay::Lost => c.lost += FRAMES,
                    Relay::NoTap => {
                        c.from = None;
                        c.no_tap = Some("its session is not timed by PTP yet".into());
                    }
                    _ if audio.get(n).copied().flatten().is_none()
                        || self.relay == Relay::NotHeld =>
                    {
                        c.not_held += FRAMES;
                    }
                    Relay::MostLate => {
                        c.late += FRAMES - FRAMES / 50;
                        c.audio += FRAMES / 50;
                    }
                    Relay::FewLate => {
                        c.late += FRAMES / 200;
                        c.audio += FRAMES - FRAMES / 200;
                    }
                    Relay::SomeLate => {
                        c.late += FRAMES / 50;
                        c.audio += FRAMES - FRAMES / 50;
                    }
                    _ => c.audio += FRAMES,
                }
            }
            if self.relay != Relay::NoWord {
                self.c.line_carries(self.now, id, generation, all);
            }
        }
    }

    fn run(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            self.step();
        }
    }

    fn add(&mut self, n: u8) -> Id {
        self.c.add_line(self.now, self.now, receiver(n), 2).unwrap()
    }

    fn route(&mut self, uid: Id, channel: u16, to: Option<(&str, u16)>) {
        let to = to.map(|(name, from)| source(name, from));
        let (now, c) = (self.now, &mut self.c);
        c.route_line(now, now, uid, channel, to).unwrap();
        self.take();
    }

    /// The send of the only line that is open.
    fn line(&self) -> u32 {
        assert_eq!(self.open.len(), 1);
        *self.open.keys().next().unwrap()
    }

    fn states(&self, uid: Id) -> Vec<SourceState> {
        let now = self.c.lines().unwrap();
        let line = now.lines.iter().find(|l| l.line.uid == uid).unwrap();
        line.channels.iter().map(|c| c.0).collect()
    }

    fn receiver_state(&self) -> ReceiverState {
        self.c.lines().unwrap().lines[0].receiver.clone()
    }

    fn alert(&self, kind: AlertKind) -> Option<String> {
        let mut all = self.c.health().alerts().iter();
        all.find(|a| a.kind == kind).map(|a| a.text.clone())
    }

    /// The alert of this kind whose text names `what`.
    fn alert_of(&self, kind: AlertKind, what: &str) -> Option<String> {
        let all = self.c.health().alerts().iter();
        let mut all = all.filter(|a| a.kind == kind && a.text.contains(what));
        all.next().map(|a| a.text.clone())
    }

    fn kept(&self) -> Option<Document> {
        let text = std::fs::read_to_string(self.d.0.join(DANTE_FILE)).ok()?;
        Some(Document::parse(&text).unwrap())
    }
}

#[test]
fn an_engine_without_lines_writes_no_file_and_one_with_lines_keeps_them() {
    let mut r = Rig::new("lines-file", &[]);
    assert_eq!(r.kept(), None);
    assert!(r.c.lines().unwrap().lines.is_empty());
    // Refused, it leaves none either.
    let nobody = r.c.add_line(r.now, r.now, receiver(1), 9);
    assert_eq!(nobody, Err(Refused::Line(LineError::BadChannels(9))));
    assert_eq!(r.kept(), None);
    assert!(r.c.lines().unwrap().document.is_none());
    let uid = r.add(1);
    let kept = r.kept().unwrap();
    assert_eq!(kept.lines[0].uid, uid);
    assert_eq!((kept.own_id, kept.chain.computers[0].id), (Some(OWN), OWN));
    assert_eq!(r.c.patch(), &saved(&r.d), "the patch knows nothing of it");
}

/// Another system's block, by what its description says (a=keywds); a stream of another make named
/// as beta.8 named its lines, by what its own says.
#[test]
fn another_systems_block_is_found_by_its_keywords_not_its_name() {
    let d = Dir::new("lines-by-keywords");
    let mut c = start(&d, 1_000, false, OWN);
    let now = 1_000 + LOOK_FIRST_MS;
    let mut named = Unit::new("Anyway Out 1", 30).stream();
    named.destination = "239.69.40.2".parse().unwrap();
    let other = Sighting {
        stream: named,
        keywords: Some("Stage".into()),
        ..sighting("x")
    };
    c.found(7_000, 7_000, other);
    let mut block = Unit::new("Stage amps", 31).stream();
    block.destination = "239.69.40.3".parse().unwrap();
    let block = Sighting {
        stream: block,
        keywords: Some(BLOCK_KEYWORDS.into()),
        ..sighting("y")
    };
    let key = block.key.clone();
    c.found(7_000, 7_000, block);
    let refused = c.add_line(now, now, receiver(1), 2).unwrap_err();
    let said = refused.to_string();
    assert!(
        said.starts_with("192.0.2.31 carries the Dante lines (Stage amps): add it there"),
        "{said}"
    );
    // Without it, "Anyway Out 1" is anybody's stream.
    c.lost(now, now, &key);
    c.add_line(now, now, receiver(1), 2).unwrap();
}

#[test]
fn an_engine_looks_for_other_lines_before_it_numbers_one() {
    let d = Dir::new("lines-first");
    let mut c = start(&d, 1_000, false, OWN);
    let early = c.add_line(6_000, 6_000, receiver(1), 2).unwrap_err();
    assert_eq!(early.to_string(), "Looking for other lines first (30 s)");
    let mut theirs = Unit::new("Anyway Out 1", 30).stream();
    theirs.destination = "239.69.40.2".parse().unwrap();
    let sighting = Sighting {
        stream: theirs,
        ..sighting("x")
    };
    let key = sighting.key.clone();
    c.found(7_000, 7_000, sighting);
    // Another computer carries lines: none is made here while they are announced.
    let now = 1_000 + LOOK_FIRST_MS;
    let refused = c.add_line(now, now, receiver(1), 2).unwrap_err();
    let said = refused.to_string();
    assert!(
        said.starts_with("192.0.2.30 carries the Dante lines (Anyway Out 1): add it there"),
        "{said}"
    );
    c.lost(now, now, &key);
    c.add_line(now, now, receiver(1), 2).unwrap();
    // One that has some goes on, past the numbers of others.
    let mut theirs = Unit::new("Anyway Out 2", 30).stream();
    theirs.destination = "239.69.40.2".parse().unwrap();
    let two = Sighting {
        keywords: None,
        stream: theirs,
        key: "y".into(),
        heard_from: None,
        second: None,
        addresses: Vec::new(),
    };
    c.found(now, now, two);
    c.add_line(now, now, receiver(2), 2).unwrap();
    let lines = c.lines().unwrap().lines;
    let numbers: Vec<u16> = lines.iter().map(|l| l.line.number).collect();
    assert_eq!(numbers, [1, 3]);
}

/// It is sent with silence from the start, and a change of routes opens and closes nothing.
#[test]
fn a_line_runs_with_no_route_and_a_route_change_opens_and_closes_nothing() {
    let mut r = Rig::new(
        "lines-run",
        &[Unit::new("Stage : 1", 1), Unit::new("Desk : 1", 2)],
    );
    let uid = r.add(1);
    r.run(3_000);
    let line = r.line();
    assert!(matches!(
        r.open[&line].0.feed,
        Feed::Line { channels: 2, .. }
    ));
    let send = |r: &Rig| r.c.lines().unwrap().lines[0].send.unwrap().fine;
    assert_eq!(send(&r), SendFine::Sending);
    assert_eq!(r.states(uid), [SourceState::None; 2]);
    assert_eq!(r.audio(line), []);
    assert!(r.sessions.is_empty());

    r.route(uid, 1, Some(("Stage : 1", 2)));
    r.run(3_000);
    assert_eq!(r.audio(line), [Some((0, 2)), None]);
    assert_eq!(r.states(uid), [SourceState::Sent, SourceState::None]);
    r.route(uid, 2, Some(("Desk : 1", 1)));
    r.route(uid, 1, Some(("Desk : 1", 2)));
    r.run(3_000);
    assert_eq!(r.audio(line), [Some((1, 2)), Some((1, 1))]);
    assert_eq!(
        r.sessions.len(),
        1,
        "one source is one receive, and Stage is left"
    );
    r.route(uid, 1, None);
    r.route(uid, 2, None);
    r.run(1_000);
    assert_eq!(r.audio(line), [None, None]);
    assert!(r.sessions.is_empty());
    assert_eq!((r.opened, r.open.len()), (1, 1));
    r.c.remove_line(r.now, r.now, uid).unwrap();
    r.take();
    assert!(r.open.is_empty() && r.listens.is_empty());
}

/// Received, weighed and remembered as a person's own subscription is, with no sound device.
#[test]
fn a_source_only_a_line_uses_is_known_again_after_a_restart_and_a_spare_is_said() {
    let mut r = Rig::new("lines-unit", &[Unit::new("Stage : 1", 1)]);
    let uid = r.add(1);
    r.route(uid, 1, Some(("Stage : 1", 1)));
    r.run(3_000);
    let before = r.kept().unwrap().lines[0].clone();
    let route = &before.routes[0];
    assert!(route.unit.as_ref().is_some_and(|u| u.contains("192.0.2.1")));
    assert!(route
        .sdp
        .as_ref()
        .is_some_and(|s| s.contains("s=Stage : 1")));
    assert!(r.c.patch().subscriptions.is_empty());

    r.restart();
    r.run(3_000);
    let line = r.line();
    assert_eq!(r.audio(line), [Some((0, 1)), None]);
    let after = &r.kept().unwrap().lines[0];
    let same = |l: &crate::dante::document::Line| (l.group, l.session_id, l.origin, l.number);
    assert_eq!(same(after), same(&before));
    assert_eq!(
        after.change_count(),
        before.change_count(),
        "learned, not chosen"
    );

    // Another name at its address: silence, at once, and said.
    r.units[0].name = "Vox : 1".into();
    r.units[0].session = 77;
    r.announce(0);
    r.take();
    assert_eq!(r.audio(line), [None, None]);
    r.run(10_000);
    assert_eq!(r.audio(line), [None, None]);
    let why = r.alert(AlertKind::LineSilent).unwrap();
    assert!(why.contains("Anyway Out 1, channel 1: Stage : 1 "), "{why}");
    assert!(why.contains("Vox : 1"), "{why}");
    // One of its own name elsewhere takes over.
    r.come(Unit::new("Stage : 1", 3));
    r.run(40_000);
    assert_eq!(r.audio(line), [Some((1, 1)), None]);
    assert_eq!(r.alert(AlertKind::LineSilent), None);
}

/// The model below found it (network 13): a source that had fallen silent was not given to the
/// runner any more, so nothing could say that it was back.
#[test]
fn a_source_that_comes_back_is_sent_again() {
    let mut r = Rig::new("lines-back", &[Unit::new("Stage : 1", 1)]);
    let uid = r.add(1);
    r.route(uid, 1, Some(("Stage : 1", 1)));
    r.run(3_000);
    for gap in [1_000, 3_000, 10_000, 45_000, 400_000] {
        r.units[0].on = false;
        r.run(gap);
        assert_eq!(r.audio(r.line()), [None, None]);
        r.units[0].on = true;
        r.announce(0);
        r.run(5_000);
        assert_eq!(r.states(uid)[0], SourceState::Sent, "after {gap} ms");
        assert_eq!(r.audio(r.line()), [Some((0, 1)), None]);
    }
    assert_eq!(r.opened, 1);
}

#[test]
fn a_persons_subscription_and_a_line_receive_one_source_each_for_itself() {
    let mut r = Rig::new("lines-shared", &[Unit::new("Stage : 1", 1)]);
    r.device = true;
    r.restart();
    r.run(LOOK_FIRST_MS);
    let mut own = sub(1, "Stage : 1", &[(1, 1)], None);
    own.follow = Some(Follow::Name);
    r.c.add(r.now, r.now, own).unwrap();
    r.run(3_000);
    let uid = r.add(1);
    r.route(uid, 1, Some(("Stage : 1", 2)));
    r.run(3_000);
    let line = r.line();
    assert_eq!(r.audio(line), [Some((0, 2)), None]);
    assert_eq!(r.sessions.len(), 2);
    // Whatever a person does with theirs, the line's session is not touched.
    let joins = r.joins;
    let plays = |r: &mut Rig, sessions: usize, joined: usize| {
        for _ in 0..50 {
            r.step();
            assert_eq!(r.audio(line), [Some((0, 2)), None], "at {}", r.now);
        }
        assert_eq!((r.sessions.len(), r.joins - joins), (sessions, joined));
    };
    r.c.set_map(r.now, r.now, 1, Vec::new()).unwrap();
    plays(&mut r, 1, 0);
    assert_eq!(r.c.state(1).unwrap().fine, Fine::NoOutputs);
    r.c.set_enabled(r.now, r.now, 1, false).unwrap();
    plays(&mut r, 1, 0);
    r.c.set_source(r.now, r.now, 1, "Desk : 1".into(), None)
        .unwrap();
    plays(&mut r, 1, 0);
    r.c.remove(r.now, r.now, 1).unwrap();
    plays(&mut r, 1, 0);
    let id = r.c.patch().next_id();
    let mut own = sub(id, "Stage : 1", &[(1, 1)], None);
    own.follow = Some(Follow::Name);
    r.c.add(r.now, r.now, own).unwrap();
    // It listens first, then joins.
    plays(&mut r, 2, 2);
    // Nor theirs by what is done with the line.
    r.route(uid, 1, None);
    r.run(3_000);
    assert_eq!((r.sessions.len(), r.joins - joins), (1, 2));
    assert_eq!(r.c.state(id).unwrap().fine, Fine::Receiving);
}

#[test]
fn a_source_on_another_clock_is_silence_and_said() {
    for (clock, why) in [
        (Clock::OtherLeader, SourceState::OtherClock),
        (Clock::OtherDomain, SourceState::OtherClock),
        (Clock::Its, SourceState::NoClock),
    ] {
        let mut unit = Unit::new("Stage : 1", 1);
        unit.clock = clock;
        let mut r = Rig::new(&format!("lines-clock-{clock:?}"), &[unit]);
        let uid = r.add(1);
        r.route(uid, 1, Some(("Stage : 1", 1)));
        for _ in 0..200 {
            r.step();
            assert!(
                r.audio(r.line_or_none()).iter().all(Option::is_none),
                "{clock:?}"
            );
        }
        assert_eq!(r.states(uid)[0], why, "{clock:?}");
        let said = r.alert(AlertKind::LineOtherClock).unwrap();
        assert!(said.contains("Stage : 1"), "{said}");
        // On the common clock again.
        r.units[0].clock = Clock::Ours;
        r.announce(0);
        r.run(10_000);
        assert_eq!(r.states(uid)[0], SourceState::Sent, "{clock:?}");
        assert_eq!(r.alert(AlertKind::LineOtherClock), None);
    }
}

impl Rig {
    fn line_or_none(&self) -> u32 {
        self.open.keys().next().copied().unwrap_or(0)
    }
}

/// After a change of leader the sources name the old one until their next announcement.
#[test]
fn a_change_of_leader_cuts_no_line() {
    let mut r = Rig::new("lines-leader", &[Unit::new("Stage : 1", 1)]);
    let uid = r.add(1);
    r.route(uid, 1, Some(("Stage : 1", 1)));
    r.run(3_000);
    let line = r.line();
    r.c.set_clock(ClockState {
        locked: true,
        leader: Some("02-00-00-FF-FE-00-00-09".into()),
        ..ClockState::default()
    });
    for _ in 0..310 {
        r.step();
        assert_eq!(r.audio(line)[0], Some((0, 1)), "at {}", r.now);
    }
    r.units[0].clock = Clock::OtherLeader; // which is the engine's by now
    r.announce(0);
    r.run(90_000);
    assert_eq!(r.states(uid)[0], SourceState::Sent);
}

/// Four faults the model below found: the moment that a source has to name a new leader was given
/// to another unit of its name, to one that had been in another domain meanwhile, and to one that
/// had been off; and the
/// clock was read from the description followed, though another unit's audio played.
#[test]
fn only_the_source_itself_may_be_on_its_way_to_another_leader() {
    let playing = |tag: &str| {
        let mut r = Rig::new(tag, &[Unit::new("Stage : 1", 1)]);
        let uid = r.add(1);
        r.route(uid, 1, Some(("Stage : 1", 1)));
        r.run(3_000);
        assert_eq!(r.states(uid)[0], SourceState::Sent);
        (r, uid)
    };
    let silent = |r: &mut Rig, ms: u64| {
        for _ in 0..ms / 100 {
            r.step();
            assert_eq!(r.audio(r.line())[0], None, "at {}", r.now);
        }
    };
    // It changes over before the engine does: a moment, and no more.
    let (mut r, uid) = playing("lines-way-1");
    r.units[0].clock = Clock::OtherLeader;
    r.announce(0);
    r.run(LEADER_FIRST_MS - 1_000);
    assert_eq!(r.audio(r.line())[0], Some((0, 1)));
    r.run(2_000);
    silent(&mut r, 5_000);
    assert_eq!(r.states(uid)[0], SourceState::OtherClock);

    // Another unit of the name, on another leader, when the first has gone.
    let (mut r, _) = playing("lines-way-2");
    r.come(Unit {
        clock: Clock::OtherLeader,
        ..Unit::new("Stage : 1", 2)
    });
    r.units[0].on = false;
    silent(&mut r, 60_000);

    // Through another domain.
    let (mut r, _) = playing("lines-way-3");
    r.units[0].clock = Clock::OtherDomain;
    r.announce(0);
    silent(&mut r, 3_000);
    r.units[0].clock = Clock::OtherLeader;
    r.announce(0);
    silent(&mut r, 60_000);

    // While it was off (network 10146).
    let (mut r, _) = playing("lines-way-5");
    r.units[0].on = false;
    r.run(5_000);
    r.units[0].clock = Clock::OtherLeader;
    r.units[0].on = true;
    r.announce(0);
    silent(&mut r, 60_000);

    // Two of the name at one group. One on its own clock plays in the place of the first; the
    // first comes back, and its description is followed while the other's audio goes on.
    let (mut r, _) = playing("lines-way-4");
    r.units[0].on = false;
    r.come(Unit {
        group: 1,
        clock: Clock::Its,
        ..Unit::new("Stage : 1", 2)
    });
    silent(&mut r, 60_000);
    assert_eq!(r.sessions.values().next().unwrap().from, Some(host(2)));
    r.units[0].on = true;
    r.units[0].session = 77;
    r.announce(0);
    for _ in 0..600 {
        r.step();
        let carried = r.audio(r.line())[0];
        assert!(carried.is_none_or(|(u, _)| u == 0), "at {}", r.now);
    }
}

#[test]
fn a_copied_folder_sends_nothing() {
    let mut r = Rig::new("lines-copied", &[Unit::new("Stage : 1", 1)]);
    let uid = r.add(1);
    r.route(uid, 1, Some(("Stage : 1", 1)));
    r.run(3_000);
    let line = r.open.len();
    assert_eq!(line, 1);
    let other = Id([0x77; 16]);
    let mut c = start(&r.d, 0, false, other);
    for now in [100, 1_000, 10_000] {
        c.tick(now, now);
    }
    // It listens now and then whether the line is sent, and that is all.
    let acts = c.take_send_actions();
    let [SendAction::Listen {
        at: Some(_), how, ..
    }] = acts[..]
    else {
        panic!("{acts:?}");
    };
    assert_eq!(how, Listening::Seldom);
    assert!(c.take_actions().is_empty());
    let now = c.lines().unwrap();
    assert_eq!(
        now.why_not.as_deref(),
        Some("Studio A sends to the Dante devices")
    );
    assert_eq!(now.lines.len(), 1, "it still shows them");
    assert_eq!(now.lines[0].channels[0], (SourceState::Unknown, None));
    // Chosen, it carries them, at the same address.
    let was = r.kept().unwrap().lines[0].clone();
    let me = Computer {
        id: other,
        name: "Rack".into(),
        ..Computer::default()
    };
    c.set_line_carriers(20_000, 20_000, vec![me]).unwrap();
    assert!(c
        .take_send_actions()
        .iter()
        .any(|a| matches!(a, SendAction::Listen { .. })));
    let now = c.lines().unwrap();
    assert_eq!((now.why_not, now.lines[0].line), (None, &was));
}

#[test]
fn a_damaged_file_is_said_and_a_newer_one_is_left_alone() {
    let mut r = Rig::new("lines-damaged", &[]);
    r.add(1);
    r.c.set_line_delay(r.now, r.now, 10).unwrap();
    let file = r.d.0.join(DANTE_FILE);
    fs::write(&file, "x").unwrap();
    r.restart();
    let delay = |r: &Rig| r.c.lines().unwrap().document.map(|d| d.chain.delay_ms);
    assert_eq!(delay(&r), Some(5), "the copy before it");
    assert!(r
        .alert(AlertKind::LinesFile)
        .unwrap()
        .contains("the last change may be lost"));
    assert!(r.kept().is_some(), "written again");

    fs::write(&file, "x").unwrap();
    fs::write(r.d.0.join("dante.toml.previous"), "x").unwrap();
    r.restart();
    assert_eq!(delay(&r), None);
    assert!(r
        .alert(AlertKind::LinesFile)
        .unwrap()
        .contains("the lines are lost"));

    let text = "version = 3\n";
    fs::write(&file, text).unwrap();
    r.restart();
    r.run(LOOK_FIRST_MS);
    let refused = r.c.add_line(r.now, r.now, receiver(1), 2).unwrap_err();
    assert!(refused.to_string().contains("newer Anyway Route"));
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
    assert!(r.c.lines().unwrap().document.is_none());
}

/// The word that a receiver is set up outlives a restart, goes with the folder to another computer, and
/// touches no sound.
#[test]
fn a_persons_word_of_the_setup_is_kept_with_the_line() {
    let mut r = Rig::new("lines-set-up", &[Unit::new("Stage : 1", 1)]);
    let uid = r.add(1);
    r.run(3_000);
    let opened = r.opened;
    let now = r.now;
    r.c.say_line_set_up(now, now, uid, true).unwrap();
    r.run(3_000);
    assert_eq!(r.opened, opened);
    assert!(r.kept().unwrap().lines[0].is_set_up());
    let said = |c: &Core| c.lines().unwrap().lines[0].line.is_set_up();
    assert!(said(&r.c));
    let rack = start(&r.d, 0, false, Id([0x77; 16]));
    assert!(said(&rack));
    drop(rack);
    r.restart();
    assert!(said(&r.c));
    let nobody = r.c.say_line_set_up(now, now, Id([9; 16]), true);
    assert!(nobody.is_err());
}

#[test]
fn a_change_that_cannot_be_saved_changes_nothing() {
    let mut r = Rig::new("lines-unsaved", &[Unit::new("Stage : 1", 1)]);
    let uid = r.add(1);
    r.run(3_000);
    let before = r.c.lines().unwrap().document.cloned();
    fs::create_dir(r.d.0.join("dante.toml.tmp")).unwrap();
    let (now, s) = (r.now, Some(source("Stage : 1", 1)));
    let not = |e: Result<(), Refused>| {
        let why = e.unwrap_err().to_string();
        assert!(
            why.starts_with("the Dante lines could not be saved: "),
            "{why}"
        );
    };
    not(r.c.route_line(now, now, uid, 1, s));
    not(r.c.remove_line(now, now, uid));
    not(r.c.set_line_delay(now, now, 10));
    not(r.c.add_line(now, now, receiver(2), 2).map(drop));
    assert_eq!(r.c.lines().unwrap().document.cloned(), before);
    r.run(3_000);
    assert_eq!((r.open.len(), r.sessions.len()), (1, 0));
}

#[test]
fn the_seventeenth_line_is_refused_in_words() {
    let mut r = Rig::new("lines-17", &[]);
    for n in 1..=16 {
        r.add(n);
    }
    let over = r.c.add_line(r.now, r.now, receiver(17), 2).unwrap_err();
    assert_eq!(over.to_string(), "16 of 16 Dante lines in use");
    r.run(2_000);
    assert_eq!(r.open.len(), 16);
    let groups: BTreeSet<Ipv4Addr> = r.open.values().map(|(s, _)| s.group).collect();
    assert_eq!(groups.len(), 16);
}

/// The design's section 3: what is seen of the receiver, in its words, changes nothing that is
/// sent; another unit is its receiver only when a person says so, and only the one they were shown.
#[test]
fn a_receiver_is_followed_by_identity_and_another_is_accepted_only_by_a_person() {
    let mut r = Rig::new("lines-receiver", &[]);
    let dante = |name: &str, n: u8, at: u8| FoundEngine {
        name: name.into(),
        address: format!("192.0.2.{at}"),
        aid: device(n).0,
        caps: CAP_DANTE_FOUND,
        ..FoundEngine::default()
    };
    let show = |r: &mut Rig, found: Vec<FoundEngine>| {
        r.c.set_engines(r.now, found);
        r.run(1_000);
        r.receiver_state()
    };
    let uid = r.add(1);
    assert_eq!(r.receiver_state(), ReceiverState::Unknown);
    assert_eq!(
        show(&mut r, vec![dante("Amp 1", 1, 50)]),
        ReceiverState::Here
    );
    let was = "Amp 1".to_string();
    assert_eq!(
        show(&mut r, vec![dante("Left", 1, 50)]),
        ReceiverState::Renamed { was }
    );
    assert_eq!(r.kept().unwrap().lines[0].receiver.name, "Left", "followed");
    // Another device at its old address is nothing to it.
    assert!(matches!(
        show(&mut r, vec![dante("Else", 9, 50)]),
        ReceiverState::Renamed { .. }
    ));
    r.run(GONE_MS);
    assert!(matches!(
        r.receiver_state(),
        ReceiverState::Gone {
            since_unix_ms: Some(_)
        }
    ));
    // A spare of its name.
    let accept = |r: &mut Rig, n: u8| r.c.accept_line_receiver(r.now, r.now, uid, device(n));
    let not = Err(Refused::Line(LineError::NotThatOne));
    assert_eq!(accept(&mut r, 2), not, "nobody answers to it");
    let state = show(&mut r, vec![dante("Left", 2, 51)]);
    assert!(matches!(state, ReceiverState::OtherUnit { device: d, .. } if d == device(2)));
    let said = r.alert(AlertKind::LineReceiver).unwrap();
    assert!(
        said.contains("Another unit answers to Left. Check its subscription. If it is the replacement, accept it"),
        "{said}"
    );
    r.run(120_000);
    assert_eq!(
        r.kept().unwrap().lines[0].receiver.device,
        device(1),
        "never by itself"
    );
    assert_eq!(accept(&mut r, 3), not);
    assert_eq!(accept(&mut r, 2), Ok(()));
    assert_eq!(
        show(&mut r, vec![dante("Left", 2, 51)]),
        ReceiverState::Here
    );
    assert_eq!(r.alert(AlertKind::LineReceiver), None);
    assert_eq!((r.opened, r.open.len()), (1, 1), "sent all the while");
}

#[test]
fn others_at_a_lines_address_or_under_its_name_are_said() {
    let mut r = Rig::new("lines-others", &[]);
    r.add(1);
    let at = r.kept().unwrap().lines[0].group;
    r.strangers.push((66, at));
    r.run(3_000);
    assert!(r.open.is_empty());
    let said = r.alert(AlertKind::LineAddressShared).unwrap();
    assert!(
        said.contains("192.0.2.66 already sends to Anyway Out 1's address"),
        "{said}"
    );
    r.strangers.clear();
    r.run(6_000);
    assert_eq!(r.open.len(), 1);
    assert_eq!(r.alert(AlertKind::LineAddressShared), None);
    r.run(3_000);
    r.strangers.push((66, at));
    r.run(3_000);
    assert_eq!((r.open.len(), r.opened), (1, 1), "it goes on");
    let said = r.alert(AlertKind::LineAddressShared).unwrap();
    assert!(said.contains("Anyway Out 1 goes on"), "{said}");

    r.come(Unit::new("Anyway Out 1", 40));
    r.run(1_000);
    let said = r.alert(AlertKind::LineNameTaken).unwrap();
    assert!(
        said.ends_with("Another system has an Anyway Out 1 too, at 239.10.0.40"),
        "{said}"
    );
}

/// The engine's own lines are announced like any stream, so a person may pick one as a source.
#[test]
fn a_line_is_no_source_of_a_line() {
    let mut r = Rig::new("lines-loop", &[]);
    let one = r.add(1);
    r.add(2);
    let by_name = Some(source("Anyway Out 2", 1));
    let refused = r.c.route_line(r.now, r.now, one, 1, by_name);
    assert_eq!(refused, Err(Refused::Line(LineError::Loop)));
    // Under another name, at a line's address.
    let mut odd = Unit::new("Odd", 40).stream();
    odd.destination = r.kept().unwrap().lines[1].group;
    let odd = Sighting {
        stream: odd,
        ..sighting("x")
    };
    r.c.found(r.now, r.now, odd);
    let refused = r.c.route_line(r.now, r.now, one, 1, Some(source("Odd", 1)));
    assert_eq!(refused, Err(Refused::Line(LineError::Loop)));
}

#[test]
fn a_pinned_engine_changes_no_line() {
    let mut r = Rig::new("lines-pinned", &[]);
    let uid = r.add(1);
    let mut c = Core::open(
        Store::at(r.d.file()).with_mode(Mode::Pinned),
        None,
        "Studio A",
        None,
        Vec::new(),
        false,
        0,
        0,
    );
    let identity = Identity {
        aid: OWN.0,
        caps: ENGINE_CAPS,
    };
    c.carry_lines(0, 0, identity, host(HOST));
    assert_eq!(c.lines().unwrap().why_not, None, "it carries what is there");
    let t = 100_000;
    assert_eq!(c.remove_line(t, t, uid), Err(Refused::Pinned));
    assert_eq!(c.set_line_delay(t, t, 10), Err(Refused::Pinned));
    assert_eq!(c.add_line(t, t, receiver(2), 2), Err(Refused::Pinned));
}

/// Another computer's copy: taken where there is none, joined where there is one of the system,
/// refused where it is another system's.
#[test]
fn another_computers_document_is_taken_joined_or_refused() {
    let mut a = Rig::new("lines-a", &[]);
    let mut b = Rig::new("lines-b", &[]);
    a.add(1);
    let text = |r: &Rig| {
        let now = r.c.lines().unwrap();
        now.document.unwrap().to_shared_text().unwrap()
    };
    let take = |r: &mut Rig, t: &str| r.c.take_lines(r.now, r.now, t);
    assert_eq!(take(&mut b, &text(&a)), Ok(Holds::Given));
    assert_eq!(b.kept().unwrap().own_id, Some(OWN));
    a.add(2);
    assert_eq!(take(&mut b, &text(&a)), Ok(Holds::Given));
    assert_eq!(take(&mut b, &text(&a)), Ok(Holds::Kept));
    assert_eq!(b.c.lines().unwrap().lines.len(), 2);
    let mut other = Rig::new("lines-other", &[]);
    other.add(1);
    let refused = take(&mut b, &text(&other));
    assert!(matches!(
        refused,
        Err(Refused::Line(LineError::OtherSystem(_)))
    ));
    for (odd, newer) in [("", false), ("version = 7", true)] {
        let Err(Refused::Line(e)) = take(&mut b, odd) else {
            panic!("taken");
        };
        assert_eq!(matches!(e, LineError::Newer(_)), newer);
    }
    assert_eq!(b.c.lines().unwrap().lines.len(), 2);
}

const NAMES: [&str; 3] = ["Stage : 1", "Vox : 1", "Desk : 1"];

/// What each channel may carry, by the simplest model: audio of a unit that bears, now, the name a
/// person chose for that channel, its channel, on the line's clock; else nothing. Every unit
/// announces what it is as soon as it is that (what happens when announcements are late or lost is
/// the resolver's own test, `resolve/tests/whose.rs`).
fn network(seed: u64) -> (u64, Vec<String>) {
    let mut random = numbers(seed);
    let mut below = move |n: u64| random() % n;
    let mut r = Rig::new(&format!("lines-random-{seed}"), &[]);
    let mut log: Vec<String> = Vec::new();
    let mut fresh = 0u8;
    let mut next = || {
        fresh = fresh % 180 + 1;
        fresh
    };
    for name in NAMES {
        r.come(Unit::new(name, next()));
    }
    let mut lines: Vec<Id> = vec![r.add(1), r.add(2)];
    let mut chosen: BTreeMap<(Id, u16), (String, u16)> = BTreeMap::new();
    let mut receivers = 2u8;
    let mut session = 1_000u64;
    let mut carried = 0;
    // Since when a channel's audio does not flow though its state says so.
    let mut untrue: BTreeMap<(Id, u16), u64> = BTreeMap::new();
    // Since when a channel that has a source is silent, or carries it, whatever the engine says.
    let mut silent: BTreeMap<(Id, u16), u64> = BTreeMap::new();
    let mut sounds: BTreeMap<(Id, u16), u64> = BTreeMap::new();
    const BUSY: u64 = 900_000;
    let end = r.now + BUSY + 400_000;
    let calm = r.now + BUSY;
    while r.now < end {
        if r.now < calm && below(60) == 0 {
            let i = below(r.units.len() as u64) as usize;
            let j = below(r.units.len() as u64) as usize;
            let uid = (!lines.is_empty()).then(|| lines[below(lines.len() as u64) as usize]);
            let channel = 1 + below(2) as u16;
            session += 1;
            let what = below(16);
            match what {
                // A person routes, routes again, or takes a route away.
                0..=2 => {
                    if let Some(uid) = uid {
                        silent.remove(&(uid, channel));
                        untrue.remove(&(uid, channel));
                        let to = (NAMES[below(3) as usize], 1 + below(2) as u16);
                        r.route(uid, channel, Some(to));
                        chosen.insert((uid, channel), (to.0.to_string(), to.1));
                    }
                }
                3 => {
                    if let Some(uid) = uid {
                        r.route(uid, channel, None);
                        chosen.remove(&(uid, channel));
                    }
                }
                // Power pulled; or switched off, with a word.
                4 => r.units[i].on = false,
                5 => {
                    let key = r.units[i].key();
                    r.units[i].on = false;
                    r.withdraw(&key);
                }
                // On again, perhaps as another.
                6 | 7 => {
                    if !r.units[i].on {
                        let u = &mut r.units[i];
                        u.on = true;
                        if below(2) == 0 {
                            u.session = session;
                            u.name = NAMES[below(3) as usize].into();
                        }
                        r.announce(i);
                    }
                }
                // Renamed in place.
                8 => {
                    let u = &mut r.units[i];
                    u.name = NAMES[below(3) as usize].into();
                    if below(2) == 0 {
                        u.session = session;
                    }
                    r.announce(i);
                }
                // One takes the address, the group or both of another that has gone.
                9 | 10 => {
                    if i != j {
                        let (h, g) = (r.units[j].host, r.units[j].group);
                        r.units[j].on = false;
                        r.units[j].host = next();
                        r.units[j].group = next();
                        let u = &mut r.units[i];
                        u.session = session;
                        if below(2) == 0 {
                            u.host = h;
                        }
                        u.group = g;
                        u.on = true;
                        r.announce(i);
                    }
                }
                // Another at a group that is in use.
                11 => {
                    let u = Unit {
                        group: r.units[j].group,
                        session,
                        ..Unit::new(NAMES[below(3) as usize], next())
                    };
                    if r.units.len() < 6 {
                        r.come(u);
                    }
                }
                // Another clock.
                12 => {
                    let all = [
                        Clock::Ours,
                        Clock::OtherLeader,
                        Clock::OtherDomain,
                        Clock::Its,
                    ];
                    let u = &mut r.units[i];
                    let was = std::mem::replace(&mut u.clock, all[below(4) as usize]);
                    let left = was == Clock::Ours && u.clock == Clock::OtherLeader;
                    if was != u.clock {
                        u.left_ms = left.then_some(r.now);
                    }
                    if below(2) == 0 {
                        u.session = session;
                    }
                    r.announce(i);
                }
                // The engine started again, now and then with a sound device.
                13 => {
                    r.device = below(2) == 0;
                    silent.clear();
                    r.restart();
                }
                // The person's own subscription to one of them comes, goes, is switched off.
                14 => {
                    let ids: Vec<u32> = r.c.patch().subscriptions.iter().map(|s| s.id).collect();
                    let now = r.now;
                    match (ids.first(), below(3)) {
                        (None, _) => {
                            let id = r.c.patch().next_id();
                            let map: &[(u16, u16)] = if below(2) == 0 { &[] } else { &[(1, 1)] };
                            let mut own = sub(id, NAMES[below(3) as usize], map, None);
                            own.follow = Some(Follow::Name);
                            r.c.add(now, now, own).unwrap();
                        }
                        (Some(id), 0) => r.c.remove(now, now, *id).unwrap(),
                        (Some(id), n) => r.c.set_enabled(now, now, *id, n == 1).unwrap(),
                    }
                    r.take();
                }
                // A line comes or goes.
                _ => match uid {
                    Some(uid) if below(3) == 0 => {
                        r.c.remove_line(r.now, r.now, uid).unwrap();
                        lines.retain(|l| *l != uid);
                        chosen.retain(|(l, _), _| *l != uid);
                        r.take();
                    }
                    _ if lines.len() < 4 && r.c.lines_may_be_added(r.now) => {
                        receivers += 1;
                        lines.push(r.add(receivers));
                    }
                    _ => {}
                },
            }
            log.push(format!(
                "{:>8} event {what}: unit {i} {:?}",
                r.now, r.units[i]
            ));
        }
        r.step();
        let now = r.c.lines().unwrap();
        for l in &now.lines {
            let uid = l.line.uid;
            let Some((id, _)) = r.open.iter().find(|(_, (s, _))| s.uid == uid.to_string()) else {
                continue;
            };
            let audio = r.audio(*id);
            for channel in 1..=2u16 {
                let key = (uid, channel);
                let carries = audio.get(usize::from(channel) - 1).copied().flatten();
                if let Some((u, from)) = carries {
                    carried += 1;
                    let unit = &r.units[u];
                    // One that names a new leader has a moment, in which the engine may follow.
                    let on_its_way = |t: u64| r.now - t <= LEADER_FIRST_MS + 100;
                    let clock = unit.clock == Clock::Ours || unit.left_ms.is_some_and(on_its_way);
                    let may = chosen
                        .get(&key)
                        .is_some_and(|(name, c)| *name == unit.name && *c == from && clock);
                    if !may {
                        log.push(format!(
                            "{:>8} WRONG on {} channel {channel}: {unit:?} channel {from}, chosen {:?}",
                            r.now,
                            l.line.name(),
                            chosen.get(&key)
                        ));
                        return (carried, log);
                    }
                }
                // Silence has its word, and what sounds has none.
                let said = [AlertKind::LineSilent, AlertKind::LineOtherClock]
                    .into_iter()
                    .filter_map(|k| r.alert_of(k, &format!("{}, ", l.line.name())))
                    .any(|t| t.contains(&format!("channel {channel}: ")));
                if carries.is_some() || !chosen.contains_key(&key) {
                    silent.remove(&key);
                    // The alert goes after 5 s of sound without a break; a session begun anew is one.
                    if l.channels[usize::from(channel) - 1].0 != SourceState::Sent {
                        sounds.remove(&key);
                    }
                    let since = *sounds.entry(key).or_insert(r.now);
                    if said && r.now - since > 5_500 {
                        log.push(format!("{:>8} WRONG: silent, says {key:?}", r.now));
                        return (carried, log);
                    }
                } else {
                    sounds.remove(&key);
                    let since = *silent.entry(key).or_insert(r.now);
                    // 7 s, and 2.5 s until a silence is noticed, twice where one device goes and
                    // another comes and goes in its place.
                    if !said && r.now - since > 12_000 {
                        let state = &l.channels[usize::from(channel) - 1];
                        log.push(format!(
                            "{:>8} WRONG: silent without a word {key:?} {state:?}",
                            r.now
                        ));
                        return (carried, log);
                    }
                }
                // "Sent" is never said of silence for longer than a stream may pause.
                let sent = l.channels[usize::from(channel) - 1].0 == SourceState::Sent;
                if sent && carries.is_none() {
                    let since = *untrue.entry(key).or_insert(r.now);
                    if r.now - since > 2_500 {
                        log.push(format!("{:>8} WRONG: sent, says {key:?}", r.now));
                        return (carried, log);
                    }
                } else {
                    untrue.remove(&key);
                }
            }
        }
    }
    // Long after the last event: a source that is there alone, and alone at its group, is sent.
    let now = r.c.lines().unwrap();
    for ((uid, channel), (name, _)) in &chosen {
        let its: Vec<&Unit> = r.units.iter().filter(|u| u.on && u.name == *name).collect();
        let [unit] = its[..] else { continue };
        let alone = r
            .units
            .iter()
            .filter(|u| u.on && u.group == unit.group)
            .count()
            == 1;
        if !alone || unit.clock != Clock::Ours {
            continue;
        }
        let l = now.lines.iter().find(|l| l.line.uid == *uid).unwrap();
        let (state, why) = &l.channels[usize::from(*channel) - 1];
        if *state != SourceState::Sent {
            log.push(format!(
                "WRONG: {name} is there, and {state:?}: {why:?}; {unit:?}"
            ));
        }
    }
    (carried, log)
}

mod apart;
mod found;
mod fourth;
mod pair;
mod runner;
mod second;
mod third;

#[test]
fn a_line_never_carries_anything_but_what_a_person_chose() {
    // By hand: LINES_FROM=1 LINES_SEEDS=5000 cargo test --release -p anyway-route-core never_carries
    let of = |n: &str, d| {
        let given = std::env::var(n).ok().and_then(|v| v.parse().ok());
        given.unwrap_or(d)
    };
    let first = of("LINES_FROM", 1u64);
    let mut carried = 0;
    for seed in first..first + of("LINES_SEEDS", 12) {
        let (n, log) = network(seed);
        carried += n;
        let wrong = log.iter().any(|l| l.contains("WRONG"));
        let last: Vec<&String> = log.iter().rev().take(25).collect();
        assert!(!wrong, "seed {seed}, newest first:\n{last:#?}");
    }
    assert!(carried > 10_000, "audio flowed: {carried}");
}
