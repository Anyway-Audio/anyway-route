// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Engines that come, go, move, are cloned, renamed and started again, on a network that flaps,
//! watched by a computer that sleeps and whose disk hangs, or by an app that is started again; and
//! a person who chooses, types and
//! forgets. The world knows what is true. At every look the app is held to:
//!
//! 1. The window is on the engine the person chose, or on one nobody could tell from it (its
//!    ID, its name, at its address).
//! 2. The engine chosen, back where it was and as it was, is in the window at once.
//! 3. "All well" only when every engine seen and not forgotten answers.
//! 4. A problem only when there is one.
//! 5. An engine that is gone is told by its name in time ([`IN_TIME`]).
//! 6. No loss is told twice, and none of an engine that answers.
//! 7. Every engine that answers is in the list, once, and said to answer.
//! 8. An alert raised while an engine is watched is told in time, once.
//!
//! Who answers is what the world handed over, never what the app made of it.
//!
//! `ANYWAY_RANDOM=SEEDS` runs that many (100 without), `ANYWAY_SEED=N` one, and prints it.

use super::*;

/// How long after an engine went (or the computer woke, or its network or another engine was back)
/// its name is told at the latest: 60 s where the network comes and goes, and what the quiet
/// after a wake, the wait for others and a spent budget add.
const IN_TIME: u64 = 150_000;
const STEP: u64 = 500;

/// Numbers that look random: splitmix64.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

struct Eng {
    aid: u8,
    name: String,
    /// It says the number it drew (a later version), and which.
    says: bool,
    number: u8,
    at: u8,
    runs: bool,
    /// The connection to it, once there is one.
    conn: Option<u64>,
    /// When its state may next be noticed.
    notice: u64,
    /// As the app saw it last: its name, address and number; None: never, or forgotten.
    seen: Option<(String, u8, u8)>,
    /// The row it was in, and the connection.
    row: String,
    on: Option<u64>,
    /// Not up since; and up since.
    gone: u64,
    came: u64,
    failed: Vec<Failed>,
    /// Engines it was up together with, that say its ID and name.
    beside: BTreeSet<usize>,
}

/// An alert the app has to tell of.
struct Raised {
    engine: usize,
    /// When it was first seen.
    born: u64,
    /// Since when it stood while the engine answered, with no break.
    since: u64,
    told: bool,
    /// Its text was in a notification.
    read: bool,
}

struct World {
    dice: Dice,
    bench: Bench,
    _hung: Option<std::sync::mpsc::Sender<()>>,
    engines: Vec<Eng>,
    conns: u64,
    drawn: u8,
    network: bool,
    /// The computer's own interface says that it is off.
    off: bool,
    network_back: u64,
    /// Asleep: added to the steady clock.
    woke: u64,
    /// When the last engine was up while others were not, after none was.
    first_back: Option<u64>,
    /// The person's own: by address, who is saved there.
    saved: BTreeMap<u8, Option<(u8, String)>>,
    /// By address: who has it for its key, as the core gives them.
    first: BTreeMap<u8, (u8, String)>,
    /// By connection: the key of who answers there; and by address, of the one saved.
    keys: BTreeMap<u64, String>,
    saved_as: BTreeMap<u8, String>,
    typed: BTreeSet<u8>,
    /// The engine the person means; None: whoever answers at the address, or nobody.
    meant: Option<usize>,
    /// Its address and name as they were in the window last.
    meant_as: (u8, String),
    /// The app cannot know that two rows are one engine: nothing is a ghost any more.
    estranged: bool,
    /// What was told last of a name: true for its loss.
    told: BTreeMap<String, bool>,
    /// Names that two rows had: what is told of one may be of the other.
    blurred: BTreeSet<String>,
    /// When a loss was told of each name last.
    told_at: BTreeMap<String, u64>,
    /// Likewise that it was back.
    back_at: BTreeMap<String, u64>,
    /// The last time each name was not up.
    not_up: BTreeMap<String, u64>,
    log: Vec<String>,
    /// The connections handed over as up at this look.
    up: BTreeSet<u64>,
    /// By number.
    alerts: BTreeMap<u64, Raised>,
    raised: u64,
    loud: bool,
    slowest: u64,
    slowest_alert: u64,
}

fn addr(at: u8) -> String {
    format!("192.0.2.{at}:65000")
}

