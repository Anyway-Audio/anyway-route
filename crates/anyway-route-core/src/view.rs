// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The routing model, one copy for every controller of Anyway Route engines (the phone's core,
//! and the routing page, which runs it in its WebAssembly module: `tools/anyway-route-page`;
//! the desktop next): what a controller knows of each device in, rows and pickers out; a pick
//! in, the AES70 calls out. No I/O.
//!
//! It is the routing page's logic (`page/page.mjs`'s `portsOf`, `subscriptionsOf`, `sendsOf`,
//! `buildView`'s matrix, `routePlan`, `pickPlan`, `refusalText` and the rest call it), so that
//! a pick anywhere makes the same change as the same click on the page; `view/tests.rs` holds
//! the page's cases. [`streams`] lists the streams on the network from the same mirrors.
//!
//! Numbers: channels, outputs and inputs are 1-based `u16`; send ids `u32` (the engine's own);
//! counters `u64`; times in ms and rates in ppm as `f64`. Names from the network come through
//! as they are: any length, any script, possibly empty.

use std::collections::BTreeMap;

use anyway_control_device::model::{
    OcaIODirection, OcaMediaStreamCastMode, OcaMediaStreamEndpoint, OcaMediaStreamEndpointState,
    OcaMediaStreamEndpointStatus, OcaMultiMap, OcaPort, OcaPortID, OcaSecurityType, OcaStatus,
};
use anyway_control_face::adaptation::{self, Adaptation};
use anyway_control_face::numbers::{caps, clock_role, st};
use anyway_control_face::transport::no_stream_mode;
use anyway_control_face::wire::{
    AlertEntry, ClockPointEntry, DanteBlocksEntry, DanteSourceEntry, DeviceClockEntry,
    DeviceInfoEntry, DeviceStateEntry, FoundDeviceEntry, HealthEntry, HistoryEntry, LatencyEntry,
    OutputGroupEntry, SendStateEntry, StateEntry, StreamSeenEntry,
};

pub mod alerts;
pub mod blocks;
#[cfg(feature = "phone")]
pub mod clock_page;
pub mod clocks;
pub mod dante_source;
pub mod device_page;
pub mod fold;
pub mod link;
pub mod listen;
#[cfg(feature = "phone")]
pub mod listen_page;
pub mod location;
pub mod lock;
pub mod matrix;
pub mod paste;
pub mod ready;
pub mod replaced;
#[cfg(any(test, feature = "phone"))]
pub mod sample;
pub mod sets;
mod sorted;
pub mod status;
pub mod streams;
pub mod take;
pub mod trace;
pub mod trace_view;
pub mod tree;
pub mod updates;
pub mod version;

/// `collect` into a `BTreeMap` or `BTreeSet` by inserting each item in turn (`Extend`): the same
/// map or set (a later value over an earlier one), without the sort `collect` runs first, which
/// the page's WebAssembly module would carry once for each type collected.
pub(crate) trait Inserted: Iterator + Sized {
    fn inserted<C: Default + Extend<Self::Item>>(self) -> C {
        let mut c = C::default();
        c.extend(self);
        c
    }
}

impl<I: Iterator> Inserted for I {}

pub use listen::{
    columns as listen_columns, Ear, ListenColumn, ListenPatch, ListenReceive, ListenSource,
};

// ---------------------------------------------------------------------
// What a controller shows.
/// What a device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    /// An Anyway Route engine (it has AnywayEngine): patched from the phone.
    Engine,
    /// Any other AES70 device.
    Aes70,
    /// A Dante device an engine found by Dante's own DNS-SD; no AES70.
    Dante,
}

/// A device's health, as one word: red in the app only for `Attention`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Health {
    Fine,
    Attention,
    Unknown,
}

/// One device in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceRow {
    /// The core's key for the device: stable while the core runs; not to be parsed.
    pub id: String,
    /// Its name as the network gives it.
    pub name: String,
    /// Its name as shown ([`display_name`]): the list shows this one.
    pub display_name: String,
    pub kind: DeviceKind,
    pub health: Health,
    /// The clock role kept: "Auto", "Primary", "Backup"; "" when not known.
    pub clock_role: String,
    /// The clock as it runs: "Leader", "Follower", "Locking", "Free-run", "Idle"; "" when not
    /// known.
    pub clock_state: String,
    /// The phone's connection to it is up (for a Dante device: an engine lists it).
    pub reachable: bool,
}

/// One choice of what feeds an output: stream `stream`'s channel `channel` (1-based).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FeedOption {
    /// A stream id, as in [`StreamRow::id`].
    pub stream: String,
    pub channel: u16,
    /// As the routing page labels it: the stream's name and the channel.
    pub label: String,
}

/// The choices from one stream, in channel order.
#[derive(Clone, Debug, PartialEq)]
pub struct FeedGroup {
    pub stream: String,
    pub options: Vec<FeedOption>,
}

/// One receive channel (an output) of an engine and what can feed it.
#[derive(Clone, Debug, PartialEq)]
pub struct OutputPick {
    pub output: u16,
    pub label: String,
    /// What feeds it now; None for nothing.
    pub current: Option<FeedOption>,
    pub groups: Vec<FeedGroup>,
}

/// One channel of a send and the inputs it can carry.
#[derive(Clone, Debug, PartialEq)]
pub struct SendPick {
    pub send: u32,
    pub send_name: String,
    pub channel: u16,
    /// The input it carries now (a send channel always carries one; None only when the map
    /// does not say).
    pub current: Option<u16>,
    /// The engine's inputs, by index.
    pub inputs: Vec<u16>,
}

/// A device opened.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceDetail {
    pub row: DeviceRow,
    pub outputs: Vec<OutputPick>,
    pub sends: Vec<SendPick>,
    pub alerts: Vec<String>,
}

/// A stream on the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamRow {
    /// The core's key for the stream: its destination and name. Not to be parsed.
    pub id: String,
    /// Its name as the network gives it.
    pub name: String,
    /// Its name as shown ([`display_name`]).
    pub display_name: String,
    /// The address it is announced from ("" when not known).
    pub origin: String,
    /// "L24 48 kHz" and the like ("" when not known).
    pub format: String,
    pub channels: u16,
    /// Not to be listened to: from a list kept from before (not seen since the controller
    /// started), or the send of an engine that no longer answers, or seen by the engines from
    /// such an engine.
    pub stale: bool,
    /// The send of an engine that answers, switched off: listed, not to be listened to.
    pub off: bool,
}

// ---------------------------------------------------------------------
// The model.

/// A subscription's fine state in the page's words (`FINE_WORDS`).
pub fn fine_text(fine: crate::resolve::Fine) -> &'static str {
    use crate::resolve::Fine;
    match fine {
        Fine::Disabled => "turned off",
        Fine::Missing => crate::words::screen::PAGE_STREAM_NOT_FOUND,
        Fine::Found => "the stream is found, not playing yet",
        Fine::Receiving => "playing",
        Fine::Conflict => "two sources on the network carry its name",
        Fine::FormatMismatch => "its format cannot be played here",
        Fine::NoOutputDevice => "this computer has no sound device",
        Fine::NoOutputs => "no outputs are given to it",
        Fine::Held => "held: over this device's limit",
    }
}

/// A refusal by an engine in words (the page's `refusalText`), one short line.
pub fn refusal_text(status: OcaStatus) -> String {
    match status {
        OcaStatus::ParameterOutOfRange => {
            "the engine no longer has it, or does not take that value".to_string()
        }
        OcaStatus::ParameterError => "the engine refused it (a bad name or value)".to_string(),
        OcaStatus::BufferOverflow => "the engine has no room for another subscription".to_string(),
        OcaStatus::DeviceError => "the engine could not save its patch".to_string(),
        OcaStatus::NotImplemented => "the engine does not do that".to_string(),
        OcaStatus::Locked => {
            "the engine's patch is pinned, or another controller has locked it".to_string()
        }
        OcaStatus::Timeout => "the engine did not answer in time".to_string(),
        OcaStatus::PermissionDenied => "the engine does not let this controller change it".into(),
        other => format!("the engine answered {other:?}"),
    }
}

