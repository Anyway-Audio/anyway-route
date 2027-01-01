// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The thread that joins two networks: the look before, the clock for the other network, the streams
//! brought over, and what is said of it all.

use std::collections::BTreeSet;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyway_route_core::dante::document::Id;
use anyway_route_core::entry;
use anyway_route_core::join::document::{
    self, Crossing, Document, Join, Network, Seen, MOST_CHANNELS,
};
use anyway_route_core::join::words::{self, Ask, Carried, Clock, Doubt, Look, Names, Winner};
use anyway_route_core::join::{
    network_name, AskFacts, CrossingFacts, Facts, Fault, FaultKind, JoinFacts, LookFacts, Numbered,
    Order, Row, Said,
};
use anyway_route_core::line::{self, Line};
use anyway_route_core::patch::free_group;
use anyway_route_core::send_state::Close;
use anyway_stream::foot::Foot;
use anyway_stream::leading_port::{
    Answer, BothSeen, ComesBack, JumpDoubt, LeadConfig, LeadRefusal, LeadState, LeadStatus,
    LeadWhy, NetworkSeen, Question,
};
use anyway_stream::net::local_now_ns;
use anyway_stream::proto::ptp::{ClockIdentity, PortIdentity};
use anyway_stream::ptp_look::{self, LeaderSeen, PtpLook};
use anyway_stream::ptp_service::{LeadingPort, PtpService};

use super::carry::{Carry, HomeClock};
use super::other::{self, Found, Streams};
use super::{lock, AtHome, Between, Setting};
use crate::send_runner::{SendPath, SessionSends};

const S: i64 = 1_000_000_000;
const TICK: Duration = Duration::from_millis(50);
/// How often the clock's state is read and the facts are made.
const LOOK_NS: i64 = S / 4;
/// How often the port is looked for, and a clock that failed started again.
const AGAIN_NS: i64 = 2 * S;
/// How often what was seen of the networks is kept, if it is new.
const SEEN_NS: i64 = 30 * S;
/// A look that nobody ends ends by itself.
const LOOK_ENDS_NS: i64 = 600 * S;
/// How long the clock at home may be without a time until what comes over is no longer sent.
const NO_TIME_NS: i64 = 3 * S;
/// The session and SSRC of a stream brought over, and its group, are drawn.
const PORT: u16 = 5004;

pub(super) fn run(
    setting: Setting,
    document: Option<Document>,
    between: &Mutex<Between>,
    stop: &AtomicBool,
) {
    let mut work = Work::new(setting, document);
    while !stop.load(Ordering::Relaxed) {
        let (orders, service) = {
            let mut b = lock(between);
            work.at_home = b.at_home.clone();
            (std::mem::take(&mut b.orders), b.service.clone())
        };
        work.pass(orders, service);
        let mut b = lock(between);
        if let Some(facts) = work.out_facts.take() {
            b.facts = Some(facts);
        }
        if let Some(document) = work.out_document.take() {
            b.document = Some(document);
        }
        b.lines.append(&mut work.lines);
    }
    work.end();
}

/// The look before a join.
struct Looking {
    foot: Foot,
    home: PtpLook,
    other: PtpLook,
    since_ns: i64,
}

/// The port that gives home's time.
struct Led {
    port: LeadingPort,
    cursor: u64,
    asked: Option<Question>,
}

struct Work {
    setting: Setting,
    doc: Document,
    at_home: AtHome,
    service: Option<Arc<PtpService>>,
    /// Since when the clock at home has no time.
    no_time_ns: Option<i64>,
    look: Option<Looking>,
    led: Option<Led>,
    clock: Clock,
    /// What is wrong with the join, and since when.
    fault: Option<Fault>,
    led_again_ns: i64,
    streams: Option<Streams>,
    sends: SessionSends,
    carries: Vec<Carry>,
    next_id: u32,
    /// The questions, counted.
    question: u64,
    said: Option<Said>,
    ports: Vec<anyway_route_core::join::Port>,
    seen_at_ns: i64,
    facts_at_ns: i64,
    counts_at_ns: i64,
    out_facts: Option<Facts>,
    out_document: Option<Document>,
    lines: Vec<Line>,
}

fn strings(ids: &[ClockIdentity]) -> Vec<String> {
    ids.iter().map(ClockIdentity::to_string).collect()
}

fn clocks(names: &[String]) -> Vec<ClockIdentity> {
    let read = |name: &String| {
        let mut id = [0; 8];
        let mut parts = name.split('-');
        for byte in &mut id {
            *byte = u8::from_str_radix(parts.next()?, 16).ok()?;
        }
        parts.next().is_none().then_some(ClockIdentity(id))
    };
    names.iter().filter_map(read).collect()
}

fn kept(seen: &NetworkSeen) -> Seen {
    Seen {
        leaders: strings(&seen.leaders),
        devices: strings(&seen.devices),
        replaced: strings(&seen.replaced),
    }
}

fn seen_of(kept: &Seen) -> NetworkSeen {
    let mut seen = NetworkSeen::default();
    seen.leaders = clocks(&kept.leaders);
    seen.devices = clocks(&kept.devices);
    seen.replaced = clocks(&kept.replaced);
    seen
}

