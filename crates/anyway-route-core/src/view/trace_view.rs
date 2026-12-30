// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A trace in the words the screens draw: the trace panel (desktop) and the sheet (narrow and
//! phone) show the same steps, so their headings, the words on each line and which value opens
//! what are one rule here. It is built on [`trace`]: the steps it walks are the trace's, and
//! the sections follow the trace's own line order (the matrix's column order).
//!
//! A value that opens something is a [`Said`] with `opens`: the screen draws it linked, and a
//! tap on it goes through [`super::lock::tap`].

// `drawn` gives a String to the phone and what it was given to the page.
#![cfg_attr(not(feature = "phone"), allow(clippy::borrow_deref_ref))]

use serde::{Deserialize, Serialize};

#[cfg(feature = "phone")]
use super::listen::Ear;
use super::lock::{Target, ValueOf};
use super::matrix::{col_key, row_key, ChannelKind, Matrix, LISTEN_DEVICE};
#[cfg(feature = "phone")]
use super::status::Status;
use super::status::{sub_status, StatusKind};
use super::trace::{rows_of, trace, Mark, Step, StepKind, TraceFrom};
use super::tree::channel_ranges;
use super::{
    alert_key, display_name, location::Location, subscriptions_of, Device, OcaIODirection, Sub,
};

/// A count as said: one not read yet is a dash, as the tree says it.
fn count(n: Option<u64>) -> String {
    n.map_or_else(|| "—".to_string(), |n| n.to_string())
}

/// A piece of a line: its words and what a tap on it opens. With `at_ms` the screen draws that
/// time (ms since 1970) in its own clock format in place of `words`. With `level_of` it draws that
/// channel's level as it is now (`crate::levels::words`) in place of `words`, which say that it
/// is not measured: a screen with no levels says so.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    pub words: String,
    pub opens: Option<Target>,
    pub at_ms: Option<u64>,
    /// Whose level: a row's or a column's key, or [`input_key`] or [`output_key`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level_of: Option<String>,
}

/// The key of the level of an engine's input.
pub fn input_key(device: &str, index: u16) -> String {
    format!("i\u{1}{device}\u{1}{index}")
}

/// The key of the level of what an engine's output plays (a column's key is of what is received
/// for it).
pub fn output_key(device: &str, index: u16) -> String {
    format!("p\u{1}{device}\u{1}{index}")
}

/// One line of a step: its parts, the state's square before the first part, and whether it is
/// the first problem (red).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub parts: Vec<Said>,
    pub mark: Option<StatusKind>,
    pub problem: bool,
}

/// One step. `kind` is "Jack", "Apps", "Send", "Receive" or "Listen" (drawn in small capitals);
/// `dest` marks where the sound ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepView {
    pub kind: String,
    pub what: Vec<Said>,
    pub lines: Vec<Line>,
    pub dest: bool,
    /// Which of the phone's ears a "Listen" step is; absent on any other (and in the page's
    /// build, without the feature `phone`, which has no Listen steps).
    #[cfg(feature = "phone")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ear: Option<Ear>,
}

/// A heading and its steps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceSection {
    pub heading: String,
    pub steps: Vec<StepView>,
}

/// A trace as the screens draw it. `rows`, `cols` and `note` are the trace's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceView {
    pub what: String,
    pub sub: String,
    pub sections: Vec<TraceSection>,
    pub tools: Vec<Said>,
    pub note: String,
    pub rows: Vec<String>,
    pub cols: Vec<String>,
}

/// How the trace is drawn: on the phone there is no title and a one-line trace is one section.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceViewOptions {
    pub phone: bool,
}

fn plain(words: impl Into<String>) -> Said {
    Said {
        words: words.into(),
        opens: None,
        at_ms: None,
        level_of: None,
    }
}

fn link(words: impl Into<String>, opens: Target) -> Said {
    Said {
        words: words.into(),
        opens: Some(opens),
        at_ms: None,
        level_of: None,
    }
}

