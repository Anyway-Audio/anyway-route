// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! A subscription whose device the engine is not sure of, and a person's word for it: it plays
//! another unit than the one it is known by (alert 24, flag 1 of its state), or it is silent
//! because which device sends at its address cannot be told (alert 23). The subscription is
//! then pointed at its stream again (SetEndpointAdaptationData with its own stream name): the
//! engine plays it, and knows it by the unit it plays. No route changes.

use super::{AlertEntry, Device};
use crate::health::{AlertKind, ROUTE_AGAIN};

/// Flag 1 of a subscription's state: unit replaced.
const UNIT_REPLACED: u16 = 1;

/// The engine's alert that asks for a person's word about subscription `id` of `d`.
fn asks(d: &Device, id: u32) -> Option<&AlertEntry> {
    d.alerts.iter().find(|a| {
        a.endpoint == id
            && (a.kind == AlertKind::UnitReplaced.number()
                || a.kind == AlertKind::AddressTaken.number() && a.text.ends_with(ROUTE_AGAIN))
    })
}

/// The words of the button that points subscription `id` of `d` at its stream again; "" when
/// the engine asks for no such thing, or is out of reach.
pub fn accept_words(d: &Device, id: u32) -> &'static str {
    let replaced = |s: &super::StateEntry| s.endpoint == id && s.flags & UNIT_REPLACED != 0;
    if !d.reachable {
        ""
    } else if d.states.iter().any(replaced) {
        "Accept this unit"
    } else if asks(d, id).is_some_and(|a| a.kind == AlertKind::AddressTaken.number()) {
        "Play it"
    } else {
        ""
    }
}

/// The engine's own sentence about it, "" when it raises none.
pub fn asked_text(d: &Device, id: u32) -> &str {
    asks(d, id).map_or("", |a| a.text.as_str())
}

/// The button on alert `a` itself: [`accept_words`] on the alert that asks, "" on any other.
pub fn alert_accept(d: &Device, a: &AlertEntry) -> &'static str {
    match asks(d, a.endpoint) {
        Some(asked) if asked.seq == a.seq => accept_words(d, a.endpoint),
        _ => "",
    }
}