impl World {
    fn new(seed: u64, loud: bool) -> World {
        let mut bench = bench(&format!("random-{seed}"));
        let mut dice = Dice(seed);
        let mut hung = None;
        // The disk hangs for most: the others write what they write.
        if !dice.one_in(8) {
            let (disk, open) = Disk::hung();
            bench.inside.disk = disk;
            hung = Some(open);
        }
        let mut w = World {
            dice,
            bench,
            _hung: hung,
            engines: Vec::new(),
            conns: 0,
            drawn: 0,
            network: true,
            off: false,
            network_back: 0,
            woke: 0,
            first_back: None,
            saved: BTreeMap::new(),
            first: BTreeMap::new(),
            keys: BTreeMap::new(),
            saved_as: BTreeMap::new(),
            typed: BTreeSet::new(),
            meant: None,
            meant_as: (0, String::new()),
            estranged: false,
            told: BTreeMap::new(),
            blurred: BTreeSet::new(),
            told_at: BTreeMap::new(),
            back_at: BTreeMap::new(),
            not_up: BTreeMap::new(),
            log: Vec::new(),
            up: BTreeSet::new(),
            alerts: BTreeMap::new(),
            raised: 0,
            loud,
            slowest: 0,
            slowest_alert: 0,
        };
        for _ in 0..2 + w.dice.below(4) {
            w.new_engine();
        }
        w
    }

    fn now(&self) -> u64 {
        self.bench.now
    }

    fn say(&mut self, what: String) {
        let line = format!("{:>8} {what}", self.now());
        if self.loud {
            println!("{line}");
        }
        self.log.push(line);
    }

    fn free(&mut self) -> Option<u8> {
        let taken: BTreeSet<u8> = self
            .engines
            .iter()
            .filter(|e| e.runs)
            .map(|e| e.at)
            .collect();
        let free: Vec<u8> = (10..20).filter(|a| !taken.contains(a)).collect();
        (!free.is_empty()).then(|| free[self.dice.below(free.len())])
    }

    fn new_engine(&mut self) {
        let Some(at) = self.free() else { return };
        if self.engines.len() > 12 {
            return;
        }
        let n = self.engines.len();
        let (mut aid, mut name) = (n as u8 + 1, format!("E{n}."));
        // One in three is made from another's image; one in three of those keeps its name.
        if n > 0 && self.dice.one_in(3) {
            let of = self.dice.below(n);
            aid = self.engines[of].aid;
            if self.dice.one_in(3) {
                name.clone_from(&self.engines[of].name);
                self.blurred.insert(name.clone());
            }
        } else if self.dice.one_in(6) {
            aid = 0;
        }
        let says = aid != 0 && !self.dice.one_in(3);
        let notice = self.now() + self.lag();
        let number = self.draw();
        self.say(format!("new {name} id {aid} at {at} says {says}"));
        self.engines.push(Eng {
            aid,
            name,
            says,
            number,
            at,
            runs: true,
            conn: None,
            notice,
            seen: None,
            row: String::new(),
            on: None,
            gone: 0,
            came: 0,
            failed: Vec::new(),
            beside: BTreeSet::new(),
        });
    }

    /// A number nobody has drawn for a while.
    fn draw(&mut self) -> u8 {
        self.drawn = self.drawn % 250 + 1;
        self.drawn
    }

    /// A retry comes within 10 s.
    fn lag(&mut self) -> u64 {
        self.dice.below(20) as u64 * STEP
    }

    /// Something happens to an engine.
    fn happen(&mut self) {
        let n = self.dice.below(self.engines.len());
        let (lag, short) = (self.lag(), self.dice.below(12) as u64 * STEP);
        let now = self.now();
        let what = self.dice.below(16);
        let runs = self.engines[n].runs;
        let name = self.engines[n].name.clone();
        match what {
            0..=2 if runs => {
                self.say(format!("{name} #{n} stops"));
                let e = &mut self.engines[n];
                (e.runs, e.notice) = (false, now + short);
            }
            0..=3 if !runs => {
                // At its address, if nobody has it, or at another.
                let at = self.engines[n].at;
                let there = self.engines.iter().any(|e| e.runs && e.at == at);
                let to = match there || self.dice.one_in(3) {
                    true => self.free(),
                    false => Some(at),
                };
                let Some(to) = to else { return };
                let number = self.draw();
                self.say(format!("{name} #{n} starts at {to}"));
                let e = &mut self.engines[n];
                (e.runs, e.at, e.number, e.notice) = (true, to, number, now + lag);
                e.conn = None;
            }
            4 | 5 if runs => {
                let Some(to) = self.free() else { return };
                self.say(format!("{name} #{n} moves to {to}"));
                let e = &mut self.engines[n];
                (e.at, e.conn, e.notice) = (to, None, now + lag);
            }
            6 if runs => {
                let new = format!(
                    "{}{}.",
                    name.split('.').next().unwrap(),
                    self.dice.below(99)
                );
                let new = new.replacen('E', "R", 1);
                self.say(format!("{name} #{n} is called {new}"));
                self.engines[n].name = new;
            }
            7 if runs => {
                let number = self.draw();
                self.say(format!("{name} #{n} starts again"));
                let e = &mut self.engines[n];
                (e.number, e.conn, e.notice) = (number, None, now + lag);
            }
            8 => self.new_engine(),
            10..=12 if self.engines[n].failed.len() < 5 => {
                self.raised += 1;
                let number = self.raised;
                self.say(format!("{name} #{n} raises <{number}>"));
                self.engines[n].failed.push(Failed {
                    number,
                    subject: format!("s {number}"),
                    text: format!("<{number}>"),
                    acknowledged: false,
                });
            }
            13 | 14 if !self.engines[n].failed.is_empty() => {
                let f = self.engines[n].failed.remove(0);
                self.say(format!("{name} #{n}: over <{}>", f.number));
            }
            _ => {}
        }
    }

