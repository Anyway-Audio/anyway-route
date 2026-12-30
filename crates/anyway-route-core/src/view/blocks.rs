// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Dante output blocks on the screens: each a group of columns of the matrix, under its own name, in
//! a section after all devices; a block opened; and the list of them with the engines that send them.
//!
//! **A block's channels are outputs of the engine that shows it** ([`showing`]), by numbers no sound
//! device's reach ([`output_of`]). So all that is made for outputs holds for them: folds, Focus, the lock,
//! TAKE and the trace. What such an output is to play is one call ([`Call::DanteRoute`]).
//!
//! **Every engine of a chain has every block,** and a block is drawn once: as the engine of the page has
//! it. What is said of its sound is the word of the engine that sends it, where the page reaches that.
//!
//! **What a Dante receiver plays is not known, and never said.** A route that is sent is
//! [`StatusKind::Unknown`], the grey square; one that is silent or loses audio is red, with the
//! engine's words.

use anyway_control_face::numbers::{
    dante_carrier, dante_engine_kind, dante_line, dante_rank, dante_source,
};
use anyway_control_face::wire::{
    DanteBlockChannelEntry, DanteBlockEntry, DanteBlocksEntry, DanteEngineEntry, DanteSourceEntry,
};
use serde::Serialize;

use crate::dante::document::{BLOCK_SIZES, DELAYS_MS, MOST_NUMBER};
use crate::dante::peers::TAKE_OVER_GAP_MS;
use crate::dante::place::sources_with;
use crate::ident::hex;
use crate::profile::Profile;

use super::matrix::{col_key, BlockKind, ColBlock, ColChannel, ColTarget, ReceiveDevice};
use super::status::{Status, StatusKind};
use super::take::Of;
use super::{display_name, readable, Call, Device, Port};
use crate::words::{fill, screen as words};

/// The section's name and key.
pub const SECTION: &str = "Dante out";
pub const SECTION_KEY: &str = "dante-out";
/// The member of a page's snapshot that an engine below class version 7 answers it does not have.
pub const MEMBER: &str = "danteBlocks";
/// The first number of a block's output, past every sound device's (256 each, from 1).
const FROM: u16 = 40_000;
const CHANNELS: u16 = 8;
/// Their numbers end where the outputs' do.
const _: () = assert!(MOST_NUMBER == (u16::MAX - FROM) / CHANNELS - 1);

/// The output number of channel `channel` (from 1) of the block numbered `number`; none for a number
/// no block has.
pub fn output_of(number: u16, channel: u16) -> Option<u16> {
    let ok = (1..=MOST_NUMBER).contains(&number) && (1..=CHANNELS).contains(&channel);
    ok.then(|| FROM + (number - 1) * CHANNELS + channel - 1)
}

/// Whether an output's number is a block's.
pub fn is_block(output: u16) -> bool {
    output >= FROM
}

/// The blocks `d` knows, top first.
pub fn known(d: &Device) -> &[DanteBlockEntry] {
    d.dante.as_ref().map_or(&[], |l| &l.blocks)
}

/// The block, and its channel from 1, that `output` of `d` is.
pub fn block_at(d: &Device, output: u16) -> Option<(&DanteBlockEntry, u16)> {
    let at = output.checked_sub(FROM)?;
    let (number, channel) = (at / CHANNELS + 1, at % CHANNELS + 1);
    // Of two of one number, which an alert is about, the first.
    let block = known(d).iter().find(|l| l.number == number)?;
    (usize::from(channel) <= block.channels.len()).then_some((block, channel))
}

/// What channel `channel` (from 1) is called: its label, or its number.
pub(super) fn label(block: &DanteBlockEntry, channel: u16) -> String {
    let c = block.channels.get(usize::from(channel) - 1);
    match c.map(|c| c.label.trim()).filter(|l| !l.is_empty()) {
        Some(l) => display_name(l),
        None => channel.to_string(),
    }
}

/// What an output of a block is called: "Stage amps Amp L", "Stage amps 2".
pub(super) fn output_name(block: &DanteBlockEntry, channel: u16) -> String {
    [&display_name(&block.name), " ", &label(block, channel)].concat()
}

/// `d`'s output `output`, a block's among them.
pub(super) fn port(d: &Device, output: u16) -> Option<Port> {
    if let Some((block, channel)) = block_at(d, output) {
        return Some(Port {
            index: output,
            name: output_name(block, channel),
        });
    }
    let (outputs, _) = super::ports_of(d);
    outputs.into_iter().find(|p| p.index == output)
}

/// What an output of a block plays: the stream's name, its channel, and where it goes as far as `d`
/// hears it ("" when not).
pub(super) fn plays(d: &Device, output: u16) -> Option<(String, u16, String)> {
    let (block, channel) = block_at(d, output)?;
    let s = &block.channels[usize::from(channel) - 1].source;
    if s.channel == 0 {
        return None;
    }
    let its = |x: &&anyway_control_face::wire::StreamSeenEntry| {
        x.name == s.stream && x.origin == s.origin && x.session_id == s.session
    };
    let to = d.streams_seen.iter().find(its);
    let to = to.map_or(String::new(), |x| x.destination.clone());
    Some((s.stream.clone(), s.channel, to))
}

