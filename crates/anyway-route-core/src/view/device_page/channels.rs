// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The device page's sound, channel by channel (feature `phone`): each channel the device sends
//! and where it is played, each of its outputs and what it plays, each with its key in the
//! matrix for its level; and its clock in a few words.

use anyway_control_face::numbers::clock_role;
use serde::Serialize;

use super::super::clocks::{ClockRanking, Leader};
use super::super::listen_page::channel_name;
use super::super::lock::{receive_words, Target, ValueOf};
use super::super::matrix::{BlockKind, ColTarget, Matrix, RowKind};
use super::super::status::{Status, StatusKind};
use super::super::trace::{cols_of, rows_of};
use super::super::{clock_state_word, Device};

/// So many of a channel's receivers are named; the others are counted.
const NAMED: usize = 2;

/// One channel sent, or one output.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageChannel {
    /// Its key in the matrix: of its level, too.
    pub key: String,
    pub n: u16,
    pub name: String,
    /// What stands over it, where the list has parts: the stream's name when the device sends
    /// several, an output's block when it has a name; else "".
    pub group: String,
    /// "→ Front of house 1", "→ A 1, B 2 and 3 more" or "Not routed"; "Stage box · Vocal" or
    /// "No source". A route that is not right has its state after it: "… · no sound".
    pub words: String,
    /// The worst state of its routes; None with no route.
    pub mark: Option<StatusKind>,
    pub problem: bool,
    pub opens: Option<Target>,
}

/// `names` with no more than [`NAMED`] of them said.
fn joined(names: &[String]) -> String {
    let mut out = names[..names.len().min(NAMED)].join(", ");
    if names.len() > NAMED {
        out.push_str(&format!(" and {} more", names.len() - NAMED));
    }
    out
}

/// The words of a channel's `routes`, and the worst of their states.
fn said(
    routes: &[(String, &Status)],
    arrow: &str,
    none: &str,
) -> (String, Option<StatusKind>, bool) {
    let names: Vec<String> = routes.iter().map(|(name, _)| name.clone()).collect();
    let Some((_, worst)) = routes.iter().max_by_key(|(_, s)| s.kind.severity()) else {
        return (none.to_string(), None, false);
    };
    let mut words = [arrow, &joined(&names)].concat();
    if worst.kind != StatusKind::Playing {
        words = [&words, " · ", &worst.words].concat();
    }
    (words, Some(worst.kind), worst.kind.is_problem())
}

/// The channels that device `d` sends, in the matrix's order.
pub(super) fn sent(m: &Matrix, devices: &[Device], d: &Device) -> Vec<PageChannel> {
    let cols = cols_of(m, devices);
    let its = m.sends.iter().flat_map(|l| &l.devices);
    let its = its.filter(|x| x.kind == RowKind::Engine && x.key == d.id);
    let groups: Vec<_> = its.flat_map(|x| &x.groups).filter(|g| !g.missing).collect();
    let several = groups.len() > 1;
    let mut out = Vec::new();
    for g in groups {
        for c in &g.channels {
            let routes: Vec<(String, &Status)> = cols
                .iter()
                .filter_map(|(col, device, output)| {
                    let to = receive_words(devices, device, *output);
                    Some((to, m.route(&c.key, col)?))
                })
                .collect();
            let (words, mark, problem) = said(&routes, "→ ", "Not routed");
            out.push(PageChannel {
                key: c.key.clone(),
                n: c.n,
                name: channel_name(g, c),
                group: if several {
                    g.name.clone()
                } else {
                    String::new()
                },
                words,
                mark,
                problem,
                opens: Some(Target::Value {
                    of: ValueOf::Send {
                        name: c.name.clone(),
                        destination: c.destination.clone(),
                        channel: c.n,
                    },
                }),
            });
        }
    }
    out
}

/// The outputs of device `d`, in the matrix's order.
pub(super) fn played(m: &Matrix, d: &Device) -> Vec<PageChannel> {
    let rows = rows_of(m);
    let groups: Vec<_> = m.sends.iter().flat_map(|l| &l.devices).collect();
    let from = |key: &str| {
        let of = |x: &&super::super::matrix::SendDevice| {
            let g = x.groups.iter();
            let mut c = g.flat_map(|g| g.channels.iter().map(move |c| (g, c)));
            let (g, c) = c.find(|(_, c)| c.key == key)?;
            Some([&x.name, " · ", &channel_name(g, c)].concat())
        };
        groups.iter().find_map(of)
    };
    let its = m.receives.iter().flat_map(|l| &l.devices);
    let blocks = its.filter(|x| x.key == d.id).flat_map(|x| &x.blocks);
    let mut out = Vec::new();
    // The phone's own ears are the Listen page's.
    for b in blocks.filter(|b| b.kind != BlockKind::Listen) {
        for c in &b.channels {
            let ColTarget::Output { device, index } = &c.target else {
                continue;
            };
            let routes: Vec<(String, &Status)> = rows
                .iter()
                .filter_map(|r| Some((from(&r.key)?, m.route(&r.key, &c.key)?)))
                .collect();
            let (words, mark, problem) = said(&routes, "", "No source");
            out.push(PageChannel {
                key: c.key.clone(),
                n: c.n,
                name: c.label.clone(),
                group: b.name.clone(),
                words,
                opens: mark.is_some().then(|| Target::Value {
                    of: ValueOf::Receive {
                        device: device.clone(),
                        output: *index,
                    },
                }),
                mark,
                problem,
            });
        }
    }
    out
}

/// Its clock's state in a few words ("PTP locked"), "" while it is not read, and the same with
/// the clock it follows, if that has a name ("PTP locked · Satellite clock").
pub(super) fn clock(d: &Device, r: &ClockRanking) -> (String, String) {
    let Some(c) = d.clock.as_ref().filter(|_| d.reachable) else {
        return Default::default();
    };
    let short = match clock_state_word(c) {
        "Leader" => "PTP leader",
        "Follower" => "PTP locked",
        "Locking" => "PTP not locked",
        "Free-run" => "PTP free-running",
        "Idle" => "No PTP",
        _ => "",
    };
    let leader = r.leader(c.clock.domain);
    // A clock of no name is said by its number elsewhere.
    let named = |l: &&Leader| !l.name.is_empty() && l.name != l.identity;
    let leader = leader.filter(|l| c.clock.role == clock_role::FOLLOWING && named(l));
    let line = match leader {
        Some(l) => format!("{short} · {}", l.name),
        None => short.to_string(),
    };
    (short.to_string(), line)
}
