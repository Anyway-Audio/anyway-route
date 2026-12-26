// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Anyway Route's engine as a host of the device core's face (`anyway_control_face::Host`) and as
//! an engine (`EngineFacts`): the face reads the patch, the states and the engine's facts
//! through these, and asks for every edit as one `Change`, which the core applies and saves
//! before it answers. The face checks the input, the session's role and the hook before the core
//! sees a change; the core keeps its own rules (the patch's limits, a pinned patch) and answers
//! a refusal as the face's `Refused`.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex};

use anyway_control_face::numbers::{caps, clock_role};
use anyway_control_face::wire::{
    AlertEntry, ClockEntry, ClockPointEntry, EventEntry, FoundDeviceEntry, HealthEntry,
    LinkHealthEntry, OutputGroupEntry, StreamSeenEntry, WireTime,
};
use anyway_control_face::{
    Applied, Change, ChangeSource, ClockSettings, ClockStatus, DeviceFacts, DeviceLimits,
    DeviceState as FaceDeviceState, EndpointId, EngineFacts, FaceObject, FaceTime,
    Fine as FaceFine, History, HostCell, Latency, MapEntry as FaceMap, NewSender,
    Notice as FaceNotice, Page, PortRef, Ports, ReceiverConfig, ReceiverStatus,
    Refused as FaceRefused, SecondPath, SendFine as FaceSendFine, SenderConfig, SenderStatus,
    StreamFacts, StreamRef,
};
use anyway_stream_proto::sdp::Sdp;

use crate::core::outputs::OutputState;
use crate::core::{lock, Core, NewSend, Notice, Refused, Shared};
use crate::dante::document::LineError;
use crate::event_log::{LogEvent, EVENT_LOG_VERSION};
use crate::health::{identity_text, Alert, Grade};
use crate::history::face_time;
use crate::labels::LabelOf;
use crate::network::{ClockRole, ClockState, Timestamping};
use crate::patch::{
    ClockPin, MapEntry, PatchError, PathEntry, SendStream, Subscription, BACKUP_PRIORITY1,
    MAX_CHANNELS, MAX_SEND_CHANNELS, PRIMARY_PRIORITY1, SEND_PORT, SPEAKERS_BLOCK,
};
use crate::profile::Profile;
use crate::resolve::{Fine, Flags, State};
use crate::send_state::{SendFine, SendFlags, SendState};

pub use crate::core::ENGINE_CAPS;

/// What an engine keeps, in GetDeviceInfo; a subscription takes a stream of at most 64
/// channels, a send at most 8.
pub fn engine_limits(profile: Profile) -> DeviceLimits {
    DeviceLimits {
        max_senders: profile.sends() as u16,
        max_receivers: profile.subscriptions() as u16,
        max_channels_per_send: MAX_SEND_CHANNELS as u16,
        max_channels_per_receive: MAX_CHANNELS,
        history_size: crate::history::HISTORY_LEN as u16,
    }
}

/// The engine's priority2 as a computer's ordinary clock announces it (the device core's
/// defaults for an engine: priority1 250, priority2 128).
pub const ENGINE_PRIORITY2: u8 = 128;
/// An engine's priority1, when its clock has not said its own.
pub const ENGINE_PRIORITY1: u8 = 250;

/// A clock giving (now_ms, unix_ms): the engine's monotonic milliseconds and the wall clock.
pub type Clock = Arc<dyn Fn() -> (u64, u64) + Send + Sync>;

/// The core as the face holds it: the shared core and the engine's clock. The face calls the
/// core only through it, and never calls the device while inside it.
#[derive(Clone)]
pub struct CoreCell {
    pub core: Shared,
    pub clock: Clock,
}

impl HostCell for CoreCell {
    fn with<R>(&self, f: impl FnOnce(&mut dyn anyway_control_face::Host) -> R) -> R {
        let mut guard = lock(&self.core);
        let (now_ms, unix_ms) = (self.clock)();
        let mut host = EngineHost {
            core: &mut guard,
            now: face_time(now_ms, unix_ms),
        };
        f(&mut host)
    }
}

/// The core, with the time the face is called at.
struct EngineHost<'a> {
    core: &'a mut Core,
    now: FaceTime,
}

fn line_refused(e: LineError) -> FaceRefused {
    match e {
        LineError::TooManyLines { .. }
        | LineError::TooManySources { .. }
        | LineError::LinesPast { .. }
        | LineError::SourcesPast { .. }
        | LineError::NoRoom { .. } => FaceRefused::TooMany,
        LineError::NotSaved(_) => FaceRefused::NotSaved,
        LineError::UnknownLine | LineError::UnknownChannel(_) => FaceRefused::Unknown,
        LineError::BadChannels(_)
        | LineError::BadDelay(_)
        | LineError::BadChain
        | LineError::NotThatOne
        | LineError::NoSource(_) => FaceRefused::OutOfRange,
        LineError::BadText(_)
        | LineError::NoIdentity
        | LineError::Loop
        | LineError::Unreadable(_)
        | LineError::Empty
        | LineError::Moved(_)
        | LineError::Ahead => FaceRefused::BadText,
        LineError::TooLong { .. } => FaceRefused::TooLong,
        LineError::NotHere => FaceRefused::NotImplemented,
        LineError::Paired(_)
        | LineError::Looking(_)
        | LineError::NoAddress
        | LineError::OtherSystem(_)
        | LineError::SameAddress(_)
        | LineError::NotCarrier(_)
        | LineError::Namesake { .. }
        | LineError::Newer(_) => FaceRefused::Failed,
    }
}