/// The call that makes `output`, a block's, play `to`, or nothing; none when it does already.
pub(super) fn call(d: &Device, output: u16, to: Option<&Of>) -> Result<Option<Call>, String> {
    readable(d)?;
    let (block, channel) =
        block_at(d, output).ok_or("this engine has no such Dante output block")?;
    let had = &block.channels[usize::from(channel) - 1].source;
    let source = match to {
        None => DanteSourceEntry::default(),
        Some(of) => {
            // By whose it is: the name alone would take whoever has it.
            let mut its = d.streams_seen.iter().filter(|s| s.name == of.name);
            let one = its
                .clone()
                .find(|s| s.destination == of.destination)
                .or_else(|| its.next().filter(|_| of.destination.is_empty()));
            let known = had.stream == of.name && of.destination.is_empty();
            match one {
                Some(s) => DanteSourceEntry {
                    stream: s.name.clone(),
                    origin: s.origin.clone(),
                    session: s.session_id,
                    channel: of.channel,
                },
                None if known => DanteSourceEntry {
                    channel: of.channel,
                    ..had.clone()
                },
                None => {
                    let (name, d) = (display_name(&of.name), &d.name);
                    return Err([d, " does not hear ", &name, " on the network"].concat());
                }
            }
        }
    };
    Ok((source != *had).then_some(Call::DanteRoute {
        uid: block.uid,
        channel,
        source,
    }))
}

/// Whether both have the blocks of one system.
#[inline(never)]
fn one_system(a: &Device, b: &Device) -> bool {
    let of = |d: &Device| d.dante.as_ref().map(|l| l.system).filter(|s| *s != [0; 16]);
    of(a).is_some() && of(a) == of(b)
}

/// Whether `d` is the engine whose copy of its system's blocks is drawn and changed: the engine of the
/// page (`home`), else the first the page reaches, else the first by its last word.
#[inline(never)]
pub(super) fn is_shown(devices: &[&Device], d: &Device, home: Option<&str>) -> bool {
    if known(d).is_empty() {
        return false;
    }
    let rank = |x: &Device| (!x.reachable, Some(x.id.as_str()) != home);
    let its = devices
        .iter()
        .filter(|x| one_system(x, d) && !known(x).is_empty());
    let first = its.min_by_key(|x| rank(x));
    first.is_none_or(|x| x.id == d.id)
}

/// The engine whose word on the sound of `block` holds, and its copy of it: the one that sends it, where
/// the page reaches that; else `d`.
fn teller<'a>(
    devices: &[&'a Device],
    d: &'a Device,
    block: &'a DanteBlockEntry,
) -> (&'a Device, &'a DanteBlockEntry) {
    let sends = |b: &&DanteBlockEntry| b.uid == block.uid && b.state == dante_line::SENDING;
    if !sends(&block) {
        for x in devices.iter().filter(|x| x.reachable && one_system(x, d)) {
            if let Some(b) = known(x).iter().find(sends) {
                return (x, b);
            }
        }
    }
    (d, block)
}

/// Whether an engine is known to send the block: the teller's own word, or whom it names.
fn is_sent(block: &DanteBlockEntry) -> bool {
    [dante_line::SENDING, dante_line::NOT_OUR_TURN].contains(&block.state)
        || block.sender != [0; 16]
}

/// The name of engine `id`, as the chain of `l` has it.
fn engine_name(l: &DanteBlocksEntry, id: &[u8; 16]) -> String {
    let c = l.chain.iter().find(|c| c.device_id == *id);
    match c.map(|c| display_name(&c.name)).filter(|n| !n.is_empty()) {
        Some(n) => n,
        None => words::DANTE_ANOTHER_ENGINE.to_string(),
    }
}

