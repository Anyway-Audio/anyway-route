// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The signal tree: every send a root, under its location; each engine that receives it a
//! branch; the outputs it plays on the leaves, with live health. The first bad step is red and
//! every step after it "after a problem", as in a trace. "Problems only" keeps the bad paths;
//! "from here" keeps what feeds one device and what it feeds.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::matrix::{section_location, Matrix, LISTEN_DEVICE};
use super::status::StatusKind;
use super::trace::{
    cols_of, mark_line, output_step, receive_step, rows_of, send_step, Mark, RowAt, Step, TraceFrom,
};
use super::trace_view::{output_words, send_kind};
use super::Device;

/// What the tree keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TreeOptions {
    /// Only the paths with a problem.
    pub problems_only: bool,
    /// Only what feeds this device (by key) and what it feeds.
    pub from_here: Option<String>,
    /// Folded: `t:` and a location's key or a root's key. A folded location keeps its name and
    /// no roots; a folded root keeps its own step and no branches.
    pub folds: BTreeSet<String>,
}

/// Which side of the device "from here" a root is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RootSide {
    /// Not "from here".
    All,
    /// The device's own send: everything it feeds.
    Below,
    /// A send that feeds the device.
    Above,
}

/// An output a branch plays a stream channel on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Leaf {
    pub channel: u16,
    /// The Output step.
    pub step: Step,
}

/// The outputs of one kind (Jack or App) a branch plays on, in the core's order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeafRun {
    /// "Jack", "Apps" or "Dante".
    pub kind: String,
    pub labels: Vec<String>,
    /// The first bad output's words, else "after a problem", else "".
    pub words: String,
    /// `Problem` for a bad output, `AfterProblem`, else `Ok`.
    pub mark: Mark,
}

/// The square a step's mark is drawn with: none after a problem, and none where nothing is
/// measured.
pub fn square(m: Mark) -> Option<StatusKind> {
    match m {
        Mark::AfterProblem | Mark::NotMeasured => None,
        m => Some(send_kind(m)),
    }
}

fn runs_of(leaves: &[Leaf]) -> Vec<LeafRun> {
    let mut runs: Vec<LeafRun> = Vec::new();
    for l in leaves {
        let (kind, label) = output_words(&l.step);
        let at = match runs.iter().position(|r| r.kind == kind) {
            Some(i) => i,
            None => {
                runs.push(LeafRun {
                    kind: kind.to_string(),
                    labels: Vec::new(),
                    words: String::new(),
                    mark: Mark::Ok,
                });
                runs.len() - 1
            }
        };
        let r = &mut runs[at];
        r.labels.push(label);
        if l.step.mark == Mark::Problem && r.mark != Mark::Problem {
            r.mark = Mark::Problem;
            r.words = l.step.words.clone();
        } else if l.step.mark == Mark::AfterProblem && r.mark == Mark::Ok {
            r.mark = Mark::AfterProblem;
            r.words = "after a problem".into();
        }
    }
    runs
}

/// An engine that receives a root's send.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Branch {
    pub device: String,
    pub device_name: String,
    /// Its location as shown ("" when the matrix is not grouped by location).
    pub location: String,
    /// Its location as shown ("FOH Booth / Rack B"), for the muted prefix of its name.
    pub place: String,
    /// The stream channels it takes, as ranges.
    pub channels: String,
    /// The Receive step of its worst route.
    pub step: Step,
    /// The square of its state.
    pub square: Option<StatusKind>,
    pub problem: bool,
    pub leaves: Vec<Leaf>,
    /// The leaves by kind.
    pub runs: Vec<LeafRun>,
    /// What a tap on it traces: its first output, up to what feeds it.
    pub from: TraceFrom,
}

/// A send.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Root {
    /// Its stream's group key.
    pub key: String,
    pub device: String,
    pub device_name: String,
    pub channels: String,
    /// The send's name as shown.
    pub name: String,
    /// Its channel count.
    pub count: u16,
    /// The levels of its device's location after the first ("" when none).
    pub place: String,
    /// Folded: its branches are not listed.
    pub folded: bool,
    /// The Send step.
    pub step: Step,
    /// The square of its state.
    pub square: Option<StatusKind>,
    pub side: RootSide,
    pub problem: bool,
    pub branches: Vec<Branch>,
    /// What a tap on it traces: its first channel, down to every receive of it.
    pub from: TraceFrom,
}

/// The roots at one location.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeLocation {
    pub key: String,
    pub name: String,
    /// Folded: its roots are not listed.
    pub folded: bool,
    pub roots: Vec<Root>,
}

