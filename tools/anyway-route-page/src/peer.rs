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
//! The rule here: inputs are read by hand with `members!` and `record`, never with
//! `derive(Deserialize)`, for the page module's size (the derive's code for each struct cost
//! the module tens of kilobytes). A `members!` list names the struct's members in the struct's
//! field order: an array is read by place in that order (the positional form).

use anyway_control_device::model::{
    OcaIODirection, OcaMediaStreamCastMode, OcaMediaStreamEndpoint, OcaMediaStreamEndpointState,
    OcaMediaStreamEndpointStatus, OcaPort, OcaPortID,
};
use anyway_control_face::numbers::time_source;
use anyway_control_face::wire::{
    AlertEntry, ClockEntry, ClockPointEntry, DanteBlockChannelEntry, DanteBlockEntry,
    DanteBlocksEntry, DanteEngineEntry, DanteSourceEntry, DeviceClockEntry, DeviceInfoEntry,
    DeviceStateEntry, FoundDeviceEntry, HealthEntry, HistoryEntry, LatencyEntry, LinkHealthEntry,
    OutputGroupEntry, SendStateEntry, SourceEntry, StateEntry, StreamSeenEntry, WireTime,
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
pub(crate) fn pair<A, B>(v: &Value, a: Read<A>, b: Read<B>) -> Result<(A, B), Error> {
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
    fill(v, T::NAME, T::MEMBERS, &mut |k, x| t.set(k, x))?;
    Ok(t)
}

/// [`record`]'s reading, once for every struct (for the module's size): `set` takes each member.
#[inline(never)]
fn fill(
    v: &Value,
    name: &str,
    members: &[&str],
    set: &mut dyn FnMut(&str, &Value) -> Result<(), Error>,
) -> Result<(), Error> {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                set(k, x)?;
            }
        }
        Value::Array(a) => {
            for (k, x) in members.iter().zip(a) {
                set(k, x)?;
            }
            fewer(a, members.len())?;
        }
        _ => return Err(wrong(v, name)),
    }
    Ok(())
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
    ($mode:ident $t:ident { $($body:tt)* }) => {
        $crate::peer::members!($mode $t as stringify!($t), { $($body)* });
    };
    ($mode:ident $t:ident as $name:expr, { $($key:literal => $field:ident: $read:expr),* $(,)? }) => {
        impl $crate::peer::Members for $t {
            const NAME: &'static str = concat!("struct ", $name);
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

/// A whole number that may be negative (the page's `Reader.i64`, always a number); else 0.
fn int(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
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
    let Value::Array(a) = v else {
        return None;
    };
    let mut out = Vec::new();
    for x in a {
        if let Ok(t) = read(x) {
            out.push(t);
        }
    }
    Some(out)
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
    stream_cast_mode: u8,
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
        // Unicast is a send to a phone, which the matrix leaves out.
        e.stream_cast_mode =
            OcaMediaStreamCastMode::try_from(self.stream_cast_mode).unwrap_or(e.stream_cast_mode);
        Some(e)
    }
}

#[derive(Default)]
struct EndpointStatus {
    state: u8,
    error_code: u16,
}

impl EndpointStatus {
    fn model(self) -> OcaMediaStreamEndpointStatus {
        OcaMediaStreamEndpointStatus {
            // A state outside the ones known is Unknown ("its state is not known").
            state: OcaMediaStreamEndpointState::try_from(self.state)
                .unwrap_or(OcaMediaStreamEndpointState::Unknown),
            error_code: self.error_code,
        }
    }
}

fn endpoint_status(v: &Value) -> Result<OcaMediaStreamEndpointStatus, Error> {
    record::<EndpointStatus>(v).map(EndpointStatus::model)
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
struct ClockSettings {
    priority1: u8,
    priority2: u8,
    never_lead: bool,
}

/// The leader a clock follows (`readClock`'s `leader`).
#[derive(Default)]
struct ClockLeader {
    identity: String,
    priority1: u8,
    class: u8,
    accuracy: u8,
    variance: u16,
}

/// A clock's own dataset (`readClock`'s `own`).
#[derive(Default)]
struct ClockOwn {
    identity: String,
    priority1: u8,
    priority2: u8,
    class: u8,
    accuracy: u8,
    variance: u16,
}

#[derive(Default)]
struct Clock {
    domain: u8,
    role: u8,
    locked: bool,
    settings: ClockSettings,
    known: u16,
    leader: ClockLeader,
    own: ClockOwn,
    offset: i64,
    jitter: i64,
    steadiness: u16,
    timestamping: u8,
}

/// Who made a change (`readSource`); a text is a name.
fn source(v: &Value) -> SourceEntry {
    match v {
        Value::String(s) => SourceEntry {
            name: s.clone(),
            ..SourceEntry::default()
        },
        _ => any(v, record::<SourceEntry>),
    }
}

/// The snapshot page.mjs's `peerSnapshot` writes. The entries the core keeps as the wire's
/// own structs are read straight into them (`members!` below), for the module's size.
#[derive(Default)]
struct Snapshot {
    id: String,
    reachable: bool,
    engine: Option<bool>,
    name: String,
    found_name: String,
    role: Option<String>,
    ports: Option<Vec<Port>>,
    output_groups: Vec<OutputGroupEntry>,
    endpoints: Option<Vec<Endpoint>>,
    endpoints_stale: bool,
    statuses: Vec<(u32, OcaMediaStreamEndpointStatus)>,
    device_info: Option<DeviceInfoEntry>,
    states: Vec<StateEntry>,
    send_states: Vec<SendStateEntry>,
    latencies: Vec<LatencyEntry>,
    streams_seen: Vec<StreamSeenEntry>,
    devices_found: Vec<FoundDeviceEntry>,
    dante: Option<DanteBlocksEntry>,
    alerts: Vec<AlertEntry>,
    health: Option<HealthEntry>,
    clock: Option<Clock>,
    device_states: Option<Vec<DeviceStateEntry>>,
    counter_reads: Vec<CounterRead>,
    identity: Identity,
    access: Option<AccessIn>,
    web_url: String,
    metrics_url: String,
    operational: Option<u8>,
    acknowledged_alerts: Option<Vec<Acked>>,
    has_engine: Option<bool>,
    history: Vec<HistoryEntry>,
    clock_history: Vec<ClockPointEntry>,
    unsupported: Vec<String>,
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

/// A time in ms since 1970 as the engine's own clock says it (0: not set, as the default).
fn wire_time(v: &Value) -> WireTime {
    let ms: u64 = num(v);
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
    "StreamCastMode" => stream_cast_mode: num,
    "RedundantSetID" => redundant_set_id: num,
});
members!(lenient EndpointStatus { "State" => state: num, "ErrorCode" => error_code: num });
members!(lenient DeviceInfoEntry {
    "aid" => aid: aid,
    "caps" => caps: num,
    "state" => state: num,
    "uptime" => uptime_s: num,
});
members!(lenient StateEntry {
    "id" => endpoint: num,
    "fine" => fine: num,
    "flags" => flags: num,
    "name" => name: text,
    "identity" => identity: text,
    "lastHeard" => last_heard_unix_ms: num,
    "delay" => delay_ms: real,
});
members!(lenient SendStateEntry {
    "id" => endpoint: num,
    "fine" => fine: num,
    "flags" => flags: num,
    "name" => name: text,
    "uid" => uid: text,
    "destination" => destination: text,
    "sent" => sent: num,
});
members!(lenient LatencyEntry {
    "id" => endpoint: num,
    "kind" => kind: num,
    "us" => us: num,
});
members!(lenient StreamSeenEntry {
    "name" => name: text,
    "origin" => origin: text,
    "sessionId" => session_id: num,
    "host" => host: text,
    "destination" => destination: text,
    "channels" => channels: num,
    "encoding" => encoding: text,
    "sampleRate" => sample_rate: num,
    "packetTime" => packet_time_us: num,
    "own" => own: flag,
});
members!(lenient FoundDeviceEntry {
    "name" => name: text,
    "wsUrl" => ws_url: text,
    "address" => address: text,
    "aid" => aid: aid,
    "caps" => caps: num,
});
members!(lenient AlertEntry {
    "seq" => seq: num,
    "kind" => kind: num,
    "level" => level: num,
    "id" => endpoint: num,
    "since" => since: wire_time,
    "text" => text: text,
});
members!(lenient Identity { "model" => model: text, "version" => version: text });
members!(lenient AccessIn { "role" => role: num, "locked" => locked: flag });
members!(lenient Acked { "seq" => seq: num, "text" => text: text });
members!(lenient LinkHealthEntry { "id" => endpoint: num, "grade" => grade: num });
members!(lenient HealthEntry {
    "links" => links: |v| list(v, record::<LinkHealthEntry>),
    "known" => known: num,
    "pathDelayNs" => path_delay_ns: int,
    "offsetMinNs" => offset_min_ns: int,
    "offsetMaxNs" => offset_max_ns: int,
    "jitterMinNs" => jitter_min_ns: int,
    "jitterMaxNs" => jitter_max_ns: int,
    "leaderChanges" => leader_changes: num,
});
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
    "known" => known: num,
    "leader" => leader: |v| any(v, record::<ClockLeader>),
    "own" => own: |v| any(v, record::<ClockOwn>),
    "offsetNs" => offset: int,
    "jitterNs" => jitter: int,
    "steadiness" => steadiness: num,
    "timestamping" => timestamping: num,
});
members!(lenient ClockLeader {
    "identity" => identity: text,
    "priority1" => priority1: num,
    "clockClass" => class: num,
    "accuracy" => accuracy: num,
    "variance" => variance: num,
});
members!(lenient ClockOwn {
    "identity" => identity: text,
    "priority1" => priority1: num,
    "priority2" => priority2: num,
    "clockClass" => class: num,
    "accuracy" => accuracy: num,
    "variance" => variance: num,
});
members!(lenient SourceEntry {
    "kind" => kind: num,
    "principal" => principal: text,
    "name" => name: text,
    "via" => via: num,
    "peer" => peer: text,
});
members!(lenient HistoryEntry {
    "seq" => seq: num,
    "time" => time: wire_time,
    "id" => endpoint: num,
    "line" => line: text,
    "source" => source: source,
});
members!(lenient ClockPointEntry {
    "time" => time: wire_time,
    "role" => role: num,
    "locked" => locked: flag,
    "known" => known: num,
    "offsetNs" => offset_ns: int,
    "pathDelayNs" => path_delay_ns: int,
    "jitterNs" => jitter_ns: int,
    "leader" => leader: text,
});
members!(lenient OutputGroupEntry {
    "first" => first: num,
    "channels" => channels: num,
    "kind" => kind: num,
    "name" => name: text,
    "now" => now: text,
    "state" => state: num,
    "next" => next: text,
    "nextId" => next_id: text,
});
members!(lenient DanteSourceEntry {
    "stream" => stream: text,
    "origin" => origin: text,
    "session" => session: num,
    "channel" => channel: num,
});
members!(lenient DanteBlockChannelEntry {
    "label" => label: text,
    "source" => source: |v| any(v, record::<DanteSourceEntry>),
    "state" => state: num,
    "text" => text: text,
    "late" => late_ms: num,
});
members!(lenient DanteBlockEntry {
    "uid" => uid: aid,
    "number" => number: num,
    "name" => name: text,
    "group" => group: text,
    "port" => port: num,
    "channels" => channels: |v| list(v, record::<DanteBlockChannelEntry>),
    "delay" => delay_ms: num,
    "home" => home: aid,
    "sender" => sender: aid,
    "state" => state: num,
    "flags" => flags: num,
    "text" => text: text,
});
members!(lenient DanteEngineEntry {
    "deviceId" => device_id: aid,
    "name" => name: text,
    "kind" => kind: num,
    "rank" => rank: num,
    "state" => state: num,
    "sends" => sends: num,
    "maxBlocks" => max_blocks: num,
    "maxChannels" => max_channels: num,
});
members!(lenient DanteBlocksEntry {
    "system" => system: aid,
    "chain" => chain: |v| list(v, record::<DanteEngineEntry>),
    "wait" => wait: num,
    "blocks" => blocks: |v| list(v, record::<DanteBlockEntry>),
    "text" => text: text,
});
members!(lenient DeviceStateEntry { "code" => code: num, "text" => text: text });
members!(lenient CounterRead as "CounterReadIn", {
    "at" => at_ms: num,
    "entries" => entries: |v| list(v, record::<CounterEntry>),
});
members!(lenient CounterEntry as "CounterIn", {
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
    "statuses" => statuses: |v| list(v, |x| pair(x, u32_, endpoint_status)),
    "deviceInfo" => device_info: |v| opt(v, record::<DeviceInfoEntry>),
    "states" => states: |v| list(v, record::<StateEntry>),
    "sendStates" => send_states: |v| list(v, record::<SendStateEntry>),
    "latencies" => latencies: |v| list(v, record::<LatencyEntry>),
    "streamsSeen" => streams_seen: |v| list(v, record::<StreamSeenEntry>),
    "devicesFound" => devices_found: |v| list(v, record::<FoundDeviceEntry>),
    "danteBlocks" => dante: |v| opt(v, record::<DanteBlocksEntry>),
    "alerts" => alerts: |v| list(v, record::<AlertEntry>),
    "health" => health: |v| opt(v, record::<HealthEntry>),
    "clock" => clock: |v| opt(v, record::<Clock>),
    "deviceStates" => device_states: |v| entries(v, record::<DeviceStateEntry>),
    "counterReads" => counter_reads: |v| list(v, record::<CounterRead>),
    "identity" => identity: |v| any(v, record::<Identity>),
    "access" => access: |v| opt(v, record::<AccessIn>),
    "webUrl" => web_url: text,
    "metricsUrl" => metrics_url: text,
    "operational" => operational: operational,
    "acknowledgedAlerts" => acknowledged_alerts: |v| entries(v, record::<Acked>),
    "hasEngine" => has_engine: |v| opt(v, boolean),
    "history" => history: |v| list(v, record::<HistoryEntry>),
    "clockHistory" => clock_history: |v| list(v, record::<ClockPointEntry>),
    "unsupported" => unsupported: |v| list(v, string),
    "outputGroups" => output_groups: |v| list(v, record::<OutputGroupEntry>),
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
            info: self.device_info,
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
            output_groups: self.output_groups,
            endpoints: self
                .endpoints
                .map(|v| v.into_iter().filter_map(Endpoint::model).collect()),
            endpoints_stale: self.endpoints_stale,
            statuses: self.statuses,
            states: self.states,
            send_states: self.send_states,
            latencies: self.latencies,
            streams_seen: self.streams_seen,
            devices_found: self.devices_found,
            dante: self.dante,
            alerts: self.alerts,
            health: self.health,
            clock: self.clock.map(|c| DeviceClockEntry {
                clock: ClockEntry {
                    domain: c.domain,
                    role: c.role,
                    locked: c.locked,
                    known: c.known,
                    leader_identity: c.leader.identity,
                    leader_priority1: c.leader.priority1,
                    leader_class: c.leader.class,
                    leader_accuracy: c.leader.accuracy,
                    leader_variance: c.leader.variance,
                    own_identity: c.own.identity,
                    own_priority1: c.own.priority1,
                    own_priority2: c.own.priority2,
                    own_class: c.own.class,
                    own_accuracy: c.own.accuracy,
                    own_variance: c.own.variance,
                    offset_ns: c.offset,
                    jitter_ns: c.jitter,
                    steadiness: c.steadiness,
                    timestamping: c.timestamping,
                },
                priority1: c.settings.priority1,
                priority2: c.settings.priority2,
                never_lead: c.settings.never_lead,
            }),
            device_states_read: self.device_states.is_some(),
            device_states: self.device_states.unwrap_or_default(),
            counter_reads: self.counter_reads,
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
            has_engine: self.has_engine,
            history: self.history,
            clock_history: self.clock_history,
            unsupported: self.unsupported,
        }
    }
}

/// A device ID, or a line's, as the page writes one.
pub(crate) fn hex(id: &[u8; 16]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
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
    read_with(json, |v| seq(v, record::<CounterEntry>))
}

/// Counter reads (`[{at, entries}]`).
pub fn reads(json: &str) -> Result<Vec<CounterRead>, String> {
    read_with(json, |v| seq(v, record::<CounterRead>))
}

/// One counter read (`{at, entries}`).
pub fn read(json: &str) -> Result<CounterRead, String> {
    read_with(json, record::<CounterRead>)
}