/// The state of what channel `channel` of a block carries, in the engine's words.
pub(super) fn status(
    devices: &[&Device],
    d: &Device,
    block: &DanteBlockEntry,
    channel: u16,
) -> Status {
    let (_, told) = teller(devices, d, block);
    let c = told.channels.get(usize::from(channel) - 1);
    let (state, text) = c.map_or((dante_source::UNKNOWN, ""), |c| (c.state, c.text.as_str()));
    let not_known = words::DANTE_NOT_REPORTED.to_string();
    let sends = told.state == dante_line::SENDING;
    let (kind, words, reason) = match state {
        _ if !d.reachable => (
            StatusKind::Unknown,
            "State unknown",
            "the page cannot reach this engine now".to_string(),
        ),
        // By an engine that the page does not reach, whose sources are not known here.
        _ if !sends && is_sent(told) => {
            let l = d.dante.as_ref();
            let name = l.map_or(String::new(), |l| engine_name(l, &block.sender));
            let why = fill(words::DANTE_SENT_BY, &[("computer", &name)]);
            (
                StatusKind::Unknown,
                "Sent",
                [&why, "; ", &not_known].concat(),
            )
        }
        _ if !sends && !told.text.is_empty() => (StatusKind::NoSound, "Silent", told.text.clone()),
        dante_source::SENT if text.is_empty() => (StatusKind::Unknown, "Sent", not_known),
        dante_source::SENT | dante_source::MAY_BE_ANOTHER => {
            (StatusKind::Dropouts, "Sent", text.to_string())
        }
        dante_source::NONE => (StatusKind::Unknown, "Starting", String::new()),
        dante_source::UNKNOWN if text.is_empty() => {
            (StatusKind::Unknown, "Starting", String::new())
        }
        _ => (StatusKind::NoSound, "Silent", text.to_string()),
    };
    Status {
        kind,
        words: words.to_string(),
        reason,
        heard_ms: None,
    }
}

/// Whether a channel that something is routed to is silent.
fn is_mute(c: &DanteBlockChannelEntry) -> bool {
    use dante_source::{MAY_BE_ANOTHER, SENT};
    c.source.channel > 0 && c.state > SENT && c.state != MAY_BE_ANOTHER
}

/// A block's state in one sentence, and whether it is a fault.
fn state_words(devices: &[&Device], d: &Device, block: &DanteBlockEntry) -> (String, bool) {
    let name = |x: &Device| display_name(&x.shown_name());
    if !d.reachable {
        let of = &[("computer", &*name(d))];
        return (fill(words::DANTE_ENGINE_AWAY, of), true);
    }
    let (at, told) = teller(devices, d, block);
    if told.state != dante_line::SENDING {
        return match told.state {
            _ if is_sent(told) => (words::DANTE_SENT.to_string(), false),
            _ if !told.text.is_empty() => (told.text.clone(), true),
            dante_line::NO_CLOCK => {
                let of = &[("computer", &*name(at))];
                (fill(words::DANTE_ENGINE_NO_CLOCK, of), true)
            }
            _ => (words::DANTE_STARTING.to_string(), false),
        };
    }
    let routed = || {
        (1u16..)
            .zip(&told.channels)
            .filter(|(_, c)| c.source.channel > 0)
    };
    // What is silent first, then what is in doubt.
    let fault = routed()
        .find(|(_, c)| is_mute(c))
        .or_else(|| routed().find(|(_, c)| !c.text.is_empty()));
    match fault {
        Some((n, c)) => {
            let of = &[("channel", &*label(told, n)), ("why", &c.text)];
            let sentence = match is_mute(c) {
                true => words::DANTE_CHANNEL_SILENT,
                false => words::DANTE_CHANNEL_DOUBT,
            };
            (fill(sentence, of), true)
        }
        None if routed().next().is_none() => (words::DANTE_SENT_NOTHING.to_string(), false),
        None => (words::DANTE_SENT.to_string(), false),
    }
}

/// The column groups of the blocks that `d` shows ([`is_shown`]), top first.
pub(super) fn devices(all: &[&Device], d: &Device, home: Option<&str>) -> Vec<ReceiveDevice> {
    if !is_shown(all, d, home) {
        return Vec::new();
    }
    let of = |block: &DanteBlockEntry| {
        let key = [&d.id, "\u{1}block ", &hex(&block.uid)].concat();
        let channels = (1..=block.channels.len() as u16).filter_map(|n| {
            let index = output_of(block.number, n)?;
            Some(ColChannel {
                key: col_key(&d.id, index),
                n,
                label: label(block, n),
                short: n.to_string(),
                target: ColTarget::Output {
                    device: d.id.clone(),
                    index,
                },
            })
        });
        let (words, bad) = state_words(all, d, block);
        ReceiveDevice {
            name: display_name(&block.name),
            place: String::new(),
            located: SECTION.to_string(),
            reachable: d.reachable,
            ready: d.reachable,
            orphans: Vec::new(),
            notes: Vec::new(),
            inputs: Vec::new(),
            blocks: vec![ColBlock {
                key: [&key, "\u{1}outputs"].concat(),
                kind: BlockKind::DanteOut,
                name: ["DANTE · ", &size(block)].concat(),
                words,
                gone: bad,
                more: false,
                channels: channels.collect(),
            }],
            key,
        }
    };
    let mut out: Vec<ReceiveDevice> = Vec::new();
    for x in known(d).iter().map(of) {
        if out.iter().all(|o| o.key != x.key) {
            out.push(x);
        }
    }
    out
}

/// Every stream's key ([`super::stream_key`]'s name and destination) that is a block of `devices`: no
/// source of anything, so not among the Send rows.
pub(super) fn is_a_block(devices: &[&Device], destination: &str) -> bool {
    let group = destination.rsplit_once(':').map_or(destination, |x| x.0);
    let mut all = devices.iter().flat_map(|d| known(d));
    all.any(|l| l.group == group)
}

