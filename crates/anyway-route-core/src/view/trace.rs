// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A trace: the path of one channel, up to where it comes from and down to everywhere it goes,
//! step by step with each step's health. A line is `[Input?, Send, Receive, Output?]`: the
//! input a send carries (an engine's), the send, an engine's receive, the output it plays on.
//! A line into one of the phone's ears ends `[Send, Listen]`.
//! The first bad step is red; every step after it is "after a problem". There are no level
//! meters: the input and output steps measure nothing ([`Mark::NotMeasured`], "—").
//!
//! It follows the stream the matrix draws a route on, so that a trace and the matrix agree on
//! which of two streams of one name a receive plays.

use crate::words::screen;
use serde::{Deserialize, Serialize};

use super::matrix::{
    channel_kind, col_key, output_kind, row_key, ChannelKind, ColTarget, Matrix, RowKind,
};
use super::sorted::SortedMap;
use super::status::{rises, send_text, StatusKind};
use super::{device_row, ports_of, sends_of, subscriptions_of, Device, OcaIODirection};
#[cfg(feature = "phone")]
use super::{listen::Ear, matrix::LISTEN_DEVICE};

/// Where a trace starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TraceFrom {
    /// A stream's channel: down to every receive of it.
    Send {
        name: String,
        destination: String,
        channel: u16,
    },
    /// An engine's output: up to what feeds it.
    Receive { device: String, output: u16 },
    /// An engine's input: down through every send channel that carries it.
    Input { device: String, input: u16 },
    /// One of the phone's ears: up to what it plays (feature `phone`).
    #[cfg(feature = "phone")]
    Listen { ear: Ear },
}

/// A step's health.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mark {
    Ok,
    /// The first bad step: red.
    Problem,
    /// After the first bad step.
    AfterProblem,
    Off,
    /// The controller cannot tell: never red.
    Unknown,
    /// It has no state of its own: a card's channel, of which only the level is known (the
    /// screen says it live, `trace_view::Said::level_of`).
    #[default]
    NotMeasured,
}

impl Mark {
    /// A state's mark: playing is ok; dropouts and no sound are a problem; off and silent are
    /// off; unknown is unknown.
    pub fn of(kind: StatusKind) -> Mark {
        match kind {
            StatusKind::Playing => Mark::Ok,
            StatusKind::Dropouts | StatusKind::NoSound => Mark::Problem,
            StatusKind::Off | StatusKind::Silent => Mark::Off,
            StatusKind::Unknown => Mark::Unknown,
        }
    }
}

/// What a step is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepKind {
    #[default]
    Input,
    Send,
    Receive,
    Output,
    /// One of the phone's ears (feature `phone`).
    #[cfg(feature = "phone")]
    Listen,
}

/// One step of a line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub kind: StepKind,
    /// The device's key, and its name as shown.
    pub device: String,
    pub device_name: String,
    pub label: String,
    /// An input step's input and an output step's (or a receive's) output, 1-based; else 0.
    pub index: u16,
    /// The matrix key of the send channel's row a send, receive or input step is of ("" for an
    /// output step).
    pub row: String,
    /// The kind of the device's channels (an engine's, when read).
    pub channel_kind: Option<ChannelKind>,
    pub words: String,
    pub reason: String,
    /// A receive's stream, not arriving: when it was last heard (ms since 1970; see
    /// [`super::status::Status`]).
    pub heard_ms: Option<u64>,
    pub mark: Mark,
    /// A receive's lost and late packets over the last read, while there is one.
    pub lost: Option<u64>,
    pub late: Option<u64>,
    /// A receive's clock, in one word ("" when not known).
    pub clock: String,
}

/// A trace: its lines, a note when there is nothing to follow, and the matrix keys of the
/// rows and columns it passes, to highlight.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trace {
    pub lines: Vec<Vec<Step>>,
    pub note: String,
    pub rows: Vec<String>,
    pub cols: Vec<String>,
}

