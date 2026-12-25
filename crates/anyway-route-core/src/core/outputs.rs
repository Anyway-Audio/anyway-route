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
use crate::health::AlertKind;
use crate::levels::LevelPlan;
use crate::patch::{
    KnownOutput, BLOCK_OUTPUTS, MAX_KNOWN_CHANNELS, MAX_KNOWN_OUTPUTS, SPEAKERS_BLOCK,
};

/// How long an output with nothing routed to it stays listed once it is gone.
pub const LISTED_AFTER_MS: u64 = 60_000;
/// How long an output is away before that is an alert: at a start they are found one by one.
const SAID_AFTER_MS: u64 = 1_000;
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
}

#[derive(Default)]
struct Now {
    there: bool,
    twice: bool,
    gone_ms: Option<u64>,
    state: OutputState,
    /// The device's name ("Speakers" play on another at times).
    name: String,
}

impl Now {
    fn is(&mut self, now_ms: u64, there: bool) {
        if self.there != there {
            self.gone_ms = (!there).then_some(now_ms);
        }
        self.there = there;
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
    /// The blocks listed at the last look.
    listed: Vec<u8>,
    /// The output the computer uses now: its ID and its name.
    used: Option<(String, String)>,
    /// The Speakers are to play on it: the ID a person read.
    moves: Option<String>,
    /// Said that there are more outputs than are kept.
    full: bool,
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
        (self.outputs.offered, self.outputs.offered_ms) = (on, now_ms);
    }

    /// The sound outputs the system has now, but for the engine's own card. One not known yet
    /// gets a block of numbers; one that is known is found again by its ID, or else by its name,
    /// where that means one alone.
    pub fn outputs_seen(&mut self, now_ms: u64, unix_ms: u64, seen: &[SeenOutput]) {
        let before = self.patch.known_outputs.clone();
        let mut there = BTreeSet::new();
        for output in seen {
            if output.id.is_empty() || output.channels == 0 {
                continue;
            }
            let output = SeenOutput {
                name: clean(&output.name),
                channels: output.channels.min(BLOCK_OUTPUTS),
                id: output.id.clone(),
                twice: output.twice,
            };
            if let Some(block) = self.know(unix_ms, &output, seen) {
                there.insert(block);
                let now = self.outputs.now.entry(block).or_default();
                now.name = output.name;
                if std::mem::replace(&mut now.twice, output.twice) != output.twice {
                    self.notices.push(Notice::Ports);
                }
            }
        }
        for known in &self.patch.known_outputs {
            if known.block == SPEAKERS_BLOCK {
                continue;
            }
            let now = self.outputs.now.entry(known.block).or_default();
            let is = there.contains(&known.block);
            now.is(now_ms, is);
        }
        let known = &self.patch.known_outputs;
        self.outputs
            .now
            .retain(|block, _| known.iter().any(|k| k.block == *block));
        if *known != before {
            self.patch.version = self.patch.file_version();
            self.save_remembered(now_ms, unix_ms);
            self.notices.push(Notice::Ports);
        }
        self.look_at_outputs(now_ms, unix_ms);
    }

