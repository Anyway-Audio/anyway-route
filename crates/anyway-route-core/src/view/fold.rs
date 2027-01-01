// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The matrix as drawn under folds (the routing page's `rowsOf`, `columnsOf` and `anyRoute`):
//! a folded location, device or stream is one row or column standing for every channel under
//! it, and its cells are summaries, on when any route inside is on, red when one of those is a
//! problem. And the matrix focused on one device: what it sends and receives, and what is
//! connected to it one step away.
//!
//! Fold keys are the page's: rows `r:{device}`, `r:{device}\u{1}{group}` and
//! `r:{location key}`; columns `c:{device}` and `c:{location key}`. One key opens rather than
//! folds, [`more_key`]: a computer's other sound outputs are behind a fold until it is there.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::matrix::{
    ColBlock, Matrix, ReceiveDevice, SendDevice, DESCRIBED_DEVICE, LISTEN_DEVICE, NOT_SEEN_DEVICE,
};
use super::sorted::{SortedMap, SortedSet};
use super::Inserted;

/// One row as drawn. `fold`: the channel keys a folded header stands for (`None` when open).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DrawnRow {
    #[serde(rename_all = "camelCase")]
    Location {
        key: String,
        name: String,
        fold: Option<Vec<String>>,
    },
    #[serde(rename_all = "camelCase")]
    Device {
        key: String,
        device: String,
        name: String,
        note: String,
        note_title: String,
        fold: Option<Vec<String>>,
    },
    #[serde(rename_all = "camelCase")]
    Group {
        key: String,
        device: String,
        group: String,
        fold: Option<Vec<String>>,
    },
    #[serde(rename_all = "camelCase")]
    Channel {
        key: String,
        device: String,
        group: String,
    },
}

/// One column as drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DrawnColumn {
    /// A folded location: every column under it.
    Location {
        key: String,
        name: String,
        fold: Vec<String>,
    },
    /// An engine with no channels: one column, nothing to route to, its name kept.
    Empty { key: String, device: String },
    /// A folded engine: every column of its own.
    Folded {
        key: String,
        device: String,
        fold: Vec<String>,
    },
    /// The fold of a device's other sound outputs, always there where it has some: `fold` the
    /// columns it stands for, none while it is open (they follow it then), `count` the devices.
    More {
        key: String,
        device: String,
        count: usize,
        open: bool,
        fold: Vec<String>,
        /// What stands over it (feature `phone`): "3 more", or "Fewer" while it is open.
        #[cfg(feature = "phone")]
        name: String,
    },
    /// One channel, in block `block`.
    Channel {
        key: String,
        device: String,
        block: String,
    },
}

fn send_channels(d: &SendDevice) -> impl Iterator<Item = String> + '_ {
    d.groups
        .iter()
        .flat_map(|g| g.channels.iter().map(|c| c.key.clone()))
}

fn receive_channels(d: &ReceiveDevice) -> impl Iterator<Item = String> + '_ {
    d.blocks
        .iter()
        .flat_map(|b| b.channels.iter().map(|c| c.key.clone()))
}

/// The rows as drawn: a header for each location (when grouped by location), device and
/// stream, and a row per channel of what is open. A device that sends nothing is one row with
/// its note.
pub fn drawn_rows(m: &Matrix, folds: &BTreeSet<String>) -> Vec<DrawnRow> {
    let mut out = Vec::new();
    for l in &m.sends {
        if m.by_location {
            let key = format!("r:{}", l.key);
            let folded = folds.contains(&key);
            out.push(DrawnRow::Location {
                fold: folded.then(|| l.devices.iter().flat_map(send_channels).collect()),
                key,
                name: l.name.clone(),
            });
            if folded {
                continue;
            }
        }
        for d in &l.devices {
            let key = format!("r:{}", d.key);
            if !d.note.is_empty() {
                out.push(DrawnRow::Device {
                    key,
                    device: d.key.clone(),
                    name: d.name.clone(),
                    note: d.note.clone(),
                    note_title: d.note_title.clone(),
                    fold: None,
                });
                continue;
            }
            let folded = folds.contains(&key);
            out.push(DrawnRow::Device {
                key,
                device: d.key.clone(),
                name: d.name.clone(),
                note: String::new(),
                note_title: String::new(),
                fold: folded.then(|| send_channels(d).collect()),
            });
            if folded {
                continue;
            }
            for g in &d.groups {
                let key = format!("r:{}\u{1}{}", d.key, g.key);
                let folded = folds.contains(&key);
                out.push(DrawnRow::Group {
                    key,
                    device: d.key.clone(),
                    group: g.key.clone(),
                    fold: folded.then(|| g.channels.iter().map(|c| c.key.clone()).collect()),
                });
                if folded {
                    continue;
                }
                for c in &g.channels {
                    out.push(DrawnRow::Channel {
                        key: c.key.clone(),
                        device: d.key.clone(),
                        group: g.key.clone(),
                    });
                }
            }
        }
    }
    out
}

