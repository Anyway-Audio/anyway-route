// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The computer's sound outputs beside the engine's card: which are known, which are there, and
//! how each fares. The engine looks at the system and opens them; here is what of that is kept,
//! listed as ports and told to people.
//!
//! An output keeps its numbers for good ([`KnownOutput`]). It is listed while it is there, for as
//! long as anything is routed to it, and for [`LISTED_AFTER_MS`] after: so its columns stay while
//! something is asked of it, and one pulled out for a moment moves nothing.

use std::collections::{BTreeMap, BTreeSet};

use super::{Core, Notice};
use crate::entry;
use crate::health::{AlertKind, SPARE_NAME};
use crate::levels::LevelPlan;
use crate::line::{self, Line};
use crate::patch::{
    output_key, KnownOutput, MapEntry, BLOCK_OUTPUTS, MAX_KNOWN_CHANNELS, MAX_KNOWN_OUTPUTS,
    SPEAKERS_BLOCK,
};
use crate::speakers::{self, SpeakersWere};
use crate::store::Mode;

/// How long an output with nothing routed to it stays listed once it is gone.
pub const LISTED_AFTER_MS: u64 = 60_000;
/// How long an output is away before that is an alert: at a start they are found one by one.
const SAID_AFTER_MS: u64 = 1_000;
/// How long the output the computer uses may take to be known, before it is said that there is
/// none.
const CHOSEN_BY_MS: u64 = 3_000;
/// How long a known output is away before another of its name is taken for its spare.
pub const SPARE_AFTER_MS: u64 = 5_000;
/// The most bytes of a device's name that its outputs' names begin with.
const NAME_BYTES: usize = 64;

/// A sound output of the computer, as the system lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeenOutput {
    /// The system's ID of it.
    pub id: String,
    pub name: String,
    pub channels: u16,
    /// Two devices have this ID: the system can't be asked for either.
    pub twice: bool,
}

/// Why such an output is never opened, and what its name says of it.
pub const TWICE: &str = "two devices have one ID";
const TWICE_NAME: &str = "(two with one ID)";

/// What became of an output that is there.
enum Found {
    Here,
    /// It may be a spare: in a moment that is known.
    Waits,
    NoPlace,
}

enum StandsIn {
    For(u8),
    Waits,
    No,
}

/// How an output fares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OutputState {
    /// Nothing is routed to it, or it is just being opened.
    #[default]
    Ready,
    /// It is open: what is routed to it is heard there.
    Plays,
    /// It could not be opened, and why; it is tried again.
    Failed(String),
}

/// The outputs one sound device has in the patch, as a controller is told of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputGroup {
    pub block: u8,
    /// The number of its first output.
    pub first: u16,
    pub channels: u16,
    pub name: String,
    /// The Speakers: the output the computer uses now. Else its own name.
    pub now: String,
    pub there: bool,
    pub state: OutputState,
    /// The Speakers: the ID and the name of the output the computer uses now, where a person may
    /// send them.
    pub next: Option<(String, String)>,
    /// These outputs of a device that is there are not: it came back with this many. They are a
    /// group of their own, after that of the others.
    pub only: Option<u16>,
}

#[derive(Default)]
struct Now {
    there: bool,
    twice: bool,
    gone_ms: Option<u64>,
    state: OutputState,
    /// The device's name ("Speakers" play on another at times).
    name: String,
    /// How many outputs it has now, where that is known, and since when that is fewer than are
    /// remembered.
    has: Option<u16>,
    fewer_ms: Option<u64>,
    /// It was taken for a spare since the engine started; and the one it stands in for is there.
    spare: bool,
    was_back: bool,
    /// How many others have its name, while it is not there.
    alike: usize,
}

impl Now {
    fn is(&mut self, now_ms: u64, there: bool) {
        if self.there != there {
            self.gone_ms = (!there).then_some(now_ms);
        }
        self.there = there;
    }

    /// It has `channels` outputs now. Whether that is news.
    fn has_now(&mut self, now_ms: u64, channels: u16) -> bool {
        let before = self.has.replace(channels);
        if before != Some(channels) {
            self.fewer_ms = Some(now_ms);
        }
        before != Some(channels)
    }
}

