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
use crate::health::{AlertKind, ROUTE_AGAIN, SAME_DEVICE};

/// Flag 1 of a subscription's state: unit replaced.
const UNIT_REPLACED: u16 = 1;

/// A press that settles it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Settle {
    /// The button.
    pub words: &'static str,
    /// The stream name the subscription is pointed at: the one the person saw, also when another
    /// has come to the address since.
    pub name: String,
    /// What stands beside the button, so that a person sees what they accept; "" for nothing.
    pub says: String,
}

/// The engine's alert that asks for a person's word about subscription `id` of `d`.
fn asks(d: &Device, id: u32) -> Option<&AlertEntry> {
    let taken = AlertKind::AddressTaken.number();
    d.alerts.iter().find(|a| {
        a.endpoint == id
            && (a.kind == AlertKind::UnitReplaced.number()
                || a.kind == taken
                    && (a.text.ends_with(ROUTE_AGAIN) || a.text.ends_with(SAME_DEVICE)))
    })
}

/// What settles subscription `id` of `d`; none when the engine asks for nothing, or is out of
/// reach.
pub fn settle(d: &Device, id: u32) -> Option<Settle> {
    if !d.reachable {
        return None;
    }
    let sub = subscriptions_of(d).into_iter().find(|s| s.id == id)?;
    let own = |words| Settle {
        words,
        name: sub.name.clone(),
        says: String::new(),
    };
    let replaced = |s: &super::StateEntry| s.endpoint == id && s.flags & UNIT_REPLACED != 0;
    if d.states.iter().any(replaced) {
        return Some(own("Accept this unit"));
    }
    let a = asks(d, id).filter(|a| a.kind == AlertKind::AddressTaken.number())?;
    if a.text.ends_with(ROUTE_AGAIN) {
        return Some(own("Play it"));
    }
    // The other name, from the engine's own list of the streams it sees at the subscription's
    // address, never cut out of the sentence; and the sentence must name it, or the list and
    // the alert are of two moments.
    let mut others = d.streams_seen.iter().filter(|s| {
        s.name != sub.name && (sub.destination.is_empty() || s.destination == sub.destination)
    });
    let named = |name: &str| {
        let said = format!("its address is now used by {name}");
        a.text.contains(&format!("{said}.")) || a.text.contains(&format!("{said},"))
    };
    let name = if sub.destination.is_empty() {
        &others.find(|s| named(&s.name))?.name
    } else {
        let one = &others.next()?.name;
        if others.any(|s| s.name != *one) || !named(one) {
            return None;
        }
        one
    };
    Some(Settle {
        words: "It's the same device: play it",
        name: name.clone(),
        says: format!("{} now uses this address.", display_name(name)),
    })
}

/// The engine's own sentence about it, "" when it raises none.
pub fn asked_text(d: &Device, id: u32) -> &str {
    asks(d, id).map_or("", |a| a.text.as_str())
}

/// [`settle`] on the alert that asks, none on any other.
pub fn settle_alert(d: &Device, a: &AlertEntry) -> Option<Settle> {
    let asked = asks(d, a.endpoint)?;
    if asked.seq != a.seq {
        return None;
    }
    settle(d, a.endpoint)
}