/// "8 ch".
fn size(block: &DanteBlockEntry) -> String {
    let n = block.channels.len().to_string();
    fill(words::DANTE_SIZE, &[("channels", &n)])
}

/// An engine that can be chosen: its device ID in hexadecimal digits, and its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Engine {
    pub id: String,
    pub name: String,
}

/// A source that a channel has, to be given again as it is: a person says that it is the right one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Right {
    /// Of the block.
    pub channel: u16,
    pub stream: String,
    pub origin: String,
    /// In decimal digits.
    pub session: String,
    pub from: u16,
}

/// A block, opened.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockView {
    /// 32 hexadecimal digits; "": there is no such block (any more).
    pub uid: String,
    pub name: String,
    pub size: u16,
    /// A person's own, "" where there is none.
    pub labels: Vec<String>,
    pub address: String,
    /// The device ID of its home, one of `homes`.
    pub home: String,
    /// The engine that sends it now; "" when none does.
    pub sender: String,
    pub delay_ms: u16,
    pub delays_ms: [u16; 2],
    pub state: String,
    pub bad: bool,
    /// What to do in Dante Controller, once, four texts a step: where, what, the value, a remark.
    pub steps: Vec<String>,
    pub help: String,
    pub homes: Vec<Engine>,
    /// Asked before it is removed.
    pub remove_ask: String,
    /// The sources that another device than the one chosen stands for, or may.
    pub right: Vec<Right>,
    /// The engine that is asked, by its key; and whether it can be now.
    pub engine: String,
    pub reachable: bool,
}

/// A block in the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockRow {
    pub uid: String,
    /// 1 is the top: kept first.
    pub place: u16,
    pub name: String,
    pub size: String,
    /// "Pi 2"; "home Pi 2 · sent by Rack PC"; "home Pi 2" while nobody sends it.
    pub sent_by: String,
    pub state: String,
    pub bad: bool,
}

/// What a new block can be.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddForm {
    pub sizes: Vec<u16>,
    /// The engines with room, and the one suggested.
    pub homes: Vec<Engine>,
    pub home: String,
    /// Why none can be added now ("" when one can).
    pub why_not: String,
}

/// An engine of the chain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainRow {
    pub device_id: String,
    pub name: String,
    /// "node", "conductor" or "".
    pub kind: &'static str,
    /// "primary", "secondary" or "".
    pub rank: &'static str,
    pub state: String,
    pub bad: bool,
    /// "sends 2", and what of its room is taken.
    pub sends: String,
    pub limits: String,
    /// That it is too old for blocks; else "".
    pub update: String,
    /// Asked before it takes over what it can; "": that is not offered.
    pub take_over: String,
}

/// Whether Rebalance would do anything, and what is asked first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rebalance {
    pub offered: bool,
    pub question: String,
}

/// The section "Dante out" under the matrix.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DanteOut {
    /// The engine that is asked, by its key; "" when none has blocks to give, and there is no section.
    pub engine: String,
    pub list: Vec<BlockRow>,
    pub hint: &'static str,
    /// Of the engine that is asked.
    pub limits: String,
    pub add: AddForm,
    pub chain: Vec<ChainRow>,
    /// The engines the page reaches that are not in the chain, and could be.
    pub others: Vec<Engine>,
    pub rebalance: Rebalance,
    /// What a person has to know of engines outside the chain, a sentence each.
    pub notes: Vec<String>,
}

/// A new order of the blocks, before it is sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reorder {
    /// A block that is silent takes the place of one that plays: asked first ("": nothing to ask).
    pub take_over: bool,
    pub question: String,
}

/// An engine of the chain with what it has.
struct Has<'a> {
    entry: &'a DanteEngineEntry,
    /// The blocks whose home it is, and their channels.
    blocks: u16,
    channels: u16,
}

impl Has<'_> {
    fn is_here(&self) -> bool {
        self.entry.state != dante_carrier::NOT_HERE
    }
    /// It would send a block given to it.
    fn is_able(&self) -> bool {
        [dante_carrier::SENDS, dante_carrier::READY].contains(&self.entry.state)
    }
    fn free_channels(&self) -> u16 {
        match self.blocks < self.entry.max_blocks {
            true => self.entry.max_channels.saturating_sub(self.channels),
            false => 0,
        }
    }
    fn limits(&self) -> String {
        let of = [
            self.blocks,
            self.entry.max_blocks,
            self.channels,
            self.entry.max_channels,
        ];
        let [blocks, most, channels, most_channels] = of.map(|n| n.to_string());
        fill(
            words::DANTE_LIMITS,
            &[
                ("blocks", &blocks),
                ("most", &most),
                ("channels", &channels),
                ("most_channels", &most_channels),
            ],
        )
    }
}

fn wide(block: &DanteBlockEntry) -> u16 {
    block.channels.len() as u16
}

