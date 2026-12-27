// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Dante lines on the screens: each a Receive device of the matrix, under the name of the Dante
//! receiver that is subscribed to it, in a section of their own after all others; and the panel that
//! lists, adds and removes them and says what to press in Dante Controller, once.
//!
//! **A line's channels are outputs of the engine that carries it,** by numbers no sound device's reach
//! ([`output_of`]). So all that is made for outputs holds for them: folds, Focus, the lock, TAKE and the
//! trace. What such an output is to play is one call ([`Call::DanteRoute`]).
//!
//! **What a Dante receiver plays is not known, and never said.** A route that is sent is
//! [`StatusKind::Unknown`], the grey square; one that is silent or loses audio is red, with the
//! engine's words.

use anyway_control_face::numbers::{caps, dante_carrier, dante_line, dante_receiver, dante_source};
use anyway_control_face::wire::{DanteLineEntry, DanteLinesEntry, DanteSourceEntry};
use serde::Serialize;

use crate::dante::document::MOST_NUMBER;

use super::matrix::{col_key, BlockKind, ColBlock, ColChannel, ColTarget, ReceiveDevice};
use super::status::{Status, StatusKind};
use super::take::Of;
use super::{display_name, readable, Call, Device, Port};
use crate::words::{fill, screen as words};

/// The section's name and key.
pub const SECTION: &str = "Dante";
pub const SECTION_KEY: &str = "lines";
/// The first number of a line's output, past every sound device's (256 each, from 1).
const FROM: u16 = 40_000;
const CHANNELS: u16 = 8;
/// Their numbers end where the outputs' do.
const _: () = assert!(MOST_NUMBER == (u16::MAX - FROM) / CHANNELS - 1);

/// The output number of channel `channel` (from 1) of the line numbered `number`; none for a number
/// no line has.
pub fn output_of(number: u16, channel: u16) -> Option<u16> {
    let ok = (1..=MOST_NUMBER).contains(&number) && (1..=CHANNELS).contains(&channel);
    ok.then(|| FROM + (number - 1) * CHANNELS + channel - 1)
}

/// Whether an output's number is a line's.
pub fn is_line(output: u16) -> bool {
    output >= FROM
}

/// The lines that `d` carries: none where another computer does.
pub fn carried(d: &Device) -> &[DanteLineEntry] {
    match (&d.dante, &d.info) {
        (Some(l), Some(info)) if l.chain.first().is_some_and(|c| c.device_id == info.aid) => {
            &l.lines
        }
        _ => &[],
    }
}

/// The line, and its channel from 1, that `output` of `d` is.
pub fn line_at(d: &Device, output: u16) -> Option<(&DanteLineEntry, u16)> {
    let at = output.checked_sub(FROM)?;
    let (number, channel) = (at / CHANNELS + 1, at % CHANNELS + 1);
    // Of two of one number, which an alert is about, the first.
    let line = carried(d).iter().find(|l| l.number == number)?;
    (usize::from(channel) <= line.channels.len()).then_some((line, channel))
}

/// What an output of a line is called: "Stage left amp 1".
pub(super) fn output_name(line: &DanteLineEntry, channel: u16) -> String {
    [
        &display_name(&line.receiver.name),
        " ",
        &channel.to_string(),
    ]
    .concat()
}

/// `d`'s output `output`, a line's among them.
pub(super) fn port(d: &Device, output: u16) -> Option<Port> {
    if let Some((line, channel)) = line_at(d, output) {
        return Some(Port {
            index: output,
            name: output_name(line, channel),
        });
    }
    let (outputs, _) = super::ports_of(d);
    outputs.into_iter().find(|p| p.index == output)
}

/// What an output of a line plays: the stream's name, its channel, and where it goes as far as `d`
/// hears it ("" when not).
pub(super) fn plays(d: &Device, output: u16) -> Option<(String, u16, String)> {
    let (line, channel) = line_at(d, output)?;
    let s = &line.channels[usize::from(channel) - 1].source;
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

/// The call that makes `output`, a line's, play `to`, or nothing; none when it does already.
pub(super) fn call(d: &Device, output: u16, to: Option<&Of>) -> Result<Option<Call>, String> {
    readable(d)?;
    let (line, channel) = line_at(d, output).ok_or("this engine has no such line")?;
    let had = &line.channels[usize::from(channel) - 1].source;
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
                    return Err(format!("{d} does not hear {name} on the network"));
                }
            }
        }
    };
    Ok((source != *had).then_some(Call::DanteRoute {
        uid: line.uid,
        channel,
        source,
    }))
}