/// The key that opens the fold of `device`'s other sound outputs.
pub fn more_key(device: &str) -> String {
    format!("c:{device}\u{1}more")
}

/// Whether anything is routed to `b`.
#[cfg(feature = "phone")]
fn in_use(m: &Matrix, b: &ColBlock) -> bool {
    let on = |key: &String| m.routes.values().any(|to| to.contains_key(key));
    b.channels.iter().any(|c| on(&c.key))
}

/// What stands over the fold of `n` other sound outputs.
#[cfg(feature = "phone")]
fn more_name(n: usize, open: bool) -> String {
    use crate::words::{fill, screen};
    match open {
        true => screen::APP_FEWER.to_string(),
        false => fill(screen::APP_MORE, &[("count", &n.to_string())]),
    }
}

/// The columns as drawn: a folded location or engine is one column standing for all of its
/// own; an engine with no channels is one empty column. An open location has no column of its
/// own (its header spans its engines'). The phone's Listen columns take no fold.
pub fn drawn_columns(m: &Matrix, folds: &BTreeSet<String>) -> Vec<DrawnColumn> {
    let mut out = Vec::new();
    for l in &m.receives {
        // Only the phone's build has them (feature `phone`).
        let listen = cfg!(feature = "phone") && l.devices.iter().any(|d| d.key == LISTEN_DEVICE);
        if m.by_location && !listen {
            let key = format!("c:{}", l.key);
            if folds.contains(&key) {
                out.push(DrawnColumn::Location {
                    key,
                    name: l.name.clone(),
                    fold: l.devices.iter().flat_map(receive_channels).collect(),
                });
                continue;
            }
        }
        for d in &l.devices {
            let all: Vec<String> = receive_channels(d).collect();
            if all.is_empty() {
                out.push(DrawnColumn::Empty {
                    key: format!("e:{}", d.key),
                    device: d.key.clone(),
                });
            } else if !listen && folds.contains(&format!("c:{}", d.key)) {
                out.push(DrawnColumn::Folded {
                    key: format!("c:{}", d.key),
                    device: d.key.clone(),
                    fold: all,
                });
            } else {
                let key = more_key(&d.key);
                let open = folds.contains(&key);
                #[cfg(not(feature = "phone"))]
                let (blocks, folds) = (&d.blocks, |b: &ColBlock| b.more);
                // On the phone one that something is routed to is a column of its own, before the
                // fold: what a computer plays is never hidden behind a sign.
                #[cfg(feature = "phone")]
                let folds = |b: &ColBlock| b.more && !in_use(m, b);
                #[cfg(feature = "phone")]
                let blocks = {
                    let mut blocks: Vec<&ColBlock> = d.blocks.iter().collect();
                    blocks.sort_by_key(|b| folds(b));
                    blocks
                };
                let more = || d.blocks.iter().filter(|b| folds(b));
                for (i, b) in blocks.iter().enumerate() {
                    #[allow(clippy::needless_borrow)] // the page's are not references
                    if folds(b) && (i == 0 || !folds(&blocks[i - 1])) {
                        let count = more().count();
                        let all = more().filter(|_| !open).flat_map(|b| &b.channels);
                        out.push(DrawnColumn::More {
                            key: key.clone(),
                            device: d.key.clone(),
                            count,
                            open,
                            fold: all.map(|c| c.key.clone()).collect(),
                            #[cfg(feature = "phone")]
                            name: more_name(count, open),
                        });
                    }
                    if folds(b) && !open {
                        continue;
                    }
                    for c in &b.channels {
                        out.push(DrawnColumn::Channel {
                            key: c.key.clone(),
                            device: d.key.clone(),
                            block: b.key.clone(),
                        });
                    }
                }
            }
        }
    }
    out
}

/// A folded block's cell: on when any route between its rows and columns is on; a problem
/// when any of those is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub on: bool,
    pub problem: bool,
}

/// The summary of the routes from `rows` to `cols` (channel keys).
pub fn summary(m: &Matrix, rows: &[String], cols: &[String]) -> Summary {
    let mut out = Summary::default();
    for r in rows {
        let Some(to) = m.routes.get(r) else {
            continue;
        };
        for c in cols {
            if let Some(s) = to.get(c) {
                out.on = true;
                out.problem |= s.kind.is_problem();
            }
        }
    }
    out
}

/// The cells of a drawn matrix that are on: for each of `rows` and `cols` (each the channel keys
/// it stands for) [`summary`]'s answer, as (row, column, problem) by their places in the lists;
/// a cell not named is off. It walks the routes there are, not the cells.
pub fn summaries(
    m: &Matrix,
    rows: &[Vec<String>],
    cols: &[Vec<String>],
) -> Vec<(usize, usize, bool)> {
    let mut col_at: SortedMap<&str, Vec<usize>> = SortedMap::new();
    for (j, keys) in cols.iter().enumerate() {
        for k in keys {
            col_at.or_default(k.as_str()).push(j);
        }
    }
    let mut out = Vec::new();
    for (i, keys) in rows.iter().enumerate() {
        let mut on: SortedMap<usize, bool> = SortedMap::new();
        for to in keys.iter().filter_map(|k| m.routes.get(k)) {
            for (c, s) in to {
                for j in col_at.get(c.as_str()).into_iter().flatten() {
                    *on.or_insert(*j, false) |= s.kind.is_problem();
                }
            }
        }
        out.extend(on.into_iter().map(|(j, problem)| (i, j, problem)));
    }
    out
}

