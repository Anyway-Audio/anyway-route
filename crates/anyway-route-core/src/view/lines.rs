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
use anyway_control_face::wire::{
    DanteChannelEntry, DanteLineEntry, DanteLinesEntry, DanteSourceEntry,
};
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
/// In a line's flags: a person said that its receiver is set up in Dante Controller. Anyway Control's
/// number for it is on its branch feat/line-ready; until an engine sends it, the page sets it for a line
/// that this browser was told of.
const SET_UP: u16 = 8;
/// What the page alone knows of a line, and no engine sends: that it was added, or its receiver replaced,
/// and nobody has said since that it is set up; and that this browser saw it in use before anybody could.
const TO_DO: u16 = 0x8000;
const IN_USE: u16 = 0x4000;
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
    #[cfg(feature = "phone")]
    if let Some(carries) = d.carries_lines {
        let lines = d.dante.as_ref().filter(|_| carries);
        return lines.map_or(&[], |l| &l.lines);
    }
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
                    return Err([d, " does not hear ", &name, " on the network"].concat());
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
        // Its copy, which nobody hears.
        _ if line.state == dante_line::NOT_OUR_TURN => (
            StatusKind::Unknown,
            "Not sent from here",
            words::DANTE_BY_ANOTHER.to_string(),
        ),
        (_, dante_source::SENT) if c.text.is_empty() => (StatusKind::Unknown, "Sent", not_known),
        (_, dante_source::SENT | dante_source::MAY_BE_ANOTHER) => {
            (StatusKind::Dropouts, "Sent", c.text.clone())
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

fn is_routed(line: &DanteLineEntry) -> bool {
    line.channels.iter().any(|c| c.source.channel > 0)
}

/// Whether a person said that the line's receiver is set up in Dante Controller.
fn is_set_up(line: &DanteLineEntry) -> bool {
    line.flags & SET_UP != 0
}

/// Whether a person is asked to set it up. One in use, of which nothing is known, is not asked for, and is
/// not said to be done.
fn is_to_do(line: &DanteLineEntry) -> bool {
    let in_use = line.flags & IN_USE != 0 || is_routed(line);
    !is_set_up(line) && (line.flags & TO_DO != 0 || !in_use)
}

/// Whether a channel that something is routed to is silent.
fn is_mute(c: &DanteChannelEntry) -> bool {
    use dante_source::{MAY_BE_ANOTHER, SENT};
    c.source.channel > 0 && c.state > SENT && c.state != MAY_BE_ANOTHER
}

/// Whether nothing but silence is sent to the receiver, and something was chosen for it.
fn is_silent(line: &DanteLineEntry) -> bool {
    use dante_line::{FAILED, NOT_SENT, NO_CLOCK};
    let mut routed = line.channels.iter().filter(|c| c.source.channel > 0);
    let whole = [NO_CLOCK, FAILED, NOT_SENT].contains(&line.state);
    routed.clone().next().is_some() && (whole || routed.all(is_mute))
}

/// Whether `line` of `d` is drawn as the one of another computer of its system, which has the turn to send:
/// `d` stands by, or is gone and only its last word is known. The two could not be told apart, and nothing
/// that is chosen for this one is heard.
#[inline(never)]
pub(super) fn is_elsewhere(devices: &[&Device], d: &Device, line: &DanteLineEntry) -> bool {
    let stands_by = |l: &DanteLineEntry| l.state == dante_line::NOT_OUR_TURN;
    (stands_by(line) || !d.reachable)
        && devices.iter().any(|x| {
            // (Of one that is gone the last word may be an old one.)
            let known = x.reachable || d.reachable;
            known && x.id != d.id && one_system(x, d) && !carried(x).iter().all(stands_by)
        })
}

/// The Receive devices the lines of `d` are, without those that are [`is_elsewhere`].
///
/// The device is named by its own name alone. Under it stands what a person has to look at: that it is to
/// be set up yet, or that it is sent silence. Else nothing where its section says that it is a Dante
/// device (`in_section`); the name that Dante Controller shows is in the block's title.
pub(super) fn devices(all: &[&Device], d: &Device, in_section: bool) -> Vec<ReceiveDevice> {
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
        let (to_do, silent) = (is_to_do(line), d.reachable && is_silent(line));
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
                name: match (to_do, silent) {
                    (true, _) => words::DANTE_TO_DO,
                    (_, true) => words::DANTE_SILENT,
                    _ if in_section => "",
                    _ => SECTION,
                }
                .to_string(),
                // Its state is in the panel, and each route's in its crossing.
                words: match line.text.as_str() {
                    "" => [words::DANTE_CONTROLLER, ": ", &line.name].concat(),
                    why => why.to_string(),
                },
                gone: !line.text.is_empty() || silent && !to_do,
                more: false,
                channels: channels.collect(),
            }],
            key,
        }
    };
    let mut out: Vec<ReceiveDevice> = Vec::new();
    let its = carried(d).iter().filter(|l| !is_elsewhere(all, d, l));
    for d in its.map(of) {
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

/// A sentence of the panel, and whether it is of a fault.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Say {
    pub text: String,
    pub bad: bool,
}

