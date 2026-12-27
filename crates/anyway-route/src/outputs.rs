// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The computer's sound outputs beside the engine's card: each is opened while something is
//! routed to it, on a thread of its own, and closed when nothing has been for a while.
//!
//! An output that is pulled out is silent, and what is routed to it is played nowhere else; it
//! plays again when it is back. The Speakers are the output the computer uses (`Speakers`):
//! they follow a person who picks another in the system, and never a device that is gone.
//!
//! What the system does is behind [`System`]: `pipewire_outputs` on Linux, `device_outputs` on
//! macOS and Windows, a made-up one in tests.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{
    channel, sync_channel, Receiver, RecvTimeoutError, SyncSender, TryRecvError,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyway_route_core::core::outputs::{OutputState, SeenOutput, TWICE};
use anyway_route_core::core::{lock, Shared};
use anyway_route_core::line::{Area, Level, Line};
use anyway_route_core::patch::{output_key, KnownOutput, SPEAKERS_BLOCK};
use anyway_route_core::speakers::SpeakersWere;

use crate::backoff::Backoff;
use crate::runner::Runner;
use crate::sink::Sink;

/// How long an output stays open once nothing is routed to it: a route taken off and made again
/// finds it open.
const CLOSE_AFTER_MS: u64 = 10_000;
/// How long the system has to say that the output the computer used before is gone, when it uses
/// another now: a person's choice is followed only after that, and only once the system has been
/// asked again since ([`Looked::count`]). At a start of the computer the same, before the first.
const CHOICE_AFTER_MS: u64 = 1_000;
/// For how long after a device went (or its sound broke off), though it is there again, another
/// output the computer uses is taken for the system's doing and no person's.
const DOUBT_MS: u64 = 5_000;
/// How long the engine may find no output at all before it is said that what plays on App, heard
/// on the speakers until now, waits for one: at a start of the computer the first comes with
/// somebody's login.
const AWAITED_MS: u64 = 10_000;
/// The most outputs open at once.
pub const MOST_OPEN: usize = 8;
/// The most threads opening or closing one at once: a system that never answers is asked no more.
const MOST_THREADS: usize = 16;
/// How long the system has to open an output before that is told.
const SLOW_MS: u64 = 10_000;
/// How long a closed output has to fade.
const FADE: Duration = Duration::from_millis(200);

/// Said of [`Looked::moved`].
const MOVED: &str = "a sound stream of the engine was moved to another output by a program: the move is taken back (route to that output on the page)";

/// One of the system's sound outputs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemOutput {
    /// The system's ID of it.
    pub id: String,
    pub name: String,
    pub channels: u16,
    /// How the system ranks it where nobody chose.
    pub priority: i32,
    /// Two devices have this ID (as cheap ones of one make do): neither can be opened by it.
    pub twice: bool,
    /// The sound card it is of, where the system says it: a [`SystemCard::id`]; and which of the
    /// card's outputs it is, by the system's number for it.
    pub card: Option<String>,
    pub part: Option<u32>,
}

/// A sound card, which has one output or another by the profile it is set to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemCard {
    /// Another each time it is plugged in.
    pub id: String,
    /// Those of its outputs of which it is known that nothing is plugged in
    /// ([`SystemOutput::part`]).
    pub unplugged: Vec<u32>,
}

/// What the system has now. Never listed: the engine's own card, and an output that has it
/// inside.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub outputs: Vec<SystemOutput>,
    /// The sound cards there are, where the system tells of them.
    pub cards: Vec<SystemCard>,
    /// The ID of the one it uses for programs that don't choose; one not in the list (the
    /// engine's own card) counts as none.
    pub default: Option<String>,
}

impl Look {
    fn find(&self, id: &str) -> Option<&SystemOutput> {
        self.outputs.iter().find(|o| o.id == id)
    }

    /// Each ID once; one that two devices have is marked, and listed.
    fn once_each(self) -> Look {
        let mut once: Vec<SystemOutput> = Vec::with_capacity(self.outputs.len());
        for output in self.outputs {
            match once.iter_mut().find(|o| o.id == output.id) {
                Some(o) => o.twice = true,
                None => once.push(output),
            }
        }
        Look {
            outputs: once,
            cards: self.cards,
            default: self.default,
        }
    }

