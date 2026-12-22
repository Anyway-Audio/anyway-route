// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The page's peer snapshot (page.mjs `peerSnapshot`, JSON) as the core's [`Device`].
//!
//! The transport object's values come as anyway-control-web writes them (PascalCase members,
//! enums as numbers, blobs as byte arrays); the AnywayDevice and AnywayEngine entries as
//! page.mjs's readers give them (`readState`, `readSendState`, ...). A member left out, or
//! `null`, is not read yet; a member the core does not read is left at its default. A u64 may
//! come as a number or, past 2^53, as text.
//!
//! The rule here: inputs are read by hand with [`members!`] and [`record`], never with
//! `derive(Deserialize)`, for the page module's size (the derive's code for each struct cost
//! the module tens of kilobytes). A `members!` list names the struct's members in the struct's
//! field order: an array is read by place in that order (the positional form).

use anyway_control_device::model::{
    OcaIODirection, OcaMediaStreamEndpoint, OcaMediaStreamEndpointState,
    OcaMediaStreamEndpointStatus, OcaPort, OcaPortID,
};
use anyway_control_face::numbers::time_source;
use anyway_control_face::wire::{
    AlertEntry, ClockEntry, DeviceClockEntry, DeviceInfoEntry, DeviceStateEntry, FoundDeviceEntry,
    HealthEntry, LinkHealthEntry, SendStateEntry, StateEntry, StreamSeenEntry, WireTime,
};
use anyway_route_core::view::status::{CounterEntry, CounterRead};
use anyway_route_core::view::{new_subscription, Access, Device};
use serde::de::{Error as _, Unexpected};
use serde_json::{Error, Value};

// Read by hand from a `Value`, as serde's derive (`#[serde(default)]`) would read these
// structs, error for error: the derive's code for each struct cost the page's module tens of
// kilobytes. `members_read_as_serdes_derive_read_them` pins the forms.

/// What serde names a value of the wrong shape (`invalid type: <this>, expected ...`).
fn unexpected(v: &Value) -> Unexpected<'_> {
    match v {
        Value::Null => Unexpected::Unit,
        Value::Bool(b) => Unexpected::Bool(*b),
        Value::Number(n) => match (n.as_u64(), n.as_i64()) {
            (Some(u), _) => Unexpected::Unsigned(u),
            (None, Some(i)) => Unexpected::Signed(i),
            _ => Unexpected::Float(n.as_f64().unwrap_or_default()),
        },
        Value::String(s) => Unexpected::Str(s),
        Value::Array(_) => Unexpected::Seq,
        Value::Object(_) => Unexpected::Map,
    }
}

/// serde's error for a value of the wrong shape.
pub(crate) fn wrong(v: &Value, expected: &str) -> Error {
    Error::invalid_type(unexpected(v), &expected)
}

/// A reader of one value.
pub(crate) type Read<T> = fn(&Value) -> Result<T, Error>;

/// A whole number of type `what` ("u8", ...), as serde reads one.
pub(crate) fn uint<T: TryFrom<u64>>(v: &Value, what: &str) -> Result<T, Error> {
    let Value::Number(n) = v else {
        return Err(wrong(v, what));
    };
    match (n.as_u64(), n.as_i64()) {
        (Some(u), _) => {
            T::try_from(u).map_err(|_| Error::invalid_value(Unexpected::Unsigned(u), &what))
        }
        (None, Some(i)) => Err(Error::invalid_value(Unexpected::Signed(i), &what)),
        _ => Err(wrong(v, what)),
    }
}

pub(crate) fn u8_(v: &Value) -> Result<u8, Error> {
    uint(v, "u8")
}

pub(crate) fn u16_(v: &Value) -> Result<u16, Error> {
    uint(v, "u16")
}

pub(crate) fn u32_(v: &Value) -> Result<u32, Error> {
    uint(v, "u32")
}

pub(crate) fn u64_(v: &Value) -> Result<u64, Error> {
    uint(v, "u64")
}

pub(crate) fn f64_(v: &Value) -> Result<f64, Error> {
    v.as_f64().ok_or_else(|| wrong(v, "f64"))
}

pub(crate) fn boolean(v: &Value) -> Result<bool, Error> {
    v.as_bool().ok_or_else(|| wrong(v, "a boolean"))
}

pub(crate) fn string(v: &Value) -> Result<String, Error> {
    v.as_str()
        .map(str::to_string)
        .ok_or_else(|| wrong(v, "a string"))
}