fn say(text: impl Into<String>, bad: bool) -> Say {
    Say {
        text: text.into(),
        bad,
    }
}

/// What the channels of a line carry: "FOH mix 1, 2", with a dash for one that has nothing.
fn sources(line: &DanteLineEntry) -> String {
    let mut out = String::new();
    let mut last = "";
    for s in line.channels.iter().map(|c| &c.source) {
        let nothing = s.channel == 0;
        let same = !nothing && s.stream == last;
        if !out.is_empty() {
            out.push_str(", ");
        }
        last = if nothing { "" } else { &s.stream };
        if nothing {
            out.push('—');
            continue;
        }
        if !same {
            out.push_str(&display_name(&s.stream));
            out.push(' ');
        }
        out.push_str(&s.channel.to_string());
    }
    out
}

/// The computer that is to send `line`, of which `d` has a copy, where the page reaches it and it has the
/// line no more: it was removed there while `d` was off.
fn removed_on<'a>(devices: &'a [Device], d: &Device, line: &DanteLineEntry) -> Option<&'a Device> {
    let sender = d.dante.as_ref()?.chain.first()?.device_id;
    let mut others = devices.iter().filter(|x| is_beside(x, d));
    let x = others.find(|x| x.info.as_ref().is_some_and(|i| i.aid == sender))?;
    (d.reachable && !has_line(x, line)).then_some(x)
}

/// Whether the page reaches `x`, another computer of the system of `d`.
#[inline(never)]
fn is_beside(x: &Device, d: &Device) -> bool {
    let id = |x: &Device| x.info.as_ref().map(|i| i.aid);
    x.id != d.id && x.reachable && one_system(x, d) && id(x) != id(d)
}

/// Whether `x` has `line`, by its copy too.
#[inline(never)]
fn has_line(x: &Device, line: &DanteLineEntry) -> bool {
    let all = x.dante.as_ref().map_or(&[][..], |l| &l.lines);
    all.iter().any(|l| l.uid == line.uid)
}

/// Why `d` does not send the line as it should, or not now; none when it does.
fn not_sent(devices: &[Device], d: &Device, line: &DanteLineEntry) -> Option<Say> {
    let of = &[("computer", d.name.as_str())][..];
    let removed = removed_on(devices, d, line);
    Some(if let Some(x) = removed {
        let of = &[("other", x.name.as_str()), of[0]];
        say(fill(words::DANTE_REMOVED_ON, of), false)
    } else if !d.reachable {
        say(fill(words::DANTE_UNREACHABLE, of), true)
    } else if !line.text.is_empty() {
        say(line.text.clone(), true)
    } else {
        match line.state {
            dante_line::SENDING => return None,
            dante_line::NO_CLOCK => say(fill(words::DANTE_NO_CLOCK, of), true),
            dante_line::NOT_OUR_TURN => say(words::DANTE_BY_ANOTHER, false),
            _ => say(words::DANTE_STARTING, false),
        }
    })
}

