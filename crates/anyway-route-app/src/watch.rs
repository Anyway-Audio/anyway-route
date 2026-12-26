// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What is told of the engines watched, and when: one set of rules for every app. Pure: it is
//! given the time and what is seen, and gives back what goes into the history and which
//! notifications are due. No network, no clock, no thread.
//!
//! **Told are three things:** an engine does not answer (lost), it answers again (back), and
//! something on it has failed (attention: an alert of the level "fail", not acknowledged). A
//! warning is shown in the app and not told.
//!
//! **What keeps it from being a flood:**
//!
//! 1. *A moment is waited.* Lost is told [`LOST_AFTER`] after the connection went, attention
//!    [`ATTENTION_AFTER`] after it was raised: what is over by then is in the history only.
//! 2. *One for many.* What falls due within [`GROUP`] is one notification a kind: a switch that
//!    goes takes 20 engines with it and is told once.
//! 3. *An engine that comes and goes* ([`UNSTEADY_DROPS`] times in [`UNSTEADY_IN`]) is told once
//!    as such, then again when it is steady or has been gone for [`GONE_AFTER`].
//! 4. *The same alert* of one engine, about the same thing, is not told again within
//!    [`SAME_AGAIN`]. An alert is known by its number: two that read alike are two, and one
//!    whose text changes is one, told with the text it has then. One a person acknowledged is
//!    not told, and not said to be over before it is.
//! 5. *All engines gone within [`AT_ONCE`]* (two at least; those that did not answer before that
//!    count for nothing) is one sentence about this computer's connection. Its interfaces seldom
//!    tell: a virtual one stays up when the cable is pulled. Where they do, that is said. Such a
//!    loss is not held against an engine as coming and going. **It names nobody, so whoever stays
//!    gone when others are back is told by name:** once one has answered for [`AFTER_ALL`], or
//!    [`AFTER_ALL_MOST`] after the first was back, if they come and go.
//! 6. *Quiet* ([`Watch::quiet`]) for [`QUIET`] after the computer woke or found its network
//!    again: engines have the time to answer again (a try every 10 s at most, once the network
//!    is there); those that have not are then told together. It is for them only: an engine
//!    that has answered since is told of in the normal time. There is none after the start of
//!    the app, since one that has not answered yet cannot be lost.
//! 7. *A budget* of [`BUDGET`] at once and one more every [`REFILL`], whatever happens: past it
//!    what is due waits, and is told in one.
//!
//! What has failed on an engine before it is first seen is shown and goes into the history; it is
//! not told, at no start of the app.
//!
//! **How long it takes** until a loss is told, from the moment the engine goes: when it ends or is
//! killed its connection closes at once, and it is told after [`LOST_AFTER`] and [`GROUP`], 3.5 s
//! and a look (4 s). When a cable is pulled nothing says so, and the silence is noticed after
//! three keep-alives (the desktop's: 6 s), so 9 to 10 s. With the budget used up, or at an engine
//! that comes and goes, longer.
//!
//! **An engine that is connected and does not answer** ([`Seen::silent`]) is lost as any other:
//! told by the same rules. Its line in the history says which it was, and is written once it has
//! lasted [`LOST_AFTER`]; that its connection goes too, later, adds none. While there is one,
//! not all are gone at once: this computer's connection holds.
//!
//! An engine that is back before its loss was told takes the loss with it: neither is told.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::history::{Event, EventKind};
use crate::words;

/// All in ms.
pub const LOST_AFTER: u64 = 1_500;
pub const ATTENTION_AFTER: u64 = 3_000;
pub const GROUP: u64 = 2_000;
/// Back is told once it answered for this long.
pub const BACK_AFTER: u64 = 3_000;
/// One that is back waits this long at most for others that come back after it.
pub const BACK_MOST: u64 = 10_000;
pub const UNSTEADY_DROPS: usize = 3;
pub const UNSTEADY_IN: u64 = 600_000;
/// An unsteady engine is steady again after answering this long.
pub const STEADY_AFTER: u64 = 600_000;
/// An unsteady engine that does not answer for this long is gone, and told so.
pub const GONE_AFTER: u64 = 60_000;
pub const SAME_AGAIN: u64 = 600_000;
/// After a wake.
pub const QUIET: u64 = 30_000;
pub const BUDGET: i64 = 5;
pub const REFILL: u64 = 15_000;
/// All engines that go within this are gone for one reason, this computer's likely.
pub const AT_ONCE: u64 = 10_000;
/// After all were gone, one that answers this long shows that those that do not are gone
/// themselves: an engine is tried every 10 s at most.
pub const AFTER_ALL: u64 = 20_000;
/// The same, where none answers that long.
pub const AFTER_ALL_MOST: u64 = 60_000;
/// The most alerts of one engine kept in mind.
const PROBLEMS_MOST: usize = 64;

