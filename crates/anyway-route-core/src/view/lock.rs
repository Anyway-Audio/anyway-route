// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The lock: what a tap means. Locked, a crossing opens its trace and nothing changes; in Edit it
//! is planned, for TAKE to carry out ([`super::take`]); in Direct it patches at once (a [`Plan`]
//! for its engine). A device's fields can be changed in Edit and in Direct, at once. A value (a
//! route's state, a send, a receive, a clock, an alert) opens what it comes from in every mode.
//! Every screen opens locked.

use serde::{Deserialize, Serialize};

use super::matrix::{Matrix, RowKind};
use super::sorted::SortedMap;
use super::status::{Status, StatusKind};
use super::trace::{cols_of, input_step, rows_of, RowAt, TraceFrom};
use super::{
    display_name, route_planned, sends_of, subscriptions_of, Device, OcaIODirection, Plan,
};

/// Locked (a tap only looks), Edit (a tap plans) or Direct (a tap changes at once).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Locked,
    Edit,
    Direct,
}

impl Mode {
    /// Whether fields can be changed.
    pub fn editable(self) -> bool {
        self != Mode::Locked
    }
}

/// A value shown somewhere, by what it is of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ValueOf {
    Route {
        row: String,
        col: String,
    },
    Send {
        name: String,
        destination: String,
        channel: u16,
    },
    Receive {
        device: String,
        output: u16,
    },
    Clock {
        device: String,
    },
    Alert {
        device: String,
        id: String,
        subscription: Option<u32>,
        send: Option<u32>,
    },
}

/// What was tapped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Target {
    /// A crossing of the matrix, by its row and column keys.
    Cell {
        row: String,
        col: String,
    },
    DeviceName {
        device: String,
    },
    Value {
        of: ValueOf,
    },
}

/// A view to open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Open {
    Trace { from: TraceFrom },
    Device { device: String, editable: bool },
    Clock { device: String },
    Alert { device: String, id: String },
}

/// What a tap does. (The bridge to a screen serializes it: a [`Plan`]'s calls are the
/// engine's own values.)
#[derive(Clone, Debug, PartialEq)]
pub enum Tap {
    /// Make these calls on engine `device`.
    Plan {
        device: String,
        plan: Plan,
        /// The other outputs it starts, with a stopped subscription, by their names.
        also: String,
    },
    /// Plan it: [`super::take::Take::edit`].
    Edit,
    Open {
        open: Open,
    },
    Nothing {
        why: String,
    },
}

fn open(o: Open) -> Tap {
    Tap::Open { open: o }
}

fn nothing() -> Tap {
    Tap::Nothing {
        why: "no such crossing".to_string(),
    }
}

/// A crossing: the row's stream channel and the column's engine output, and whether the route
/// is on.
pub(super) struct Cross {
    pub name: String,
    pub destination: String,
    pub channel: u16,
    pub device: String,
    pub output: u16,
    pub on: bool,
    /// Another stream has its name.
    pub shared: bool,
    /// The engine that sends it ("" when none does).
    pub from: String,
}

pub(super) fn cross(m: &Matrix, devices: &[Device], row: &str, col: &str) -> Option<Cross> {
    let r = rows_of(m).into_iter().find(|r| r.key == row)?;
    let (_, device, output) = cols_of(m, devices).into_iter().find(|(k, _, _)| k == col)?;
    Some(Cross {
        on: m.route(row, col).is_some(),
        name: r.name,
        destination: r.destination,
        channel: r.channel,
        device,
        output,
        shared: r.shared,
        from: match r.kind {
            RowKind::Engine => r.device,
            _ => String::new(),
        },
    })
}

/// A crossing in words: the callout's three lines, the `aria-label` and title, and the status
/// line's words. `then` is read from [`tap`], so the words cannot disagree with what a tap does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Crossing {
    /// "{device} · {send} · {n} {channel}".
    pub from: String,
    /// "→ {receiver} {output}".
    pub to: String,
    /// The route's words, or "Off" when there is no route.
    pub state: String,
    pub then: String,
    pub label: String,
    /// "{channel} → {receiver} {output}": the channel's input by its name, "{send} {n}" when it has
    /// none.
    pub short: String,
    /// The row's engine is the column's: a device's own send on its own receive (drawn shaded,
    /// still routable: a loopback). Not on a Dante output block it carries: that is another device.
    pub own: bool,
}