    /// The person does something with what is shown.
    fn press(&mut self) {
        let s = lock(&self.bench.inside.shared.shown).clone();
        match self.dice.below(8) {
            0 | 1 if !s.engines.is_empty() => {
                let e = &s.engines[self.dice.below(s.engines.len())];
                if !e.answers {
                    return;
                }
                self.choose(&e.id);
            }
            2 => {
                let at = 10 + self.dice.below(10) as u8;
                self.say(format!("types {at}"));
                self.saved.entry(at).or_default();
                self.typed.insert(at);
                self.type_in(at);
            }
            3 | 4 => {
                if let View::Say {
                    offer: Some((id, _)),
                    ..
                } = &s.view
                {
                    self.choose(id);
                }
            }
            5 => {
                let lost: Vec<String> = s
                    .engines
                    .iter()
                    .filter(|e| !e.answers)
                    .map(|e| e.id.clone())
                    .collect();
                self.say(format!("forgets {} lost", lost.len()));
                for id in &lost {
                    self.forgotten(id);
                }
                self.bench.inside.act(Act::ForgetLost(lost));
                self.estranged = false;
            }
            _ => {}
        }
    }

    /// As [`Act::Address`], with no connection made.
    fn type_in(&mut self, at: u8) {
        let inside = &mut self.bench.inside;
        inside.typed.insert(addr(at));
        inside.answered = None;
        inside.choose(Chosen {
            id: None,
            row: addr(at),
            place: addr(at),
            name: String::new(),
        });
        (self.meant, self.meant_as) = (None, (at, String::new()));
    }

    fn choose(&mut self, id: &str) {
        let on = |e: &Eng| e.gone == 0 && e.seen.is_some() && e.row == id;
        let Some(n) = self.engines.iter().position(on) else {
            return;
        };
        let e = &self.engines[n];
        // As the app shows it, which may have happened to it since.
        let (name, at, _) = e.seen.clone().unwrap();
        let who = (e.aid, name.clone());
        let key = e.conn.and_then(|conn| self.keys.get(&conn).cloned());
        self.say(format!("chooses {name} #{n}"));
        self.saved.insert(at, Some(who));
        self.saved_as.extend(key.map(|key| (at, key)));
        (self.meant, self.meant_as) = (Some(n), (at, name));
        let had = self.rows();
        self.bench.inside.choose_id(id);
        self.replaced(had, at);
    }

    fn rows(&self) -> Vec<String> {
        self.bench.inside.rows.keys().cloned().collect()
    }

    /// What is taken at `at` puts the one that was there out of the list, and nobody else.
    fn replaced(&mut self, had: Vec<String>, at: u8) {
        let now = self.rows();
        for id in had.iter().filter(|id| !now.contains(id)) {
            for n in 0..self.engines.len() {
                let e = &self.engines[n];
                if e.row != *id || e.seen.is_none() {
                    continue;
                }
                if e.gone == 0 || e.seen.as_ref().is_some_and(|s| s.1 != at) {
                    self.wrong(format!("#{n} is put out by what is taken at {at}"));
                }
                let seen = self.engines[n].seen.take();
                seen.map(|(name, ..)| self.told.remove(&name));
            }
        }
    }