/// One notification, to be shown as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

/// An engine as it is seen now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub id: String,
    pub name: String,
    /// It answers.
    pub up: bool,
    /// It does not, though it is connected.
    pub silent: bool,
    /// What has failed on it.
    pub failed: Vec<Failed>,
    /// It may be one that is listed already, at another address: the two going together are not
    /// all engines going at once.
    pub again: bool,
}

/// An alert of an engine, of the level "fail".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Failed {
    /// Its number: another each time one is raised.
    pub number: u64,
    /// What kind it is and what it is about: the same for each that is raised of it.
    pub subject: String,
    /// The engine's words, with the name of what it is about.
    pub text: String,
    /// A person has acknowledged it.
    pub acknowledged: bool,
}

#[derive(Debug, Default)]
struct Problem {
    since: u64,
    /// As it reads now.
    text: String,
    /// In the history, and told.
    noted: bool,
}

/// An alert's number and subject: an engine that starts again counts anew.
type Key = (u64, String);

#[derive(Debug, Default)]
struct One {
    name: String,
    up: bool,
    /// [`Seen::silent`].
    silent: bool,
    /// Since when it answers, or does not.
    since: u64,
    /// Since when it answered last.
    came: u64,
    /// The person was told that it is lost, and not yet that it is back.
    told_lost: bool,
    /// The name that was told by.
    told_name: String,
    /// That is all the person was told: that every engine is gone, and no name.
    unnamed: bool,
    /// [`Seen::again`].
    again: bool,
    drops: VecDeque<u64>,
    unsteady: bool,
    /// The loss it is in was this computer's, and is not counted.
    excused: bool,
    /// Losses counted since it is unsteady.
    counted: usize,
    /// It has not answered since the start: it cannot be lost, nor come back.
    never: bool,
    /// Its loss is in the history.
    lost_noted: bool,
    problems: BTreeMap<Key, Problem>,
    /// When each subject was told last.
    told: BTreeMap<String, u64>,
}

impl One {
    /// What failed before it was first seen: as if it had been told.
    fn known(&mut self, now: u64, failed: &[Failed]) {
        for f in failed.iter().take(PROBLEMS_MOST) {
            let p = Problem {
                since: now,
                text: f.text.clone(),
                noted: true,
            };
            self.problems.insert((f.number, f.subject.clone()), p);
            self.told.insert(f.subject.clone(), now);
        }
    }
}

/// What waits to be told.
#[derive(Debug, Default)]
struct Due {
    /// Since when the first waits.
    since: Option<u64>,
    /// Engine id, and how long it had not answered.
    back: BTreeMap<String, u64>,
    lost: BTreeMap<String, ()>,
    unsteady: BTreeMap<String, ()>,
    steady: BTreeMap<String, ()>,
    attention: BTreeMap<String, Vec<Key>>,
    network: Option<bool>,
}

impl Due {
    fn is_empty(&self) -> bool {
        self.back.is_empty()
            && self.lost.is_empty()
            && self.unsteady.is_empty()
            && self.steady.is_empty()
            && self.attention.is_empty()
            && self.network.is_none()
    }

    fn forget(&mut self, id: &str) {
        self.back.remove(id);
        self.lost.remove(id);
        self.unsteady.remove(id);
        self.steady.remove(id);
        self.attention.remove(id);
    }
}

/// All engines gone at once ([`Watch::all_at_once`]).
struct All {
    ids: BTreeSet<String>,
    /// How many that is.
    n: usize,
    /// Others had not answered before that.
    before: bool,
}