    fn uses(&self) -> Option<&str> {
        let id = self.default.as_deref()?;
        self.find(id).map(|o| o.id.as_str())
    }

    /// Whether an output is known to have nothing plugged in.
    fn is_unplugged(&self, card: Option<&str>, part: Option<u32>) -> bool {
        let card = self.cards.iter().find(|c| Some(c.id.as_str()) == card);
        card.is_some_and(|c| part.is_some_and(|p| c.unplugged.contains(&p)))
    }

    /// The one a known output is, by the ID it is kept with.
    fn known(&self, key: &str) -> Option<&SystemOutput> {
        self.outputs.iter().find(|o| output_key(&o.id) == key)
    }

    /// Where a person may send the Speakers: the output the computer uses, or, where that is
    /// none of these, the one it ranks highest.
    fn next(&self) -> Option<&SystemOutput> {
        let best = || self.outputs.iter().rev().max_by_key(|o| o.priority);
        self.uses().and_then(|id| self.find(id)).or_else(best)
    }
}

/// What a system says when it is asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Looked {
    /// What there is, if it changed since the last call.
    pub new: Option<Look>,
    /// How often it has looked by now. A change is sure once it has looked again: a look may be
    /// of two moments, the list from before a device went and the default from after.
    pub count: u64,
    /// The IDs of those that went since the last call, though they may be back.
    pub went: Vec<String>,
    /// A program moved one of the engine's streams to another output, and that was taken back.
    pub moved: bool,
}

impl Looked {
    /// The system has looked again, and there is `look`.
    pub fn take_in(&mut self, before: &Look, look: Look) {
        let gone = before.outputs.iter().filter(|o| look.find(&o.id).is_none());
        self.went.extend(gone.map(|o| o.id.clone()));
        self.new = Some(look);
    }

    /// What was not told yet.
    pub fn take(&mut self) -> Looked {
        Looked {
            new: self.new.take(),
            count: self.count,
            went: std::mem::take(&mut self.went),
            moved: std::mem::take(&mut self.moved),
        }
    }
}

/// What is to be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub block: u8,
    /// The system's ID of the output: that one, and no other in its place.
    pub id: String,
    /// What it is called for people: "Speakers", or the output's name.
    pub name: String,
    pub channels: u16,
}

/// Opens an output; run on a thread of its own, it may take as long as the system does.
pub type Open = Arc<dyn Fn(&Ask) -> Result<Box<dyn Sink>, String> + Send + Sync>;

/// The system's side of the sound outputs.
pub trait System: Send {
    /// What there is, if it changed since the last call. Never waits.
    fn look(&mut self) -> Looked;
    fn open(&self) -> Open;
}