    /// The block of an output that is there, made if it has none; None: there is no place.
    fn know(&mut self, unix_ms: u64, output: &SeenOutput, seen: &[SeenOutput]) -> Option<u8> {
        let others = |k: &&mut KnownOutput| k.block != SPEAKERS_BLOCK;
        let all = &self.patch.known_outputs;
        let by_id = all.iter().find(|k| k.id == output.id).map(|k| k.block);
        // The same name, and nobody else has it, there or remembered.
        let by_name = || {
            let mut named = all
                .iter()
                .filter(|k| k.block != SPEAKERS_BLOCK && k.name == output.name);
            let one = named.next().filter(|_| named.next().is_none())?;
            let alone = seen.iter().filter(|s| clean(&s.name) == output.name);
            let gone = seen.iter().all(|s| s.id != one.id);
            (alone.count() == 1 && gone && !output.name.is_empty()).then_some(one.block)
        };
        let block = by_id.or_else(by_name);
        let channels = usize::from(output.channels);
        if let Some(block) = block {
            let mut all = self.patch.known_outputs.iter_mut();
            let known = all.by_ref().filter(others).find(|k| k.block == block)?;
            for (n, name) in (1..).zip(known.outputs.iter_mut()) {
                // One a person has not named goes by the device's name.
                if *name == output_name(&known.name, n) {
                    *name = output_name(&output.name, n);
                }
            }
            // Fewer channels than before (another profile): the numbers of the rest stay known.
            let had = known.outputs.len();
            known.outputs.extend(names(&output.name, had, channels));
            known.id.clone_from(&output.id);
            known.name.clone_from(&output.name);
            return Some(block);
        }
        let block = self.free_block(channels, seen);
        if block.is_none() && !std::mem::replace(&mut self.outputs.full, true) {
            let line = format!(
                "the sound output {} is not offered: no more than {MAX_KNOWN_OUTPUTS} with {MAX_KNOWN_CHANNELS} channels are, and the others are there or in use",
                output.name
            );
            self.say(unix_ms, 0, line);
        }
        let block = block?;
        self.patch.known_outputs.push(KnownOutput {
            block,
            id: output.id.clone(),
            name: output.name.clone(),
            outputs: names(&output.name, 0, channels).collect(),
        });
        self.patch.known_outputs.sort_by_key(|k| k.block);
        self.outputs.now.remove(&block);
        Some(block)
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
            let unused = |k: &KnownOutput| {
                let there = seen.iter().any(|s| s.id == k.id);
                k.block != SPEAKERS_BLOCK && !there && !self.has_route(k.block)
            };
            let at = all.iter().position(unused)?;
            let gone = self.patch.known_outputs.remove(at);
            self.outputs.now.remove(&gone.block);
        }
    }

    /// The output the Speakers are now, by its name, and whether it is there.
    pub fn speakers_are(&mut self, now_ms: u64, unix_ms: u64, name: &str, there: bool) {
        let now = self.outputs.now.entry(SPEAKERS_BLOCK).or_default();
        let name = clean(name);
        if (now.there, &now.name) != (there, &name) {
            now.is(now_ms, there);
            now.name = name;
            self.notices.push(Notice::Ports);
        }
        self.look_at_outputs(now_ms, unix_ms);
    }

    /// The output the computer uses now, by its ID and its name; None: none, or Route's own card.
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

    fn lists(&self, now_ms: u64, block: u8) -> bool {
        let gone = self.outputs.now.get(&block).and_then(|n| n.gone_ms);
        self.outputs.offered
            && (self.is_there(block)
                || self.has_route(block)
                || gone.is_some_and(|at| now_ms.saturating_sub(at) < LISTED_AFTER_MS))
    }

    /// Whether controllers are told of this output, and so may route to it or take a route off.
    pub(super) fn lists_output(&self, output: u16) -> bool {
        self.patch.has_output(output)
            && (block_of(output) == 0 || self.outputs.listed.contains(&block_of(output)))
    }

    /// The outputs beside the card that are listed, in the order of their numbers.
    pub fn listed_outputs(&self) -> impl Iterator<Item = &KnownOutput> {
        let known = self.patch.known_outputs.iter();
        known.filter(|k| self.outputs.listed.contains(&k.block))
    }

    /// What is measured while somebody watches the levels.
    pub fn level_plan(&self) -> LevelPlan {
        let more = self.listed_outputs().map(|k| (k.first(), k.outputs.len()));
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
        groups.any(|g| g.block == SPEAKERS_BLOCK && silent(&g))
    }

    /// Where the Speakers are to go, if they were sent and are still silent: once.
    pub fn take_move(&mut self) -> Option<String> {
        let to = self.outputs.moves.take();
        to.filter(|_| self.speakers_silent())
    }

    /// The same as groups, for a controller to draw.
    pub fn output_groups(&self) -> Vec<OutputGroup> {
        let group = |k: &KnownOutput| {
            let now = self.outputs.now.get(&k.block);
            let twice = now.is_some_and(|n| n.twice && n.there);
            OutputGroup {
                block: k.block,
                first: k.first(),
                channels: k.outputs.len() as u16,
                name: match twice {
                    true => format!("{} {TWICE_NAME}", k.name),
                    false => k.name.clone(),
                },
                now: now.map_or(String::new(), |n| n.name.clone()),
                there: now.is_some_and(|n| n.there),
                state: match twice {
                    true => OutputState::Failed(TWICE.to_string()),
                    false => now.map(|n| n.state.clone()).unwrap_or_default(),
                },
                next: self
                    .outputs
                    .used
                    .clone()
                    .filter(|_| k.block == SPEAKERS_BLOCK),
            }
        };
        self.listed_outputs().map(group).collect()
    }

    /// What is listed, and the alerts of what is routed to an output and not heard there: after
    /// anything that may change them, and at each tick.
    pub(super) fn look_at_outputs(&mut self, now_ms: u64, unix_ms: u64) {
        let blocks = self.patch.known_outputs.iter().map(|k| k.block);
        let listed: Vec<u8> = blocks.filter(|b| self.lists(now_ms, *b)).collect();
        if listed != self.outputs.listed {
            self.outputs.listed = listed;
            self.notices.push(Notice::Ports);
        }
        let in_use = self.blocks_in_use();
        let (mut away, mut failed) = (Vec::new(), Vec::new());
        // Without other outputs a stream says so itself (no output device).
        let offered = self.outputs.offered_ms;
        let long = |since: Option<u64>| {
            let since = since.unwrap_or(offered);
            now_ms.saturating_sub(since) >= SAID_AFTER_MS
        };
        let card = self.outputs.card_away.filter(|_| self.outputs.offered);
        if card.is_some() && long(card) && self.has_enabled_route(0) {
            away.push(format!("{} is not here", self.card_word()));
        }
        for group in self.output_groups() {
            if !in_use.contains(&group.block) {
                continue;
            }
            // The Speakers are named with the device they are, where that is known.
            let name = match group.now.as_str() {
                now if group.block == SPEAKERS_BLOCK && !now.is_empty() => {
                    format!("{}: {now}", group.name)
                }
                _ => group.name,
            };
            match group.state {
                _ if !group.there => {
                    let now = self.outputs.now.get(&group.block);
                    if long(now.and_then(|n| n.gone_ms)) {
                        away.push(format!("{name} is not here"));
                    }
                }
                OutputState::Failed(why) => failed.push(format!("{name}: {why}")),
                _ => {}
            }
        }
        for (kind, which) in [
            (AlertKind::OutputAway, away),
            (AlertKind::OutputFailed, failed),
        ] {
            let on = !which.is_empty();
            let (changes, moved) = self.health.hold(kind, on, unix_ms, which.join("; "));
            self.take_held(unix_ms, changes, moved);
        }
    }
}

/// The block an output number is of; 0 is the engine's card.
pub fn block_of(output: u16) -> u8 {
    (output.saturating_sub(1) / BLOCK_OUTPUTS) as u8
}