    /// What [`Inside::forget`] of row `id` does to what is saved.
    fn forgotten(&mut self, id: &str) {
        let rows = &self.bench.inside.rows;
        let Some(row) = rows.get(id) else { return };
        for w in &row.rows {
            let taken = |r: &Row| r.up() && r.rows.iter().any(|x| x.id == w.id);
            if !rows.values().any(taken) {
                let at = w.id[8..10].parse().unwrap();
                self.saved.remove(&at);
                self.saved_as.remove(&at);
            }
        }
        for e in self.engines.iter_mut().filter(|e| e.row == id) {
            if e.gone > 0 {
                let seen = e.seen.take();
                seen.map(|(name, ..)| self.told.remove(&name));
            }
        }
    }

    /// The connections that end and are made by now, and what [`Control::engines`] says.
    fn watched(&mut self) -> Vec<Watched> {
        let now = self.now();
        self.up.clear();
        let mut out = Vec::new();
        for n in 0..self.engines.len() {
            let e = &self.engines[n];
            let up = e.runs && self.network;
            // One connection to an address: the one before is noticed to be gone first.
            let mut others = self.engines.iter();
            let held = others.any(|o| o.conn.is_some() && o.at == e.at);
            if e.conn.is_some() && !up && now >= e.notice {
                self.engines[n].conn = None;
            } else if e.conn.is_none() && up && !held && now >= e.notice {
                self.conns += 1;
                let e = &mut self.engines[n];
                (e.conn, e.notice) = (Some(self.conns), now);
            }
            let e = &self.engines[n];
            let Some(conn) = e.conn else { continue };
            let mut w = up_at(e, conn);
            self.up.insert(conn);
            // Another than had the address first has a key, and a row, of its own.
            let (at, who) = (e.at, (e.aid, e.name.clone()));
            let same = |was: &(u8, String)| was.0 == who.0 && (who.0 != 0 || was.1 == who.1);
            let blank = matches!(self.saved.get(&at), Some(None));
            let key = match self.keys.get(&conn) {
                Some(key) => key.clone(),
                None if blank || self.first.get(&at).is_none_or(same) => addr(at),
                None if who.0 == 0 => format!("{}#n{}", addr(at), who.1),
                None => format!("{}#{}", addr(at), who.0),
            };
            self.keys.insert(conn, key.clone());
            let saved = self.saved_as.get(&at) == Some(&key);
            let chosen = self.saved.get(&at).cloned().flatten();
            w.own = blank || saved || chosen.as_ref().is_some_and(same);
            if key == addr(at) {
                self.first.insert(at, who.clone());
            }
            if w.own {
                self.saved.insert(at, Some(who));
                self.saved_as.insert(at, key.clone());
            }
            w.id = key;
            out.push(w);
        }
        for at in self.saved.keys() {
            let silent = self.silent(*at);
            if !out.iter().any(|w| w.id == silent.id) {
                out.push(silent);
            }
        }
        // In no order.
        for i in (1..out.len()).rev() {
            out.swap(i, self.dice.below(i + 1));
        }
        out
    }

    fn silent(&self, at: u8) -> Watched {
        let who = self.saved.get(&at).cloned().flatten();
        let (aid, name) = who.unwrap_or_default();
        let mut w = down(at, aid, &name);
        w.id = self.saved_as.get(&at).cloned().unwrap_or(w.id);
        w
    }

    fn step(&mut self) {
        self.bench.now += STEP;
        if self.dice.one_in(40) {
            self.happen();
        }
        if self.dice.one_in(80) {
            self.press();
        }
        if self.dice.one_in(if self.network { 400 } else { 20 }) {
            self.network = !self.network;
            self.off = !self.network && self.dice.one_in(3);
            self.say(format!("network {} off {}", self.network, self.off));
            let now = self.now();
            if self.network {
                self.network_back = now;
            }
            for n in 0..self.engines.len() {
                let lag = self.lag();
                self.engines[n].notice = now + if self.network { lag } else { lag.min(6_000) };
            }
        }
        if self._hung.is_none() && self.dice.one_in(700) {
            self.restart();
        }
        if self.dice.one_in(1_500) {
            let slept = 40_000 + self.dice.below(7_200) as u64 * 1_000;
            self.say(format!("sleeps {slept}"));
            self.bench.now += slept;
            self.woke = self.now();
            for _ in 0..self.dice.below(6) {
                self.happen();
            }
            // Every connection is made anew.
            for n in 0..self.engines.len() {
                let lag = self.lag();
                (self.engines[n].conn, self.engines[n].notice) = (None, self.bench.now + lag);
            }
        }
        let all = self.watched();
        let wall = crate::words::tests::NOW * 1_000 + self.now();
        let now = self.now();
        self.bench.inside.look_at(now, wall, !self.off, all, &[]);
        // One of many at one address may go, once it was told.
        for e in self.bench.inside.disk.held().newest(16) {
            if e.kind != EventKind::Dropped || e.at != wall {
                continue;
            }
            self.say(format!("DROPPED {}", e.name));
            for n in 0..self.engines.len() {
                let of = &self.engines[n];
                if of.row != e.engine || of.gone == 0 || of.seen.is_none() {
                    continue;
                }
                if !self.told_at.keys().any(|k| k.starts_with(&e.name)) {
                    self.wrong(format!("{} left the list untold", e.name));
                }
                self.engines[n].seen = None;
                self.told.remove(&e.name);
            }
        }
        self.true_now();
        self.hold();
    }