/// What a thread that asks the system every `every` says of it: `look`'s answer whenever it is
/// another, and soon after once more. An error (None) or a fault in asking is no sign that the
/// outputs are gone: what was said stands, and it is asked again the next time. The thread ends
/// when what is returned second is dropped.
pub fn asked_every(
    every: Duration,
    mut look: impl FnMut() -> Option<Look> + Send + 'static,
) -> (Arc<Mutex<Looked>>, SyncSender<()>) {
    let new: Arc<Mutex<Looked>> = Arc::default();
    let (ends, ended) = sync_channel(0);
    let shared = new.clone();
    // Without a thread no output is ever listed: the engine plays on its card.
    let _ = std::thread::Builder::new()
        .name("route-outputs".into())
        .spawn(move || {
            let mut last = Look::default();
            loop {
                let mut wait = every;
                let asked = catch_unwind(AssertUnwindSafe(&mut look)).ok().flatten();
                if let Some(look) = asked {
                    let mut told = shared.lock().unwrap_or_else(PoisonError::into_inner);
                    told.count += 1;
                    if look != last {
                        wait = every.min(Duration::from_millis(CHOICE_AFTER_MS));
                        told.take_in(&last, look.clone());
                        last = look;
                    }
                }
                if ended.recv_timeout(wait) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        });
    (new, ends)
}

/// Which output the Speakers are.
///
/// At first the one the computer uses, once that has stood for a moment. When the computer uses
/// another from then on, they go there too, if their own is still here: then somebody, or a new
/// device, brought that about. While their own is away they are silent, and nothing the system does
/// changes that: only its return, or a person's press ([`Speakers::go`]). One thing is known to be
/// a person's: the card their output was of is there all the while, nothing was pulled out of it,
/// and the computer uses another output of that card now (its other profile). An output may also
/// stay listed as its plug is pulled out (HDMI): when the computer turns to another then, theirs is
/// as good as away, until it is plugged in again. When the engine alone started again they are what they were before it did.
#[derive(Debug, Default)]
struct Speakers {
    /// The output they are: its ID, and its name for when it is gone. None: not known yet, or the
    /// computer uses none of its outputs (the engine's own card, say).
    on: Option<(String, String)>,
    /// What they were when the computer ran last: where it uses none now and that is here, it.
    before: Option<(String, String)>,
    /// What the computer used, as last settled.
    used: Option<String>,
    change: Option<Change>,
    /// Their own was away at the last step.
    away: bool,
    doubt_until: u64,
    /// The card their output is of, and which of its outputs; None once that card has gone.
    card: Option<(String, Option<u32>)>,
    /// Theirs is listed and has nothing plugged in, and the computer uses another.
    pulled: bool,
    /// The engine has just started, and the computer uses another output than it did when it
    /// stopped: nothing plays until it is sure which.
    unsure: bool,
}

/// What the computer uses now, not settled: since when, and how often the system had looked.
#[derive(Debug)]
struct Change {
    to: Option<String>,
    since_ms: u64,
    count: u64,
}

impl Speakers {
    /// As they were, if only the engine has started since; `boot` says which start of the
    /// computer this is. Not known: as if it were the same, which plays nowhere else.
    fn resume(were: &SpeakersWere, boot: Option<&str>) -> Speakers {
        let other = |then: &str| boot.is_some_and(|now| now != then);
        if were.boot.as_deref().is_some_and(other) {
            return Speakers {
                before: were.on.clone(),
                ..Speakers::default()
            };
        }
        Speakers {
            on: were.on.clone(),
            used: were.used.clone(),
            unsure: were.on.is_some(),
            ..Speakers::default()
        }
    }

    /// To this output.
    fn go(&mut self, look: &Look, to: &SystemOutput) {
        self.on = Some((to.id.clone(), to.name.clone()));
        self.card = to.card.clone().map(|card| (card, to.part));
        (self.unsure, self.pulled) = (false, false);
        self.used = look.uses().map(str::to_string);
        self.change = None;
        self.away = false;
        self.doubt_until = 0;
    }

    /// Whether the computer has used `to` for long enough, and the system has looked again.
    fn settled(&mut self, now_ms: u64, count: u64, to: Option<&str>) -> bool {
        match &self.change {
            Some(c) if c.to.as_deref() == to => {
                now_ms.saturating_sub(c.since_ms) >= CHOICE_AFTER_MS && count > c.count
            }
            _ => {
                self.change = Some(Change {
                    to: to.map(str::to_string),
                    since_ms: now_ms,
                    count,
                });
                false
            }
        }
    }

    /// What they are on went, for a moment at least: another output used now is no choice.
    fn doubt(&mut self, now_ms: u64) {
        self.doubt_until = now_ms + DOUBT_MS;
    }

    /// The output a person has set their card to in place of theirs, which is not here.
    fn other_profile<'a>(&mut self, look: &'a Look) -> Option<&'a SystemOutput> {
        let (id, part) = self.card.as_ref()?;
        if !look.cards.iter().any(|c| c.id == *id) {
            // Gone, and theirs with it.
            self.card = None;
            return None;
        }
        let to = look.uses().and_then(|to| look.find(to))?;
        let same = to.card.as_ref() == Some(id);
        (same && !look.is_unplugged(Some(id), *part)).then_some(to)
    }

    /// The output they are on, if it is here and sounds.
    fn here<'a>(&self, look: &'a Look) -> Option<&'a SystemOutput> {
        let (id, _) = self.on.as_ref().filter(|_| !self.pulled)?;
        look.find(id)
    }

    /// `looked`: how often the system has looked, and those that went since the last step.
    fn step(&mut self, now_ms: u64, (count, went): (u64, &[String]), look: &Look) {
        let uses = look.uses();
        let Some((id, name)) = &mut self.on else {
            if self.settled(now_ms, count, uses) {
                let before = self.before.as_ref().map(|(id, _)| id.as_str());
                if let Some(to) = uses.or(before).and_then(|id| look.find(id)) {
                    self.go(look, to);
                }
            }
            return;
        };
        let Some(is) = look.find(id) else {
            // Seen away, it is known when it is back: no doubt is left.
            (self.away, self.doubt_until, self.unsure) = (true, 0, false);
            self.pulled = false;
            match self.other_profile(look) {
                Some(to) if self.settled(now_ms, count, uses) => self.go(look, to),
                Some(_) => {}
                None => self.change = None,
            }
            return;
        };
        name.clone_from(&is.name);
        self.card = is.card.clone().map(|card| (card, is.part));
        let unplugged = look.is_unplugged(is.card.as_deref(), is.part);
        if unplugged && uses != Some(is.id.as_str()) {
            (self.pulled, self.unsure) = (true, false);
            (self.used, self.change) = (uses.map(str::to_string), None);
            return;
        }
        // Plugged in again, it is back.
        self.away |= std::mem::take(&mut self.pulled);
        let used = self.used.as_ref();
        let went = went.contains(id) || used.is_some_and(|u| went.contains(u));
        if went || used.is_some_and(|u| look.find(u).is_none()) {
            self.doubt(now_ms);
        }
        if std::mem::take(&mut self.away) || now_ms < self.doubt_until {
            (self.used, self.change) = (uses.map(str::to_string), None);
            return;
        }
        if uses == self.used.as_deref() {
            (self.change, self.unsure) = (None, false);
        } else if self.settled(now_ms, count, uses) {
            match uses.and_then(|id| look.find(id)) {
                Some(to) => self.go(look, to),
                None => (self.used, self.change, self.unsure) = (None, None, false),
            }
        }
    }
}