fn unix_ms() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| d.as_millis() as u64)
}

fn who(port: &PortIdentity) -> String {
    port.clock.to_string()
}

/// What the leading port says of itself.
fn clock_of(status: &LeadStatus) -> Clock {
    if status.stands_still_ns.is_some() {
        return Clock::Hangs;
    }
    match status.why {
        LeadWhy::Ended => Clock::Ended,
        LeadWhy::Refused(LeadRefusal::Wireless) => Clock::Wireless,
        LeadWhy::Refused(LeadRefusal::OtherSubnet) => Clock::NoPort,
        LeadWhy::OneNetwork => Clock::OneNetwork,
        LeadWhy::OtherDomain(d) => Clock::OtherDomain(d),
        LeadWhy::NoCable => Clock::NoCable,
        LeadWhy::Listening => Clock::Listening,
        LeadWhy::HomeHasNoTime => Clock::HomeHasNoTime,
        LeadWhy::NotProven => Clock::NotProven,
        LeadWhy::HomesTime => Clock::HomesTime,
        LeadWhy::OwnTime => Clock::OwnTime,
        LeadWhy::HomeLost => Clock::HomeLost,
        // Before it gave any time, it waits; afterwards the other network keeps the old one.
        LeadWhy::HomeJumped(_) if status.state == LeadState::Waiting => Clock::NotProven,
        LeadWhy::HomeJumped(ns) => Clock::HomeJumped(ns),
        LeadWhy::StepHeld => Clock::StepHeld,
        LeadWhy::HomeNotKnown => Clock::HomeNotKnown,
        LeadWhy::Circle => Clock::Circle,
        LeadWhy::BetterClock(p) => Clock::Better(who(&p)),
        LeadWhy::SameClock(p) => Clock::Same(who(&p)),
        LeadWhy::FalseName(p) => Clock::FalseName(who(&p)),
        LeadWhy::Asked(_) => Clock::Asked,
        why => Clock::Unknown(format!("{why:?}")),
    }
}

fn ask_of(question: &Question) -> Ask {
    match question {
        Question::HomeWouldLose(p) => Ask::HomeWouldLose(who(p)),
        Question::Jump(jump) => Ask::Jump(
            jump.ns,
            match jump.doubt {
                Some(JumpDoubt::Worse) => Some(Doubt::Worse),
                Some(_) => Some(Doubt::Again),
                None => None,
            },
        ),
        Question::OtherNotKnown => Ask::OtherNotKnown,
        Question::HomeNotKnown => Ask::HomeNotKnown,
        Question::PassesTimeOn(p) => Ask::PassesTimeOn(who(p)),
        Question::NameTaken => Ask::NameTaken,
        other => Ask::Unknown(format!("{other:?}")),
    }
}

/// The leader in `domain`, and the domain of another one where there is none in it.
fn leader(look: &PtpLook, domain: u8) -> (Option<LeaderSeen>, Option<u8>) {
    let all = look.leaders();
    let other = all.iter().map(|l| l.domain).find(|d| *d != domain);
    match all.into_iter().find(|l| l.domain == domain) {
        Some(l) => (Some(l), None),
        None => (None, other),
    }
}

fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    // Keyed anew by the system for each.
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish()
}

fn new_id() -> Id {
    Id::random(&mut random)
}

/// A name that fits a description, with the network's after it.
fn name_at_home(stream: &str, first: u16, whole: bool, network: &str) -> String {
    let part = match whole {
        true => String::new(),
        false => format!(" {first}"),
    };
    let stream: String = stream
        .chars()
        .filter(|c| !c.is_control())
        .take(48)
        .collect();
    format!("{stream}{part} ({network})")
}

impl Work {
    fn new(setting: Setting, document: Option<Document>) -> Work {
        let own = setting.own;
        let sends = SessionSends::new(setting.home, Box::new(|| Err("no inputs".into())));
        let mut work = Work {
            doc: document.unwrap_or(Document {
                own_id: own,
                ..Document::default()
            }),
            setting,
            at_home: AtHome::default(),
            service: None,
            no_time_ns: None,
            look: None,
            led: None,
            clock: Clock::NoClock,
            fault: None,
            led_again_ns: 0,
            streams: None,
            sends,
            carries: Vec::new(),
            next_id: 1,
            question: 0,
            said: None,
            ports: Vec::new(),
            seen_at_ns: local_now_ns(),
            facts_at_ns: 0,
            counts_at_ns: 0,
            out_facts: None,
            out_document: None,
            lines: Vec::new(),
        };
        work.make_carries();
        work
    }

    fn join(&self) -> Option<&Join> {
        self.doc.join.as_ref().filter(|j| j.on)
    }

    /// The names of the networks joined, and this computer's.
    fn names(&self) -> (String, String) {
        let of = |uid: Id| {
            let n = self.doc.network(uid);
            n.map(|n| n.name.clone()).unwrap_or_default()
        };
        self.doc
            .join
            .as_ref()
            .map_or_else(Default::default, |j| (of(j.home), of(j.other)))
    }