/// One line of a "from here" head: what it says, and the step it stands for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HereLine {
    pub words: String,
    pub step: Step,
    pub square: Option<StatusKind>,
    /// What a tap on it traces: a receive's first output up to what feeds it, a send's first
    /// channel down to every receive of it. Only the phone's lines are tapped (feature
    /// `phone`); the page draws them as text.
    #[cfg(feature = "phone")]
    pub from: TraceFrom,
}

/// A send that feeds the "from here" device, with where it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HereAbove {
    /// Its location's name.
    pub location: String,
    /// The send, with only the branch that is the device.
    pub root: Root,
}

/// A receive of what the "from here" device sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HereBelow {
    /// Its root's key.
    pub root: String,
    pub branch: Branch,
}

/// The head of a "from here" tree: the device, and what it receives and sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Here {
    pub device: String,
    pub device_name: String,
    pub located: String,
    /// Its clock, in one word ("" when not known).
    pub clock: String,
    /// "{stream} → {outputs}" for each stream it receives.
    pub receives: Vec<HereLine>,
    /// "{send} · {n} ch" for each send.
    pub sends: Vec<HereLine>,
    /// What feeds it, in the tree's order.
    pub above: Vec<HereAbove>,
    /// What it feeds, in the tree's order.
    pub below: Vec<HereBelow>,
}

/// The tree.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tree {
    pub locations: Vec<TreeLocation>,
    /// With "from here": the device's head.
    pub here: Option<Here>,
}

/// Names as a run: names "`<p> <n>`" with one prefix and consecutive numbers give "`<p> a-b`" (one
/// name: itself); any others are joined by " · ".
pub fn names_run(names: &[String]) -> String {
    run_of(names, str::to_string)
}

/// As [`names_run`], each name (or a run's prefix) for words drawn beside other names
/// ([`super::drawn`]): in the apps a right-to-left one cannot reorder them.
fn names_run_drawn(names: &[String]) -> String {
    #[cfg(not(feature = "phone"))]
    return names_run(names);
    #[cfg(feature = "phone")]
    run_of(names, super::drawn)
}

fn run_of(names: &[String], name: impl Fn(&str) -> String) -> String {
    let split = |n: &String| -> Option<(String, u64)> {
        let (p, d) = n.rsplit_once(' ')?;
        (!p.is_empty() && !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
            .then(|| d.parse().ok().map(|v| (p.to_string(), v)))
            .flatten()
    };
    if let [one] = names {
        return name(one);
    }
    let parts: Option<Vec<(String, u64)>> = names.iter().map(split).collect();
    if let Some(v) = parts {
        if v.len() > 1
            && v.iter().all(|(p, _)| *p == v[0].0)
            && v.windows(2).all(|w| w[0].1.checked_add(1) == Some(w[1].1))
        {
            return format!("{} {}-{}", name(&v[0].0), v[0].1, v[v.len() - 1].1);
        }
    }
    #[cfg(not(feature = "phone"))]
    let named = names;
    #[cfg(feature = "phone")]
    let named: Vec<String> = names.iter().map(|n| name(n)).collect();
    named.join(" · ")
}

/// Channels as ranges: sorted and distinct, runs as "a-b", joined by ", ".
pub fn channel_ranges(chs: &[u16]) -> String {
    let mut v = chs.to_vec();
    super::sort_with(&mut v, Ord::cmp);
    v.dedup();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let mut j = i;
        while j + 1 < v.len() && v[j + 1] == v[j] + 1 {
            j += 1;
        }
        out.push(if i == j {
            v[i].to_string()
        } else {
            format!("{}-{}", v[i], v[j])
        });
        i = j + 1;
    }
    out.join(", ")
}

fn bad(m: Mark) -> bool {
    matches!(m, Mark::Problem | Mark::AfterProblem)
}