/// How far one output is.
enum At {
    Closed,
    Opening {
        ask: Ask,
        since_ms: u64,
        opened: Receiver<Result<Box<dyn Sink>, String>>,
    },
    Open {
        ask: Ask,
        /// How many outputs it has, as it was opened.
        channels: u16,
        since_ms: u64,
        /// Nothing is routed to it since.
        idle_ms: Option<u64>,
    },
    Failed {
        ask: Ask,
        why: String,
        again_ms: u64,
    },
}

struct Slot {
    at: At,
    backoff: Backoff,
    /// What the core was last told.
    told: OutputState,
}

impl Slot {
    /// Its device went, and may be back already: its sound broke off for that, and it is no
    /// device that doesn't open. The waits start over, one that has begun too.
    fn went(&mut self, now_ms: u64, went: &[String]) {
        let (At::Opening { ask, .. } | At::Open { ask, .. } | At::Failed { ask, .. }) = &self.at
        else {
            return;
        };
        if !went.contains(&ask.id) {
            return;
        }
        self.backoff.reset();
        if let At::Failed { again_ms, .. } = &mut self.at {
            *again_ms = (*again_ms).min(now_ms + self.backoff.wait_ms());
        }
    }
}

/// The engine's part: which outputs are to be open now, and the way there.
pub struct Outputs {
    system: Box<dyn System>,
    /// Until now the speakers played what the card's first two outputs did (the Linux card).
    copied: bool,
    look: Look,
    speakers: Speakers,
    /// Which start of the computer this is.
    boot: Option<String>,
    /// What the Speakers were before this start of the engine has been asked for.
    resumed: bool,
    /// One of the outputs may be a spare, which the core knows in a moment.
    again: bool,
    slots: BTreeMap<u8, Slot>,
    /// Let go of, and to be closed on a thread as soon as one is free.
    closing: Vec<Box<dyn Sink>>,
    /// Held by each thread at work, too.
    threads: Arc<()>,
    /// There has been an output to offer.
    offers: bool,
    /// What the core was last told of the Speakers.
    said: Option<(String, bool)>,
}