fn has<'a>(l: &'a DanteBlocksEntry, entry: &'a DanteEngineEntry) -> Has<'a> {
    let its = l.blocks.iter().filter(|b| b.home == entry.device_id);
    let (blocks, channels) = its.fold((0, 0), |(n, c), b| (n + 1, c + wide(b)));
    Has {
        entry,
        blocks,
        channels,
    }
}

fn own_id(d: &Device) -> Option<[u8; 16]> {
    d.info.as_ref().map(|i| i.aid).filter(|a| *a != [0; 16])
}

fn chosen(entry: &DanteEngineEntry) -> Engine {
    Engine {
        id: hex(&entry.device_id),
        name: display_name(&entry.name),
    }
}

/// "Stage amps", "Stage amps and Monitors", "Stage amps, Monitors and 3 more".
fn some_of(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => fill(words::DANTE_TWO, &[("a", a), ("b", b)]),
        [a, b, c] => fill(words::DANTE_TWO, &[("a", &[a, ", ", b].concat()), ("b", c)]),
        [a, b, rest @ ..] => fill(
            words::DANTE_MORE,
            &[
                ("a", &[a, ", ", b].concat()),
                ("count", &rest.len().to_string()),
            ],
        ),
    }
}

fn gap() -> String {
    TAKE_OVER_GAP_MS.to_string()
}

/// The blocks that engine `to` would send from its Take over now on, and another or none sends now: as the
/// engine makes itself their home, top first, while it has room.
fn would_take(l: &DanteBlocksEntry, to: &Has) -> Vec<String> {
    let (mut blocks, mut channels) = (to.blocks, to.channels);
    let mut out = Vec::new();
    for b in &l.blocks {
        let its = b.home == to.entry.device_id;
        let (more, all) = (blocks + 1, channels + wide(b));
        if !its && (more > to.entry.max_blocks || all > to.entry.max_channels) {
            continue;
        }
        if !its {
            (blocks, channels) = (more, all);
        }
        if b.sender != to.entry.device_id {
            out.push(display_name(&b.name));
        }
    }
    out
}

fn take_over_ask(l: &DanteBlocksEntry, to: &Has) -> String {
    if to.entry.kind != dante_engine_kind::CONDUCTOR || !to.is_able() {
        return String::new();
    }
    let names = would_take(l, to);
    let sentence = match names.len() {
        0 => return String::new(),
        1 => words::DANTE_TAKE_OVER_ONE,
        _ => words::DANTE_TAKE_OVER_ASK,
    };
    let (name, ms) = (display_name(&to.entry.name), gap());
    fill(
        sentence,
        &[
            ("computer", &name),
            ("blocks", &some_of(&names)),
            ("ms", &ms),
        ],
    )
}

/// The mirror of the chain's engine `id`, where the page has one.
fn mirror<'a>(devices: &'a [Device], id: &[u8; 16]) -> Option<&'a Device> {
    devices.iter().find(|d| own_id(d).as_ref() == Some(id))
}

fn too_old(name: &str) -> String {
    fill(words::DANTE_UPDATE, &[("computer", name)])
}

fn chain_row(devices: &[Device], l: &DanteBlocksEntry, c: &DanteEngineEntry) -> ChainRow {
    let its = has(l, c);
    let name = display_name(&c.name);
    let old = mirror(devices, &c.device_id).is_some_and(|d| !d.reported(MEMBER));
    ChainRow {
        device_id: hex(&c.device_id),
        kind: match c.kind {
            dante_engine_kind::NODE => "node",
            dante_engine_kind::CONDUCTOR => "conductor",
            _ => "",
        },
        rank: match c.rank {
            dante_rank::PRIMARY => "primary",
            dante_rank::SECONDARY => "secondary",
            _ => "",
        },
        state: match c.state {
            dante_carrier::NOT_HERE => words::DANTE_OFFLINE,
            dante_carrier::UNKNOWN => words::DANTE_CANNOT_SEND,
            _ => "",
        }
        .to_string(),
        bad: !its.is_able(),
        sends: match c.state {
            dante_carrier::NOT_HERE => String::new(),
            _ => fill(words::DANTE_SENDS_COUNT, &[("count", &c.sends.to_string())]),
        },
        limits: its.limits(),
        update: match old {
            true => too_old(&name),
            false => String::new(),
        },
        take_over: match old {
            true => String::new(),
            false => take_over_ask(l, &its),
        },
        name,
    }
}

/// The engine whose section it is: the one of the page where it has blocks, else the first the page reaches
/// that has some, as in the matrix ([`is_shown`]); else that of the page, or the first that could have some.
fn asked<'a>(devices: &'a [Device], home: &str) -> Option<(&'a Device, &'a DanteBlocksEntry)> {
    let able = || devices.iter().filter(|d| d.dante.is_some());
    let has = || able().filter(|d| !known(d).is_empty());
    let d = has()
        .find(|d| d.id == home)
        .or_else(|| has().find(|d| d.reachable))
        .or_else(|| has().next())
        .or_else(|| able().find(|d| d.id == home))
        .or_else(|| able().next())?;
    Some((d, d.dante.as_ref()?))
}