/// The engines watched.
#[derive(Debug)]
pub struct Watch {
    engines: BTreeMap<String, One>,
    due: Due,
    /// It was told that all are gone, and none has answered since.
    told_all: bool,
    /// When the first was back after that, while some are left to be named.
    after_all: Option<u64>,
    /// Quiet from when until when, for what has not answered since.
    quiet_from: u64,
    quiet_until: u64,
    /// This computer's network is gone since.
    no_network: Option<u64>,
    told_no_network: bool,
    /// Below zero after more were told at once than it had: they are made up for first.
    budget: i64,
    refilled: u64,
}

impl Watch {
    /// Nothing seen yet, at `now` (ms, any clock that only goes on).
    pub fn new(now: u64) -> Watch {
        Watch {
            engines: BTreeMap::new(),
            due: Due::default(),
            told_all: false,
            after_all: None,
            quiet_from: now,
            quiet_until: now,
            no_network: None,
            told_no_network: false,
            budget: BUDGET,
            refilled: now,
        }
    }

    /// The computer woke, or nothing was watched for another reason, until `now`.
    pub fn quiet(&mut self, now: u64) {
        (self.quiet_from, self.quiet_until) = (now, now + QUIET);
    }

    /// Since when engine `id` answers or does not, as [`Watch::look`] was told.
    pub fn since(&self, id: &str) -> Option<u64> {
        self.engines.get(id).map(|o| o.since)
    }

    /// Whether engine `id` is lost and the person was not told yet: not to be left out of what
    /// [`Watch::look`] is given.
    pub fn untold(&self, id: &str) -> bool {
        let waits = |o: &One| !o.up && !o.never && !o.told_lost;
        self.due.lost.contains_key(id) || self.engines.get(id).is_some_and(waits)
    }

    /// Something waits for its time: look again soon, though nothing changes.
    pub fn busy(&self) -> bool {
        !self.due.is_empty()
            || self.no_network.is_some()
            || self.after_all.is_some()
            || self
                .engines
                .values()
                .any(|o| o.unsteady || !o.up && !o.told_lost && !o.never || o.up && o.told_lost)
    }

    /// What is seen at `now` (`wall`: the same in ms since 1970, for the history), every engine
    /// watched; `network`: this computer is on a network. One not in `seen` is not watched any
    /// more, and nothing is told of it.
    pub fn look(
        &mut self,
        now: u64,
        wall: u64,
        network: bool,
        seen: &[Seen],
    ) -> (Vec<Event>, Vec<Notice>) {
        let mut events = Vec::new();
        self.network(now, wall, network, &mut events);
        let mut kept: BTreeSet<&str> = BTreeSet::new();
        for s in seen {
            kept.insert(&s.id);
            self.one(now, wall, s, &mut events);
        }
        if self.engines.len() > kept.len() {
            let gone: Vec<String> = self
                .engines
                .keys()
                .filter(|id| !kept.contains(id.as_str()))
                .cloned()
                .collect();
            for id in gone {
                self.engines.remove(&id);
                self.due.forget(&id);
            }
        }
        self.name_who_stays_gone(now);
        let all = self.all_at_once(now);
        let notices = self.tell(now, wall, all, &mut events);
        (events, notices)
    }

    fn network(&mut self, now: u64, wall: u64, there: bool, events: &mut Vec<Event>) {
        match (there, self.no_network) {
            (false, None) => self.no_network = Some(now),
            (false, Some(since)) => {
                if !self.told_no_network && now - since >= LOST_AFTER && now >= self.quiet_until {
                    self.told_no_network = true;
                    self.due.network = Some(false);
                }
            }
            (true, Some(since)) => {
                self.no_network = None;
                self.quiet(now);
                if now - since >= LOST_AFTER {
                    events.push(Event {
                        at: wall,
                        from: wall.saturating_sub(now - since),
                        kind: EventKind::Gap,
                        engine: String::new(),
                        name: String::new(),
                        text: words::GAP_NETWORK.to_string(),
                    });
                }
                if std::mem::take(&mut self.told_no_network) {
                    let untold = self.due.network.take().is_some();
                    self.due.network = (!untold).then_some(true);
                }
            }
            (true, None) => {}
        }
    }