/// The most channels a send carries (the engine refuses a ninth).
pub const SEND_MAX_CHANNELS: u16 = 8;

/// The highest stream channel a route may name (the engine's GetMaxChannelsPerEndpoint).
pub const MAX_STREAM_CHANNEL: u16 = 64;

const NOT_READ: &str = "this engine has not been read yet; try again in a moment";
const STALE: &str = "this engine's state is being read again; try again in a moment";

/// What the phone knows of one AES70 device, as its mirror holds it (the page's `peer`).
/// `None` for a list not read yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    /// The core's key: `host:port`.
    pub id: String,
    /// The phone's connection to it is up and its state has been read.
    pub reachable: bool,
    /// It has AnywayEngine (`Some(false)`: read, and it has not; `None`: not read yet).
    pub engine: Option<bool>,
    /// The device manager's name.
    pub name: String,
    /// The name an engine found it by (DNS-SD), for one not read yet.
    pub found_name: String,
    /// Its DeviceRole (OcaDeviceManager property 3.6) as read: where it is
    /// ([`location::Location`]). `None`: not read, refused or not served.
    pub role: Option<String>,
    pub info: Option<DeviceInfoEntry>,
    pub ports: Option<Vec<OcaPort>>,
    /// Which sound device of its computer each output is of (AnywayEngine's OutputGroups, class
    /// version 4), the card's among them; none for an engine with one, or an older one.
    pub output_groups: Vec<OutputGroupEntry>,
    pub endpoints: Option<Vec<OcaMediaStreamEndpoint>>,
    /// The endpoints changed and are being read again.
    pub endpoints_stale: bool,
    pub statuses: Vec<(u32, OcaMediaStreamEndpointStatus)>,
    pub states: Vec<StateEntry>,
    pub send_states: Vec<SendStateEntry>,
    /// How long after its capture each send's audio leaves (AnywayDevice GetLatencies), as read.
    pub latencies: Vec<LatencyEntry>,
    pub streams_seen: Vec<StreamSeenEntry>,
    pub devices_found: Vec<FoundDeviceEntry>,
    /// The Dante output blocks (AnywayEngine class version 7, GetDanteBlocks, all pages of it). `None`:
    /// not read, or it does not do them.
    pub dante: Option<DanteBlocksEntry>,
    pub alerts: Vec<AlertEntry>,
    pub health: Option<HealthEntry>,
    pub clock: Option<DeviceClockEntry>,
    pub device_states: Vec<DeviceStateEntry>,
    /// `device_states` has been read (an empty list then says no fault; not read, it says
    /// nothing).
    pub device_states_read: bool,
    /// The receivers' counts as read, oldest first: the newest read at or before the dropout
    /// window's start and every later one ([`status::take_read`] keeps it so).
    pub counter_reads: Vec<status::CounterRead>,
    /// Its model and version as its device manager says them (the page's `identity.model`,
    /// `identity.version`); "" when not read.
    pub model: String,
    pub version: String,
    /// What this controller may do on it (AnywayDevice GetMyAccess). `None`: not read, or not
    /// served; the page then gives full access.
    pub access: Option<Access>,
    /// Its own page and its metrics (AnywayEngine's WebURL and MetricsURL); "" when it says
    /// none, or has not been read.
    pub web_url: String,
    pub metrics_url: String,
    /// Its device manager's operational state (OcaDeviceGenericState, GetOperationalState:
    /// 0 Normal, 1 Initializing, 2 Updating, 3 Fault, 4 Shutdown). `None`: not read.
    pub operational: Option<u8>,
    /// The alerts acknowledged on the engine, `(seq, text)` (AnywayEngine class version 2,
    /// GetAcknowledgedAlerts). `None`: the engine does not keep them (version 1, or not read),
    /// and the controller keeps its own book.
    pub acknowledged: Option<Vec<(u64, String)>>,
    /// It has the AnywayEngine object (the page's `hasEngine`): `Some(false)` for an AnywayDevice
    /// without one, which has no health; `None`: not said. (`engine` is the page's `isAnyway`.)
    pub has_engine: Option<bool>,
    /// Its history lines as read (AnywayDevice GetHistory), newest first.
    pub history: Vec<HistoryEntry>,
    /// The clock's last points (AnywayEngine GetClockHistory), read while its page is open.
    pub clock_history: Vec<ClockPointEntry>,
    /// The members it answered it does not have (the page's `unsupported`: "clock", "health",
    /// ...): what they would show is said to be not reported.
    pub unsupported: Vec<String>,
}

impl Device {
    /// Whether it hears a stream of this name announced.
    #[inline(never)]
    pub(crate) fn hears(&self, name: &str) -> bool {
        self.streams_seen.iter().any(|s| s.name == name)
    }
}

/// What this controller may do on a device (AnywayDevice GetMyAccess): its role (1 viewer, 2
/// operator, 3 admin) and whether another controller has locked the device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Access {
    pub role: u8,
    pub locked: bool,
}

impl Device {
    /// The name shown: the device's own, else the one it was found by, else its address.
    /// Blank ([`is_blank`]) names are passed over; [`display_name`] says "(no name)" only when
    /// all three are blank.
    pub fn shown_name(&self) -> String {
        [&self.name, &self.found_name, &self.id]
            .into_iter()
            .find(|n| !is_blank(n))
            .cloned()
            .unwrap_or_default()
    }

    /// The sound device output `index` is of, where its computer has several.
    pub fn output_group(&self, index: u16) -> Option<&OutputGroupEntry> {
        let of = |g: &&OutputGroupEntry| {
            let at = index.checked_sub(g.first);
            at.is_some_and(|at| at < g.channels)
        };
        self.output_groups.iter().find(of)
    }

    fn is_engine(&self) -> bool {
        self.engine == Some(true)
    }

    /// It has not answered that it lacks member `key` (the page's `reported(k)`).
    pub fn reported(&self, key: &str) -> bool {
        !self.unsupported.iter().any(|k| k == key)
    }
}

/// One call on an engine's transport object (`Streams`, OcaMediaTransportApplication), as the
/// page makes it.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// SetEndpointChannelMap(id, map). `kept`: the entries on outputs the card no longer has,
    /// left out of `map` (the engine refuses them) and kept by the engine all the same, so that
    /// the map it shows after is `map` and `kept` together.
    SetMap {
        id: u32,
        map: Vec<(u16, OcaPortID)>,
        kept: Vec<(u16, OcaPortID)>,
    },
    /// AddEndpoint(endpoint, Running).
    Add { endpoint: OcaMediaStreamEndpoint },
    /// DeleteEndpoint(id).
    Delete { id: u32 },
    /// ApplyEndpointCommand(id, Start).
    Start { id: u32 },
    /// SetDanteRoute(uid, channel, source): what a channel of a Dante output block carries; an
    /// empty source is silence.
    DanteRoute {
        uid: [u8; 16],
        channel: u16,
        source: DanteSourceEntry,
    },
}

/// The calls a pick becomes, or why it cannot be made (the engine is not asked).
pub type Plan = Result<Vec<Call>, String>;

/// An output port: stream channel `ch` played on output `index` (the page's `toOutput`).
pub fn to_output(ch: u16, index: u16) -> (u16, OcaPortID) {
    (
        ch,
        OcaPortID {
            direction: OcaIODirection::Output,
            index,
        },
    )
}

/// A send's channel `k` carrying input `index` (the page's `fromInput`).
pub fn from_input(k: u16, index: u16) -> (u16, OcaPortID) {
    (
        k,
        OcaPortID {
            direction: OcaIODirection::Input,
            index,
        },
    )
}

fn is_output(p: &OcaPortID) -> bool {
    p.direction == OcaIODirection::Output
}

/// A port: its index and name ("Out n" or "In n" when it has none).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Port {
    pub index: u16,
    pub name: String,
}