/// A refusal of the core as the face answers it.
pub fn refused(e: Refused) -> FaceRefused {
    match e {
        Refused::NotSaved(_) => FaceRefused::NotSaved,
        // The engine's patch is fixed by its file (--pinned): locked, as a controller's lock would.
        Refused::Pinned => FaceRefused::Locked,
        // A pin the engine could not honour: it runs no clock that may serve.
        Refused::CannotServe => FaceRefused::NotImplemented,
        Refused::Line(e) => line_refused(e),
        // The face checks a list before the core sees it: only the engine's own code gets here.
        Refused::BadLeaders(_) => FaceRefused::BadText,
        // A hardware device's ports (the face answers InvalidRequest before this: the device
        // does not say its ports are settable).
        Refused::Patch(PatchError::PortsFixed) => FaceRefused::NotImplemented,
        Refused::Held { .. }
        | Refused::NoRoom { .. }
        | Refused::Patch(
            PatchError::TooMany(_) | PatchError::TooManySends(_) | PatchError::TooManyRoutes,
        ) => FaceRefused::TooMany,
        // A take made up on what an output played, which it no longer plays. The face has no
        // refusal of its own for it yet (its `Changed` comes with the take's call over AES70).
        Refused::Patch(PatchError::Changed(_)) => FaceRefused::Failed,
        Refused::Patch(
            PatchError::EmptyName
            | PatchError::BadStreamName(_)
            | PatchError::EmptyText(_)
            | PatchError::BadText(_)
            | PatchError::DuplicateSendName,
        ) => FaceRefused::BadText,
        Refused::Patch(PatchError::TooLong(_)) => FaceRefused::TooLong,
        Refused::Patch(
            PatchError::BadId(_) | PatchError::InputsFixed | PatchError::OutputsFixed,
        ) => FaceRefused::Failed,
        Refused::Patch(
            PatchError::UnknownId(_)
            | PatchError::UnknownOutput(_)
            | PatchError::DuplicateOutputInMap(_)
            | PatchError::DuplicateOutputInTake(_)
            | PatchError::BadChannel(_)
            | PatchError::UnknownSource(_)
            | PatchError::BadSources
            | PatchError::BadGroup(_)
            | PatchError::BadPort,
        ) => FaceRefused::OutOfRange,
    }
}

/// A subscription as the face keeps a receiver.
pub fn receiver_config(s: &Subscription) -> ReceiverConfig {
    ReceiverConfig {
        label: s.label.clone(),
        enabled: s.enabled,
        stream: StreamRef {
            name: s.name.clone(),
            identity: s.identity.clone(),
            sdp: s.paths.first().and_then(|p| p.sdp.clone()),
        },
        map: s
            .map
            .iter()
            .map(|m| FaceMap {
                channel: m.channel,
                output: m.output,
            })
            .collect(),
        redundant_set: s.redundant_set,
        second_path: s.paths.get(1).map(|p| SecondPath {
            endpoint: EndpointId(p.endpoint),
            sdp: p.sdp.clone(),
        }),
    }
}

fn face_fine(f: Fine) -> FaceFine {
    match f {
        Fine::Disabled => FaceFine::Disabled,
        Fine::Missing => FaceFine::Missing,
        Fine::Found => FaceFine::Found,
        Fine::Receiving => FaceFine::Receiving,
        Fine::Conflict => FaceFine::Conflict,
        Fine::FormatMismatch => FaceFine::FormatMismatch,
        Fine::NoOutputDevice => FaceFine::NoOutputDevice,
        Fine::NoOutputs => FaceFine::NoOutputs,
        Fine::Held => FaceFine::Held,
    }
}