/// The device that `source` comes from, and whether that says that the send is off: the only one that has
/// a send of this name, unless its address is another than the source's.
fn sender_of<'a>(devices: &'a [Device], source: &DanteSourceEntry) -> Option<(&'a Device, bool)> {
    let its = |d: &'a Device| {
        let sends = super::sends_of(d);
        let send = sends.iter().find(|s| s.name == source.stream)?;
        Some((d, d.reachable && send.fine == Some(0)))
    };
    let mut all = devices.iter().filter_map(its);
    let one = all.next().filter(|_| all.next().is_none())?;
    // (A name, or this computer's own address, says nothing of it.)
    let at = super::address_host(&one.0.id);
    let numbers = at.starts_with(|c: char| c.is_ascii_digit()) && at != "127.0.0.1";
    (!numbers || at == source.origin).then_some(one)
}

/// The one other device that all that `line` carries comes from.
fn from_one<'a>(devices: &'a [Device], d: &Device, line: &DanteLineEntry) -> Option<&'a Device> {
    let routed = line.channels.iter().filter(|c| c.source.channel > 0);
    let mut all = routed.map(|c| sender_of(devices, &c.source).map(|x| x.0));
    let one = all.next()??;
    let same = all.all(|x| x.is_some_and(|x| x.id == one.id));
    (same && one.id != d.id).then_some(one)
}

/// What `d` sends to the line's receiver, never what that plays; and what to do where it is not what was
/// chosen. `why`: [`not_sent`].
fn says(devices: &[Device], d: &Device, line: &DanteLineEntry, why: &Option<Say>) -> Vec<Say> {
    if let Some(why) = why {
        return vec![why.clone()];
    }
    let receiver = display_name(&line.receiver.name);
    let to = &[("device", receiver.as_str())][..];
    let routed = || {
        let all = (1u16..).zip(&line.channels);
        all.filter(|(_, c)| c.source.channel > 0)
    };
    let mut out = Vec::new();
    if let Some((n, c)) = routed().find(|(_, c)| is_mute(c)) {
        let n = n.to_string();
        let source = display_name(&c.source.stream);
        let from = sender_of(devices, &c.source);
        let of = &[
            ("computer", d.name.as_str()),
            ("channel", &n),
            ("source", &source),
            ("device", from.map_or("", |x| &x.0.name)),
        ];
        // (What a device announced stands for some five minutes after it has lost power.)
        let off = from.is_some_and(|(x, off)| off || !x.reachable);
        let gone = c.state == dante_source::SILENT && (off || !d.hears(&c.source.stream));
        out.push(say(
            fill(
                match (gone, is_silent(line)) {
                    (true, true) => words::DANTE_SILENCE_MISSING,
                    (true, false) => words::DANTE_SILENCE_MISSING_ON,
                    (false, true) => words::DANTE_SILENCE,
                    (false, false) => words::DANTE_SILENCE_ON,
                },
                of,
            ),
            true,
        ));
        out.push(match (gone, from) {
            (true, Some((_, true))) => say(fill(words::DANTE_START_ON, of), false),
            (true, Some(_)) => say(fill(words::DANTE_CHECK_ON, of), false),
            (true, None) => say(words::DANTE_CHECK, false),
            // The engine's own sentence.
            _ => say(c.text.clone(), false),
        });
        out.push(say(words::DANTE_STAYS, false));
    } else if routed().any(|(_, c)| c.state < dante_source::SENT) {
        out.push(say(words::DANTE_STARTING, false));
    } else {
        let from = from_one(devices, d, line);
        let sentence = match from {
            _ if !is_routed(line) => words::DANTE_SENDS_NOTHING,
            Some(_) => words::DANTE_SENDS_FROM,
            None => words::DANTE_SENDS,
        };
        let of = &[
            ("computer", d.name.as_str()),
            ("sources", &sources(line)),
            ("device", from.map_or("", |x| &x.name)),
        ];
        out.push(say(fill(sentence, of), false));
        for (_, c) in routed().filter(|(_, c)| !c.text.is_empty()) {
            if out.iter().all(|x| x.text != c.text) {
                out.push(say(c.text.clone(), true));
            }
        }
    }
    match line.receiver_state {
        dante_receiver::OTHER_UNIT => out.push(say(fill(words::DANTE_ANOTHER, to), true)),
        dante_receiver::GONE => out.push(say(fill(words::DANTE_GONE, to), false)),
        _ => {}
    }
    out
}