/// The root of one send group: its rows (channels, in order), and the columns.
fn root_of(
    m: &Matrix,
    devices: &[Device],
    rows: &[&RowAt],
    cols: &[(String, String, u16)],
    receive_location: &dyn Fn(&str) -> (String, String),
) -> Root {
    let first = rows[0];
    let mut send = send_step(devices, first);
    send.label = super::display_name(&first.name);
    // The receiving engines, in column order, and the routes to each: (stream channel, output).
    let mut by_device: Vec<(String, Vec<(&RowAt, u16)>)> = Vec::new();
    for (key, device, output) in cols {
        for r in rows {
            if m.route(&r.key, key).is_none() {
                continue;
            }
            match by_device.iter_mut().find(|(d, _)| d == device) {
                Some((_, v)) => v.push((r, *output)),
                None => by_device.push((device.clone(), vec![(r, *output)])),
            }
        }
    }
    let mut root_bad = false;
    let mut branches = Vec::new();
    for (device, mut routes) in by_device {
        super::sort_with(&mut routes, |a, b| {
            (a.0.channel, a.1).cmp(&(b.0.channel, b.1))
        });
        let severity = |(r, o): (&RowAt, u16)| {
            m.route(&r.key, &super::matrix::col_key(&device, o))
                .map_or(0, |s| s.kind.severity())
        };
        // The first of the worst.
        let mut worst = routes[0];
        for &x in &routes[1..] {
            if severity(x) > severity(worst) {
                worst = x;
            }
        }
        // The send and the receive are one line; each output is a line of its own after them
        // (the outputs are side by side: one gone leaves the others as they are).
        let head = [
            send.clone(),
            receive_step(m, devices, worst.0, &device, worst.1),
        ];
        let mut marked = head.clone();
        mark_line(&mut marked);
        root_bad |= marked[0].mark == Mark::Problem;
        let [_, step] = marked;
        let leaves: Vec<Leaf> = routes
            .iter()
            .map(|(r, o)| {
                let mut line = head.to_vec();
                line.push(output_step(devices, &device, *o));
                mark_line(&mut line);
                Leaf {
                    channel: r.channel,
                    step: line.pop().expect("the output"),
                }
            })
            .collect();
        let chs: Vec<u16> = routes.iter().map(|(r, _)| r.channel).collect();
        let (location, place) = receive_location(&device);
        let from = TraceFrom::Receive {
            device: device.clone(),
            output: routes[0].1,
        };
        branches.push(Branch {
            from,
            device_name: step.device_name.clone(),
            location,
            place,
            device,
            channels: channel_ranges(&chs),
            problem: bad(step.mark) || leaves.iter().any(|l| bad(l.step.mark)),
            square: None,
            runs: Vec::new(),
            step,
            leaves,
        });
    }
    if root_bad {
        send.mark = Mark::Problem;
        for b in &mut branches {
            b.step.mark = Mark::AfterProblem;
            for l in &mut b.leaves {
                l.step.mark = Mark::AfterProblem;
            }
            b.problem = true;
        }
    } else if send.mark == Mark::Problem {
        root_bad = true;
    }
    // The squares and runs are read last: a problem above has marked what follows it.
    for b in &mut branches {
        b.square = square(b.step.mark);
        b.runs = runs_of(&b.leaves);
    }
    let chs: Vec<u16> = rows.iter().map(|r| r.channel).collect();
    Root {
        square: square(send.mark),
        key: super::matrix::group_key(&first.name, &first.destination),
        device: first.device.clone(),
        device_name: first.device_name.clone(),
        channels: channel_ranges(&chs),
        name: super::display_name(&first.name),
        count: rows.len() as u16,
        place: String::new(),
        folded: false,
        step: send,
        side: RootSide::All,
        problem: root_bad || branches.iter().any(|b| b.problem),
        branches,
        from: TraceFrom::Send {
            name: first.name.clone(),
            destination: first.destination.clone(),
            channel: first.channel,
        },
    }
}

/// The signal tree of the matrix `m` (built with `by_location` for locations: without it, one
/// location named "").
pub fn tree(m: &Matrix, devices: &[Device], o: &TreeOptions) -> Tree {
    let all_rows = rows_of(m);
    let mut cols = cols_of(m, devices);
    // The tree is of the engines: the phone's ears are no branches of it (the phone's tree
    // mockup draws none). Only the phone's build has them (feature `phone`).
    if cfg!(feature = "phone") {
        cols.retain(|(_, device, _)| device != LISTEN_DEVICE);
    }
    let receive_location = |device: &str| -> (String, String) {
        m.receives
            .iter()
            .find_map(|l| {
                l.devices.iter().find(|d| d.key == device).map(|d| {
                    let at = section_location(&l.key, &l.name, &l.location);
                    (at, d.located.clone())
                })
            })
            .unwrap_or_default()
    };
    let mut locations = Vec::new();
    for l in &m.sends {
        let mut roots = Vec::new();
        for d in &l.devices {
            for g in &d.groups {
                let rows: Vec<&RowAt> = g
                    .channels
                    .iter()
                    .filter_map(|c| all_rows.iter().find(|r| r.key == c.key))
                    .collect();
                if rows.is_empty() {
                    continue;
                }
                let mut root = root_of(m, devices, &rows, &cols, &receive_location);
                root.place = d.place.clone();
                if let Some(here) = &o.from_here {
                    if root.device == *here {
                        root.side = RootSide::Below;
                    } else if root.branches.iter().any(|b| b.device == *here) {
                        root.side = RootSide::Above;
                        root.branches.retain(|b| b.device == *here);
                        root.problem =
                            bad(root.step.mark) || root.branches.iter().any(|b| b.problem);
                    } else {
                        continue;
                    }
                }
                if o.problems_only {
                    if !root.problem {
                        continue;
                    }
                    if !bad(root.step.mark) {
                        root.branches.retain(|b| b.problem);
                    }
                }
                if o.folds.contains(&format!("t:{}", root.key)) {
                    root.folded = true;
                    root.branches.clear();
                }
                roots.push(root);
            }
        }
        if o.from_here.is_some() {
            super::sort_with(&mut roots, |a, b| {
                (a.side != RootSide::Below).cmp(&(b.side != RootSide::Below))
            });
        }
        // "Problems first" (spec 8.2) is problems only: no root without a problem is left to
        // sort below them (tests: problems_only_keeps_bad_paths_problems_first).
        if !roots.is_empty() {
            let folded = o.folds.contains(&format!("t:{}", l.key));
            if folded {
                roots.clear();
            }
            locations.push(TreeLocation {
                key: l.key.clone(),
                name: l.name.clone(),
                folded,
                roots,
            });
        }
    }
    let mut here = o
        .from_here
        .as_deref()
        .and_then(|id| here_of(m, devices, &all_rows, id));
    if let Some(h) = &mut here {
        for l in &locations {
            let at = m.sends.iter().find(|s| s.key == l.key);
            for r in &l.roots {
                if r.side == RootSide::Above {
                    h.above.push(HereAbove {
                        location: at.map_or_else(String::new, |s| {
                            section_location(&s.key, &s.name, &s.location)
                        }),
                        root: r.clone(),
                    });
                } else {
                    for b in &r.branches {
                        h.below.push(HereBelow {
                            root: r.key.clone(),
                            branch: b.clone(),
                        });
                    }
                }
            }
        }
    }
    Tree { locations, here }
}