impl Outputs {
    /// `copied`: this engine's card was heard on the speakers until now, so what is routed to its
    /// first two outputs is routed to the Speakers too, once.
    pub fn new(system: Box<dyn System>, copied: bool) -> Outputs {
        Outputs {
            system,
            copied,
            look: Look::default(),
            speakers: Speakers::default(),
            boot: crate::boot::id(),
            resumed: false,
            again: false,
            slots: BTreeMap::new(),
            closing: Vec::new(),
            threads: Arc::default(),
            offers: false,
            said: None,
        }
    }

    /// Whether the engine has others than its card to play on, there now or not.
    pub fn offers(&self) -> bool {
        self.offers
    }

    /// Looks at the system and at what is routed, and opens and closes accordingly. Never waits
    /// for a sound device.
    pub fn pass(&mut self, now_ms: u64, unix_ms: u64, core: &Shared, runner: &mut Runner) {
        let looked = self.system.look();
        let changed = looked.new.is_some();
        if looked.moved {
            let line = Line::from(MOVED).of(Area::Sound).at(Level::Warn);
            lock(core).say(unix_ms, 0, line);
        }
        if let Some(look) = looked.new {
            self.look = look.once_each();
        }
        if !self.offers {
            let mut core = lock(core);
            let mut known = core.patch().known_outputs.iter();
            // None here now; but where the Speakers were known, what is routed to them is silent,
            // and that is said.
            let were = looked.count > 0 && known.any(|k| k.block == SPEAKERS_BLOCK);
            if self.look.outputs.is_empty() && !were {
                if self.copied && now_ms >= AWAITED_MS {
                    core.speakers_awaited(now_ms, unix_ms);
                }
                return;
            }
            self.offers = true;
            runner.offer_others();
            core.offer_outputs(now_ms, true);
        }
        let asked = {
            let mut core = lock(core);
            if !std::mem::replace(&mut self.resumed, true) {
                self.speakers = Speakers::resume(core.speakers_were(), self.boot.as_deref());
            }
            let since = (looked.count, looked.went.as_slice());
            self.speakers.step(now_ms, since, &self.look);
            // Nowhere but where the person read, though the computer uses another by now.
            if let Some(key) = core.take_move() {
                let failed = self.slots.get(&SPEAKERS_BLOCK);
                let failed = failed.is_some_and(|s| matches!(s.at, At::Failed { .. }));
                let silent = failed || self.speakers.here(&self.look).is_none();
                let to = self.look.next().filter(|o| output_key(&o.id) == key);
                if let (true, Some(to)) = (silent, to) {
                    self.speakers.go(&self.look, to);
                }
            }
            let next = self.look.next().map(|o| (output_key(&o.id), &o.name));
            core.computer_uses(next.as_ref().map(|(id, name)| (id.as_str(), name.as_str())));
            core.offer_speakers(now_ms, unix_ms, self.copied);
            if changed || self.again {
                let seen = |o: &SystemOutput| SeenOutput {
                    id: o.id.clone(),
                    name: o.name.clone(),
                    channels: o.channels,
                    twice: o.twice,
                };
                let seen: Vec<SeenOutput> = self.look.outputs.iter().map(seen).collect();
                self.again = core.outputs_seen(now_ms, unix_ms, &seen);
            }
            if let Some((_, name)) = &self.speakers.on {
                let now = (name.clone(), self.speakers.here(&self.look).is_some());
                if self.said.as_ref() != Some(&now) {
                    core.speakers_are(now_ms, unix_ms, &now.0, now.1);
                    self.said = Some(now);
                }
                let were = SpeakersWere {
                    app_heard: core.speakers_were().app_heard,
                    on: self.speakers.on.clone(),
                    used: self.speakers.used.clone(),
                    boot: self.boot.clone(),
                };
                core.remember_speakers(unix_ms, were);
            }
            self.asked(&core.blocks_in_use(), &core.patch().known_outputs)
        };
        for slot in self.slots.values_mut() {
            slot.went(now_ms, &looked.went);
        }
        self.failures(now_ms, runner);
        let blocks: BTreeSet<u8> = asked.keys().chain(self.slots.keys()).copied().collect();
        for block in blocks {
            self.mind(now_ms, block, asked.get(&block), runner);
        }
        self.close();
        self.tell(now_ms, unix_ms, core);
    }