/// An engine's ports, `(outputs, inputs)`, each by index (the page's `portsOf`).
pub fn ports_of(d: &Device) -> (Vec<Port>, Vec<Port>) {
    let ports = d.ports.as_deref().unwrap_or(&[]);
    let list = |dir: OcaIODirection, word: &str| {
        let mut v: Vec<Port> = ports
            .iter()
            .filter(|p| p.id.direction == dir)
            .map(|p| Port {
                index: p.id.index,
                name: if p.role.is_empty() {
                    format!("{word} {}", p.id.index)
                } else {
                    p.role.clone()
                },
            })
            .collect();
        sort_with(&mut v, |a, b| a.index.cmp(&b.index));
        v
    };
    (
        list(OcaIODirection::Output, "Out"),
        list(OcaIODirection::Input, "In"),
    )
}

/// What an endpoint's adaptation data names (the page's lenient `parseAdaptation`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub destination: String,
}

/// Whose an endpoint's adaptation data is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdaptationKind {
    /// A receiver's: the stream it follows.
    Stream,
    /// A send's.
    Send,
}

/// All an endpoint's adaptation data says (the page's `parseAdaptation`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapted {
    pub kind: AdaptationKind,
    pub name: String,
    pub identity: String,
    pub destination: String,
}

/// An endpoint's adaptation data: whose it is, its stream's name and identity and, from the
/// description kept with it, its destination `a.b.c.d:port`. None when it is neither a
/// receiver's nor a send's.
pub fn read_adaptation(bytes: &[u8]) -> Option<Adapted> {
    let text = std::str::from_utf8(bytes).ok()?;
    // A byte order mark before it is no part of the text (as TextDecoder reads it).
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let kind = match lines.first().copied() {
        Some("anyway-route-stream 1" | "cielo-stream 1") => AdaptationKind::Stream,
        Some("anyway-route-send 1" | "cielo-send 1") => AdaptationKind::Send,
        _ => return None,
    };
    let mut out = Adapted {
        kind,
        name: String::new(),
        identity: String::new(),
        destination: String::new(),
    };
    let mut at = 1;
    while at < lines.len() {
        let line = lines[at];
        if line.is_empty() {
            break;
        }
        if let Some(n) = line.strip_prefix("name: ") {
            out.name = n.to_string();
        } else if let Some(n) = line.strip_prefix("identity: ") {
            out.identity = n.to_string();
        }
        at += 1;
    }
    out.destination = sdp_destination(lines.get(at + 1..).unwrap_or(&[]));
    Some(out)
}

/// A receiver's adaptation data: its stream's name and, from the description kept with it, its
/// destination `a.b.c.d:port`. None when it is not a receiver's.
pub fn parse_adaptation(bytes: &[u8]) -> Option<Named> {
    read_adaptation(bytes)
        .filter(|a| a.kind == AdaptationKind::Stream)
        .map(|a| Named {
            name: a.name,
            destination: a.destination,
        })
}

/// Where a description's first audio stream goes, `a.b.c.d:port`, from its c= line (the
/// media's own, else the session's) and its m= port; "" when it does not say.
fn sdp_destination(lines: &[&str]) -> String {
    let (mut session, mut media, mut port) = ("", "", "");
    let ip = |rest: &str| -> Option<usize> {
        let n = rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b'.')
            .count();
        (n > 0).then_some(n)
    };
    for line in lines {
        if let Some(rest) = line.strip_prefix("c=IN IP4 ") {
            if let Some(n) = ip(rest) {
                if !port.is_empty() {
                    if media.is_empty() {
                        media = &rest[..n];
                    }
                } else {
                    session = &rest[..n];
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("m=audio ") {
            let n = rest.bytes().take_while(u8::is_ascii_digit).count();
            if n > 0 {
                if !port.is_empty() {
                    break;
                }
                port = &rest[..n];
            }
        }
    }
    let group = if media.is_empty() { session } else { media };
    if group.is_empty() || port.is_empty() {
        String::new()
    } else {
        format!("{group}:{port}")
    }
}

/// How many channels the description in a receiver's adaptation data gives its first stream; none
/// where it does not say, or says more than an engine takes.
fn described_channels(adaptation: &[u8]) -> Option<u16> {
    let text = std::str::from_utf8(adaptation).ok()?;
    let (_, format) = text.split_once("\na=rtpmap:")?;
    let mut parts = format.lines().next()?.split('/').skip(2);
    let n = parts.next().map_or(Some(1), |n| n.trim().parse().ok())?;
    (1..=MAX_STREAM_CHANNEL).contains(&n).then_some(n)
}

/// Whether a subscription goes by the description it was made with, and no announcement of its stream
/// was ever heard: the engine writes the sender's identity beside it then.
pub(crate) fn by_description(adaptation: &[u8]) -> bool {
    read_adaptation(adaptation).is_some_and(|a| a.identity.is_empty() && !a.destination.is_empty())
}

/// One subscription of an engine (the page's `subscriptionsOf`): the first path of a redundant
/// set stands for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sub {
    pub id: u32,
    pub name: String,
    pub destination: String,
    pub map: Vec<(u16, OcaPortID)>,
    pub on: bool,
    /// Its AnywayDevice fine state, when read.
    pub fine: Option<u8>,
    /// Its redundant set (0: none). A subscription with one is redundant.
    pub set_id: u16,
    /// Its user label.
    pub label: String,
    /// Its adaptation data, as it is.
    pub adaptation: Vec<u8>,
    /// Its set's later path (ST 2022-7), when it has one.
    pub second: Option<Second>,
}

/// A subscription's second path: its endpoint and the destination its description names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Second {
    pub id: u32,
    pub destination: String,
}

/// An engine's subscriptions, by id.
pub fn subscriptions_of(d: &Device) -> Vec<Sub> {
    let eps = d.endpoints.as_deref().unwrap_or(&[]);
    let mut first_of_set: sorted::SortedMap<u16, u32> = sorted::SortedMap::new();
    for e in eps {
        if e.direction != OcaIODirection::Input || e.redundant_set_id == 0 {
            continue;
        }
        let at = first_of_set.or_insert(e.redundant_set_id, e.id_internal);
        *at = (*at).min(e.id_internal);
    }
    // Each set's later path: the first such endpoint in the list, by the set.
    let mut second_of_set: sorted::SortedMap<u16, &OcaMediaStreamEndpoint> =
        sorted::SortedMap::new();
    for e in eps {
        if e.direction != OcaIODirection::Input
            || e.redundant_set_id == 0
            || first_of_set.get(&e.redundant_set_id) == Some(&e.id_internal)
        {
            continue;
        }
        second_of_set.or_insert(e.redundant_set_id, e);
    }
    let mut out: Vec<Sub> = eps
        .iter()
        .filter(|e| e.direction == OcaIODirection::Input)
        .filter(|e| {
            e.redundant_set_id == 0 || first_of_set.get(&e.redundant_set_id) == Some(&e.id_internal)
        })
        .map(|e| {
            let state = d.states.iter().find(|s| s.endpoint == e.id_internal);
            let status = d
                .statuses
                .iter()
                .find(|(id, _)| *id == e.id_internal)
                .map(|(_, s)| s);
            let ad = parse_adaptation(&e.adaptation_data);
            let name = match state {
                Some(s) if !is_blank(&s.name) => s.name.clone(),
                _ => ad.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
            };
            let on = match (state, status) {
                (Some(s), _) => s.fine != 0,
                (None, Some(st)) => st.state != OcaMediaStreamEndpointState::NotReady,
                (None, None) => true,
            };
            Sub {
                id: e.id_internal,
                name,
                destination: ad.map(|a| a.destination).unwrap_or_default(),
                map: e.channel_map.0.clone(),
                on,
                fine: state.map(|s| s.fine),
                set_id: e.redundant_set_id,
                label: e.user_label.clone(),
                adaptation: e.adaptation_data.clone(),
                second: (e.redundant_set_id != 0)
                    .then(|| second_of_set.get(&e.redundant_set_id))
                    .flatten()
                    .map(|two| Second {
                        id: two.id_internal,
                        destination: parse_adaptation(&two.adaptation_data)
                            .map(|a| a.destination)
                            .unwrap_or_default(),
                    }),
            }
        })
        .collect();
    sort_with(&mut out, |a, b| a.id.cmp(&b.id));
    out
}