/// One Dante device of the panel that has a line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineRow {
    /// 32 hexadecimal digits.
    pub uid: String,
    /// The Dante receiver's own.
    pub device_id: String,
    pub number: u16,
    /// The Dante receiver's name.
    pub receiver: String,
    pub address: String,
    /// Nobody is asked to set it up: its steps are closed.
    pub done: bool,
    /// Beside the steps: to do, done as a person said, or "" for one in use of which nobody said so.
    pub tag: &'static str,
    /// Something is chosen for it.
    pub routed: bool,
    /// What is sent to it, and what to do about a fault.
    pub says: Vec<Say>,
    /// Before the link to the steps; "" where a fault is not to be mended there.
    pub hint: &'static str,
    /// The computer that sends, and what it does: the first of the three parts.
    pub computer: String,
    pub sends: Say,
    pub sent: bool,
    /// What to do in Dante Controller, once, four texts a step: where, what, the value, a remark.
    pub steps: Vec<String>,
    /// Asked before it is removed.
    pub remove_ask: String,
    /// The engine that has it, by its key; and whether that can be asked now.
    pub engine: String,
    pub reachable: bool,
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
    /// The engine that is to carry them from here on, and its device ID; "": nothing is offered.
    pub engine: String,
    pub device_id: String,
    /// The button.
    pub press: String,
    /// Those that have the same lines and are told first to give them up.
    pub stop: Vec<String>,
    /// What becomes of it, each line and route that is lost by it among it: asked before.
    pub question: String,
}

/// A Dante device found that has no line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receiver {
    pub name: String,
    pub device_id: String,
    /// Its address, by which its own page is opened: what to do to hear it here is there.
    pub host: String,
    /// That it is not added, or which computer finds it where the one that sends does not.
    pub remark: String,
    /// A line can be made for it.
    pub can: bool,
}

/// The panel's own words, the same whatever is in it, in the order of page.mjs's drawLines.
const WORDS: &[&str] = &[
    words::DANTE_ADD_PRESS,
    words::DANTE_REMOVE,
    words::DANTE_DONE,
    words::DANTE_YOU,
    words::DANTE_CONTROLLER,
    words::DANTE_HAVE_DONE,
    words::DANTE_NO_CHECK,
    words::DANTE_HELP,
    words::DANTE_FROM_THEN,
    words::DANTE_MATRIX,
    words::DANTE_SEE,
    words::DANTE_HIDE,
    words::DANTE_FIRST,
];

/// The panel "Dante".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Panel {
    /// The engine that is asked, by its key; "" when none does Dante lines, and there is no panel.
    pub engine: String,
    pub rows: Vec<LineRow>,
    /// Those found that nothing is sent to.
    pub receivers: Vec<Receiver>,
    /// Why none can be added now ("" when one can).
    pub why_not: String,
    /// Which computer has to stay on; "" before the first line, and where it is gone.
    pub keep_on: String,
    pub words: &'static [&'static str],
    /// How many channels a line can have, from 1, in words.
    pub channels: Vec<String>,
    pub carry: Carry,
    /// That another computer carries lines too ("" when none does).
    pub note: String,
}

