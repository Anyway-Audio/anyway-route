// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Listen page (feature `phone`): what can be heard on this phone, a row for each channel or
//! stereo pair under the device that sends it, and what plays now. One press on a row plays it in
//! both ears, in every state of the lock: nothing changes at any device but a send to this phone.
//! Any other mix (two channels of two devices, one ear alone) is made in the matrix.

use serde::Serialize;

use super::listen::{Ear, ListenSource};
use super::matrix::{col_key, Matrix, RowChannel, SendDevice, SendGroup, LISTEN_DEVICE};
use super::status::{Status, StatusKind};
use super::{display_name, stream_key};

/// A row: a channel, in both ears, or a stereo pair.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListenRow {
    /// Its first channel's key in the matrix.
    pub key: String,
    /// "3", or "4–5" for a pair.
    pub channels: String,
    pub name: String,
    /// The matrix's keys of its channels, for their levels.
    pub levels: Vec<String>,
    /// What a press plays in each ear.
    pub left: ListenSource,
    pub right: ListenSource,
    /// How it plays, while both ears have exactly this.
    pub playing: Option<Status>,
}

/// The rows of one stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListenGroup {
    /// The stream's name where the device sends several, else "".
    pub name: String,
    pub rows: Vec<ListenRow>,
}

/// A device that sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListenDevice {
    pub key: String,
    pub name: String,
    pub groups: Vec<ListenGroup>,
}

/// What this phone plays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListenNow {
    /// "Playback Mac · Music 1–2", or each ear by itself, "Left: …" and "Right: …".
    pub what: Vec<String>,
    /// The state, of two ears that differ the worse one's.
    pub status: Status,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListenPage {
    pub devices: Vec<ListenDevice>,
    pub now: Option<ListenNow>,
}

/// The page, of the matrix that the app draws.
pub fn listen_page(m: &Matrix) -> ListenPage {
    let devices = m.sends.iter().flat_map(|l| &l.devices);
    let devices: Vec<ListenDevice> = devices.filter_map(|d| device(m, d)).collect();
    let now = now(m, &devices);
    ListenPage { devices, now }
}

fn device(m: &Matrix, d: &SendDevice) -> Option<ListenDevice> {
    let sent = |g: &&SendGroup| !g.missing && g.sending != Some(false) && !g.channels.is_empty();
    let several = d.groups.iter().filter(sent).count() > 1;
    let groups: Vec<ListenGroup> = d
        .groups
        .iter()
        .filter(sent)
        .map(|g| ListenGroup {
            name: if several {
                g.name.clone()
            } else {
                String::new()
            },
            rows: rows(m, g),
        })
        .collect();
    (!groups.is_empty()).then(|| ListenDevice {
        key: d.key.clone(),
        name: d.name.clone(),
        groups,
    })
}

fn rows(m: &Matrix, g: &SendGroup) -> Vec<ListenRow> {
    let mut out = Vec::new();
    let mut left = &g.channels[..];
    while let [a, rest @ ..] = left {
        let pair = rest.first().and_then(|b| Some((b, pair_name(g, a, b)?)));
        let (b, name) = match pair {
            Some((b, name)) => (b, name),
            None => (a, channel_name(g, a)),
        };
        let mut levels = vec![a.key.clone()];
        left = rest;
        if a.n != b.n {
            levels.push(b.key.clone());
            left = &rest[1..];
        }
        out.push(ListenRow {
            key: a.key.clone(),
            channels: numbers(a.n, b.n),
            name,
            levels,
            left: source(a),
            right: source(b),
            playing: ear_status(m, &a.key, Ear::Left)
                .zip(ear_status(m, &b.key, Ear::Right))
                .map(|(l, r)| worse(l, r)),
        });
    }
    out
}

fn numbers(a: u16, b: u16) -> String {
    match a == b {
        true => a.to_string(),
        false => format!("{a}–{b}"),
    }
}

fn source(c: &RowChannel) -> ListenSource {
    ListenSource {
        stream: stream_key(&c.name, &c.destination),
        channel: c.n,
    }
}