    /// The app is ended and started again: it knows what is saved, and which one was chosen.
    fn restart(&mut self) {
        self.say("the app starts again".into());
        self.bench.inside.disk.end();
        let mut bench = bench_in(self.bench.dir.clone());
        bench.now = self.now();
        std::mem::swap(&mut self.bench, &mut bench);
        bench.stays = true;
        for n in 0..self.engines.len() {
            let lag = self.lag();
            let e = &mut self.engines[n];
            (e.seen, e.row, e.conn, e.on) = (None, String::new(), None, None);
            e.notice = self.bench.now + lag;
            e.gone = self.bench.now;
            e.beside.clear();
        }
        self.typed.clear();
        self.told.clear();
        self.told_at.clear();
        self.back_at.clear();
        self.first_back = None;
        self.estranged = true;
    }

    /// Brings what the world knows of what the app saw up to date.
    fn true_now(&mut self) {
        let now = self.now();
        // 7. Each that was handed over is in the list, once.
        let shown = lock(&self.bench.inside.shared.shown).clone();
        let mut rows: BTreeMap<u64, String> = BTreeMap::new();
        for r in self.bench.inside.rows.values() {
            let said = shown.engines.iter().any(|e| e.id == r.id && e.answers);
            for w in r.rows.iter().filter(|w| w.up && said) {
                if rows.insert(w.conn, r.id.clone()).is_some() {
                    self.wrong(format!("connection {} is listed twice", w.conn));
                }
            }
        }
        if !rows.keys().eq(self.up.iter()) {
            self.wrong(format!(
                "answering are {:?}, listed as that {:?}",
                self.up, rows
            ));
        }
        let up: Vec<bool> = self
            .engines
            .iter()
            .map(|e| e.conn.is_some_and(|c| self.up.contains(&c)))
            .collect();
        for n in 0..self.engines.len() {
            let mut taken = None;
            if !up[n] {
                if self.engines[n].gone == 0 {
                    self.engines[n].gone = now;
                }
                let name = self.engines[n].seen.as_ref().map(|s| s.0.clone());
                self.not_up.extend(name.map(|name| (name, now)));
                continue;
            }
            for m in 0..self.engines.len() {
                let (a, b) = (&self.engines[n], &self.engines[m]);
                if m != n && up[m] && a.aid != 0 && a.aid == b.aid && a.name == b.name {
                    self.engines[n].beside.insert(m);
                }
            }
            let twins = !self.engines[n].beside.is_empty();
            let e = &mut self.engines[n];
            let first = e.seen.is_none();
            let is = (e.name.clone(), e.at, if e.says { e.number } else { 0 });
            let on = e.on == e.conn;
            // Whether the app can know that this is the one of before.
            if let Some(was) = e.seen.replace(is.clone()) {
                let number = is.2 != 0 && is.2 == was.2;
                let place = is.1 == was.1 && is.0 == was.0;
                let moved = is.0 == was.0 && e.aid != 0 && !twins;
                if !(number || place || moved || on) {
                    self.estranged = true;
                    // Its old name stays in the list, and may be told of.
                    self.blurred.insert(was.0);
                }
                // A clone may sit in its row by now.
                self.estranged |= twins && !on;
            }
            if e.gone > 0 {
                e.came = now;
            }
            (e.gone, e.on) = (0, e.conn);
            let row = &rows[&e.conn.unwrap()];
            // What stood before it was in the list is shown, not told.
            let anew = first || e.row != *row;
            if anew {
                self.alerts.retain(|_, r| r.engine != n);
            }
            for f in &e.failed {
                self.alerts.entry(f.number).or_insert(Raised {
                    engine: n,
                    born: now,
                    since: now,
                    told: anew,
                    read: false,
                });
            }
            if e.row != *row {
                if !e.row.is_empty() {
                    self.blurred.insert(e.name.clone());
                }
                // Listed anew: another to the app.
                self.told.remove(&e.name);
                e.row.clone_from(row);
            }
            if !on {
                taken = Some((n, e.row.clone()));
            }
            // Taken for one that is silent: only for one that nobody can tell it from.
            let Some((n, row)) = taken else { continue };
            for m in 0..self.engines.len() {
                let (e, o) = (&self.engines[n], &self.engines[m]);
                let Some((name, at, number)) = o.seen.clone().filter(|_| m != n && o.row == row)
                else {
                    continue;
                };
                let alike = e.aid == o.aid && (e.aid != 0 || e.at == at) && e.name == name;
                let one = e.aid == o.aid && e.says && number == e.number;
                if o.gone == 0 && o.conn.is_some() || !(alike || one) {
                    self.wrong(format!("#{n} is taken for #{m}"));
                }
                (self.engines[m].seen, self.engines[m].row) = (None, String::new());
            }
        }
        // All gone, and one is back.
        if !up.iter().any(|u| *u) {
            self.first_back = None;
        } else if self.first_back.is_none() {
            self.first_back = Some(now);
        }
    }