/// The chain of `l`; before the first block, `d` alone, as it would write itself in.
fn chain_of(d: &Device, l: &DanteBlocksEntry) -> Vec<DanteEngineEntry> {
    let own = own_id(d).filter(|own| l.chain.iter().all(|c| c.device_id != *own));
    let mut chain = l.chain.clone();
    // (One that is outside a chain that has blocks adds none.)
    if let Some(device_id) = own.filter(|_| l.blocks.is_empty()) {
        let ordinary = Profile::Ordinary;
        chain.push(DanteEngineEntry {
            device_id,
            name: d.shown_name(),
            state: dante_carrier::READY,
            max_blocks: ordinary.blocks() as u16,
            max_channels: ordinary.block_channels() as u16,
            ..DanteEngineEntry::default()
        });
    }
    chain
}

fn add_form(d: &Device, l: &DanteBlocksEntry, chain: &[DanteEngineEntry]) -> AddForm {
    let all = || chain.iter().map(|c| has(l, c));
    let free: Vec<Has> = all()
        .filter(|h| h.is_here() && h.free_channels() > 0)
        .collect();
    let most = free.iter().map(Has::free_channels).max().unwrap_or(0);
    let own = own_id(d);
    // This engine; else the node with the most free places; else a conductor.
    let places = |h: &&Has| h.entry.max_blocks - h.blocks;
    let nodes = free
        .iter()
        .filter(|h| h.entry.kind == dante_engine_kind::NODE);
    let home = free
        .iter()
        .find(|h| Some(h.entry.device_id) == own)
        .or_else(|| nodes.rev().max_by_key(places))
        .or(free.first());
    let name = display_name(&d.shown_name());
    let of = &[("computer", name.as_str())];
    let inside = l.blocks.is_empty() || chain.iter().any(|c| Some(c.device_id) == own);
    AddForm {
        sizes: BLOCK_SIZES.into_iter().filter(|s| *s <= most).collect(),
        home: home.map_or(String::new(), |h| hex(&h.entry.device_id)),
        why_not: if !d.reachable {
            fill(words::DANTE_ENGINE_AWAY, of)
        } else if l.wait > 0 {
            words::DANTE_LOOKING.to_string()
        } else if !inside {
            fill(words::DANTE_NOT_IN_CHAIN, of)
        } else if free.is_empty() {
            words::DANTE_ALL_FULL.to_string()
        } else {
            String::new()
        },
        homes: free.iter().map(|h| chosen(h.entry)).collect(),
    }
}

/// Offered where it would do something: a block is sent away from a home that is here, or is silent while
/// an engine has room for it.
fn rebalance(l: &DanteBlocksEntry) -> Rebalance {
    let able = |id: &[u8; 16]| {
        let c = l.chain.iter().find(|c| c.device_id == *id);
        c.is_some_and(|c| has(l, c).is_able())
    };
    let room = |b: &DanteBlockEntry| {
        l.chain.iter().any(|c| {
            let sent = l.blocks.iter().filter(|x| x.sender == c.device_id);
            let (blocks, channels) = sent.fold((0, 0), |(n, w), x| (n + 1, w + wide(x)));
            has(l, c).is_able() && blocks < c.max_blocks && channels + wide(b) <= c.max_channels
        })
    };
    let would = |b: &DanteBlockEntry| match is_sent(b) {
        true => b.sender != [0; 16] && b.sender != b.home && able(&b.home),
        false => !b.text.is_empty() && room(b),
    };
    let offered = l.blocks.iter().any(would);
    Rebalance {
        offered,
        question: match offered {
            true => fill(words::DANTE_REBALANCE_ASK, &[("ms", &gap())]),
            false => String::new(),
        },
    }
}

/// What stands outside the chain of `d`: engines too old for blocks, and blocks of another system.
fn notes(devices: &[Device], d: &Device, l: &DanteBlocksEntry) -> Vec<String> {
    let mut out = Vec::new();
    for x in devices.iter().filter(|x| x.id != d.id && x.is_engine()) {
        let name = display_name(&x.shown_name());
        let in_chain = own_id(x).is_some_and(|id| l.chain.iter().any(|c| c.device_id == id));
        if x.reachable && !x.reported(MEMBER) && !in_chain {
            out.push(too_old(&name));
        } else if !known(x).is_empty() && !l.blocks.is_empty() && !one_system(x, d) {
            out.push(fill(words::DANTE_OTHER_SYSTEM, &[("computer", &name)]));
        }
    }
    out
}

