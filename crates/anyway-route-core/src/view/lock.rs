// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The lock: what a tap means. Unlocked, a crossing patches (a [`Plan`] for its engine) and a
//! device's fields can be changed; locked, a crossing opens its trace and nothing changes. A
//! value (a route's state, a send, a receive, a clock, an alert) opens what it comes from in
//! either mode. The phone opens locked, the desktop unlocked.

use serde::{Deserialize, Serialize};

use super::listen::{Ear, ListenSource};
use super::matrix::{Matrix, RowKind};
use super::sorted::SortedMap;
use super::status::{Status, StatusKind};
use super::trace::{cols_of, input_step, rows_of, TraceFrom};
use super::{
    display_name, isolated, ports_of, route_plan, sends_of, subscriptions_of, Device,
    OcaIODirection, Plan,
};
#[cfg(feature = "phone")]
use super::{matrix::LISTEN_DEVICE, stream_key};
#[cfg(feature = "phone")]
use std::collections::BTreeMap;

/// Locked (a tap only looks) or Unlocked (a tap may change).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Locked,
    Unlocked,
}

/// The screen a controller draws on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Screen {
    Phone,
    Desktop,
}

impl Mode {
    /// How a screen opens: the phone locked, the desktop unlocked.
    pub fn default_for(s: Screen) -> Mode {
        match s {
            Screen::Phone => Mode::Locked,
            Screen::Desktop => Mode::Unlocked,
        }
    }