/// The state of what channel `channel` of a line carries, in the engine's words.
pub(super) fn status(d: &Device, line: &DanteLineEntry, channel: u16) -> Status {
    let c = &line.channels[usize::from(channel) - 1];
    let to = display_name(&line.receiver.name);
    let not_known = ["whether ", &to, " plays it is not reported"].concat();
    let (kind, words, reason) = match (d.reachable, c.state) {
        (false, _) => (
            StatusKind::Unknown,
            "State unknown",
            "the page cannot reach this engine now".to_string(),
        ),
        (_, dante_source::SENT) if c.text.is_empty() => (StatusKind::Unknown, "Sent", not_known),
        (_, dante_source::SENT | dante_source::MAY_BE_ANOTHER) => {
            (StatusKind::Dropouts, "Sent", c.text.clone())
        }
        (_, dante_source::UNKNOWN) if line.state == dante_line::NOT_OUR_TURN => {
            let why = "another computer of the system sends it".to_string();
            (StatusKind::Unknown, "Sent", why)
        }
        (_, dante_source::NONE) => (StatusKind::Unknown, "Starting", String::new()),
        (_, dante_source::UNKNOWN) if line.text.is_empty() => {
            (StatusKind::Unknown, "Starting", String::new())
        }
        (_, dante_source::UNKNOWN) => (StatusKind::NoSound, "Silent", line.text.clone()),
        _ => (StatusKind::NoSound, "Silent", c.text.clone()),
    };
    Status {
        kind,
        words: words.to_string(),
        reason,
        heard_ms: None,
    }
}

/// The Receive devices the lines of `d` are.
///
/// The device is named by its own name alone. Under it stands nothing where its section says that it is
/// a Dante device (`in_section`); the name that Dante Controller shows is in the block's title.
pub(super) fn devices(d: &Device, in_section: bool) -> Vec<ReceiveDevice> {
    let of = |line: &DanteLineEntry| {
        let number = line.number.to_string();
        let key = [&d.id, "\u{1}line ", &number].concat();
        let channels = (1..=line.channels.len() as u16).filter_map(|n| {
            let index = output_of(line.number, n)?;
            Some(ColChannel {
                key: col_key(&d.id, index),
                n,
                label: output_name(line, n),
                short: n.to_string(),
                target: ColTarget::Output {
                    device: d.id.clone(),
                    index,
                },
            })
        });
        ReceiveDevice {
            name: display_name(&line.receiver.name),
            place: String::new(),
            located: SECTION.to_string(),
            reachable: d.reachable,
            ready: d.reachable,
            orphans: Vec::new(),
            notes: Vec::new(),
            inputs: Vec::new(),
            blocks: vec![ColBlock {
                key: [&key, "\u{1}outputs"].concat(),
                kind: BlockKind::Line,
                name: if in_section { "" } else { SECTION }.to_string(),
                // Its state is in the panel, and each route's in its crossing.
                words: match line.text.as_str() {
                    "" => [words::DANTE_HEAD_NAME, ": ", &line.name].concat(),
                    why => why.to_string(),
                },
                gone: !line.text.is_empty(),
                more: false,
                channels: channels.collect(),
            }],
            key,
        }
    };
    let mut out: Vec<ReceiveDevice> = Vec::new();
    for d in carried(d).iter().map(of) {
        if out.iter().all(|x| x.key != d.key) {
            out.push(d);
        }
    }
    out
}

/// Every stream's key ([`super::stream_key`]'s name and destination) that is a line of `devices`: no
/// source of anything, so not among the Send rows.
pub(super) fn is_a_line(devices: &[&Device], destination: &str) -> bool {
    let group = destination.rsplit_once(':').map_or(destination, |x| x.0);
    let all = devices.iter().filter_map(|d| d.dante.as_ref());
    all.flat_map(|l| &l.lines).any(|l| l.group == group)
}