/// The section "Dante out", for a page of engine `home`.
pub fn dante_out(devices: &[Device], home: &str) -> DanteOut {
    let Some((d, l)) = asked(devices, home) else {
        return DanteOut::default();
    };
    let all: Vec<&Device> = devices.iter().collect();
    let chain = chain_of(d, l);
    let list = (1..).zip(&l.blocks).map(|(place, b)| {
        let (state, bad) = state_words(&all, d, b);
        let home = engine_name(l, &b.home);
        BlockRow {
            uid: hex(&b.uid),
            place,
            name: display_name(&b.name),
            size: size(b),
            sent_by: match b.sender {
                s if s == b.home => home,
                s if s == [0; 16] => fill(words::DANTE_HOME_IS, &[("home", &home)]),
                s => fill(
                    words::DANTE_HOME_SENT_BY,
                    &[("home", &home), ("computer", &engine_name(l, &s))],
                ),
            },
            state,
            bad,
        }
    });
    let own = chain.iter().find(|c| Some(c.device_id) == own_id(d));
    let outside = |x: &&Device| {
        let id = own_id(x);
        // (The chain begins with the first block.)
        !l.blocks.is_empty()
            && x.reachable
            && x.dante.is_some()
            // (One that holds a copy of these blocks and is not among those that send them.)
            && (known(x).is_empty() || one_system(x, d))
            && id.is_some_and(|id| chain.iter().all(|c| c.device_id != id))
    };
    let others = devices.iter().filter(outside).map(|x| Engine {
        id: hex(&own_id(x).unwrap_or_default()),
        name: display_name(&x.shown_name()),
    });
    DanteOut {
        engine: d.id.clone(),
        list: list.collect(),
        hint: words::DANTE_HINT,
        // (Before the first block an engine has not said how many it sends.)
        limits: own
            .filter(|_| !l.blocks.is_empty())
            .map_or(String::new(), |c| has(l, c).limits()),
        add: add_form(d, l, &chain),
        chain: l.chain.iter().map(|c| chain_row(devices, l, c)).collect(),
        others: others.collect(),
        rebalance: rebalance(l),
        notes: notes(devices, d, l),
    }
}

/// What a person does in Dante Controller, once, for a block: where, what, the value and a remark, by the
/// names it uses, which it has in English alone. By Audinate's public user guide (webhelp, "AES67 Config"
/// and "RTP Config", read 2026-12-26): the prefix has to match, or the subscription only seems to succeed.
/// Some devices have a tab RTP Config instead (mode AES67, RTP Latency 2 ms, which our delays count), and
/// one without AES67, or that a Dante domain manages, has neither: that is behind the page's Help, in the
/// wiki. Dante Controller showed a block's channels by number (measured 2026-12-29), so a label's number is
/// given with it.
fn steps(block: &DanteBlockEntry) -> Vec<String> {
    let mut group = block.group.split('.');
    let prefix = [group.next().unwrap_or(""), group.next().unwrap_or("")].join(".");
    let name = display_name(&block.name);
    let subscribe = fill(words::DANTE_SUBSCRIBE, &[("name", &name)]);
    #[rustfmt::skip]
    let steps = [
        "Device View, AES67 Config", "AES67 Mode", "Enabled", words::DANTE_RESTART,
        words::DANTE_SAME_TAB, "RTP Multicast Address Prefix", &prefix, "",
        "Routing", words::DANTE_EACH_CHANNEL, &subscribe, "",
    ];
    let mut out: Vec<String> = steps.iter().map(|x| x.to_string()).collect();
    for (n, c) in (1u16..).zip(&block.channels) {
        if !c.label.trim().is_empty() {
            let number = n.to_string();
            let of = &[
                ("label", &*label(block, n)),
                ("name", &name),
                ("channel", &number),
            ];
            out.extend([String::new(), fill(words::DANTE_LABEL_IS, of)]);
            out.extend([String::new(), String::new()]);
        }
    }
    out
}