    fn wrong(&self, what: String) -> ! {
        let from = self.log.len().saturating_sub(90);
        let shown = lock(&self.bench.inside.shared.shown).clone();
        let mut engines = String::new();
        for (n, e) in self.engines.iter().enumerate() {
            engines.push_str(&format!(
                "#{n} {} id {} at {} runs {} conn {:?} seen {:?} gone {} row {}\n",
                e.name, e.aid, e.at, e.runs, e.conn, e.seen, e.gone, e.row
            ));
        }
        let mut list = String::new();
        for e in &shown.engines {
            list.push_str(&format!("{} | {} | {}\n", e.id, e.name, e.state));
        }
        panic!(
            "{what}\nat {} in {:?}\n{}\n{engines}saved {:?} meant {:?} {:?}\n{} | {}\n{list}{:?}",
            self.now(),
            self.bench.dir.file_name(),
            self.log[from..].join("\n"),
            self.saved,
            self.meant,
            self.meant_as,
            shown.title,
            shown.summary,
            shown.view,
        );
    }

    /// Holds the app to the six.
    fn hold(&mut self) {
        let now = self.now();
        let shown = lock(&self.bench.inside.shared.shown).clone();
        let notices = std::mem::take(&mut *lock(&self.bench.inside.shared.notices));
        for n in notices {
            self.say(format!("TOLD {} / {}", n.title, n.body));
            self.told_of(&n);
        }
        // 8. Alerts.
        for n in 0..self.engines.len() {
            let e = &self.engines[n];
            let stands: Vec<u64> = e.failed.iter().map(|f| f.number).collect();
            let answers = e.gone == 0 && e.seen.is_some();
            self.alerts
                .retain(|number, r| r.engine != n || stands.contains(number));
            for (number, r) in self.alerts.iter_mut().filter(|(_, r)| r.engine == n) {
                r.since = match answers {
                    true => r.since.max(self.woke),
                    false => now,
                };
                if !r.told && now - r.since > IN_TIME {
                    let what = format!("alert <{number}> of #{n} is not told");
                    self.wrong(what);
                }
            }
        }
        // 1. The window.
        let page = self.bench.inside.page.clone();
        if let Some((row, conn)) = &page {
            let on = self.engines.iter().position(|e| e.conn == Some(*conn));
            let Some(n) = on else {
                self.wrong(format!("the window is on {row}, where nobody is"));
            };
            let e = &self.engines[n];
            let (at, name) = self.meant_as.clone();
            let alike = |m: usize| {
                let of = &self.engines[m];
                of.aid == e.aid && at == e.at && name == e.name
            };
            let right = match self.meant {
                Some(m) => m == n || alike(m),
                // Typed: whoever answers there.
                None => e.at == at,
            };
            if !right {
                self.wrong(format!("the window is on #{n}, meant is {:?}", self.meant));
            }
            self.meant_as = (e.at, e.name.clone());
            self.meant = Some(n);
        } else if let Some(m) = self.meant {
            // 2. It is back as it was.
            let e = &self.engines[m];
            let there = (e.at, e.name.clone()) == self.meant_as;
            let answers = e.gone == 0 && e.seen.is_some();
            let chosen = self.bench.inside.chosen.is_some();
            if chosen && there && answers {
                self.wrong(format!("the engine chosen, #{m}, is back and not shown"));
            }
        }
        // A person let go of the one chosen.
        if self.bench.inside.chosen.is_none() {
            (self.meant, self.meant_as) = (None, (0, String::new()));
        }
        // 3. All well.
        let well = !shown.problem;
        if well != (shown.summary.ends_with("well") || shown.engines.is_empty()) {
            self.wrong("the summary and the icon do not agree".into());
        }
        for (n, e) in self.engines.iter().enumerate() {
            let Some((name, at, _)) = &e.seen else {
                continue;
            };
            if e.gone == 0 {
                continue;
            }
            // Another that nobody can tell from it answers: at its address, or, if the two never
            // answered at once, anywhere.
            let taken = self.engines.iter().enumerate().any(|(m, o)| {
                let alike = o.gone == 0 && o.aid == e.aid && o.name == *name && m != n;
                let row = o.row == e.row;
                alike && (o.at == *at || row || e.aid != 0 && !e.beside.contains(&m))
            });
            if taken {
                continue;
            }
            if well {
                self.wrong(format!("all well, and #{n} {name} is gone"));
            }
            // 5. Told by name, in time.
            let since = [e.gone, self.woke, self.network_back];
            let since = since.into_iter().chain(self.first_back).max().unwrap();
            // By its name, or with its address where two have it.
            let apart = words::name_apart(name, &addr(*at));
            let of = |all: &BTreeMap<String, u64>| {
                let alone = all.get(name).copied();
                alone.max(all.get(&apart).copied())
            };
            let back = of(&self.back_at).unwrap_or(0);
            let told = of(&self.told_at).is_some_and(|at| at >= e.gone.min(back))
                || !self.blurred.contains(name) && self.told.get(name) == Some(&true);
            let some_up = self.first_back.is_some();
            if self.network && some_up && !told && now - since > IN_TIME {
                self.wrong(format!(
                    "#{n} {name} is gone for {} ms, untold",
                    now - e.gone
                ));
            }
        }
        // 4. A problem only when there is one.
        let all_up = self.engines.iter().all(|e| e.seen.is_none() || e.gone == 0);
        let ill = |e: &Eng| e.gone == 0 && e.seen.is_some() && !e.failed.is_empty();
        if well && self.engines.iter().any(ill) {
            self.wrong("all well, and an alert stands".into());
        }
        let ill = self.engines.iter().any(ill);
        let ids = self.engines.iter().filter(|e| e.gone == 0 && e.aid != 0);
        let ids: Vec<u8> = ids.map(|e| e.aid).collect();
        let distinct = ids.iter().collect::<BTreeSet<_>>().len() == ids.len();
        let waits = self.saved.keys().any(|at| {
            let there = |e: &Eng| e.gone == 0 && e.at == *at && e.seen.is_some();
            !self.engines.iter().any(there)
        });
        if all_up && distinct && !waits && !ill && !self.estranged && shown.problem {
            self.wrong("a problem, and there is none".into());
        }
    }