/// An engine's subscriptions that play on no output at all (an empty map), by id (the page's
/// `orphanIds`): shown, and removed only when the person asks.
pub fn orphan_ids(d: &Device) -> Vec<u32> {
    subscriptions_of(d)
        .into_iter()
        .filter(|s| s.map.is_empty())
        .map(|s| s.id)
        .collect()
}

/// One send of an engine (the page's `sendsOf`).
#[derive(Clone, Debug, PartialEq)]
pub struct Send {
    pub id: u32,
    pub name: String,
    pub destination: String,
    /// The input each channel carries, channel 1 first; 0: no input, it sends silence.
    pub inputs: Vec<u16>,
    pub fine: Option<u8>,
}

/// An engine's sends, by id.
pub fn sends_of(d: &Device) -> Vec<Send> {
    let eps = d.endpoints.as_deref().unwrap_or(&[]);
    let mut out: Vec<Send> = eps
        .iter()
        .filter(|e| e.direction == OcaIODirection::Output)
        .map(|e| {
            // By channel number: a channel left out of the map has its place, with no input.
            let map = &e.channel_map.0;
            let mut inputs = vec![
                0;
                map.iter()
                    .map(|(ch, _)| usize::from(*ch))
                    .max()
                    .unwrap_or(0)
            ];
            for (ch, p) in map {
                if let Some(at) = usize::from(*ch).checked_sub(1) {
                    inputs[at] = p.index;
                }
            }
            let st = d.send_states.iter().find(|s| s.endpoint == e.id_internal);
            let name = match st {
                Some(s) if !is_blank(&s.name) => s.name.clone(),
                _ if !is_blank(&e.user_label) => e.user_label.clone(),
                _ => format!("Send {}", e.id_internal),
            };
            Send {
                id: e.id_internal,
                name,
                destination: st.map(|s| s.destination.clone()).unwrap_or_default(),
                inputs,
                fine: st.map(|s| s.fine),
            }
        })
        .collect();
    sort_with(&mut out, |a, b| a.id.cmp(&b.id));
    out
}

/// Whether engine `d`'s endpoint `id` is a send to a phone (docs/aes70.md): the only unicast
/// send an engine makes. It is that phone's copy of a stream, not another source to route.
pub fn is_to_phone(d: &Device, id: u32) -> bool {
    d.endpoints
        .iter()
        .flatten()
        .any(|e| e.id_internal == id && e.stream_cast_mode == OcaMediaStreamCastMode::Unicast)
}

/// Why `text` cannot be a device's or a port's name (the page's `labelProblem` with `bytes`):
/// blank, a control character, more than 255 bytes of UTF-8 (SetDeviceName's limit) or more
/// than 255 characters. None when it can.
pub fn label_problem(text: &str) -> Option<&'static str> {
    if is_blank(text) {
        return Some("a name cannot be empty");
    }
    if text.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
        return Some("a name cannot hold a control character");
    }
    if text.len() > 255 {
        return Some("a name holds at most 255 bytes");
    }
    if text.chars().count() > 255 {
        return Some("a name holds at most 255 characters");
    }
    None
}

/// How long a crossing or a line must have stood where it is on screen before a press on it
/// acts (the page's `PRESS_SETTLE_MS`): a rebuild that slid it under the finger less than this
/// before the press holds the press back, so that a tap never lands on what moved under it.
pub const PRESS_SETTLE_MS: u64 = 800;

/// What a press held back by [`PRESS_SETTLE_MS`] says (the page's `MOVED`).
pub const PRESS_MOVED: &str = "The matrix moved as you pressed. Nothing changed; press again.";

/// What moved on screen when a list drawn as `before` is drawn as `after` and the scroll keeps
/// `anchor` where it was (the first in view; None: the top): each key of `after` not reached
/// from the anchor, up and down, through the same keys in both. A key stands for a line and
/// its height, so that what is below an inserted line moves and what is above it does not.
#[cfg(feature = "phone")]
pub fn moved(before: &[String], after: &[String], anchor: Option<&str>) -> Vec<String> {
    let at = |list: &[String]| anchor.and_then(|a| list.iter().position(|k| k == a));
    let (b, a) = match (at(before), at(after)) {
        (Some(b), Some(a)) => (b, a),
        _ => (0, 0),
    };
    let mut stood = vec![false; after.len()];
    let (mut i, mut j) = (a, b);
    while i < after.len() && j < before.len() && after[i] == before[j] {
        stood[i] = true;
        i += 1;
        j += 1;
    }
    let (mut i, mut j) = (a, b);
    while i > 0 && j > 0 && after[i - 1] == before[j - 1] {
        stood[i - 1] = true;
        i -= 1;
        j -= 1;
    }
    after
        .iter()
        .zip(stood)
        .filter(|(_, s)| !s)
        .map(|(k, _)| k.clone())
        .collect()
}

/// Why a stream name cannot be given to an engine (the page's `nameProblem`).
pub fn name_problem(name: &str) -> Option<&'static str> {
    if is_blank(name) {
        return Some("the stream has no name");
    }
    if name.chars().any(|c| (c as u32) < 0x20 || c == '\u{7f}') {
        return Some("the stream's name holds a control character");
    }
    if name.len() > 255 {
        return Some("the stream's name is longer than 255 bytes");
    }
    None
}

/// A new subscription to `name` with `map`, turned on, in redundant set `set` (the page's
/// `newSubscription`).
pub fn new_subscription(
    name: &str,
    map: Vec<(u16, OcaPortID)>,
    set: u16,
) -> OcaMediaStreamEndpoint {
    OcaMediaStreamEndpoint {
        id_internal: 0,
        id_external: Vec::new(),
        direction: OcaIODirection::Input,
        user_label: String::new(),
        network_assignment_i_ds: Vec::new(),
        stream_mode_capability_i_ds: Vec::new(),
        clock_o_no: 0,
        channel_map_dynamic: true,
        channel_map: OcaMultiMap(map),
        alignment_level: 0.0,
        current_stream_mode: no_stream_mode(),
        security_type: OcaSecurityType::None,
        stream_cast_mode: OcaMediaStreamCastMode::Unknown,
        adaptation_data: adaptation::write(&Adaptation {
            name: name.to_string(),
            identity: None,
            sdp: None,
        }),
        redundant_set_id: set,
    }
}

/// The lowest redundant set ID (1 to 65535) none of an engine's endpoints has; 0 when all are
/// taken (the page's `freeSetId`).
pub fn free_set_id(d: &Device) -> u16 {
    let taken: sorted::SortedSet<u16> = d
        .endpoints
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|e| e.redundant_set_id)
        .inserted();
    (1..=u16::MAX).find(|n| !taken.contains(n)).unwrap_or(0)
}

fn readable(d: &Device) -> Result<&[OcaMediaStreamEndpoint], String> {
    match &d.endpoints {
        None => Err(NOT_READ.to_string()),
        Some(_) if d.endpoints_stale => Err(STALE.to_string()),
        Some(e) => Ok(e),
    }
}

/// The calls that turn one route on or off: stream `name`'s channel `channel` played on output
/// `output` (the page's `routePlan`, case for case).
///
/// On: the engine's subscription to that stream (the one that has the output already, else one
/// turned on, else any) gets the entry in its map, in place of whatever that output played in
/// it, and is turned on; with none, one is added with that entry alone. The subscription that
/// held the output before (another stream's) loses it, after; left with no output, it is
/// removed. Off: the entry is taken out; a subscription left with no output is removed. A route
/// on an output the engine no longer has is left out of the map given and kept by the engine.
///
/// `to`: where the stream goes, which tells it from another of its name ("" when it is not known:
/// refused, when the engine hears two).
pub fn route_plan(
    d: &Device,
    (name, to): (&str, &str),
    channel: u16,
    output: u16,
    on: bool,
) -> Plan {
    route_planned(d, (name, to, false), channel, output, on).map(|p| p.0)
}