/// The words of the crossing of `row` and `col` in `mode`; none when either is no longer there.
pub fn crossing(
    m: &Matrix,
    devices: &[Device],
    mode: Mode,
    row: &str,
    col: &str,
) -> Option<Crossing> {
    let r = rows_of(m).into_iter().find(|r| r.key == row)?;
    let (_, device, output) = cols_of(m, devices).into_iter().find(|(k, _, _)| k == col)?;
    let to = receive_words(devices, &device, output);
    let route = m.route(row, col);
    let send = display_name(&r.name);
    let n = r.channel;
    let channel = match input_step(devices, &r) {
        Some(s) => format!("{n} {}", s.label),
        None => n.to_string(),
    };
    let target = Target::Cell {
        row: row.to_string(),
        col: col.to_string(),
    };
    let then = match tap(m, devices, mode, &target) {
        // The route's state first, when there is one: "playing · let go to trace".
        Tap::Open { .. } => match route {
            Some(s) => [&s.words.to_lowercase(), " · let go to trace"].concat(),
            None => "let go to trace".to_string(),
        },
        Tap::Edit => "Edits wait for TAKE".to_string(),
        Tap::Plan { plan: Ok(_), .. } if route.is_some() => "let go to disconnect".to_string(),
        Tap::Plan { plan: Ok(_), .. } => "let go to connect".to_string(),
        Tap::Plan { plan: Err(why), .. } | Tap::Nothing { why } => {
            ["cannot route: ", &why].concat()
        }
    };
    let label = label_words(&format!("{send} {n} → {to}"), route);
    let short = [&super::take::row_words(devices, &r).1, " → ", &to].concat();
    Some(Crossing {
        from: [&r.device_name, " · ", &send, " · ", &channel].concat(),
        to: ["→ ", &to].concat(),
        state: route.map_or_else(|| "Off".to_string(), |s| s.words.clone()),
        then,
        label,
        short,
        own: is_own(&r, &device, output),
    })
}

/// [`Crossing::own`] of a row on `output` of `device`.
fn is_own(r: &RowAt, device: &str, output: u16) -> bool {
    r.kind == RowKind::Engine && r.device == device && !super::blocks::is_block(output)
}

/// A receive in words: "{receiver} {output}".
pub(super) fn receive_words(devices: &[Device], device: &str, output: u16) -> String {
    let receiver = devices.iter().find(|d| d.id == device);
    let name = receiver.map(|d| d.name.clone()).unwrap_or_default();
    if let Some((line, channel)) = receiver.and_then(|d| super::blocks::block_at(d, output)) {
        // The Dante device's own name: the computer that sends to it is not where it is heard.
        return super::blocks::output_name(line, channel);
    }
    let out_name = receiver
        .and_then(|d| super::blocks::port(d, output).map(|p| p.name))
        .unwrap_or_else(|| format!("Out {output}"));
    [&name, " ", &out_name].concat()
}

/// v2's cell aria-label: the short words, then on with the route's words (and its reason when
/// it is not playing), or off.
fn label_words(short: &str, route: Option<&Status>) -> String {
    match route {
        Some(s) => {
            let quiet = s.reason.is_empty() || s.kind == StatusKind::Playing;
            let why = match quiet {
                true => [""; 3],
                false => [" (", &s.reason, ")"],
            };
            [short, ": on, ", &s.words.to_lowercase(), &why.concat()].concat()
        }
        None => [short, ": off"].concat(),
    }
}

/// What a draw shows of each crossing of `rows` by `cols` (row and column keys): [`Crossing`]'s
/// `label` and `own`, row by row; none where either key is no longer there. Each row and column
/// is looked up once, not once a crossing, and nothing is planned: a matrix of thousands of
/// crossings is drawn from this, and [`crossing`] is asked for the one pressed.
pub fn labels(
    m: &Matrix,
    devices: &[Device],
    rows: &[String],
    cols: &[String],
) -> Vec<Vec<Option<(String, bool)>>> {
    let all_rows = rows_of(m);
    let mut row_at = SortedMap::new();
    for (i, r) in all_rows.iter().enumerate() {
        row_at.or_insert(r.key.as_str(), i);
    }
    let all_cols = cols_of(m, devices);
    let mut col_at = SortedMap::new();
    for (i, (key, _, _)) in all_cols.iter().enumerate() {
        col_at.or_insert(key.as_str(), i);
    }
    let to: Vec<Option<(&str, u16, String)>> = cols
        .iter()
        .map(|c| {
            let (_, device, output) = &all_cols[*col_at.get(c.as_str())?];
            let to = receive_words(devices, device, *output);
            Some((device.as_str(), *output, to))
        })
        .collect();
    rows.iter()
        .map(|row| {
            let r = row_at.get(row.as_str()).map(|i| &all_rows[*i]);
            let from = r.map(|r| format!("{} {}", display_name(&r.name), r.channel));
            let routes = m.routes.get(row);
            cols.iter()
                .zip(&to)
                .map(|(col, to)| {
                    let (r, from, (device, output, to)) = (r?, from.as_ref()?, to.as_ref()?);
                    let route = routes.and_then(|cs| cs.get(col));
                    let label = label_words(&[from, " → ", to].concat(), route);
                    Some((label, is_own(r, device, *output)))
                })
                .collect()
        })
        .collect()
}

