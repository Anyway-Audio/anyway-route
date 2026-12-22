// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Where a device is: a path of levels written with '/' ("FOH Booth / Rack B"), read from its
//! device manager's DeviceRole (OcaDeviceManager property 3.6). A device whose role is unread,
//! refused or blank has no location ("No location", listed last).
//!
//! The text is the network's: any length, any script. It is never parsed for meaning; only
//! split on '/' and trimmed. Suggestions and near-duplicates compare levels by [`normal`]:
//! letters and digits only, lowercased, so that "FohBooth" finds "FOH Booth".

use std::cmp::Ordering;

use serde::Serialize;

use super::{js_space, name_order, Device};

/// What a device with no location is listed under.
pub const NO_LOCATION: &str = "No location";

/// A location: its levels, outermost first, none empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Location(pub Vec<String>);

impl Location {
    /// Levels split on '/', each trimmed of white space (as JavaScript's `trim` takes it), the
    /// empty ones dropped.
    pub fn parse(text: &str) -> Location {
        Location(
            text.split('/')
                .map(|l| l.trim_matches(js_space))
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect(),
        )
    }

    /// No location.
    pub fn is_none(&self) -> bool {
        self.0.is_empty()
    }

    /// The levels joined by " / "; "" for none.
    pub fn text(&self) -> String {
        self.0.join(" / ")
    }

    /// Only the first level: the location a device is listed under ("FOH Booth" for
    /// "FOH Booth / Rack B"); none for none.
    pub fn first(&self) -> Location {
        Location(self.0.iter().take(1).cloned().collect())
    }

    /// The levels after the first, joined by " / "; "" when there are none.
    pub fn place(&self) -> String {
        self.0
            .iter()
            .skip(1)
            .cloned()
            .collect::<Vec<_>>()
            .join(" / ")
    }

    /// As shown: the text, or "No location".
    pub fn shown(&self) -> String {
        if self.is_none() {
            NO_LOCATION.to_string()
        } else {
            self.text()
        }
    }

    /// The location's key, `l:` and its text (a level cannot hold '/', so it is unique).
    pub fn key(&self) -> String {
        format!("l:{}", self.text())
    }

    /// A device's location, from its DeviceRole as read; none when not read.
    pub fn of(d: &Device) -> Location {
        d.role.as_deref().map(Location::parse).unwrap_or_default()
    }
}

/// The order locations are listed in: level by level by [`name_order`], a shorter path before
/// the paths under it; no location last.
pub fn location_order(a: &Location, b: &Location) -> Ordering {
    match (a.is_none(), b.is_none()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    for (x, y) in a.0.iter().zip(&b.0) {
        let o = name_order(x, y);
        if o != Ordering::Equal {
            return o;
        }
    }
    a.0.len().cmp(&b.0.len())
}

/// A level as compared for near-duplicates: its letters and digits only, lowercased.
pub fn normal(level: &str) -> String {
    level
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The distinct locations of `devices`, none left out but no location, in [`location_order`].
pub fn in_use(devices: &[Device]) -> Vec<Location> {
    let mut v: Vec<Location> = devices
        .iter()
        .map(Location::of)
        .filter(|l| !l.is_none())
        .collect();
    super::sort_with(&mut v, location_order);
    v.dedup();
    v
}

/// The distinct levels at `depth` of the locations under `parent`, in name order.
fn levels_under<'a>(in_use: &'a [Location], parent: &[String]) -> Vec<&'a String> {
    let depth = parent.len();
    let mut v: Vec<&String> = in_use
        .iter()
        .filter(|l| l.0.len() > depth && l.0[..depth] == *parent)
        .map(|l| &l.0[depth])
        .collect();
    super::sort_with(&mut v, |a, b| name_order(a, b));
    v.dedup();
    v
}

/// The level in use under `parent` that `level` names: exactly, else by [`normal`] (a level
/// with no letter or digit matches only exactly).
fn match_level<'a>(in_use: &'a [Location], parent: &[String], level: &str) -> Option<&'a String> {
    let under = levels_under(in_use, parent);
    if let Some(l) = under.iter().find(|l| l.as_str() == level) {
        return Some(l);
    }
    let n = normal(level);
    if n.is_empty() {
        return None;
    }
    under.into_iter().find(|l| normal(l) == n)
}