fn value(of: ValueOf) -> Target {
    Target::Value { of }
}

fn line(parts: Vec<Said>, mark: Option<StatusKind>, problem: bool) -> Line {
    Line {
        parts,
        mark,
        problem,
    }
}

/// A step's level, as it is now.
fn level(key: String) -> Line {
    let words = format!("level {}", crate::levels::words(f64::NAN, f64::NAN));
    let said = Said {
        level_of: Some(key),
        ..plain(words)
    };
    line(vec![said], None, false)
}

fn say(text: impl Into<String>) -> Line {
    line(vec![plain(text)], None, false)
}

pub(super) fn kind_word(k: Option<ChannelKind>) -> &'static str {
    k.unwrap_or(ChannelKind::Jack).word()
}

/// An output's kind and its name on its device. A Dante line's is the Dante device's, not the
/// computer's that sends to it: "1" alone would read as an output of that computer.
pub(super) fn output_words(s: &Step) -> (&'static str, String) {
    match super::lines::is_line(s.index) {
        true => ("Dante", format!("{} {}", s.device_name, s.label)),
        false => (kind_word(s.channel_kind), s.label.clone()),
    }
}

/// A channel of a step in words, as its block is named: an app's "app 1", a jack's "in 1" or
/// "out 1" (the mockups' "Laptop app 1 · Rec 1", "Amp rack out 1 · Main L").
fn channel_of(s: &Step, jack: &str) -> String {
    let word = match s.channel_kind {
        Some(ChannelKind::App) => "app",
        _ => jack,
    };
    format!("{word} {} · {}", s.index, s.label)
}

fn device_link(device: &str, name: &str) -> Said {
    link(
        name,
        Target::DeviceName {
            device: device.to_string(),
        },
    )
}

/// The row a send step is of: its stream and channel.
struct Row {
    key: String,
    name: String,
    destination: String,
    channel: u16,
}

impl Row {
    fn send(&self) -> ValueOf {
        ValueOf::Send {
            name: self.name.clone(),
            destination: self.destination.clone(),
            channel: self.channel,
        }
    }
}

fn find<'a>(devices: &'a [Device], id: &str) -> Option<&'a Device> {
    devices.iter().find(|d| d.id == id)
}

/// A subscription's lowest output, the receive it is opened by.
fn first_output(s: &Sub) -> Option<u16> {
    s.map
        .iter()
        .filter(|(_, p)| p.direction == OcaIODirection::Output)
        .map(|(_, p)| p.index)
        .min()
}

/// The subscription of `d` that plays `row` on output `output`.
fn sub_of(d: &Device, row: &Row, output: u16) -> Option<Sub> {
    subscriptions_of(d).into_iter().find(|s| {
        s.name == row.name
            && s.map.iter().any(|(ch, p)| {
                *ch == row.channel && p.direction == OcaIODirection::Output && p.index == output
            })
    })
}

/// A raised alert of `d` about subscription `sub`: what opens it (the alert itself, not a
/// trace), and when it was raised (as the alert list says it: [`super::alerts::time_ms`]; `None` when not
/// known).
fn alert_about(d: &Device, sub: u32) -> Option<(Target, Option<u64>)> {
    let a = d.alerts.iter().find(|a| a.endpoint == sub)?;
    let ms = super::alerts::time_ms(&a.since);
    Some((
        // `subscription: None` is a ruling: the trace's Alert tool opens the alert itself, not
        // the trace that is already open.
        value(ValueOf::Alert {
            device: d.id.clone(),
            id: alert_key(d, a),
            subscription: None,
            send: None,
        }),
        (ms > 0).then_some(ms),
    ))
}

/// A send state's square: sending is playing, turned off is off, a problem is red.
pub(super) fn send_kind(m: Mark) -> StatusKind {
    match m {
        Mark::Ok => StatusKind::Playing,
        Mark::Off => StatusKind::Off,
        Mark::Problem => StatusKind::NoSound,
        _ => StatusKind::Unknown,
    }
}