    /// What is to be open: the blocks something is routed to, whose device is here.
    fn asked(&self, in_use: &BTreeSet<u8>, known: &[KnownOutput]) -> BTreeMap<u8, Ask> {
        let ask = |known: &KnownOutput| {
            let is = match known.block {
                SPEAKERS_BLOCK if self.speakers.unsure => return None,
                SPEAKERS_BLOCK => self.speakers.here(&self.look)?,
                _ => self.look.known(&known.id)?,
            };
            let ask = Ask {
                block: known.block,
                id: is.id.clone(),
                name: known.name.clone(),
                channels: is.channels,
            };
            Some((known.block, ask))
        };
        let used = known.iter().filter(|k| in_use.contains(&k.block));
        used.filter_map(ask).collect()
    }

    /// Outputs that failed while they played: gone, or to be opened again.
    fn failures(&mut self, now_ms: u64, runner: &mut Runner) {
        for (block, why, sink) in runner.cards_failed() {
            self.closing.push(sink);
            if block == usize::from(SPEAKERS_BLOCK) {
                self.speakers.doubt(now_ms);
            }
            let slot = u8::try_from(block)
                .ok()
                .and_then(|b| self.slots.get_mut(&b));
            if let Some(slot) = slot {
                if let At::Open { ask, since_ms, .. } = &slot.at {
                    // One that played for a while is opened again at once.
                    let steady = now_ms.saturating_sub(*since_ms) >= CLOSE_AFTER_MS;
                    let wait_ms = if steady {
                        slot.backoff.reset();
                        0
                    } else {
                        slot.backoff.wait_ms()
                    };
                    slot.at = At::Failed {
                        ask: ask.clone(),
                        why,
                        again_ms: now_ms + wait_ms,
                    };
                }
            }
        }
    }

    /// Takes one output a step towards what is asked of it.
    fn mind(&mut self, now_ms: u64, block: u8, want: Option<&Ask>, runner: &mut Runner) {
        let mut slot = self.slots.remove(&block).unwrap_or(Slot {
            at: At::Closed,
            backoff: Backoff::new(),
            told: OutputState::Ready,
        });
        slot.at = match slot.at {
            At::Opening {
                ask,
                since_ms,
                opened,
            } => {
                let still = want == Some(&ask);
                match opened.try_recv() {
                    Err(TryRecvError::Empty) if still => At::Opening {
                        ask,
                        since_ms,
                        opened,
                    },
                    // What comes of it is closed there when it comes.
                    Err(TryRecvError::Empty) => At::Closed,
                    Ok(Ok(sink)) if still => {
                        let channels = u16::try_from(sink.channels()).unwrap_or(u16::MAX);
                        self.closing
                            .extend(runner.set_card(usize::from(block), Some(sink)));
                        At::Open {
                            ask,
                            channels,
                            since_ms: now_ms,
                            idle_ms: None,
                        }
                    }
                    Ok(Ok(sink)) => {
                        self.closing.push(sink);
                        At::Closed
                    }
                    failed if still => At::Failed {
                        ask,
                        why: match failed {
                            Ok(Err(why)) => why,
                            _ => "the program faulted as it opened it".to_string(),
                        },
                        again_ms: now_ms + slot.backoff.wait_ms(),
                    },
                    _ => At::Closed,
                }
            }
            At::Open {
                ask,
                channels,
                since_ms,
                idle_ms,
            } => {
                let here = self.look.find(&ask.id);
                let speakers = self.speakers.here(&self.look);
                let moved = block == SPEAKERS_BLOCK && speakers.is_none_or(|o| o.id != ask.id);
                let same = !moved && here.is_some_and(|o| o.channels == ask.channels);
                // With nothing routed to it, it may be again in a moment.
                let idle = idle_ms.unwrap_or(now_ms);
                let lingers = now_ms.saturating_sub(idle) < CLOSE_AFTER_MS;
                if want == Some(&ask) || want.is_none() && same && lingers {
                    At::Open {
                        ask,
                        channels,
                        since_ms,
                        idle_ms: want.is_none().then_some(idle),
                    }
                } else {
                    self.closing
                        .extend(runner.set_card(usize::from(block), None));
                    At::Closed
                }
            }
            At::Failed { ask, why, again_ms } if want == Some(&ask) && now_ms < again_ms => {
                At::Failed { ask, why, again_ms }
            }
            At::Failed { .. } | At::Closed => At::Closed,
        };
        if let (At::Closed, Some(ask)) = (&slot.at, want) {
            slot.at = self.start(now_ms, ask);
        }
        self.slots.insert(block, slot);
    }