/// [`route_plan`], and the names of the other outputs that begin to play with it ("" for none):
/// those of a stopped subscription, which is started whole. `shared`: some device knows another
/// stream of the name.
pub fn route_planned(
    d: &Device,
    (name, to, shared): (&str, &str, bool),
    channel: u16,
    output: u16,
    on: bool,
) -> Result<(Vec<Call>, String), String> {
    if let Some(p) = name_problem(name) {
        return Err(p.to_string());
    }
    let of = match on {
        true => Some(take::stream_of(d, name, to, channel, shared)?),
        false => None,
    };
    if blocks::is_block(output) {
        let call = blocks::call(d, output, of.as_ref())?;
        return Ok((call.into_iter().collect(), String::new()));
    }
    let k = take::Known::new(std::slice::from_ref(d));
    let (calls, mut also) = take::planned(&k, d, &[(output, of)])?;
    // Its own channel alone is taken off: nothing is, when another plays there. Another is one the
    // subscription asks for and this engine hears; else a screen that knows more than the engine
    // may well draw it as this one, and what is drawn can be taken off.
    let one = to.is_empty() || !(shared || k.shared(name));
    let heard = |to: &str| {
        let seen = d.streams_seen.iter();
        let mut seen = seen
            .filter(|s| s.name == name)
            .map(|s| s.destination.as_str());
        let sends = sends_of(d);
        let mut own = sends.iter().filter(|s| s.name == name);
        seen.any(|x| x == to) || own.any(|s| s.destination == to)
    };
    let there = |s: &Sub| {
        let at = |e: &(u16, OcaPortID)| e.0 == channel && is_output(&e.1) && e.1.index == output;
        let its = one || s.destination == to || !heard(&s.destination);
        s.name == name && s.map.iter().any(at) && its
    };
    if !on && !subscriptions_of(d).iter().any(there) {
        return Err("that route is not there".into());
    }
    Ok((calls, also.pop().unwrap_or_default().1))
}

/// Why a send's map cannot be given again as it stands: the channels of it, other than `k`,
/// that take an input the engine no longer has (the page's `missingInputs`).
fn missing_inputs(
    have: &sorted::SortedSet<u16>,
    map: &[(u16, OcaPortID)],
    k: u16,
) -> Option<String> {
    let gone: Vec<u16> = map
        .iter()
        .filter(|(ch, p)| *ch != k && !have.contains(&p.index))
        .map(|(ch, _)| *ch)
        .collect();
    if gone.is_empty() {
        return None;
    }
    let alone = gone.len() == 1
        && !map
            .iter()
            .any(|(ch, p)| *ch == k && !have.contains(&p.index));
    let which = if gone.len() == 1 {
        format!("channel {} takes an input", gone[0])
    } else {
        let list: Vec<String> = gone.iter().map(u16::to_string).collect();
        format!("channels {} take inputs", list.join(", "))
    };
    Some(format!(
        "{which} the card no longer has: give {} back first{}",
        if gone.len() == 1 { "it" } else { "them" },
        if alone {
            ", or pick that channel again"
        } else {
            ""
        }
    ))
}

/// Why send map `map` cannot be given again on `d`: its channels other than `k` that take an
/// input `d` no longer has (the page's `missingInputs`, its sendChannelsPlan check).
pub fn missing_inputs_of(d: &Device, map: &[(u16, OcaPortID)], k: u16) -> Option<String> {
    let have: sorted::SortedSet<u16> = ports_of(d).1.iter().map(|p| p.index).inserted();
    missing_inputs(&have, map, k)
}

/// A map as text that does not depend on the entries' order (the page's `mapKey`).
pub fn map_key(map: &[(u16, OcaPortID)]) -> Vec<(u16, u8, u16)> {
    let mut v: Vec<(u16, u8, u16)> = map
        .iter()
        .map(|(ch, p)| (*ch, p.direction as u8, p.index))
        .collect();
    sort_with(&mut v, Ord::cmp);
    v
}

/// The calls that make send `send`'s channel `k` carry input `input` (the page's `pickPlan`):
/// `k` one past its last channel adds a channel (at most 8); `input` 0 takes the channel's input
/// away (it sends silence, the others keep their numbers), unless it is the only one with one.
pub fn pick_plan(d: &Device, send: u32, k: u16, input: u16) -> Plan {
    let eps = readable(d)?;
    let Some(e) = eps
        .iter()
        .find(|x| x.direction == OcaIODirection::Output && x.id_internal == send)
    else {
        return Err("that send is gone".into());
    };
    let (_, inputs) = ports_of(d);
    if input != 0 && !inputs.iter().any(|x| x.index == input) {
        return Err("this engine has no such input".into());
    }
    let mut map = e.channel_map.0.clone();
    sort_with(&mut map, |a, b| a.0.cmp(&b.0));
    let last = map.last().map_or(0, |(ch, _)| *ch);
    if k < 1 || k > last.saturating_add(1) {
        return Err("no such channel".into());
    }
    if k > SEND_MAX_CHANNELS {
        return Err(format!(
            "a send carries at most {SEND_MAX_CHANNELS} channels"
        ));
    }
    let have: sorted::SortedSet<u16> = inputs.iter().map(|x| x.index).inserted();
    if let Some(why) = missing_inputs(&have, &map, k) {
        return Err(why);
    }
    let mut next: Vec<(u16, OcaPortID)> = map.iter().filter(|(ch, _)| *ch != k).cloned().collect();
    if input != 0 {
        next.push(from_input(k, input));
    } else if next.is_empty() {
        return Err("a send needs an input on at least one channel".into());
    }
    sort_with(&mut next, |a, b| a.0.cmp(&b.0));
    if map_key(&next) == map_key(&map) {
        return Ok(Vec::new());
    }
    Ok(vec![Call::SetMap {
        id: send,
        map: next,
        kept: Vec::new(),
    }])
}

// ---------------------------------------------------------------------
// The streams the engines know, and the routes (the page's `buildView`).

/// A stream's key: its destination, then its name (the destination never holds '|').
pub fn stream_key(name: &str, destination: &str) -> String {
    format!("{destination}|{name}")
}

/// The name in a stream's key.
pub fn stream_name(key: &str) -> Option<String> {
    key.split_once('|').map(|(_, name)| name.to_string())
}

/// One stream as the engines know it.
#[derive(Clone, Debug, PartialEq)]
pub struct KnownStream {
    pub key: String,
    pub name: String,
    pub destination: String,
    /// None when no engine said.
    pub channels: Option<u16>,
    pub encoding: String,
    pub sample_rate: u32,
    pub hosts: Vec<String>,
    pub origin: String,
    /// The engine (by index in the list given) that sends it.
    pub send_of: Option<usize>,
    /// No engine sees it: a subscription names it.
    pub missing: bool,
    /// Missing, and added by its description ([`by_description`]).
    pub described: bool,
    /// Of one added by its description: an engine is to play it and nothing of it comes.
    pub silent: bool,
    /// The highest channel a route plays from it.
    pub used: u16,
}

impl KnownStream {
    /// The channels offered: what it has, or more if a route plays a higher one (the page's
    /// `count`).
    pub fn count(&self) -> u16 {
        self.channels
            .unwrap_or(0)
            .max(self.used)
            .max(u16::from(self.channels.is_none()))
    }
}

/// The page's view of the routing, for the phone: every stream, in the page's order, and every
/// route on, by engine and output.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Routing {
    pub streams: Vec<KnownStream>,
    /// (engine index, output) → (stream key, channel).
    pub routes: BTreeMap<(usize, u16), (String, u16)>,
    /// (engine index, subscription id) → the stream its routes are drawn on (its key) and how
    /// many streams it could be (more than one: the engine plays one of them and has not said
    /// which).
    pub matched: BTreeMap<(usize, u32), (String, usize)>,
}