    /// The streams of the join that is on, each with its work.
    fn make_carries(&mut self) {
        let wanted: Vec<Crossing> = self.doc.carried().cloned().collect();
        for c in wanted {
            if !self.carries.iter().any(|h| h.crossing.uid == c.uid) {
                self.carries.push(Carry::new(self.next_id, c));
                self.next_id += 1;
            }
        }
    }

    fn pass(&mut self, orders: Vec<Numbered>, service: Option<Arc<PtpService>>) {
        let now_ns = local_now_ns();
        self.take_service(service);
        for order in orders {
            let answer = self.order(order.order, now_ns);
            self.said = Some(Said {
                n: order.n,
                ok: answer.is_ok(),
                text: answer.err().unwrap_or_default(),
            });
            self.facts_at_ns = 0;
        }
        match &mut self.streams {
            Some(streams) => streams.poll(),
            None => std::thread::sleep(TICK),
        }
        let now_ns = local_now_ns();
        if self
            .look
            .as_ref()
            .is_some_and(|l| now_ns - l.since_ns > LOOK_ENDS_NS)
        {
            self.end_look();
        }
        let due = now_ns - self.facts_at_ns >= LOOK_NS;
        if due {
            self.lead(now_ns);
            self.fault = self.fault();
        }
        self.carry(now_ns);
        if due {
            self.facts_at_ns = now_ns;
            self.out_facts = Some(self.facts());
            self.keep_seen(now_ns);
        }
    }

    /// The clock at home is another one, or none: everything timed by the one before lets go of it.
    fn take_service(&mut self, service: Option<Arc<PtpService>>) {
        let same = match (&self.service, &service) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        for c in &mut self.carries {
            c.let_go(&mut self.sends, Close::LeaveAnnounced);
        }
        self.keep_what_was_seen();
        self.led = None;
        self.led_again_ns = 0;
        self.service = service;
    }

    fn order(&mut self, order: Order, now_ns: i64) -> Result<(), String> {
        match order {
            Order::Ports => {
                self.ports = other::ports(self.setting.home);
                Ok(())
            }
            Order::Look { port } => self.begin_look(&port, now_ns),
            Order::Cancel => {
                self.end_look();
                Ok(())
            }
            Order::Join {
                home,
                other,
                ask,
                small,
            } => self.begin_join(&home, &other, ask, small),
            Order::End => self.end_join(),
            Order::Yes { question } => {
                let led = self.led.as_ref().ok_or("nothing is asked")?;
                let asked = led.asked.filter(|_| question == self.question);
                let asked = asked.ok_or("this is not asked any more")?;
                match led.port.answer(Answer::Yes(asked)) {
                    true => Ok(()),
                    false => Err("this is not asked any more".into()),
                }
            }
            Order::Carry { key, first } => self.bring_over(&key, first),
            Order::Drop { uid } => self.drop_crossing(&uid),
            Order::Right { uid } => self.right(&uid),
        }
    }

    fn begin_look(&mut self, port: &str, now_ns: i64) -> Result<(), String> {
        if self.join().is_some() {
            return Err("two networks are joined already".into());
        }
        let address: Ipv4Addr = port.parse().map_err(|_| "no such port")?;
        let home = Foot::at(self.setting.home).map_err(|e| e.to_string())?;
        let foot = Foot::at(address).map_err(|_| "no such port")?;
        if let Some(why) = other::why_not(Some(&home), &foot) {
            return Err(why);
        }
        let look = |foot| PtpLook::start(foot).map_err(|e| format!("cannot listen: {e}"));
        let looking = Looking {
            home: look(&home)?,
            other: look(&foot)?,
            since_ns: now_ns,
            foot: foot.clone(),
        };
        self.streams = Some(Streams::start(&foot).map_err(|e| format!("cannot listen: {e}"))?);
        self.look = Some(looking);
        Ok(())
    }

    fn end_look(&mut self) {
        self.look = None;
        if self.join().is_none() {
            self.streams = None;
        }
    }

    /// The networks that this look shows, where they are known: home, and the other.
    fn known(&self, look: &Looking) -> (Option<&Network>, Option<&Network>) {
        let own = self.service.as_ref().map(|s| s.status().identity);
        let clocks_of = |look: &PtpLook| -> BTreeSet<String> {
            let all = look.leaders();
            let of = all
                .iter()
                .flat_map(|l| [l.port.clock, l.announce.grandmaster]);
            let of = of.filter(|c| Some(*c) != own);
            of.map(|c| c.to_string()).collect()
        };
        let find = |clocks: BTreeSet<String>| {
            let mut all = self.doc.networks.iter();
            all.find(|n| n.seen.leaders.iter().any(|l| clocks.contains(l)))
        };
        let (home, other) = (find(clocks_of(&look.home)), find(clocks_of(&look.other)));
        // Home's clock may be this computer's own, which says nothing of where it is: then the other one
        // tells, if the two were joined last.
        let last = self.doc.join.as_ref();
        let of_last = last.filter(|j| other.is_some_and(|o| o.uid == j.other));
        let home = home.or_else(|| self.doc.network(of_last?.home));
        let other = other.filter(|o| home.is_none_or(|h| h.uid != o.uid));
        (home, other)
    }