/// What of the outputs is not in the patch file.
#[derive(Default)]
pub(super) struct Outputs {
    /// The engine plays on other outputs than its card at all.
    offered: bool,
    /// Since when.
    offered_ms: u64,
    now: BTreeMap<u8, Now>,
    /// Since when the engine's own card is away, though it plays on others.
    card_away: Option<u64>,
    /// The blocks listed at the last look, and how many outputs of each.
    listed: Vec<(u8, usize)>,
    /// The output the Speakers go to when a person says so: the one the computer uses now, or
    /// where that is none of these the one it ranks highest. Its ID and its name.
    used: Option<(String, String)>,
    /// The Speakers are to play on it: the ID a person read.
    moves: Option<String>,
    /// Said that there are more outputs than are kept.
    full: bool,
    /// No output of the computer was ever there: what is routed to App waits to be made on the
    /// Speakers too.
    awaited: bool,
    /// An output that nothing is routed to gave its numbers to another since the last look.
    turnover: bool,
    /// Said that what the Speakers were could not be written.
    not_kept: bool,
}

/// The names of a device's outputs from `from` on: the device's, with the output's number.
fn names(device: &str, from: usize, to: usize) -> impl Iterator<Item = String> + '_ {
    (from + 1..=to).map(move |n| output_name(device, n))
}

fn output_name(device: &str, n: usize) -> String {
    let end = (0..=NAME_BYTES.min(device.len()))
        .rev()
        .find(|end| device.is_char_boundary(*end));
    let device = device[..end.unwrap_or(0)].trim();
    match device {
        "" => format!("Output {n}"),
        device => format!("{device} {n}"),
    }
}

/// A name as the patch file takes it: no control characters, and not too long.
fn clean(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    crate::patch::cut_text(name.trim()).to_string()
}

impl Core {
    /// The engine plays on other outputs than its card, or (`--no-speakers`) on none: then they
    /// are not listed, and routes on them are kept, silent.
    pub fn offer_outputs(&mut self, now_ms: u64, on: bool) {
        self.outputs.awaited = false;
        (self.outputs.offered, self.outputs.offered_ms) = (on, now_ms);
    }

    /// The sound outputs the system has now, but for the engine's own card. One not known yet
    /// gets a block of numbers; one that is known is found again by its ID, or else by its name
    /// (a spare), where that means one alone and the known one has been away for
    /// [`SPARE_AFTER_MS`]. True: one waits for that, and this is to be asked again.
    pub fn outputs_seen(&mut self, now_ms: u64, unix_ms: u64, seen: &[SeenOutput]) -> bool {
        let before = self.patch.known_outputs.clone();
        let listed = seen.iter().filter(|o| !o.id.is_empty() && o.channels > 0);
        let seen: Vec<SeenOutput> = listed
            .map(|o| SeenOutput {
                id: output_key(&o.id),
                name: clean(&o.name),
                channels: o.channels.min(BLOCK_OUTPUTS),
                twice: o.twice,
            })
            .collect();
        if !seen.is_empty() {
            self.card_within_its_block(now_ms, unix_ms);
        }
        let mut waits = false;
        for output in &seen {
            match self.know(now_ms, unix_ms, output, &seen) {
                Found::Here => {}
                Found::Waits => waits = true,
                Found::NoPlace => self.say_full(unix_ms, &output.name),
            }
        }
        if self.patch.check_outputs().is_err() {
            // Never kept: a patch file that isn't read again would take every route with it.
            self.patch.known_outputs = before.clone();
        }
        let routed = |k: &KnownOutput| {
            let mut maps = self.patch.subscriptions.iter().flat_map(|s| &s.map);
            maps.any(|m| block_of(m.output) == k.block)
        };
        // The one it was is back with columns of its own, and nothing is routed to its spare.
        let back = |k: &KnownOutput| seen.iter().any(|s| k.was.as_ref() == Some(&s.id));
        let done = self.patch.known_outputs.iter();
        let done: Vec<bool> = done.map(|k| back(k) && !routed(k)).collect();
        for (known, _) in (self.patch.known_outputs.iter_mut().zip(done)).filter(|(_, d)| *d) {
            known.was = None;
        }
        let mut told = false;
        for known in &self.patch.known_outputs {
            if known.block == SPEAKERS_BLOCK {
                continue;
            }
            let now = self.outputs.now.entry(known.block).or_default();
            let is = seen.iter().find(|s| s.id == known.id);
            told |= now.there != is.is_some();
            now.is(now_ms, is.is_some());
            if let Some(is) = is {
                now.name.clone_from(&is.name);
                told |= std::mem::replace(&mut now.twice, is.twice) != is.twice;
                told |= now.has_now(now_ms, is.channels);
            }
            let alike = seen.iter().filter(|s| s.name == known.name).count();
            now.alike = if is.is_some() { 0 } else { alike };
            let was = known.was.as_ref();
            now.was_back = was.is_some_and(|w| seen.iter().any(|s| s.id == *w));
        }
        let known = &self.patch.known_outputs;
        self.outputs
            .now
            .retain(|block, _| known.iter().any(|k| k.block == *block));
        if *known != before {
            self.patch.version = self.patch.file_version();
            // With more outputs than are kept, those that nothing is routed to take each other's
            // place at every look: that is not written, only what a route depends on.
            let turnover = std::mem::take(&mut self.outputs.turnover);
            let kept = |all: &[KnownOutput]| -> Vec<KnownOutput> {
                let routed = all.iter().filter(|k| self.has_route(k.block));
                routed.cloned().collect()
            };
            if !turnover || kept(&before) != kept(&self.patch.known_outputs) {
                self.save_remembered(now_ms, unix_ms);
            }
            told = true;
        }
        if told {
            self.notices.push(Notice::Ports);
        }
        self.look_at_outputs(now_ms, unix_ms);
        waits
    }

