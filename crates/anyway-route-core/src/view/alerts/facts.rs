// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! An alert as facts, each in its place: the fault, where it is, what is known of it, and what its
//! press opens. The engine's own sentence stays beside them ([`AlertItem::text`]).

use serde::Serialize;

use super::{alert_list, AlertItem};
use crate::view::lock::{Target, ValueOf};
use crate::view::{alert_key, is_output, ports_of, subscriptions_of, Device};

/// An alert and its facts.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertFacts {
    #[serde(flatten)]
    pub alert: AlertItem,
    /// The fault: "No audio received".
    pub title: String,
    /// The device, and the outputs it is about: "Lobby Pi · Line L".
    #[serde(rename = "where")]
    pub place: String,
    /// "Source: Music L", when it is about a stream; else "".
    pub source: String,
    /// What else the engine says of it, or what comes of it; "" when that is nothing.
    pub detail: String,
    /// The word on its press: "Trace", "Clock" or "Details".
    pub press: &'static str,
}

/// The outputs named in one line; the others are counted.
const NAMED: usize = 3;

/// The fault in a few words, and what comes of it where the engine says no more. None: a kind of a
/// later engine.
fn label(kind: u8) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        1 => ("PTP clock not locked", "Dropouts possible."),
        2 => ("PTP leader changed", ""),
        3 => ("No audio received", "No packets."),
        4 => ("PTP sync lost", "The stream is timed by PTP."),
        5 => ("Playout not stable", "Repeated resync. Dropouts possible."),
        6 => ("Packets arrive late", "Dropouts possible."),
        7 => ("Patch file damaged", "Running on the previous copy."),
        8 => ("Patch file not readable", "Running with an empty patch."),
        9 => ("Changes not saved", "Read-only. Lost at a restart."),
        10 => ("Patch pinned", "Changes are refused."),
        11 => ("Patch file edited by hand", ""),
        12 => ("Stream list full", "Not all streams are listed."),
        13 => ("Device list full", "Not all devices are listed."),
        14 => ("DNS-SD announcement incomplete", ""),
        15 => ("PTP leader changes repeatedly", ""),
        16 => ("Two hosts send as PTP leader", ""),
        17 => ("PTP leader time jumped", ""),
        18 => ("PTP path delay jumped", ""),
        19 => ("Clock role changed remotely", ""),
        20 => ("PTP traffic too high", ""),
        21 => ("PTP step held", "Running on the time before the step."),
        22 => ("PTP leader refused", "Not in the trusted-leader list."),
        23 => ("Source replaced at its address", "Silent."),
        24 => ("Source unit replaced", "Not confirmed as the right unit."),
        25 => ("Duplicate device ID", ""),
        26 => ("NMOS system changed", ""),
        27 => ("NMOS system on another PTP domain", ""),
        28 => ("NMOS heartbeat interval too long", ""),
        29 => ("Address shared by two devices", ""),
        30 => ("Patch exceeds device limits", "Not all of it runs."),
        31 => ("NMOS registration refused", ""),
        32 => ("Audio stops repeatedly", ""),
        33 => ("Source not confirmed", "Possibly another device."),
        34 => ("Channels missing in stream", ""),
        35 => ("Output not present", "Silent."),
        36 => ("Output not opened", "Silent."),
        37 => ("Changes not saved", "Lost at a restart."),
        38 => ("Playing on spare output", ""),
        39 => ("Dante output: address shared", ""),
        40 => ("Dante output: receiver replaced", ""),
        41 => ("Dante output: no audio", ""),
        42 => ("Dante output: source on another clock", ""),
        43 => ("Dante output: duplicate name", ""),
        44 => ("Dante output: file fault", ""),
        45 => ("Dante output: source not confirmed", ""),
        46 => ("Dante outputs removed", ""),
        47 => ("Dante output: two versions", ""),
        48 => ("Dante output: packets lost", ""),
        49 => ("Previous stream still received", ""),
        50 => ("Another PTP program on this computer", ""),
        51 => ("Duplicate device name", ""),
        52 => ("Replaced device is back", ""),
        53 => ("Place taken by another computer", "Silent."),
        54 => ("Joined network: no cable", ""),
        55 => ("Joined network: another clock leads", ""),
        56 => ("Joined network: time not followed", ""),
        _ => return None,
    })
}

/// `text` with a capital, and a full stop.
fn sentence(text: &str) -> String {
    let text = text.trim();
    let mut c = text.chars();
    let Some(first) = c.next() else {
        return String::new();
    };
    let end = if text.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    [&first.to_uppercase().collect::<String>(), c.as_str(), end].concat()
}

/// What the engine says beyond the words of the alert's kind; all of it where it says it in others.
fn beyond(kind: u8, text: &str) -> Option<&str> {
    let words = crate::health::AlertKind::ALL
        .into_iter()
        .find(|k| k.number() == kind)?
        .words();
    let more = text.strip_prefix(words).unwrap_or(text);
    let more = more.trim_start_matches([':', ';', ',', '.']).trim();
    (!more.is_empty()).then_some(more)
}

/// The outputs that subscription `id` plays on, by name.
fn outputs(d: &Device, id: u32) -> String {
    let subs = subscriptions_of(d);
    let Some(s) = subs.iter().find(|s| s.id == id) else {
        return String::new();
    };
    let ports = ports_of(d).0;
    let on = |p: &crate::view::Port| {
        s.map
            .iter()
            .any(|(_, m)| is_output(m) && m.index == p.index)
    };
    let names: Vec<&str> = ports
        .iter()
        .filter(|p| on(p))
        .map(|p| p.name.as_str())
        .collect();
    let mut out = names[..names.len().min(NAMED)].join(", ");
    if names.len() > NAMED {
        out += &format!(" and {} more", names.len() - NAMED);
    }
    out
}

/// Every engine's alerts ([`alert_list`]), as facts.
pub fn alert_facts(devices: &[Device]) -> Vec<AlertFacts> {
    let facts = |alert: AlertItem| {
        let of = devices.iter().find(|d| d.id == alert.engine_key);
        let entry = of.and_then(|d| d.alerts.iter().find(|a| alert_key(d, a) == alert.key));
        let kind = entry.map_or(0, |a| a.kind);
        let (title, detail) = match label(kind) {
            Some((title, comes)) => {
                let more = beyond(kind, &alert.text).map(sentence);
                (title.to_string(), more.unwrap_or_else(|| comes.to_string()))
            }
            // Its sentence is all there is.
            None => (sentence(&alert.text), String::new()),
        };
        let on = match (of, alert.subscription) {
            (Some(d), Some(id)) => outputs(d, id),
            _ => String::new(),
        };
        let place = match on.is_empty() {
            true => alert.engine.clone(),
            false => [&alert.engine, " · ", &on].concat(),
        };
        let source = match alert.subscription {
            Some(_) => ["Source: ", &alert.about].concat(),
            None => String::new(),
        };
        let press = match &alert.opens {
            Target::Value {
                of: ValueOf::Clock { .. },
            } => "Clock",
            _ if alert.subscription.is_some() => "Trace",
            _ => "Details",
        };
        AlertFacts {
            alert,
            title,
            place,
            source,
            detail,
            press,
        }
    };
    alert_list(devices).into_iter().map(facts).collect()
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
