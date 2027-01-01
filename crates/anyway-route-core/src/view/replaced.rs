// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A subscription whose device the engine is not sure of, and what a person can do about it with
//! one press:
//!
//! - it plays another unit than the one it is known by (alert 24, flag 1 of its state), or it is
//!   silent because which device sends at its address cannot be told (alert 23, ending with
//!   [`ROUTE_AGAIN`]): it is pointed at its own stream again;
//! - its stream is gone and one other name is announced at its address, perhaps its own device's
//!   new one (alert 23, ending with [`SAME_DEVICE`]): it is pointed at that name.
//!
//! Both are SetEndpointAdaptationData with a stream's name and no description. The subscription
//! keeps its ID and its outputs: no route is lost.
//!
//! - it plays, perhaps another device that has its own's address (alert 33): a person changes over
//!   to its own (its description, as sent from where that is found) or says that it is right (its
//!   name alone). The same where alert 24 ends with [`ALSO_SENDING`]: the one a person accepted and
//!   the one announced both send.

use serde::Serialize;

use super::{display_name, subscriptions_of, AlertEntry, Device};
use crate::health::{
    AlertKind, ALSO_SENDING, FOUND_AT, ROUTE_AGAIN, SAME_BY_ID, SAME_BY_SESSION, SAME_DEVICE,
};

/// Flag 1 of a subscription's state: unit replaced.
const UNIT_REPLACED: u16 = 1;

/// A press that settles it. It settles what the person read or nothing: a controller asks
/// [`settle`] again when the press takes its turn, and goes on only with the same answer, whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Settle {
    /// The button.
    pub words: &'static str,
    /// The stream name the subscription is pointed at.
    pub name: String,
    /// The description sent with the name; "" for none.
    pub description: String,
    /// A second button, which sends the name alone: what plays is right. "" for none.
    pub right: &'static str,
    /// What stands beside the button, so that a person sees what they accept; "" for nothing.
    pub says: String,
    /// The stream and address its endpoint names now ("" when it names none): read apart from its
    /// state and from the alert, so that one of the three changing is enough to stop the press.
    pub entry: String,
    /// The engine's sentence this answers: it names the unit, its address and its session.
    pub asked: String,
}

/// The engine's alert that asks for a person's word about subscription `id` of `d`.
fn asks(d: &Device, id: u32) -> Option<&AlertEntry> {
    let replaced = d
        .states
        .iter()
        .any(|s| s.endpoint == id && s.flags & UNIT_REPLACED != 0);
    let of = |kind: AlertKind| {
        d.alerts
            .iter()
            .find(move |a| a.endpoint == id && a.kind == kind.number())
    };
    // What plays another unit goes by that alert alone, whatever else is said of it.
    let of_playing = of(AlertKind::UnitReplaced).or_else(|| of(AlertKind::MayBeAnother));
    of_playing.or_else(|| {
        of(AlertKind::AddressTaken).filter(|a| {
            !replaced && (a.text.ends_with(ROUTE_AGAIN) || a.text.ends_with(SAME_DEVICE))
        })
    })
}

/// What settles subscription `id` of `d`; none when the engine asks for nothing, has not said
/// what it asks, or is out of reach.
pub fn settle(d: &Device, id: u32) -> Option<Settle> {
    if !d.reachable {
        return None;
    }
    let sub = subscriptions_of(d).into_iter().find(|s| s.id == id)?;
    let a = asks(d, id)?;
    let entry = super::parse_adaptation(&sub.adaptation)
        .map(|x| format!("{} at {}", x.name, x.destination))
        .unwrap_or_default();
    let press = |words, name: &str, says| Settle {
        words,
        name: name.to_string(),
        description: String::new(),
        right: "",
        says,
        entry: entry.clone(),
        asked: a.text.clone(),
    };
    if a.kind == AlertKind::UnitReplaced.number() {
        let replaced = |s: &super::StateEntry| s.endpoint == id && s.flags & UNIT_REPLACED != 0;
        let up = d.states.iter().any(replaced);
        if !up {
            return None;
        }
        let other = a.text.rsplit_once(ALSO_SENDING);
        let other = other.and_then(|(_, at)| at.parse::<std::net::Ipv4Addr>().ok());
        let over = other.and_then(|to| {
            Some(Settle {
                description: sent_from(&sub.adaptation, to)?,
                right: "It is right",
                ..press("Change over", &sub.name, format!("to the one at {to}"))
            })
        });
        return over.or_else(|| Some(press("Accept this unit", &sub.name, String::new())));
    }
    if a.kind == AlertKind::MayBeAnother.number() {
        let to: std::net::Ipv4Addr = a.text.rsplit_once(FOUND_AT)?.1.parse().ok()?;
        return Some(Settle {
            description: sent_from(&sub.adaptation, to)?,
            right: "It is right",
            ..press("Change over", &sub.name, format!("to its device at {to}"))
        });
    }
    if a.text.ends_with(ROUTE_AGAIN) {
        return Some(press("Play it", &sub.name, String::new()));
    }
    // The other name, from the engine's own list of the streams it sees at the subscription's
    // address, never cut out of the sentence; and the sentence must end with it, whole, or the
    // list and the alert are of two moments. An address that is not known tells nothing.
    if sub.destination.is_empty() {
        return None;
    }
    let mut others = d
        .streams_seen
        .iter()
        .filter(|s| s.name != sub.name && s.destination == sub.destination);
    let name = &others.next()?.name;
    if others.any(|s| s.name != *name) {
        return None;
    }
    let told = ["", SAME_BY_ID, SAME_BY_SESSION].iter().any(|how| {
        a.text.ends_with(&format!(
            "{} is gone; its address is now used by {name}{how}. {SAME_DEVICE}",
            sub.name
        ))
    });
    told.then(|| {
        press(
            "It's the same device: play it",
            name,
            format!("{} now uses this address.", display_name(name)),
        )
    })
}

/// The description in a receiver's adaptation data, as sent from `to`: its origin, and the source
/// filter where it has one.
fn sent_from(adaptation: &[u8], to: std::net::Ipv4Addr) -> Option<String> {
    let text = std::str::from_utf8(adaptation).ok()?;
    let sdp = text.get(text.find("\nv=0")? + 1..)?;
    let mut out = String::new();
    for line in sdp.lines() {
        let sender = line.starts_with("o=") || line.starts_with("a=source-filter:");
        match line.rsplit_once(' ').filter(|_| sender) {
            Some((before, _)) => out.push_str(&format!("{before} {to}\r\n")),
            None => out.push_str(&format!("{line}\r\n")),
        }
    }
    Some(out)
}

/// The engine's own sentence about it, "" when it raises none.
pub fn asked_text(d: &Device, id: u32) -> &str {
    asks(d, id).map_or("", |a| a.text.as_str())
}

/// [`settle`] on the alert that asks, none on any other.
pub fn settle_alert(d: &Device, a: &AlertEntry) -> Option<Settle> {
    let asked = asks(d, a.endpoint)?;
    // The alert stands beside no reason, as the device page's line does: no button then.
    if asked.seq != a.seq || !super::device_page::why_not(d).is_empty() {
        return None;
    }
    settle(d, a.endpoint)
}