    /// An output that is there finds its block, or gets one.
    fn know(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        output: &SeenOutput,
        seen: &[SeenOutput],
    ) -> Found {
        let mut all = self.patch.known_outputs.iter();
        let mut spare = false;
        let block = match all.find(|k| k.id == output.id).map(|k| k.block) {
            Some(block) => Some(block),
            None => match self.stands_in(now_ms, output, seen) {
                StandsIn::For(block) => {
                    spare = true;
                    Some(block)
                }
                StandsIn::Waits => return Found::Waits,
                StandsIn::No => None,
            },
        };
        let channels = usize::from(output.channels);
        let routed = block.is_some_and(|b| self.has_route(b));
        if let Some(block) = block {
            let more = {
                let known = self.patch.known_outputs.iter();
                known
                    .clone()
                    .find(|k| k.block == block)
                    .map_or(0, |k| channels.saturating_sub(k.outputs.len()))
            };
            let more = more.min(self.room_for(more, block, seen));
            let mut all = self.patch.known_outputs.iter_mut();
            let Some(known) = all.find(|k| k.block == block && block != SPEAKERS_BLOCK) else {
                return Found::NoPlace;
            };
            for (n, name) in (1..).zip(known.outputs.iter_mut()) {
                // One a person has not named goes by the device's name.
                if *name == output_name(&known.name, n) {
                    *name = output_name(&output.name, n);
                }
            }
            // Fewer channels than before (another profile): the numbers of the rest stay known.
            let had = known.outputs.len();
            known.outputs.extend(names(&output.name, had, had + more));
            if spare {
                let before = std::mem::take(&mut known.id);
                let was = known.was.take().unwrap_or(before);
                known.was = Some(was).filter(|was| routed && *was != output.id);
                known.id.clone_from(&output.id);
                let is = known.was.is_some();
                self.outputs.now.entry(block).or_default().spare = is;
                if is {
                    let line = entry!(
                        Warn,
                        Sound,
                        "{}: another device of that name is here in its place (a spare, or the same one in another socket): what is routed to it plays on that",
                        line::sound_card(&output.name)
                    );
                    self.say(unix_ms, 0, line);
                }
            } else {
                known.name.clone_from(&output.name);
            }
            return Found::Here;
        }
        let Some(block) = self.free_block(channels, seen) else {
            return Found::NoPlace;
        };
        self.patch.known_outputs.push(KnownOutput {
            block,
            id: output.id.clone(),
            name: output.name.clone(),
            was: None,
            outputs: names(&output.name, 0, channels).collect(),
        });
        self.patch.known_outputs.sort_by_key(|k| k.block);
        self.outputs.now.remove(&block);
        Found::Here
    }

