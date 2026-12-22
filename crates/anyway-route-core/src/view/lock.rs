// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The lock: what a tap means. Unlocked, a crossing patches (a [`Plan`] for its engine) and a
//! device's fields can be changed; locked, a crossing opens its trace and nothing changes. A
//! value (a route's state, a send, a receive, a clock, an alert) opens what it comes from in
//! either mode. The phone opens locked, the desktop unlocked.

use serde::{Deserialize, Serialize};

use super::matrix::Matrix;
use super::trace::{cols_of, rows_of, TraceFrom};
use super::{route_plan, sends_of, subscriptions_of, Device, OcaIODirection, Plan};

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
struct Crossing {
    name: String,
    destination: String,
    channel: u16,
    device: String,
    output: u16,
    on: bool,
}

fn crossing(m: &Matrix, devices: &[Device], row: &str, col: &str) -> Option<Crossing> {
    let r = rows_of(m).into_iter().find(|r| r.key == row)?;
    let (_, device, output) = cols_of(m, devices).into_iter().find(|(k, _, _)| k == col)?;
    Some(Crossing {
        on: m.route(row, col).is_some(),
        name: r.name,
        destination: r.destination,
        channel: r.channel,
        device,
        output,
    })
}

/// A crossing's locked tap: its receive's trace when on, else its send channel's.
fn crossing_trace(c: Crossing) -> Tap {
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
            let Some(c) = crossing(m, devices, row, col) else {
                return nothing();
            };
            if mode == Mode::Locked {
                return crossing_trace(c);
            }
            let Some(d) = devices.iter().find(|d| d.id == c.device) else {
                return nothing();
            };
            // The phone's Listen L/R columns, when they join the matrix, answer here with the
            // phone's own listen in place of an engine's plan.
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
        ValueOf::Route { row, col } => match crossing(m, devices, row, col) {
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
