// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The alerts of every engine in one list (page.mjs's `alertList`), after the leader alarms the
//! controller raises itself (`leaderAlerts`), with what each opens.
//!
//! What a controller keeps of an alert itself (the browser's alert book: acknowledged,
//! resolved) is the controller's storage, not a rule, and stays with it; `id` is what it keeps
//! them by.

use anyway_control_face::numbers::time_source;
use anyway_control_face::wire::{AlertEntry, WireTime};
use serde::Serialize;

use super::clocks::{alarms, ClockOptions, LeaderAlarm};
use super::lock::{Target, ValueOf};
use super::sorted::SortedMap;
use super::{alert_key, display_name, engines, sort_with, Device};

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
    /// When it was raised, ms since 1970; 0 when not known (`since`, as the alert book keeps it).
    #[serde(rename = "since")]
    pub since_ms: u64,
    /// What it is about: its subscription's name, else "patch file", "network" or "clock".
    pub about: String,
    /// The subscription it is about, when it is about one.
    pub subscription: Option<u32>,
    /// What a tap on it opens: the trace of the subscription it is about, the clock's view for
    /// an alert about a clock, else the alert itself.
    pub opens: Target,
    /// A button that points its subscription at its stream again, in words; "" for none
    /// ([`super::replaced::alert_accept`]).
    pub accept: &'static str,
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

/// The engine's device ID, else its address, also where another states that ID too
/// (page.mjs `engineId`).
pub fn engine_id(d: &Device) -> String {
    match &d.info {
        Some(i) if !d.twin && i.aid != [0; 16] => crate::ident::hex(&i.aid),
        _ => d.id.clone(),
    }
}

/// What an alert of the engine itself (endpoint 0) is about (page.mjs `engineAlertAbout`,
/// `PATCH_FILE_ALERTS` and `NETWORK_ALERTS`): its patch file (kinds 7 to 11), the network (its
/// lists of it full, 12 and 13; its DNS-SD keys not announced, 14; another with its ID, 25), else the clock.
fn engine_alert_about(kind: u8) -> &'static str {
    match kind {
        7..=11 => "patch file",
        12..=14 | 25 => "network",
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
            // About a subscription: its trace; about the clock: the clock's view.
            let of = if subscription.is_none() && about == "clock" {
                ValueOf::Clock {
                    device: d.id.clone(),
                }
            } else {
                ValueOf::Alert {
                    device: d.id.clone(),
                    id: key.clone(),
                    subscription,
                    send: None,
                }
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
                accept: super::replaced::alert_accept(d, a),
                subscription,
                opens: Target::Value { of },
                key,
            }
        })
        .collect()
}

/// The alerts of every reachable engine, fail first, then newest, then in the engines' name
/// order (page.mjs `alertList`, which read the engines by name).
pub fn alert_list(devices: &[Device]) -> Vec<AlertItem> {
    let mut out: Vec<AlertItem> = engines(devices)
        .into_iter()
        .flat_map(alerts_of_device)
        .collect();
    sort_with(&mut out, |a, b| {
        rank(&b.level)
            .cmp(&rank(&a.level))
            .then_with(|| b.since_ms.cmp(&a.since_ms))
    });
    out
}

/// The leader alarms raised, as alerts the controller raises itself (engine "Clocks", kept by
/// its own book), each since it was first seen and opening its clock (page.mjs `leaderAlerts`).
pub fn leader_alerts(raised: &[(LeaderAlarm, u64)]) -> Vec<AlertItem> {
    raised
        .iter()
        .map(|(a, since)| {
            let id = a.id();
            AlertItem {
                seq: 0,
                key: id.clone(),
                id,
                engine_id: "clocks".into(),
                engine_key: String::new(),
                engine: "Clocks".into(),
                engine_keeps: false,
                acked: false,
                level: "fail".into(),
                text: a.text.clone(),
                since_ms: *since,
                about: format!("domain {}", a.domain),
                subscription: None,
                opens: Target::Value {
                    of: ValueOf::Clock {
                        device: a.clock.clone(),
                    },
                },
                accept: "",
            }
        })
        .collect()
}

/// The engine ID of the alerts about sends that a controller raises itself ([`shared_address`]).
pub const SENDS_ID: &str = "sends";

/// Several engines that send to one address at once, as alerts the controller raises itself:
/// a receiver of that address gets their packets mixed up. Engines that state one device ID may
/// be one engine at two addresses: they are said only when the network's announcements show two
/// senders.
pub fn shared_address(devices: &[Device]) -> Vec<AlertItem> {
    let list = engines(devices);
    let mut at: SortedMap<String, Vec<&Device>> = SortedMap::new();
    for d in list.iter().filter(|d| d.reachable) {
        for s in super::sends_of(d) {
            let to = at.or_default(s.destination.clone());
            if !s.destination.is_empty() && s.fine != Some(0) && !to.iter().any(|x| x.id == d.id) {
                to.push(d);
            }
        }
    }
    // The senders announced at an address: each announces from its own address or session.
    let announced = |to: &str| {
        let mut out: Vec<(&str, u64)> = Vec::new();
        for s in list.iter().flat_map(|d| &d.streams_seen) {
            let from = (s.origin.as_str(), s.session_id);
            if s.destination == to && !out.contains(&from) {
                out.push(from);
            }
        }
        out.len()
    };
    let aid = |d: &Device| d.info.as_ref().map(|i| i.aid).filter(|a| *a != [0; 16]);
    at.into_iter()
        .filter(|(to, ds)| {
            let known: Vec<_> = ds.iter().filter_map(|d| aid(d)).collect();
            let one_id = known.iter().enumerate().any(|(i, a)| known[..i].contains(a));
            ds.len() > 1 && (!one_id || announced(to) > 1)
        })
        .map(|(to, ds)| {
            let names: Vec<String> = ds.iter().map(|d| d.shown_name()).collect();
            let key = format!("{SENDS_ID}:{to}");
            AlertItem {
                seq: 0,
                key: key.clone(),
                id: key.clone(),
                engine_id: SENDS_ID.into(),
                engine_key: String::new(),
                engine: "Sends".into(),
                engine_keeps: false,
                acked: false,
                level: "fail".into(),
                text: format!(
                    "{} send to the same address; receivers get both mixed up. Give one of them a new address.",
                    super::same_id::and_list(&names)
                ),
                since_ms: 0,
                about: to,
                subscription: None,
                opens: Target::DeviceName {
                    device: ds[ds.len() - 1].id.clone(),
                },
                accept: "",
            }
        })
        .collect()
}

/// Every alert a controller lists: the leader alarms raised (settled by `o`), the addresses
/// several engines send to, then every reachable engine's (page.mjs `buildView`'s alerts).
pub fn alerts(devices: &[Device], o: &ClockOptions) -> Vec<AlertItem> {
    let mut out = leader_alerts(&alarms(devices, o).1.raised);
    out.append(&mut shared_address(devices));
    out.append(&mut alert_list(devices));
    out
}

#[cfg(test)]
mod tests;