    /// Whether an output that is not known stands in for a known one that is away: it has its
    /// name, and no other has, there or remembered. One that is known has numbers of its own, and
    /// is never taken for another.
    fn stands_in(&self, now_ms: u64, output: &SeenOutput, seen: &[SeenOutput]) -> StandsIn {
        let all = &self.patch.known_outputs;
        let mut named = all.iter().filter(|k| {
            k.block != SPEAKERS_BLOCK && k.name == output.name && !output.name.is_empty()
        });
        let (Some(one), None) = (named.next(), named.next()) else {
            return StandsIn::No;
        };
        let alone = seen.iter().filter(|s| s.name == output.name).count() == 1 && !output.twice;
        if !alone || seen.iter().any(|s| s.id == one.id) {
            return StandsIn::No;
        }
        // The very one it was before a spare came.
        if one.was.as_ref() == Some(&output.id) {
            return StandsIn::For(one.block);
        }
        // Two alike plugged in together, or found one by one at a start, are not each other's
        // spare: the known one has its time to come.
        let now = self.outputs.now.get(&one.block);
        let gone = now.map(|n| {
            if n.there {
                now_ms
            } else {
                n.gone_ms.unwrap_or(0)
            }
        });
        let gone = gone.unwrap_or(0).max(self.outputs.offered_ms);
        match now_ms.saturating_sub(gone) >= SPARE_AFTER_MS {
            true => StandsIn::For(one.block),
            false => StandsIn::Waits,
        }
    }

    fn say_full(&mut self, unix_ms: u64, name: &str) {
        if !std::mem::replace(&mut self.outputs.full, true) {
            let line = entry!(
                Warn,
                Sound,
                "the sound output {} is not offered: no more than {} with {} channels are, and the others are there or in use",
                line::sound_card(name),
                MAX_KNOWN_OUTPUTS,
                MAX_KNOWN_CHANNELS
            );
            self.say(unix_ms, 0, line);
        }
    }

    /// The first [`BLOCK_OUTPUTS`] of a card that has more: the numbers after those are other
    /// sound outputs'.
    pub(super) fn card_within_its_block(&mut self, now_ms: u64, unix_ms: u64) {
        let most = usize::from(BLOCK_OUTPUTS);
        if !self.patch.known_outputs.is_empty() || self.patch.outputs.len() <= most {
            return;
        }
        self.patch.outputs.truncate(most);
        let mut changed = Vec::new();
        for s in &mut self.patch.subscriptions {
            let had = s.map.len();
            s.map.retain(|m| m.output <= BLOCK_OUTPUTS);
            if s.map.len() < had {
                changed.push(s.id);
            }
        }
        let line = entry!(
            Warn,
            Sound,
            "the sound card is used up to its output {}: routes on its others are gone",
            most
        );
        self.say(unix_ms, 0, line);
        for id in changed {
            self.upsert(now_ms, unix_ms, id);
        }
    }

    /// How many of `more` channels the known outputs may still get; those that are not there and
    /// have nothing routed give theirs up, but for `block`'s.
    fn room_for(&mut self, more: usize, block: u8, seen: &[SeenOutput]) -> usize {
        loop {
            let all = &self.patch.known_outputs;
            let taken: usize = all.iter().map(|k| k.outputs.len()).sum();
            let room = MAX_KNOWN_CHANNELS.saturating_sub(taken);
            if room >= more || !self.forget_one(block, seen) {
                return room;
            }
        }
    }

    /// Whether the Speakers have a place among the known outputs. The engine offers them before it
    /// tells of any other, so they do.
    pub(super) fn room_for_speakers(&mut self, channels: usize) -> bool {
        let all = self.patch.known_outputs.iter();
        let there = all.filter(|k| self.is_there(k.block));
        let seen = |k: &KnownOutput| SeenOutput {
            id: k.id.clone(),
            ..SeenOutput::default()
        };
        let there: Vec<SeenOutput> = there.map(seen).collect();
        self.room_for(channels, SPEAKERS_BLOCK, &there) >= channels
    }

