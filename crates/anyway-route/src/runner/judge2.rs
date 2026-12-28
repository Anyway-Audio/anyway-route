// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A second judge, written by another hand and without a look at the first ([`super::judge`]): it holds the
//! runner's table of outputs (who is to play each, what is heard there, which finds no room) against the
//! samples, on more outputs and streams, with a mixer that is full and several changes within a few ms.
//!
//! By hand, for long: `J2_N=1000 cargo test --release -p anyway-route --lib judge2_random -- --nocapture`.
//! `J2_FROM` is the first seed, `J2_STEPS` how many changes each run has, `J2_KIND` what it is about
//! (0 small, 1 devices lost and standing still, 2 a full mixer, 3 two controllers, 4 all of it; without it each
//! in turn). One run alone (`J2_N=1`) tells all it did.

use std::cell::RefCell;

use anyway_stream::clock::ClockModel;
use anyway_stream::ring::{ring, RingWriter};

use super::*;
use crate::sink::TestSink;

const RATE: u32 = 48_000;
const PTP: i64 = 1_797_000_000_000_000_000;
const MEDIA: MediaClock = MediaClock {
    sample_rate: RATE,
    offset: 0,
};
const MS: u64 = 48;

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
    w: RingWriter,
    r: RingReader,
    from: i64,
    last: Option<i64>,
}
struct Strm {
    sends: bool,
    loses: u64,
    whole: i64,
    any: i64,
    next: i64,
    rings: BTreeMap<u64, Ring>,
}
struct World {
    began: i64,
    clock: Arc<Fixed>,
    frame: i64,
    s: Vec<Strm>,
    rnd: u64,
}
thread_local!(static W: RefCell<Option<World>> = const { RefCell::new(None) });
fn w<T>(f: impl FnOnce(&mut World) -> T) -> T {
    W.with_borrow_mut(|x| f(x.as_mut().unwrap()))
}
/// The time in the world of this thread, if it has one: what the runner reads its clock by.
pub(super) fn now_ns() -> Option<i64> {
    let ns = |frame| (frame - MEDIA.frame(PTP)) * 1_000_000_000 / i64::from(RATE);
    W.with_borrow(|w| w.as_ref().map(|w| w.began + ns(w.frame)))
}
fn rnd(n: u64) -> u64 {
    w(|w| {
        w.rnd ^= w.rnd << 13;
        w.rnd ^= w.rnd >> 7;
        w.rnd ^= w.rnd << 17;
        (w.rnd >> 11) % n
    })
}
pub(super) fn number(name: &str) -> Option<usize> {
    name.strip_prefix("second judge ")?.parse().ok()
}
fn num(name: &str) -> usize {
    number(name).unwrap()
}
pub(super) fn source(name: &str, s: play::Source) -> play::Source {
    let wait = 48 * rnd(40) as i64;
    w(|w| {
        let from = w.frame + wait;
        let r = w.s[num(name)].rings.entry(s.session).or_insert_with(|| {
            let (w, r) = ring(2, RATE as usize * 2);
            Ring {
                w,
                r,
                from,
                last: None,
            }
        });
        play::Source {
            reader: r.r.clone(),
            clock: w.clock.clone(),
            media: MEDIA,
            running_late: Arc::default(),
            ..s
        }
    })
}
pub(super) fn last(name: &str, session: u64) -> Option<Option<i64>> {
    w(|w| {
        let r = w.s[num(name)].rings.get(&session);
        let ns = |f: i64| w.began + (f - MEDIA.frame(PTP)) * 1_000_000_000 / i64::from(RATE);
        Some(r.and_then(|r| r.last).map(ns))
    })
}
type Id = (usize, u16);
const FALL: f32 = 0.965;
fn level(i: Id) -> f32 {
    0.9 * FALL.powi((i.0 * 2 + usize::from(i.1)) as i32)
}
/// None: none of the levels.
fn what(s: f32) -> Option<Option<Id>> {
    if s.abs() < 1e-5 {
        return Some(None);
    }
    let n = ((s / 0.9).ln() / FALL.ln()).round();
    if !(0.0..400.0).contains(&n) {
        return None;
    }
    let id = (n as usize / 2, (n as usize % 2) as u16);
    ((s - level(id)).abs() < level(id) * 2e-3).then_some(Some(id))
}