    /// Has an output opened, on a thread.
    fn start(&self, now_ms: u64, ask: &Ask) -> At {
        let busy = |s: &&Slot| matches!(s.at, At::Open { .. } | At::Opening { .. });
        let failed = |why: String| At::Failed {
            ask: ask.clone(),
            why,
            again_ms: now_ms + CHOICE_AFTER_MS,
        };
        if self.look.find(&ask.id).is_some_and(|o| o.twice) {
            return failed(TWICE.to_string());
        }
        if self.slots.values().filter(busy).count() >= MOST_OPEN {
            return failed(format!("{MOST_OPEN} sound outputs are open already"));
        }
        if self.at_work() >= MOST_THREADS {
            return failed("the system does not answer for others".to_string());
        }
        let working = self.threads.clone();
        let (done, opened) = channel();
        let (open, asked) = (self.system.open(), ask.clone());
        let thread = std::thread::Builder::new().name("route-output".into());
        let started = thread.spawn(move || {
            let _working = working;
            // Nobody waits for it any more: it is closed here.
            drop(done.send(open(&asked)));
        });
        match started {
            Ok(_) => At::Opening {
                ask: ask.clone(),
                since_ms: now_ms,
                opened,
            },
            Err(e) => failed(e.to_string()),
        }
    }

    /// The threads that open or close an output now.
    fn at_work(&self) -> usize {
        Arc::strong_count(&self.threads) - 1
    }

    /// Closes what was let go of, each on a thread: a system may take its time.
    fn close(&mut self) {
        while self.at_work() < MOST_THREADS {
            let (working, Some(sink)) = (self.threads.clone(), self.closing.pop()) else {
                return;
            };
            let thread = std::thread::Builder::new().name("route-output".into());
            let _ = thread.spawn(move || {
                // Counted until the sink is closed: what is declared last goes first.
                let _working = working;
                let mut sink = sink;
                let began = Instant::now();
                while sink.feeds() > 0 && began.elapsed() < FADE {
                    std::thread::sleep(Duration::from_millis(5));
                    sink.collect();
                }
            });
        }
    }

    /// Tells the core how each fares, and forgets those nobody asks for.
    fn tell(&mut self, now_ms: u64, unix_ms: u64, core: &Shared) {
        for (block, slot) in &mut self.slots {
            let state = match &slot.at {
                At::Open { idle_ms: None, .. } => OutputState::Plays,
                At::Failed { why, .. } => OutputState::Failed(why.clone()),
                At::Opening { since_ms, .. } if now_ms.saturating_sub(*since_ms) >= SLOW_MS => {
                    OutputState::Failed("the system does not open it".to_string())
                }
                _ => OutputState::Ready,
            };
            if state != slot.told {
                let mut core = lock(core);
                core.output_is(now_ms, unix_ms, *block, state.clone());
                // The Speakers' own count is known only from the device they play on.
                if let (At::Open { channels, .. }, SPEAKERS_BLOCK) = (&slot.at, *block) {
                    core.output_has(now_ms, unix_ms, *block, *channels);
                }
                slot.told = state;
            }
        }
        self.slots.retain(|_, s| !matches!(s.at, At::Closed));
    }

    /// The engine stops: what is open is closed, for as long as that may take of a moment.
    pub fn stop(&mut self, runner: &mut Runner) {
        for block in std::mem::take(&mut self.slots).into_keys() {
            self.closing
                .extend(runner.set_card(usize::from(block), None));
        }
        self.close();
        let began = Instant::now();
        while self.at_work() > 0 && began.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests;
