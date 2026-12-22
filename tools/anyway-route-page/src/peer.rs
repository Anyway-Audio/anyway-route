// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The page's peer snapshot (page.mjs `peerSnapshot`, JSON) as the core's [`Device`].
//!
//! The transport object's values come as anyway-control-web writes them (PascalCase members,
//! enums as numbers, blobs as byte arrays); the AnywayDevice and AnywayEngine entries as
//! page.mjs's readers give them (`readState`, `readSendState`, ...). A member left out, or
//! `null`, is not read yet; a member the core does not read is left at its default. A u64 may
//! come as a number or, past 2^53, as text.

use anyway_control_device::model::{
    OcaIODirection, OcaMediaStreamEndpoint, OcaMediaStreamEndpointState,
    OcaMediaStreamEndpointStatus, OcaPort, OcaPortID,
};
use anyway_control_face::wire::{
    AlertEntry, ClockEntry, DeviceClockEntry, DeviceInfoEntry, DeviceStateEntry, FoundDeviceEntry,
    HealthEntry, LinkHealthEntry, SendStateEntry, StateEntry, StreamSeenEntry,
};
use anyway_route_core::view::status::{CounterEntry, CounterRead};
use anyway_route_core::view::{new_subscription, Device};
use serde::de::{DeserializeOwned, Deserializer};
use serde::Deserialize;
use serde_json::Value;

// Each member is read leniently: a value of the wrong shape is its default (a number 0, a
// text "", a list without the entries it cannot read, an object left out), never an error for
// the whole peer, as the page's own functions read them.

/// A whole number from a JSON number or its text (a u64 past 2^53 comes as text); else 0.
fn num<'de, D: Deserializer<'de>, T: TryFrom<u64> + Default>(d: D) -> Result<T, D::Error> {
    let n = match Value::deserialize(d)? {
        Value::Number(n) => n.as_u64().or_else(|| {
            n.as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0)
                .map(|f| f as u64)
        }),
        Value::String(s) => s.parse().ok(),
        _ => None,
    };
    Ok(n.and_then(|n| T::try_from(n).ok()).unwrap_or_default())
}

fn real<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    Ok(Value::deserialize(d)?.as_f64().unwrap_or(0.0) as f32)
}

fn text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => s,
        _ => String::new(),
    })
}

fn flag<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(d)?.as_bool().unwrap_or(false))
}

/// A device ID as 32 hex digits (`readAid`); anything else is zero.
fn aid<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 16], D::Error> {
    let v = Value::deserialize(d)?;
    let s = v.as_str().unwrap_or_default();
    let mut out = [0u8; 16];
    if s.len() == 32 && s.is_ascii() {
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap_or(0);
        }
    }
    Ok(out)
}

/// The entries of a list that can be read.
fn entries<T: DeserializeOwned>(v: Value) -> Option<Vec<T>> {
    match v {
        Value::Array(a) => Some(
            a.into_iter()
                .filter_map(|x| T::deserialize(x).ok())
                .collect(),
        ),
        _ => None,
    }
}

fn list<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    Ok(entries(Value::deserialize(d)?).unwrap_or_default())
}

/// A list read (`None`: not read yet, or not a list).
fn opt_list<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    d: D,
) -> Result<Option<Vec<T>>, D::Error> {
    Ok(entries(Value::deserialize(d)?))
}

/// A value read (`None`: not read yet, or not of its shape).
fn opt<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    Ok(T::deserialize(Value::deserialize(d)?).ok())
}

/// A value, its default when not of its shape.
fn any<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(T::deserialize(Value::deserialize(d)?).unwrap_or_default())
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PortId {
    #[serde(rename = "Direction", deserialize_with = "num")]
    direction: u8,
    #[serde(rename = "Index", deserialize_with = "num")]
    index: u16,
}

