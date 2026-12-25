// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The computer's sound outputs beside the engine's card: each is opened while something is
//! routed to it, on a thread of its own, and closed when nothing has been for a while.
//!
//! An output that is pulled out is silent, and what is routed to it is played nowhere else; it
//! plays again when it is back. The Speakers are the output the computer uses ([`Speakers`]):
//! they follow a person who picks another in the system, and not a device that is gone.
//!
//! What the system does is behind [`System`]: [`crate::pipewire_outputs`] on Linux,
//! [`DeviceOutputs`] on macOS and Windows, a made-up one in tests.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{
    channel, sync_channel, Receiver, RecvTimeoutError, SyncSender, TryRecvError,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyway_route_core::core::outputs::{OutputState, SeenOutput, TWICE};
use anyway_route_core::core::{lock, Shared};
use anyway_route_core::patch::{KnownOutput, SPEAKERS_BLOCK};

use crate::backoff::Backoff;
use crate::runner::Runner;
use crate::sink::Sink;

/// How long an output stays open once nothing is routed to it: a route taken off and made again
/// finds it open.
const CLOSE_AFTER_MS: u64 = 10_000;
/// How long the system has to say that the output the computer used before is gone, when it uses
/// another now: a person's choice is followed only after that.
const CHOICE_AFTER_MS: u64 = 1_000;
/// The most outputs open at once.
pub const MOST_OPEN: usize = 8;
/// The most threads opening or closing one at once: a system that never answers is asked no more.
const MOST_THREADS: usize = 16;
/// How long the system has to open an output before that is told.
const SLOW_MS: u64 = 10_000;
/// How long a closed output has to fade.
const FADE: Duration = Duration::from_millis(200);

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
}

/// What the system has now. Never listed: the engine's own card, and an output that has it
/// inside.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub outputs: Vec<SystemOutput>,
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
            default: self.default,
        }
    }

    fn uses(&self) -> Option<&str> {
        let id = self.default.as_deref()?;
        self.find(id).map(|o| o.id.as_str())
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
    fn look(&mut self) -> Option<Look>;
    fn open(&self) -> Open;
}