    fn one(&mut self, now: u64, wall: u64, s: &Seen, events: &mut Vec<Event>) {
        let off = self.no_network.is_some();
        let (from, until) = (self.quiet_from, self.quiet_until);
        let mut note = |kind, text: String| {
            events.push(Event {
                at: wall,
                from: 0,
                kind,
                engine: s.id.clone(),
                name: s.name.clone(),
                text,
            });
        };
        let Some(o) = self.engines.get_mut(&s.id) else {
            if s.up {
                note(EventKind::Found, String::new());
            }
            for f in s.failed.iter().take(PROBLEMS_MOST) {
                note(EventKind::Attention, f.text.clone());
            }
            let mut one = One {
                name: s.name.clone(),
                up: s.up,
                silent: s.silent,
                since: now,
                came: now,
                never: !s.up,
                again: s.again,
                ..One::default()
            };
            one.known(now, &s.failed);
            self.engines.insert(s.id.clone(), one);
            return;
        };
        o.name.clone_from(&s.name);
        (o.again, o.silent) = (s.again, s.silent);
        while o.drops.front().is_some_and(|at| now - at > UNSTEADY_IN) {
            o.drops.pop_front();
        }
        // Judged a moment after the loss: by then it is known whether all others went too.
        let judged = o.drops.back().is_some_and(|at| now - at >= LOST_AFTER);
        if judged && !o.unsteady && o.drops.len() >= UNSTEADY_DROPS {
            (o.unsteady, o.counted) = (true, 0);
            self.due.lost.remove(&s.id);
            self.due.unsteady.insert(s.id.clone(), ());
            note(EventKind::Unsteady, String::new());
        }
        match (o.up, s.up) {
            (true, false) => {
                (o.up, o.since, o.lost_noted) = (false, now, false);
                // Told as lost by another name, and gone again before it was said to be back: that
                // it is this one nobody was told.
                if o.told_lost && !o.unnamed && o.told_name != o.name {
                    o.told_lost = false;
                }
                // Going as the computer wakes is not the engine's doing.
                o.excused = now < until;
                self.due.back.remove(&s.id);
                if !off {
                    if !o.excused {
                        o.drops.push_back(now);
                    }
                    if o.unsteady {
                        o.counted += 1;
                    } else if !s.silent {
                        o.lost_noted = true;
                        note(EventKind::Lost, String::new());
                    }
                }
            }
            (false, true) => {
                let away = now - o.since;
                (o.up, o.since, o.came) = (true, now, now);
                // Not told of its loss yet: neither is told.
                if self.due.lost.remove(&s.id).is_some() && !o.unnamed {
                    o.told_lost = false;
                }
                if o.told_lost {
                    self.due.back.insert(s.id.clone(), away);
                }
                if std::mem::take(&mut o.never) {
                    // What was wrong with it before the app looked is shown, not told.
                    note(EventKind::Found, String::new());
                    o.known(now, &s.failed);
                    for f in s.failed.iter().take(PROBLEMS_MOST) {
                        note(EventKind::Attention, f.text.clone());
                    }
                } else if o.lost_noted {
                    note(EventKind::Back, format!("after {}", words::long(away)));
                }
            }
            (false, false) => {
                let quiet = now < until && o.came <= from;
                let after = if o.unsteady { GONE_AFTER } else { LOST_AFTER };
                if !o.told_lost && !o.never && !off && !quiet && now - o.since >= after {
                    o.told_lost = true;
                    self.due.unsteady.remove(&s.id);
                    self.due.lost.insert(s.id.clone(), ());
                    if !std::mem::replace(&mut o.lost_noted, true) {
                        let silent = s.silent.then_some(EventKind::Silent);
                        note(silent.unwrap_or(EventKind::Lost), String::new());
                    }
                }
            }
            (true, true) => {
                if o.unsteady && now - o.since >= STEADY_AFTER {
                    o.unsteady = false;
                    o.drops.clear();
                    let more = std::mem::take(&mut o.counted);
                    note(
                        EventKind::Steady,
                        format!("it was lost {more} times more in between"),
                    );
                    self.due.steady.insert(s.id.clone(), ());
                }
            }
        }
        if !s.up {
            // What its alerts are now is not known.
            return;
        }
        let waits = self.due.attention.entry(s.id.clone()).or_default();
        let there = |key: &Key| {
            s.failed
                .iter()
                .any(|f| (f.number, &f.subject) == (key.0, &key.1))
        };
        o.problems.retain(|key, p| {
            let stays = there(key);
            if !stays {
                waits.retain(|k| k != key);
                if p.noted {
                    note(EventKind::Settled, std::mem::take(&mut p.text));
                }
            }
            stays
        });
        o.told.retain(|_, at| now - *at < SAME_AGAIN);
        for f in &s.failed {
            let key = (f.number, f.subject.clone());
            if !o.problems.contains_key(&key) && o.problems.len() >= PROBLEMS_MOST {
                continue;
            }
            let p = o.problems.entry(key.clone()).or_insert_with(|| Problem {
                since: now,
                ..Problem::default()
            });
            p.text.clone_from(&f.text);
            if f.acknowledged {
                waits.retain(|k| *k != key);
                continue;
            }
            let young = now - p.since < ATTENTION_AFTER;
            if young || p.noted || o.told.contains_key(&f.subject) {
                continue;
            }
            p.noted = true;
            o.told.insert(f.subject.clone(), now);
            note(EventKind::Attention, f.text.clone());
            waits.push(key);
        }
        self.due.attention.retain(|_, waits| !waits.is_empty());
    }