    /// 6. What a notice says is so, and new.
    fn told_of(&mut self, n: &Notice) {
        let now = self.now();
        let names: BTreeSet<String> = self
            .engines
            .iter()
            .flat_map(|e| {
                let seen = e.seen.as_ref().map(|s| s.0.clone());
                seen.into_iter().chain([e.name.clone()])
            })
            .chain(self.told.keys().cloned())
            .collect();
        let whole = format!("{}, {}", n.title, n.body);
        if n.title.contains("attention") {
            self.told_alerts(&whole);
            return;
        }
        let said = |name: &String| whole.contains(name.as_str());
        // As it is said: alone, or with an address.
        let keys = |name: &String| {
            let apart = (10..20).map(|at| words::name_apart(name, &addr(at)));
            let mut keys: Vec<(String, u64)> = apart
                .filter(|a| whole.contains(a.as_str()))
                .map(|a| (a, now))
                .collect();
            if whole.matches(name.as_str()).count() > keys.len() {
                keys.push((name.clone(), now));
            }
            keys
        };
        let lost = n.title.contains("not answer");
        let back = n.title.contains("back");
        // More than three are not all named: they are in the list.
        let more = n.body.contains(" more");
        for name in &names {
            // With an address: two are listed by this name.
            if keys(name).iter().any(|(key, _)| key != name) {
                self.blurred.insert(name.clone());
            }
            let single = !self.blurred.contains(name);
            if lost && said(name) {
                if single && self.told.get(name) == Some(&true) {
                    self.wrong(format!("the loss of {name} is told twice"));
                }
                let last = self.not_up.get(name).copied().unwrap_or(0);
                if single && now - last > IN_TIME {
                    self.wrong(format!("{name} is told as lost and answers"));
                }
                let of = self.engines.iter().filter(|e| e.gone > 0);
                let gone = of.filter(|e| e.seen.as_ref().is_some_and(|s| s.0 == *name));
                let since = gone
                    .map(|e| e.gone.max(self.woke).max(self.network_back))
                    .max();
                let late = since.map_or(0, |at| now - at);
                if single && late > 40_000 {
                    self.say(format!("LATE {name} after {late}"));
                }
                self.slowest = self.slowest.max(late * u64::from(single));
                self.told.insert(name.clone(), true);
                self.told_at.extend(keys(name));
                if more && !single {
                    // The other of that name may be among them.
                    self.told_at.insert(name.clone(), now);
                }
            } else if back && said(name) {
                self.told.insert(name.clone(), false);
                self.back_at.extend(keys(name));
            } else if more && lost {
                self.told_at.insert(name.clone(), now);
            } else if more && back {
                self.told.remove(name);
                // One that is only just back is not among them yet, nor one that is gone again.
                let back = |e: &Eng| e.gone == 0 && now - e.came >= crate::watch::BACK_AFTER;
                let mut of = self.engines.iter().filter(|e| e.name == *name).peekable();
                if of.peek().is_some() && of.all(back) {
                    self.back_at.insert(name.clone(), now);
                }
            }
        }
    }
}