    /// Whether fields can be changed.
    pub fn editable(self) -> bool {
        self == Mode::Unlocked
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
    },
    Open {
        open: Open,
    },
    /// Toggle `source` on the phone's `ear` (`ListenPatch::toggle`): no engine is called.
    Listen {
        ear: Ear,
        source: ListenSource,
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

/// A crossing: the row's stream channel and the column's engine output (or, on
/// [`LISTEN_DEVICE`], ear), and whether the route is on.
struct Cross {
    name: String,
    destination: String,
    channel: u16,
    device: String,
    output: u16,
    on: bool,
}

fn cross(m: &Matrix, devices: &[Device], row: &str, col: &str) -> Option<Cross> {
    let r = rows_of(m).into_iter().find(|r| r.key == row)?;
    let (_, device, output) = cols_of(m, devices).into_iter().find(|(k, _, _)| k == col)?;
    Some(Cross {
        on: m.route(row, col).is_some(),
        name: r.name,
        destination: r.destination,
        channel: r.channel,
        device,
        output,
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
    /// "{send} {n} → {receiver} {output}".
    pub short: String,
    /// The row's engine is the column's: a device's own send on its own receive (drawn dimmed,
    /// still routable: a loopback).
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
    let (receiver_name, out_name) = receive_names(devices, &device, output);
    let route = m.route(row, col);
    let send = display_name(&r.name);
    let n = r.channel;
    let channel = match input_step(devices, &r) {
        Some(s) => format!("{n} {}", isolated(&s.label)),
        None => n.to_string(),
    };
    let target = Target::Cell {
        row: row.to_string(),
        col: col.to_string(),
    };
    let then = match tap(m, devices, mode, &target) {
        // The route's state first, when there is one: "playing · let go to trace".
        Tap::Open { .. } => match route {
            Some(s) => format!("{} · let go to trace", s.words.to_lowercase()),
            None => "let go to trace".to_string(),
        },
        Tap::Plan { plan: Ok(_), .. } | Tap::Listen { .. } if route.is_some() => {
            "let go to disconnect".to_string()
        }
        Tap::Plan { plan: Ok(_), .. } | Tap::Listen { .. } => "let go to connect".to_string(),
        Tap::Plan { plan: Err(why), .. } | Tap::Nothing { why } => format!("cannot route: {why}"),
    };
    // What VoiceOver says, in order: as it is.
    let said = format!("{send} {n} → {receiver_name} {out_name}");
    // What is drawn: each name isolated, so that two right-to-left names cannot read as the
    // sender and the receiver swapped.
    let to = format!("{} {}", isolated(&receiver_name), isolated(&out_name));
    let short = format!("{} {n} → {to}", isolated(&send));
    let label = label_words(&said, route);
    Some(Crossing {
        from: format!(
            "{} · {} · {channel}",
            isolated(&r.device_name),
            isolated(&send)
        ),
        to: format!("→ {to}"),
        state: route.map_or_else(|| "Off".to_string(), |s| s.words.clone()),
        then,
        label,
        short,
        own: owner_of(&r) == Some(device.as_str()),
    })
}

/// A receive's two names, as they are (not isolated): the receiver's and its output's. One of
/// the phone's ears is said by its side (feature `phone`): "Listen", "Left".
fn receive_names(devices: &[Device], device: &str, output: u16) -> (String, String) {
    #[cfg(feature = "phone")]
    if device == LISTEN_DEVICE {
        return (
            "Listen".to_string(),
            Ear::of_output(output).side().to_string(),
        );
    }
    let receiver = devices.iter().find(|d| d.id == device);
    let name = receiver.map(|d| d.name.clone()).unwrap_or_default();
    let out_name = receiver
        .and_then(|d| {
            ports_of(d)
                .0
                .into_iter()
                .find(|p| p.index == output)
                .map(|p| p.name)
        })
        .unwrap_or_else(|| format!("Out {output}"));
    (name, out_name)
}

/// v2's cell aria-label: what VoiceOver says (the names as they are), then on with the route's
/// words (and its reason when it is not playing), or off.
fn label_words(said: &str, route: Option<&Status>) -> String {
    match route {
        Some(s) => format!(
            "{said}: on, {}{}",
            s.words.to_lowercase(),
            if s.reason.is_empty() || s.kind == StatusKind::Playing {
                String::new()
            } else {
                format!(" ({})", s.reason)
            }
        ),
        None => format!("{said}: off"),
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
    let to: Vec<Option<(&str, String)>> = cols
        .iter()
        .map(|c| {
            let (_, device, output) = &all_cols[*col_at.get(c.as_str())?];
            let (name, out_name) = receive_names(devices, device, *output);
            Some((device.as_str(), format!("{name} {out_name}")))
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
                    let (r, from, (device, to)) = (r?, from.as_ref()?, to.as_ref()?);
                    let route = routes.and_then(|cs| cs.get(col));
                    let own = owner_of(r) == Some(*device);
                    Some((label_words(&format!("{from} → {to}"), route), own))
                })
                .collect()
        })
        .collect()
}

/// The engine a row is the own send of: the row's device when it is an engine, else none. A
/// crossing is a device's own send on its own receive ([`Crossing::own`]) when this is its
/// column's engine.
fn owner_of(r: &super::trace::RowAt) -> Option<&str> {
    (r.kind == RowKind::Engine).then_some(r.device.as_str())
}

/// Whose each row and each column is (feature `phone`): an engine's own send rows name it, and
/// every column names its engine (or the phone's ears). A crossing is [`Crossing::own`] when
/// its row's and its column's are the same: a screen compares two values a cell, with no call.
#[cfg(feature = "phone")]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Owners {
    /// Row key → engine: only the rows of an engine's own sends.
    pub rows: BTreeMap<String, String>,
    /// Column key → its engine.
    pub cols: BTreeMap<String, String>,
}

/// The owners of the matrix's rows and columns (feature `phone`).
#[cfg(feature = "phone")]
pub fn owners(m: &Matrix, devices: &[Device]) -> Owners {
    Owners {
        rows: rows_of(m)
            .iter()
            .filter_map(|r| Some((r.key.clone(), owner_of(r)?.to_string())))
            .collect(),
        cols: cols_of(m, devices)
            .into_iter()
            .map(|(key, device, _)| (key, device))
            .collect(),
    }
}

/// A crossing's locked tap: its receive's trace when on, else its send channel's.
fn crossing_trace(c: Cross) -> Tap {
    #[cfg(feature = "phone")]
    if c.on && c.device == LISTEN_DEVICE {
        return open(Open::Trace {
            from: TraceFrom::Listen {
                ear: Ear::of_output(c.output),
            },
        });
    }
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

/// What a tap on `t` does when the person wants its crossing `on` (feature `phone`): as
/// [`tap`], but an engine's crossing is planned to stand `on`, not toggled, and nothing is
/// planned when it already does. What the person saw decides: a second tap made before the
/// first is done, or a change from another controller, never turns it the other way.
#[cfg(feature = "phone")]
pub fn tap_to(m: &Matrix, devices: &[Device], mode: Mode, t: &Target, on: bool) -> Tap {
    let (Target::Cell { row, col }, Tap::Plan { device, .. }) = (t, tap(m, devices, mode, t))
    else {
        return tap(m, devices, mode, t);
    };
    let (Some(c), Some(d)) = (
        cross(m, devices, row, col),
        devices.iter().find(|d| d.id == device),
    ) else {
        return nothing();
    };
    Tap::Plan {
        plan: if c.on == on {
            Ok(Vec::new())
        } else {
            route_plan(d, &c.name, c.channel, c.output, on)
        },
        device,
    }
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
            // The phone's own ears (feature `phone`): no engine is called. `Tap::Listen` stays
            // in the page's build for its exhaustive match (tools/anyway-route-page), but
            // nothing there makes one.
            #[cfg(feature = "phone")]
            if c.device == LISTEN_DEVICE {
                return Tap::Listen {
                    ear: Ear::of_output(c.output),
                    source: ListenSource {
                        stream: stream_key(&c.name, &c.destination),
                        channel: c.channel,
                    },
                };
            }
            let Some(d) = devices.iter().find(|d| d.id == c.device) else {
                return nothing();
            };
            Tap::Plan {
                plan: route_plan(d, &c.name, c.channel, c.output, !c.on),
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
