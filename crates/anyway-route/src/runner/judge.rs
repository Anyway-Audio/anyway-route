// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A judge of what is heard: the real [`Runner`], mixers and guards in a time of their own, where each
//! channel of each stream is a level of its own, so that every sample says what it is. It changes routes,
//! streams, sessions and sound devices at random, and holds each output to a few sentences:
//!
//! - what is chosen last is heard once its stream is there, and then nothing else, nor silence;
//! - until then what was heard goes on, if its stream does, and that is told;
//! - an output that is switched off is silent;
//! - at rest nothing is left over: no feed, session, memory or word.
//!
//! A change reaches the mixer in a pass of the engine, and one that begins as it is taken back is known a pass
//! later: so a wrong stream for up to [`MOST_MS`] is not judged, if it begins just after a change.
//!
//! By hand, for long: `J_N=3000 cargo test --release -p anyway-route --lib judge_random -- --nocapture`.
//! `J_FROM` is the first seed, `J_STEPS` how many changes each run has, `J_KINDS` what may happen beside them
//! (1: sessions made anew with a break, 2: devices lost or standing still, 4: packets lost, 8: delays chosen;
//! without it each in turn). One run alone (`J_N=1`) tells all it did, and what the runner held from `J_DUMP` to `J_DUMP_TO`, in ms.

use std::cell::RefCell;

use anyway_stream::clock::ClockModel;
use anyway_stream::ring::{ring, RingWriter};

use super::*;
use crate::sink::TestSink;

const RATE: u32 = 48_000;
const PTP_NS: i64 = 1_797_000_000_000_000_000;
const MEDIA: MediaClock = MediaClock {
    sample_rate: RATE,
    offset: 0,
};
const STEP: u64 = 16;

const TOO_SOON: &str = "silent before the choice is there";
const FELL: &str = "the choice played, and fell silent";

/// The longest pass of the runner here is 50 ms: a wrong stream is heard for one, a fade and a block. Only one
/// that begins as long after a change at most: what begins later has nothing to wait for.
const MOST_MS: f64 = 100.0;

/// A device that goes on after it stood still: a new feed listens to it for 200 ms before it begins (Anyway
/// Stream's), also one that goes on in the place of another, and a pass and a block more. What was heard may
/// fall silent until then, or go on.
const LISTENS: u64 = 48 * 310;

struct Fixed(ClockModel);
impl ClockSource for Fixed {
    fn clock(&self) -> Option<ClockModel> {
        Some(self.0)
    }
    fn try_clock(&self) -> Option<Option<ClockModel>> {
        Some(Some(self.0))
    }
}

struct Ring {
    writer: RingWriter,
    reader: RingReader,
    from: i64,
    last: Option<i64>,
}
struct Stream {
    sends: bool,
    /// Since which frame of the world, without a hole.
    whole_since: i64,
    loses: u64,
    late: i64,
    next: i64,
    rings: BTreeMap<u64, Ring>,
}
struct World {
    began_ns: i64,
    clock: Arc<Fixed>,
    frame: i64,
    streams: Vec<Stream>,
    random: u64,
}
thread_local!(static WORLD: RefCell<Option<World>> = const { RefCell::new(None) });

/// The audio of session `source.session`, if a judge's stream has this name: from its world, not the network.
pub(super) fn source(name: &str, source: play::Source) -> play::Source {
    if judge2::number(name).is_some() {
        return judge2::source(name, source);
    }
    WORLD.with_borrow_mut(|w| {
        let Some((w, n)) = w.as_mut().zip(number(name)) else {
            return source;
        };
        let wait = 48 * (w.rand(30) as i64);
        let from = w.frame + wait;
        let ring = w.streams[n].rings.entry(source.session).or_insert_with(|| {
            let (writer, reader) = ring(2, RATE as usize * 2);
            Ring {
                writer,
                reader,
                from,
                last: None,
            }
        });
        play::Source {
            reader: ring.reader.clone(),
            clock: w.clock.clone(),
            media: MEDIA,
            running_late: Arc::default(),
            ..source
        }
    })
}

/// The time in a judge's world, where this thread has one: the runner reads its clock by it, as it is told it
/// at each report, however long the machine takes for that.
pub(super) fn now_ns() -> Option<i64> {
    let first = MEDIA.frame(PTP_NS);
    let ns = |frame| (frame - first) * 1_000_000_000 / i64::from(RATE);
    let own = WORLD.with_borrow(|w| w.as_ref().map(|w| w.began_ns + ns(w.frame)));
    own.or_else(judge2::now_ns)
}

fn number(name: &str) -> Option<usize> {
    name.strip_prefix("judge ")?.parse().ok()
}

/// When such a session had its last packet, if it had one.
pub(super) fn last_packet_ns(name: &str, session: u64) -> Option<Option<i64>> {
    if judge2::number(name).is_some() {
        return judge2::last(name, session);
    }
    WORLD.with_borrow(|w| {
        let w = w.as_ref()?;
        let ring = w.streams[number(name)?].rings.get(&session);
        let first = MEDIA.frame(PTP_NS);
        let ns = |frame| w.began_ns + (frame - first) * 1_000_000_000 / i64::from(RATE);
        Some(ring.and_then(|r| r.last).map(ns))
    })
}