/// `null` is `None`, else the value.
pub(crate) fn option<T>(v: &Value, read: Read<T>) -> Result<Option<T>, Error> {
    match v {
        Value::Null => Ok(None),
        _ => read(v).map(Some),
    }
}

/// A list, every entry read.
pub(crate) fn seq<T>(v: &Value, read: Read<T>) -> Result<Vec<T>, Error> {
    match v {
        Value::Array(a) => a.iter().map(read).collect(),
        _ => Err(wrong(v, "a sequence")),
    }
}

/// `[a, b]`, as serde reads a pair.
fn pair<A, B>(v: &Value, a: Read<A>, b: Read<B>) -> Result<(A, B), Error> {
    const PAIR: &str = "a tuple of size 2";
    let Value::Array(x) = v else {
        return Err(wrong(v, PAIR));
    };
    let first = a(x.first().ok_or_else(|| Error::invalid_length(0, &PAIR))?)?;
    let second = b(x.get(1).ok_or_else(|| Error::invalid_length(1, &PAIR))?)?;
    fewer(x, 2)?;
    Ok((first, second))
}

/// An array read by place has no more entries than its reader takes.
fn fewer(a: &[Value], n: usize) -> Result<(), Error> {
    if a.len() > n {
        return Err(Error::invalid_length(a.len(), &"fewer elements in array"));
    }
    Ok(())
}

/// A struct read member by member (`set`), as serde's derive reads one from a `Value`.
pub(crate) trait Members: Default {
    /// `struct Name`, as serde's errors name it.
    const NAME: &'static str;
    /// Its members' names in their order, for an array.
    const MEMBERS: &'static [&'static str];
    /// Reads the member named `key`; a name it does not have is left out.
    fn set(&mut self, key: &str, v: &Value) -> Result<(), Error>;
}

/// An object's members by name (in its order), or an array's entries by place (no more than
/// there are members); a member left out is its default; any other value is an error.
pub(crate) fn record<T: Members>(v: &Value) -> Result<T, Error> {
    let mut t = T::default();
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                t.set(k, x)?;
            }
        }
        Value::Array(a) => {
            for (k, x) in T::MEMBERS.iter().zip(a) {
                t.set(k, x)?;
            }
            fewer(a, T::MEMBERS.len())?;
        }
        _ => return Err(wrong(v, T::NAME)),
    }
    Ok(t)
}

/// `Members` for a struct: `key => field: reader`, a lenient reader (`&Value -> T`) or, after
/// `strict`, one that may fail (`&Value -> Result<T, Error>`).
macro_rules! members {
    (@set $self:ident $v:ident lenient $field:ident $read:expr) => {
        $self.$field = ($read)($v)
    };
    (@set $self:ident $v:ident strict $field:ident $read:expr) => {
        $self.$field = ($read)($v)?
    };
    ($mode:ident $t:ident { $($key:literal => $field:ident: $read:expr),* $(,)? }) => {
        impl $crate::peer::Members for $t {
            const NAME: &'static str = concat!("struct ", stringify!($t));
            const MEMBERS: &'static [&'static str] = &[$($key),*];
            fn set(&mut self, key: &str, v: &serde_json::Value) -> Result<(), serde_json::Error> {
                match key {
                    $($key => $crate::peer::members!(@set self v $mode $field $read),)*
                    _ => {}
                }
                Ok(())
            }
        }
    };
}
pub(crate) use members;

// Each member is read leniently: a value of the wrong shape is its default (a number 0, a
// text "", a list without the entries it cannot read, an object left out), never an error for
// the whole peer, as the page's own functions read them.

/// A whole number from a JSON number or its text (a u64 past 2^53 comes as text); else 0.
fn num<T: TryFrom<u64> + Default>(v: &Value) -> T {
    let n = match v {
        Value::Number(n) => n.as_u64().or_else(|| {
            n.as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0)
                .map(|f| f as u64)
        }),
        Value::String(s) => s.parse().ok(),
        _ => None,
    };
    n.and_then(|n| T::try_from(n).ok()).unwrap_or_default()
}

fn real(v: &Value) -> f32 {
    v.as_f64().unwrap_or(0.0) as f32
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        _ => String::new(),
    }
}

fn flag(v: &Value) -> bool {
    v.as_bool().unwrap_or(false)
}