/// Whether `c` is white space as JavaScript's `trim` takes it away (WhiteSpace and
/// LineTerminator: U+FEFF is, U+0085 is not), so that the page and the core agree on a blank
/// name.
pub(crate) fn js_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// A name with nothing in it but white space (as JavaScript's `trim` sees it), or empty.
pub fn is_blank(name: &str) -> bool {
    name.chars().all(js_space)
}

/// A name from the network as every controller shows it: the whole name, as it is (any
/// length, any script: a screen too narrow for it cuts it as it draws it), or "(no name)" when
/// it is blank ([`is_blank`]).
///
/// In the apps (feature `phone`) also its direction marks dropped, and each character that could
/// break or reorder the text around it replaced by U+FFFD. **For showing only**: a name is matched, saved and sent as it is.
pub fn display_name(name: &str) -> String {
    if !cfg!(feature = "phone") {
        return if is_blank(name) {
            "(no name)".to_string()
        } else {
            name.to_string()
        };
    }
    let kept: String = name.chars().filter(|c| !dropped_from_a_name(*c)).collect();
    if is_blank(&kept) {
        "(no name)".to_string()
    } else {
        let safe = |c: char| if unsafe_in_a_name(c) { '\u{fffd}' } else { c };
        kept.chars().map(safe).collect()
    }
}

/// A character of a name that is dropped when it is shown: the direction marks (U+061C,
/// U+200E, U+200F), which a Hebrew or Arabic name may hold and which could turn the text
/// around it, and the zero width space (U+200B) of Thai or Khmer names, which could hide
/// where one word ends. Dropped, the name still reads as it should.
fn dropped_from_a_name(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}')
}

/// A character of a name that could break or reorder the text it is shown in: a C0 or C1
/// control (line ends included), the line and paragraph separators, and the bidi embeddings,
/// overrides and isolates (U+202A to U+202E, U+2066 to U+2069). Nothing else: the joiners
/// (U+200C, U+200D) and variation selectors stay, which emoji and many scripts need. Only for
/// showing: a name is kept, saved, sent and compared as it is.
fn unsafe_in_a_name(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// The most characters of a name shown by [`short_name`].
pub const SHORT_NAME: usize = 40;

/// A name in a question or a refusal: [`display_name`], at most
/// [`SHORT_NAME`] characters (then "…"), isolated (U+2068 … U+2069) so that it cannot
/// reorder what is around it.
pub fn short_name(name: &str) -> String {
    let shown = display_name(name);
    let mut short: String = shown.chars().take(SHORT_NAME).collect();
    if shown.chars().count() > SHORT_NAME {
        short.push('…');
    }
    isolated(&short)
}

/// Name `name` as shown ([`display_name`]: so none of its own bidi controls can close the
/// isolate early or turn it round) and isolated, U+2068 … U+2069: drawn in a line of other
/// words, "A 1 → B 2", a right-to-left name cannot reorder them (with two, the sender and the
/// receiver would read swapped). **For words drawn only**: what VoiceOver says is in order
/// already, and nothing it gives is matched, kept or sent.
pub fn isolated(name: &str) -> String {
    format!("\u{2068}{}\u{2069}", display_name(name))
}

/// A name in a line drawn beside other names: isolated ([`isolated`]) in the apps (feature
/// `phone`), as it is on the routing page.
#[cfg(feature = "phone")]
fn drawn(name: &str) -> String {
    isolated(name)
}
#[cfg(not(feature = "phone"))]
fn drawn(name: &str) -> &str {
    name
}

/// A send's channel, "<name> <channel>", its name as drawn beside others ([`drawn`]).
#[cfg(feature = "phone")]
fn send_drawn(label: &str) -> String {
    match label.rsplit_once(' ') {
        Some((name, ch)) if !ch.is_empty() && ch.bytes().all(|b| b.is_ascii_digit()) => {
            format!("{} {ch}", drawn(name))
        }
        _ => drawn(label),
    }
}
#[cfg(not(feature = "phone"))]
fn send_drawn(label: &str) -> &str {
    label
}

/// Sorts `v` by `cmp`, stably, as `sort_by` does. Every list the view sorts goes through this one
/// sort of indices, built once, instead of a sort built for each kind of list: the page's
/// WebAssembly module is that much smaller.
pub(crate) fn sort_with<T>(v: &mut Vec<T>, cmp: impl Fn(&T, &T) -> std::cmp::Ordering) {
    if v.len() < 2 {
        return;
    }
    let order = sorted_indices(v.len(), &|a, b| cmp(&v[a], &v[b]));
    let mut slots: Vec<Option<T>> = v.drain(..).map(Some).collect();
    v.extend(order.into_iter().filter_map(|i| slots[i].take()));
}

fn sorted_indices(n: usize, cmp: &dyn Fn(usize, usize) -> std::cmp::Ordering) -> Vec<usize> {
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|a, b| cmp(*a, *b));
    order
}