impl World {
    fn rand(&mut self, most: u64) -> u64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random % most
    }
    fn send(&mut self) {
        for n in 0..self.streams.len() {
            loop {
                let s = &self.streams[n];
                if s.next + 48 > self.frame - s.late {
                    break;
                }
                let loses = s.loses;
                let lost = loses > 0 && self.rand(100) < loses;
                let s = &mut self.streams[n];
                if !s.sends || lost {
                    s.whole_since = s.next + 48;
                }
                if s.sends && !lost {
                    let l = [level(n, 0), level(n, 1)];
                    let samples: Vec<f32> = l.iter().copied().cycle().take(96).collect();
                    for r in s.rings.values_mut().filter(|r| r.from <= s.next) {
                        r.writer.put(MEDIA.timestamp(s.next), &samples);
                        r.last = Some(s.next + 48);
                    }
                }
                s.next += 48;
            }
        }
    }
}

/// Whether stream `n` has sent for a second, with no packet lost.
fn is_whole(n: usize) -> bool {
    let whole = |s: &Stream| s.whole_since + 48_000 < s.next;
    WORLD.with_borrow(|w| w.as_ref().is_some_and(|w| whole(&w.streams[n])))
}

const STREAMS: usize = 6;
fn level(n: usize, c: usize) -> f32 {
    0.9 * 1.6f32.powi(-((n * 2 + c) as i32))
}
type Id = (usize, u16);
#[derive(Clone, Copy, PartialEq, Debug)]
enum Heard {
    Silence,
    Is(Id),
    Other,
}
fn what(s: f32) -> Heard {
    if s.abs() < 1e-5 {
        return Heard::Silence;
    }
    for n in 0..STREAMS {
        for c in 0..2 {
            let l = level(n, c);
            if (s - l).abs() < l * 1e-3 {
                return Heard::Is((n, c as u16));
            }
        }
    }
    Heard::Other
}

const OUTPUTS: usize = 6; // 0..4 on the card, 4..6 on block 1
fn at(o: usize) -> usize {
    if o < 4 {
        o
    } else {
        BLOCK_OUTPUTS + o - 4
    }
}

struct Card {
    sink: TestSink,
    channels: usize,
    block: u64,
    first: usize,
    next: u64,
    stands: bool,
    /// Until when a new feed may listen to it first, as it stood still.
    listens: u64,
    missed: usize,
    there: bool,
}