/// The delay of every line, on the page of the computer that sends them: chosen seldom, and looked for
/// where its other settings are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Delay {
    pub label: &'static str,
    pub now: u16,
    pub choices: [u16; 2],
    /// Asked before another is taken; `{ms}` is that one.
    pub ask: &'static str,
}

/// None for a computer that carries no line.
pub(super) fn delay(d: &Device) -> Option<Delay> {
    let l = d.dante.as_ref().filter(|_| carries(d))?;
    Some(Delay {
        label: words::DANTE_DELAY,
        now: l.delay_ms,
        choices: crate::dante::document::DELAYS_MS,
        ask: words::DANTE_DELAY_ASK,
    })
}

fn hex(id: &[u8; 16]) -> String {
    crate::ident::hex(id)
}

/// What a person does in Dante Controller, once, for a line: where, what, the value and a remark, by the
/// names it uses, which it has in English alone. By Audinate's public user guide (webhelp, "AES67 Config"
/// and "RTP Config", read 2026-12-26): the prefix has to match, or the subscription only seems to succeed.
/// Some devices have a tab RTP Config instead (mode AES67, RTP Latency 2 ms, which our delays count), and
/// one without AES67, or that a Dante domain manages, has neither: that is behind the panel's Help, in the
/// wiki. How the line reads in the Routing view is UNVERIFIED.
fn steps(line: &DanteLineEntry) -> Vec<String> {
    let mut group = line.group.split('.');
    let prefix = [group.next().unwrap_or(""), group.next().unwrap_or("")].join(".");
    let (device, name) = (display_name(&line.receiver.name), display_name(&line.name));
    let last = line.channels.len().to_string();
    let of = &[
        ("device", device.as_str()),
        ("name", &name),
        ("last", &last),
    ];
    let link = match line.channels.len() {
        1 => words::DANTE_LINK_ONE,
        2 => words::DANTE_LINK_TWO,
        _ => words::DANTE_LINK,
    };
    let to = match line.channels.len() {
        1 => words::DANTE_LINK_TO_ONE,
        _ => words::DANTE_LINK_TO,
    };
    let (link, to) = (fill(link, of), fill(to, of));
    #[rustfmt::skip]
    let steps = [
        "Device View, AES67 Config", "AES67 Mode", "Enabled", words::DANTE_RESTART,
        words::DANTE_SAME_TAB, "RTP Multicast Address Prefix", &prefix, "",
        "Routing", &link, &to, "",
    ];
    steps.iter().map(|x| x.to_string()).collect()
}

fn row(devices: &[Device], d: &Device, line: &DanteLineEntry) -> LineRow {
    let receiver = display_name(&line.receiver.name);
    let to = &[("device", receiver.as_str())][..];
    let why = not_sent(devices, d, line);
    let says = says(devices, d, line, &why);
    let other_unit = line.receiver_state == dante_receiver::OTHER_UNIT;
    let stands_by = line.state == dante_line::NOT_OUR_TURN;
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
        address: line.group.clone(),
        device_id: hex(&line.receiver.device_id),
        done: !is_to_do(line),
        tag: match (is_to_do(line), is_set_up(line)) {
            (true, _) => words::DANTE_TO_DO,
            (_, true) => words::DANTE_DONE,
            _ => "",
        },
        routed: is_routed(line),
        hint: match is_routed(line) {
            _ if stands_by => "",
            _ if says.iter().any(|x| x.bad) && !other_unit => "",
            true => words::DANTE_CHANGE,
            false => words::DANTE_CHOOSE,
        },
        says,
        computer: d.name.clone(),
        sent: why.is_none(),
        sends: why.unwrap_or_else(|| {
            let name = display_name(&line.name);
            say(fill(words::DANTE_SENDS_STREAM, &[("name", &name)]), false)
        }),
        steps: steps(line),
        remove_ask: fill(
            match stands_by {
                true => words::DANTE_REMOVE_SPARE_ASK,
                false => words::DANTE_REMOVE_ASK,
            },
            &[to[0], ("computer", d.name.as_str())],
        ),
        engine: d.id.clone(),
        reachable: d.reachable,
        right,
        accept: match other_unit {
            true => hex(&line.heard),
            false => String::new(),
        },
        receiver,
    }
}