/// The order names are listed in, for every controller: by the names' Unicode lowercase (Rust's
/// `to_lowercase`), then exactly (by code point) where those are the same; callers break a
/// tie of both by id. It is not the page's `localeCompare` (which follows the browser's
/// locale); the page takes this order when it runs the core.
pub fn name_order(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// The engines, in the page's order: by the name shown, and engines of one name by their ids,
/// both in [`name_order`] (the page's `nameOrder` of the name, then of the key).
pub fn engines(devices: &[Device]) -> Vec<&Device> {
    let mut v: Vec<&Device> = devices.iter().filter(|d| d.is_engine()).collect();
    sort_with(&mut v, |a, b| {
        name_order(
            &display_name(&a.shown_name()),
            &display_name(&b.shown_name()),
        )
        .then_with(|| name_order(&a.id, &b.id))
    });
    v
}

/// A URL's host and port (its authority, without user info), or `None` for text that is no
/// URL (no `scheme://`).
pub fn url_authority(address: &str) -> Option<&str> {
    let (scheme, rest) = address.split_once("://")?;
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority.rsplit('@').next()
}

/// The host of `host:port` (or of a bare host), or of a URL (the page's peers are keyed by
/// their `ws:` URLs).
pub fn address_host(address: &str) -> &str {
    if let Some(host) = url_authority(address) {
        if let Some(v6) = host.strip_prefix('[') {
            return v6.split(']').next().unwrap_or("");
        }
        return host.split(':').next().unwrap_or("");
    }
    if let Some(rest) = address.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    match address.matches(':').count() {
        1 => &address[..address.find(':').unwrap_or(address.len())],
        _ => address,
    }
}

/// Of the streams `named` (indices into `streams`, one at least, all of one name), the one a
/// subscription asking for `destination` is drawn on: the one at that address, else the first
/// by address. With it, how many streams it could be. [`routing`]'s rule, for the streams only
/// the phone hears (feature `phone`).
#[cfg(feature = "phone")]
fn pick_named(streams: &[KnownStream], mut named: Vec<usize>, destination: &str) -> (usize, usize) {
    if named.len() > 1 && !destination.is_empty() {
        let exact: Vec<usize> = named
            .iter()
            .copied()
            .filter(|&i| streams[i].destination == destination)
            .collect();
        if !exact.is_empty() {
            named = exact;
        }
    }
    sort_with(&mut named, |&a, &b| {
        streams[a].destination.cmp(&streams[b].destination)
    });
    (named[0], named.len())
}

/// The streams and routes of `engines` (in that order), as the page's `buildView` finds them.
pub fn routing(engines: &[&Device]) -> Routing {
    let mut streams: Vec<KnownStream> = Vec::new();
    // Where each key is in it.
    let mut at_key: sorted::SortedMap<String, usize> = sorted::SortedMap::new();
    let mut stream = |streams: &mut Vec<KnownStream>, name: &str, destination: &str| -> usize {
        let key = stream_key(name, destination);
        if let Some(i) = at_key.get(&key) {
            return *i;
        }
        at_key.insert(key.clone(), streams.len());
        streams.push(KnownStream {
            key,
            name: name.to_string(),
            destination: destination.to_string(),
            channels: None,
            encoding: String::new(),
            sample_rate: 0,
            hosts: Vec::new(),
            origin: String::new(),
            send_of: None,
            missing: false,
            described: false,
            silent: false,
            used: 0,
        });
        streams.len() - 1
    };
    // As the devices found (matrix::found_devices): what the first engine sees in the same place
    // adds nothing.
    let first = engines.first().map_or(&[][..], |p| &p.streams_seen[..]);
    for (n, p) in engines.iter().enumerate() {
        for (i, st) in p.streams_seen.iter().enumerate() {
            if n > 0 && first.get(i) == Some(st) {
                continue;
            }
            // An engine reports what was announced, and anyone on the network may announce any
            // channel count: a stream of more than can be received is left out, as a heard one
            // is (see `matrix`). The phone's own rule (feature `phone`).
            if cfg!(feature = "phone") && st.channels > MAX_STREAM_CHANNEL {
                continue;
            }
            let i = stream(&mut streams, &st.name, &st.destination);
            let s = &mut streams[i];
            if s.channels.is_none() {
                s.channels = Some(st.channels);
                s.encoding = st.encoding.clone();
                s.sample_rate = st.sample_rate;
                s.origin = st.origin.clone();
            }
            if !st.host.is_empty() && !s.hosts.contains(&st.host) {
                s.hosts.push(st.host.clone());
            }
        }
    }
    for (i, p) in engines.iter().enumerate() {
        for send in sends_of(p) {
            if send.destination.is_empty() || is_to_phone(p, send.id) {
                continue;
            }
            let at = stream(&mut streams, &send.name, &send.destination);
            let s = &mut streams[at];
            s.send_of = Some(i);
            if s.channels.is_none() {
                s.channels = Some(send.inputs.len() as u16);
            }
        }
    }
    let mut routes = BTreeMap::new();
    let mut matched_by = BTreeMap::new();
    for (i, p) in engines.iter().enumerate() {
        for sub in subscriptions_of(p) {
            let mut matched: Vec<usize> = streams
                .iter()
                .enumerate()
                .filter(|(_, s)| s.name == sub.name && !s.missing)
                .map(|(i, _)| i)
                .collect();
            if matched.len() > 1 && !sub.destination.is_empty() {
                let exact: Vec<usize> = matched
                    .iter()
                    .copied()
                    .filter(|&i| streams[i].destination == sub.destination)
                    .collect();
                if !exact.is_empty() {
                    matched = exact;
                }
            }
            if matched.is_empty() {
                let at = stream(&mut streams, &sub.name, "");
                streams[at].missing = true;
                streams[at].described |= by_description(&sub.adaptation);
                streams[at].silent |= sub.fine == Some(1);
                // All it has, by its description: one that was pasted is routed from here.
                let of = described_channels(&sub.adaptation);
                streams[at].channels = streams[at].channels.max(of);
                matched = vec![at];
            }
            sort_with(&mut matched, |&a, &b| {
                streams[a].destination.cmp(&streams[b].destination)
            });
            let at = matched[0];
            matched_by.insert((i, sub.id), (streams[at].key.clone(), matched.len()));
            for (ch, port) in &sub.map {
                if !is_output(port) {
                    continue;
                }
                streams[at].used = streams[at].used.max(*ch);
                routes
                    .entry((i, port.index))
                    .or_insert((streams[at].key.clone(), *ch));
            }
        }
        // What the Dante output blocks carry: by whose it is, as far as the engine hears that.
        for line in blocks::known(p) {
            for n in 1..=line.channels.len() as u16 {
                let Some(output) = blocks::output_of(line.number, n) else {
                    continue;
                };
                let Some((name, ch, to)) = blocks::plays(p, output) else {
                    continue;
                };
                let its = |s: &KnownStream| {
                    s.name == name && !s.missing && (to.is_empty() || s.destination == to)
                };
                let at = streams.iter().position(its).unwrap_or_else(|| {
                    let at = stream(&mut streams, &name, "");
                    streams[at].missing = true;
                    at
                });
                streams[at].used = streams[at].used.max(ch);
                routes.insert((i, output), (streams[at].key.clone(), ch));
            }
        }
    }
    // The page's order: by the device that sends each (an engine, in the engines' order; then
    // the other addresses; then the streams no engine sees), each device's by name.
    let order = |s: &KnownStream| -> (usize, String) {
        if s.described {
            (engines.len() + 1, String::new())
        } else if s.missing {
            (engines.len() + 2, String::new())
        } else if let Some(i) = s.send_of {
            (i, String::new())
        } else {
            (engines.len(), s.hosts.first().cloned().unwrap_or_default())
        }
    };
    sort_with(&mut streams, |a, b| {
        let (oa, ha) = order(a);
        let (ob, hb) = order(b);
        oa.cmp(&ob)
            .then_with(|| ha.cmp(&hb))
            .then_with(|| name_order(&display_name(&a.name), &display_name(&b.name)))
            .then_with(|| a.destination.cmp(&b.destination))
    });
    Routing {
        streams,
        routes,
        matched: matched_by,
    }
}

/// What a pick on the phone list asks of engine `d` (one of `devices`): output `output` fed
/// by `option`, a stream's channel (routePlan on), or by nothing (routePlan off of what feeds it
/// now; nothing to do when nothing does). None when `d` is not an engine of `devices`, or the
/// stream is not known.
pub fn feed_plan(
    devices: &[Device],
    d: &Device,
    output: u16,
    option: Option<&FeedOption>,
) -> Option<Plan> {
    let list = engines(devices);
    let i = list.iter().position(|e| e.id == d.id)?;
    let r = routing(&list);
    let plan = |key: &str, channel, on| {
        let (to, name) = key.split_once('|')?;
        let same = |s: &&KnownStream| s.name == name && !s.missing;
        let shared = r.streams.iter().filter(same).count() > 1;
        Some(route_planned(d, (name, to, shared), channel, output, on).map(|p| p.0))
    };
    match option {
        Some(o) => plan(&o.stream, o.channel, true),
        None => match r.routes.get(&(i, output)) {
            None => Some(Ok(Vec::new())),
            Some((key, ch)) => plan(key, *ch, false),
        },
    }
}

/// The label of a stream's channel, as the page's phone list gives it.
pub fn option_label(name: &str, channel: u16) -> String {
    format!("{} {channel}", display_name(name))
}

/// The pickers of engine `engines[i]`'s outputs (the page's phone list: "—", then each stream's
/// channels grouped by stream).
pub fn output_picks(engines: &[&Device], i: usize, routing: &Routing) -> Vec<OutputPick> {
    let groups: Vec<FeedGroup> = routing
        .streams
        .iter()
        .map(|s| FeedGroup {
            stream: s.key.clone(),
            options: (1..=s.count())
                .map(|ch| FeedOption {
                    stream: s.key.clone(),
                    channel: ch,
                    label: option_label(&s.name, ch),
                })
                .collect(),
        })
        .collect();
    let (outputs, _) = ports_of(engines[i]);
    outputs
        .into_iter()
        .map(|o| {
            let current = routing.routes.get(&(i, o.index)).and_then(|(key, ch)| {
                routing
                    .streams
                    .iter()
                    .find(|s| &s.key == key)
                    .map(|s| FeedOption {
                        stream: key.clone(),
                        channel: *ch,
                        label: option_label(&s.name, *ch),
                    })
            });
            OutputPick {
                output: o.index,
                label: o.name,
                current,
                groups: groups.clone(),
            }
        })
        .collect()
}

/// The pickers of an engine's send channels: one per channel of each send, over its inputs.
pub fn send_picks(d: &Device) -> Vec<SendPick> {
    let (_, inputs) = ports_of(d);
    let inputs: Vec<u16> = inputs.iter().map(|p| p.index).collect();
    sends_of(d)
        .into_iter()
        .flat_map(|s| {
            let inputs = inputs.clone();
            let name = s.name.clone();
            s.inputs
                .iter()
                .enumerate()
                .map(move |(k, &input)| SendPick {
                    send: s.id,
                    send_name: name.clone(),
                    channel: k as u16 + 1,
                    current: Some(input).filter(|i| *i != 0),
                    inputs: inputs.clone(),
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

// ---------------------------------------------------------------------
// Rows.

/// A clock role kept, from its priority1 (the page's `clockRole`).
pub(crate) fn clock_role_word(c: &DeviceClockEntry) -> &'static str {
    match c.priority1 {
        1 => "Primary",
        2 => "Backup",
        _ => "Auto",
    }
}

/// An alert's key: its device and its number, as the page's alert list keys it. A tap on it
/// opens the alert.
pub fn alert_key(d: &Device, a: &AlertEntry) -> String {
    format!("{}#{}", d.id, a.seq)
}

/// The clock as it runs, in one word (the page's `clockSummary` state).
pub(crate) fn clock_state_word(c: &DeviceClockEntry) -> &'static str {
    match c.clock.role {
        clock_role::LEADING => "Leader",
        clock_role::FOLLOWING if c.clock.locked => "Follower",
        clock_role::FOLLOWING => "Locking",
        clock_role::ALONE => "Free-run",
        clock_role::NONE => "Idle",
        _ => "",
    }
}

/// A device's health: attention for a fault, an alert at warn or fail, or a receiver graded
/// warn or fail; fine when read and none; unknown when not reachable or not read.
pub fn health_of(d: &Device) -> Health {
    if !d.reachable || d.engine.is_none() {
        return Health::Unknown;
    }
    if !d.device_states.is_empty() {
        return Health::Attention;
    }
    if !d.is_engine() {
        return Health::Fine;
    }
    let alerting = d.alerts.iter().any(|a| a.level >= 1);
    let grading = d
        .health
        .as_ref()
        .is_some_and(|h| h.links.iter().any(|l| l.grade >= 2));
    if alerting || grading {
        Health::Attention
    } else {
        Health::Fine
    }
}

/// The row of an AES70 device (engine or not).
pub fn device_row(d: &Device) -> DeviceRow {
    let (role, state) = match (&d.clock, d.reachable) {
        (Some(c), true) => (
            clock_role_word(c).to_string(),
            clock_state_word(c).to_string(),
        ),
        _ => (String::new(), String::new()),
    };
    let name = d.shown_name();
    DeviceRow {
        id: d.id.clone(),
        display_name: display_name(&name),
        name,
        kind: if d.is_engine() {
            DeviceKind::Engine
        } else {
            DeviceKind::Aes70
        },
        health: health_of(d),
        clock_role: role,
        clock_state: state,
        reachable: d.reachable,
    }
}

/// A Dante device an engine found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dante {
    pub id: String,
    pub host: String,
    pub name: String,
}

/// The Dante device's key.
pub fn dante_key(host: &str) -> String {
    format!("dante:{host}")
}

/// The Dante devices the engines found (capability bit 16), one per address; a Dante device's
/// name wins at its address.
pub fn dante_found(devices: &[Device]) -> Vec<Dante> {
    let mut out: Vec<Dante> = Vec::new();
    for d in devices.iter().filter(|d| d.is_engine()) {
        for f in &d.devices_found {
            if (f.caps >> caps::DANTE_FOUND) & 1 != 1 {
                continue;
            }
            let host = address_host(&f.address).to_string();
            if host.is_empty() {
                continue;
            }
            match out.iter_mut().find(|x| x.host == host) {
                Some(x) if is_blank(&x.name) => x.name = f.name.clone(),
                Some(_) => {}
                None => out.push(Dante {
                    id: dante_key(&host),
                    host,
                    name: f.name.clone(),
                }),
            }
        }
    }
    out
}

/// The AES70 addresses (`host:port`) the engines found that are no Dante device: what the
/// phone should mirror too.
pub fn aes70_found(devices: &[Device]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for d in devices.iter().filter(|d| d.is_engine()) {
        for f in &d.devices_found {
            if (f.caps >> caps::DANTE_FOUND) & 1 == 1 || f.address.is_empty() {
                continue;
            }
            if !out.iter().any(|(a, _): &(String, String)| a == &f.address) {
                out.push((f.address.clone(), f.name.clone()));
            }
        }
    }
    out
}

/// The line for an app that follows at most `most` of the devices the engines found, when
/// `passed_over` more were found that it may follow and does not (the phone's limit: a
/// device beyond it was dropped without a word); None when none was passed over. For the
/// foot of the device list.
pub fn found_not_shown_line(passed_over: usize, most: usize) -> Option<String> {
    (passed_over > 0).then(|| {
        format!(
            "{most} devices the engines found are shown; {passed_over} more are not (this app follows at most {most} found devices at once)"
        )
    })
}

/// The row of a Dante device found.
pub fn dante_row(x: &Dante) -> DeviceRow {
    let name = [&x.name, &x.host, &x.id]
        .into_iter()
        .find(|n| !is_blank(n))
        .cloned()
        .unwrap_or_default();
    DeviceRow {
        id: x.id.clone(),
        display_name: display_name(&name),
        name,
        kind: DeviceKind::Dante,
        health: Health::Unknown,
        clock_role: String::new(),
        clock_state: String::new(),
        reachable: true,
    }
}

/// Whether two mirrors are the same device: both read, with the same device ID (not zero).
fn same_device(a: &Device, b: &Device) -> bool {
    match (&a.info, &b.info) {
        (Some(x), Some(y)) => x.aid != [0; 16] && x.aid == y.aid,
        _ => false,
    }
}

/// Every device's row: the mirrors (one per device: a second address of a device already
/// listed is left out), then the Dante devices found; by name.
pub fn rows(devices: &[Device]) -> Vec<DeviceRow> {
    let mut out: Vec<DeviceRow> = Vec::new();
    for (i, d) in devices.iter().enumerate() {
        if devices[..i].iter().any(|e| same_device(e, d)) {
            continue;
        }
        out.push(device_row(d));
    }
    let mirrored: sorted::SortedSet<&str> = devices.iter().map(|d| address_host(&d.id)).inserted();
    for x in dante_found(devices) {
        if !mirrored.contains(x.host.as_str()) {
            out.push(dante_row(&x));
        }
    }
    sort_with(&mut out, |a, b| {
        name_order(&a.display_name, &b.display_name).then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// The alerts of a device in words: its faults, then its alerts.
fn alerts_of(d: &Device) -> Vec<String> {
    let mut out: Vec<String> = d
        .device_states
        .iter()
        .map(|s| {
            if s.text.is_empty() {
                format!("Fault: state {}", s.code)
            } else {
                format!("Fault: {}", s.text)
            }
        })
        .collect();
    out.extend(d.alerts.iter().map(|a| a.text.clone()));
    out
}

/// A device opened: its row; for an engine, its pickers (none while it is not reachable or not
/// read); its alerts. None when there is no such device.
pub fn detail(devices: &[Device], id: &str) -> Option<DeviceDetail> {
    if let Some(d) = devices.iter().find(|d| d.id == id) {
        let mut out = DeviceDetail {
            row: device_row(d),
            outputs: Vec::new(),
            sends: Vec::new(),
            alerts: alerts_of(d),
        };
        if d.is_engine() && d.reachable && d.endpoints.is_some() {
            let list = engines(devices);
            if let Some(i) = list.iter().position(|e| e.id == id) {
                let r = routing(&list);
                out.outputs = output_picks(&list, i, &r);
                out.sends = send_picks(d);
            }
        }
        return Some(out);
    }
    dante_found(devices)
        .into_iter()
        .find(|x| x.id == id)
        .map(|x| DeviceDetail {
            row: dante_row(&x),
            outputs: Vec::new(),
            sends: Vec::new(),
            alerts: Vec::new(),
        })
}

/// Whether the device is pinned: its patch file decides, so no pick is taken.
pub fn pinned(d: &Device) -> bool {
    d.info
        .as_ref()
        .is_some_and(|i| (i.state >> st::LOCKED) & 1 == 1)
}

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
mod tests;