/// How a line of `d` stands, in words, and whether that needs attention.
fn state_words(d: &Device, line: &DanteLineEntry) -> (String, bool) {
    if !d.reachable {
        return (format!("not known: {} is not reachable", d.name), true);
    }
    if !line.text.is_empty() {
        return (line.text.clone(), true);
    }
    for (n, c) in (1..).zip(&line.channels) {
        let sent = c.state == dante_source::SENT;
        let fault = c.state > dante_source::SENT || sent && !c.text.is_empty();
        if fault {
            return (format!("channel {n} · {}", c.text), true);
        }
    }
    match line.receiver_state {
        dante_receiver::OTHER_UNIT => {
            let name = display_name(&line.receiver.name);
            return (format!("another device is called {name} now"), true);
        }
        dante_receiver::GONE => return ("sent; the device is not found".to_string(), false),
        _ => {}
    }
    let words = match line.state {
        dante_line::SENDING if line.channels.iter().all(|c| c.source.channel == 0) => {
            words::DANTE_SOUND_NONE
        }
        dante_line::SENDING => words::DANTE_SOUND_SENT,
        dante_line::NOT_OUR_TURN => "sent by another computer",
        dante_line::NO_CLOCK => return ("no PTP clock".to_string(), true),
        dante_line::UNKNOWN => "—",
        _ => "starting",
    };
    (words.to_string(), false)
}

/// One line of the panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineRow {
    /// 32 hexadecimal digits.
    pub uid: String,
    pub number: u16,
    /// The Dante receiver's name, and the name of the line in Dante Controller.
    pub receiver: String,
    pub name: String,
    pub address: String,
    pub state: String,
    pub bad: bool,
    /// What to do in Dante Controller, once; and after that.
    pub steps: Vec<String>,
    pub then: String,
    /// Asked before it is removed.
    pub remove_ask: String,
    /// The engine that has it, by its key; and whether that can be asked now.
    pub engine: String,
    pub reachable: bool,
    /// Another computer sends it: removed here, it goes on.
    pub standby: bool,
    /// The sources that another device than the one chosen stands for, or may: each given again to its
    /// channel says that it is the right one.
    pub right: Vec<Right>,
    /// The device that answers to the receiver's name now, where it is another: what accepting it
    /// takes; else "".
    pub accept: String,
}

/// A source that a channel has, to be given again as it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Right {
    /// Of the line.
    pub channel: u16,
    pub stream: String,
    pub origin: String,
    /// In decimal digits.
    pub session: String,
    pub from: u16,
}

/// Which computer can be told to carry the lines alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Carry {
    /// The engine that is to carry them from here on, its device ID and its name; "": nothing is offered.
    pub engine: String,
    pub device_id: String,
    pub name: String,
    /// The button.
    pub press: String,
    /// Those that have the same lines and are told first to give them up.
    pub stop: Vec<String>,
    /// What becomes of it, each line and route that is lost by it among it: asked before.
    pub question: String,
}

/// A Dante device that a line can be made for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receiver {
    pub name: String,
    pub device_id: String,
}

/// The panel's own words, the same whatever is in it, in the order of page.mjs's drawLines.
const WORDS: [&str; 10] = [
    words::DANTE_HEAD_DEVICE,
    words::DANTE_HEAD_NAME,
    words::DANTE_HEAD_SOUND,
    words::DANTE_ONCE,
    words::DANTE_HELP,
    words::DANTE_REMOVE,
    words::DANTE_ADD,
    words::DANTE_CHANNELS,
    words::DANTE_ADD_PRESS,
    words::DANTE_DELAY,
];

/// The panel "Dante".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Panel {
    /// The engine that is asked, by its key; "" when none does Dante lines, and there is no panel.
    pub engine: String,
    pub rows: Vec<LineRow>,
    pub receivers: Vec<Receiver>,
    /// Why none can be added now ("" when one can).
    pub why_not: String,
    /// Which computer carries them, or will.
    pub carrier: String,
    pub words: [&'static str; 10],
    pub reachable: bool,
    pub carry: Carry,
    /// That another computer carries lines too ("" when none does).
    pub note: String,
    pub delay_ms: u16,
    pub delays_ms: [u16; 2],
    /// Asked before another is taken; `{ms}` is that one.
    pub delay_ask: &'static str,
}

fn hex(id: &[u8; 16]) -> String {
    crate::ident::hex(id)
}