/// Whether `d` carries lines, by its own word.
#[inline(never)]
fn carries(d: &Device) -> bool {
    !carried(d).is_empty()
}

/// Whether both have the lines of one system.
#[inline(never)]
fn one_system(a: &Device, b: &Device) -> bool {
    let of = |d: &Device| d.dante.as_ref().map(|l| l.system).filter(|s| *s != [0; 16]);
    of(a).is_some() && of(a) == of(b)
}

/// How many of the lines `d` sends now.
#[inline(never)]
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
                    true => [" from ", &c.source.origin],
                    false => [""; 2],
                };
                let (name, n) = (display_name(&line.name), (n + 1).to_string());
                let of = [&name, " channel ", &n, ": ", &theirs, at[0], at[1]];
                out.push([&of.concat(), ", not ", &ours].concat());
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

/// `words` with the names of `a` and `b` in it.
#[inline(never)]
fn of_two(words: &str, a: &str, b: &str) -> String {
    fill(words, &[("a", a), ("b", b)])
}

/// `words` about `x` and what its copy has that `its` has not; nothing where there is nothing.
#[inline(never)]
fn otherwise(words: &str, x: &Device, its: &DanteLinesEntry) -> String {
    let more = x.dante.as_ref().map_or(Vec::new(), |x| only_in(x, its));
    match more.is_empty() {
        true => String::new(),
        false => of_two(words, &x.name, &more.join("; ")),
    }
}