/// Marks a line: the first problem is the first bad step, unless a step turned off comes
/// before it, which is then the cause and red. Every step after the first bad one is "after a
/// problem". A line with no problem is left as it is.
pub fn mark_line(steps: &mut [Step]) {
    let Some(p) = steps.iter().position(|s| s.mark == Mark::Problem) else {
        return;
    };
    let first = steps[..p]
        .iter()
        .position(|s| s.mark == Mark::Off)
        .unwrap_or(p);
    steps[first].mark = Mark::Problem;
    for s in &mut steps[first + 1..] {
        s.mark = Mark::AfterProblem;
    }
}

/// A row of the matrix: a stream's channel and the device it is under.
#[derive(Clone, Debug, Default)]
pub(super) struct RowAt {
    pub key: String,
    pub name: String,
    pub destination: String,
    pub channel: u16,
    pub device: String,
    pub device_name: String,
    pub kind: RowKind,
    pub missing: bool,
    /// Another stream has its name ([`super::matrix::SendGroup::shared`]).
    pub shared: bool,
}

/// Every row, in the matrix's order.
pub(super) fn rows_of(m: &Matrix) -> Vec<RowAt> {
    let mut out = Vec::new();
    for l in &m.sends {
        for d in &l.devices {
            for g in &d.groups {
                for c in &g.channels {
                    out.push(RowAt {
                        key: c.key.clone(),
                        name: c.name.clone(),
                        destination: c.destination.clone(),
                        channel: c.n,
                        device: d.key.clone(),
                        device_name: d.name.clone(),
                        kind: d.kind,
                        missing: g.missing,
                        shared: g.shared,
                    });
                }
            }
        }
    }
    out
}

/// Every column a route may name, in the matrix's order, then the outputs the engines' maps
/// name that are no column (a card that no longer has them): key → (engine, output).
pub(super) fn cols_of(m: &Matrix, devices: &[Device]) -> Vec<(String, String, u16)> {
    let mut out: Vec<(String, String, u16)> = Vec::new();
    for l in &m.receives {
        for d in &l.devices {
            for b in &d.blocks {
                for c in &b.channels {
                    let (device, output) = match &c.target {
                        ColTarget::Output { device, index } => (device.as_str(), *index),
                        #[cfg(feature = "phone")]
                        ColTarget::Listen { ear } => (LISTEN_DEVICE, ear.output()),
                    };
                    out.push((c.key.clone(), device.to_owned(), output));
                }
            }
        }
    }
    let mut extra: SortedMap<(usize, u16), (String, String, u16)> = SortedMap::new();
    let order: Vec<&str> = m
        .receives
        .iter()
        .flat_map(|l| &l.devices)
        .map(|d| d.key.as_str())
        .collect();
    for d in devices {
        let Some(at) = order.iter().position(|k| *k == d.id) else {
            continue;
        };
        for s in subscriptions_of(d) {
            for (_, p) in &s.map {
                if p.direction != OcaIODirection::Output {
                    continue;
                }
                let key = col_key(&d.id, p.index);
                if !out.iter().any(|(k, _, _)| *k == key) {
                    extra.insert((at, p.index), (key, d.id.clone(), p.index));
                }
            }
        }
    }
    out.extend(extra.into_values());
    out
}

fn device_of<'a>(devices: &'a [Device], id: &str) -> Option<&'a Device> {
    devices.iter().find(|d| d.id == id)
}

/// An engine's send of a row's stream.
pub(super) fn send_of<'a>(devices: &'a [Device], row: &RowAt) -> Option<(&'a Device, super::Send)> {
    if row.kind != RowKind::Engine {
        return None;
    }
    let d = device_of(devices, &row.device)?;
    let s = sends_of(d)
        .into_iter()
        .rfind(|s| s.name == row.name && s.destination == row.destination)?;
    Some((d, s))
}