/// What a person does in Dante Controller, once, for a line: what to open, to press and to pick, by the
/// names it uses. By Audinate's public user guide (webhelp, "AES67 Config" and "RTP Config", read
/// 2026-12-26): the prefix has to match, or the subscription only seems to succeed. Some devices have a
/// tab RTP Config instead (mode AES67, RTP Latency 2 ms, which our delays count), and one without AES67, or
/// that a Dante domain manages, has neither: that is behind the panel's Help, in the wiki. How the line
/// reads in the Routing view is UNVERIFIED.
fn steps(line: &DanteLineEntry) -> Vec<String> {
    let mut group = line.group.split('.');
    let prefix = [group.next().unwrap_or(""), group.next().unwrap_or("")].join(".");
    let last = line.channels.len().to_string();
    let of = &[
        ("device", display_name(&line.receiver.name)),
        ("name", display_name(&line.name)),
        ("prefix", prefix),
        ("last", last),
    ];
    let of = of.each_ref().map(|(place, value)| (*place, value.as_str()));
    let link = match line.channels.len() {
        1 => words::DANTE_STEP_LINK_ONE,
        2 => words::DANTE_STEP_LINK_TWO,
        _ => words::DANTE_STEP_LINK,
    };
    [words::DANTE_STEP_MODE, words::DANTE_STEP_PREFIX, link]
        .map(|s| fill(s, &of))
        .to_vec()
}