    /// All were gone, which was told with no name, and some answer again: those that do not, once
    /// it is time ([`AFTER_ALL`]), are to be told by theirs.
    fn name_who_stays_gone(&mut self, now: u64) {
        let known = || self.engines.values().filter(|o| !o.never);
        let Some(longest) = known().filter(|o| o.up).map(|o| now - o.since).max() else {
            return;
        };
        self.told_all = false;
        if !known().any(|o| o.unnamed && !o.up) {
            self.after_all = None;
            return;
        }
        let first = *self.after_all.get_or_insert(now);
        let time = longest >= AFTER_ALL || now - first >= AFTER_ALL_MOST;
        if !time || now < self.quiet_until {
            return;
        }
        for (id, o) in &self.engines {
            if o.unnamed && !o.up && now - o.since >= LOST_AFTER {
                self.due.lost.insert(id.clone(), ());
            }
        }
    }

    /// The engines that answered until just now, when that is more than one and all are gone,
    /// within [`AT_ONCE`] of the last. None of them is said to come and go for it.
    fn all_at_once(&mut self, now: u64) -> Option<All> {
        let known = || self.engines.iter().filter(|(_, o)| !o.never);
        // One that is connected, though it does not answer: this computer's connection holds.
        if known().any(|(_, o)| o.up || o.silent) {
            return None;
        }
        let last = known().map(|(_, o)| o.since).max()?;
        let just = || known().filter(|(_, o)| last - o.since <= AT_ONCE);
        let n = just().filter(|(_, o)| !o.again).count();
        if n < 2 {
            return None;
        }
        let ids: BTreeSet<String> = just().map(|(id, _)| id.clone()).collect();
        let before = ids.len() < known().count();
        for id in &ids {
            let Some(o) = self.engines.get_mut(id) else {
                continue;
            };
            if std::mem::replace(&mut o.excused, true) {
                continue;
            }
            o.drops.pop_back();
            let just = now - o.since < AT_ONCE;
            if o.unsteady && just && self.due.unsteady.remove(id).is_some() {
                o.unsteady = false;
            }
        }
        Some(All { ids, n, before })
    }