struct View<'a> {
    m: &'a Matrix,
    devices: &'a [Device],
    from: &'a TraceFrom,
    rows: Vec<super::trace::RowAt>,
}

impl View<'_> {
    /// The row a send step is of.
    fn row_of(&self, send: &Step) -> Option<Row> {
        if let Some(r) = self.rows.iter().find(|r| r.key == send.row) {
            return Some(Row {
                key: r.key.clone(),
                name: r.name.clone(),
                destination: r.destination.clone(),
                channel: r.channel,
            });
        }
        match self.from {
            TraceFrom::Send {
                name,
                destination,
                channel,
            } => Some(Row {
                key: row_key(name, destination, *channel),
                name: name.clone(),
                destination: destination.clone(),
                channel: *channel,
            }),
            _ => None,
        }
    }

    fn is_from(&self, row: &Row) -> bool {
        matches!(self.from, TraceFrom::Send { name, destination, channel }
            if *name == row.name && *destination == row.destination && *channel == row.channel)
    }

    fn input(&self, s: &Step) -> StepView {
        let line = if s.mark == Mark::NotMeasured {
            level(input_key(&s.device, s.index))
        } else {
            self::line(vec![plain(s.words.clone())], None, s.mark == Mark::Problem)
        };
        StepView {
            kind: kind_word(s.channel_kind).into(),
            what: vec![
                device_link(&s.device, &s.device_name),
                plain(format!(" {}", channel_of(s, "in"))),
            ],
            lines: vec![line],
            dest: false,
            #[cfg(feature = "phone")]
            ear: None,
        }
    }

    fn send(&self, s: &Step) -> StepView {
        let row = self.row_of(s);
        let name = row
            .as_ref()
            .map(|r| display_name(&r.name))
            .unwrap_or_else(|| s.label.clone());
        let channel = row.as_ref().map_or(0, |r| r.channel);
        let opens = row.as_ref().map(|r| value(r.send()));
        let name_said = match &opens {
            Some(o) if !row.as_ref().is_some_and(|r| self.is_from(r)) => link(name, o.clone()),
            _ => plain(name),
        };
        let problem = s.mark == Mark::Problem;
        let mut parts = vec![Said {
            words: s.words.to_lowercase(),
            opens,
            at_ms: None,
            level_of: None,
        }];
        let mut clock = Vec::new();
        if !s.clock.is_empty() {
            // A problem's clock is a line of its own, as a receive's is.
            clock.push(plain(if problem { "clock " } else { " · clock " }));
            clock.push(link(
                s.clock.clone(),
                value(ValueOf::Clock {
                    device: s.device.clone(),
                }),
            ));
        }
        let mut lines = vec![];
        if problem && !clock.is_empty() {
            lines.push(line(clock, None, false));
        } else {
            parts.append(&mut clock);
        }
        lines.insert(0, line(parts, Some(send_kind(s.mark)), problem));
        // Only an engine measures what it sends.
        if let (Some(r), Some(_)) = (&row, find(self.devices, &s.device)) {
            lines.push(level(r.key.clone()));
        }
        StepView {
            kind: "Send".into(),
            what: vec![name_said, plain(format!(" · channel {channel}"))],
            lines,
            dest: false,
            #[cfg(feature = "phone")]
            ear: None,
        }
    }

    fn receive(&self, s: &Step, row: Option<&Row>) -> StepView {
        let d = find(self.devices, &s.device);
        let kind = row
            .and_then(|r| self.m.route(&r.key, &col_key(&s.device, s.index)))
            .map_or(StatusKind::Silent, |st| st.kind);
        let words = row
            .and_then(|r| self.m.route(&r.key, &col_key(&s.device, s.index)))
            .map_or_else(|| s.words.clone(), |st| st.words.clone());
        let sub = d.zip(row).and_then(|(d, r)| sub_of(d, r, s.index));
        let stream = row.map(|r| display_name(&r.name)).unwrap_or_default();
        let channels: Vec<u16> = sub
            .iter()
            .flat_map(|x| &x.map)
            .filter(|(_, p)| p.direction == OcaIODirection::Output)
            .map(|(ch, _)| *ch)
            .collect();
        let what = vec![
            device_link(&s.device, &s.device_name),
            plain(format!(" · {stream} {}", channel_ranges(&channels))),
        ];
        let this = value(ValueOf::Receive {
            device: s.device.clone(),
            output: s.index,
        });
        let clock = (!s.clock.is_empty()).then(|| {
            line(
                vec![
                    plain("clock "),
                    link(
                        s.clock.clone(),
                        value(ValueOf::Clock {
                            device: s.device.clone(),
                        }),
                    ),
                ],
                None,
                false,
            )
        });
        let mut lines = Vec::new();
        // The engine is not sure of its device: said first, playing or not.
        if let Some((d, x)) = d.zip(sub.as_ref()) {
            let text = super::replaced::asked_text(d, x.id);
            if let (false, Some((opens, _))) = (text.is_empty(), alert_about(d, x.id)) {
                lines.push(line(vec![link(text, opens)], None, true));
            }
        }
        if kind == StatusKind::Playing {
            lines.push(line(
                vec![plain(format!(
                    "playing · {} lost · {} late",
                    count(s.lost),
                    count(s.late)
                ))],
                Some(kind),
                false,
            ));
            lines.extend(clock);
        } else {
            lines.push(line(
                vec![link(words, this)],
                Some(kind),
                s.mark == Mark::Problem,
            ));
            if kind == StatusKind::NoSound {
                let alert = d.zip(sub.as_ref()).and_then(|(d, x)| alert_about(d, x.id));
                let mut parts = vec![plain("0 received in 2 s · since ")];
                parts.push(match (alert, s.heard_ms) {
                    (Some((opens, ms)), heard) => Said {
                        words: "—".into(),
                        opens: Some(opens),
                        at_ms: ms.or(heard),
                        level_of: None,
                    },
                    (None, Some(ms)) => Said {
                        words: "—".into(),
                        opens: None,
                        at_ms: Some(ms),
                        level_of: None,
                    },
                    (None, None) => plain("—"),
                });
                lines.push(line(parts, None, false));
            }
            lines.extend(clock);
            if let Some(d) = d {
                let others: Vec<Sub> = subscriptions_of(d)
                    .into_iter()
                    .filter(|x| Some(x.id) != sub.as_ref().map(|s| s.id))
                    .collect();
                if !others.is_empty() {
                    let mut parts = vec![plain(if others.len() == 1 {
                        "its other receive, "
                    } else {
                        "its other receives, "
                    })];
                    for (i, x) in others.iter().enumerate() {
                        parts.push(plain(format!(
                            "{}{}: ",
                            if i > 0 { ", " } else { "" },
                            display_name(&x.name)
                        )));
                        let words = sub_status(d, x).words.to_lowercase();
                        parts.push(match first_output(x) {
                            Some(output) => link(
                                words,
                                value(ValueOf::Receive {
                                    device: d.id.clone(),
                                    output,
                                }),
                            ),
                            None => plain(words),
                        });
                    }
                    lines.push(line(parts, None, false));
                }
            }
        }
        lines.push(level(col_key(&s.device, s.index)));
        StepView {
            kind: "Receive".into(),
            what,
            lines,
            dest: false,
            #[cfg(feature = "phone")]
            ear: None,
        }
    }

    fn output(&self, s: &Step) -> StepView {
        let line = match s.mark {
            Mark::AfterProblem => say("after a problem"),
            Mark::NotMeasured => level(output_key(&s.device, s.index)),
            m => line(vec![plain(s.words.clone())], None, m == Mark::Problem),
        };
        let (kind, name) = output_words(s);
        StepView {
            kind: kind.into(),
            what: vec![plain(match super::lines::is_line(s.index) {
                true => name,
                false => format!("{} {}", s.device_name, channel_of(s, "out")),
            })],
            lines: vec![line],
            dest: true,
            #[cfg(feature = "phone")]
            ear: None,
        }
    }

    /// Another receive of the same send channel: its device and its state.
    fn also(&self, s: &Step, row: Option<&Row>) -> StepView {
        let st = row.and_then(|r| self.m.route(&r.key, &col_key(&s.device, s.index)));
        let (kind, words) = st.map_or((StatusKind::Silent, s.words.clone()), |x| {
            (x.kind, x.words.clone())
        });
        StepView {
            kind: "Receive".into(),
            what: vec![device_link(&s.device, &s.device_name)],
            lines: vec![line(vec![plain(words)], Some(kind), false)],
            dest: false,
            #[cfg(feature = "phone")]
            ear: None,
        }
    }

    #[cfg(feature = "phone")]
    fn listen(&self, s: &Step, row: Option<&Row>) -> StepView {
        let status = row
            .and_then(|r| self.m.route(&r.key, &col_key(&s.device, s.index)))
            .cloned()
            .unwrap_or_else(|| Status {
                kind: StatusKind::Silent,
                words: s.words.clone(),
                reason: s.reason.clone(),
                heard_ms: None,
            });
        let mut view = listen_step(Ear::of_output(s.index), &status);
        for l in &mut view.lines {
            l.problem = s.mark == Mark::Problem;
        }
        view
    }

    fn step(&self, s: &Step, row: Option<&Row>) -> StepView {
        match s.kind {
            StepKind::Input => self.input(s),
            StepKind::Send => self.send(s),
            StepKind::Receive => self.receive(s, row),
            StepKind::Output => self.output(s),
            #[cfg(feature = "phone")]
            StepKind::Listen => self.listen(s, row),
        }
    }

    /// Where a device is: "{located} / {name}" from the matrix.
    fn placed(&self, device: &str, name: &str) -> String {
        if cfg!(feature = "phone") && device == LISTEN_DEVICE {
            return name.to_string();
        }
        let located = self
            .m
            .sends
            .iter()
            .flat_map(|l| &l.devices)
            .find(|d| d.key == device)
            .map(|d| d.located.clone())
            .or_else(|| {
                self.m
                    .receives
                    .iter()
                    .flat_map(|l| &l.devices)
                    .find(|d| d.key == device)
                    .map(|d| d.located.clone())
            });
        match located {
            Some(l) => format!("{l} / {name}"),
            None => name.to_string(),
        }
    }
}

