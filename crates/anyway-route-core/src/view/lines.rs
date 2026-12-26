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

use anyway_control_face::numbers::{caps, dante_line, dante_receiver, dante_source};
use anyway_control_face::wire::{DanteLineEntry, DanteSourceEntry};
use serde::Serialize;

use super::matrix::{col_key, BlockKind, ColBlock, ColChannel, ColTarget, ReceiveDevice};
use super::status::{Status, StatusKind};
use super::take::Of;
use super::{display_name, readable, Call, Device, Port};

/// The section's name and key.
pub const SECTION: &str = "Dante lines";
pub const SECTION_KEY: &str = "lines";
/// The first number of a line's output, past every sound device's (256 each, from 1).
const FROM: u16 = 40_000;
const CHANNELS: u16 = 8;
/// The names of what the engines announce the lines as.
const MOST_NUMBER: u16 = (u16::MAX - FROM) / CHANNELS - 1;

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
    let not_known = [
        "sent on ",
        &line.name,
        "; what ",
        &to,
        " plays is not reported",
    ]
    .concat();
    let (kind, words, reason) = match (d.reachable, c.state) {
        (false, _) => (
            StatusKind::Unknown,
            "State unknown",
            "the page cannot reach this engine now".to_string(),
        ),
        (_, dante_source::SENT) if c.text.is_empty() => (StatusKind::Unknown, "Sent", not_known),
        (_, dante_source::SENT) => (StatusKind::Dropouts, "Sent", c.text.clone()),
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
pub(super) fn devices(d: &Device) -> Vec<ReceiveDevice> {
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
                name: ["Out ", &number].concat(),
                // Its state is in the panel, and each route's in its crossing.
                words: match line.text.as_str() {
                    "" => line.name.clone(),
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

/// How a line stands, in words, and whether that needs attention.
fn state_words(line: &DanteLineEntry) -> (String, bool) {
    if !line.text.is_empty() {
        return (line.text.clone(), true);
    }
    for (n, c) in (1..).zip(&line.channels) {
        let sent = c.state == dante_source::SENT;
        let fault = c.state > dante_source::SENT || sent && !c.text.is_empty();
        if fault {
            return (format!("channel {n}: {}", c.text), true);
        }
    }
    match line.receiver_state {
        dante_receiver::OTHER_UNIT => {
            let name = display_name(&line.receiver.name);
            return (format!("another device answers to {name}"), true);
        }
        dante_receiver::GONE => return ("sent; its receiver is not here".to_string(), false),
        _ => {}
    }
    let words = match line.state {
        dante_line::SENDING => "sent",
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
    /// "1, 2".
    pub channels: String,
    pub state: String,
    pub bad: bool,
    /// What to do in Dante Controller, once.
    pub steps: Vec<String>,
    /// The device that answers to the receiver's name now, where it is another: what accepting it
    /// takes; else "".
    pub accept: String,
}

/// A Dante device that a line can be made for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receiver {
    pub name: String,
    pub device_id: String,
}

/// The panel "Dante lines".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Panel {
    /// The engine that is asked, by its key; "" when none does Dante lines, and there is no panel.
    pub engine: String,
    pub rows: Vec<LineRow>,
    pub receivers: Vec<Receiver>,
    /// Why none can be added now ("" when one can).
    pub why_not: String,
    /// The computer that carries them, or is to.
    pub carrier: String,
    pub delay_ms: u16,
    pub delays_ms: [u16; 2],
}

fn hex(id: &[u8; 16]) -> String {
    crate::ident::hex(id)
}

/// What a person does in Dante Controller, once, for a line. By Audinate's public user guide
/// (webhelp, "AES67 Config" and "RTP Config", read 2026-12-26): the tab's two names, AES67 Mode, and
/// that the prefix has to match or the subscription only seems to succeed. How the line reads in the
/// Routing view is UNVERIFIED against the program.
fn steps(line: &DanteLineEntry, channels: &str) -> Vec<String> {
    let to = display_name(&line.receiver.name);
    let name = display_name(&line.name);
    let mut group = line.group.split('.');
    let prefix = [group.next().unwrap_or(""), group.next().unwrap_or("")].join(".");
    let s = if line.channels.len() > 1 { "s" } else { "" };
    vec![
        format!("Device View of {to}, AES67 Config (or RTP Config): AES67 Mode Enabled, RTP Multicast Address Prefix {prefix}. Restart the device if it asks for that."),
        format!("Routing: find the transmitter {name} ({}).", line.group),
        format!("Connect its channel{s} {channels} to channel{s} {channels} of {to}."),
    ]
}

/// The panel, of the engine that carries the lines; before the first line of the one the controller is
/// connected to (`home`).
pub fn panel(devices: &[Device], home: &str) -> Panel {
    let able = || devices.iter().filter(|d| d.dante.is_some());
    let empty = |d: &&Device| d.dante.as_ref().is_some_and(|l| l.chain.is_empty());
    let carries = |d: &&Device| {
        let first = d.dante.as_ref().and_then(|l| l.chain.first());
        first
            .zip(d.info.as_ref())
            .is_some_and(|(c, i)| c.device_id == i.aid)
    };
    let at_home = |d: &&Device| d.id == home;
    // With lines somewhere, their own computer; else, where it is not here, one that knows them.
    let d = able()
        .find(carries)
        .or_else(|| able().find(|d| !empty(d)))
        .or_else(|| able().find(at_home))
        .or_else(|| able().next());
    let Some((d, l)) = d.and_then(|d| Some((d, d.dante.as_ref()?))) else {
        return Panel::default();
    };
    let rows = l.lines.iter().map(|line| {
        let all: Vec<String> = (1..=line.channels.len()).map(|n| n.to_string()).collect();
        let channels = all.join(", ");
        let (state, bad) = state_words(line);
        LineRow {
            uid: hex(&line.uid),
            number: line.number,
            receiver: display_name(&line.receiver.name),
            name: display_name(&line.name),
            address: line.group.clone(),
            steps: steps(line, &channels),
            channels,
            state,
            bad,
            accept: match line.receiver_state {
                dante_receiver::OTHER_UNIT => hex(&line.heard),
                _ => String::new(),
            },
        }
    });
    let mut receivers: Vec<Receiver> = Vec::new();
    for f in &d.devices_found {
        let dante = (f.caps >> caps::DANTE_FOUND) & 1 == 1 && f.aid != [0; 16];
        let has = l.lines.iter().any(|x| x.receiver.device_id == f.aid);
        let device_id = hex(&f.aid);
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
        format!("{0} of {0} Dante lines in use", l.max_lines)
    } else if l.wait > 0 {
        "Looking for other lines first (30 s)".to_string()
    } else if receivers.is_empty() {
        "No other Dante device is found".to_string()
    } else {
        String::new()
    };
    let carrier = l.chain.first().map(|c| c.name.clone());
    Panel {
        engine: d.id.clone(),
        rows: rows.collect(),
        receivers,
        why_not,
        carrier: display_name(&carrier.unwrap_or_else(|| d.name.clone())),
        delay_ms: l.delay_ms,
        delays_ms: crate::dante::document::DELAYS_MS,
    }
}

#[cfg(test)]
mod tests;