/// A subscription's flags as the register's bits.
pub fn flag_bits(f: &Flags) -> u16 {
    use anyway_control_face::numbers::flags as n;
    [
        (f.unit_replaced, n::UNIT_REPLACED),
        (f.renamed, n::RENAMED),
        (f.clock_holdover, n::CLOCK_HOLDOVER),
        (f.clock_changed, n::CLOCK_CHANGED),
        (f.stream_clock, n::STREAM_CLOCK),
        (f.second_path_not_played, n::SECOND_PATH_NOT_PLAYED),
        (f.name_conflict, n::NAME_CONFLICT),
        (f.first_path_down, n::FIRST_PATH_DOWN),
        (f.second_path_down, n::SECOND_PATH_DOWN),
        (f.resyncing, n::RESYNCING),
        (f.channels_missing, n::CHANNELS_MISSING),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .fold(0, |bits, (_, bit)| bits | bit)
}

/// A subscription's state as the face reads a receiver's status.
pub fn receiver_status(st: &State) -> ReceiverStatus {
    ReceiverStatus {
        fine: face_fine(st.fine),
        flags: flag_bits(&st.flags),
        last_heard_unix_ms: st.last_heard_unix_ms.unwrap_or(0),
        delay_ms: st.delay_ms.unwrap_or(0.0),
        counters: st.counters,
    }
}

fn face_send_fine(f: SendFine) -> FaceSendFine {
    match f {
        SendFine::Disabled => FaceSendFine::Disabled,
        SendFine::Sending => FaceSendFine::Sending,
        SendFine::Opening => FaceSendFine::Opening,
        SendFine::NeedsWired => FaceSendFine::NeedsWired,
        SendFine::NoNetwork => FaceSendFine::NoNetwork,
        SendFine::NoClock => FaceSendFine::NoClock,
        SendFine::NoSource => FaceSendFine::NoSource,
        SendFine::SourceMissing => FaceSendFine::SourceMissing,
        SendFine::Failed => FaceSendFine::Failed,
        SendFine::Unsupported => FaceSendFine::Unsupported,
        SendFine::Conflict => FaceSendFine::Conflict,
        SendFine::NameConflict => FaceSendFine::NameConflict,
        SendFine::Held => FaceSendFine::Held,
    }
}

/// A send's flags as the register's bits.
pub fn send_flag_bits(f: &SendFlags) -> u16 {
    use anyway_control_face::numbers::send_flags as n;
    [
        (f.high_latency, n::HIGH_LATENCY),
        (f.own_clock, n::OWN_CLOCK),
        (f.packets_failing, n::PACKETS_FAILING),
        (f.serving_clock, n::SERVING_CLOCK),
        (f.name_taken, n::NAME_TAKEN),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .fold(0, |bits, (_, bit)| bits | bit)
}

/// A send as the face keeps a sender.
pub fn sender_config(s: &SendStream) -> SenderConfig {
    SenderConfig {
        name: s.name.clone(),
        enabled: s.enabled,
        uid: s.uid.clone(),
        format: anyway_control_face::SendFormat {
            encoding: s.format.encoding.clone(),
            sample_rate: s.format.sample_rate,
            frames_per_packet: s.format.frames_per_packet,
        },
        group: s.group,
        port: s.port,
        session: u32::try_from(s.session_id).unwrap_or(u32::MAX),
        sources: s.sources.clone(),
    }
}

/// A send's state as the face reads a sender's status.
pub fn sender_status(st: &SendState) -> SenderStatus {
    SenderStatus {
        fine: face_send_fine(st.fine),
        flags: send_flag_bits(&st.flags),
        sdp: st.sdp.clone(),
        counters: st.counters,
        generation: st.generation,
    }
}

fn role_number(r: ClockRole) -> u8 {
    match r {
        ClockRole::None => clock_role::NONE,
        ClockRole::Leading => clock_role::LEADING,
        ClockRole::Following => clock_role::FOLLOWING,
        ClockRole::Alone => clock_role::ALONE,
    }
}

/// A clock state as the face carries it: unknown fields 0 or empty, their bits clear.
pub fn clock_entry(c: &ClockState) -> ClockEntry {
    use anyway_control_face::numbers::clock_known as k;
    let mut e = ClockEntry {
        domain: c.domain,
        role: role_number(c.role),
        locked: c.locked,
        ..ClockEntry::default()
    };
    if let Some(id) = &c.leader {
        e.known |= k::LEADER_IDENTITY;
        e.leader_identity = id.clone();
    }
    if let Some(q) = c.leader_quality {
        e.known |= k::LEADER_QUALITY;
        (e.leader_priority1, e.leader_class) = (q.priority1, q.class);
        (e.leader_accuracy, e.leader_variance) = (q.accuracy, q.variance);
    }
    if let Some(id) = &c.own_identity {
        e.known |= k::OWN_IDENTITY;
        e.own_identity = id.clone();
    }
    if let Some(d) = c.own_dataset {
        e.known |= k::OWN_DATASET;
        (e.own_priority1, e.own_priority2) = (d.quality.priority1, d.priority2);
        (e.own_class, e.own_accuracy) = (d.quality.class, d.quality.accuracy);
        e.own_variance = d.quality.variance;
    }
    if let Some(ns) = c.offset_ns {
        e.known |= k::OFFSET;
        e.offset_ns = ns;
    }
    if let Some(ns) = c.jitter_ns {
        e.known |= k::JITTER;
        e.jitter_ns = ns;
    }
    if let Some(v) = c.steadiness {
        e.known |= k::STEADINESS;
        e.steadiness = v;
    }
    if let Some(t) = c.timestamping {
        e.known |= k::TIMESTAMPING;
        e.timestamping = match t {
            Timestamping::Software => 1,
            Timestamping::Hardware => 2,
        };
    }
    e
}

/// The engine's clock settings as kept: its domain, the priority1 its role announces (the
/// patch's `clock_role`: [`PRIMARY_PRIORITY1`], [`BACKUP_PRIORITY1`], or for automatic the
/// engine's own, as its clock says it or [`ENGINE_PRIORITY1`]) and its priority2. What the clock
/// announces now is in the clock entry's own dataset: the two differ until the engine applies
/// a role just set. The engine never leads only when its clock is run that way, which it does
/// not say here.
pub fn clock_settings(c: &ClockState, pin: ClockPin) -> ClockSettings {
    let own = c.own_dataset.map(|d| d.quality.priority1);
    let auto = own
        .filter(|p| ![PRIMARY_PRIORITY1, BACKUP_PRIORITY1].contains(p))
        .unwrap_or(ENGINE_PRIORITY1);
    ClockSettings {
        domain: c.domain,
        priority1: pin.priority1().unwrap_or(auto),
        priority2: c.own_dataset.map_or(ENGINE_PRIORITY2, |d| d.priority2),
        never_lead: false,
    }
}

fn wire_time(unix_ms: u64) -> WireTime {
    face_time(0, unix_ms).into()
}

pub fn alert_entry(a: &Alert) -> AlertEntry {
    AlertEntry {
        seq: a.seq,
        kind: a.kind.number(),
        level: a.level().number(),
        endpoint: a.about(),
        since: wire_time(a.since_unix_ms),
        text: a.text.clone(),
    }
}

pub fn event_entry(e: &LogEvent) -> EventEntry {
    EventEntry {
        seq: e.seq,
        time: wire_time(e.unix_ms),
        version: EVENT_LOG_VERSION,
        kind: e.kind.number(),
        endpoint: e.endpoint,
        source: (&e.who).into(),
        text: e.kind.text(),
    }
}

/// A description as the face reads it: the first stream's channels, the widest stream's, the
/// encoding, rate and packet time.
pub fn stream_facts(sdp: &str) -> Option<StreamFacts> {
    let parsed = Sdp::parse(sdp).ok()?;
    let streams = parsed.streams();
    let first = streams.first()?;
    let packet_time_us = match first.sample_rate {
        0 => 0,
        rate => (u64::from(first.frames_per_packet) * 1_000_000 / u64::from(rate)) as u32,
    };
    Some(StreamFacts {
        channels: first.channels,
        widest: streams.iter().map(|s| s.channels).max().unwrap_or(0),
        encoding: first.encoding.name().to_string(),
        sample_rate: first.sample_rate,
        packet_time_us,
    })
}

/// Whether `id` is a send's endpoint (else a subscription's or a path's).
fn is_send(core: &Core, id: u32) -> bool {
    core.patch().send(id).is_some()
}

/// Applies one change to the core, at `now`, for the session whose peer is `peer` (None: the
/// engine's own code, or a session inside this process).
pub(crate) fn edit(
    core: &mut Core,
    now: &FaceTime,
    change: Change,
    peer: Option<SocketAddr>,
) -> Result<Applied, FaceRefused> {
    let (now_ms, unix_ms) = (now.mono_ms, now.epoch_ms());
    let r: Result<Applied, Refused> = {
        let done = |r: Result<(), Refused>| r.map(|()| Applied::Done);
        match change {
            Change::Rename(name) => done(core.set_name(unix_ms, name)),
            Change::SetDeviceRole(l) => done(core.set_location(unix_ms, l)),
            Change::AddReceiver(r) => {
                let id = core.patch().next_id();
                let follow = core.follow_of(&r.stream.name, r.stream.sdp.as_deref());
                let sub = Subscription {
                    id,
                    follow: Some(follow),
                    label: r.label,
                    name: r.stream.name,
                    identity: r.stream.identity,
                    enabled: r.enabled,
                    last_ptp: false,
                    redundant_set: r.redundant_set,
                    map: r
                        .map
                        .iter()
                        .map(|m| MapEntry {
                            output: m.output,
                            channel: m.channel,
                        })
                        .collect(),
                    paths: vec![PathEntry {
                        endpoint: id,
                        sdp: r.stream.sdp,
                    }],
                };
                core.add(now_ms, unix_ms, sub)
                    .map(|id| Applied::Endpoint(EndpointId(id)))
            }
            Change::AddPath { id, sdp } => core
                .add_path(now_ms, unix_ms, id.0, sdp)
                .map(|e| Applied::Endpoint(EndpointId(e))),
            Change::Remove(id) if is_send(core, id.0) => {
                done(core.remove_send(now_ms, unix_ms, id.0))
            }
            Change::Remove(id) => done(core.remove(now_ms, unix_ms, id.0)),
            Change::RemovePath(endpoint) => done(core.remove_path(now_ms, unix_ms, endpoint.0)),
            Change::SetMap { id, map } => {
                let map = map
                    .iter()
                    .map(|m| MapEntry {
                        output: m.output,
                        channel: m.channel,
                    })
                    .collect();
                done(core.set_map(now_ms, unix_ms, id.0, map))
            }
            Change::SetEnabled { id, on } if is_send(core, id.0) => {
                done(core.set_send_enabled(now_ms, unix_ms, id.0, on))
            }
            Change::SetEnabled { id, on } => done(core.set_enabled(now_ms, unix_ms, id.0, on)),
            Change::SetLabel { id, label } if is_send(core, id.0) => {
                done(core.rename_send(now_ms, unix_ms, id.0, label))
            }
            Change::SetLabel { id, label } => done(core.set_label(now_ms, unix_ms, id.0, label)),
            Change::SetSource { id, stream } => {
                done(core.set_source(now_ms, unix_ms, id.0, stream.name, stream.sdp))
            }
            // Of the address asked for, only a unicast one is taken (the face has checked it is
            // the session's own, or the session may administer): the send is that session's,
            // and goes to its port, 5004 when none is asked. A group, port or session id asked
            // of a multicast send is the engine's to pick, as before.
            Change::AddSender { sender, at } => {
                let NewSender {
                    name,
                    enabled,
                    sources,
                } = sender;
                let s = NewSend {
                    name,
                    sources,
                    enabled,
                };
                match at.group.filter(|g| !g.is_multicast()) {
                    Some(to) => {
                        // Only to the session's own address (asked first, in may_send_to;
                        // checked again here, as this is where the send is made).
                        let Some(session) =
                            peer.filter(|p| p.ip().to_canonical() == std::net::IpAddr::V4(to))
                        else {
                            return Err(FaceRefused::NotImplemented);
                        };
                        let to = SocketAddrV4::new(to, at.port.unwrap_or(SEND_PORT));
                        core.add_unicast_send(now_ms, unix_ms, s, to, session)
                    }
                    None => core.add_send(now_ms, unix_ms, s),
                }
                .map(|id| Applied::Endpoint(EndpointId(id)))
            }
            Change::SetSenderSources { id, sources } => {
                done(core.set_send_sources(now_ms, unix_ms, id.0, sources))
            }
            Change::RepickGroup(id) => {
                core.repick_send_group(now_ms, unix_ms, id.0)
                    .map(|group: Ipv4Addr| {
                        let port = core.patch().send(id.0).map_or(0, |s| s.port);
                        Applied::Destination(format!("{group}:{port}"))
                    })
            }
            Change::SetPortName { port, name } => {
                let (output, index) = match port {
                    PortRef::Output(n) => (true, n),
                    PortRef::Input(n) => (false, n),
                };
                done(core.set_port_name(unix_ms, output, index, name))
            }
            // A virtual card's: the face has checked it is the port after the last (AddPort) or
            // the last (DeletePort).
            Change::AddPort { port, name } => {
                let output = matches!(port, PortRef::Output(_));
                core.add_port(now_ms, unix_ms, output, name)
                    .map(|_| Applied::Done)
            }
            Change::DeletePort(port) => {
                let output = matches!(port, PortRef::Output(_));
                done(core.delete_port(now_ms, unix_ms, output))
            }
            // The clock's role, as the priority1 it announces: pinned primary, pinned backup or
            // automatic (the engine's own). The domain is the program's option and the
            // priority2 the engine's own: only the values in force are taken with it, and it
            // may always lead (`never_lead` false); any other value is out of range.
            Change::SetClock(s) => {
                let c = core.clock();
                let pin = ClockPin::from_priority1(s.priority1, ENGINE_PRIORITY1)
                    .filter(|_| s.domain == c.domain)
                    .filter(|_| s.priority2 == ENGINE_PRIORITY2 && !s.never_lead);
                match pin {
                    Some(pin) => done(core.set_clock_pin(unix_ms, pin)),
                    None => return Err(FaceRefused::OutOfRange),
                }
            }
            // A Label on one of the face's objects, kept beside the patch file.
            Change::SetObjectLabel { object, label } => match label_of(object) {
                Some(of) => done(core.set_object_label(unix_ms, of, label)),
                None => return Err(FaceRefused::NotImplemented),
            },
            // The engine's PTP guards (AnywayEngine class version 3). The face has checked the
            // identities and that the step is the one held; the core checks again.
            Change::SetTrustedLeaders(list) => done(core.set_trusted_leaders(unix_ms, list)),
            Change::MoveSpeakers { id } => match core.move_speakers(id) {
                true => Ok(Applied::Done),
                false => return Err(FaceRefused::OutOfRange),
            },
            Change::AcceptStep { by_ns } => match core.accept_step(unix_ms, by_ns) {
                Ok(true) => Ok(Applied::Done),
                Ok(false) => return Err(FaceRefused::OutOfRange),
                Err(e) => Err(e),
            },
            // Not kept by the engine: it keeps no link offset; it has no phantom power; it is
            // restarted by its service manager, and its patch file is its own to reset.
            _ => return Err(FaceRefused::NotImplemented),
        }
    };
    r.map_err(refused)
}

/// The core's name for one of the face's objects; None for an object a later face adds.
fn label_of(object: FaceObject) -> Option<LabelOf> {
    match object {
        FaceObject::Streams => Some(LabelOf::Streams),
        FaceObject::Device => Some(LabelOf::Device),
        FaceObject::Engine => Some(LabelOf::Engine),
        _ => None,
    }
}

/// Whether the session `src` may have the send `change` asks for: a send to a unicast address
/// only to the session's own peer address (IPv4, or IPv4-mapped IPv6), whatever its role (no
/// administrator names another host's: the engine is no reflector), else `PermissionDenied`.
/// Every other change is allowed, as the face's default hook allows it.
fn may_send_to(src: &ChangeSource, change: &Change) -> Result<(), anyway_control_device::Refusal> {
    let Change::AddSender { at, .. } = change else {
        return Ok(());
    };
    let Some(to) = at.group.filter(|g| !g.is_multicast()) else {
        return Ok(());
    };
    let own = src
        .grant
        .peer
        .is_some_and(|p| p.ip().to_canonical() == std::net::IpAddr::V4(to));
    if own {
        Ok(())
    } else {
        Err(anyway_control_device::Refusal::PermissionDenied)
    }
}

impl anyway_control_face::Host for EngineHost<'_> {
    /// The engine takes only a unicast address (and its port) from a send's adaptation data:
    /// a send for the session that asks, to its own address (see [`edit`] and
    /// [`may_send_to`]). Any other text is not read, as before.
    fn takes_unicast_send_address(&self) -> bool {
        true
    }

    /// A send to a unicast address goes only to the asking session's own address
    /// ([`may_send_to`]).
    fn authorize(
        &self,
        src: &ChangeSource,
        change: &Change,
    ) -> Result<(), anyway_control_device::Refusal> {
        may_send_to(src, change)
    }

    /// The Label set on the object, kept by the core beside the patch file.
    fn object_label(&self, object: FaceObject) -> Option<String> {
        label_of(object)
            .and_then(|of| self.core.object_label(of))
            .map(str::to_string)
    }

    /// The OCP.1 port, the DNS-SD name announced and the interface served on, as the program
    /// told the core; before it has, no port and no interface.
    fn control_network(&self) -> anyway_control_face::ControlNetworkFacts {
        self.core.control_network().clone()
    }

    fn instance(&self) -> Option<[u8; 16]> {
        self.core.instance()
    }

    fn info(&self) -> DeviceFacts {
        let identity = self.core.identity();
        // A virtual card's ports are set over AES70 (AddPort, DeletePort); a hardware device's
        // are fixed.
        let settable = if self.core.patch().card.is_some() {
            1 << caps::SETTABLE_PORTS
        } else {
            0
        };
        DeviceFacts {
            aid: identity.aid,
            caps: identity.caps | settable,
            state: self.core.state_bits(),
            boot_counter: 0,
            restart_count: 0,
            uptime_s: self.now.mono_ms.saturating_sub(self.core.opened_ms()) / 1000,
            limits: engine_limits(self.core.patch().profile),
            updating: false,
        }
    }

    fn now(&self) -> FaceTime {
        self.now.clone()
    }

    fn name(&self) -> &str {
        &self.core.patch().name
    }

    fn device_role(&self) -> &str {
        &self.core.patch().location
    }

    fn receivers(&self, f: &mut dyn FnMut(EndpointId, &ReceiverConfig, Option<&ReceiverStatus>)) {
        for s in &self.core.patch().subscriptions {
            let status = self.core.state(s.id).map(receiver_status);
            f(EndpointId(s.id), &receiver_config(s), status.as_ref());
        }
    }

    fn senders(&self, f: &mut dyn FnMut(EndpointId, &SenderConfig, Option<&SenderStatus>)) {
        for s in &self.core.patch().sends {
            let status = self.core.send_state(s.id).map(sender_status);
            f(EndpointId(s.id), &sender_config(s), status.as_ref());
        }
    }

    fn ports(&self) -> Ports<'_> {
        // A virtual card's channels in use; the names past them are kept for routes on channels
        // removed, and are not ports.
        Ports {
            outputs: self.core.patch().active_outputs(),
            inputs: self.core.patch().active_inputs(),
        }
    }

    /// Those of the computer's other sound outputs, after the card's, by their own numbers.
    fn more_outputs(&self, f: &mut dyn FnMut(u16, &str)) {
        for (known, names) in self.core.listed_outputs() {
            for (number, name) in (known.first()..).zip(names) {
                f(number, name);
            }
        }
    }

    fn device_states(&self) -> &[FaceDeviceState] {
        self.core.face_device_states()
    }

    fn clock(&self) -> Option<ClockStatus> {
        let c = self.core.clock();
        Some(ClockStatus {
            entry: clock_entry(c),
            settings: clock_settings(c, self.core.clock_pin()),
        })
    }

    /// The engine keeps no link offset and does not know a send's input latency: none.
    fn latencies(&self, _f: &mut dyn FnMut(EndpointId, Latency)) {}

    fn stream_facts(&self, sdp: &str) -> Option<StreamFacts> {
        stream_facts(sdp)
    }

    fn apply(
        &mut self,
        now: FaceTime,
        src: &ChangeSource,
        change: Change,
    ) -> Result<Applied, FaceRefused> {
        self.now = now.clone();
        // Its history lines and events carry who made it.
        self.core.made_by(src.source(), |core| {
            edit(core, &now, change, src.grant.peer)
        })
    }

    fn take_notices(&mut self, out: &mut Vec<FaceNotice>) {
        for n in self.core.take_notices() {
            let more: &[FaceNotice] = match n {
                Notice::Endpoints => &[FaceNotice::Endpoints],
                // A stream's own flag follows the sends.
                Notice::Sends => &[FaceNotice::Endpoints, FaceNotice::StreamsSeen],
                Notice::Status(_) | Notice::SendStatus(_) => &[FaceNotice::Status],
                Notice::Device => &[FaceNotice::DeviceStates],
                Notice::History(_) => &[FaceNotice::History],
                Notice::StreamsSeen => &[FaceNotice::StreamsSeen],
                Notice::Engines => &[FaceNotice::DevicesFound],
                Notice::Clock => &[FaceNotice::Clock],
                Notice::ClockGuards => &[FaceNotice::ClockGuards],
                Notice::Alerts => &[FaceNotice::Alerts],
                Notice::Event(_) => &[FaceNotice::Event],
                Notice::Ports => &[FaceNotice::Ports],
                // Told over AES70 with AnywayEngine's class version 5.
                Notice::Lines => &[],
            };
            for m in more {
                if !out.contains(m) {
                    out.push(*m);
                }
            }
        }
    }

    fn history(&self) -> &History {
        self.core.history().ring()
    }

    fn engine(&self) -> Option<&dyn EngineFacts> {
        Some(self)
    }
}

