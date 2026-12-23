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

use serde::Serialize;

use super::{display_name, subscriptions_of, AlertEntry, Device};
use crate::health::{AlertKind, ROUTE_AGAIN, SAME_BY_ID, SAME_BY_SESSION, SAME_DEVICE};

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
    of(AlertKind::UnitReplaced).or_else(|| {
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
        says,
        entry: entry.clone(),
        asked: a.text.clone(),
    };
    if a.kind == AlertKind::UnitReplaced.number() {
        let replaced = |s: &super::StateEntry| s.endpoint == id && s.flags & UNIT_REPLACED != 0;
        let up = d.states.iter().any(replaced);
        return up.then(|| press("Accept this unit", &sub.name, String::new()));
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