/// A crossing's locked tap: its receive's trace when on, else its send channel's.
fn crossing_trace(c: Cross) -> Tap {
    open(Open::Trace {
        from: if c.on {
            TraceFrom::Receive {
                device: c.device,
                output: c.output,
            }
        } else {
            TraceFrom::Send {
                name: c.name,
                destination: c.destination,
                channel: c.channel,
            }
        },
    })
}

/// What a tap on `t` means in `mode`.
pub fn tap(m: &Matrix, devices: &[Device], mode: Mode, t: &Target) -> Tap {
    match t {
        Target::Cell { row, col } => {
            let Some(c) = cross(m, devices, row, col) else {
                return nothing();
            };
            if mode == Mode::Locked {
                return crossing_trace(c);
            }
            let Some(d) = devices.iter().find(|d| d.id == c.device) else {
                return nothing();
            };
            if mode == Mode::Edit {
                return Tap::Edit;
            }
            // Picked and gone: another of its name would play in its place.
            let gone = |x: &&Device| x.id == c.from && !x.reachable;
            if let Some(x) = devices.iter().find(gone).filter(|_| c.shared && !c.on) {
                return Tap::Plan {
                    plan: Err([&x.name, " is not reachable"].concat()),
                    also: String::new(),
                    device: c.device,
                };
            }
            // The phone's Listen L/R columns, when they join the matrix, answer here with the
            // phone's own listen in place of an engine's plan.
            let (plan, also) = match route_planned(
                d,
                (&c.name, &c.destination, c.shared),
                c.channel,
                c.output,
                !c.on,
            ) {
                Ok((calls, also)) => (Ok(calls), also),
                Err(why) => (Err(why), String::new()),
            };
            Tap::Plan {
                plan,
                also,
                device: c.device,
            }
        }
        Target::DeviceName { device } => open(Open::Device {
            editable: mode.editable()
                && devices
                    .iter()
                    .any(|d| d.id == *device && d.engine == Some(true)),
            device: device.clone(),
        }),
        Target::Value { of } => value(m, devices, of),
    }
}

fn value(m: &Matrix, devices: &[Device], of: &ValueOf) -> Tap {
    match of {
        ValueOf::Route { row, col } => match cross(m, devices, row, col) {
            Some(c) => crossing_trace(c),
            None => nothing(),
        },
        ValueOf::Send {
            name,
            destination,
            channel,
        } => open(Open::Trace {
            from: TraceFrom::Send {
                name: name.clone(),
                destination: destination.clone(),
                channel: *channel,
            },
        }),
        ValueOf::Receive { device, output } => open(Open::Trace {
            from: TraceFrom::Receive {
                device: device.clone(),
                output: *output,
            },
        }),
        ValueOf::Clock { device } => open(Open::Clock {
            device: device.clone(),
        }),
        ValueOf::Alert {
            device,
            id,
            subscription,
            send,
        } => {
            let d = devices.iter().find(|d| d.id == *device);
            let from_sub = subscription.and_then(|sid| {
                let s = subscriptions_of(d?).into_iter().find(|s| s.id == sid)?;
                let output = s
                    .map
                    .iter()
                    .filter(|(_, p)| p.direction == OcaIODirection::Output)
                    .map(|(_, p)| p.index)
                    .min()?;
                Some(TraceFrom::Receive {
                    device: device.clone(),
                    output,
                })
            });
            let from_send = send.and_then(|id| {
                let s = sends_of(d?).into_iter().find(|s| s.id == id)?;
                Some(TraceFrom::Send {
                    name: s.name,
                    destination: s.destination,
                    channel: 1,
                })
            });
            match from_sub.or(from_send) {
                Some(from) => open(Open::Trace { from }),
                None => open(Open::Alert {
                    device: device.clone(),
                    id: id.clone(),
                }),
            }
        }
    }
}

#[cfg(test)]
mod tests;