/// The input step of a row whose send is an engine's: the input its channel carries.
pub(super) fn input_step(devices: &[Device], row: &RowAt) -> Option<Step> {
    let (d, s) = send_of(devices, row)?;
    let index = *s.inputs.get(usize::from(row.channel).checked_sub(1)?)?;
    let (_, inputs) = ports_of(d);
    let port = inputs.iter().find(|p| p.index == index);
    let (label, words, mark) = match port {
        None if index == 0 => (
            screen::PAGE_NO_INPUT.to_string(),
            screen::PAGE_SENDS_SILENCE,
            Mark::NotMeasured,
        ),
        Some(p) => (p.name.clone(), "—", Mark::NotMeasured),
        None => (
            format!("In {index}"),
            "the card no longer has this input",
            Mark::Problem,
        ),
    };
    Some(Step {
        kind: StepKind::Input,
        device: d.id.clone(),
        device_name: row.device_name.clone(),
        label,
        index,
        row: row.key.clone(),
        channel_kind: channel_kind(d),
        words: words.to_string(),
        mark,
        ..Step::default()
    })
}

/// The send step of a row.
pub(super) fn send_step(devices: &[Device], row: &RowAt) -> Step {
    let mut step = Step {
        kind: StepKind::Send,
        device: row.device.clone(),
        device_name: row.device_name.clone(),
        label: format!("{} {}", super::display_name(&row.name), row.channel),
        row: row.key.clone(),
        ..Step::default()
    };
    let (words, reason, mark) = match send_of(devices, row) {
        Some((d, s)) => {
            step.channel_kind = channel_kind(d);
            step.clock = device_row(d).clock_state;
            match (d.reachable, s.fine) {
                (false, _) => (
                    "State unknown".to_string(),
                    "the page cannot reach this engine now",
                    Mark::Unknown,
                ),
                (true, None) => (
                    "State unknown".to_string(),
                    "its state has not been read yet",
                    Mark::Unknown,
                ),
                (true, Some(1)) => (send_text(1), "", Mark::Ok),
                (true, Some(0)) => (send_text(0), "", Mark::Off),
                (true, Some(f)) => (send_text(f), "", Mark::Problem),
            }
        }
        None if row.missing => (
            crate::words::screen::PAGE_NOT_FOUND.to_string(),
            "",
            Mark::Problem,
        ),
        None if row.device == super::matrix::DESCRIBED_DEVICE => (
            crate::words::screen::PAGE_DESCRIBED.to_string(),
            "",
            Mark::Ok,
        ),
        None => ("found on the network".to_string(), "", Mark::Ok),
    };
    // "Sending", as a receive's "Playing" (the tree draws it so; the trace's line lowers it).
    step.words = super::device_page::capital(&words);
    step.reason = reason.to_string();
    step.mark = mark;
    step
}

/// The receive step of a route from `row` to engine `device`'s output `output`.
pub(super) fn receive_step(
    m: &Matrix,
    devices: &[Device],
    row: &RowAt,
    device: &str,
    output: u16,
) -> Step {
    let d = device_of(devices, device);
    let status = m.route(&row.key, &col_key(device, output));
    // A Dante output block: received here, and sent on.
    let on = d.and_then(|d| super::blocks::block_at(d, output));
    let on = on.map(|(l, _)| ["sent on ", &super::display_name(&l.name)].concat());
    let mut step = Step {
        kind: StepKind::Receive,
        device: device.to_string(),
        device_name: d
            .map(|d| super::display_name(&d.shown_name()))
            .unwrap_or_else(|| device.to_string()),
        label: match d.and_then(|d| d.output_group(output)) {
            _ if on.is_some() => on.clone().unwrap_or_default(),
            // By its place on that device, not its number among all of them.
            Some(g) => format!("receive {}", output - g.first + 1),
            None => format!("receive {output}"),
        },
        index: output,
        row: row.key.clone(),
        channel_kind: d.and_then(|d| output_kind(d, output)),
        ..Step::default()
    };
    match status {
        Some(s) => {
            step.words = s.words.clone();
            step.reason = s.reason.clone();
            step.heard_ms = s.heard_ms;
            step.mark = Mark::of(s.kind);
        }
        None => {
            step.words = "Silent".to_string();
            step.reason = "nothing connected".to_string();
            step.mark = Mark::Off;
        }
    }
    if let Some(d) = d {
        step.clock = device_row(d).clock_state;
        let sub = subscriptions_of(d).into_iter().find(|s| {
            s.name == row.name
                && s.map.iter().any(|(ch, p)| {
                    *ch == row.channel && p.direction == OcaIODirection::Output && p.index == output
                })
        });
        if let Some(r) = sub.and_then(|s| rises(&d.counter_reads).get(&s.id).cloned()) {
            step.lost = Some(r.last.lost);
            step.late = Some(r.last.late);
        }
    }
    step
}