fn row(d: &Device, line: &DanteLineEntry) -> LineRow {
    let receiver = display_name(&line.receiver.name);
    let to = &[("device", receiver.as_str())][..];
    let (state, bad) = state_words(d, line);
    let mut right: Vec<Right> = Vec::new();
    for (channel, c) in (1..).zip(&line.channels) {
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
    LineRow {
        uid: hex(&line.uid),
        number: line.number,
        receiver: receiver.clone(),
        name: display_name(&line.name),
        address: line.group.clone(),
        steps: steps(line),
        then: fill(words::DANTE_THEN, to),
        remove_ask: fill(
            match line.state == dante_line::NOT_OUR_TURN {
                true => words::DANTE_REMOVE_SPARE_ASK,
                false => words::DANTE_REMOVE_ASK,
            },
            to,
        ),
        engine: d.id.clone(),
        reachable: d.reachable,
        standby: line.state == dante_line::NOT_OUR_TURN,
        right,
        state,
        bad,
        accept: match line.receiver_state {
            dante_receiver::OTHER_UNIT => hex(&line.heard),
            _ => String::new(),
        },
    }
}

/// Whether `d` carries lines, by its own word.
fn carries(d: &Device) -> bool {
    !carried(d).is_empty()
}

/// Whether both have the lines of one system.
fn one_system(a: &Device, b: &Device) -> bool {
    let of = |d: &Device| d.dante.as_ref().map(|l| l.system).filter(|s| *s != [0; 16]);
    of(a).is_some() && of(a) == of(b)
}

/// How many of the lines `d` sends now.
fn sending(d: &Device) -> usize {
    let its = carried(d).iter().filter(|l| l.state == dante_line::SENDING);
    its.count()
}

/// What `line`'s channel `n` (from 0) has, as a person reads it; "nothing".
fn has(line: &DanteLineEntry, n: usize) -> String {
    match line.channels.get(n).map(|c| &c.source) {
        Some(s) if s.channel > 0 => {
            [&display_name(&s.stream), " ", &s.channel.to_string()].concat()
        }
        _ => "nothing".to_string(),
    }
}

/// "Anyway Out 2 (Stage right amp)".
fn titled(line: &DanteLineEntry) -> String {
    let to = display_name(&line.receiver.name);
    [&display_name(&line.name), " (", &to, ")"].concat()
}

/// Each line and each route that `x`'s copy has and `d`'s has not.
fn only_in(x: &DanteLinesEntry, d: &DanteLinesEntry) -> Vec<String> {
    let mut out = Vec::new();
    for line in &x.lines {
        let Some(here) = d.lines.iter().find(|l| l.uid == line.uid) else {
            out.push(titled(line));
            continue;
        };
        for (n, c) in line.channels.iter().enumerate() {
            let other = here.channels.get(n).is_none_or(|h| h.source != c.source);
            if other {
                let (theirs, ours) = (has(line, n), has(here, n));
                // Two devices of one name.
                let at = match theirs == ours {
                    true => format!(" from {}", c.source.origin),
                    false => String::new(),
                };
                let name = display_name(&line.name);
                out.push(format!(
                    "{name} channel {}: {theirs}{at}, not {ours}",
                    n + 1
                ));
            }
        }
    }
    out
}

/// Every line of `l` and what its channels carry.
fn all_of(l: &DanteLinesEntry) -> String {
    let of = |line: &DanteLineEntry| {
        let its = (0..line.channels.len()).map(|n| has(line, n));
        [&titled(line), ": ", &its.collect::<Vec<_>>().join(", ")].concat()
    };
    l.lines.iter().map(of).collect::<Vec<_>>().join("; ")
}

/// What a person can do about who carries the lines of `d`. Where several computers that the page reaches
/// have them, the one that sends them now may keep them, and the others are told to give them up; never
/// one that stands by, whose copy may be an old one. Where the one that is to carry them is not heard, and
/// the page does not reach it, this computer can, or `d`, by the copy it has.
fn carry(devices: &[Device], d: &Device, l: &DanteLinesEntry, home: &str) -> Carry {
    let id = |d: &Device| d.info.as_ref().map(|i| i.aid);
    let none = Carry::default();
    if !d.reachable || l.lines.is_empty() {
        return none;
    }
    // (One with this one's ID, a copied disk, is not told apart by it.)
    let others = devices.iter().filter(|x| {
        x.id != d.id && x.reachable && carries(x) && one_system(x, d) && id(x) != id(d)
    });
    let others: Vec<&Device> = others.filter(|_| carries(d)).collect();
    let mut question = String::new();
    let to = if others.is_empty() {
        let first = l.chain.first();
        let sends = first.is_some_and(|c| c.state == dante_carrier::SENDS);
        // (A file that names two computers sends nothing, whoever they are.)
        if l.chain.len() < 2 && (sends || carries(d)) {
            return none;
        }
        let mut here = devices.iter().filter(|x| x.id == home && one_system(x, d));
        let here =
            here.find(|x| x.reachable && x.dante.as_ref().is_some_and(|l| !l.lines.is_empty()));
        let to = here.unwrap_or(d);
        let its = to.dante.as_ref().unwrap_or(l);
        let first = first.map_or(String::new(), |c| display_name(&c.name));
        question = format!("{} sends to the Dante devices from now on. Nothing changes in Dante Controller. It sends what its copy has, and nothing that was changed since: {}.", to.name, all_of(its));
        // What the page has read of the one that is gone.
        let gone = devices
            .iter()
            .filter(|x| x.id != to.id && !x.reachable && carries(x) && one_system(x, to));
        for x in gone {
            let more = x.dante.as_ref().map_or(Vec::new(), |x| only_in(x, its));
            if !more.is_empty() {
                question += &format!(
                    " {} had this when it was last seen, and it is not sent: {}.",
                    x.name,
                    more.join("; ")
                );
            }
        }
        if !first.is_empty() && first != to.name {
            question +=
                &format!(" When {first} is back, press the button here again, so that it stops.");
        }
        to
    } else {
        if sending(d) == 0 {
            return none;
        }
        d
    };
    let Some(device_id) = id(to) else {
        return none;
    };
    if !others.is_empty() {
        let names: Vec<&str> = others.iter().map(|x| x.name.as_str()).collect();
        question = format!(
            "{} goes on sending to the Dante devices. No longer sends to them: {}.",
            d.name,
            names.join(", ")
        );
        for x in &others {
            let more = x.dante.as_ref().map_or(Vec::new(), |x| only_in(x, l));
            if !more.is_empty() {
                question += &format!(
                    " {} has this otherwise, and it is not sent: {}.",
                    x.name,
                    more.join("; ")
                );
            }
        }
    }
    Carry {
        engine: to.id.clone(),
        device_id: hex(&device_id),
        name: to.name.clone(),
        press: match to.id == home {
            true => words::DANTE_CARRY_HERE.to_string(),
            false => fill(words::DANTE_CARRY_ON, &[("computer", &to.name)]),
        },
        stop: others.iter().map(|x| x.id.clone()).collect(),
        question,
    }
}

/// The engine whose lines the panel shows. Of those that carry lines and can be asked, the one at `home`
/// first, or the one of its system that sends more of them; then a copy here, where the computer that is to
/// carry them is not heard; then one that is not reachable, by its last word.
fn panel_of<'a>(devices: &'a [Device], home: &str) -> Option<&'a Device> {
    let able = || devices.iter().filter(|d| d.dante.is_some());
    let has = |d: &&Device| d.dante.as_ref().is_some_and(|l| !l.lines.is_empty());
    let at_home = |d: &&Device| d.id == home;
    let live = || able().filter(|d| d.reachable && carries(d));
    if let Some(first) = live().find(at_home).or_else(|| live().next()) {
        let same = live().filter(|x| one_system(x, first));
        return Some(same.fold(first, |a, b| if sending(b) > sending(a) { b } else { a }));
    }
    let unheard = |d: &&Device| {
        let l = d.dante.as_ref().and_then(|l| l.chain.first());
        d.reachable && l.is_some_and(|c| c.state != dante_carrier::SENDS)
    };
    able()
        .find(|d| at_home(d) && has(d) && unheard(d))
        .or_else(|| able().find(|d| carries(d)))
        .or_else(|| able().find(|d| has(d) && at_home(d)))
        .or_else(|| able().find(has))
        .or_else(|| able().find(at_home))
        .or_else(|| able().next())
}