/// Whether `d` has any line, by its copy too.
fn has_any(d: &Device) -> bool {
    d.dante.as_ref().is_some_and(|l| !l.lines.is_empty())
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
    let others = devices.iter().filter(|x| is_beside(x, d) && carries(x));
    let others: Vec<&Device> = others.filter(|_| carries(d)).collect();
    let mut question = String::new();
    let to = if others.is_empty() {
        let first = l.chain.first();
        let sends = first.is_some_and(|c| c.state == dante_carrier::SENDS);
        // What was removed on the computer that sends, and is left here, is not sent again.
        let left = removed_on(devices, d, &l.lines[0]).is_some();
        // (A file that names two computers sends nothing, whoever they are.)
        if left || l.chain.len() < 2 && (sends || carries(d)) {
            return none;
        }
        let mut here = devices.iter().filter(|x| x.id == home && one_system(x, d));
        let here = here.find(|x| x.reachable && has_any(x));
        let to = here.unwrap_or(d);
        let its = to.dante.as_ref().unwrap_or(l);
        let first = first.map_or(String::new(), |c| display_name(&c.name));
        question = of_two("{a} sends to the Dante devices from now on. Nothing changes in Dante Controller. It sends what its copy has, and nothing that was changed since: {b}.", &to.name, &all_of(its));
        // What the page has read of the one that is gone.
        let gone = devices
            .iter()
            .filter(|x| x.id != to.id && !x.reachable && carries(x) && one_system(x, to));
        for x in gone {
            question += &otherwise(" {a} had this otherwise, and it is not sent: {b}.", x, its);
        }
        if !first.is_empty() && first != to.name {
            question += &of_two(
                " When {a} is back, press the button here again, so that it stops.",
                &first,
                "",
            );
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
        question = of_two(
            "{a} goes on sending to the Dante devices. No longer sends to them: {b}.",
            &d.name,
            &names.join(", "),
        );
        for x in &others {
            question += &otherwise(" {a} has this otherwise, and it is not sent: {b}.", x, l);
        }
    }
    Carry {
        engine: to.id.clone(),
        device_id: hex(&device_id),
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
    let has = |d: &&Device| has_any(d);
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
    let mut rows: Vec<LineRow> = l.lines.iter().map(|line| row(devices, d, line)).collect();
    let mut note = String::new();
    for x in devices.iter().filter(|x| x.id != d.id && carries(x)) {
        let same = one_system(x, d);
        // The last word of one that is gone, whose lines a copy here has; or one engine found under two
        // addresses (of two with one ID, a copied disk, alerts 25 and 39 say it).
        if same && !(carries(d) && is_beside(x, d)) {
            continue;
        }
        let sends = sending(d) > 0;
        note = of_two(match same {
            true if sends && sending(x) > 0 => "{b} and {a} both send to these devices, and only one computer should",
            true if sends => "{b} has these devices too, and stands by. After a power cut it may send, with its old routes: switch it off, or press the button below",
            true => "{a} and {b} both have these devices, and only one computer should send: switch one off",
            false => "{a} and {b} each send to Dante devices, and only one computer should: remove the devices of one, then add them on the other",
        }, &d.name, &x.name);
        if !same {
            rows.extend(carried(x).iter().map(|line| row(devices, x, line)));
        }
    }
    let carry = carry(devices, d, l, home);
    // The one that sends is gone: its rows say so, and the button what can be done.
    let gone = !carry.engine.is_empty() && carry.stop.is_empty();
    // Every Dante device that any computer finds, as the matrix lists none of them (matrix.rs); a line can be
    // made by `d` alone, for what it finds itself, by an identity.
    let mut receivers: Vec<Receiver> = Vec::new();
    let others = devices.iter().filter(|x| x.id != d.id);
    for x in [d].into_iter().chain(others) {
        for f in &x.devices_found {
            let known = f.aid != [0; 16];
            let device_id = hex(&f.aid);
            let host = super::address_host(&f.address).to_string();
            let mut all = devices.iter().flat_map(carried).chain(&l.lines);
            let has = known && all.any(|x| x.receiver.device_id == f.aid);
            let twice = receivers.iter().any(|r| match known {
                true => r.device_id == device_id,
                false => r.host == host,
            });
            if (f.caps >> caps::DANTE_FOUND) & 1 == 0 || has || twice {
                continue;
            }
            receivers.push(Receiver {
                name: f.name.clone(),
                device_id,
                host,
                remark: match x.id == d.id {
                    true => words::DANTE_NOT_ADDED.to_string(),
                    false => fill(
                        words::DANTE_FOUND_BY,
                        &[("other", &x.name), ("computer", &d.name)],
                    ),
                },
                can: known && x.id == d.id && !gone,
            });
        }
    }
    super::sort_with(&mut receivers, |a, b| super::name_order(&a.name, &b.name));
    let why_not = if !d.reachable {
        [&d.name, " is not reachable"].concat()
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
    let named = l
        .chain
        .first()
        .map(|c| c.name.as_str())
        .filter(|n| !n.is_empty());
    let channels =
        (2..=CHANNELS).map(|n| fill(words::DANTE_CHANNELS, &[("channels", &n.to_string())]));
    Panel {
        engine: d.id.clone(),
        keep_on: match l.lines.is_empty() || gone {
            true => String::new(),
            false => {
                let computer = display_name(named.unwrap_or(&d.name));
                fill(words::DANTE_KEEP_ON, &[("computer", &computer)])
            }
        },
        rows,
        receivers,
        why_not,
        words: WORDS,
        channels: [words::DANTE_CHANNEL_ONE.to_string()]
            .into_iter()
            .chain(channels)
            .collect(),
        carry,
        note,
    }
}

#[cfg(test)]
mod tests;
