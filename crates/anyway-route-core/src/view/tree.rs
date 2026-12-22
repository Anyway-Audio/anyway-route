// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The signal tree: every send a root, under its location; each engine that receives it a
//! branch; the outputs it plays on the leaves, with live health. The first bad step is red and
//! every step after it "after a problem", as in a trace. "Problems only" keeps the bad paths;
//! "from here" keeps what feeds one device and what it feeds.

use serde::{Deserialize, Serialize};

use super::matrix::Matrix;
use super::trace::{
    cols_of, mark_line, output_step, receive_step, rows_of, send_step, Mark, RowAt, Step,
};
use super::Device;

/// What the tree keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TreeOptions {
    /// Only the paths with a problem.
    pub problems_only: bool,
    /// Only what feeds this device (by key) and what it feeds.
    pub from_here: Option<String>,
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

/// An engine that receives a root's send.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Branch {
    pub device: String,
    pub device_name: String,
    /// Its location as shown ("" when the matrix is not grouped by location).
    pub location: String,
    /// The stream channels it takes, as ranges.
    pub channels: String,
    /// The Receive step of its worst route.
    pub step: Step,
    pub problem: bool,
    pub leaves: Vec<Leaf>,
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
    /// The Send step.
    pub step: Step,
    pub side: RootSide,
    pub problem: bool,
    pub branches: Vec<Branch>,
}

/// The roots at one location.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeLocation {
    pub key: String,
    pub name: String,
    pub roots: Vec<Root>,
}

/// The tree.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tree {
    pub locations: Vec<TreeLocation>,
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
    receive_location: &dyn Fn(&str) -> String,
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
        branches.push(Branch {
            device_name: step.device_name.clone(),
            location: receive_location(&device),
            device,
            channels: channel_ranges(&chs),
            problem: bad(step.mark) || leaves.iter().any(|l| bad(l.step.mark)),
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
    let chs: Vec<u16> = rows.iter().map(|r| r.channel).collect();
    Root {
        key: super::matrix::group_key(&first.name, &first.destination),
        device: first.device.clone(),
        device_name: first.device_name.clone(),
        channels: channel_ranges(&chs),
        step: send,
        side: RootSide::All,
        problem: root_bad || branches.iter().any(|b| b.problem),
        branches,
    }
}

/// The signal tree of the matrix `m` (built with `by_location` for locations: without it, one
/// location named "").
pub fn tree(m: &Matrix, devices: &[Device], o: &TreeOptions) -> Tree {
    let all_rows = rows_of(m);
    let cols = cols_of(m, devices);
    let receive_location = |device: &str| -> String {
        m.receives
            .iter()
            .find(|l| l.devices.iter().any(|d| d.key == device))
            .map(|l| l.name.clone())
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
            locations.push(TreeLocation {
                key: l.key.clone(),
                name: l.name.clone(),
                roots,
            });
        }
    }
    Tree { locations }
}

#[cfg(test)]
mod tests;