/// The panel, of the engine that carries the lines; before the first line of the one the controller is
/// connected to (`home`).
pub fn panel(devices: &[Device], home: &str) -> Panel {
    let Some((d, l)) = panel_of(devices, home).and_then(|d| Some((d, d.dante.as_ref()?))) else {
        return Panel::default();
    };
    let mut rows: Vec<LineRow> = l.lines.iter().map(|line| row(d, line)).collect();
    let mut note = String::new();
    for x in devices.iter().filter(|x| x.id != d.id && carries(x)) {
        let same = one_system(x, d);
        // The last word of one that is gone, whose lines a copy here has; or one engine found under two
        // addresses (of two with one ID, a copied disk, alerts 25 and 39 say it).
        let one = |x: &Device| x.info.as_ref().map(|i| i.aid);
        if same && !(x.reachable && carries(d) && one(x) != one(d)) {
            continue;
        }
        note = match same {
            true if sending(x) > 0 && sending(d) > 0 => format!("{} and {} both send to these devices, and only one computer should", x.name, d.name),
            true if sending(d) > 0 => format!("{} has these devices too, and stands by. After a power cut it may be the one that sends, with its old routes: switch it off, or press the button below", x.name),
            true => format!("{} and {} both have these devices, and only one computer should send: switch the other one off", d.name, x.name),
            false => format!("{} and {} each send to Dante devices, and only one computer should: remove the devices of one, then add them on the other", d.name, x.name),
        };
        if !same {
            rows.extend(carried(x).iter().map(|line| row(x, line)));
        }
    }
    let mut receivers: Vec<Receiver> = Vec::new();
    for f in &d.devices_found {
        let dante = (f.caps >> caps::DANTE_FOUND) & 1 == 1 && f.aid != [0; 16];
        let device_id = hex(&f.aid);
        let all = devices.iter().flat_map(carried).chain(&l.lines);
        let has = all.into_iter().any(|x| x.receiver.device_id == f.aid);
        if dante && !has && receivers.iter().all(|r| r.device_id != device_id) {
            let name = f.name.clone();
            receivers.push(Receiver { name, device_id });
        }
    }
    super::sort_with(&mut receivers, |a, b| super::name_order(&a.name, &b.name));
    let why_not = if !d.reachable {
        format!("{} is not reachable", d.name)
    } else if !l.text.is_empty() {
        l.text.clone()
    } else if l.lines.len() >= usize::from(l.max_lines) {
        fill(words::DANTE_FULL, &[("most", &l.max_lines.to_string())])
    } else if l.wait > 0 {
        words::DANTE_LOOKING.to_string()
    } else if receivers.is_empty() && rows.is_empty() {
        words::DANTE_NO_DEVICE.to_string()
    } else if receivers.is_empty() {
        words::DANTE_NO_OTHER.to_string()
    } else {
        String::new()
    };
    // Another computer's, which the page may not reach: the engine would refuse one of its own.
    let theirs = d.streams_seen.iter().filter(|_| rows.is_empty());
    let mut theirs = theirs.filter(|s| crate::dante::document::is_line_name(&s.name));
    let why_not = match theirs.next().filter(|_| why_not.is_empty()) {
        Some(s) => fill(
            words::DANTE_ELSEWHERE,
            &[("computer", &s.origin), ("name", &s.name)],
        ),
        None => why_not,
    };
    let named = l.chain.first().filter(|_| !l.lines.is_empty());
    let named = named.map(|c| c.name.clone()).filter(|n| !n.is_empty());
    Panel {
        engine: d.id.clone(),
        rows,
        receivers,
        why_not,
        carrier: {
            let sentence = match l.lines.is_empty() {
                true => words::DANTE_WILL_SEND,
                false => words::DANTE_SENT_FROM,
            };
            let computer = display_name(&named.unwrap_or_else(|| d.name.clone()));
            fill(sentence, &[("computer", &computer)])
        },
        words: WORDS,
        reachable: d.reachable,
        carry: carry(devices, d, l, home),
        note,
        delay_ms: l.delay_ms,
        delays_ms: crate::dante::document::DELAYS_MS,
        delay_ask: words::DANTE_DELAY_ASK,
    }
}

#[cfg(test)]
mod tests;