impl PortId {
    fn model(&self) -> Option<OcaPortID> {
        Some(OcaPortID {
            direction: OcaIODirection::try_from(self.direction).ok()?,
            index: self.index,
        })
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Port {
    #[serde(rename = "Owner", deserialize_with = "num")]
    owner: u32,
    #[serde(rename = "ID", deserialize_with = "opt")]
    id: Option<PortId>,
    #[serde(rename = "Role", deserialize_with = "text")]
    role: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Endpoint {
    #[serde(rename = "IDInternal", deserialize_with = "num")]
    id_internal: u32,
    #[serde(rename = "Direction", deserialize_with = "num")]
    direction: u8,
    #[serde(rename = "UserLabel", deserialize_with = "text")]
    user_label: String,
    #[serde(rename = "ChannelMap", deserialize_with = "list")]
    channel_map: Vec<(u16, PortId)>,
    #[serde(rename = "AdaptationData", deserialize_with = "list")]
    adaptation_data: Vec<u8>,
    #[serde(rename = "RedundantSetID", deserialize_with = "num")]
    redundant_set_id: u16,
}

impl Endpoint {
    fn model(self) -> Option<OcaMediaStreamEndpoint> {
        let map = self
            .channel_map
            .iter()
            .filter_map(|(ch, p)| Some((*ch, p.model()?)))
            .collect();
        let mut e = new_subscription("", map, self.redundant_set_id);
        e.id_internal = self.id_internal;
        e.direction = OcaIODirection::try_from(self.direction).ok()?;
        e.user_label = self.user_label;
        e.adaptation_data = self.adaptation_data;
        Some(e)
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct EndpointStatus {
    #[serde(rename = "State", deserialize_with = "num")]
    state: u8,
    #[serde(rename = "ErrorCode", deserialize_with = "num")]
    error_code: u16,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Info {
    #[serde(deserialize_with = "aid")]
    aid: [u8; 16],
    #[serde(deserialize_with = "num")]
    caps: u32,
    #[serde(deserialize_with = "num")]
    state: u32,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct State {
    #[serde(deserialize_with = "num")]
    id: u32,
    #[serde(deserialize_with = "num")]
    fine: u8,
    #[serde(deserialize_with = "num")]
    flags: u16,
    #[serde(deserialize_with = "text")]
    name: String,
    #[serde(deserialize_with = "text")]
    identity: String,
    #[serde(deserialize_with = "num")]
    last_heard: u64,
    #[serde(deserialize_with = "real")]
    delay: f32,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct SendState {
    #[serde(deserialize_with = "num")]
    id: u32,
    #[serde(deserialize_with = "num")]
    fine: u8,
    #[serde(deserialize_with = "num")]
    flags: u16,
    #[serde(deserialize_with = "text")]
    name: String,
    #[serde(deserialize_with = "text")]
    uid: String,
    #[serde(deserialize_with = "text")]
    destination: String,
    #[serde(deserialize_with = "num")]
    sent: u64,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Seen {
    #[serde(deserialize_with = "text")]
    name: String,
    #[serde(deserialize_with = "text")]
    origin: String,
    #[serde(deserialize_with = "num")]
    session_id: u64,
    #[serde(deserialize_with = "text")]
    host: String,
    #[serde(deserialize_with = "text")]
    destination: String,
    #[serde(deserialize_with = "num")]
    channels: u16,
    #[serde(deserialize_with = "text")]
    encoding: String,
    #[serde(deserialize_with = "num")]
    sample_rate: u32,
    #[serde(deserialize_with = "num")]
    packet_time: u32,
    #[serde(deserialize_with = "flag")]
    own: bool,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Found {
    #[serde(deserialize_with = "text")]
    name: String,
    #[serde(deserialize_with = "text")]
    ws_url: String,
    #[serde(deserialize_with = "text")]
    address: String,
    #[serde(deserialize_with = "aid")]
    aid: [u8; 16],
    #[serde(deserialize_with = "num")]
    caps: u32,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Alert {
    #[serde(deserialize_with = "num")]
    seq: u64,
    #[serde(deserialize_with = "num")]
    kind: u8,
    #[serde(deserialize_with = "num")]
    level: u8,
    #[serde(deserialize_with = "num")]
    id: u32,
    #[serde(deserialize_with = "text")]
    text: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Link {
    #[serde(deserialize_with = "num")]
    id: u32,
    #[serde(deserialize_with = "num")]
    grade: u8,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Health {
    #[serde(deserialize_with = "list")]
    links: Vec<Link>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ClockSettings {
    #[serde(deserialize_with = "num")]
    priority1: u8,
    #[serde(deserialize_with = "num")]
    priority2: u8,
    #[serde(deserialize_with = "flag")]
    never_lead: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Clock {
    #[serde(deserialize_with = "num")]
    domain: u8,
    #[serde(deserialize_with = "num")]
    role: u8,
    #[serde(deserialize_with = "flag")]
    locked: bool,
    #[serde(deserialize_with = "any")]
    settings: ClockSettings,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DeviceState {
    #[serde(deserialize_with = "num")]
    code: u16,
    #[serde(deserialize_with = "text")]
    text: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct CounterReadIn {
    #[serde(deserialize_with = "num")]
    at: u64,
    #[serde(deserialize_with = "list")]
    entries: Vec<CounterIn>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct CounterIn {
    #[serde(deserialize_with = "num")]
    id: u32,
    #[serde(deserialize_with = "num")]
    lost: u64,
    #[serde(deserialize_with = "num")]
    late: u64,
    #[serde(deserialize_with = "num")]
    gaps: u64,
    #[serde(deserialize_with = "num")]
    resyncs: u64,
}

impl CounterIn {
    fn model(self) -> CounterEntry {
        CounterEntry {
            id: self.id,
            lost: self.lost,
            late: self.late,
            gaps: self.gaps,
            resyncs: self.resyncs,
        }
    }
}

/// The snapshot page.mjs's `peerSnapshot` writes.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Snapshot {
    #[serde(deserialize_with = "text")]
    id: String,
    #[serde(deserialize_with = "flag")]
    reachable: bool,
    #[serde(deserialize_with = "opt")]
    engine: Option<bool>,
    #[serde(deserialize_with = "text")]
    name: String,
    #[serde(deserialize_with = "text")]
    found_name: String,
    #[serde(deserialize_with = "opt")]
    role: Option<String>,
    #[serde(deserialize_with = "opt_list")]
    ports: Option<Vec<Port>>,
    #[serde(deserialize_with = "opt_list")]
    endpoints: Option<Vec<Endpoint>>,
    #[serde(deserialize_with = "flag")]
    endpoints_stale: bool,
    #[serde(deserialize_with = "list")]
    statuses: Vec<(u32, EndpointStatus)>,
    #[serde(deserialize_with = "opt")]
    device_info: Option<Info>,
    #[serde(deserialize_with = "list")]
    states: Vec<State>,
    #[serde(deserialize_with = "list")]
    send_states: Vec<SendState>,
    #[serde(deserialize_with = "list")]
    streams_seen: Vec<Seen>,
    #[serde(deserialize_with = "list")]
    devices_found: Vec<Found>,
    #[serde(deserialize_with = "list")]
    alerts: Vec<Alert>,
    #[serde(deserialize_with = "opt")]
    health: Option<Health>,
    #[serde(deserialize_with = "opt")]
    clock: Option<Clock>,
    #[serde(deserialize_with = "list")]
    device_states: Vec<DeviceState>,
    #[serde(deserialize_with = "list")]
    counter_reads: Vec<CounterReadIn>,
}

impl Snapshot {
    fn model(self) -> Device {
        Device {
            id: self.id,
            reachable: self.reachable,
            engine: self.engine,
            name: self.name,
            found_name: self.found_name,
            role: self.role,
            info: self.device_info.map(|i| DeviceInfoEntry {
                aid: i.aid,
                caps: i.caps,
                state: i.state,
                ..DeviceInfoEntry::default()
            }),
            ports: self.ports.map(|v| {
                v.into_iter()
                    .filter_map(|p| {
                        Some(OcaPort {
                            owner: p.owner,
                            id: p.id.as_ref()?.model()?,
                            role: p.role,
                        })
                    })
                    .collect()
            }),
            endpoints: self
                .endpoints
                .map(|v| v.into_iter().filter_map(Endpoint::model).collect()),
            endpoints_stale: self.endpoints_stale,
            statuses: self
                .statuses
                .into_iter()
                .map(|(id, s)| {
                    (
                        id,
                        OcaMediaStreamEndpointStatus {
                            // A state outside the ones known is Unknown ("its state is not known").
                            state: OcaMediaStreamEndpointState::try_from(s.state)
                                .unwrap_or(OcaMediaStreamEndpointState::Unknown),
                            error_code: s.error_code,
                        },
                    )
                })
                .collect(),
            states: self
                .states
                .into_iter()
                .map(|s| StateEntry {
                    endpoint: s.id,
                    fine: s.fine,
                    flags: s.flags,
                    name: s.name,
                    identity: s.identity,
                    last_heard_unix_ms: s.last_heard,
                    delay_ms: s.delay,
                })
                .collect(),
            send_states: self
                .send_states
                .into_iter()
                .map(|s| SendStateEntry {
                    endpoint: s.id,
                    fine: s.fine,
                    flags: s.flags,
                    name: s.name,
                    uid: s.uid,
                    destination: s.destination,
                    sent: s.sent,
                })
                .collect(),
            streams_seen: self
                .streams_seen
                .into_iter()
                .map(|s| StreamSeenEntry {
                    name: s.name,
                    origin: s.origin,
                    session_id: s.session_id,
                    host: s.host,
                    destination: s.destination,
                    channels: s.channels,
                    encoding: s.encoding,
                    sample_rate: s.sample_rate,
                    packet_time_us: s.packet_time,
                    own: s.own,
                })
                .collect(),
            devices_found: self
                .devices_found
                .into_iter()
                .map(|f| FoundDeviceEntry {
                    name: f.name,
                    ws_url: f.ws_url,
                    address: f.address,
                    aid: f.aid,
                    caps: f.caps,
                })
                .collect(),
            alerts: self
                .alerts
                .into_iter()
                .map(|a| AlertEntry {
                    seq: a.seq,
                    kind: a.kind,
                    level: a.level,
                    endpoint: a.id,
                    text: a.text,
                    ..AlertEntry::default()
                })
                .collect(),
            health: self.health.map(|h| HealthEntry {
                links: h
                    .links
                    .into_iter()
                    .map(|l| LinkHealthEntry {
                        endpoint: l.id,
                        grade: l.grade,
                        ..LinkHealthEntry::default()
                    })
                    .collect(),
                ..HealthEntry::default()
            }),
            clock: self.clock.map(|c| DeviceClockEntry {
                clock: ClockEntry {
                    domain: c.domain,
                    role: c.role,
                    locked: c.locked,
                    ..ClockEntry::default()
                },
                priority1: c.settings.priority1,
                priority2: c.settings.priority2,
                never_lead: c.settings.never_lead,
            }),
            device_states: self
                .device_states
                .into_iter()
                .map(|s| DeviceStateEntry {
                    code: s.code,
                    text: s.text,
                })
                .collect(),
            counter_reads: self
                .counter_reads
                .into_iter()
                .map(|r| CounterRead {
                    at_ms: r.at,
                    entries: r.entries.into_iter().map(CounterIn::model).collect(),
                })
                .collect(),
        }
    }
}

/// JSON text read as `T`, by way of a `Value`: every input is read by one deserializer (the
/// `Value`'s), which keeps the page's module small.
pub(crate) fn read_json<T: DeserializeOwned>(json: &str) -> Result<T, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    T::deserialize(v).map_err(|e| e.to_string())
}

/// One peer's snapshot as the core's device.
pub fn device(json: &str) -> Result<Device, String> {
    read_json::<Snapshot>(json).map(Snapshot::model)
}

/// A list of snapshots as the core's devices.
pub fn devices(json: &str) -> Result<Vec<Device>, String> {
    let v: Vec<Value> = read_json(json)?;
    Ok(v.into_iter()
        .filter_map(|x| Snapshot::deserialize(x).ok())
        .map(Snapshot::model)
        .collect())
}

/// A channel map as the page writes it (`[[ch, {Direction, Index}]]`).
pub fn map(json: &str) -> Result<Vec<(u16, OcaPortID)>, String> {
    let v: Vec<(u16, PortId)> = read_json(json)?;
    Ok(v.iter()
        .filter_map(|(ch, p)| Some((*ch, p.model()?)))
        .collect())
}

/// Counter entries (`[{id, lost, late, gaps, resyncs}]`).
pub fn counters(json: &str) -> Result<Vec<CounterEntry>, String> {
    let v: Vec<CounterIn> = read_json(json)?;
    Ok(v.into_iter().map(CounterIn::model).collect())
}

/// Counter reads (`[{at, entries}]`).
pub fn reads(json: &str) -> Result<Vec<CounterRead>, String> {
    let v: Vec<CounterReadIn> = read_json(json)?;
    Ok(v.into_iter()
        .map(|r| CounterRead {
            at_ms: r.at,
            entries: r.entries.into_iter().map(CounterIn::model).collect(),
        })
        .collect())
}

/// One counter read (`{at, entries}`).
pub fn read(json: &str) -> Result<CounterRead, String> {
    let r: CounterReadIn = read_json(json)?;
    Ok(CounterRead {
        at_ms: r.at,
        entries: r.entries.into_iter().map(CounterIn::model).collect(),
    })
}