/// The output step of engine `device`'s output `output`.
pub(super) fn output_step(devices: &[Device], device: &str, output: u16) -> Step {
    let d = device_of(devices, device);
    if let Some((line, channel)) = d.and_then(|d| super::blocks::block_at(d, output)) {
        return Step {
            kind: StepKind::Output,
            device: device.to_string(),
            device_name: super::display_name(&line.name),
            label: super::blocks::label(line, channel),
            index: output,
            words: "not reported".to_string(),
            mark: Mark::Unknown,
            ..Step::default()
        };
    }
    let port = d.and_then(|d| ports_of(d).0.into_iter().find(|p| p.index == output));
    let (label, words, mark) = match port {
        Some(p) => (p.name, "—", Mark::NotMeasured),
        None if super::blocks::is_block(output) => (
            "Dante output block".to_string(),
            "this Dante output block was removed",
            Mark::Problem,
        ),
        None => (
            format!("Out {output}"),
            "the card no longer has this output",
            Mark::Problem,
        ),
    };
    Step {
        kind: StepKind::Output,
        device: device.to_string(),
        device_name: d
            .map(|d| super::display_name(&d.shown_name()))
            .unwrap_or_else(|| device.to_string()),
        label,
        index: output,
        channel_kind: d.and_then(|d| output_kind(d, output)),
        words: words.to_string(),
        mark,
        ..Step::default()
    }
}

/// The step of the phone's ear `ear`, playing `row` if it plays anything.
#[cfg(feature = "phone")]
fn listen_end(m: &Matrix, row: Option<&RowAt>, ear: Ear) -> Step {
    let status = row.and_then(|r| m.route(&r.key, &col_key(LISTEN_DEVICE, ear.output())));
    let mut step = Step {
        kind: StepKind::Listen,
        device: LISTEN_DEVICE.to_string(),
        device_name: "This phone".to_string(),
        label: format!("Listen {}", ear.side()),
        index: ear.output(),
        row: row.map(|r| r.key.clone()).unwrap_or_default(),
        ..Step::default()
    };
    match status {
        Some(s) => {
            step.words = s.words.clone();
            step.reason = s.reason.clone();
            step.heard_ms = s.heard_ms;
            step.mark = Mark::of(s.kind);
        }
        None => {
            step.words = "Silent".to_string();
            step.reason = "nothing connected".to_string();
            step.mark = Mark::Off;
        }
    }
    step
}

/// One line, marked: from `row` to engine `device`'s output `output`, or the row alone.
pub(super) fn line(
    m: &Matrix,
    devices: &[Device],
    row: &RowAt,
    to: Option<(&str, u16)>,
) -> Vec<Step> {
    let mut steps: Vec<Step> = input_step(devices, row).into_iter().collect();
    steps.push(send_step(devices, row));
    match to {
        #[cfg(feature = "phone")]
        Some((LISTEN_DEVICE, output)) => {
            steps.push(listen_end(m, Some(row), Ear::of_output(output)));
        }
        Some((device, output)) => {
            steps.push(receive_step(m, devices, row, device, output));
            steps.push(output_step(devices, device, output));
        }
        None => {}
    }
    mark_line(&mut steps);
    steps
}