    /// What is due now, grouped, within the budget.
    fn tell(
        &mut self,
        now: u64,
        wall: u64,
        all: Option<All>,
        events: &mut Vec<Event>,
    ) -> Vec<Notice> {
        let more = (now - self.refilled) / REFILL;
        self.refilled += more * REFILL;
        self.budget = self.budget.saturating_add_unsigned(more).min(BUDGET);
        // Back is told of what stays, and of all together: while another is only just back, a
        // little longer.
        let up = |id: &String| self.engines.get(id).map_or(0, |o| now - o.since);
        let first = self.due.back.keys().map(up).max().unwrap_or(0);
        let settling = |id: &String| up(id) < BACK_AFTER;
        let more_come = first < BACK_MOST && self.due.back.keys().any(settling);
        if self.due.is_empty() {
            self.due.since = None;
            return Vec::new();
        }
        let since = *self.due.since.get_or_insert(now);
        if now - since < GROUP || self.budget <= 0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut lost = std::mem::take(&mut self.due.lost);
        let (mut all_gone, mut unnamed) = (None, BTreeMap::new());
        if let Some(all) = all {
            (unnamed, lost) = lost.into_iter().partition(|(id, _)| all.ids.contains(id));
            // One whose time came later than the others' is among those told of already.
            if !unnamed.is_empty() && !std::mem::replace(&mut self.told_all, true) {
                all_gone = Some(words::all_gone(all.n, all.before));
            }
        }
        let name = |id: &String| {
            let o = self.engines.get(id);
            o.map(|o| words::name(&o.name)).unwrap_or_default()
        };
        let names = |ids: &mut dyn Iterator<Item = &String>| -> Vec<String> {
            let mut names: Vec<String> = ids.map(name).collect();
            names.sort();
            names
        };
        let mut say = |title: String, body: String| out.push(Notice { title, body });
        match self.due.network.take() {
            Some(false) => say(
                "This computer is off the network".into(),
                "No engine can be watched until it is back.".into(),
            ),
            Some(true) => say(
                "This computer is on the network again".into(),
                "The engines are watched again.".into(),
            ),
            None => {}
        }
        if let Some(said) = all_gone {
            events.push(Event {
                at: wall,
                from: 0,
                kind: EventKind::AllLost,
                engine: String::new(),
                name: String::new(),
                text: said.clone(),
            });
            say(words::ALL_GONE.to_string(), said);
        }
        match names(&mut lost.keys()).as_slice() {
            [] => {}
            [one] => say(
                format!("{one} does not answer"),
                words::SOUND_UNKNOWN.to_string(),
            ),
            many => say(
                format!("{} do not answer", words::engines(many.len())),
                words::names(many),
            ),
        }
        let unsteady = std::mem::take(&mut self.due.unsteady);
        match names(&mut unsteady.keys()).as_slice() {
            [] => {}
            [one] => say(
                format!("{one} comes and goes"),
                format!(
                    "{UNSTEADY_DROPS} times in {}. You are told again when it stays, or is gone.",
                    words::long(UNSTEADY_IN)
                ),
            ),
            many => say(
                format!("{} come and go", words::engines(many.len())),
                words::names(many),
            ),
        }
        let failed = std::mem::take(&mut self.due.attention);
        match failed.len() {
            0 => {}
            1 => {
                for (id, keys) in &failed {
                    let more = match keys.len() {
                        1 => String::new(),
                        n => format!(" and {} more", n - 1),
                    };
                    // As it reads now.
                    let one = self.engines.get(id).and_then(|o| o.problems.get(&keys[0]));
                    let text = one.map(|p| p.text.as_str()).unwrap_or_default();
                    say(
                        format!("{} needs attention", name(id)),
                        format!("{}{more}", words::clean(text, words::TEXT_MOST)),
                    );
                }
            }
            n => say(
                format!("{} need attention", words::engines(n)),
                words::names(&names(&mut failed.keys())),
            ),
        }
        let back: BTreeMap<String, u64> = {
            let (stay, wait) = std::mem::take(&mut self.due.back)
                .into_iter()
                .partition(|(id, _)| !more_come && !settling(id));
            self.due.back = wait;
            stay
        };
        match names(&mut back.keys()).as_slice() {
            [] => {}
            [one] => say(
                format!("{one} is back"),
                format!(
                    "It did not answer for {}.",
                    words::long(back.values().copied().next().unwrap_or(0))
                ),
            ),
            many => say(
                format!("{} are back", words::engines(many.len())),
                words::names(many),
            ),
        }
        let steady = std::mem::take(&mut self.due.steady);
        match names(&mut steady.keys()).as_slice() {
            [] => {}
            [one] => say(
                format!("{one} stays"),
                format!("It has answered for {}.", words::long(STEADY_AFTER)),
            ),
            many => say(
                format!("{} stay", words::engines(many.len())),
                words::names(many),
            ),
        }
        for id in lost.keys().chain(unnamed.keys()) {
            if let Some(o) = self.engines.get_mut(id) {
                o.unnamed = unnamed.contains_key(id);
                o.told_name.clone_from(&o.name);
            }
        }
        for id in back.keys() {
            if let Some(o) = self.engines.get_mut(id) {
                (o.told_lost, o.unnamed) = (false, false);
            }
        }
        self.due.since = (!self.due.is_empty()).then_some(now);
        self.budget -= out.len() as i64;
        out
    }
}

#[cfg(test)]
mod tests;