/// A device of the matrix: its key and name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub key: String,
    pub name: String,
}

/// The matrix's devices, each once, in the order the matrix draws them: the Send rows' devices
/// from the top (locations in order, within each as drawn; not "Not found"), then the devices
/// that only receive, in the Receive columns' order (not the phone's own ears, "This phone").
/// The focus picker and "From here" list them.
pub fn devices(m: &Matrix) -> Vec<Listed> {
    let mut seen = SortedSet::new();
    let mut out = Vec::new();
    let sends = m
        .sends
        .iter()
        .flat_map(|l| &l.devices)
        .map(|d| (&d.key, &d.name));
    let receives = m
        .receives
        .iter()
        .flat_map(|l| &l.devices)
        .map(|d| (&d.key, &d.name));
    for (key, name) in sends.chain(receives) {
        if key != NOT_SEEN_DEVICE
            && key != DESCRIBED_DEVICE
            && !(cfg!(feature = "phone") && key == LISTEN_DEVICE)
            && seen.insert(key.clone())
        {
            out.push(Listed {
                key: key.clone(),
                name: name.clone(),
            });
        }
    }
    out
}

/// The matrix focused on `device`: its own send groups and receive columns, the send groups
/// routed to its columns, and the receive columns its groups are routed to. The device's own
/// rows and columns stay even when it has none to route; other devices, and locations, left
/// empty are dropped; routes stay only between rows and columns still there. No such device:
/// an empty matrix.
pub fn focus(m: &Matrix, device: &str) -> Matrix {
    let own_rows: SortedSet<&str> = m
        .sends
        .iter()
        .flat_map(|l| &l.devices)
        .filter(|d| d.key == device)
        .flat_map(|d| d.groups.iter().flat_map(|g| &g.channels))
        .map(|c| c.key.as_str())
        .inserted();
    let own_cols: SortedSet<&str> = m
        .receives
        .iter()
        .flat_map(|l| &l.devices)
        .filter(|d| d.key == device)
        .flat_map(|d| d.blocks.iter().flat_map(|b| &b.channels))
        .map(|c| c.key.as_str())
        .inserted();
    // The columns its rows play on, and the rows its columns play.
    let fed: SortedSet<&str> = own_rows
        .iter()
        .filter_map(|r| m.routes.get(*r))
        .flat_map(|cs| cs.keys().map(String::as_str))
        .inserted();
    let feeding: SortedSet<&str> = m
        .routes
        .iter()
        .filter(|(_, cs)| cs.keys().any(|c| own_cols.contains(c.as_str())))
        .map(|(r, _)| r.as_str())
        .inserted();

    let mut sends = m.sends.clone();
    for l in &mut sends {
        l.devices.retain_mut(|d| {
            if d.key == device {
                return true;
            }
            d.groups
                .retain(|g| g.channels.iter().any(|c| feeding.contains(c.key.as_str())));
            !d.groups.is_empty()
        });
    }
    sends.retain(|l| !l.devices.is_empty());
    let mut receives = m.receives.clone();
    for l in &mut receives {
        l.devices.retain_mut(|d| {
            if d.key == device {
                return true;
            }
            for b in &mut d.blocks {
                b.channels.retain(|c| fed.contains(c.key.as_str()));
            }
            d.blocks.retain(|b| !b.channels.is_empty());
            !d.blocks.is_empty()
        });
    }
    receives.retain(|l| !l.devices.is_empty());

    let rows: SortedSet<&str> = sends
        .iter()
        .flat_map(|l| &l.devices)
        .flat_map(|d| d.groups.iter().flat_map(|g| &g.channels))
        .map(|c| c.key.as_str())
        .inserted();
    let cols: SortedSet<&str> = receives
        .iter()
        .flat_map(|l| &l.devices)
        .flat_map(|d| d.blocks.iter().flat_map(|b| &b.channels))
        .map(|c| c.key.as_str())
        .inserted();
    let routes: BTreeMap<_, _> = m
        .routes
        .iter()
        .filter(|(r, _)| rows.contains(r.as_str()))
        .map(|(r, cs)| {
            let kept: BTreeMap<_, _> = cs
                .iter()
                .filter(|(c, _)| cols.contains(c.as_str()))
                .map(|(c, s)| (c.clone(), s.clone()))
                .inserted();
            (r.clone(), kept)
        })
        .filter(|(_, cs)| !cs.is_empty())
        .inserted();
    Matrix {
        by_location: m.by_location,
        sends,
        receives,
        routes,
    }
}

#[cfg(test)]
mod tests;