impl EngineFacts for EngineHost<'_> {
    fn streams_seen(&self, start: u32, count: u16, out: &mut Vec<StreamSeenEntry>) -> Page {
        let (page, total) = self
            .core
            .streams_seen_page(start as usize, usize::from(count));
        out.extend(page.into_iter().map(|(s, own)| StreamSeenEntry {
            name: s.name,
            origin: s.origin.to_string(),
            session_id: s.session_id,
            host: s.host.to_string(),
            destination: format!("{}:{}", s.destination, s.port),
            channels: s.channels,
            encoding: s.encoding.to_string(),
            sample_rate: s.sample_rate,
            packet_time_us: s.packet_time_us,
            own,
        }));
        Page {
            total: total as u32,
            generation: self.core.generations().0,
        }
    }

    fn devices_found(&self, start: u32, count: u16, out: &mut Vec<FoundDeviceEntry>) -> Page {
        let found = self.core.engines();
        out.extend(
            found
                .iter()
                .skip(start as usize)
                .take(usize::from(count))
                .map(|e| FoundDeviceEntry {
                    name: e.name.clone(),
                    ws_url: e.ws_url.clone(),
                    address: e.address.clone(),
                    aid: e.aid,
                    caps: e.caps,
                }),
        );
        Page {
            total: found.len() as u32,
            generation: self.core.generations().1,
        }
    }

    fn web_url(&self) -> &str {
        self.core.web_url()
    }

    fn metrics_url(&self) -> &str {
        self.core.metrics_url()
    }

    fn alerts(&self, out: &mut Vec<AlertEntry>) {
        out.extend(self.core.health().alerts().iter().map(alert_entry));
    }

    fn health(&self) -> HealthEntry {
        let h = self.core.health();
        let c = h.clock_summary();
        let mut e = HealthEntry {
            leader_changes: c.leader_changes,
            ..HealthEntry::default()
        };
        if let Some(d) = c.path_delay_ns {
            e.known |= 1;
            e.path_delay_ns = d;
        }
        if let Some((lo, hi)) = c.offset_range_ns {
            e.known |= 2;
            (e.offset_min_ns, e.offset_max_ns) = (lo, hi);
        }
        if let Some((lo, hi)) = c.jitter_range_ns {
            e.known |= 4;
            (e.jitter_min_ns, e.jitter_max_ns) = (lo, hi);
        }
        e.links = self
            .core
            .patch()
            .subscriptions
            .iter()
            .map(|s| {
                let l = h.link_summary(s.id).unwrap_or_default();
                LinkHealthEntry {
                    endpoint: s.id,
                    grade: l.grade.map_or(0, Grade::number),
                    known: u16::from(l.headroom_ms.is_some()),
                    lost: l.lost,
                    late: l.late,
                    resyncs: l.resyncs,
                    missing_seconds: l.missing_s,
                    headroom_ms: l.headroom_ms.unwrap_or(0.0) as f32,
                    missing_total: l.missing_total,
                }
            })
            .collect();
        e
    }

    fn clock_history(&self, count: u16, out: &mut Vec<ClockPointEntry>) {
        out.extend(
            self.core
                .health()
                .clock_history()
                .take(usize::from(count))
                .map(|p| {
                    let mut e = ClockPointEntry {
                        time: wire_time(p.unix_ms),
                        role: role_number(p.role),
                        locked: p.locked,
                        ..ClockPointEntry::default()
                    };
                    if let Some(v) = p.offset_ns {
                        e.known |= 1;
                        e.offset_ns = v;
                    }
                    if let Some(v) = p.path_delay_ns {
                        e.known |= 2;
                        e.path_delay_ns = v;
                    }
                    if let Some(v) = p.jitter_ns {
                        e.known |= 4;
                        e.jitter_ns = v;
                    }
                    if let Some(l) = &p.leader {
                        e.known |= 8;
                        e.leader = identity_text(l);
                    }
                    e
                }),
        );
    }

    fn events(&self, start: u32, count: u16, out: &mut Vec<EventEntry>) -> Page {
        let log = self.core.events();
        out.extend(
            log.newest(usize::MAX)
                .skip(start as usize)
                .take(usize::from(count))
                .map(event_entry),
        );
        Page {
            total: log.len() as u32,
            generation: log.newest(1).next().map_or(0, |e| e.seq as u32),
        }
    }

    fn events_since(&self, seq: u64, out: &mut Vec<EventEntry>) {
        out.extend(self.core.events().since(seq).map(event_entry));
    }

    /// The trusted-leader list the core keeps, which the engine gives its clocks.
    fn trusted_leaders(&self, out: &mut Vec<String>) -> bool {
        match self.core.trusted_leaders() {
            Some(list) => {
                out.extend(list.iter().cloned());
                true
            }
            None => false,
        }
    }

    /// The step the engine read as held on its clocks (the engine's own domain's first).
    fn step_held(&self) -> Option<i64> {
        self.core.step_held()
    }

    fn output_groups(&self, out: &mut Vec<OutputGroupEntry>) {
        let more = self.core.output_groups();
        if more.is_empty() {
            return;
        }
        // With one device there is nothing to tell apart; with more, the card is a group too.
        let card = self.core.patch();
        out.push(OutputGroupEntry {
            first: 1,
            channels: card.active_outputs().len() as u16,
            name: self.core.card_word().to_string(),
            state: if self.core.card_away() { 2 } else { 1 },
            ..OutputGroupEntry::default()
        });
        out.extend(more.into_iter().map(|g| {
            let speakers = g.block == SPEAKERS_BLOCK;
            let (next_id, next) = g.next.unwrap_or_default();
            OutputGroupEntry {
                first: g.first,
                channels: g.channels,
                kind: if speakers { 1 } else { 2 },
                name: g.name,
                now: if speakers { g.now } else { String::new() },
                next,
                next_id,
                state: match g.state {
                    _ if !g.there => 2,
                    OutputState::Failed(_) => 3,
                    OutputState::Plays => 1,
                    OutputState::Ready => 0,
                },
            }
        }));
    }
}