/// A device ID as 32 hex digits (`readAid`); anything else is zero.
fn aid(v: &Value) -> [u8; 16] {
    let s = v.as_str().unwrap_or_default();
    let mut out = [0u8; 16];
    if s.len() == 32 && s.is_ascii() {
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap_or(0);
        }
    }
    out
}

/// The entries of a list that can be read.
fn entries<T>(v: &Value, read: Read<T>) -> Option<Vec<T>> {
    match v {
        Value::Array(a) => Some(a.iter().filter_map(|x| read(x).ok()).collect()),
        _ => None,
    }
}

fn list<T>(v: &Value, read: Read<T>) -> Vec<T> {
    entries(v, read).unwrap_or_default()
}

/// A value read (`None`: not read yet, or not of its shape).
fn opt<T>(v: &Value, read: Read<T>) -> Option<T> {
    read(v).ok()
}

/// A value, its default when not of its shape.
fn any<T: Default>(v: &Value, read: Read<T>) -> T {
    read(v).unwrap_or_default()
}

#[derive(Default)]
struct PortId {
    direction: u8,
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

#[derive(Default)]
struct Port {
    owner: u32,
    id: Option<PortId>,
    role: String,
}

#[derive(Default)]
struct Endpoint {
    id_internal: u32,
    direction: u8,
    user_label: String,
    channel_map: Vec<(u16, PortId)>,
    adaptation_data: Vec<u8>,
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

#[derive(Default)]
struct EndpointStatus {
    state: u8,
    error_code: u16,
}

#[derive(Default)]
struct Info {
    aid: [u8; 16],
    caps: u32,
    state: u32,
    uptime: u64,
}

#[derive(Default)]
struct State {
    id: u32,
    fine: u8,
    flags: u16,
    name: String,
    identity: String,
    last_heard: u64,
    delay: f32,
}

#[derive(Default)]
struct SendState {
    id: u32,
    fine: u8,
    flags: u16,
    name: String,
    uid: String,
    destination: String,
    sent: u64,
}

#[derive(Default)]
struct Seen {
    name: String,
    origin: String,
    session_id: u64,
    host: String,
    destination: String,
    channels: u16,
    encoding: String,
    sample_rate: u32,
    packet_time: u32,
    own: bool,
}

#[derive(Default)]
struct Found {
    name: String,
    ws_url: String,
    address: String,
    aid: [u8; 16],
    caps: u32,
}

#[derive(Default)]
struct Alert {
    seq: u64,
    kind: u8,
    level: u8,
    id: u32,
    /// When it was raised, ms since 1970 (page.mjs `readTime`); 0 when not known.
    since: u64,
    text: String,
}

/// The device manager's model and version (the page's `identity`; its name comes as `name`).
#[derive(Default)]
struct Identity {
    model: String,
    version: String,
}

#[derive(Default)]
struct AccessIn {
    role: u8,
    locked: bool,
}

/// An alert acknowledged on the engine (`readAcknowledged`).
#[derive(Default)]
struct Acked {
    seq: u64,
    text: String,
}

#[derive(Default)]
struct Link {
    id: u32,
    grade: u8,
}

#[derive(Default)]
struct Health {
    links: Vec<Link>,
}

#[derive(Default)]
struct ClockSettings {
    priority1: u8,
    priority2: u8,
    never_lead: bool,
}

#[derive(Default)]
struct Clock {
    domain: u8,
    role: u8,
    locked: bool,
    settings: ClockSettings,
}

#[derive(Default)]
struct DeviceState {
    code: u16,
    text: String,
}

#[derive(Default)]
struct CounterReadIn {
    at: u64,
    entries: Vec<CounterIn>,
}

#[derive(Default)]
struct CounterIn {
    id: u32,
    lost: u64,
    late: u64,
    gaps: u64,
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
#[derive(Default)]
struct Snapshot {
    id: String,
    reachable: bool,
    engine: Option<bool>,
    name: String,
    found_name: String,
    role: Option<String>,
    ports: Option<Vec<Port>>,
    endpoints: Option<Vec<Endpoint>>,
    endpoints_stale: bool,
    statuses: Vec<(u32, EndpointStatus)>,
    device_info: Option<Info>,
    states: Vec<State>,
    send_states: Vec<SendState>,
    streams_seen: Vec<Seen>,
    devices_found: Vec<Found>,
    alerts: Vec<Alert>,
    health: Option<Health>,
    clock: Option<Clock>,
    device_states: Option<Vec<DeviceState>>,
    counter_reads: Vec<CounterReadIn>,
    identity: Identity,
    access: Option<AccessIn>,
    web_url: String,
    metrics_url: String,
    operational: Option<u8>,
    acknowledged_alerts: Option<Vec<Acked>>,
}

/// The operational state as a number (OcaDeviceGenericState), or by its name as
/// anyway-control-web may give it; else not read.
fn operational(v: &Value) -> Option<u8> {
    match v {
        Value::String(s) => Some(match s.as_str() {
            "NormalOperation" => 0,
            "Initializing" => 1,
            "Updating" => 2,
            "Fault" => 3,
            "Shutdown" => 4,
            _ => return None,
        }),
        Value::Number(_) => opt(v, u8_),
        _ => None,
    }
}

/// A time in ms since 1970 as the engine's own clock says it (0: not set).
fn wire_time(ms: u64) -> WireTime {
    WireTime {
        negative: false,
        seconds: ms / 1000,
        nanoseconds: (ms % 1000) as u32 * 1_000_000,
        source: if ms == 0 {
            time_source::NOT_SET
        } else {
            time_source::SYSTEM
        },
    }
}

members!(lenient PortId { "Direction" => direction: num, "Index" => index: num });
members!(lenient Port {
    "Owner" => owner: num,
    "ID" => id: |v| opt(v, record::<PortId>),
    "Role" => role: text,
});
members!(lenient Endpoint {
    "IDInternal" => id_internal: num,
    "Direction" => direction: num,
    "UserLabel" => user_label: text,
    "ChannelMap" => channel_map: |v| list(v, |x| pair(x, u16_, record::<PortId>)),
    "AdaptationData" => adaptation_data: |v| list(v, u8_),
    "RedundantSetID" => redundant_set_id: num,
});
members!(lenient EndpointStatus { "State" => state: num, "ErrorCode" => error_code: num });
members!(lenient Info {
    "aid" => aid: aid,
    "caps" => caps: num,
    "state" => state: num,
    "uptime" => uptime: num,
});
members!(lenient State {
    "id" => id: num,
    "fine" => fine: num,
    "flags" => flags: num,
    "name" => name: text,
    "identity" => identity: text,
    "lastHeard" => last_heard: num,
    "delay" => delay: real,
});
members!(lenient SendState {
    "id" => id: num,
    "fine" => fine: num,
    "flags" => flags: num,
    "name" => name: text,
    "uid" => uid: text,
    "destination" => destination: text,
    "sent" => sent: num,
});
members!(lenient Seen {
    "name" => name: text,
    "origin" => origin: text,
    "sessionId" => session_id: num,
    "host" => host: text,
    "destination" => destination: text,
    "channels" => channels: num,
    "encoding" => encoding: text,
    "sampleRate" => sample_rate: num,
    "packetTime" => packet_time: num,
    "own" => own: flag,
});
members!(lenient Found {
    "name" => name: text,
    "wsUrl" => ws_url: text,
    "address" => address: text,
    "aid" => aid: aid,
    "caps" => caps: num,
});
members!(lenient Alert {
    "seq" => seq: num,
    "kind" => kind: num,
    "level" => level: num,
    "id" => id: num,
    "since" => since: num,
    "text" => text: text,
});
members!(lenient Identity { "model" => model: text, "version" => version: text });
members!(lenient AccessIn { "role" => role: num, "locked" => locked: flag });
members!(lenient Acked { "seq" => seq: num, "text" => text: text });
members!(lenient Link { "id" => id: num, "grade" => grade: num });
members!(lenient Health { "links" => links: |v| list(v, record::<Link>) });
members!(lenient ClockSettings {
    "priority1" => priority1: num,
    "priority2" => priority2: num,
    "neverLead" => never_lead: flag,
});
members!(lenient Clock {
    "domain" => domain: num,
    "role" => role: num,
    "locked" => locked: flag,
    "settings" => settings: |v| any(v, record::<ClockSettings>),
});
members!(lenient DeviceState { "code" => code: num, "text" => text: text });
members!(lenient CounterReadIn {
    "at" => at: num,
    "entries" => entries: |v| list(v, record::<CounterIn>),
});
members!(lenient CounterIn {
    "id" => id: num,
    "lost" => lost: num,
    "late" => late: num,
    "gaps" => gaps: num,
    "resyncs" => resyncs: num,
});
members!(lenient Snapshot {
    "id" => id: text,
    "reachable" => reachable: flag,
    "engine" => engine: |v| opt(v, boolean),
    "name" => name: text,
    "foundName" => found_name: text,
    "role" => role: |v| opt(v, string),
    "ports" => ports: |v| entries(v, record::<Port>),
    "endpoints" => endpoints: |v| entries(v, record::<Endpoint>),
    "endpointsStale" => endpoints_stale: flag,
    "statuses" => statuses: |v| list(v, |x| pair(x, u32_, record::<EndpointStatus>)),
    "deviceInfo" => device_info: |v| opt(v, record::<Info>),
    "states" => states: |v| list(v, record::<State>),
    "sendStates" => send_states: |v| list(v, record::<SendState>),
    "streamsSeen" => streams_seen: |v| list(v, record::<Seen>),
    "devicesFound" => devices_found: |v| list(v, record::<Found>),
    "alerts" => alerts: |v| list(v, record::<Alert>),
    "health" => health: |v| opt(v, record::<Health>),
    "clock" => clock: |v| opt(v, record::<Clock>),
    "deviceStates" => device_states: |v| entries(v, record::<DeviceState>),
    "counterReads" => counter_reads: |v| list(v, record::<CounterReadIn>),
    "identity" => identity: |v| any(v, record::<Identity>),
    "access" => access: |v| opt(v, record::<AccessIn>),
    "webUrl" => web_url: text,
    "metricsUrl" => metrics_url: text,
    "operational" => operational: operational,
    "acknowledgedAlerts" => acknowledged_alerts: |v| entries(v, record::<Acked>),
});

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
                uptime_s: i.uptime,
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
                    since: wire_time(a.since),
                    text: a.text,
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
            device_states_read: self.device_states.is_some(),
            device_states: self
                .device_states
                .unwrap_or_default()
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
            model: self.identity.model,
            version: self.identity.version,
            access: self.access.map(|a| Access {
                role: a.role,
                locked: a.locked,
            }),
            web_url: self.web_url,
            metrics_url: self.metrics_url,
            operational: self.operational,
            acknowledged: self
                .acknowledged_alerts
                .map(|v| v.into_iter().map(|a| (a.seq, a.text)).collect()),
        }
    }
}