/// The head of "from here": what device `id` receives (a line per stream) and sends.
fn here_of(m: &Matrix, devices: &[Device], rows: &[RowAt], id: &str) -> Option<Here> {
    let d = devices.iter().find(|d| d.id == id)?;
    // Every engine is a Receive device of the matrix, which holds its location as shown.
    let located = m
        .receives
        .iter()
        .flat_map(|l| &l.devices)
        .find(|x| x.key == id)
        .map(|x| x.located.clone())
        .unwrap_or_else(|| super::location::Location::of(d).shown());
    let cols = cols_of(m, devices);
    let mut receives: Vec<HereLine> = Vec::new();
    // The streams it receives, in row order; the outputs each plays on, in column order.
    let mut seen: Vec<(String, String)> = Vec::new();
    for r in rows {
        let at = (r.name.clone(), r.destination.clone());
        if seen.contains(&at) {
            continue;
        }
        let group: Vec<&RowAt> = rows
            .iter()
            .filter(|x| x.name == r.name && x.destination == r.destination)
            .collect();
        let mut outputs: Vec<(u16, &RowAt)> = Vec::new();
        for (key, device, output) in &cols {
            if device != id {
                continue;
            }
            if let Some(x) = group.iter().find(|x| m.route(&x.key, key).is_some()) {
                outputs.push((*output, x));
            }
        }
        if outputs.is_empty() {
            continue;
        }
        seen.push(at);
        let names: Vec<String> = outputs
            .iter()
            .map(|(o, _)| output_step(devices, id, *o).label)
            .collect();
        let (o, x) = outputs[0];
        let mut step = receive_step(m, devices, x, id, o);
        step.label = super::display_name(&r.name);
        receives.push(HereLine {
            words: format!(
                "{} → {}",
                super::drawn(&super::display_name(&r.name)),
                names_run_drawn(&names)
            ),
            square: square(step.mark),
            step,
            #[cfg(feature = "phone")]
            from: TraceFrom::Receive {
                device: id.to_string(),
                output: o,
            },
        });
    }
    let mut sends = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    for r in rows.iter().filter(|r| r.device == id) {
        let at = (r.name.clone(), r.destination.clone());
        if seen.contains(&at) {
            continue;
        }
        seen.push(at);
        let n = rows
            .iter()
            .filter(|x| x.device == id && x.name == r.name && x.destination == r.destination)
            .count();
        let mut step = send_step(devices, r);
        step.label = super::display_name(&r.name);
        sends.push(HereLine {
            words: format!("{} · {n} ch", super::display_name(&r.name)),
            square: square(step.mark),
            step,
            #[cfg(feature = "phone")]
            from: TraceFrom::Send {
                name: r.name.clone(),
                destination: r.destination.clone(),
                channel: r.channel,
            },
        });
    }
    Some(Here {
        device: id.to_string(),
        device_name: super::display_name(&d.shown_name()),
        located,
        clock: super::device_row(d).clock_state,
        receives,
        sends,
        above: Vec::new(),
        below: Vec::new(),
    })
}

#[cfg(test)]
mod tests;