/// What a channel is called: its input's name; else the stream's, with the channel where it has more.
pub(super) fn channel_name(g: &SendGroup, c: &RowChannel) -> String {
    let input = display_name(c.input.trim());
    match input.is_empty() {
        false => input,
        true if g.channels.len() == 1 => g.name.clone(),
        true => format!("{} {}", g.name, c.n),
    }
}

/// The name of the stereo pair that `a` and `b` are; None where they are none. They are one by
/// their inputs' names ("Keys L", "Keys R"), or as the only two channels of a stream, unless each
/// has a name of its own.
fn pair_name(g: &SendGroup, a: &RowChannel, b: &RowChannel) -> Option<String> {
    if a.n + 1 != b.n {
        return None;
    }
    let (left, right) = (a.input.trim(), b.input.trim());
    for (l, r) in [("left", "right"), ("l", "r")] {
        if let Some((x, y)) = without(left, l).zip(without(right, r)) {
            if x.to_lowercase() == y.to_lowercase() {
                return Some(match x.is_empty() {
                    true => g.name.clone(),
                    false => display_name(x),
                });
            }
        }
    }
    // Two names alike, or as an engine names an input that nobody named: "In 1", "In 2".
    let word = |s: &str| {
        let s = s.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
        s.to_lowercase()
    };
    let plain = ["", "in", "input", "ch", "channel"];
    let unnamed = left == right || [left, right].iter().all(|s| plain.contains(&&*word(s)));
    (g.channels.len() == 2 && unnamed).then(|| g.name.clone())
}

/// `name` without `side` at its end, where that is a word of its own, also in brackets.
fn without<'a>(name: &'a str, side: &str) -> Option<&'a str> {
    let name = match name.strip_suffix(')') {
        Some(open) if open.ends_with(|c: char| c.is_alphanumeric()) && open.contains('(') => open,
        _ => name,
    };
    let at = name.len().checked_sub(side.len())?;
    let end = name.get(at..)?;
    let stem = &name[..at];
    let apart = |c: char| !c.is_alphanumeric();
    (end.eq_ignore_ascii_case(side) && (stem.is_empty() || stem.ends_with(apart)))
        .then(|| stem.trim_end_matches(|c: char| apart(c) && !")]}\"".contains(c)))
}

fn ear_status<'a>(m: &'a Matrix, row: &str, ear: Ear) -> Option<&'a Status> {
    m.routes
        .get(row)?
        .get(&col_key(LISTEN_DEVICE, ear.output()))
}

/// Of two states the one that is not playing.
fn worse(a: &Status, b: &Status) -> Status {
    match a.kind == StatusKind::Playing {
        true => b.clone(),
        false => a.clone(),
    }
}

fn now(m: &Matrix, devices: &[ListenDevice]) -> Option<ListenNow> {
    for d in devices {
        for r in d.groups.iter().flat_map(|g| &g.rows) {
            if let Some(status) = &r.playing {
                let what = format!("{} · {} {}", d.name, r.name, r.channels);
                return Some(ListenNow {
                    what: vec![what],
                    status: status.clone(),
                });
            }
        }
    }
    let ear = |ear: Ear| {
        let devices = m.sends.iter().flat_map(|l| &l.devices);
        let mut all = devices.flat_map(|d| {
            let groups = d.groups.iter();
            groups.flat_map(move |g| g.channels.iter().map(move |c| (d, g, c)))
        });
        all.find_map(|(d, g, c)| {
            let status = ear_status(m, &c.key, ear)?;
            let name = channel_name(g, c);
            Some((format!("{}: {} · {name}", ear.side(), d.name), status))
        })
    };
    let (left, right) = (ear(Ear::Left), ear(Ear::Right));
    let status = match (&left, &right) {
        (Some((_, l)), Some((_, r))) => worse(l, r),
        (Some((_, s)), None) | (None, Some((_, s))) => (*s).clone(),
        (None, None) => return None,
    };
    let what = [left, right].into_iter().flatten().map(|(w, _)| w);
    Some(ListenNow {
        what: what.collect(),
        status,
    })
}

#[cfg(test)]
mod tests;