/// What a thread that asks the system every `every` says of it: `look`'s answer whenever it is
/// another. An error (None) or a fault in asking is no sign that the outputs are gone: what was
/// said stands, and it is asked again the next time. The thread ends when what is returned second
/// is dropped.
pub fn asked_every(
    every: Duration,
    mut look: impl FnMut() -> Option<Look> + Send + 'static,
) -> (Arc<Mutex<Option<Look>>>, SyncSender<()>) {
    let new: Arc<Mutex<Option<Look>>> = Arc::default();
    let (ends, ended) = sync_channel(0);
    let shared = new.clone();
    // Without a thread no output is ever listed: the engine plays on its card.
    let _ = std::thread::Builder::new()
        .name("route-outputs".into())
        .spawn(move || {
            let mut last = Look::default();
            loop {
                let asked = catch_unwind(AssertUnwindSafe(&mut look)).ok().flatten();
                if let Some(look) = asked.filter(|l| *l != last) {
                    last = look.clone();
                    *shared.lock().unwrap_or_else(PoisonError::into_inner) = Some(look);
                }
                if ended.recv_timeout(every) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        });
    (new, ends)
}

/// Which output the Speakers are. At first the one the computer uses. When the computer uses
/// another from then on, they go there too, if the one it used before is still here: then
/// somebody, or a new device, brought that about. If it is gone, that is why the computer uses
/// another, and the Speakers stay with what they were: silent, until it is back or a person says
/// otherwise.
#[derive(Debug, Default)]
struct Speakers {
    /// The output they are: its ID, and its name for when it is gone.
    on: Option<(String, String)>,
    /// What the computer used, as last settled.
    used: Option<String>,
    /// What it uses since when, not settled, and whether what it used before went meanwhile.
    change: Option<(Option<String>, u64, bool)>,
}

impl Speakers {
    /// To the output the computer uses, or else the one it ranks highest.
    fn go(&mut self, look: &Look) {
        let used = look.uses().and_then(|id| look.find(id));
        let best = || {
            let best = look.outputs.iter().rev();
            best.max_by_key(|o| o.priority)
        };
        if let Some(to) = used.or_else(best) {
            self.on = Some((to.id.clone(), to.name.clone()));
        }
        self.used = used.map(|o| o.id.clone());
        self.change = None;
    }

    fn step(&mut self, now_ms: u64, look: &Look) {
        if self.on.is_none() {
            return self.go(look);
        }
        if let Some((id, name)) = &mut self.on {
            if let Some(is) = look.find(id) {
                name.clone_from(&is.name);
            }
        }
        let uses = look.uses();
        if uses == self.used.as_deref() {
            self.change = None;
            return;
        }
        let gone = self.used.as_deref().is_some_and(|u| look.find(u).is_none());
        let (to, since, went) = match self.change.take() {
            Some((to, since, went)) if to.as_deref() == uses => (to, since, went || gone),
            // Another again, or the first: what it used before may have gone already.
            Some((_, _, went)) => (uses.map(str::to_string), now_ms, went || gone),
            None => (uses.map(str::to_string), now_ms, gone),
        };
        if now_ms.saturating_sub(since) < CHOICE_AFTER_MS {
            self.change = Some((to, since, went));
            return;
        }
        if let (Some(is), false) = (to.as_deref().and_then(|id| look.find(id)), went) {
            self.on = Some((is.id.clone(), is.name.clone()));
        }
        self.used = to;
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

/// The engine's part: which outputs are to be open now, and the way there.
pub struct Outputs {
    system: Box<dyn System>,
    /// Until now the speakers played what the card's first two outputs did (the Linux card).
    copied: bool,
    look: Look,
    speakers: Speakers,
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
        let changed = looked.is_some();
        if let Some(look) = looked {
            self.look = look.once_each();
        }
        if !self.offers {
            if self.look.outputs.is_empty() {
                return;
            }
            self.offers = true;
            runner.offer_others();
            lock(core).offer_outputs(now_ms, true);
        }
        let asked = {
            let mut core = lock(core);
            self.speakers.step(now_ms, &self.look);
            // Nowhere but where the person read, though the computer uses another by now.
            if let Some(id) = core.take_move() {
                let here = |id: &str| self.look.find(id).is_some();
                let on = self.speakers.on.as_ref();
                let failed = self.slots.get(&SPEAKERS_BLOCK);
                let failed = failed.is_some_and(|s| matches!(s.at, At::Failed { .. }));
                let silent = failed || on.is_none_or(|(on, _)| !here(on));
                if silent && self.look.uses() == Some(id.as_str()) {
                    self.speakers.go(&self.look);
                }
            }
            let uses = self.look.uses().and_then(|id| self.look.find(id));
            core.computer_uses(uses.map(|o| (o.id.as_str(), o.name.as_str())));
            core.offer_speakers(now_ms, unix_ms, self.copied);
            if changed {
                let seen = |o: &SystemOutput| SeenOutput {
                    id: o.id.clone(),
                    name: o.name.clone(),
                    channels: o.channels,
                    twice: o.twice,
                };
                let seen: Vec<SeenOutput> = self.look.outputs.iter().map(seen).collect();
                core.outputs_seen(now_ms, unix_ms, &seen);
            }
            if let Some((id, name)) = &self.speakers.on {
                let now = (name.clone(), self.look.find(id).is_some());
                if self.said.as_ref() != Some(&now) {
                    core.speakers_are(now_ms, unix_ms, &now.0, now.1);
                    self.said = Some(now);
                }
            }
            self.asked(&core.blocks_in_use(), &core.patch().known_outputs)
        };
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
            let id = match known.block {
                SPEAKERS_BLOCK => &self.speakers.on.as_ref()?.0,
                _ => &known.id,
            };
            let ask = Ask {
                block: known.block,
                id: id.clone(),
                name: known.name.clone(),
                channels: self.look.find(id)?.channels,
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
                        self.closing
                            .extend(runner.set_card(usize::from(block), Some(sink)));
                        At::Open {
                            ask,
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
                since_ms,
                idle_ms,
            } => {
                let here = self.look.find(&ask.id);
                let moved = block == SPEAKERS_BLOCK
                    && self
                        .speakers
                        .on
                        .as_ref()
                        .is_none_or(|(id, _)| *id != ask.id);
                let same = !moved && here.is_some_and(|o| o.channels == ask.channels);
                // With nothing routed to it, it may be again in a moment.
                let idle = idle_ms.unwrap_or(now_ms);
                let lingers = now_ms.saturating_sub(idle) < CLOSE_AFTER_MS;
                if want == Some(&ask) || want.is_none() && same && lingers {
                    At::Open {
                        ask,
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
                lock(core).output_is(now_ms, unix_ms, *block, state.clone());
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
