// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The alerts of every engine in one list (page.mjs's `alertList`), after the leader alarms the
//! controller raises itself (`leaderAlerts`), with what each opens.
//!
//! What a controller keeps of an alert itself (the browser's alert book: acknowledged,
//! resolved) is the controller's storage, not a rule, and stays with it; `id` is what it keeps
//! them by.

use anyway_control_face::numbers::time_source;
use anyway_control_face::wire::{AlertEntry, OutputGroupEntry, WireTime};
use serde::Serialize;

use super::clocks::{alarms, ClockOptions, LeaderAlarm};
use super::lock::{Target, ValueOf};
use super::{
    alert_key, display_name, engines, is_output, sort_with, subscriptions_of, Device, OcaPortID,
};
use crate::health::SPARE_NAME;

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
    /// The press that settles what it asks of a person ([`super::replaced`]).
    pub settle: Option<super::replaced::Settle>,
    /// It has a press that has the Speakers play on what the computer uses now.
    pub moves_speakers: Option<MovesTo>,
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
/// lists of it full, 12 and 13; its DNS-SD keys not announced, 14; another with its ID, 25; what
/// its NMOS system says, 26 to 28, and what its registry refuses, 31), its sound (32), its
/// computer's sound outputs (35, 36 and 38) and its Dante output blocks (39 to 48), else the clock.
/// 37 is of the patch file too, and 54 to 56 are of two networks joined.
fn engine_alert_about(kind: u8) -> &'static str {
    match kind {
        k if crate::health::AlertKind::is_number_of_lines(k) => "Dante output blocks",
        7..=11 | 37 => "patch file",
        12..=14 | 25..=28 | 31 => "network",
        32 => "sound",
        35 | 36 | 38 => "sound output",
        54..=56 => "networks",
        _ => "clock",
    }
}

/// Where `a` says that the Speakers are silent: the output the computer uses now, on which a person
/// may have them play (AnywayEngine's MoveSpeakers). Else, where a spare plays, or is gone, and
/// the device it stands in for is back: that one.
fn moves_speakers(d: &Device, a: &AlertEntry) -> Option<MovesTo> {
    let state = match a.kind {
        35 => 2,
        36 => 3,
        38 => return gives_back(d),
        _ => return None,
    };
    let mut groups = d.output_groups.iter();
    let to = groups.find(|g| g.kind == 1 && g.state == state && !g.next_id.is_empty());
    match to {
        Some(g) => Some(MovesTo {
            id: g.next_id.clone(),
            words: format!("Use {}", display_name(&g.next)),
            ops: Vec::new(),
        }),
        None if state == 2 => gives_back(d),
        None => None,
    }
}

/// The routes on a spare's outputs, made on the same ones of the device it stands in for, which
/// is there again with outputs of its own, and nothing routed to them.
fn gives_back(d: &Device) -> Option<MovesTo> {
    let on = |g: &OutputGroupEntry, p: &OcaPortID| {
        is_output(p) && p.index >= g.first && p.index - g.first < g.channels
    };
    let subs = subscriptions_of(d);
    let uses = |g: &OutputGroupEntry| subs.iter().any(|s| s.map.iter().any(|(_, p)| on(g, p)));
    d.output_groups.iter().find_map(|spare| {
        let name = spare.name.strip_suffix(SPARE_NAME)?;
        let mut firsts = d.output_groups.iter().filter(|g| g.name == name);
        let first = firsts.next().filter(|g| g.state < 2 && !uses(g))?;
        if firsts.next().is_some() {
            return None;
        }
        let ops = subs
            .iter()
            .filter(|s| s.map.iter().any(|(_, p)| on(spare, p)));
        let ops = ops.map(|s| {
            let to = |(channel, p): &(u16, OcaPortID)| {
                let at = p.index.wrapping_sub(spare.first);
                let index = match on(spare, p) && at < first.channels {
                    true => first.first + at,
                    false => p.index,
                };
                let direction = p.direction as u8;
                (*channel, PortJson { direction, index })
            };
            SetsMap {
                method: "SetEndpointChannelMap",
                args: (s.id, s.map.iter().map(to).collect()),
            }
        });
        let ops: Vec<SetsMap> = ops.collect();
        (!ops.is_empty()).then(|| MovesTo {
            id: String::new(),
            words: "Use the first one".to_string(),
            ops,
        })
    })
}

/// An output the Speakers may be sent to, and the press's words, which name it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MovesTo {
    pub id: String,
    pub words: String,
    /// Else the calls that make it so, as the page's plans are.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ops: Vec<SetsMap>,
}

/// SetEndpointChannelMap, as the page calls it: a subscription, and its map.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SetsMap {
    pub method: &'static str,
    pub args: (u32, Vec<(u16, PortJson)>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PortJson {
    pub direction: u8,
    pub index: u16,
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
                settle: super::replaced::settle_alert(d, a),
                moves_speakers: moves_speakers(d, a),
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
                settle: None,
                moves_speakers: None,
            }
        })
        .collect()
}

/// Every alert a controller lists: the leader alarms raised (settled by `o`), then every
/// reachable engine's (page.mjs `buildView`'s alerts).
pub fn alerts(devices: &[Device], o: &ClockOptions) -> Vec<AlertItem> {
    let mut out = leader_alerts(&alarms(devices, o).1.raised);
    out.append(&mut alert_list(devices));
    out
}

pub mod facts;
#[cfg(test)]
mod tests;