pub(super) fn push_once(v: &mut Vec<String>, k: &str) {
    if !v.iter().any(|x| x == k) {
        v.push(k.to_string());
    }
}

/// Down from a row: a line per column routed from it, in column order.
fn down(
    m: &Matrix,
    devices: &[Device],
    row: &RowAt,
    cols: &[(String, String, u16)],
    t: &mut Trace,
) -> bool {
    push_once(&mut t.rows, &row.key);
    let Some(to) = m.routes.get(&row.key) else {
        t.lines.push(line(m, devices, row, None));
        return false;
    };
    let mut any = false;
    for (key, device, output) in cols {
        if to.contains_key(key) {
            any = true;
            push_once(&mut t.cols, key);
            t.lines.push(line(m, devices, row, Some((device, *output))));
        }
    }
    if !any {
        t.lines.push(line(m, devices, row, None));
    }
    any
}

/// The trace of one channel.
pub fn trace(m: &Matrix, devices: &[Device], from: &TraceFrom) -> Trace {
    let rows = rows_of(m);
    let cols = cols_of(m, devices);
    let mut t = Trace::default();
    match from {
        TraceFrom::Send {
            name,
            destination,
            channel,
        } => {
            let key = row_key(name, destination, *channel);
            let row = rows
                .iter()
                .find(|r| r.key == key)
                .cloned()
                .unwrap_or(RowAt {
                    key,
                    name: name.clone(),
                    destination: destination.clone(),
                    channel: *channel,
                    device: String::new(),
                    device_name: String::new(),
                    kind: RowKind::None,
                    missing: true,
                    shared: false,
                });
            if !down(m, devices, &row, &cols, &mut t) {
                t.note = "not received anywhere".to_string();
            }
        }
        TraceFrom::Receive { device, output } => {
            let col = col_key(device, *output);
            t.cols.push(col.clone());
            let feeding = rows
                .iter()
                .find(|r| m.routes.get(&r.key).is_some_and(|c| c.contains_key(&col)));
            match feeding {
                Some(row) => {
                    t.rows.push(row.key.clone());
                    t.lines.push(line(m, devices, row, Some((device, *output))));
                }
                None => {
                    let mut steps = vec![output_step(devices, device, *output)];
                    mark_line(&mut steps);
                    t.lines.push(steps);
                    t.note = "nothing connected".to_string();
                }
            }
        }
        #[cfg(feature = "phone")]
        TraceFrom::Listen { ear } => {
            let col = col_key(LISTEN_DEVICE, ear.output());
            t.cols.push(col.clone());
            let feeding = rows
                .iter()
                .find(|r| m.routes.get(&r.key).is_some_and(|c| c.contains_key(&col)));
            match feeding {
                Some(row) => {
                    t.rows.push(row.key.clone());
                    let to = Some((LISTEN_DEVICE, ear.output()));
                    t.lines.push(line(m, devices, row, to));
                }
                None => {
                    t.lines.push(vec![listen_end(m, None, *ear)]);
                    t.note = "nothing connected".to_string();
                }
            }
        }
        TraceFrom::Input { device, input } => {
            let carrying: Vec<&RowAt> = match device_of(devices, device) {
                Some(d) => sends_of(d)
                    .iter()
                    .filter(|s| !s.destination.is_empty())
                    .flat_map(|s| {
                        s.inputs
                            .iter()
                            .enumerate()
                            .filter(|(_, i)| *i == input)
                            .map(|(k, _)| row_key(&s.name, &s.destination, k as u16 + 1))
                            .collect::<Vec<_>>()
                    })
                    .filter_map(|key| rows.iter().find(|r| r.key == key))
                    .collect(),
                None => Vec::new(),
            };
            if carrying.is_empty() {
                t.note = "no send carries it".to_string();
            }
            for row in carrying {
                down(m, devices, row, &cols, &mut t);
            }
        }
    }
    t
}

#[cfg(test)]
mod tests;