fn of_kind(line: &[Step], k: StepKind) -> Option<&Step> {
    line.iter().find(|s| s.kind == k)
}

/// Whether a step of kind `k` is where a line is received: an engine's receive, or one of the
/// phone's ears (feature `phone`). A line has one at most.
fn is_receiver(k: StepKind) -> bool {
    #[cfg(feature = "phone")]
    if k == StepKind::Listen {
        return true;
    }
    k == StepKind::Receive
}

/// Whether a step of kind `k` is at the end of a line: a receive, an output, an ear.
fn at_end(k: StepKind) -> bool {
    is_receiver(k) || k == StepKind::Output
}

/// The step of a line where an engine receives it, or the phone's ear does.
fn receiver_of(line: &[Step]) -> Option<&Step> {
    line.iter().find(|s| is_receiver(s.kind))
}

/// The Listen step of one ear of this phone, with the state of what it plays.
#[cfg(feature = "phone")]
pub fn listen_step(ear: Ear, status: &Status) -> StepView {
    StepView {
        kind: "Listen".into(),
        what: vec![plain(format!("{} · this phone", ear.side()))],
        lines: vec![line(
            vec![plain(format!(
                "{} · packet-timed",
                status.words.to_lowercase()
            ))],
            Some(status.kind),
            false,
        )],
        dest: true,
        ear: Some(ear),
    }
}