/// What to offer while a location is typed: the text before the last '/' is finished levels,
/// matched one by one to the levels in use (exactly, else by [`normal`]); the text after it is
/// the level being typed. The offers are the levels in use at the next depth that start with
/// it (by [`normal`]), each as a whole path in the spelling in use, in name order. A finished
/// level that matches none gives none.
pub fn suggestions(in_use: &[Location], typed: &str) -> Vec<String> {
    let (finished, typing) = match typed.rfind('/') {
        Some(at) => (&typed[..at], &typed[at + 1..]),
        None => ("", typed),
    };
    let mut parent: Vec<String> = Vec::new();
    for level in Location::parse(finished).0 {
        match match_level(in_use, &parent, &level) {
            Some(l) => parent.push(l.clone()),
            None => return Vec::new(),
        }
    }
    let start = normal(typing);
    levels_under(in_use, &parent)
        .into_iter()
        .filter(|l| normal(l).starts_with(&start))
        .map(|l| {
            let mut path = parent.clone();
            path.push(l.clone());
            Location(path).text()
        })
        .collect()
}

/// The location in use that `new` is very nearly (case, spaces and punctuation aside), to ask
/// "did you mean": level by level under the levels matched so far, an exact level kept, else
/// one in use with the same [`normal`] taken; a level that matches none stays as typed, and the
/// levels below it are not matched. None when that is `new` itself.
pub fn near_duplicate(in_use: &[Location], new: &Location) -> Option<Location> {
    let mut out: Vec<String> = Vec::new();
    for (i, level) in new.0.iter().enumerate() {
        match match_level(in_use, &out, level) {
            Some(l) => out.push(l.clone()),
            None => {
                out.extend(new.0[i..].iter().cloned());
                break;
            }
        }
    }
    let out = Location(out);
    (out != *new).then_some(out)
}

/// One offer while a location is typed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    /// The whole path.
    pub text: String,
    /// The levels before the last, each followed by " / " (drawn muted); "" for a first level.
    pub parent: String,
    /// The last level.
    pub last: String,
    /// "1 device" or "{n} devices".
    pub in_use: String,
}

fn devices_word(n: usize) -> String {
    if n == 1 {
        "1 device".to_string()
    } else {
        format!("{n} devices")
    }
}

/// The devices at or below `path`.
fn count_under(devices: &[Device], path: &Location) -> usize {
    devices
        .iter()
        .filter(|d| Location::of(d).0.starts_with(&path.0))
        .count()
}

fn others(devices: &[Device], except: &str) -> Vec<Device> {
    devices.iter().filter(|d| d.id != except).cloned().collect()
}

/// What to offer while `typed` is typed for the device `except`: every location in use by the
/// other devices, and each of its prefixes, whose level at the typed depth starts with the typed
/// level (by [`normal`]), under finished levels matched as [`suggestions`] matches them; each
/// with how many devices are at or below it. Distinct, in [`location_order`].
pub fn suggest(devices: &[Device], except: &str, typed: &str) -> Vec<Suggestion> {
    let others = others(devices, except);
    let used = in_use(&others);
    let depth = Location::parse(match typed.rfind('/') {
        Some(at) => &typed[..at],
        None => "",
    })
    .0
    .len();
    let heads: Vec<Location> = suggestions(&used, typed)
        .iter()
        .map(|t| Location::parse(t))
        .collect();
    let mut all: Vec<Location> = Vec::new();
    for l in &used {
        for k in depth + 1..=l.0.len() {
            let p = Location(l.0[..k].to_vec());
            if heads.iter().any(|h| p.0.starts_with(&h.0)) && !all.contains(&p) {
                all.push(p);
            }
        }
    }
    super::sort_with(&mut all, location_order);
    all.into_iter()
        .map(|p| Suggestion {
            in_use: devices_word(count_under(&others, &p)),
            parent: p.0[..p.0.len() - 1]
                .iter()
                .map(|l| format!("{l} / "))
                .collect(),
            last: p.0[p.0.len() - 1].clone(),
            text: p.text(),
        })
        .collect()
}

/// The question asked when what is typed is very nearly a location in use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Question {
    /// "Use {text}?".
    pub ask: String,
    /// "In use by {in_use}".
    pub why: String,
    /// "Use {text}".
    pub take: String,
    /// "Keep {typed shown}".
    pub keep: String,
    pub text: String,
}

/// The near duplicate of `typed` among the locations the other devices than `except` are at;
/// none when it is no near duplicate, or `typed` is blank.
pub fn question(devices: &[Device], except: &str, typed: &str) -> Option<Question> {
    let new = Location::parse(typed);
    if new.is_none() {
        return None;
    }
    let others = others(devices, except);
    let near = near_duplicate(&in_use(&others), &new)?;
    let text = near.text();
    Some(Question {
        ask: format!("Use {text}?"),
        why: format!("In use by {}", devices_word(count_under(&others, &near))),
        take: format!("Use {text}"),
        keep: format!("Keep {}", new.shown()),
        text,
    })
}

#[cfg(test)]
mod tests;