impl World {
    /// Each engine it names, or may be among "more": what stands on it is told.
    fn told_alerts(&mut self, whole: &str) {
        let now = self.now();
        let mut twice = None;
        for (number, r) in &mut self.alerts {
            let e = &self.engines[r.engine];
            let names = [Some(&e.name), e.seen.as_ref().map(|s| &s.0)];
            let named = names
                .into_iter()
                .flatten()
                .any(|name| whole.contains(name.as_str()));
            let young = now - r.born < crate::watch::ATTENTION_AFTER;
            if whole.contains(&format!("<{number}>")) && std::mem::replace(&mut r.read, true) {
                twice = Some(*number);
            }
            if (named || whole.contains(" more")) && !young && !r.told {
                r.told = true;
                let since = r.since.max(self.woke);
                self.slowest_alert = self.slowest_alert.max(now - since);
            }
        }
        if let Some(number) = twice {
            self.wrong(format!("alert <{number}> is told twice"));
        }
    }
}

/// What an engine that answers says of itself.
fn up_at(e: &Eng, conn: u64) -> Watched {
    let number = if e.says { e.number } else { 0 };
    let mut w = up(e.at, e.aid, &e.name, conn, number);
    w.failed.clone_from(&e.failed);
    w.attention = !e.failed.is_empty();
    w
}

#[test]
fn whatever_happens_the_person_is_told_what_is_true() {
    let number = |var: &str| -> Option<u64> { std::env::var(var).ok()?.parse().ok() };
    let one = number("ANYWAY_SEED");
    let seeds = match one {
        Some(seed) => seed..seed + 1,
        None => 0..number("ANYWAY_RANDOM").unwrap_or(100),
    };
    let both = |a: (u64, u64), b: (u64, u64)| (a.0.max(b.0), a.1.max(b.1));
    let next = std::sync::atomic::AtomicU64::new(seeds.start);
    let (mut slowest, mut bad) = ((0, 0), Vec::new());
    std::thread::scope(|scope| {
        let run = || {
            let (mut slowest, mut bad) = ((0, 0), Vec::new());
            loop {
                let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if seed >= seeds.end {
                    return (slowest, bad);
                }
                let all = std::panic::AssertUnwindSafe(|| {
                    let mut w = World::new(seed, one.is_some());
                    for _ in 0..7_200 {
                        w.step();
                    }
                    (w.slowest, w.slowest_alert)
                });
                match std::panic::catch_unwind(all) {
                    Ok(took) => slowest = both(slowest, took),
                    Err(_) => bad.push(seed),
                }
            }
        };
        let threads: Vec<_> = (0..4).map(|_| scope.spawn(run)).collect();
        for t in threads {
            let (took, seeds) = t.join().unwrap();
            slowest = both(slowest, took);
            bad.extend(seeds);
        }
    });
    println!("an hour for each seed; the slowest loss and alert told after {slowest:?} ms");
    bad.sort_unstable();
    assert_eq!(bad, [0; 0], "seeds");
}