    /// Forgets an output that is not there and has nothing routed to it, but for `block`'s.
    fn forget_one(&mut self, block: u8, seen: &[SeenOutput]) -> bool {
        let unused = |k: &KnownOutput| {
            let there = seen.iter().any(|s| s.id == k.id);
            k.block != SPEAKERS_BLOCK && k.block != block && !there && !self.has_route(k.block)
        };
        let Some(at) = self.patch.known_outputs.iter().position(unused) else {
            return false;
        };
        let gone = self.patch.known_outputs.remove(at);
        self.outputs.now.remove(&gone.block);
        self.outputs.turnover = true;
        true
    }

    /// A block for a new output of `channels`. When all are taken, one that is not there and has
    /// nothing routed to it gives its own up.
    fn free_block(&mut self, channels: usize, seen: &[SeenOutput]) -> Option<u8> {
        loop {
            let all = &self.patch.known_outputs;
            let taken: usize = all.iter().map(|k| k.outputs.len()).sum();
            let last = SPEAKERS_BLOCK + MAX_KNOWN_OUTPUTS as u8 - 1;
            let free = (SPEAKERS_BLOCK + 1..=last).find(|b| all.iter().all(|k| k.block != *b));
            if let Some(block) = free.filter(|_| taken + channels <= MAX_KNOWN_CHANNELS) {
                return Some(block);
            }
            if !self.forget_one(SPEAKERS_BLOCK, seen) {
                return None;
            }
        }
    }

    /// What is remembered of the Speakers.
    pub fn speakers_were(&self) -> &SpeakersWere {
        &self.speakers
    }

    /// Remembers it from now on: beside the patch file, where that is written.
    pub fn remember_speakers(&mut self, unix_ms: u64, were: SpeakersWere) {
        if self.speakers == were {
            return;
        }
        self.speakers = were;
        if self.store_mode() != Mode::Normal {
            return;
        }
        if let Err(e) = speakers::save(&self.speakers_path, &self.speakers) {
            if !std::mem::replace(&mut self.outputs.not_kept, true) {
                let file = line::path(&self.speakers_path);
                let line = entry!(
                    Warn,
                    File,
                    "{} could not be written: {}",
                    file,
                    line::other(e)
                );
                self.say(unix_ms, 0, line);
            }
        }
    }

    /// What plays on App was heard on the speakers, and the computer has shown no sound output
    /// yet: nobody has logged in, say. Its routes are made on the Speakers once there is one,
    /// however late, and until then that is said.
    pub fn speakers_awaited(&mut self, now_ms: u64, unix_ms: u64) {
        let app = self.speakers.app_heard && self.routes_on_app(false);
        if self.outputs.awaited || !app {
            return;
        }
        self.outputs.awaited = true;
        self.say(
            unix_ms,
            0,
            "this computer shows no sound output yet: what plays on the card's outputs 1 and 2 is routed to its Speakers too as soon as there is one (somebody logs in, say)",
        );
        self.look_at_outputs(now_ms, unix_ms);
    }

    /// Whether a stream is routed to the card's first two outputs; with `on`, one that is on.
    fn routes_on_app(&self, on: bool) -> bool {
        let subs = self.patch.subscriptions.iter().filter(|s| s.enabled || !on);
        subs.flat_map(|s| &s.map).any(|m| m.output <= 2)
    }

    /// This engine runs without the computer's speakers (`--no-speakers`): what plays on App is
    /// not heard on them, and so never made to be later.
    pub fn app_not_heard(&mut self, unix_ms: u64) {
        let were = SpeakersWere {
            app_heard: false,
            ..self.speakers.clone()
        };
        self.remember_speakers(unix_ms, were);
    }

    /// The output the Speakers are now, by its name, and whether it is there.
    pub fn speakers_are(&mut self, now_ms: u64, unix_ms: u64, name: &str, there: bool) {
        let now = self.outputs.now.entry(SPEAKERS_BLOCK).or_default();
        let name = clean(name);
        if (now.there, &now.name) != (there, &name) {
            now.is(now_ms, there);
            now.name = name;
            // Another device, maybe: how many outputs it has is known once it is open.
            now.has = None;
            self.notices.push(Notice::Ports);
        }
        self.look_at_outputs(now_ms, unix_ms);
    }