/// The trace of one channel in the screens' words.
pub fn trace_view(
    m: &Matrix,
    devices: &[Device],
    from: &TraceFrom,
    o: &TraceViewOptions,
) -> TraceView {
    let t = trace(m, devices, from);
    let v = View {
        m,
        devices,
        from,
        rows: rows_of(m),
    };
    let plural = |k: usize| if k == 1 { "" } else { "s" };
    let mut out = TraceView {
        what: String::new(),
        sub: String::new(),
        sections: Vec::new(),
        tools: Vec::new(),
        note: t.note.clone(),
        rows: t.rows.clone(),
        cols: t.cols.clone(),
    };
    let rows_of_lines: Vec<Option<Row>> = t
        .lines
        .iter()
        .map(|l| of_kind(l, StepKind::Send).and_then(|s| v.row_of(s)))
        .collect();
    let receives = t.lines.iter().filter(|l| receiver_of(l).is_some()).count();
    let first = t.lines.first();

    // Up from an engine's output, or from one of the phone's ears (feature `phone`).
    let up_from = match from {
        TraceFrom::Receive { device, output } => Some((device.as_str(), *output)),
        #[cfg(feature = "phone")]
        TraceFrom::Listen { ear } => Some((LISTEN_DEVICE, ear.output())),
        TraceFrom::Send { .. } | TraceFrom::Input { .. } => None,
    };
    match up_from {
        Some((device, output)) => {
            let listening = cfg!(feature = "phone") && device == LISTEN_DEVICE;
            let line0 = first.map(Vec::as_slice).unwrap_or(&[]);
            let send = of_kind(line0, StepKind::Send);
            let end = of_kind(line0, StepKind::Output);
            #[cfg(feature = "phone")]
            let end = end.or_else(|| of_kind(line0, StepKind::Listen));
            let name = end.map_or(device.to_string(), |s| s.device_name.clone());
            let label = end.map(|s| s.label.clone()).unwrap_or_default();
            // An ear is said by its own name, "Listen Left", not as an output of the phone.
            let iso = super::drawn;
            let of = match listening {
                true => String::new(),
                false => [&*iso(&name), " "].concat(),
            };
            out.what = match send {
                Some(s) => [&*super::send_drawn(&s.label), " → ", &of, &*iso(&label)].concat(),
                None => [&of, &*iso(&label)].concat(),
            };
            out.sub = format!(
                "{}, upstream to where the sound starts",
                v.placed(device, &name)
            );
            let row = rows_of_lines.first().and_then(Option::as_ref);
            let starts: Vec<StepView> = line0
                .iter()
                .filter(|s| matches!(s.kind, StepKind::Input | StepKind::Send))
                .map(|s| v.step(s, row))
                .collect();
            let ends: Vec<StepView> = line0
                .iter()
                .filter(|s| at_end(s.kind))
                .map(|s| v.step(s, row))
                .collect();
            let alone = o.phone;
            if alone {
                let mut all = starts;
                all.extend(ends);
                out.sections.push(section("", all));
            } else {
                if !starts.is_empty() {
                    out.sections.push(section("Starts", starts));
                }
                out.sections.push(section("Ends", ends));
            }
            // The phone's sheet from an ear is its one path, then what it measures: no other
            // receives (the phone trace mockup).
            let alone_on_an_ear = listening && o.phone;
            if let (Some(row), Some(send), false) = (row, send, alone_on_an_ear) {
                let others = trace(
                    m,
                    devices,
                    &TraceFrom::Send {
                        name: row.name.clone(),
                        destination: row.destination.clone(),
                        channel: row.channel,
                    },
                );
                let also: Vec<StepView> = others
                    .lines
                    .iter()
                    .filter_map(|l| receiver_of(l))
                    .filter(|r| !(r.device == device && r.index == output))
                    .map(|r| {
                        #[cfg(feature = "phone")]
                        if r.kind == StepKind::Listen {
                            return v.listen(r, Some(row));
                        }
                        v.also(r, Some(row))
                    })
                    .collect();
                if !also.is_empty() {
                    out.sections
                        .push(section(&format!("Also from {}", send.label), also));
                }
            }
            // The phone is no device to open.
            if !listening {
                out.tools.push(link(
                    format!("Open {name}"),
                    Target::DeviceName {
                        device: device.to_string(),
                    },
                ));
            }
            let alert = find(devices, device)
                .zip(row)
                .and_then(|(d, r)| Some((d, sub_of(d, r, output)?)))
                .and_then(|(d, sub)| alert_about(d, sub.id));
            if let Some((opens, _)) = alert {
                out.tools.push(link("Alert", opens));
            }
        }
        None => {
            let line0 = first.map(Vec::as_slice).unwrap_or(&[]);
            if let TraceFrom::Input { device, .. } = from {
                let at = of_kind(line0, StepKind::Input);
                let name = at.map_or(device.clone(), |s| s.device_name.clone());
                out.what = match at {
                    Some(s) => format!("{name} {}", channel_of(s, "in")),
                    None => name.clone(),
                };
                out.sub = format!(
                    "{}, downstream: {receives} receive{}",
                    v.placed(device, &name),
                    plural(receives)
                );
                for (i, l) in t.lines.iter().enumerate() {
                    let row = rows_of_lines[i].as_ref();
                    let head =
                        of_kind(l, StepKind::Send).map_or(String::new(), |s| s.label.clone());
                    out.sections.push(section(
                        &format!("{} · {head}", i + 1),
                        l.iter().map(|s| v.step(s, row)).collect(),
                    ));
                }
            } else {
                let send = of_kind(line0, StepKind::Send);
                let row = rows_of_lines.first().and_then(Option::as_ref);
                if let Some(r) = row {
                    let port = of_kind(line0, StepKind::Input)
                        .map(|s| format!(" {}", s.label))
                        .unwrap_or_default();
                    out.what = format!("{} · {}{port}", display_name(&r.name), r.channel);
                    let dev = send.map(|s| (s.device.clone(), s.device_name.clone()));
                    let place = match dev {
                        Some((id, name)) if !id.is_empty() => v.placed(&id, &name),
                        _ => String::new(),
                    };
                    let down = format!("downstream: {receives} receive{}", plural(receives));
                    out.sub = if place.is_empty() {
                        down
                    } else {
                        format!("{place}, {down}")
                    };
                }
                let starts: Vec<StepView> = line0
                    .iter()
                    .filter(|s| matches!(s.kind, StepKind::Input | StepKind::Send))
                    .map(|s| v.step(s, row))
                    .collect();
                if o.phone && t.lines.len() == 1 {
                    out.sections
                        .push(section("", line0.iter().map(|s| v.step(s, row)).collect()));
                } else {
                    out.sections.push(section("Starts", starts));
                    let mut i = 0;
                    for l in &t.lines {
                        let Some(rx) = receiver_of(l) else {
                            continue;
                        };
                        i += 1;
                        out.sections.push(section(
                            &format!("{i} · {}", v.placed(&rx.device, &rx.device_name)),
                            l.iter()
                                .filter(|s| at_end(s.kind))
                                .map(|s| v.step(s, row))
                                .collect(),
                        ));
                    }
                }
            }
        }
    }

    if o.phone {
        out.what.clear();
        out.sub.clear();
        let level = first
            .and_then(|l| l.first())
            .and_then(|s| find(devices, &s.device))
            .map(|d| Location::of(d).first())
            .filter(|l| !l.is_none());
        if let (Some(level), Some(line)) = (
            level,
            out.sections
                .first_mut()
                .and_then(|s| s.steps.first_mut())
                .and_then(|s| s.lines.first_mut()),
        ) {
            line.parts.insert(0, plain(format!("{} · ", level.text())));
        }
    }
    out
}

fn section(heading: &str, steps: Vec<StepView>) -> TraceSection {
    TraceSection {
        heading: heading.to_string(),
        steps,
    }
}

#[cfg(test)]
mod tests;