#[derive(Clone)]
struct Out {
    want: Option<Id>,
    since: u64,
    /// What may be heard until `want` is.
    prior: BTreeSet<Id>,
    came: bool,
    now: Option<Option<Id>>,
    raw: f32,
    run: u64,
    /// Heard, by its stream sending whole: may not fall silent before the choice. While the device starts or
    /// goes on after a stand it may, and then it is asked for again.
    hold: Option<usize>,
    /// Switched off, and what is heard may go on until then, as other outputs that its feed is heard on are
    /// to be played: silence takes a place more in the mixer.
    shares: u64,
    /// As it was switched off a feed waited in vain, and nothing had come before that may take its place.
    in_vain: bool,
    quiet_from: Option<u64>,
    bad: Option<(&'static str, u64, String)>,
    told_bad: Option<u64>,
}
struct Card {
    sink: TestSink,
    n: usize,
    block: u64,
    next: u64,
    there: bool,
    stands: bool,
    missed: usize,
    up: u64,
}
struct Sub {
    stream: usize,
    joined: bool,
    since: u64,
}
struct J {
    r: Runner,
    cards: Vec<Card>,
    opened: Arc<std::sync::Mutex<TestSink>>,
    f: u64,
    began: i64,
    every: u64,
    last: u64,
    subs: BTreeMap<u32, Sub>,
    outs: Vec<Out>,
    log: Vec<String>,
    found: BTreeMap<String, (u64, String)>,
    guarded: bool,
    /// By device: its mixer is full, or was a moment ago.
    full: [bool; 2],
    /// An output of which every change is told (`J2_WATCH`).
    watch: Option<usize>,
    edited: u64,
    streams: usize,
    lossy: u64,
    lasting: BTreeMap<(&'static str, usize), (u64, u64)>,
    full_at: [u64; 2],
    /// By device: when every place in its mixer was that of a feed that is heard, the last time.
    heard_at: [u64; 2],
    /// By device: when something came that may need a place in a full mixer, each for one.
    needs: [Vec<u64>; 2],
    /// By device: the last of them.
    needed_at: [Option<u64>; 2],
    /// By device: streams that were chosen back a moment ago, and fell silent as they came anew in a full mixer,
    /// and an output of each.
    fell: [BTreeMap<usize, usize>; 2],
}
/// An output that is switched off where what is heard is on others too may take a place more in a full mixer. The
/// place of a feed that waits in vain is there at once: three passes of 50 ms, for the place to come back, for the
/// silence to be added and for a change just before.
const OFF_IN_FULL: u64 = 160 * MS;
/// With all places those of feeds that are heard, one of them gives way after 250 ms; two passes of 50 ms and two
/// blocks more, the fade and the guard.
const OFF_ALL_HEARD: u64 = 400 * MS;
/// For so long what came may still take the place of what is heard.
const NEEDS: u64 = 3_000 * MS;
const FELL: &str = "the choice played, and fell silent";
/// A pass at most 50 ms, a block at most 21 ms on both sides, the fade and the guard.
const SOON: u64 = 110 * MS;
/// A device that starts, or goes on after it stood still: a new feed listens to it for 200 ms before it
/// begins (Anyway Stream's), also one that goes on in the place of another.
const LISTENS: u64 = 200 * MS + SOON;

impl J {
    fn new(
        outs: [usize; 2],
        streams: usize,
        blocks: [u64; 2],
        guarded: bool,
        every: u64,
        seed: u64,
    ) -> J {
        let began = net::local_now_ns();
        let make = |n| {
            if guarded {
                TestSink::guarded(n, RATE)
            } else {
                TestSink::new(n, RATE)
            }
        };
        let sinks = [make(outs[0]), make(outs[1])];
        sinks.iter().for_each(|s| s.start_clock_at(began));
        let opened = Arc::new(std::sync::Mutex::new(sinks[0].clone()));
        let of = opened.clone();
        let mut r = Runner::new(
            Ipv4Addr::LOCALHOST,
            Box::new(move || {
                let s = of.lock().unwrap().clone();
                match s.failed() {
                    Some(e) => Err(e),
                    None => Ok(Box::new(s) as Box<dyn Sink>),
                }
            }),
        );
        r.open_if_missing();
        r.set_card(1, Some(Box::new(sinks[1].clone())));
        let frame = MEDIA.frame(PTP);
        let s = (0..streams)
            .map(|_| Strm {
                sends: true,
                loses: 0,
                whole: frame,
                any: frame,
                next: frame,
                rings: BTreeMap::new(),
            })
            .collect();
        W.set(Some(World {
            began,
            clock: Arc::new(Fixed(ClockModel::fixed(began, PTP))),
            frame,
            s,
            rnd: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1,
        }));
        let [a, b] = sinks;
        let card = |sink, n, block| Card {
            sink,
            n,
            block,
            next: 0,
            there: true,
            stands: false,
            missed: 0,
            up: 0,
        };
        let out = Out {
            want: None,
            since: 0,
            prior: BTreeSet::new(),
            came: false,
            now: Some(None),
            raw: 0.0,
            run: 0,
            hold: None,
            shares: 0,
            in_vain: false,
            quiet_from: None,
            bad: None,
            told_bad: None,
        };
        J {
            r,
            cards: vec![card(a, outs[0], blocks[0]), card(b, outs[1], blocks[1])],
            opened,
            f: 0,
            began,
            every,
            last: 0,
            subs: BTreeMap::new(),
            outs: vec![out; outs[0] + outs[1]],
            log: vec![],
            found: BTreeMap::new(),
            guarded,
            full: [false; 2],
            watch: std::env::var("J2_WATCH").ok().and_then(|o| o.parse().ok()),
            edited: 0,
            streams,
            lossy: 0,
            lasting: BTreeMap::new(),
            full_at: [0; 2],
            heard_at: [0; 2],
            needs: [vec![], vec![]],
            needed_at: [None; 2],
            fell: Default::default(),
        }
    }
    fn now(&self) -> i64 {
        self.began + (self.f * 1_000_000_000 / u64::from(RATE)) as i64
    }
    fn say(&mut self, s: String) {
        let t = self.f as f64 / 48.0;
        self.log.push(format!("{t:9.1} {s}"));
    }
    /// Said only if it was so in every look for longer than a pass, a block and a fade.
    fn lasts(&mut self, k: &'static str, o: usize, d: String) {
        let now = self.f;
        let e = self.lasting.entry((k, o)).or_insert((now, now));
        if now > e.1 + self.every + 480 {
            *e = (now, now);
        }
        e.1 = now;
        let ms = now - e.0;
        if ms > SOON {
            self.find(k, ms, d);
        }
    }
    fn find(&mut self, k: &str, n: u64, d: String) {
        let e = self.found.entry(k.into()).or_insert((0, d.clone()));
        if n > e.0 {
            *e = (n, d.clone());
        }
        if n > SOON || n == 0 {
            self.say(format!("BAD {k} {} ms: {d}", n / MS));
            if let Some(o) = d
                .strip_prefix("output ")
                .and_then(|d| d.split([':', ' ']).next()?.parse().ok())
            {
                self.dump(o);
            }
        }
    }
    fn dump(&mut self, o: usize) {
        if self.log.len() > 60_000 {
            return;
        }
        let (c, at) = self.at(o);
        let t = self.r.cards.3.get(self.slot(o)).copied();
        let mut all = vec![format!(
            "   card {c}: {} feeds; output {o} {t:?}",
            self.cards[c].sink.feeds()
        )];
        let left = self.r.leaving.iter().map(|(i, h)| ("left", i, h));
        for (k, id, h) in self.r.held.iter().map(|(i, h)| ("held", i, h)).chain(left) {
            for (b, p) in h.plays.iter().filter(|p| *p.0 == c) {
                if !p
                    .feeds()
                    .any(|f| f.map.get(at).copied().flatten().is_some())
                    && h.want
                        .get(b * BLOCK_OUTPUTS + at)
                        .copied()
                        .flatten()
                        .is_none()
                {
                    continue;
                }
                let f = |f: &play::Feed| {
                    format!(
                        "#{} {:?} outs {:?} heard {} {:?} s{}",
                        f.number,
                        f.id,
                        f.map
                            .iter()
                            .enumerate()
                            .filter_map(|(o, c)| Some((o, (*c)?)))
                            .collect::<Vec<_>>(),
                        f.heard,
                        f.stats.start(),
                        f.source.session
                    )
                };
                all.push(format!("   {k} {id} {} s{} idle {} waits {} no_room {} pending {} full {}: newest {:?}; earlier {:?}", h.stream.name, h.session_number, h.idle, h.waits.is_some(), h.no_room.is_some(), p.pending, p.waits_for_room(self.now()), p.feed.as_ref().map(f), p.earlier.iter().map(|e| (f(&e.feed), e.asked)).collect::<Vec<_>>()));
            }
        }
        all.into_iter().for_each(|l| self.say(l));
    }
    fn at(&self, o: usize) -> (usize, usize) {
        let n = self.cards[0].n;
        if o < n {
            (0, o)
        } else {
            (1, o - n)
        }
    }
    fn slot(&self, o: usize) -> usize {
        let (c, o) = self.at(o);
        c * BLOCK_OUTPUTS + o
    }
    fn run(&mut self, ms: u64) {
        let to = self.f + ms * MS;
        while self.f < to {
            self.f += 16;
            w(|w| {
                w.frame += 16;
            });
            for n in 0..self.streams {
                loop {
                    let (due, loses) = w(|w| (w.s[n].next + 48 <= w.frame, w.s[n].loses));
                    if !due {
                        break;
                    }
                    let lost = loses > 0 && rnd(100) < loses;
                    w(|w| {
                        let s = &mut w.s[n];
                        if s.sends && !lost {
                            let l = [level((n, 0)), level((n, 1))];
                            let all: Vec<f32> = l.iter().copied().cycle().take(96).collect();
                            for r in s.rings.values_mut().filter(|r| r.from <= s.next) {
                                r.w.put(MEDIA.timestamp(s.next), &all);
                                r.last = Some(s.next + 48);
                            }
                            s.any = s.next + 48;
                        } else {
                            s.whole = s.next + 48;
                        }
                        s.next += 48;
                    });
                }
            }
            let mut from = 0;
            for c in 0..2 {
                let n = self.cards[c].n;
                if self.f >= self.cards[c].next + self.cards[c].block {
                    let k = &mut self.cards[c];
                    k.next += k.block;
                    if k.stands || !k.there {
                        k.missed += k.block as usize;
                    } else {
                        if k.missed > 0 {
                            k.sink.skip(std::mem::take(&mut k.missed));
                        }
                        let b = k.block as usize;
                        let data = k.sink.render(b);
                        for o in 0..n {
                            for x in 0..b {
                                self.sample(from + o, data[x * n + o], b);
                            }
                        }
                    }
                }
                from += n;
            }
            if self.f >= self.last + self.every {
                self.report();
            }
        }
    }
    fn sample(&mut self, o: usize, s: f32, _b: usize) {
        let f = self.f;
        let c = self.at(o).0;
        let up = self.cards[c].up;
        let out = &mut self.outs[o];
        if (s - out.raw).abs() <= out.raw.abs() * 1e-4 {
            out.run += 1;
        } else {
            out.raw = s;
            out.run = 1;
            out.now = what(s).filter(|i| i.is_none_or(|i| i.0 < self.streams));
        }
        if out.run < 48 {
            return;
        }
        if out.run == 48 && self.watch == Some(o) {
            let now = out.now;
            self.say(format!("output {o} plays {now:?}"));
            self.dump(o);
            return;
        }
        let soon = f < out.since.max(up) + SOON;
        let kind = match out.now {
            None => (f > self.lossy + 200 * MS).then_some("no single stream's level"),
            Some(None) => {
                if out.quiet_from.is_none() {
                    out.quiet_from = Some(f);
                }
                // Whatever was changed elsewhere, and however full the mixer is. (Its stream sends whole.)
                let whole = |id: Id| w(|w| w.s[id.0].whole + 24_000 < w.s[id.0].next);
                let fell = out.came && f > up + LISTENS && out.want.is_some_and(whole);
                if fell {
                    out.came = false;
                }
                // One that had left entirely comes as another feed: the old one may make room for it.
                let anew = self.full[c] && f < out.since + 1_000 * MS;
                if let (true, true, Some(id)) = (fell, anew, out.want) {
                    self.fell[c].insert(id.0, o);
                }
                (fell && !anew).then_some(FELL)
            }
            Some(Some(id)) => {
                let quiet = out.quiet_from.take().map_or(0, |q| f - q);
                if out.want == Some(id) {
                    // What was heard before may be the same, and go yet.
                    if !soon || !out.prior.contains(&id) {
                        out.came = true;
                        out.hold = None;
                    }
                    None
                } else if soon {
                    out.prior.insert(id);
                    None
                } else if out.want.is_none() {
                    // Also where all came to be heard only because the place was given to one of the others.
                    let in_vain = out.in_vain && self.needed_at[c].is_none_or(|at| at < out.since);
                    let heard = !in_vain && self.heard_at[c] > 0 && f < self.heard_at[c] + 300 * MS;
                    let room = if heard { OFF_ALL_HEARD } else { OFF_IN_FULL };
                    // Silence too listens to a device that goes on before it begins.
                    let until = (out.since.max(up) + room).max(up + LISTENS);
                    let takes_room = self.full[c] && f < out.shares && f < until;
                    (!takes_room).then_some("heard though off")
                } else if out.came {
                    Some("another after the choice came")
                } else if !out.prior.contains(&id) {
                    Some("a stream nobody chose")
                } else if quiet > 2_300 * MS {
                    Some("a dead one came back")
                } else {
                    None
                }
            }
        };
        match (&mut out.bad, kind) {
            (Some((k, n, _)), Some(b)) if *k == b => *n += 1,
            (bad, kind) => {
                let was = bad.take();
                if kind == Some(FELL) {
                    let d = format!("output {o} wants {:?}", out.want);
                    self.find(FELL, 0, d);
                    return;
                }
                *bad = kind.map(|k| {
                    (
                        k,
                        1,
                        format!(
                            "output {o} plays {:?} want {:?} prior {:?}, {} ms after the edit",
                            out.now,
                            out.want,
                            out.prior,
                            (f - out.since) / MS
                        ),
                    )
                });
                let began = bad.as_ref().map(|b| b.2.clone());
                if let Some((k, n, d)) = was.filter(|w| w.1 >= 48) {
                    self.find(k, n.max(1), d);
                }
                if let Some(b) = began {
                    self.say(format!("begins: {b}"));
                    self.dump(o);
                }
            }
        }
    }
    /// The feed whose number stands in the table at `o`: what it says is heard.
    fn table(&self, o: usize) -> (Output, Option<(Id, bool)>) {
        let (c, at) = self.at(o);
        let t = self
            .r
            .cards
            .3
            .get(self.slot(o))
            .copied()
            .unwrap_or_default();
        let left = self.r.leaving.iter().map(|(_, h)| h);
        let feed = self
            .r
            .held
            .values()
            .chain(left)
            .flat_map(|h| {
                h.plays
                    .get(&c)
                    .into_iter()
                    .flat_map(play::Play::feeds)
                    .map(move |f| (h, f))
            })
            .find(|(_, f)| t.heard() != 0 && f.number == t.heard() && f.heard);
        (
            t,
            feed.and_then(|(h, f)| {
                Some((
                    (num(&h.stream.name), (*f.map.get(at)?)?),
                    h.quiet(self.now()).contains(&f.source.session),
                ))
            }),
        )
    }
    /// Whether the feed that is heard on `o` is heard on another output of the device that anybody is to play.
    fn is_shared(&self, o: usize) -> bool {
        let (c, at) = self.at(o);
        let Some(table) = self.r.cards.3.get(c * BLOCK_OUTPUTS..) else {
            return false;
        };
        let heard = table.get(at).map_or(0, Output::heard);
        let left = self.r.leaving.iter().map(|(_, h)| h);
        let plays = self
            .r
            .held
            .values()
            .chain(left)
            .filter_map(|h| h.plays.get(&c));
        let mut feeds = plays.flat_map(play::Play::feeds);
        let feed = feeds.find(|f| f.number == heard);
        feed.is_some_and(|f| f.heard_on(table).any(|o| table[o].wanted.is_some()))
    }
    /// A mixer that holds as many feeds as it can takes no other: what is heard gives way for want of room.
    fn mind_full(&mut self) {
        for c in 0..2 {
            if self.cards[c].sink.feeds() < MAX_FEEDS {
                continue;
            }
            self.full_at[c] = self.f;
            let left = self.r.leaving.iter().map(|(_, h)| h);
            let held = self.r.held.values().chain(left);
            let mut feeds = held.filter_map(|h| h.plays.get(&c)).flat_map(Play::feeds);
            if feeds.all(|f| f.heard) {
                self.heard_at[c] = self.f;
            }
        }
    }
    /// Whether a feed holds a place in the mixer of device `c` for a stream that has sent nothing for as long as the
    /// engine takes to call it quiet.
    fn waits_in_vain(&self, c: usize) -> bool {
        let absent = |h: &&Held| {
            let quiet = GIVEN_QUIET_NS / 1_000_000 * MS as i64;
            w(|w| {
                let s = &w.s[num(&h.stream.name)];
                !s.sends && s.next >= s.any + quiet
            })
        };
        let waits = |h: &Held| {
            h.plays
                .get(&c)
                .is_some_and(|p| p.waits_for(h.session_number))
        };
        self.r.held.values().filter(absent).any(waits)
    }
    /// Something came to device `c` that may need a place.
    fn needs(&mut self, c: usize) {
        self.needs[c].push(self.f);
        self.needed_at[c] = Some(self.f);
    }
    /// What was heard on these outputs of device `c`, by its streams, fell silent for want of room: each has to
    /// have made it for something that came.
    fn gave_way(&mut self, c: usize, fell: BTreeMap<usize, usize>) {
        let from = self.f.saturating_sub(NEEDS);
        self.needs[c].retain(|at| *at >= from);
        for (stream, o) in fell {
            if self.needs[c].pop().is_none() {
                let d = format!("output {o} played {stream}");
                self.find("silent in a full mixer, for nothing", 0, d);
            }
        }
    }
    fn report(&mut self) {
        self.last = self.f;
        let now = self.now();
        self.r.drop_failed();
        self.mind_full();
        self.r.reports(now);
        // Before those that were removed are let go of: they took room in this pass.
        self.mind_full();
        self.r.collect();
        self.mind_full();
        self.full = self.full_at.map(|at| self.f < at + 300 * MS && at > 0);
        for o in 0..self.outs.len() {
            if self.outs[o].want.is_none() && self.is_shared(o) {
                self.outs[o].shares = self.f + SOON;
            }
        }
        let still = self.r.still_heard(now);
        let first = self.cards[0].n;
        let mut fell = std::mem::take(&mut self.fell);
        let calm = [0, 1].map(|c: usize| {
            let card = &self.cards[c];
            card.there && !card.stands && self.f >= card.up + LISTENS + self.every
        });
        for (o, out) in self.outs.iter_mut().enumerate() {
            let full = self.full[usize::from(o >= first)];
            // It rests on the stream that is heard, or was last: for as long as that one sends whole.
            if let (Some(_), Some(Some(id))) = (out.hold, out.now) {
                out.hold = Some(id.0);
            }
            out.hold = out
                .hold
                .filter(|n| w(|w| w.s[*n].whole + 9_600 <= w.s[*n].next));
            // What fell silent while the mixer was full gave way for want of room.
            if full && out.now == Some(None) {
                let c = usize::from(o >= first);
                if let Some(stream) = out.hold.take().filter(|_| calm[c]) {
                    fell[c].insert(stream, o);
                }
            }
        }
        for (c, fell) in fell.into_iter().enumerate() {
            self.gave_way(c, fell);
        }
        for o in 0..self.outs.len() {
            let (c, _) = self.at(o);
            let (there, stands, up) = (self.cards[c].there, self.cards[c].stands, self.cards[c].up);
            if !there || stands || self.f < up + SOON {
                continue;
            }
            let out = self.outs[o].clone();
            let (t, says) = self.table(o);
            // Wanted: whose it is by the table.
            let of = t.wanted.and_then(|id| self.subs.get(&id)).map(|s| s.stream);
            if of != out.want.map(|w| w.0) {
                self.find(
                    "TABLE wanted",
                    0,
                    format!("output {o}: {of:?} not {:?}", out.want),
                );
            }
            if t.no_room {
                self.lasts("TABLE no room without need", o, format!("output {o}"));
            }
            // Judged only in peace.
            if out.run < 80 * MS || self.f < out.since + SOON + self.every {
                continue;
            }
            let told: BTreeSet<usize> = still
                .iter()
                .filter(|s| !s.own && s.outputs.contains(&self.slot(o)))
                .map(|s| num(&s.name))
                .collect();
            match out.now {
                Some(Some(id)) => {
                    if says.map(|s| s.0) != Some(id) {
                        self.lasts(
                            "TABLE heard",
                            o,
                            format!("output {o}: plays {id:?}, table {says:?}"),
                        );
                    }
                    let found = |n: usize| self.subs.values().any(|s| s.stream == n && s.joined);
                    let want: BTreeSet<usize> = out
                        .want
                        .filter(|w| w.0 != id.0 || !found(w.0) && told.contains(&w.0))
                        .map(|_| id.0)
                        .into_iter()
                        .collect();
                    let differs = told != want;
                    if !differs {
                        self.outs[o].told_bad = None;
                    }
                    let now = self.f;
                    let from = if differs {
                        *self.outs[o].told_bad.get_or_insert(now)
                    } else {
                        now
                    };
                    if differs && self.f > from + 1_900 * MS {
                        self.find(
                            "TOLD",
                            0,
                            format!(
                                "output {o}: plays {id:?}, wants {:?}, told {told:?}",
                                out.want
                            ),
                        );
                    }
                }
                Some(None) => {
                    if let Some((id, false)) = says {
                        // It says it is heard, and the stream comes, but nothing is.
                        let whole = w(|w| {
                            w.s[id.0].whole + 48_000 < w.s[id.0].next
                                && w.s[id.0].any + 480 > w.s[id.0].next
                        });
                        if whole {
                            self.lasts("TABLE heard, and silent", o, format!("output {o}: {id:?}"));
                        }
                    }
                    // The stream sends whole, or has sent nothing: for longer than what it was may be told.
                    let long = |n: &usize| {
                        w(|w| {
                            let s = &w.s[*n];
                            s.next > s.whole.min(s.any) + 2_200 * MS as i64
                        })
                    };
                    if told.iter().any(long) && out.run > 2_200 * MS {
                        self.lasts("TOLD and silent", o, format!("output {o} told {told:?}"));
                    }
                }
                None => {}
            }
            if !matches!(out.now, Some(Some(_))) {
                self.outs[o].told_bad = None;
            }
            // Liveness: the choice is there.
            if let Some(id) = out.want {
                let sub = self.subs.values().find(|s| s.stream == id.0);
                let ready = sub.is_some_and(|s| s.joined && self.f > s.since + 1_500 * MS);
                let whole = w(|w| w.s[id.0].whole + 72_000 < w.s[id.0].next);
                let calm =
                    self.f > out.since.max(up) + 1_500 * MS && self.f > self.edited + 1_500 * MS;
                // In a full mixer an old one gives way before long.
                let first = self.f > out.since.max(up).max(self.edited) + 3_000 * MS;
                if ready && whole && calm && (first || !self.full[c]) && out.now != Some(Some(id)) {
                    self.find(
                        "WAITS though it is there",
                        0,
                        format!(
                            "output {o}: plays {:?}, wants {id:?}, table {t:?} {says:?}",
                            out.now
                        ),
                    );
                }
                let listens = self.f < up + LISTENS + self.every;
                if out.hold.is_some() && !self.full[c] && !listens && out.now == Some(None) {
                    self.find(
                        "fell silent before the choice",
                        0,
                        format!("output {o} wants {id:?}"),
                    );
                    self.outs[o].hold = None;
                }
            }
        }
        let live: BTreeSet<u64> = self
            .r
            .held
            .values()
            .chain(self.r.leaving.iter().map(|(_, h)| h))
            .flat_map(|h| std::iter::once(h.session_number).chain(h.replaced.iter().map(|r| r.0)))
            .collect();
        w(|w| {
            w.s.iter_mut()
                .for_each(|s| s.rings.retain(|n, _| live.contains(n)))
        });
    }
    fn stream(&self, n: usize) -> StreamInfo {
        StreamInfo {
            name: format!("second judge {n}"),
            origin: Ipv4Addr::LOCALHOST,
            session_id: 1 + n as u64,
            session_version: 1,
            destination: Ipv4Addr::new(239, 69, 231, 1 + n as u8),
            port: 5702,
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
    fn map(&self, id: u32) -> Option<Vec<Option<u16>>> {
        let n = self.subs.get(&id)?.stream;
        let mut m = vec![None; BLOCK_OUTPUTS + self.cards[1].n];
        for o in 0..self.outs.len() {
            if let Some(w) = self.outs[o].want.filter(|w| w.0 == n) {
                m[self.slot(o)] = Some(w.1);
            }
        }
        plays(&m).then_some(m)
    }
    fn act(&mut self, id: u32, over: bool) {
        self.sub_needs(id);
        self.join(id, over);
    }
    fn join(&mut self, id: u32, over: bool) {
        let a = Action::Join {
            id,
            stream: self.stream(self.subs[&id].stream),
            second: None,
            wait_for_ptp_ms: 0,
            stream_clock: true,
            listen: false,
            watch: false,
            from: [Some(Ipv4Addr::LOCALHOST), None],
            over_running: over,
        };
        let m = self.map(id);
        if let Err(e) = self.r.apply(&a, m) {
            self.say(format!("said {e}"));
        }
        self.mind_full();
        let f = self.f;
        let s = self.subs.get_mut(&id).unwrap();
        (s.joined, s.since) = (true, f);
    }
    /// A subscription that was there is to play now, or anew.
    fn sub_needs(&mut self, id: u32) {
        let stream = self.subs[&id].stream;
        for c in 0..2 {
            let mut outs = self.outs.iter().enumerate();
            if outs.any(|(o, out)| self.at(o).0 == c && out.want.is_some_and(|w| w.0 == stream)) {
                self.needs(c);
            }
        }
    }
    fn wanted(&mut self, chosen: BTreeSet<u32>) {
        let mut all = vec![None; BLOCK_OUTPUTS + self.cards[1].n];
        for (o, out) in self.outs.iter().enumerate() {
            if let Some(i) = out.want {
                all[self.slot(o)] = self
                    .subs
                    .iter()
                    .find(|(_, s)| s.stream == i.0)
                    .map(|(id, _)| *id);
            }
        }
        self.r.set_wanted(all, chosen);
    }
    /// The new wants as the core makes subscriptions of them: one a stream. `same`: a subscription that loses its
    /// stream and one that is new are one (set_source). `late`: new streams are not found yet.
    fn edit(&mut self, new: &[(usize, Option<Id>)], same: bool, late: bool) {
        let mut after: Vec<Option<Id>> = self.outs.iter().map(|o| o.want).collect();
        new.iter().for_each(|(o, t)| after[*o] = *t);
        if after
            .iter()
            .flatten()
            .map(|i| i.0)
            .collect::<BTreeSet<_>>()
            .len()
            > 32
        {
            return;
        }
        self.say(format!("edit {new:?} same {same} late {late}"));
        self.edited = self.f;
        let before: BTreeMap<u32, Option<Vec<Option<u16>>>> =
            self.subs.keys().map(|id| (*id, self.map(*id))).collect();
        let is_new = |(o, to): &&(usize, Option<Id>)| self.outs[*o].want != *to;
        let changed: Vec<_> = new.iter().filter(is_new).copied().collect();
        for (o, to) in &changed {
            let up = self.cards[self.at(*o).0].stands;
            let (o, f) = (&mut self.outs[*o], self.f);
            let was = o.want;
            let soon = f < o.since + SOON;
            if !soon && !up && o.came {
                o.prior.clear();
            }
            o.prior.extend(was);
            if let Some(Some(id)) = o.now {
                o.prior.insert(id);
            }
            o.hold = match o.now {
                // What was heard as it came to a stand, unless it was switched off since.
                _ if up => o.hold.filter(|_| to.is_some() && was.is_some()),
                Some(Some(id)) if to.is_some() && was.is_some() && o.run > 60 * MS => {
                    (!soon).then_some(id.0)
                }
                // Fallen silent in a stand, or as the device goes on.
                Some(None) if to.is_some() && was.is_some() => o.hold,
                _ => None,
            };
            (o.want, o.since, o.came) = (*to, f, false);
        }
        // Each stream that is to play more takes a place. All that is switched off at once takes one too, but that
        // of a feed that waits in vain, if there is one. What it is told of later for the same change takes no other.
        for c in 0..2 {
            let here = || changed.iter().filter(|(o, _)| self.at(*o).0 == c);
            let more: BTreeSet<usize> = here().filter_map(|(_, to)| Some((*to)?.0)).collect();
            let off: Vec<usize> = here().filter(|t| t.1.is_none()).map(|t| t.0).collect();
            let in_vain = self.waits_in_vain(c);
            let calm = self.needed_at[c].is_none_or(|at| at + 500 * MS < self.f);
            let takes = usize::from(!off.is_empty() && !in_vain);
            off.iter()
                .for_each(|o| self.outs[*o].in_vain = in_vain && calm);
            (0..more.len() + takes).for_each(|_| self.needs(c));
        }
        let used: BTreeSet<usize> = self.outs.iter().filter_map(|o| Some(o.want?.0)).collect();
        let gone: Vec<u32> = self
            .subs
            .iter()
            .filter(|(_, s)| !used.contains(&s.stream))
            .map(|(id, _)| *id)
            .collect();
        let mut fresh: Vec<usize> = used
            .iter()
            .copied()
            .filter(|n| !self.subs.values().any(|s| s.stream == *n))
            .collect();
        let mut acts: Vec<(u64, u8, u32)> = vec![];
        let mut chosen = BTreeSet::new();
        for id in gone {
            if self.subs[&id].joined {
                acts.push((0, 0, id));
            }
            if let Some(n) = if same { fresh.pop() } else { None } {
                chosen.insert(id);
                self.subs.insert(
                    id,
                    Sub {
                        stream: n,
                        joined: false,
                        since: self.f,
                    },
                );
                if !late {
                    acts.push((1, 1, id));
                }
            } else {
                self.subs.remove(&id);
            }
        }
        let first = acts.len();
        for n in fresh {
            let id = (1..)
                .find(|i| !self.subs.contains_key(i) && !acts.iter().any(|a| a.2 == *i))
                .unwrap();
            self.subs.insert(
                id,
                Sub {
                    stream: n,
                    joined: false,
                    since: self.f,
                },
            );
            if !late {
                acts.push((1, 1, id));
            }
        }
        let ids: Vec<u32> = self.subs.keys().copied().collect();
        for id in ids {
            if before.get(&id).is_some_and(|m| *m != self.map(id)) && self.subs[&id].joined {
                acts.push((1, 2, id));
            }
        }
        let _ = first;
        // A subscription's leave comes before its join; else in any order.
        let mut order: Vec<(u64, u8, u32)> = acts.iter().map(|a| (rnd(1_000), a.1, a.2)).collect();
        order.sort();
        for i in 0..order.len() {
            for j in i + 1..order.len() {
                if order[i].2 == order[j].2 && order[i].1 > order[j].1 {
                    order.swap(i, j);
                }
            }
        }
        self.wanted(chosen);
        for (_, what, id) in order {
            match what {
                0 => {
                    let _ = self.r.apply(&Action::Leave { id }, None);
                }
                1 => self.join(id, false),
                _ => {
                    let m = self.map(id);
                    if let Err(e) = self.r.apply(&Action::Refeed { id }, m) {
                        self.say(format!("said {e}"));
                    }
                    self.mind_full();
                }
            }
        }
    }
    fn find_all(&mut self) {
        let ids: Vec<u32> = self
            .subs
            .iter()
            .filter(|(_, s)| !s.joined)
            .map(|(id, _)| *id)
            .collect();
        self.edited = self.f;
        self.wanted(BTreeSet::new());
        ids.into_iter().for_each(|id| self.act(id, false));
    }
    fn card_down(&mut self, c: usize) {
        self.say(format!("card {c} down"));
        if c == 0 {
            self.cards[0].sink.fail("pulled");
        } else {
            self.r.set_card(1, None);
        }
        (self.cards[c].there, self.cards[c].stands) = (false, false);
        for o in 0..self.outs.len() {
            if self.at(o).0 == c {
                let o = &mut self.outs[o];
                (o.hold, o.now, o.raw, o.run) = (None, Some(None), 0.0, 1);
            }
        }
        self.edited = self.f;
    }
    fn card_up(&mut self, c: usize) {
        self.say(format!("card {c} up"));
        self.edited = self.f;
        let (n, now) = (self.cards[c].n, self.now());
        let sink = if self.guarded {
            TestSink::guarded(n, RATE)
        } else {
            TestSink::new(n, RATE)
        };
        sink.start_clock_at(now);
        let f = self.f;
        let k = &mut self.cards[c];
        (k.sink, k.there, k.missed, k.next, k.up) = (sink.clone(), true, 0, f, f);
        for o in 0..self.outs.len() {
            if self.at(o).0 == c {
                let o = &mut self.outs[o];
                o.prior.clear();
                (o.came, o.since) = (false, f.saturating_sub(SOON));
            }
        }
        if c == 0 {
            *self.opened.lock().unwrap() = sink;
            self.r.drop_failed();
            let opened = self.r.open_if_missing();
            if !opened {
                self.say("NOT OPENED".into());
                self.find(
                    "card not opened",
                    0,
                    format!("has {}", self.r.cards.0.contains_key(&0)),
                );
            }
        } else {
            self.r.set_card(1, Some(Box::new(sink)));
        }
    }
    fn stand(&mut self, c: usize, on: bool) {
        if self.cards[c].stands == on {
            return;
        }
        self.say(format!("card {c} stands {on}"));
        self.edited = self.f;
        self.cards[c].stands = on;
        if !on {
            self.cards[c].up = self.f;
            return;
        }
        for o in 0..self.outs.len() {
            let (c_of, _) = self.at(o);
            let (f, out) = (self.f, &mut self.outs[o]);
            if let (true, true, Some(Some(id))) = (c_of == c, out.want.is_some(), out.now) {
                let soon = f < out.since + SOON;
                out.hold = out.hold.or((!soon && out.run > 60 * MS).then_some(id.0));
            }
        }
    }
    fn rest(&mut self) {
        for c in 0..2 {
            self.stand(c, false);
            if !self.cards[c].there {
                self.card_up(c);
            }
        }
        w(|w| w.s.iter_mut().for_each(|s| (s.sends, s.loses) = (true, 0)));
        self.find_all();
        self.run(3_600);
        self.say("rest".into());
        let mut want = [BTreeSet::new(), BTreeSet::new()];
        for o in 0..self.outs.len() {
            if let Some(i) = self.outs[o].want {
                want[self.at(o).0].insert(i.0);
            }
        }
        let over = want.iter().any(|w| w.len() > 64);
        for c in 0..2 {
            let n = self.cards[c].sink.feeds();
            if n != want[c].len().min(64) {
                self.find(
                    "LEFT feeds",
                    0,
                    format!("card {c}: {n}, not {}", want[c].len()),
                );
            }
        }
        if !over {
            for o in 0..self.outs.len() {
                if self.outs[o].now != Some(self.outs[o].want) {
                    let d = format!(
                        "output {o} plays {:?} wants {:?} table {:?}",
                        self.outs[o].now,
                        self.outs[o].want,
                        self.table(o)
                    );
                    self.find("REST wrong", 0, d);
                }
            }
        }
        if !self.r.leaving.is_empty() && !over {
            let d = format!("{}", self.r.leaving.len());
            self.find("LEFT sessions", 0, d);
        }
        if self.r.held.len() != self.subs.len() {
            let d = format!(
                "{} held, {} subscriptions",
                self.r.held.len(),
                self.subs.len()
            );
            self.find("LEFT held", 0, d);
        }
        if self.r.held.values().any(|h| !h.replaced.is_empty()) && !over {
            self.find("LEFT replaced", 0, String::new());
        }
        let mut few = vec![];
        for h in self.r.held.values() {
            let used = used_channels(&h.want, ChannelSet::NONE);
            if !over
                && !h.idle
                && h.session
                    .as_ref()
                    .is_some_and(|s| s.used_channels() != used)
            {
                few.push(h.stream.name.clone());
            }
        }
        if !few.is_empty() {
            self.find("LEFT memory", 0, format!("{few:?}"));
        }
    }
}

fn one(seed: u64, steps: u64) -> J {
    let blocks = [64, 128, 256, 480, 1024];
    W.set(None);
    let kind = std::env::var("J2_KIND")
        .ok()
        .and_then(|k| k.parse().ok())
        .unwrap_or(seed % 5);
    // 0 small, 1 cards pulled and standing, 2 full mixer, 3 two controllers, 4 all of it.
    let full = kind == 2 || kind == 4 && seed.is_multiple_of(3);
    let (outs, streams) = if full {
        ([[40, 64, 100][(seed / 11 % 3) as usize], 3], 78)
    } else {
        ([5, 3], 9)
    };
    let every = [480, 960, 2_400, 144][(seed / 5 % 4) as usize];
    let mut j = J::new(
        outs,
        streams,
        [
            blocks[(seed / 3 % 5) as usize],
            blocks[(seed / 7 % 5) as usize],
        ],
        seed % 2 == 1,
        every,
        seed + 77,
    );
    let total = outs[0] + outs[1];
    let one_out = |o: usize| {
        (
            o,
            (rnd(5) > 0).then(|| (rnd(streams as u64) as usize, rnd(2) as u16)),
        )
    };
    if full {
        // As many old ones heard as there can be: 32 streams, given to one that is not there, and others beside.
        w(|w| w.s[77].sends = false);
        // On the largest device each is heard on two outputs.
        let each = if outs[0] == 100 { 2 } else { 1 };
        // There, the one chosen is not even found at times: it has no feed, and every place is that of one heard, as
        // some of those beside are split too. Else its feed has the last place, and waits in vain.
        let late = each == 2 && rnd(2) == 0;
        let some = if each == 1 || late { rnd(5) } else { 4 };
        let near = 28 + some as usize;
        let old = near * each;
        let all: Vec<_> = (0..old).map(|o| (o, Some((o / each, 0)))).collect();
        j.edit(&all, false, false);
        j.run(1_500);
        let mut n: Vec<_> = (0..old).map(|o| (o, Some((77, 0)))).collect();
        n.extend((old..outs[0].min(old + 31)).map(|o| (o, Some((o - old + near, 0)))));
        let more = if late { 33 - near } else { 0 };
        n.extend((0..more).map(|k| (95 + k, Some((near + k, 0)))));
        j.edit(&n, false, late);
        if late {
            j.wanted(BTreeSet::new());
            let there = j.subs.iter().filter(|(_, s)| !s.joined && s.stream != 77);
            let there: Vec<u32> = there.map(|(id, _)| *id).collect();
            there.into_iter().for_each(|id| j.act(id, false));
            j.run(1_500);
            let split: Vec<_> = (0..more).map(|k| (old + k, Some((77, 0)))).collect();
            j.edit(&split, false, true);
        }
        j.run(1_500);
    }
    if outs[0] == 100 {
        let every = 1 + rnd(4) as usize;
        let off: Vec<_> = (0..28).step_by(every).map(|k| (k * 2, None)).collect();
        j.edit(&off, false, false);
        j.run(1_500);
    }
    for step in 0..steps {
        if full && rnd(3) == 0 {
            // Many are switched off at once, and at times some of them on again a moment later.
            let part = [1, 2, 3, 8][rnd(4) as usize];
            let was: Vec<_> = j.outs.iter().map(|o| o.want).collect();
            let on = (0..total).filter(|o| was[*o].is_some());
            let off: Vec<usize> = on.filter(|_| rnd(part) == 0).collect();
            let all: Vec<_> = off.iter().map(|o| (*o, None)).collect();
            j.edit(&all, false, false);
            j.run([0, 3, 12, 30, 50, 70, 110, 200][rnd(8) as usize]);
            if rnd(3) > 0 {
                let back = off.iter().step_by(1 + rnd(3) as usize);
                let back: Vec<_> = back.map(|o| (*o, was[*o])).collect();
                j.edit(&back, false, false);
            }
        }
        match rnd(20) {
            0..=9 => {
                let several = if kind >= 3 { 1 + rnd(4) } else { 1 };
                for _ in 0..several {
                    let mut n: BTreeMap<usize, Option<Id>> = BTreeMap::new();
                    for _ in 0..1 + rnd(if full { 12 } else { 4 }) {
                        let (o, t) = one_out(rnd(total as u64) as usize);
                        n.insert(o, t);
                    }
                    let n: Vec<_> = n.into_iter().collect();
                    let (a, b) = (rnd(2) == 0, rnd(5) == 0);
                    j.edit(&n, a, b);
                    if rnd(2) == 0 {
                        let ms = rnd(4);
                        j.run(ms);
                    }
                }
            }
            // The whole of one stream to another, or swapped with one.
            10..=11 => {
                let (a, b) = (rnd(streams as u64) as usize, rnd(streams as u64) as usize);
                let n: Vec<_> = (0..total)
                    .filter_map(|o| {
                        let i = j.outs[o].want?;
                        Some((
                            o,
                            Some((
                                if i.0 == a {
                                    b
                                } else if i.0 == b {
                                    a
                                } else {
                                    return None;
                                },
                                i.1,
                            )),
                        ))
                    })
                    .collect();
                let s = rnd(2) == 0;
                j.edit(&n, s, false);
            }
            12..=13 => {
                let ids: Vec<u32> = j
                    .subs
                    .iter()
                    .filter(|(_, s)| s.joined)
                    .map(|(id, _)| *id)
                    .collect();
                if !ids.is_empty() {
                    let id = ids[rnd(ids.len() as u64) as usize];
                    j.say(format!("anew {id}"));
                    j.edited = j.f;
                    j.wanted(BTreeSet::new());
                    j.act(id, true);
                }
            }
            14..=15 if kind == 1 || kind == 4 => {
                let c = rnd(2) as usize;
                if !j.cards[c].there {
                    j.card_up(c);
                } else if rnd(2) == 0 {
                    j.card_down(c);
                } else {
                    let on = !j.cards[c].stands;
                    j.stand(c, on);
                }
            }
            16 => j.find_all(),
            _ => {
                let (n, on) = (rnd(streams as u64) as usize, rnd(5) > 1);
                let loses = if kind == 4 {
                    [0, 0, 2, 10][rnd(4) as usize]
                } else {
                    0
                };
                if loses > 0 {
                    j.lossy = u64::MAX / 2;
                }
                w(|w| (w.s[n].sends, w.s[n].loses) = (on, loses));
                if on {
                    (0..2).for_each(|c| j.needs(c));
                }
                j.say(format!("stream {n} sends {on} loses {loses}"));
            }
        }
        let ms = [0, 1, 4, 11, 35, 120, 500, 3_000][rnd(8) as usize];
        j.run(ms);
        if step % 14 == 13 {
            j.rest();
            j.lossy = j.f;
        }
    }
    j.rest();
    j
}

#[test]
fn judge2_random() {
    let env = |n: &str, d: u64| {
        std::env::var(n)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let steps = if cfg!(debug_assertions) { 14 } else { 42 };
    let (from, n, steps) = (env("J2_FROM", 0), env("J2_N", 5), env("J2_STEPS", steps));
    let mut all: BTreeMap<String, (u64, u64, u64, String)> = BTreeMap::new();
    for seed in from..from + n {
        let j = one(seed, steps);
        for (k, (ms, d)) in &j.found {
            let e = all.entry(k.clone()).or_insert((0, 0, seed, d.clone()));
            e.0 += 1;
            if *ms > e.1 {
                *e = (e.0, *ms, seed, d.clone());
            }
        }
        if n == 1 {
            j.log.iter().for_each(|l| println!("{l}"));
        }
    }
    println!("judge2: {n} runs from {from}");
    for (k, (runs, ms, seed, d)) in &all {
        println!(
            "  {runs:4} runs, {:7.1} ms, seed {seed}: {k}: {d}",
            *ms as f64 / 48.0
        );
    }
    assert!(all.is_empty(), "{all:?}");
}

/// 32 streams given to one that is not there play on, and with those beside them and a change there is room for
/// all in the mixer: it comes, and none of the old ones gives way.
#[test]
fn a_change_beside_many_old_ones_that_go_on_comes() {
    for more in [28, 29] {
        W.set(None);
        let mut j = J::new([64, 3], 78, [480, 480], false, 960, 5);
        w(|w| w.s[77].sends = false);
        let all: Vec<_> = (0..32).map(|o| (o, Some((o, 0)))).collect();
        j.edit(&all, false, false);
        j.run(2_000);
        let mut n: Vec<_> = (0..32).map(|o| (o, Some((77, 0)))).collect();
        n.extend((32..32 + more).map(|o| (o, Some((o, 0)))));
        j.edit(&n, false, false);
        j.run(3_000);
        j.edit(&[(40, Some((40, 1))), (63, Some((70, 0)))], false, false);
        j.run(1_000);
        let plays = |o: usize| j.outs[o].now.flatten();
        assert_eq!([plays(40), plays(63)], [Some((40, 1)), Some((70, 0))]);
        assert!((0..32).all(|o| plays(o) == Some((o, 0))), "{more} beside");
    }
}

/// How long each output is silent, in ms, while `ms` go by.
fn silent(j: &mut J, ms: u64) -> Vec<u64> {
    let mut all = vec![0; j.outs.len()];
    for _ in 0..ms {
        j.run(1);
        for (n, o) in all.iter_mut().zip(&j.outs) {
            *n += u64::from(o.now == Some(None));
        }
    }
    all
}

/// The mixer is full: 32 streams that are heard on `old` outputs, the first on all beyond 32, are to give way
/// to stream 77, which is not there, and 31 others play beside them.
fn full(old: usize, seed: u64) -> J {
    W.set(None);
    let mut j = J::new([64, 3], 78, [480, 480], false, 2_400, seed);
    w(|w| (w.s[77].sends, w.s[76].sends) = (false, false));
    let of = |o: usize| (o.saturating_sub(old - 32), 0);
    let all: Vec<_> = (0..old).map(|o| (o, Some(of(o)))).collect();
    j.edit(&all, false, false);
    j.run(2_000);
    let mut n: Vec<_> = (0..old).map(|o| (o, Some((77, 0)))).collect();
    n.extend((old..old + 31).map(|o| (o, Some((o, 0)))));
    j.edit(&n, false, false);
    j.run(2_000);
    assert_eq!(j.cards[0].sink.feeds(), MAX_FEEDS);
    assert!((0..old).all(|o| j.outs[o].now == Some(Some(of(o)))));
    j
}

/// In a full mixer, what is heard goes on until its successor can begin. Another stream is chosen for 32
/// outputs, and other changes take the last room before it: if it is not there, none of them is silent, now
/// or as it comes; if it is there, one at most makes room for it.
#[test]
fn a_full_mixer_silences_only_what_it_must() {
    for there in [false, true] {
        let mut j = full(32, 5);
        w(|w| w.s[76].sends = there);
        let more: Vec<_> = (40..50).map(|o| (o, Some((o, 1)))).collect();
        j.edit(&more, false, false);
        let all: Vec<_> = (0..32).map(|o| (o, Some((76, 0)))).collect();
        j.edit(&all, true, false);
        let mut quiet = silent(&mut j, 5_000);
        w(|w| w.s[76].sends = true);
        let later = silent(&mut j, 1_500);
        quiet.iter_mut().zip(&later).for_each(|(a, b)| *a += b);
        let own = quiet[..32].iter().filter(|ms| **ms > 0);
        let (outputs, most) = (own.clone().count(), own.max().copied().unwrap_or(0));
        println!("measured: there {there}: {outputs} of 32 outputs silent, {most} ms at most");
        assert!(outputs <= usize::from(there) && most <= 310);
        assert!((0..32).all(|o| j.outs[o].now == Some(Some((76, 0)))));
        assert!((40..50).all(|o| j.outs[o].now == Some(Some((o, 1)))));
        assert!(j.found.is_empty(), "{:?}", j.found);
    }
}

/// What can begin gets its place within half a second, whatever else is changed or is not: from what is heard
/// where it is to play, which is silent for a moment, or else from one old one. All others go on.
#[test]
fn a_change_in_a_full_mixer_takes_one_place() {
    let plays = |j: &J, o: usize| j.outs[o].now.flatten();
    let old = |j: &J| (0..32).filter(|o| plays(j, *o).is_some()).count();
    // Another channel of a stream that plays, on ten outputs at once.
    let mut j = full(32, 5);
    let all: Vec<_> = (40..50).map(|o| (o, Some((o, 1)))).collect();
    j.edit(&all, false, false);
    let mut quiet = silent(&mut j, 500);
    assert!((40..50).all(|o| plays(&j, o) == Some((o, 1))));
    let own: Vec<u64> = quiet.splice(40..50, []).collect();
    println!("measured: {own:?} ms silent where another channel is chosen");
    assert!(own.iter().all(|ms| *ms <= 110), "{own:?}");
    assert_eq!(quiet[..53], [0; 53]);
    // Another stream, which nobody received yet.
    let mut j = full(32, 5);
    j.edit(&[(40, Some((70, 0)))], true, false);
    let mut quiet = silent(&mut j, 700);
    assert_eq!(plays(&j, 40), Some((70, 0)));
    let own = quiet.remove(40);
    println!("measured: {own} ms silent where another stream is chosen");
    assert!(own <= 310, "{own}");
    assert_eq!(quiet[..62], [0; 62]);
    // One output more for a stream that plays: it does not stop for that.
    let mut j = full(32, 5);
    j.edit(&[(63, Some((40, 1)))], false, false);
    let quiet = silent(&mut j, 500);
    assert_eq!(plays(&j, 63), Some((40, 1)));
    assert_eq!(quiet[32..63], [0; 31]);
    assert_eq!(old(&j), 31);
    // And that one is switched off again.
    j.edit(&[(63, None)], false, false);
    let quiet = silent(&mut j, 500);
    let on = 500 - quiet[63];
    println!("measured: heard for {on} ms after it is switched off, where its stream plays on");
    assert!(on <= 350, "{on}");
    assert_eq!(quiet[32..63], [0; 31]);
    assert_eq!(old(&j), 31);
    // An output is switched off where an old one is heard, which is heard on another too.
    let mut j = full(33, 5);
    j.edit(&[(1, None)], false, false);
    let mut quiet = silent(&mut j, 500);
    assert_eq!(plays(&j, 1), None);
    let on = 500 - quiet.remove(1);
    println!("measured: heard for {on} ms after it is switched off");
    assert!(on <= 350, "{on}");
    assert_eq!(quiet[..62], [0; 62]);
}

/// An output is given to a stream that plays on another device already, switched off a moment later, and then given to
/// one that is not there: what was heard first is silent from then on, and is not said to be heard.
#[test]
fn what_was_switched_off_is_not_said_to_go_on() {
    for ms in 0..24 {
        for (guarded, block) in [(false, 128), (true, 128), (true, 480)] {
            W.set(None);
            let mut j = J::new([4, 3], 9, [64, block], guarded, 2_400, 5);
            let id = |n: usize| Some((n, 0));
            j.edit(&[(1, id(1)), (4, id(0))], false, false);
            j.run(1_500);
            j.edit(&[(4, id(1))], false, false);
            j.run(ms);
            j.edit(&[(4, None)], false, false);
            j.run(1);
            j.edit(&[(4, id(5))], false, true);
            j.run(3_000);
            assert!(j.found.is_empty(), "{ms} ms: {:?}", j.found);
        }
    }
}

/// While others wait for room first, an output that is switched off is silent all the same: where a stream
/// plays, and where one that was chosen is about to.
#[test]
fn an_output_switched_off_waits_for_nobody() {
    // The engine is told of the changes in any order.
    for (seed, off) in (0..3).flat_map(|seed| [(seed, 40), (seed, 2)]) {
        let mut j = full(32, seed);
        w(|w| w.s[77].sends = off == 2);
        // More new streams than there is room for, and they come before the next change.
        let n: Vec<_> = (50..60).map(|o| (o, Some((o + 13, 0)))).collect();
        j.edit(&n, true, false);
        j.run(60);
        j.edit(&[(off, None), (0, Some((40, 0)))], true, false);
        let quiet = silent(&mut j, 1_000);
        let on = 1_000 - quiet[off];
        println!("measured: output {off} heard for {on} ms after it is switched off");
        assert!(on <= 110, "{on}");
        assert!(j.found.is_empty(), "{:?}", j.found);
        assert_eq!(j.outs[0].now, Some(Some((40, 0))));
    }
}

/// Outputs `off` are switched off: for how long the last of them is heard, and which others fall silent.
fn switched_off(j: &mut J, off: &[usize]) -> (u64, Vec<usize>) {
    let played: Vec<bool> = j.outs.iter().map(|o| o.now != Some(None)).collect();
    let all: Vec<_> = off.iter().map(|o| (*o, None)).collect();
    j.edit(&all, false, false);
    let quiet = silent(j, 3_000);
    let on = off.iter().map(|o| 3_000 - quiet[*o]).max().unwrap_or(0);
    let fell = (0..quiet.len()).filter(|o| played[*o] && quiet[*o] > 0 && !off.contains(o));
    (on, fell.collect())
}

/// 32 streams on two outputs each play on, as the one chosen for them is not there, and the mixer is full.
fn full_in_pairs(guarded: bool, every: u64) -> J {
    W.set(None);
    let mut j = J::new([100, 3], 78, [480, 480], guarded, every, 5);
    w(|w| w.s[77].sends = false);
    let all: Vec<_> = (0..64).map(|o| (o, Some((o / 2, 0)))).collect();
    j.edit(&all, false, false);
    j.run(2_000);
    let mut n: Vec<_> = (0..64).map(|o| (o, Some((77, 0)))).collect();
    n.extend((64..95).map(|o| (o, Some((o - 30, 0)))));
    j.edit(&n, false, false);
    j.run(3_000);
    assert_eq!(j.cards[0].sink.feeds(), MAX_FEEDS);
    j
}

/// The judge itself: what is switched off excuses one stream that falls silent where every place is heard, and none
/// where a feed waits in vain; a stream that is chosen excuses one, however often the engine is told of it.
#[test]
fn one_need_excuses_one_silence() {
    let excused = |mut j: J, edit: &[(usize, Option<Id>)]| {
        j.run(3_100);
        j.needs[0].clear();
        j.edit(edit, false, false);
        let needs = j.needs[0].len();
        j.gave_way(0, (0..=needs).map(|stream| (stream, stream)).collect());
        assert_eq!(j.found.len(), 1, "one more than was needed");
        needs
    };
    assert_eq!(excused(all_heard(), &[(0, None), (2, None)]), 1);
    assert_eq!(excused(full_in_pairs(false, 2_400), &[(0, None)]), 0);
    let two = [(0, None), (70, Some((41, 0)))];
    assert_eq!(excused(full_in_pairs(false, 2_400), &two), 1);
}

/// However many of the outputs are switched off at once, all are silent soon, and no other is.
#[test]
fn outputs_switched_off_at_once_in_a_full_mixer_silence_no_other() {
    for (every, many) in [(480, 32), (2_400, 1), (2_400, 8), (2_400, 16), (2_400, 32)] {
        let mut j = full_in_pairs(many == 16, every);
        let off: Vec<usize> = (0..many).map(|k| k * 2).collect();
        let (on, fell) = switched_off(&mut j, &off);
        let pass = every / MS;
        println!(
            "measured: {many} off at once, a pass {pass} ms: heard for {on} ms, silent {fell:?}"
        );
        assert!(on <= 110 && fell.is_empty(), "{many}: {on} ms, {fell:?}");
        // The one chosen comes, on all that are left.
        w(|w| w.s[77].sends = true);
        j.run(3_000);
        let wrong = (0..95).find(|o| j.outs[*o].now != Some(j.outs[*o].want));
        assert_eq!(wrong, None);
        assert!(j.found.is_empty(), "{:?}", j.found);
    }
}

/// Every place in the mixer is that of a feed that is heard: fifty of stream 0, each on two outputs where another is
/// chosen that is not even found, one of it on output 128, and 13 others from output 102 on.
fn all_heard() -> J {
    W.set(None);
    let mut j = J::new([130, 3], 78, [480, 480], false, 2_400, 5);
    let all: Vec<_> = (0..100).chain([128]).map(|o| (o, Some((0, 0)))).collect();
    j.edit(&all, false, false);
    j.run(1_500);
    for k in 0..50 {
        let two = [k * 2, k * 2 + 1].map(|o| (o, Some((77, 0))));
        j.edit(&two, false, true);
        j.run(300);
    }
    let more: Vec<_> = (102..115).map(|o| (o, Some((o - 90, 0)))).collect();
    j.edit(&more, false, false);
    j.run(2_000);
    assert_eq!(j.cards[0].sink.feeds(), MAX_FEEDS);
    j
}

/// Where no feed waits for a stream that is not there, one that is heard makes room, and its place is enough for all
/// that is switched off.
#[test]
fn outputs_switched_off_where_all_places_are_heard_take_one_of_them() {
    for many in [1, 8, 25] {
        let mut j = all_heard();
        let off: Vec<usize> = (0..many).map(|k| k * 2).collect();
        let (on, fell) = switched_off(&mut j, &off);
        println!("measured: {many} off at once, all places heard: for {on} ms, silent {fell:?}");
        assert!(on <= 400 && fell.len() == 1, "{many}: {on} ms, {fell:?}");
        assert!(j.found.is_empty(), "{:?}", j.found);
    }
}

/// The place is that of a feed which waits for a stream that is not there, whatever is switched off: here outputs for
/// which one was chosen that is not even found.
#[test]
fn outputs_switched_off_take_the_place_of_a_feed_that_waits_in_vain() {
    W.set(None);
    let mut j = J::new([100, 3], 78, [480, 480], false, 2_400, 5);
    w(|w| w.s[77].sends = false);
    let all: Vec<_> = (0..62).map(|o| (o, Some((o / 2, 0)))).collect();
    j.edit(&all, false, false);
    j.run(2_000);
    let new: Vec<_> = (0..62).map(|o| (o, Some((76 + o % 2, 0)))).collect();
    j.edit(&new, false, true);
    let absent = j.subs.iter().find(|(_, s)| s.stream == 77);
    let absent = *absent.unwrap().0;
    j.act(absent, false);
    j.run(1_000);
    let more = (64..94).map(|o| (o, Some((o - 30, 0))));
    let more: Vec<_> = more
        .chain([(95, Some((34, 0))), (96, Some((35, 0)))])
        .collect();
    j.edit(&more, false, false);
    j.run(2_000);
    j.edit(&[(95, Some((77, 0))), (96, Some((77, 0)))], false, false);
    j.run(2_000);
    assert_eq!(j.cards[0].sink.feeds(), MAX_FEEDS);
    assert_eq!(j.r.held[&absent].plays[&0].places(), 1);
    let off: Vec<usize> = (0..31).map(|k| k * 2).collect();
    let (on, fell) = switched_off(&mut j, &off);
    println!(
        "measured: 31 off at once, beside one that waits in vain: for {on} ms, silent {fell:?}"
    );
    assert!(on <= 160 && fell.is_empty(), "{on} ms, {fell:?}");
    assert!(j.found.is_empty(), "{:?}", j.found);
}

/// A stream that is not there finds no room in a full mixer: what others are to play instead does not wait for it.
#[test]
fn a_change_does_not_wait_for_one_that_does_not_come() {
    let mut j = full(32, 5);
    j.edit(&[(62, Some((76, 0)))], false, false);
    j.run(2_500);
    assert_eq!(j.outs[62].want, Some((76, 0)));
    let waits = |h: &Held| h.plays.get(&0).is_some_and(|p| p.pending);
    assert!(j.r.held.values().any(waits));
    j.edit(&[(40, Some((40, 1)))], false, false);
    j.run(500);
    assert_eq!(j.outs[40].now, Some(Some((40, 1))));
    assert!(j.found.is_empty(), "{:?}", j.found);
}

/// A stream that had left entirely is chosen back, with every place in the mixer heard: one feed makes room.
#[test]
fn a_stream_chosen_back_in_a_full_mixer_is_silent_where_one_was_heard() {
    for back in [2, 50, 100] {
        let mut j = all_heard();
        j.edit(&[(128, Some((40, 0)))], false, false);
        j.run(2_000);
        assert_eq!(j.cards[0].sink.feeds(), MAX_FEEDS);
        assert!((0..100).all(|o| j.outs[o].now == Some(Some((0, 0)))));
        let all: Vec<_> = (0..back).map(|o| (o, Some((0, 0)))).collect();
        j.edit(&all, false, false);
        let quiet = silent(&mut j, 2_000);
        let fell: Vec<_> = (0..115)
            .filter(|o| quiet[*o] > 0 && !(100..102).contains(o))
            .collect();
        let most = fell.iter().map(|o| quiet[*o]).max();
        println!("measured: {back} chosen back: silent {fell:?} for {most:?} ms");
        assert!(fell.len() <= 2 && most <= Some(110), "{fell:?} {most:?}");
        assert!((0..115).all(|o| j.outs[o].now == Some(j.outs[o].want) || (back..100).contains(&o)));
        assert!(j.found.is_empty(), "{:?}", j.found);
    }
}

/// On the virtual card, which fades around what breaks off: a stream that has stopped was played on an output that
/// another plays now. It does not silence that one as the other is switched off elsewhere.
#[test]
fn a_stream_that_stopped_silences_no_output_that_it_lost() {
    W.set(None);
    let mut j = J::new([4, 3], 9, [64, 480], true, 960, 5);
    j.edit(&[(0, Some((1, 0))), (1, Some((1, 0)))], false, false);
    j.run(1_500);
    w(|w| w.s[1].sends = false);
    j.run(500);
    j.edit(&[(1, Some((2, 0))), (2, Some((2, 0)))], false, false);
    j.run(1_500);
    j.edit(&[(2, None)], false, false);
    let quiet = silent(&mut j, 500);
    assert_eq!(quiet[1], 0, "ms silent");
    assert!(j.found.is_empty(), "{:?}", j.found);
}