    /// The output a person may send the Speakers to, by its ID and its name: the one the computer
    /// uses now, or where that is none, or Route's own card, the one it ranks highest.
    pub fn computer_uses(&mut self, output: Option<(&str, &str)>) {
        let output = output.map(|(id, name)| (id.to_string(), clean(name)));
        if self.outputs.used != output {
            self.outputs.used = output;
            self.notices.push(Notice::Ports);
        }
    }

    /// How the output of `block` fares, as the engine finds.
    pub fn output_is(&mut self, now_ms: u64, unix_ms: u64, block: u8, state: OutputState) {
        let now = self.outputs.now.entry(block).or_default();
        if now.state != state {
            now.state = state;
            self.notices.push(Notice::Ports);
            self.look_at_outputs(now_ms, unix_ms);
        }
    }

    /// The device open for `block` has this many outputs, whatever the system said of it.
    pub fn output_has(&mut self, now_ms: u64, unix_ms: u64, block: u8, channels: u16) {
        let now = self.outputs.now.entry(block).or_default();
        if now.has_now(now_ms, channels) {
            self.notices.push(Notice::Ports);
            self.look_at_outputs(now_ms, unix_ms);
        }
    }

    /// Whether the engine's own card is there, where the engine plays on others too.
    pub fn card_is(&mut self, now_ms: u64, unix_ms: u64, there: bool) {
        if self.card_away() == there {
            self.outputs.card_away = (!there).then_some(now_ms);
            self.notices.push(Notice::Ports);
            self.look_at_outputs(now_ms, unix_ms);
        }
    }

    pub fn card_away(&self) -> bool {
        self.outputs.card_away.is_some()
    }

    fn is_there(&self, block: u8) -> bool {
        self.outputs.now.get(&block).is_some_and(|n| n.there)
    }

    /// Whether any stream, on or off, is routed to an output of `block`.
    fn has_route(&self, block: u8) -> bool {
        let maps = self.patch.subscriptions.iter().flat_map(|s| &s.map);
        maps.into_iter().any(|m| block_of(m.output) == block)
    }

    fn has_enabled_route(&self, block: u8) -> bool {
        let on = self.patch.subscriptions.iter().filter(|s| s.enabled);
        on.flat_map(|s| &s.map).any(|m| block_of(m.output) == block)
    }