/// The core shared with its lock, as the tests and the program hold it.
pub fn cell(core: Shared, clock: Clock) -> CoreCell {
    CoreCell { core, clock }
}

/// For a host that is only the core (a test, say): the core behind a plain mutex.
pub type SharedCore = Arc<Mutex<Core>>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::NewPatch;
    use crate::send_state::SendRules;
    use crate::store::Store;
    use anyway_control_face::SendAt;

    /// `edit` itself (the hook not asked) makes a send to a unicast address only to the
    /// asking session's own: the check where the send is made, not only in `may_send_to`.
    #[test]
    fn edit_makes_a_send_to_a_unicast_address_only_to_the_sessions_own() {
        let d = std::env::temp_dir().join(format!("anyway-route-host-edit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let mut core = Core::open_with(
            Store::at(d.join("patch.toml")),
            None,
            NewPatch {
                name: "Anyway Route test".into(),
                device: None,
                outputs: vec!["Out 1".into()],
                input_device: Some("Example Input".into()),
                inputs: vec!["In 1".into(), "In 2".into()],
                send_name: String::new(),
                card: None,
            },
            SendRules::default(),
            true,
            0,
            1_000,
        );
        let ask = |group: [u8; 4]| Change::AddSender {
            sender: NewSender {
                name: "Phone".into(),
                enabled: true,
                sources: vec![1],
            },
            at: SendAt {
                group: Some(Ipv4Addr::from(group)),
                port: Some(50_004),
                session: None,
            },
        };
        let now = FaceTime::mono(10);
        let phone: SocketAddr = "192.0.2.7:50123".parse().unwrap();
        let mapped: SocketAddr = "[::ffff:192.0.2.7]:50123".parse().unwrap();
        // Another host's address, no peer, refused; nothing made.
        assert_eq!(
            edit(&mut core, &now, ask([192, 0, 2, 8]), Some(phone)),
            Err(FaceRefused::NotImplemented)
        );
        assert_eq!(
            edit(&mut core, &now, ask([192, 0, 2, 7]), None),
            Err(FaceRefused::NotImplemented)
        );
        assert!(core.patch().sends.is_empty());
        // Its own, as IPv4 or IPv4-mapped IPv6: made.
        assert!(matches!(
            edit(&mut core, &now, ask([192, 0, 2, 7]), Some(mapped)),
            Ok(Applied::Endpoint(_))
        ));
        assert_eq!(core.patch().sends.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