/// JSON text as a `Value`.
pub(crate) fn value(json: &str) -> Result<Value, String> {
    serde_json::from_str(json).map_err(|e| e.to_string())
}

/// JSON text read by `read`.
pub(crate) fn read_with<T>(
    json: &str,
    read: impl FnOnce(&Value) -> Result<T, Error>,
) -> Result<T, String> {
    read(&value(json)?).map_err(|e| e.to_string())
}

/// One peer's snapshot as the core's device.
pub fn device(json: &str) -> Result<Device, String> {
    read_with(json, record::<Snapshot>).map(Snapshot::model)
}

/// A list of snapshots as the core's devices.
pub fn devices(json: &str) -> Result<Vec<Device>, String> {
    read_with(json, |v| match v {
        Value::Array(a) => Ok(a
            .iter()
            .filter_map(|x| record::<Snapshot>(x).ok())
            .map(Snapshot::model)
            .collect()),
        _ => Err(wrong(v, "a sequence")),
    })
}

/// A channel map as the page writes it (`[[ch, {Direction, Index}]]`).
pub fn map(json: &str) -> Result<Vec<(u16, OcaPortID)>, String> {
    let v = read_with(json, |v| seq(v, |x| pair(x, u16_, record::<PortId>)))?;
    Ok(v.iter()
        .filter_map(|(ch, p)| Some((*ch, p.model()?)))
        .collect())
}

/// Counter entries (`[{id, lost, late, gaps, resyncs}]`).
pub fn counters(json: &str) -> Result<Vec<CounterEntry>, String> {
    let v = read_with(json, |v| seq(v, record::<CounterIn>))?;
    Ok(v.into_iter().map(CounterIn::model).collect())
}

fn counter_read(r: CounterReadIn) -> CounterRead {
    CounterRead {
        at_ms: r.at,
        entries: r.entries.into_iter().map(CounterIn::model).collect(),
    }
}

/// Counter reads (`[{at, entries}]`).
pub fn reads(json: &str) -> Result<Vec<CounterRead>, String> {
    let v = read_with(json, |v| seq(v, record::<CounterReadIn>))?;
    Ok(v.into_iter().map(counter_read).collect())
}

/// One counter read (`{at, entries}`).
pub fn read(json: &str) -> Result<CounterRead, String> {
    read_with(json, record::<CounterReadIn>).map(counter_read)
}