    /// What the engine's own card is called beside others: programs use a virtual one.
    pub fn card_word(&self) -> &'static str {
        match self.patch.card {
            Some(_) => "App",
            None => "Card",
        }
    }

    /// The blocks a stream that is on is routed to: those the engine opens.
    pub fn blocks_in_use(&self) -> BTreeSet<u8> {
        let on = self.patch.subscriptions.iter().filter(|s| s.enabled);
        let blocks = on.flat_map(|s| &s.map).map(|m| block_of(m.output));
        blocks.filter(|b| *b > 0).collect()
    }

    /// How many outputs of a known one are listed: all, or those it has now, if nothing is routed
    /// to the rest and it has been so for a while. The Speakers are never away from the list: a
    /// person sends them on there.
    fn lists(&self, now_ms: u64, known: &KnownOutput) -> usize {
        let (block, all) = (known.block, known.outputs.len());
        let now = self.outputs.now.get(&block);
        let lately = |since: Option<u64>| {
            since.is_some_and(|at| now_ms.saturating_sub(at) < LISTED_AFTER_MS)
        };
        if !self.outputs.offered {
            return 0;
        }
        let has = now.and_then(|n| n.has).map_or(all, usize::from).min(all);
        if self.is_there(block) && has < all && !lately(now.and_then(|n| n.fewer_ms)) {
            let maps = self.patch.subscriptions.iter().flat_map(|s| &s.map);
            let beyond = |m: &MapEntry| m.output >= known.first() + has as u16;
            let mut of = maps.filter(|m| block_of(m.output) == block);
            return if of.any(beyond) { all } else { has };
        }
        let listed = block == SPEAKERS_BLOCK
            || self.is_there(block)
            || self.has_route(block)
            || lately(now.and_then(|n| n.gone_ms));
        if listed {
            all
        } else {
            0
        }
    }

    /// Whether controllers are told of this output, and so may route to it or take a route off.
    pub(super) fn lists_output(&self, output: u16) -> bool {
        let (block, at) = (block_of(output), output.saturating_sub(1) % BLOCK_OUTPUTS);
        let listed = |(b, n): &(u8, usize)| *b == block && usize::from(at) < *n;
        self.patch.has_output(output) && (block == 0 || self.outputs.listed.iter().any(listed))
    }

    /// The outputs beside the card that are listed, in the order of their numbers, each with
    /// the names of those of its channels that are.
    pub fn listed_outputs(&self) -> impl Iterator<Item = (&KnownOutput, &[String])> {
        let known = self.patch.known_outputs.iter();
        known.filter_map(|k| {
            let listed = self.outputs.listed.iter().find(|(b, _)| *b == k.block)?;
            Some((k, &k.outputs[..listed.1.min(k.outputs.len())]))
        })
    }

    /// What is measured while somebody watches the levels.
    pub fn level_plan(&self) -> LevelPlan {
        let more = self.listed_outputs().map(|(k, n)| (k.first(), n.len()));
        LevelPlan::with(&self.patch, more.collect())
    }

    /// A person has the Speakers, silent now, play on the output with the ID `id`, which the
    /// computer used as they read it. The engine takes it at its next pass, and asks again.
    pub fn move_speakers(&mut self, id: String) -> bool {
        let used = self.outputs.used.as_ref().is_some_and(|(u, _)| *u == id);
        let may = used && self.speakers_silent();
        if may {
            self.outputs.moves = Some(id);
        }
        may
    }

    /// Whether the Speakers are not here, or could not be opened: only then are they moved.
    fn speakers_silent(&self) -> bool {
        let silent = |g: &OutputGroup| !g.there || matches!(g.state, OutputState::Failed(_));
        let mut groups = self.output_groups().into_iter();
        groups.any(|g| g.block == SPEAKERS_BLOCK && g.only.is_none() && silent(&g))
    }

    /// Where the Speakers are to go, if they were sent and are still silent: once.
    pub fn take_move(&mut self) -> Option<String> {
        let to = self.outputs.moves.take();
        to.filter(|_| self.speakers_silent())
    }

    /// Whether what is there of a known output is its spare, which is said.
    fn is_spare(&self, known: &KnownOutput) -> bool {
        let now = self.outputs.now.get(&known.block);
        known.was.is_some() && now.is_some_and(|n| n.spare || n.was_back)
    }

    /// The same as groups, for a controller to draw. Of a device that has fewer outputs than are
    /// listed, the rest is a second group, not there.
    pub fn output_groups(&self) -> Vec<OutputGroup> {
        let mut all = Vec::new();
        for (k, names) in self.listed_outputs() {
            let now = self.outputs.now.get(&k.block);
            let there = now.is_some_and(|n| n.there);
            let twice = there && now.is_some_and(|n| n.twice);
            let listed = names.len() as u16;
            let has = now.and_then(|n| n.has).filter(|n| there && *n < listed);
            let speakers = k.block == SPEAKERS_BLOCK;
            let group = OutputGroup {
                block: k.block,
                first: k.first(),
                channels: has.unwrap_or(listed),
                name: match twice {
                    true => format!("{} {TWICE_NAME}", k.name),
                    false if self.is_spare(k) => format!("{}{SPARE_NAME}", k.name),
                    false => k.name.clone(),
                },
                now: now.map_or(String::new(), |n| n.name.clone()),
                there,
                state: match twice {
                    true => OutputState::Failed(TWICE.to_string()),
                    false => now.map(|n| n.state.clone()).unwrap_or_default(),
                },
                next: self.outputs.used.clone().filter(|_| speakers),
                only: None,
            };
            let rest = has.map(|has| OutputGroup {
                first: group.first + has,
                channels: listed - has,
                there: false,
                state: OutputState::Ready,
                next: None,
                only: Some(has),
                ..group.clone()
            });
            all.push(group);
            all.extend(rest);
        }
        all
    }

    /// What is listed, and the alerts of what is routed to an output and not heard there: after
    /// anything that may change them, and at each tick.
    pub(super) fn look_at_outputs(&mut self, now_ms: u64, unix_ms: u64) {
        let known = self.patch.known_outputs.iter();
        let listed = known.map(|k| (k.block, self.lists(now_ms, k)));
        let listed: Vec<(u8, usize)> = listed.filter(|(_, n)| *n > 0).collect();
        if listed != self.outputs.listed {
            self.outputs.listed = listed;
            self.notices.push(Notice::Ports);
        }
        let (mut away, mut failed, mut spares) = (Vec::new(), Vec::new(), Vec::new());
        // Without other outputs a stream says so itself (no output device).
        let offered = self.outputs.offered_ms;
        let long = |since: Option<u64>| {
            let since = since.unwrap_or(offered);
            now_ms.saturating_sub(since) >= SAID_AFTER_MS
        };
        let card = self.outputs.card_away.filter(|_| self.outputs.offered);
        if card.is_some() && long(card) && self.has_enabled_route(0) {
            away.push(entry!(Error, Sound, "{} is not here", self.card_word()));
        }
        if self.outputs.awaited && self.routes_on_app(true) {
            away.push("Speakers: no sound output here yet".into());
        }
        for group in self.output_groups() {
            let mine = group.first..group.first + group.channels;
            let on = self.patch.subscriptions.iter().filter(|s| s.enabled);
            if !on.flat_map(|s| &s.map).any(|m| mine.contains(&m.output)) {
                continue;
            }
            // The Speakers are named with the device they are, where that is known.
            let name = match group.now.as_str() {
                now if group.block == SPEAKERS_BLOCK && !now.is_empty() => {
                    format!("{}: {now}", group.name)
                }
                _ => group.name,
            };
            let now = self.outputs.now.get(&group.block);
            let known = self.patch.known_outputs.iter();
            let was = known
                .clone()
                .any(|k| k.block == group.block && self.is_spare(k));
            match group.state {
                _ if group.only.is_some() => {
                    let only = group.only.unwrap_or(0);
                    let s = if only == 1 { "" } else { "s" };
                    let name = line::name(name);
                    away.push(entry!(
                        Error,
                        Sound,
                        "{} has only {} output{} now",
                        name,
                        only,
                        s
                    ));
                }
                _ if !group.there => {
                    if group.block == SPEAKERS_BLOCK && group.now.is_empty() {
                        if now_ms.saturating_sub(offered) >= CHOSEN_BY_MS {
                            away.push(entry!(
                                Error,
                                Sound,
                                "{}: no output chosen",
                                line::name(name)
                            ));
                        }
                        continue;
                    }
                    if !long(now.and_then(|n| n.gone_ms)) {
                        continue;
                    }
                    away.push(match now.map_or(0, |n| n.alike) {
                        n @ 2.. => entry!(
                            Error,
                            Sound,
                            "{} is not here, and {} others have its name",
                            line::name(name),
                            n
                        ),
                        _ => entry!(Error, Sound, "{} is not here", line::name(name)),
                    });
                }
                OutputState::Failed(why) => failed.push(entry!(
                    Error,
                    Sound,
                    "{}: {}",
                    line::name(name),
                    line::other(why)
                )),
                _ if was => {
                    let name = name.strip_suffix(SPARE_NAME).unwrap_or(&name);
                    let back = now.is_some_and(|n| n.was_back);
                    let back = if back {
                        ", and the first one is back"
                    } else {
                        ""
                    };
                    spares.push(entry!(Warn, Sound, "{}{}", line::name(name), back));
                }
                _ => {}
            }
        }
        for (kind, which) in [
            (AlertKind::OutputAway, away),
            (AlertKind::OutputFailed, failed),
            (AlertKind::SparePlays, spares),
        ] {
            let on = !which.is_empty();
            let (changes, moved) = self.health.hold(kind, on, unix_ms, Line::joined(which));
            self.take_held(unix_ms, changes, moved);
        }
    }
}

/// The block an output number is of; 0 is the engine's card.
pub fn block_of(output: u16) -> u8 {
    (output.saturating_sub(1) / BLOCK_OUTPUTS) as u8
}
