// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The alerts of every engine in one list (page.mjs's `alertList`), with what each opens.
//!
//! What a controller keeps of an alert itself (the browser's alert book: acknowledged,
//! resolved) is the controller's storage, not a rule, and stays with it; `id` is what it keeps
//! them by.

use anyway_control_face::numbers::time_source;
use anyway_control_face::wire::{AlertEntry, WireTime};
use serde::Serialize;

use super::lock::{Target, ValueOf};
use super::{alert_key, display_name, sort_with, Device};

/// One alert of one engine. `level` is "fail", "warn" or "info".
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertItem {
    pub seq: u64,
    /// The controller's key of it: `{device id}#{seq}` ([`alert_key`]).
    pub key: String,
    /// What a controller keeps of it (acknowledged, resolved) by: the engine's device ID (its
    /// address when not read), the alert's number and when it was raised (an engine that
    /// restarts numbers them again): `{engine id}#{seq}#{since ms}`.
    pub id: String,
    /// The engine's device ID as 32 hex digits, else its address ([`Device::id`]).
    pub engine_id: String,
    /// The engine's [`Device::id`].
    pub engine_key: String,
    /// The engine's name as shown.
    pub engine: String,
    /// Kept by the engine (every controller agrees: [`Device::acknowledged`]), else by the
    /// controller's own book.
    pub engine_keeps: bool,
    /// Acknowledged on the engine, as the text it says now.
    pub acked: bool,
    pub level: String,
    pub text: String,
    /// When it was raised, ms since 1970; 0 when not known.
    pub since_ms: u64,
    /// What it is about: its subscription's name, else "patch file", "network" or "clock".
    pub about: String,
    /// The subscription it is about, when it is about one.
    pub subscription: Option<u32>,
    /// What a tap on it opens: the alert itself.
    pub opens: Target,
}

/// page.mjs `TAI_UTC_S`: TAI is ahead of UTC by 37 s.
const TAI_UTC_S: u64 = 37;

/// A time as ms since 1970 (page.mjs `readTime`): 0 when negative or not set; a PTP time (TAI)
/// moved to UTC.
pub fn time_ms(t: &WireTime) -> u64 {
    if t.negative || t.source == time_source::NOT_SET {
        return 0;
    }
    let s = if t.source == time_source::PTP_TAI {
        t.seconds.saturating_sub(TAI_UTC_S)
    } else {
        t.seconds
    };
    if s == 0 {
        return 0;
    }
    s.saturating_mul(1000)
        .saturating_add(u64::from(t.nanoseconds / 1_000_000))
}

/// The engine's device ID, else its address (page.mjs `engineId`).
pub fn engine_id(d: &Device) -> String {
    match &d.info {
        Some(i) if i.aid != [0; 16] => crate::ident::hex(&i.aid),
        _ => d.id.clone(),
    }
}

/// What an alert of the engine itself (endpoint 0) is about (page.mjs `engineAlertAbout`,
/// `PATCH_FILE_ALERTS` and `NETWORK_ALERTS`): its patch file (kinds 7 to 11), the network (its
/// lists of it full, 12 and 13; its DNS-SD keys not announced, 14), else the clock.
fn engine_alert_about(kind: u8) -> &'static str {
    match kind {
        7..=11 => "patch file",
        12..=14 => "network",
        _ => "clock",
    }
}

/// An alert's level in one word (page.mjs `alertList`): 2 fail, 0 info, any other warn.
fn level_word(level: u8) -> &'static str {
    match level {
        2 => "fail",
        0 => "info",
        _ => "warn",
    }
}

fn rank(level: &str) -> u8 {
    match level {
        "fail" => 2,
        "warn" => 1,
        _ => 0,
    }
}

/// One engine's alerts, in its order (none when it is out of reach).
fn alerts_of_device(d: &Device) -> Vec<AlertItem> {
    if !d.reachable {
        return Vec::new();
    }
    let eid = engine_id(d);
    let keeps = d.acknowledged.is_some();
    let acked = d.acknowledged.as_deref().unwrap_or(&[]);
    d.alerts
        .iter()
        .map(|a: &AlertEntry| {
            let since = time_ms(&a.since);
            let key = alert_key(d, a);
            let subscription = (a.endpoint != 0).then_some(a.endpoint);
            // About a subscription: its state's name (page.mjs reads `states`), "(no name)"
            // when blank or not read.
            let about = match subscription {
                Some(id) => display_name(
                    d.states
                        .iter()
                        .find(|s| s.endpoint == id)
                        .map(|s| s.name.as_str())
                        .unwrap_or(""),
                ),
                None => engine_alert_about(a.kind).to_string(),
            };
            AlertItem {
                seq: a.seq,
                id: format!("{eid}#{}#{since}", a.seq),
                engine_id: eid.clone(),
                engine_key: d.id.clone(),
                engine: d.shown_name(),
                engine_keeps: keeps,
                acked: keeps && acked.iter().any(|(s, t)| *s == a.seq && *t == a.text),
                level: level_word(a.level).to_string(),
                text: a.text.clone(),
                since_ms: since,
                about,
                subscription,
                opens: Target::Value {
                    of: ValueOf::Alert {
                        device: d.id.clone(),
                        id: key.clone(),
                        subscription,
                        send: None,
                    },
                },
                key,
            }
        })
        .collect()
}

/// The alerts of every reachable engine, fail first, then newest (page.mjs `alertList`).
pub fn alert_list(devices: &[Device]) -> Vec<AlertItem> {
    let mut out: Vec<AlertItem> = devices.iter().flat_map(alerts_of_device).collect();
    sort_with(&mut out, |a, b| {
        rank(&b.level)
            .cmp(&rank(&a.level))
            .then_with(|| b.since_ms.cmp(&a.since_ms))
    });
    out
}

#[cfg(test)]
mod tests;