#[derive(Clone)]
struct Out {
    want: Option<Id>,
    /// What may go on until `want` begins.
    before: Vec<Id>,
    began: bool,
    since: u64,
    now: Heard,
    run: u64,
    /// The stream that was heard as the choice changed, for as long as it sends whole: it goes on until
    /// what is chosen begins.
    goes_on: Option<usize>,
    /// What is chosen has begun, and its stream sends whole: it does not fall silent any more.
    plays: bool,
    /// Until when it was switched off: what is heard a moment later may be from before that.
    off_until: u64,
    told_wrong: Option<(u64, &'static str)>,
    /// What is wrong with it now, for how long, and whether that began just after a change.
    going: Option<(&'static str, u64, bool)>,
    bad: BTreeMap<(&'static str, bool), u64>,
    unjudged_until: u64,
}

pub(super) struct Judge {
    runner: Runner,
    cards: Vec<Card>,
    opened: Arc<std::sync::Mutex<TestSink>>,
    frame: u64,
    began_ns: i64,
    streams: Vec<StreamInfo>,
    /// By subscription: its stream, and by output its channel.
    subs: Vec<Option<(usize, [Option<u16>; OUTPUTS])>>,
    /// Joined in the runner.
    joined: Vec<bool>,
    outs: Vec<Out>,
    every: u64,
    since_report: u64,
    /// When anything was changed last.
    changed: u64,
    pub log: Vec<String>,
    pub found: BTreeMap<String, (u64, f64)>,
    guarded: bool,
    pub clean: bool,
}

fn stream(n: usize) -> StreamInfo {
    StreamInfo {
        name: format!("judge {n}"),
        origin: Ipv4Addr::LOCALHOST,
        session_id: 1 + n as u64,
        session_version: 1,
        destination: Ipv4Addr::new(239, 69, 230, 1 + n as u8),
        port: 5700,
        ttl: 32,
        payload_type: 97,
        encoding: anyway_stream::proto::pcm::Encoding::L24,
        sample_rate: RATE,
        channels: 2,
        frames_per_packet: 48,
        ref_clock: RefClock::Local,
        media_clock_offset: Some(0),
        source: None,
    }
}

impl Judge {
    pub fn new(guarded: bool, blocks: [u64; 2], seed: u64) -> Judge {
        let make = |n| {
            if guarded {
                TestSink::guarded(n, RATE)
            } else {
                TestSink::new(n, RATE)
            }
        };
        let began_ns = net::local_now_ns();
        let sinks = [make(4), make(2)];
        sinks.iter().for_each(|s| s.start_clock_at(began_ns));
        let opened = Arc::new(std::sync::Mutex::new(sinks[0].clone()));
        let of = opened.clone();
        let mut runner = Runner::new(
            Ipv4Addr::LOCALHOST,
            Box::new(move || {
                let s = of.lock().unwrap().clone();
                match s.failed() {
                    Some(e) => Err(e),
                    None => Ok(Box::new(s) as Box<dyn Sink>),
                }
            }),
        );
        runner.open_if_missing();
        runner.set_card(1, Some(Box::new(sinks[1].clone())));
        let frame = MEDIA.frame(PTP_NS);
        let clock = Arc::new(Fixed(ClockModel::fixed(began_ns, PTP_NS)));
        let streams = (0..STREAMS)
            .map(|_| Stream {
                sends: true,
                whole_since: frame,
                loses: 0,
                late: 0,
                next: frame,
                rings: BTreeMap::new(),
            })
            .collect();
        WORLD.set(Some(World {
            began_ns,
            clock,
            frame,
            streams,
            random: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1,
        }));
        let [a, b] = sinks;
        let card = |sink, channels, block, first| Card {
            sink,
            channels,
            block,
            first,
            next: 0,
            stands: false,
            listens: 0,
            missed: 0,
            there: true,
        };
        let out = Out {
            want: None,
            before: vec![],
            began: false,
            since: 0,
            now: Heard::Silence,
            run: 0,
            goes_on: None,
            plays: false,
            off_until: 0,
            told_wrong: None,
            going: None,
            bad: BTreeMap::new(),
            unjudged_until: 0,
        };
        let mut j = Judge {
            runner,
            cards: vec![card(a, 4, blocks[0], 0), card(b, 2, blocks[1], 4)],
            opened,
            frame: 0,
            began_ns,
            streams: (0..STREAMS).map(stream).collect(),
            subs: vec![None; 4],
            joined: vec![false; 4],
            outs: vec![out; OUTPUTS],
            every: 480,
            since_report: 0,
            changed: 0,
            log: vec![],
            found: BTreeMap::new(),
            guarded,
            clean: true,
        };
        j.run(300);
        j
    }
    pub fn rand(&mut self, most: u64) -> u64 {
        WORLD.with_borrow_mut(|w| w.as_mut().unwrap().rand(most))
    }
    fn with<T>(&self, n: usize, f: impl FnOnce(&mut Stream) -> T) -> T {
        WORLD.with_borrow_mut(|w| f(&mut w.as_mut().unwrap().streams[n]))
    }
    fn now_ns(&self) -> i64 {
        self.began_ns + (self.frame * 1_000_000_000 / u64::from(RATE)) as i64
    }
    fn say(&mut self, s: String) {
        let ms = self.frame as f64 / 48.0;
        self.log.push(format!("{ms:9.1} {s}"));
    }
    /// Whether what begins at `frame` may be the last change on its way.
    fn is_soon(&self, frame: u64) -> bool {
        frame as f64 <= self.changed as f64 + MOST_MS * 48.0
    }
    fn find(&mut self, kind: String, ms: f64) {
        let new = !self.found.contains_key(&kind);
        let e = self.found.entry(kind.clone()).or_insert((0, 0.0));
        e.0 += 1;
        e.1 = e.1.max(ms);
        if new {
            self.say(format!("FOUND {kind} {ms:.1}"));
        }
    }

    pub fn run(&mut self, ms: u64) {
        let until = self.frame + ms * 48;
        while self.frame < until {
            self.frame += STEP;
            WORLD.with_borrow_mut(|w| {
                let w = w.as_mut().unwrap();
                w.frame += STEP as i64;
                w.send();
            });
            for n in 0..self.cards.len() {
                if self.frame < self.cards[n].next + self.cards[n].block {
                    continue;
                }
                self.cards[n].next += self.cards[n].block;
                let c = &mut self.cards[n];
                if c.stands || !c.there {
                    c.missed += c.block as usize;
                    if c.stands {
                        c.listens = self.frame + LISTENS;
                    }
                    let (a, b, f) = (c.first, c.channels, self.frame);
                    for out in &mut self.outs[a..a + b] {
                        if out.since + 48_000 > f || c.stands {
                            out.since = f;
                        }
                    }
                    continue;
                }
                if c.missed > 0 {
                    c.sink.skip(std::mem::take(&mut c.missed));
                }
                let (first, channels, block) = (c.first, c.channels, c.block as usize);
                let data = c.sink.render(block);
                for o in 0..channels {
                    for f in 0..block {
                        self.sample(first + o, data[f * channels + o]);
                    }
                }
            }
            self.since_report += STEP;
            if self.since_report >= self.every {
                self.report();
            }
        }
    }

    fn sample(&mut self, o: usize, s: f32) {
        let h = what(s);
        let frame = self.frame;
        let guard = 5;
        let card = &self.cards[usize::from(o >= 4)];
        let (block, listens) = (card.block, frame <= card.listens);
        // Commands reach the mixer a block later, a fade of 5 ms, the guard's 5 ms.
        let slack = 2 * block + 48 * (12 + guard);
        let soon = self.is_soon(frame);
        let out = &mut self.outs[o];
        if h == out.now {
            out.run += 1;
        } else {
            out.now = h;
            out.run = 1;
        }
        let past = frame > out.since + slack;
        let judged = frame > out.unjudged_until;
        let mut bad: Option<&'static str> = None;
        // A fade passes every level: only one that stays is a stream.
        let h = if matches!(h, Heard::Is(_)) && out.run < 24 {
            return;
        } else {
            h
        };
        if let Heard::Is((n, _)) = h {
            out.goes_on = out.goes_on.filter(|last| *last == n);
        }
        match h {
            Heard::Is(id) if out.want == Some(id) => {
                // What was heard before may be the same, and go yet.
                out.began |= past || !out.before.contains(&id);
                // Of a session left just now, too.
                out.plays |= out.began && frame > out.unjudged_until + (MOST_MS * 48.0) as u64;
            }
            Heard::Is(id) => {
                if !past {
                    if !out.before.contains(&id) {
                        out.before.push(id);
                    }
                } else if out.want.is_none() {
                    bad = Some("heard though off");
                } else if out.began {
                    bad = Some("another heard after the choice began");
                } else if listens && out.want.is_some_and(|w| w.0 == id.0) {
                    // Another channel of the same stream, which has just come back.
                } else if !out.before.contains(&id) {
                    bad = Some("a stream nobody chose now");
                }
            }
            Heard::Other => {
                if out.run > 48 * 12 && self.clean {
                    bad = Some("two at once, or a fade for long");
                }
            }
            // In a stand and just after it, it may: then it is looked at again.
            Heard::Silence => {
                if out.plays && out.run >= 24 && !listens {
                    out.plays = false;
                    if out.want.is_some_and(|w| is_whole(w.0)) {
                        out.bad.insert((FELL, false), 0);
                    }
                }
            }
        }
        let bad = bad.filter(|_| judged);
        match (&mut out.going, bad) {
            (Some((k, n, _)), Some(b)) if *k == b => *n += 1,
            (going, bad) => {
                if let Some((k, n, soon)) = going.take() {
                    let e = out.bad.entry((k, soon)).or_default();
                    *e = (*e).max(n);
                }
                *going = bad.map(|b| (b, 1, soon));
            }
        }
    }

    fn report(&mut self) {
        self.since_report = 0;
        let now = self.now_ns();
        self.runner.drop_failed();
        self.runner.reports(now);
        self.runner.collect();
        let ms = self.frame / 48;
        if ms >= env("J_DUMP", u64::MAX) && ms < env("J_DUMP_TO", 0) {
            self.dump();
        }
        let whole: Vec<bool> = (0..STREAMS).map(is_whole).collect();
        let still = self.runner.still_heard(self.now_ns());
        for o in 0..OUTPUTS {
            let told: Vec<_> = still
                .iter()
                .filter(|s| s.outputs.contains(&at(o)))
                .map(|s| s.name.clone())
                .collect();
            let out = &mut self.outs[o];
            let c = &self.cards[usize::from(o >= 4)];
            out.goes_on = out.goes_on.filter(|n| whole[*n] && c.there && !out.began);
            out.plays &= c.there && out.want.is_some_and(|w| whole[w.0]);
            // In a stand and just after it, it may: then it is asked for again.
            let judged = !c.stands && self.frame > c.listens;
            let silent = out.now == Heard::Silence && out.run > 48 * 20;
            if out.goes_on.is_some() && judged && silent {
                out.goes_on = None;
                out.bad.insert((TOO_SOON, false), out.run);
            }
            let wrong = match out.now {
                _ if c.stands || !c.there => false,
                Heard::Is(id) if out.run > 48 * 5 => {
                    let name = format!("judge {}", id.0);
                    if out.want == Some(id) {
                        told.iter().any(|t| *t != name)
                    } else {
                        !told.contains(&name)
                    }
                }
                _ => false,
            };
            let is = out.want.map(Heard::Is) == Some(out.now);
            let kind = if is {
                "said still heard, though the choice plays"
            } else {
                "another heard, and not said"
            };
            match (out.told_wrong, wrong) {
                (Some((_, k)), true) if k == kind => {}
                (was, _) => {
                    if let Some((from, k)) = was.filter(|w| self.frame - w.0 > self.every + 48 * 60)
                    {
                        let soon = from as f64 <= self.changed as f64 + MOST_MS * 48.0;
                        let e = out.bad.entry((k, soon)).or_default();
                        *e = (*e).max(self.frame - from);
                    }
                    out.told_wrong = wrong.then_some((self.frame, kind));
                }
            }
        }
        // Rings of sessions that have gone.
        let mut live = BTreeSet::new();
        for h in self
            .runner
            .held
            .values()
            .chain(self.runner.leaving.iter().map(|(_, h)| h))
        {
            live.insert(h.session_number);
            live.extend(h.replaced.iter().map(|r| r.0));
        }
        WORLD.with_borrow_mut(|w| {
            w.as_mut()
                .unwrap()
                .streams
                .iter_mut()
                .for_each(|s| s.rings.retain(|n, _| live.contains(n)))
        });
        self.gather();
    }

    fn gather(&mut self) {
        for o in 0..OUTPUTS {
            for ((k, soon), n) in std::mem::take(&mut self.outs[o].bad) {
                let ms = n as f64 / 48.0;
                if soon && ms <= MOST_MS {
                    continue;
                }
                let s = k.to_string();
                self.say(format!(
                    "  output {o}: {k}: {ms:.1} ms, now {:?}, want {:?}",
                    self.outs[o].now, self.outs[o].want
                ));
                self.find(s, ms);
            }
        }
    }

    fn map(&self, id: usize) -> Option<Vec<Option<u16>>> {
        let (_, m) = self.subs[id].as_ref()?;
        m.iter().any(Option::is_some).then(|| {
            let mut v = vec![None; BLOCK_OUTPUTS + 2];
            m.iter().enumerate().for_each(|(o, c)| v[at(o)] = *c);
            v
        })
    }
    fn join(&self, id: usize, over: bool) -> Action {
        Action::Join {
            id: id as u32,
            stream: self.streams[self.subs[id].as_ref().unwrap().0].clone(),
            second: None,
            wait_for_ptp_ms: 0,
            stream_clock: true,
            listen: false,
            watch: false,
            from: [Some(Ipv4Addr::LOCALHOST), None],
            over_running: over,
        }
    }
    fn wanted(&mut self, chosen: BTreeSet<u32>) {
        let mut w = vec![None; BLOCK_OUTPUTS + 2];
        for (id, s) in self.subs.iter().enumerate() {
            if let Some((_, m)) = s {
                m.iter()
                    .enumerate()
                    .filter(|(_, c)| c.is_some())
                    .for_each(|(o, _)| w[at(o)] = Some(id as u32));
            }
        }
        self.runner.set_wanted(w, chosen);
    }
    /// The new patch, as the engine carries it out in one pass.
    pub fn edit(
        &mut self,
        new: Vec<Option<(usize, [Option<u16>; OUTPUTS])>>,
        late_join: bool,
        what: &str,
    ) {
        let old = std::mem::replace(&mut self.subs, new);
        self.changed = self.frame;
        let text = format!("{what}: {:?}", self.subs);
        self.say(text);
        let wants: Vec<Option<Id>> = (0..OUTPUTS)
            .map(|o| {
                self.subs
                    .iter()
                    .flatten()
                    .find_map(|(n, m)| m[o].map(|c| (*n, c)))
            })
            .collect();
        for (o, (out, want)) in self.outs.iter_mut().zip(wants).enumerate() {
            let stands = self.cards[usize::from(o >= 4)].stands;
            if out.want.is_none() {
                out.off_until = self.frame;
            }
            if out.want != want {
                let was = out.want.filter(|_| out.began);
                // Switched off for a moment, it is silent from then on.
                let on = self.frame > out.off_until + 48 * 60 && want.is_some();
                let last = out.want;
                out.want = want;
                out.began = false;
                out.plays = false;
                out.since = self.frame;
                out.goes_on = match out.now {
                    // What was heard as it came to a stand, unless it was switched off since.
                    _ if stands => out
                        .goes_on
                        .or(was.map(|w| w.0))
                        .filter(|_| last.and(want).is_some()),
                    Heard::Is((n, _)) if out.run > 48 * 20 && on => Some(n),
                    _ => out.goes_on.filter(|_| on),
                };
                let mut before = std::mem::take(&mut out.before);
                out.before = match (out.now, was) {
                    // Any choice since it stands still may begin before it hears that it is taken back.
                    _ if stands => {
                        before.extend(last);
                        before
                    }
                    (Heard::Is(id), _) | (_, Some(id)) => vec![id],
                    _ => before,
                };
                // Begun while its stream did not send, it is heard once that does, until the choice begins.
                out.before.extend(last.filter(|last| !is_whole(last.0)));
            }
        }
        let chosen: BTreeSet<u32> = (0..old.len())
            .filter(|i| matches!((&old[*i], &self.subs[*i]), (Some(a), Some(b)) if a.0 != b.0))
            .map(|i| i as u32)
            .collect();
        let mut acts: Vec<(u64, Vec<Action>)> = vec![];
        for i in 0..old.len() {
            let id = i as u32;
            let mut a = vec![];
            let other = matches!((&old[i], &self.subs[i]), (Some(a), Some(b)) if a.0 != b.0);
            let map = self.map(i);
            if map.is_none() {
                if self.joined[i] {
                    a.push(Action::Leave { id });
                    self.joined[i] = false;
                }
            } else if other || !self.joined[i] {
                if self.joined[i] {
                    a.push(Action::Leave { id });
                    self.joined[i] = false;
                }
                if !late_join {
                    a.push(self.join(i, false));
                    self.joined[i] = true;
                }
            } else if old[i] != self.subs[i] {
                a.push(Action::Refeed { id });
            }
            if !a.is_empty() {
                let r = self.rand(1000);
                acts.push((r, a));
            }
        }
        acts.sort_by_key(|a| a.0);
        self.wanted(chosen);
        for a in acts.into_iter().flat_map(|a| a.1) {
            self.apply(&a);
        }
        self.report();
    }
    fn apply(&mut self, a: &Action) {
        let id = match a {
            Action::Join { id, .. } | Action::Refeed { id } | Action::Leave { id } => *id as usize,
            _ => return,
        };
        let map = if matches!(a, Action::Leave { .. }) {
            None
        } else {
            self.map(id)
        };
        if let Err(e) = self.runner.apply(a, map) {
            self.say(format!("  said {e}"));
        }
    }
    /// The joins that waited for the stream to be found.
    pub fn join_rest(&mut self) {
        self.changed = self.frame;
        for i in 0..self.subs.len() {
            if self.map(i).is_some() && !self.joined[i] {
                self.joined[i] = true;
                let a = self.join(i, false);
                self.say(format!("found: {i}"));
                self.wanted(BTreeSet::new());
                self.apply(&a);
            }
        }
        self.report();
    }
    /// The resolver's own: another session of the same stream, over what plays or not.
    pub fn anew(&mut self, id: usize, over: bool) {
        if !self.joined[id] || self.map(id).is_none() {
            return;
        }
        self.say(format!("anew {id}, over {over}"));
        self.changed = self.frame;
        self.wanted(BTreeSet::new());
        if !over {
            for o in 0..OUTPUTS {
                let out = &mut self.outs[o];
                // Its own outputs may fall silent and begin again, and so may what it still plays elsewhere.
                out.unjudged_until = self.frame;
                (out.goes_on, out.plays, out.off_until) = (None, false, self.frame);
            }
            let a = Action::Leave { id: id as u32 };
            self.apply(&a);
        }
        let a = self.join(id, over);
        self.apply(&a);
        self.report();
    }
    fn stand(&mut self, n: usize, on: bool) {
        self.say(format!("card {n} stands still: {on}"));
        self.changed = self.frame;
        self.cards[n].stands = on;
    }
    pub fn lose(&mut self, n: usize) {
        self.say(format!("card {n} lost"));
        self.changed = self.frame;
        if n == 0 {
            self.cards[0].sink.fail("pulled");
        } else {
            self.runner.set_card(1, None);
        }
        self.cards[n].there = false;
        self.cards[n].stands = false;
        self.report();
    }
    pub fn back(&mut self, n: usize) {
        self.say(format!("card {n} back"));
        self.changed = self.frame;
        let c = &mut self.cards[n];
        c.there = true;
        c.missed = 0;
        c.sink = if self.guarded {
            TestSink::guarded(c.channels, RATE)
        } else {
            TestSink::new(c.channels, RATE)
        };
        let first = c.first;
        let channels = c.channels;
        let sink = c.sink.clone();
        sink.start_clock_at(self.now_ns());
        if n == 0 {
            *self.opened.lock().unwrap() = sink;
            assert!(self.runner.open_if_missing());
        } else {
            self.runner.set_card(1, Some(Box::new(sink)));
        }
        for o in first..first + channels {
            let out = &mut self.outs[o];
            out.before.clear();
            (out.began, out.plays) = (false, false);
            out.now = Heard::Silence;
            out.since = self.frame.saturating_sub(48_000);
        }
        self.report();
    }

    fn dump(&mut self) {
        let mut all = vec![];
        let left = self.runner.leaving.iter().map(|(id, h)| ("left", id, h));
        for (k, id, h) in self
            .runner
            .held
            .iter()
            .map(|(id, h)| ("held", id, h))
            .chain(left)
        {
            for (b, p) in &h.plays {
                let f = |f: &play::Feed| {
                    format!(
                        "#{} id {:?} of {} map {:?} heard {} start {:?}",
                        f.number,
                        f.id,
                        h.stream.name,
                        f.map.iter().take(4).collect::<Vec<_>>(),
                        f.heard,
                        f.stats.start()
                    )
                };
                all.push(format!(
                    "  {k} {id} session {} has {:?} block {b}: newest {:?}; earlier {:?}",
                    h.session_number,
                    h.session.as_ref().map(|s| s.used_channels()),
                    p.feed.as_ref().map(f),
                    p.earlier
                        .iter()
                        .map(|e| (f(&e.feed), e.asked))
                        .collect::<Vec<_>>()
                ));
            }
        }
        let now: Vec<_> = self.outs.iter().map(|o| o.now).collect();
        self.say(format!("  -- {now:?}"));
        all.into_iter().for_each(|l| self.say(l));
    }
    /// Everything there and nothing chosen for a while: what must be.
    pub fn settled(&mut self) {
        let mut feeds = [0; 2];
        for i in 0..self.subs.len() {
            if let Some(m) = self.map(i) {
                feeds[0] += usize::from(plays(part(&m, 0)));
                feeds[1] += usize::from(plays(part(&m, 1)));
            }
        }
        let mut bad = vec![];
        for o in 0..OUTPUTS {
            let is = match self.outs[o].want {
                None => Heard::Silence,
                Some(id) => Heard::Is(id),
            };
            if self.outs[o].now != is {
                bad.push("at rest an output does not play the choice".into());
                let t = format!("  output {o} plays {:?}, not {is:?}", self.outs[o].now);
                self.say(t);
            }
        }
        for n in 0..2 {
            if self.cards[n].sink.feeds() != feeds[n] {
                bad.push("feeds left at rest".into());
                let t = format!(
                    "  card {n}: {} feeds, not {}",
                    self.cards[n].sink.feeds(),
                    feeds[n]
                );
                self.say(t);
            }
        }
        if !self.runner.still_heard(self.now_ns()).is_empty() {
            self.dump();
        }
        if !self.runner.leaving.is_empty() {
            bad.push("a left stream is kept at rest".into());
        }
        if !self.runner.still_heard(self.now_ns()).is_empty() {
            bad.push("still heard is said at rest".into());
        }
        for h in self.runner.held.values() {
            if !h.replaced.is_empty() {
                bad.push("sessions left at rest".into());
            }
            if h.plays.values().any(|p| !p.earlier.is_empty() || p.pending) {
                bad.push("feeds in a play left at rest".into());
            }
            let used = used_channels(&h.want, ChannelSet::NONE);
            if let Some(u) = h
                .session
                .as_ref()
                .map(|s| s.used_channels())
                .filter(|u| *u != used && !h.idle)
            {
                eprintln!("memory: {} has {u:?} wants {used:?} map {:?} idle {} waits {} number {} fading {:?}", h.stream.name, h.want.iter().flatten().collect::<Vec<_>>(), h.idle, h.waits.is_some(), h.session_number, h.plays.values().map(|p| p.channels_of(h.session_number).collect::<Vec<_>>()).collect::<Vec<_>>());
                bad.push("memory left at rest".into());
            }
        }
        for b in bad {
            self.find(b, 0.0);
        }
    }
}
type Subs = Vec<Option<(usize, [Option<u16>; OUTPUTS])>>;

fn random(seed: u64, steps: usize, kinds: u64) -> Judge {
    let blocks = [64u64, 128, 480, 1024, 256];
    let mut j = Judge::new(
        seed.is_multiple_of(2),
        [blocks[seed as usize % 5], blocks[(seed / 5) as usize % 5]],
        seed + 1,
    );
    j.every = [480, 960, 2400, 144][seed as usize / 2 % 4];
    let mut lost: Option<usize> = None;
    for step in 0..steps {
        let mut new: Subs = j.subs.clone();
        let kind = j.rand(100);
        let free: Vec<usize> = (0..STREAMS)
            .filter(|n| !new.iter().flatten().any(|s| s.0 == *n))
            .collect();
        match kind {
            0..=49 => {
                for _ in 0..1 + j.rand(3) {
                    let o = j.rand(OUTPUTS as u64) as usize;
                    new.iter_mut().flatten().for_each(|s| s.1[o] = None);
                    if j.rand(4) > 0 {
                        let id = j.rand(4) as usize;
                        let c = j.rand(2) as u16;
                        if new[id].is_none() {
                            let f: Vec<_> = free
                                .iter()
                                .copied()
                                .filter(|n| !new.iter().flatten().any(|s| s.0 == *n))
                                .collect();
                            new[id] = Some((f[j.rand(f.len() as u64) as usize], [None; OUTPUTS]));
                        }
                        new[id].as_mut().unwrap().1[o] = Some(c);
                    }
                }
                let late = j.rand(5) == 0;
                j.edit(new, late, "route");
            }
            50..=64 => {
                let id = j.rand(4) as usize;
                if let Some(s) = new[id].as_mut() {
                    s.0 = free[j.rand(free.len() as u64) as usize];
                    let late = j.rand(3) == 0;
                    j.edit(new, late, "choose");
                }
            }
            65..=69 => {
                let id = j.rand(4) as usize;
                new[id] = None;
                j.edit(new, false, "remove");
            }
            70..=77 => {
                let id = j.rand(4) as usize;
                let over = j.rand(4) > 0;
                if kinds & 1 > 0 || over {
                    j.anew(id, over);
                }
            }
            78..=83 if kinds & 2 > 0 => match lost.take() {
                Some(n) => j.back(n),
                None => {
                    let n = j.rand(2) as usize;
                    if j.cards[n].there {
                        lost = Some(n);
                        j.lose(n);
                    }
                }
            },
            84..=88 if kinds & 2 > 0 => {
                let n = j.rand(2) as usize;
                if j.cards[n].there {
                    let s = !j.cards[n].stands;
                    j.stand(n, s);
                }
            }
            _ => {
                let n = j.rand(STREAMS as u64) as usize;
                let on = j.rand(5) > 1;
                j.with(n, |s| s.sends = on);
                if kinds & 4 > 0 {
                    let l = [0, 0, 3, 15][j.rand(4) as usize];
                    j.with(n, |s| s.loses = l);
                    if l > 0 {
                        j.clean = false;
                    }
                }
                j.say(format!("stream {n} sends: {on}"));
            }
        }
        if kinds & 8 > 0 && j.rand(3) == 0 {
            let id = j.rand(4) as u32;
            let us = [None, Some(30_000), Some(45_500), Some(80_000)][j.rand(4) as usize];
            let mut delays = j.runner.delays.clone();
            delays.remove(&id);
            delays.extend(us.map(|us| (id, us)));
            j.say(format!("delays: {delays:?}"));
            j.runner.set_delays(delays);
        }
        let wait = [0, 1, 5, 12, 40, 150, 400, 2500][j.rand(8) as usize];
        j.run(wait);
        if j.rand(3) == 0 {
            j.join_rest();
        }
        if step % 12 == 11 {
            for n in 0..STREAMS {
                j.with(n, |s| {
                    s.sends = true;
                    s.loses = 0;
                });
            }
            if let Some(n) = lost.take() {
                j.back(n);
            }
            j.cards.iter_mut().for_each(|c| c.stands = false);
            j.changed = j.frame;
            j.say("rest".into());
            j.join_rest();
            j.run(2_800);
            j.settled();
            j.clean = true;
        }
    }
    j
}

fn env(name: &str, or: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(or)
}

#[test]
fn judge_random() {
    let (from, n, steps) = (env("J_FROM", 0), env("J_N", 24), env("J_STEPS", 36));
    let mut all: BTreeMap<String, (u64, f64, u64)> = BTreeMap::new();
    for seed in from..from + n {
        let kinds = env("J_KINDS", [0, 1, 3, 7, 8, 9, 11, 15][seed as usize % 8]);
        let j = random(seed, steps as usize, kinds);
        for (k, (_, ms)) in &j.found {
            let e = all.entry(k.clone()).or_insert((0, 0.0, seed));
            e.0 += 1;
            if *ms > e.1 {
                *e = (e.0, *ms, seed);
            }
        }
        if n == 1 {
            j.log.iter().for_each(|l| println!("{l}"));
        }
    }
    println!("judged {n} runs from seed {from}");
    for (k, (runs, ms, seed)) in &all {
        println!("  {runs:5} runs, {ms:8.1} ms at most (seed {seed}): {k}");
    }
    assert!(all.is_empty(), "{all:?}");
}

/// Which outputs of the card (0 to 3) play what of a stream.
fn m(on: &[(usize, u16)]) -> [Option<u16>; OUTPUTS] {
    let mut m = [None; OUTPUTS];
    on.iter().for_each(|(o, c)| m[*o] = Some(*c));
    m
}

/// Stream 0 plays its channel 0 on these outputs, by subscription 0, with stream 1 there or not.
fn playing(guarded: bool, block: u64, on: &[(usize, u16)], other: bool) -> Judge {
    let mut j = Judge::new(guarded, [block, 480], 7);
    j.every = 2_400;
    j.with(1, |s| s.sends = other);
    j.edit(vec![Some((0, m(on))), None, None, None], false, "A");
    j.run(1_000);
    j
}

/// What output `o` plays while `ms` go by, each for how long.
fn heard_at(j: &mut Judge, o: usize, ms: u64) -> Vec<(Heard, u64)> {
    let mut runs: Vec<(Heard, u64)> = vec![];
    for _ in 0..ms {
        j.run(1);
        let h = j.outs[o].now;
        match runs.last_mut() {
            Some((l, n)) if *l == h => *n += 1,
            _ => runs.push((h, 1)),
        }
    }
    runs
}

fn told(j: &Judge) -> Vec<StillHeard> {
    let mut told = j.runner.still_heard(j.now_ns());
    told.retain(|t| !t.own);
    told
}

const A: Heard = Heard::Is((0, 0));
const B: Heard = Heard::Is((1, 0));

/// A plays on three outputs and stops, and one is given to B. Then another of A is switched off, or A is
/// removed. Much later A is back: it is not heard where B plays, nor was it ever said to be.
#[test]
fn a_dead_stream_never_takes_an_output_back() {
    for guarded in [false, true] {
        for (loses, removed) in [(0, false), (15, false), (0, true)] {
            let mut j = playing(guarded, 480, &[(0, 0), (1, 0), (2, 0)], true);
            j.with(0, |s| s.sends = false);
            j.run(500);
            let b = Some((1, m(&[(1, 0)])));
            let a = Some((0, m(&[(0, 0), (2, 0)])));
            j.edit(vec![a, b, None, None], false, "1 to B");
            j.run(500);
            assert_eq!(heard_at(&mut j, 1, 100), [(B, 100)]);
            assert_eq!(told(&j), []);
            let a = (!removed).then(|| (0, m(&[(0, 0)])));
            j.edit(vec![a, b, None, None], false, "2 off");
            assert_eq!(heard_at(&mut j, 1, 1_000), [(B, 1_000)]);
            j.run(if removed { 600_000 } else { 100 });
            assert_eq!(told(&j), []);
            assert!(j.runner.leaving.is_empty());
            if removed {
                assert_eq!(j.cards[0].sink.feeds(), 1);
            }
            j.with(0, |s| (s.sends, s.loses) = (true, loses));
            assert_eq!(heard_at(&mut j, 1, 3_000), [(B, 3_000)]);
            assert_eq!(told(&j), []);
        }
    }
}

/// A is joined anew over what plays, and that session brings nothing. One output goes to B, and another of
/// A is switched off: what is left of A's first session is not heard on B's.
#[test]
fn what_a_session_plays_on_is_not_what_it_has_lost() {
    for guarded in [false, true] {
        let mut j = playing(guarded, 480, &[(0, 0), (1, 0), (2, 0)], true);
        let hold = |j: &Judge| {
            let n = j.runner.held[&0].session_number;
            j.with(0, |s| s.rings.get_mut(&n).unwrap().from = i64::MAX);
        };
        j.anew(0, true);
        hold(&j);
        assert_eq!(heard_at(&mut j, 0, 3_000), [(A, 3_000)]);
        let b = Some((1, m(&[(1, 0)])));
        let a = Some((0, m(&[(0, 0), (2, 0)])));
        j.edit(vec![a, b, None, None], false, "1 to B");
        j.run(500);
        assert_eq!(heard_at(&mut j, 1, 4_500), [(B, 4_500)]);
        j.edit(vec![Some((0, m(&[(0, 0)]))), b, None, None], false, "2 off");
        assert_eq!(heard_at(&mut j, 1, 3_000), [(B, 3_000)]);
        assert_eq!([j.outs[0].now, j.outs[2].now], [A, Heard::Silence]);
    }
}

/// A's channel 0 is on outputs 0, 2 and 3; 0 and 3 are given to B, which is not there. Then, as one edit,
/// 0 goes back to A, now with channel 1, and 3 is switched off.
#[test]
fn an_output_given_back_plays_the_channel_chosen() {
    for guarded in [false, true] {
        for block in [64, 480, 1_024] {
            let mut j = playing(guarded, block, &[(0, 0), (2, 0), (3, 0)], false);
            let b = Some((1, m(&[(0, 0), (3, 0)])));
            let a = Some((0, m(&[(2, 0)])));
            j.edit(vec![a, b, None, None], false, "0 and 3 to B");
            j.run(3_000);
            assert_eq!([j.outs[0].now, j.outs[3].now], [A, A]);
            assert_eq!(told(&j)[0].outputs, [0, 3]);
            let a = Some((0, m(&[(0, 1), (2, 0)])));
            j.edit(vec![a, None, None, None], false, "0 back, 3 off");
            j.run(60);
            let next = Heard::Is((0, 1));
            assert_eq!(heard_at(&mut j, 0, 10_000), [(next, 10_000)]);
            j.settled();
            assert!(j.found.is_empty(), "{:?}", j.found);
        }
    }
}

/// B is chosen in A's place and is not there. The device stands still and goes on: A is heard until then, and
/// again after it.
#[test]
fn what_goes_on_goes_on_after_a_stand() {
    for guarded in [false, true] {
        for block in [64, 480, 1_024] {
            let mut j = playing(guarded, block, &[(0, 0), (1, 0)], false);
            let b = Some((1, m(&[(0, 0)])));
            let a = Some((0, m(&[(1, 0)])));
            j.edit(vec![a, b, None, None], false, "0 to B");
            j.run(500);
            j.stand(0, true);
            j.run(1_000);
            j.stand(0, false);
            j.run(3_000);
            assert!(j.found.is_empty(), "{:?}", j.found);
            assert_eq!([j.outs[0].now, j.outs[1].now], [A, A]);
        }
    }
}