    /// The look in the core's terms.
    fn judge<'a>(&self, look: &Looking, names: Names<'a>) -> Look<'a> {
        let domain = self.setting.domain;
        let (home, home_domain) = leader(&look.home, domain);
        let (there, there_domain) = leader(&look.other, domain);
        let own = self.service.as_ref().map(|s| s.status().identity);
        let winner = match (&home, &there) {
            (Some(h), Some(t)) => match h.against(own.unwrap_or(ClockIdentity([0; 8])), t) {
                ptp_look::Winner::Home => Winner::Home,
                ptp_look::Winner::SameClock => Winner::Same,
                ptp_look::Winner::OneNetwork => Winner::OneNetwork,
                _ => Winner::Other,
            },
            _ => Winner::Home,
        };
        let jump_ns = match (&home, &there) {
            (Some(h), Some(t)) => h.ahead_of(t),
            _ => None,
        };
        let wrong = home_domain.is_some() || there_domain.is_some();
        let domains = (
            home_domain.unwrap_or(domain),
            there_domain.unwrap_or(domain),
        );
        Look {
            names,
            own: home.as_ref().map(|l| l.announce.grandmaster) == own && own.is_some(),
            done: look.home.done() && look.other.done(),
            home: home.map(|l| l.announce.grandmaster.to_string()),
            other: there.map(|l| l.announce.grandmaster.to_string()),
            domains: (wrong && domains.0 != domains.1).then_some(domains),
            winner,
            jump_ns,
        }
    }

    fn begin_join(
        &mut self,
        home_name: &str,
        other_name: &str,
        ask: bool,
        small: bool,
    ) -> Result<(), String> {
        let (home_name, other_name) = (network_name(home_name)?, network_name(other_name)?);
        if home_name == other_name {
            return Err("the two networks need different names".into());
        }
        let look = self.look.as_ref().ok_or("look at the network first")?;
        let names = Names {
            home: &home_name,
            other: &other_name,
            computer: &self.setting.computer,
        };
        let judged = self.judge(look, names);
        let why = judged.why_not();
        if !why.is_empty() {
            return Err(why);
        }
        if small && !judged.is_small() {
            return Err("the two times are further apart now than was shown: look again".into());
        }
        let home_foot = Foot::at(self.setting.home).map_err(|e| e.to_string())?;
        let (home, other) = self.known(look);
        let network = |known: Option<&Network>, name: &str, foot: &Foot| Network {
            uid: known.map_or_else(new_id, |n| n.uid),
            name: name.to_string(),
            subnet: other::subnet(foot),
            seen: known.map(|n| n.seen.clone()).unwrap_or_default(),
        };
        let networks = [
            network(home, &home_name, &home_foot),
            network(other, &other_name, &look.foot),
        ];
        let join = Join {
            uid: new_id(),
            home: networks[0].uid,
            other: networks[1].uid,
            port: look.foot.name.clone(),
            address: look.foot.address,
            ask,
            on: true,
            computer: self.setting.computer.clone(),
        };
        let mut doc = self.doc.clone();
        doc.set_join(join, networks);
        self.save(doc)?;
        self.look = None;
        self.led_again_ns = 0;
        self.make_carries();
        self.lines.push(entry!(
            Info,
            Clock,
            "{} and {} are joined by this computer",
            line::name(&home_name),
            line::name(&other_name)
        ));
        Ok(())
    }

    fn end_join(&mut self) -> Result<(), String> {
        let mut doc = self.doc.clone();
        let join = doc.join.as_mut().filter(|j| j.on);
        join.ok_or("no networks are joined")?.on = false;
        let (home, other) = self.names();
        self.keep_what_was_seen();
        doc.networks.clone_from(&self.doc.networks);
        self.save(doc)?;
        for c in &mut self.carries {
            c.let_go(&mut self.sends, Close::Withdraw);
        }
        self.carries.clear();
        if let Some(led) = self.led.take() {
            led.port.end();
        }
        self.streams = None;
        self.lines.push(entry!(
            Info,
            Clock,
            "{} and {} are no longer joined",
            line::name(home),
            line::name(other)
        ));
        Ok(())
    }

    /// Keeps the document on the disk, then here.
    fn save(&mut self, doc: Document) -> Result<(), String> {
        document::save(&self.setting.dir, &doc)
            .map_err(|e| format!("networks.toml could not be saved: {e}"))?;
        self.out_document = Some(doc.clone());
        self.doc = doc;
        Ok(())
    }

    fn bring_over(&mut self, key: &str, first: u16) -> Result<(), String> {
        let join = self.join().ok_or("no networks are joined")?;
        let (home, other) = (join.home, join.other);
        let (_, other_name) = self.names();
        if self.carries.len() >= self.at_home.most {
            return Err(format!("{0} of {0} in use", self.at_home.most));
        }
        let streams = self.streams.as_ref().ok_or("the other network is away")?;
        let heard = streams.get(key).ok_or("the stream is no longer there")?;
        if let Some(why) = heard.why {
            return Err(format!("the stream cannot be brought over: {why}"));
        }
        let s = &heard.stream;
        if first == 0 || first > s.channels {
            return Err(format!("the stream has {} channels", s.channels));
        }
        let what = (s.origin, s.session_id, first);
        let is_it = |c: &Crossing| (c.source, c.source_session, c.first) == what;
        if self.doc.carried().any(is_it) {
            return Err("it is brought over already".into());
        }
        // In neither network, nor one that rests.
        let mut taken = self.at_home.groups.clone();
        taken.extend(streams.all().map(|(_, h)| h.stream.destination));
        taken.extend(self.doc.crossings.iter().map(|c| c.group));
        let channels = (s.channels - first + 1).min(MOST_CHANNELS);
        let name = name_at_home(&s.name, first, s.channels <= MOST_CHANNELS, &other_name);
        let named = |n: &str| self.doc.crossings.iter().any(|c| c.name == n);
        let name = match named(&name) {
            true => format!("{name} {}", s.origin),
            false => name,
        };
        let crossing = Crossing {
            uid: new_id(),
            from: other,
            to: home,
            name,
            stream: s.name.clone(),
            source: s.origin,
            source_session: s.session_id,
            first,
            channels,
            // As others make theirs: a number that a 32-bit reader takes too.
            session_id: (random() >> 33).max(1),
            origin: self.setting.home,
            group: free_group(&taken, random() as u32),
            port: PORT,
            ssrc: (random() as u32).max(1),
            device: streams.device(heard.from).unwrap_or_default().into(),
        };
        let mut doc = self.doc.clone();
        if !doc.add(crossing) {
            return Err("too many streams are kept: remove one first".into());
        }
        self.save(doc)?;
        self.make_carries();
        Ok(())
    }

    fn drop_crossing(&mut self, uid: &str) -> Result<(), String> {
        let uid = Id::parse(uid).ok_or("no such stream")?;
        let mut doc = self.doc.clone();
        doc.crossings.retain(|c| c.uid != uid);
        if doc.crossings.len() == self.doc.crossings.len() {
            return Err("no such stream".into());
        }
        self.save(doc)?;
        for c in self.carries.iter_mut().filter(|c| c.crossing.uid == uid) {
            c.let_go(&mut self.sends, Close::Withdraw);
        }
        self.carries.retain(|c| c.crossing.uid != uid);
        Ok(())
    }

    /// The one device that announces a stream of the name now is the source from now on.
    fn right(&mut self, uid: &str) -> Result<(), String> {
        let uid = Id::parse(uid).ok_or("no such stream")?;
        let streams = self.streams.as_ref().ok_or("the other network is away")?;
        let mut doc = self.doc.clone();
        let c = doc.crossings.iter_mut().find(|c| c.uid == uid);
        let c = c.ok_or("no such stream")?;
        let named = streams.all().filter(|(_, h)| h.stream.name == c.stream);
        let from: BTreeSet<(Ipv4Addr, u64)> = named
            .map(|(_, h)| (h.stream.origin, h.stream.session_id))
            .collect();
        let mut from = from.into_iter();
        let (Some((source, session)), None) = (from.next(), from.next()) else {
            return Err("not one device sends a stream of this name".into());
        };
        (c.source, c.source_session) = (source, session);
        c.device = streams.device(source).unwrap_or_default().into();
        let new = c.clone();
        self.save(doc)?;
        for c in self.carries.iter_mut().filter(|c| c.crossing.uid == uid) {
            c.crossing = new.clone();
        }
        Ok(())
    }

    /// Brings the clock for the other network up, and reads what it does.
    fn lead(&mut self, now_ns: i64) {
        let Some(join) = self.join().cloned() else {
            self.led = None;
            return;
        };
        let service = self.service.clone();
        if let (None, Some(service)) = (&self.led, service) {
            if now_ns >= self.led_again_ns {
                self.led_again_ns = now_ns + AGAIN_NS;
                self.start_lead(&join, &service);
            }
        } else if self.service.is_none() {
            self.clock = Clock::NoClock;
        }
        let clock = match &self.led {
            None => self.clock.clone(),
            Some(led) => match clock_of(&led.port.status()) {
                // Another subnet at the same port: said, and looked for anew.
                Clock::NoPort => match self.find_port(&join) {
                    Found::Elsewhere(net) => Clock::OtherSubnet(net),
                    _ => Clock::NoPort,
                },
                clock => clock,
            },
        };
        self.ask();
        self.say_changes();
        self.clock = clock;
        let foot = self.led.as_ref().map(|led| led.port.foot());
        if let Some(foot) = foot {
            if self.streams.as_ref().is_none_or(|s| !s.is_on(&foot)) {
                // The port came back as another one, or with another address.
                for c in &mut self.carries {
                    c.let_go(&mut self.sends, Close::LeaveAnnounced);
                }
                self.streams = Streams::start(&foot).ok();
            }
        }
    }

    fn find_port(&self, join: &Join) -> Found {
        let net = self.doc.network(join.other).map(|n| n.subnet.as_str());
        other::find(self.setting.home, &join.port, net.unwrap_or_default())
    }

    fn start_lead(&mut self, join: &Join, service: &Arc<PtpService>) {
        let foot = match self.find_port(join) {
            Found::Foot(foot) => foot,
            Found::Elsewhere(net) => {
                self.clock = Clock::OtherSubnet(net);
                return;
            }
            Found::Nowhere => {
                self.clock = Clock::NoPort;
                return;
            }
        };
        let mut config = LeadConfig::default();
        config.comes_back = match join.ask {
            true => ComesBack::Ask,
            false => ComesBack::ByItself,
        };
        let seen = |uid| {
            let n = self.doc.network(uid);
            n.map(|n| seen_of(&n.seen)).unwrap_or_default()
        };
        let mut both = BothSeen::default();
        (both.home, both.other) = (seen(join.home), seen(join.other));
        // A join made a moment ago, of networks seen for the first time.
        config.seen = (both != BothSeen::default()).then_some(both);
        match service.lead_on(&foot, config) {
            Ok(port) => {
                self.led = Some(Led {
                    port,
                    cursor: 0,
                    asked: None,
                });
            }
            Err(e) => self.clock = Clock::Refused(e.to_string()),
        }
    }

    /// Gives the question a number: a new one when it is another question than was shown.
    fn ask(&mut self) {
        let Some(led) = &mut self.led else { return };
        let asks = led.port.status().asks;
        let same = match (&asks, &led.asked) {
            (Some(now), Some(shown)) => now.is_as_shown(shown),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.question += u64::from(asks.is_some());
            led.asked = asks;
        }
    }

    fn say_changes(&mut self) {
        let Some(led) = &mut self.led else { return };
        let leader = self.service.as_ref().and_then(|s| s.status().grandmaster());
        let changes = led.port.changes(&mut led.cursor);
        let status = led.port.status();
        let (home, other) = self.names();
        let names = Names {
            home: &home,
            other: &other,
            computer: &self.setting.computer,
        };
        for change in changes {
            let mut then = status;
            (then.state, then.why, then.stands_still_ns) = (change.state, change.why, None);
            let leader = leader.map(|l| l.to_string());
            let (text, bad) = clock_of(&then).say(&names, leader.as_deref());
            let other = line::name(&other);
            self.lines.push(match bad {
                true => entry!(Warn, Clock, "{}: {}", other, line::other(text)),
                false => entry!(Info, Clock, "{}: {}", other, line::other(text)),
            });
        }
    }

    fn carry(&mut self, now_ns: i64) {
        if self.carries.is_empty() {
            return;
        }
        let service = self.service.clone();
        let has_time = service.as_ref().is_some_and(|s| s.clock().is_some());
        let no_time_ns = match has_time {
            true => None,
            false => Some(self.no_time_ns.unwrap_or(now_ns)),
        };
        self.no_time_ns = no_time_ns;
        let gone = no_time_ns.is_some_and(|since| now_ns - since > NO_TIME_NS);
        let foot = self.led.as_ref().map(|led| led.port.foot());
        let known = self.clock.carries() && !gone;
        let both = service.zip(foot).zip(self.streams.as_ref());
        let (_, other) = self.names();
        for c in &mut self.carries {
            let was = c.state.clone();
            match &both {
                Some(((service, foot), streams)) if known => {
                    let clock = HomeClock {
                        service,
                        grandmaster: service.status().grandmaster(),
                        domain: self.setting.domain,
                    };
                    c.step(streams, foot, &clock, &mut self.sends, now_ns);
                }
                // What is announced stays so: the networks may be joined again in a moment.
                _ => c.let_go(&mut self.sends, Close::LeaveAnnounced),
            }
            let kind = |s: &Carried| std::mem::discriminant(s);
            if kind(&was) != kind(&c.state) && c.state != Carried::Begins {
                self.lines.push(c.line(&other));
            }
        }
        if now_ns - self.counts_at_ns >= S {
            self.counts_at_ns = now_ns;
            for (id, report) in self.sends.reports() {
                if let Some(why) = report.died {
                    for c in &mut self.carries {
                        c.died(id, &why, now_ns);
                    }
                }
            }
            for (id, _, counts) in self.sends.relayed() {
                let late = counts.iter().map(|c| c.late).max().unwrap_or(0);
                let lost = counts.iter().map(|c| c.lost).max().unwrap_or(0);
                for c in &mut self.carries {
                    c.count(id, late, lost, now_ns);
                }
            }
            self.lines.append(&mut self.sends.take_lines());
        }
    }

    /// What was seen of the networks, into the document here.
    fn keep_what_was_seen(&mut self) -> bool {
        let (Some(led), Some(join)) = (&self.led, &self.doc.join) else {
            return false;
        };
        let seen = led.port.seen();
        let (home, other) = (join.home, join.other);
        let mut new = false;
        for (uid, seen) in [(home, &seen.home), (other, &seen.other)] {
            let seen = kept(seen);
            // None seen yet says nothing against what is kept.
            let none = seen.leaders.is_empty() && seen.devices.is_empty();
            if let Some(n) = self
                .doc
                .network_mut(uid)
                .filter(|n| !none && n.seen != seen)
            {
                n.seen = seen;
                new = true;
            }
        }
        new
    }

    /// The sources' names as they are now; true: one is new.
    fn name_sources(&mut self) -> bool {
        let Some(streams) = &self.streams else {
            return false;
        };
        let mut new = false;
        for c in &mut self.carries {
            let name = streams.device(c.crossing.source).unwrap_or_default();
            if name.is_empty() || name == c.crossing.device {
                continue;
            }
            c.crossing.device = name.to_string();
            let uid = c.crossing.uid;
            if let Some(kept) = self.doc.crossings.iter_mut().find(|k| k.uid == uid) {
                kept.device = name.to_string();
                new = true;
            }
        }
        new
    }

    fn keep_seen(&mut self, now_ns: i64) {
        // Soon after a join too: what is not kept is not known again after a crash.
        let first = self.clock.carries() && {
            let other = self.join().and_then(|j| self.doc.network(j.other));
            other.is_some_and(|n| n.seen == Seen::default())
        };
        if now_ns - self.seen_at_ns < if first { AGAIN_NS } else { SEEN_NS } {
            return;
        }
        self.seen_at_ns = now_ns;
        let named = self.name_sources();
        if self.join().is_some() && (self.keep_what_was_seen() || named) {
            let doc = self.doc.clone();
            if let Err(why) = self.save(doc) {
                self.lines.push(entry!(Error, File, "{}", line::other(why)));
            }
        }
    }

    fn facts(&self) -> Facts {
        let joined = self.join().is_some();
        Facts {
            why: String::new(),
            computer: self.setting.computer.clone(),
            ports: self.ports.clone(),
            look: self.look_facts(),
            join: joined.then(|| self.join_facts()),
            streams: match &self.streams {
                Some(s) if joined => s.facts(),
                _ => Vec::new(),
            },
            more: 0,
            crossings: self
                .carries
                .iter()
                .map(|c| self.crossing_facts(c))
                .collect(),
            most: self.at_home.most,
            said: self.said.clone(),
        }
    }

    fn crossing_facts(&self, c: &Carry) -> CrossingFacts {
        let (_, other) = self.names();
        let (text, bad) = c.state.say(&other);
        let of = &c.crossing;
        let now = self.streams.as_ref().and_then(|s| s.device(of.source));
        CrossingFacts {
            uid: c.crossing.uid.to_string(),
            name: c.crossing.name.clone(),
            key: c.key().to_string(),
            first: c.crossing.first,
            channels: c.crossing.channels,
            group: format!("{}:{}", of.group, of.port),
            stream: of.stream.clone(),
            device: now.unwrap_or(&of.device).to_string(),
            from: of.source.to_string(),
            text,
            bad,
            other_device: matches!(c.state, Carried::OtherDevice(_)),
        }
    }

    fn look_facts(&self) -> Option<LookFacts> {
        let look = self.look.as_ref()?;
        let (home, other) = self.known(look);
        let name = |n: Option<&Network>| n.map(|n| n.name.clone()).unwrap_or_default();
        let (home_name, other_name) = (name(home), name(other));
        let or = |name: &str, other: &str| match name {
            "" => other.to_string(),
            name => name.to_string(),
        };
        let shown = (
            or(&home_name, "this network"),
            or(&other_name, "the other network"),
        );
        let judged = self.judge(
            look,
            Names {
                home: &shown.0,
                other: &shown.1,
                computer: &self.setting.computer,
            },
        );
        let none = || "None".to_string();
        let home_net = Foot::at(self.setting.home).map(|f| other::subnet(&f));
        let streams = self.streams.as_ref();
        // The streams of one session that is listed both ways are counted once.
        let count = streams.map_or(0, |s| s.facts().len()).to_string();
        let senders = streams.map_or(0, Streams::senders).to_string();
        // How far the other's clock is from home's, as a person reads it.
        let time = judged.jump_ns.map(|ns| words::apart(ns.saturating_neg()));
        let row = |label: &str, home: String, other: String| (label.to_string(), home, other);
        let both = vec![
            row(
                "Subnet",
                home_net.unwrap_or_default(),
                other::subnet(&look.foot),
            ),
            row("Port", String::new(), look.foot.name.clone()),
            row("Senders", String::new(), senders),
            row("Streams", String::new(), count),
            row(
                "Clock",
                judged.home.clone().unwrap_or_else(none),
                judged.other.clone().unwrap_or_else(none),
            ),
            row("Time", String::new(), time.unwrap_or_default()),
        ];
        let loses = judged.winner == Winner::Other && judged.done;
        let then = judged.then().into_iter();
        let then = then.map(|r| Row::new(&r.label, words::sentence(&r.text)));
        Some(LookFacts {
            port: look.foot.address.to_string(),
            done: judged.done,
            both,
            then: then.collect(),
            why: words::sentence(&judged.why_not()),
            make_primary: judged.home.clone().filter(|_| loses).unwrap_or_default(),
            small: judged.is_small(),
            home: home_name,
            other: other_name,
        })
    }

    /// The port in the other network: its name, and its address there.
    fn port(&self, join: &Join) -> String {
        match &self.led {
            Some(led) => {
                let foot = led.port.foot();
                format!("{}, {}", foot.name, foot.address)
            }
            None => format!("{}, {}", join.port, join.address),
        }
    }

    /// What is wrong with the join now. One of the same kind goes on since it began.
    fn fault(&self) -> Option<Fault> {
        let port = self.port(self.join()?);
        let (home, other) = self.names();
        let names = Names {
            home: &home,
            other: &other,
            computer: &self.setting.computer,
        };
        let asked = self.led.as_ref().and_then(|led| led.asked);
        let (kind, text, detail) = match asked {
            Some(Question::HomeWouldLose(p)) => Clock::Better(who(&p)).fault(&names, &port),
            _ => self.clock.fault(&names, &port),
        }
        .or_else(|| {
            let also = self.led.as_ref()?.port.status().also_gives?;
            let text = format!("{} leads too", who(&also));
            Some((FaultKind::Clock, text.clone(), text))
        })?;
        let was = self.fault.as_ref().filter(|f| f.kind == kind);
        Some(Fault {
            kind,
            text,
            detail,
            since_ms: was.map_or_else(unix_ms, |f| f.since_ms),
        })
    }

    fn join_facts(&self) -> JoinFacts {
        let (home, other) = self.names();
        let names = Names {
            home: &home,
            other: &other,
            computer: &self.setting.computer,
        };
        let status = self.service.as_ref().map(|s| s.status());
        let leader = status.and_then(|s| s.grandmaster()).map(|g| g.to_string());
        let (text, bad) = self.clock.say(&names, leader.as_deref());
        let led = self.led.as_ref().map(|led| led.port.status());
        let mut rows = vec![
            Row::new(
                &home,
                match &leader {
                    Some(leader) => format!("Clock {leader}"),
                    None => "No clock".into(),
                },
            ),
            Row::bad(&other, text, bad),
        ];
        let accuracy = led
            .and_then(|l| l.announces)
            .map(|a| match a.clock_accuracy {
                ..=0x29 => "within 1 ms",
                0x2a | 0x2b => "within 10 ms",
                _ => "not known",
            });
        if let Some(accuracy) = accuracy {
            rows.push(Row::new("Time", format!("Accuracy in {other}: {accuracy}")));
        }
        if let Some(port) = led.and_then(|l| l.also_gives) {
            rows.push(Row::bad("Also leads", who(&port), true));
        }
        if let Some(port) = led.and_then(|l| l.claims) {
            let text = format!("{} says it leads, and gives no time", who(&port));
            rows.push(Row::bad("Also", text, true));
        }
        if let Some(join) = self.join() {
            rows.push(Row::new("Port", self.port(join)));
            let back = match join.ask {
                true => "Time jump: ask first",
                false => "Time jump: follows by itself",
            };
            rows.push(Row::new("Later", back));
        }
        let used = format!("{} of {} in use", self.carries.len(), self.at_home.most);
        rows.push(Row::new("Sound", used));
        let asked = self.led.as_ref().and_then(|led| led.asked);
        let loses = matches!(asked, Some(Question::HomeWouldLose(_)))
            || matches!(self.clock, Clock::Better(_));
        let asks = asked.map(|q| {
            let (text, yes) = ask_of(&q).say(&names);
            AskFacts {
                question: self.question,
                text,
                yes,
            }
        });
        JoinFacts {
            home: home.clone(),
            other: other.clone(),
            rows,
            asks,
            leader: match self.clock.carries() {
                true => leader.clone().unwrap_or_default(),
                false => String::new(),
            },
            accuracy: accuracy.filter(|a| *a != "not known").unwrap_or("").into(),
            devices: self.streams.as_ref().map_or(0, Streams::devices),
            port: self.join().map(|j| self.port(j)).unwrap_or_default(),
            fault: self.fault.clone(),
            make_primary: leader.filter(|_| loses).unwrap_or_default(),
        }
    }

    /// The engine stops: the other network hears no more of this clock, and what came over is withdrawn.
    fn end(&mut self) {
        for c in &mut self.carries {
            c.let_go(&mut self.sends, Close::Withdraw);
        }
        self.sends.stop_all();
        if self.keep_what_was_seen() {
            let _ = document::save(&self.setting.dir, &self.doc);
        }
        self.led = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clocks_name_is_kept_and_read_again() {
        let id = ClockIdentity([0, 0x1d, 0xc1, 0xff, 0xfe, 1, 2, 3]);
        assert_eq!(clocks(&strings(&[id])), [id]);
        let bad = ["", "00-1D", "00-1D-C1-FF-FE-01-02-03-04", "x"].map(String::from);
        assert!(clocks(&bad).is_empty());
    }

    #[test]
    fn the_name_at_home_says_which_network_it_is_from() {
        assert_eq!(name_at_home("Mic 1", 1, true, "Theatre"), "Mic 1 (Theatre)");
        let part = name_at_home("Desk", 9, false, "Theatre");
        assert_eq!(part, "Desk 9 (Theatre)");
        let long = name_at_home(&"x".repeat(400), 1, true, "Theatre");
        assert!(long.ends_with("(Theatre)") && long.len() < 64);
    }

    #[test]
    fn no_network_joins_itself() {
        assert!(matches!(
            other::find(Ipv4Addr::LOCALHOST, "no such port", "203.0.113.0/24"),
            Found::Nowhere
        ));
    }
}