/// Block `uid` (32 hexadecimal digits), opened on a page of engine `home`.
pub fn block_view(devices: &[Device], home: &str, uid: &str) -> BlockView {
    let all: Vec<&Device> = devices.iter().collect();
    let its = |d: &&Device| known(d).iter().any(|b| hex(&b.uid) == uid);
    let shown = all.iter().filter(|d| is_shown(&all, d, Some(home)));
    let Some(d) = shown.copied().find(its) else {
        return BlockView::default();
    };
    let Some((l, b)) = d.dante.as_ref().and_then(|l| {
        let b = l.blocks.iter().find(|b| hex(&b.uid) == uid)?;
        Some((l, b))
    }) else {
        return BlockView::default();
    };
    let (state, bad) = state_words(&all, d, b);
    let (_, told) = teller(&all, d, b);
    let mut right: Vec<Right> = Vec::new();
    for (channel, c) in (1..).zip(&told.channels) {
        let another = [dante_source::ANOTHER, dante_source::MAY_BE_ANOTHER].contains(&c.state);
        // Accepted once, it is for every channel that has it.
        if d.reachable && another && right.iter().all(|r| r.stream != c.source.stream) {
            right.push(Right {
                channel,
                stream: c.source.stream.clone(),
                origin: c.source.origin.clone(),
                session: c.source.session.to_string(),
                from: c.source.channel,
            });
        }
    }
    // Its home, and every engine that has room for it.
    let homes = l.chain.iter().filter(|c| {
        let its = has(l, c);
        c.device_id == b.home || its.is_here() && its.free_channels() >= wide(b)
    });
    let name = display_name(&b.name);
    let at = l.chain.iter().find(|c| c.device_id == b.home);
    let most = at.map_or(Profile::Ordinary.blocks() as u16, |c| c.max_blocks);
    BlockView {
        uid: uid.to_string(),
        size: wide(b),
        labels: b.channels.iter().map(|c| c.label.clone()).collect(),
        address: b.group.clone(),
        home: hex(&b.home),
        sender: match b.sender {
            s if s == [0; 16] => String::new(),
            s => engine_name(l, &s),
        },
        delay_ms: b.delay_ms,
        delays_ms: DELAYS_MS,
        state,
        bad,
        steps: steps(b),
        help: fill(
            words::DANTE_FLOWS,
            &[
                ("most", &most.to_string()),
                ("computer", &engine_name(l, &b.home)),
            ],
        ),
        homes: homes.map(chosen).collect(),
        remove_ask: fill(words::DANTE_REMOVE_BLOCK_ASK, &[("name", &name)]),
        right,
        engine: d.id.clone(),
        reachable: d.reachable,
        name,
    }
}

/// What the order `uids` (top first, 32 hexadecimal digits each) would do: whether a silent block takes the
/// place of one that plays, and which goes silent. By the rule of the engine
/// (`core::lines::place::dragged` and `dante::place::moves`), as far as a page knows what engines carry.
pub fn reorder(devices: &[Device], home: &str, uids: &[String]) -> Reorder {
    let Some((_, l)) = asked(devices, home) else {
        return Reorder::default();
    };
    let at = |uid: &[u8; 16]| {
        let uid = hex(uid);
        uids.iter().position(|u| *u == uid).unwrap_or(usize::MAX)
    };
    let mut new: Vec<&DanteBlockEntry> = l.blocks.iter().collect();
    super::sort_with(&mut new, |a, b| at(&a.uid).cmp(&at(&b.uid)));
    let was = |b: &DanteBlockEntry| l.blocks.iter().position(|x| x.uid == b.uid);
    let silent = |b: &DanteBlockEntry| !is_sent(b) && !b.text.is_empty();
    let dragged = new.iter().enumerate().find(|(n, b)| {
        let passed = |x: &&DanteBlockEntry| is_sent(x) && was(x) < was(b);
        silent(b) && new[n + 1..].iter().any(passed)
    });
    let Some((place, b)) = dragged else {
        return Reorder::default();
    };
    // On each engine, the lowest go until there is room; the engine whose highest of these is lowest.
    let mut best: Option<(usize, Vec<usize>)> = None;
    for c in l.chain.iter().filter(|c| has(l, c).is_able()) {
        let its = |(_, x): &(usize, &&DanteBlockEntry)| x.sender == c.device_id;
        let mut its: Vec<usize> = new.iter().enumerate().filter(its).map(|x| x.0).collect();
        let mut channels: u16 = its.iter().map(|n| wide(new[*n])).sum();
        let mut out = Vec::new();
        // Room for it, and for its sources beside those of the others.
        let full = |its: &[usize], channels: u16| {
            let all = its.iter().map(|n| new[*n]).chain([*b]);
            let mut sources: Vec<&str> = all
                .flat_map(|x| &x.channels)
                .filter(|x| x.source.channel > 0)
                .map(|x| x.source.stream.as_str())
                .collect();
            super::sort_with(&mut sources, |a, b| a.cmp(b));
            sources.dedup();
            its.len() >= usize::from(c.max_blocks)
                || channels + wide(b) > c.max_channels
                || (sources.len() > sources_with(c.max_blocks.into()) && !its.is_empty())
        };
        while full(&its, channels) {
            match its.pop().filter(|n| *n > place) {
                Some(n) => {
                    channels -= wide(new[n]);
                    out.push(n);
                }
                None => break,
            }
        }
        let highest = out.last().copied().unwrap_or(usize::MAX);
        if !full(&its, channels) && best.as_ref().is_none_or(|(h, _)| highest > *h) {
            best = Some((highest, out));
        }
    }
    let Some((_, out)) = best else {
        // Nothing would make room for it: the order alone.
        return Reorder::default();
    };
    let names: Vec<String> = out.iter().map(|n| display_name(&new[*n].name)).collect();
    let sentence = match names.len() {
        0 => "",
        1 => words::DANTE_MOVE_ONE,
        _ => words::DANTE_MOVE_ASK,
    };
    let of = &[
        ("lower", &*some_of(&names)),
        ("name", &display_name(&b.name)),
    ];
    Reorder {
        take_over: true,
        question: fill(sentence, of),
    }
}

#[cfg(test)]
mod tests;
