// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! IS-05 v1.1 and v1.2: each Sender and Receiver on the Connection API, read from the patch
//! like the IS-04 resources, and the face that applies an activation to the patch.
//!
//! - **A Receiver** (an output pair) is activated with a transport file (an SDP): the
//!   subscription that holds only this pair is pointed at the SDP's stream, its channels mapped
//!   to the pair's outputs (channel 1 to the first, 2 to the second); if none holds only this
//!   pair, a new subscription is made, which takes the pair's outputs from any other. The first
//!   leg's `multicast_ip`, `destination_port` and `source_ip`, where they differ from the SDP,
//!   are written into it (the subscription keeps the SDP as received from IS-05); the second
//!   leg is shown, not applied. With no transport file, the SDP of the subscription already
//!   there is used; with none there, a Receiver can be parked (`master_enable` false: IS-05's
//!   parameters are kept and shown) but not enabled (400: the engine needs the stream's format).
//!   `master_enable` false disables the subscription (or, if it also feeds other outputs, takes
//!   this pair's outputs from it).
//! - **A Sender** (a send) is enabled and disabled (`master_enable`), and sent to another
//!   multicast group and port (`destination_ip`, `destination_port`: one that can be sent to and
//!   no other send uses). Its `source_port` is shown as its destination port and not applied:
//!   the stream is sent from a port the system picks, which the engine does not read yet.
//!
//! An activation is made as a change from NMOS: the history says so, with the peer.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use anyway_control_device::{Grant, Principal, Role, Via};
use anyway_control_face::Source as FaceSource;
use anyway_control_nmos::api::{Api, Applied, Cors, Face, NodeResources, TransportFileAnswer};
use anyway_control_nmos::is04::Registration;
use anyway_control_nmos::is05::{
    Connection, Constraint, Constraints, IpOrAuto, NmosError, PortOrAuto, ReceiverLeg,
    ReceiverStaged, SenderLeg, SenderStaged, TransportFile,
};
use anyway_control_nmos::{TaiTime, Uuid};
use anyway_stream_proto::sdp::{Sdp, StreamInfo};

use super::{
    describe, holder, ids, receiver_firsts, receiver_id, receiver_label, Changes, NodeSettings,
    Versions,
};
use crate::core::{lock, Core, Refused, Shared};
use crate::patch::{MapEntry, PathEntry, SendStream, Subscription, MAX_SDP};

/// The RTP port a Receiver shows when nothing is received (RFC 3551's default for RTP).
pub const DEFAULT_RTP_PORT: u16 = 5004;

/// The node as the core is now: the IS-04 resources, and each Sender's and Receiver's active
/// IS-05 parameters (no `receiver_id` or `sender_id`: those only IS-05 sets) and constraints.
/// Taken under the core's lock alone.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub resources: NodeResources,
    pub senders: Vec<(Uuid, SenderStaged, Constraints)>,
    pub receivers: Vec<(Uuid, ReceiverStaged, Constraints)>,
}

/// The addresses of a Receiver's legs: the `--interface`, and the `--second-interface`.
pub fn leg_addresses(settings: &NodeSettings) -> Vec<IpAddr> {
    std::iter::once(settings.address)
        .chain(settings.second_address)
        .map(IpAddr::V4)
        .collect()
}

/// Takes the snapshot (no Sender or Receiver on the Connection API unless it is served).
pub fn snapshot(core: &Core, settings: &NodeSettings) -> Snapshot {
    let resources = describe(core, settings);
    if !settings.connection_api {
        return Snapshot {
            resources,
            senders: Vec::new(),
            receivers: Vec::new(),
        };
    }
    let ids = ids(core);
    let patch = core.patch();
    let senders = resources
        .senders
        .iter()
        .filter_map(|s| {
            let send = patch
                .sends
                .iter()
                .find(|x| ids.sender(&x.uid) == s.core.id)?;
            Some((
                s.core.id,
                sender_active(settings, send),
                sender_constraints(settings, send),
            ))
        })
        .collect();
    let outputs = patch.outputs.len();
    let receivers = receiver_firsts(outputs)
        .map(|first| {
            (
                receiver_id(&ids, first),
                receiver_active(core, settings, first),
                receiver_constraints(settings),
            )
        })
        .collect();
    Snapshot {
        resources,
        senders,
        receivers,
    }
}

// ---- Senders. ----

/// A send's parameters as active now.
pub fn sender_active(settings: &NodeSettings, send: &SendStream) -> SenderStaged {
    let leg = SenderLeg {
        source_ip: Some(IpOrAuto::Ip(IpAddr::V4(settings.address))),
        destination_ip: Some(IpOrAuto::Ip(IpAddr::V4(send.group))),
        destination_port: Some(PortOrAuto::Port(send.port)),
        // Not the port the stream is sent from (the system picks it; not read yet): see the
        // notes.
        source_port: Some(PortOrAuto::Port(send.port)),
        rtp_enabled: Some(true),
        ..SenderLeg::default()
    };
    SenderStaged {
        receiver_id: None,
        master_enable: send.enabled,
        transport_params: vec![leg],
    }
}

/// A send's constraints: its interface; any destination (checked by the face: multicast, one
/// that can be sent to); `source_port` and `rtp_enabled` free.
pub fn sender_constraints(settings: &NodeSettings, _send: &SendStream) -> Constraints {
    let mut leg = BTreeMap::new();
    leg.insert(
        "source_ip".to_string(),
        Constraint::addresses(&[IpAddr::V4(settings.address)]),
    );
    for k in [
        "destination_ip",
        "destination_port",
        "source_port",
        "rtp_enabled",
    ] {
        leg.insert(k.to_string(), Constraint::any());
    }
    Constraints(vec![leg])
}

/// Checks a Sender's destination: a multicast group that can be sent to, a port that can.
pub fn check_destination(staged: &SenderStaged) -> Result<(), NmosError> {
    use anyway_control_face::adaptation::{sendable_group, sendable_port};
    for leg in &staged.transport_params {
        match leg.destination_ip {
            Some(IpOrAuto::Ip(IpAddr::V4(g))) if !sendable_group(g) => {
                return Err(NmosError::bad_request(format!(
                    "{g}: a send goes to a multicast group outside the control blocks and SAP's"
                )))
            }
            Some(IpOrAuto::Ip(IpAddr::V6(_))) => {
                return Err(NmosError::bad_request(
                    "a send goes to an IPv4 multicast group",
                ))
            }
            _ => {}
        }
        if let Some(PortOrAuto::Port(p)) = leg.destination_port {
            if !sendable_port(p) {
                return Err(NmosError::bad_request(format!(
                    "{p}: not a port a send can use (0, PTP's 319 and 320, SAP's 9875)"
                )));
            }
        }
    }
    Ok(())
}

// ---- Receivers. ----

/// The first stream an SDP describes, if it reads.
fn first_stream(sdp: &str) -> Option<StreamInfo> {
    Sdp::parse(sdp).ok()?.streams().into_iter().next()
}

fn receiver_leg(interface: IpAddr, stream: Option<&StreamInfo>, used: bool) -> ReceiverLeg {
    let (multicast_ip, source_ip, port) = match stream {
        Some(s) => (
            s.destination
                .is_multicast()
                .then_some(IpAddr::V4(s.destination)),
            s.source.map(IpAddr::V4),
            s.port,
        ),
        None => (None, None, DEFAULT_RTP_PORT),
    };
    ReceiverLeg {
        interface_ip: Some(IpOrAuto::Ip(interface)),
        multicast_ip: Some(multicast_ip),
        source_ip: Some(source_ip),
        destination_port: Some(PortOrAuto::Port(port)),
        rtp_enabled: Some(used),
        ..ReceiverLeg::default()
    }
}

/// The Receiver of the pair starting at output `first`, as active now: its subscription's
/// state and stream (one leg per interface; the second used while the subscription has a
/// second path).
pub fn receiver_active(core: &Core, settings: &NodeSettings, first: u16) -> ReceiverStaged {
    let held = holder(core.patch(), first);
    let sdp = held
        .and_then(|s| s.paths.first())
        .and_then(|p| p.sdp.clone());
    let transport_params = leg_addresses(settings)
        .into_iter()
        .enumerate()
        .map(|(i, at)| {
            let path = held.and_then(|s| s.paths.get(i));
            let stream = path.and_then(|p| p.sdp.as_deref()).and_then(first_stream);
            receiver_leg(at, stream.as_ref(), path.is_some())
        })
        .collect();
    ReceiverStaged {
        sender_id: None,
        master_enable: held.is_some_and(|s| s.enabled),
        transport_file: match sdp {
            Some(d) => TransportFile::sdp(d),
            None => TransportFile::default(),
        },
        transport_params,
    }
}

/// A Receiver's constraints: its interface on each leg.
pub fn receiver_constraints(settings: &NodeSettings) -> Constraints {
    let addrs: Vec<[IpAddr; 1]> = leg_addresses(settings).into_iter().map(|a| [a]).collect();
    let legs: Vec<&[IpAddr]> = addrs.iter().map(|a| a.as_slice()).collect();
    Constraints::rtp_receiver(&legs)
}

/// The stream a transport file describes, checked: an SDP the engine can receive.
pub fn read_sdp(file: &TransportFile) -> Result<(String, StreamInfo), NmosError> {
    let data = file
        .data
        .as_deref()
        .ok_or_else(|| NmosError::bad_request("the transport file has no data"))?;
    if file.kind.as_deref().is_some_and(|k| k != "application/sdp") {
        return Err(NmosError::bad_request(
            "the transport file's type is not application/sdp",
        ));
    }
    if data.len() > MAX_SDP {
        return Err(NmosError::bad_request(format!(
            "the transport file is longer than {MAX_SDP} bytes"
        )));
    }
    let stream = first_stream(data).ok_or_else(|| {
        NmosError::bad_request("the transport file is not an SDP of an RTP stream the engine reads")
    })?;
    if stream.channels == 0 || stream.name.is_empty() {
        return Err(NmosError::bad_request(
            "the transport file's stream has no channels or no session name",
        ));
    }
    Ok((data.to_string(), stream))
}

/// The legs a transport file gives: its stream's addresses on the first leg.
pub fn transport_file_legs(file: &TransportFile) -> Result<Vec<ReceiverLeg>, NmosError> {
    let (_, s) = read_sdp(file)?;
    Ok(vec![ReceiverLeg {
        multicast_ip: Some(
            s.destination
                .is_multicast()
                .then_some(IpAddr::V4(s.destination)),
        ),
        source_ip: Some(s.source.map(IpAddr::V4)),
        destination_port: Some(PortOrAuto::Port(s.port)),
        rtp_enabled: Some(true),
        ..ReceiverLeg::default()
    }])
}

/// The SDP with the leg's `multicast_ip`, `destination_port` and `source_ip` written in, where
/// they differ from it (unchanged text otherwise).
pub fn with_leg(sdp: &str, leg: Option<&ReceiverLeg>) -> Result<String, NmosError> {
    let Some(leg) = leg else {
        return Ok(sdp.to_string());
    };
    let mut s = first_stream(sdp).ok_or_else(|| NmosError::bad_request("the SDP does not read"))?;
    let mut moved = false;
    match leg.multicast_ip {
        Some(Some(IpAddr::V4(g))) if s.destination != g => {
            if !g.is_multicast() {
                return Err(NmosError::bad_request(format!(
                    "{g} is not a multicast group"
                )));
            }
            s.destination = g;
            moved = true;
        }
        Some(Some(IpAddr::V6(_))) => {
            return Err(NmosError::bad_request("IPv6 streams are not received"))
        }
        _ => {}
    }
    if let Some(PortOrAuto::Port(p)) = leg.destination_port {
        if s.port != p {
            s.port = p;
            moved = true;
        }
    }
    match leg.source_ip {
        Some(Some(IpAddr::V4(a))) if s.source != Some(a) => {
            s.source = Some(a);
            moved = true;
        }
        Some(None) if s.source.is_some() => {
            s.source = None;
            moved = true;
        }
        _ => {}
    }
    Ok(if moved { s.to_sdp() } else { sdp.to_string() })
}

/// A parked Receiver's parameters as IS-05 set them, `auto` resolved: nothing is received,
/// and `/active` shows what was asked.
pub fn parked(settings: &NodeSettings, params: &ReceiverStaged) -> ReceiverStaged {
    let mut p = params.clone();
    for (leg, at) in p.transport_params.iter_mut().zip(leg_addresses(settings)) {
        if matches!(leg.interface_ip, Some(IpOrAuto::Auto) | None) {
            leg.interface_ip = Some(IpOrAuto::Ip(at));
        }
        if matches!(leg.destination_port, Some(PortOrAuto::Auto) | None) {
            leg.destination_port = Some(PortOrAuto::Port(DEFAULT_RTP_PORT));
        }
    }
    p
}

/// Whether the Connection API's `/active` (`api`) still stands for the core (`core`): the same
/// but for `sender_id`, or a parked Receiver with nothing in the patch.
pub fn receiver_stands(core: &ReceiverStaged, api: &ReceiverStaged) -> bool {
    same_receiver(core, api)
        || (!core.master_enable
            && core.transport_file.data.is_none()
            && !api.master_enable
            && api.transport_file.data.is_none())
}

fn refused(e: Refused) -> NmosError {
    match e {
        Refused::Patch(p) => NmosError::bad_request(p.to_string()),
        other => NmosError::internal(other.to_string()),
    }
}

/// The outputs of the pair starting at `first`, of `outputs`.
fn pair(first: u16, outputs: usize) -> Vec<u16> {
    if usize::from(first) < outputs {
        vec![first, first + 1]
    } else {
        vec![first]
    }
}

/// Applies a Receiver's parameters to the patch (see the module's notes).
pub fn activate_receiver(
    core: &mut Core,
    (now_ms, unix_ms): (u64, u64),
    first: u16,
    params: &ReceiverStaged,
) -> Result<(), NmosError> {
    let outputs = core.patch().outputs.len();
    let pair = pair(first, outputs);
    let held = holder(core.patch(), first).cloned();
    let only_this = |s: &Subscription| s.map.iter().all(|m| pair.contains(&m.output));
    let leg = params.transport_params.first();
    if !params.master_enable {
        if let Some(s) = held {
            if only_this(&s) {
                // The legs go into its SDP (kept for when it is enabled again).
                let stored = s.paths.first().and_then(|p| p.sdp.clone());
                if let Some(old) = params.transport_file.data.clone().or(stored.clone()) {
                    let new = with_leg(&old, leg)?;
                    if Some(&new) != stored.as_ref() {
                        let name = first_stream(&new).map_or(s.name.clone(), |x| x.name);
                        core.set_source(now_ms, unix_ms, s.id, name, Some(new))
                            .map_err(refused)?;
                    }
                }
                if s.enabled {
                    core.set_enabled(now_ms, unix_ms, s.id, false)
                        .map_err(refused)?;
                }
            } else {
                let map = s
                    .map
                    .iter()
                    .copied()
                    .filter(|m| !pair.contains(&m.output))
                    .collect();
                core.set_map(now_ms, unix_ms, s.id, map).map_err(refused)?;
            }
        }
        return Ok(());
    }
    let file = match (&params.transport_file.data, &held) {
        (Some(_), _) => params.transport_file.clone(),
        (None, Some(s)) => match s.paths.first().and_then(|p| p.sdp.clone()) {
            Some(d) => TransportFile::sdp(d),
            // Held by name only (no SDP kept): enabled as it is.
            None => {
                if !s.enabled {
                    core.set_enabled(now_ms, unix_ms, s.id, true)
                        .map_err(refused)?;
                }
                return Ok(());
            }
        },
        (None, None) => {
            return Err(NmosError::bad_request(
                "nothing is received here yet: a transport file (SDP) is needed",
            ))
        }
    };
    let (sdp, _) = read_sdp(&file)?;
    let sdp = with_leg(&sdp, leg)?;
    let stream =
        first_stream(&sdp).ok_or_else(|| NmosError::bad_request("the SDP does not read"))?;
    let channels = stream.channels.min(pair.len() as u16);
    let map: Vec<MapEntry> = (0..channels)
        .map(|i| MapEntry {
            output: first + i,
            channel: i + 1,
        })
        .collect();
    match held.filter(only_this) {
        Some(s) => {
            let stored = s.paths.first().and_then(|p| p.sdp.as_deref());
            if s.name != stream.name || stored != Some(sdp.as_str()) {
                core.set_source(now_ms, unix_ms, s.id, stream.name.clone(), Some(sdp))
                    .map_err(refused)?;
            }
            if s.map != map {
                core.set_map(now_ms, unix_ms, s.id, map).map_err(refused)?;
            }
            if !s.enabled {
                core.set_enabled(now_ms, unix_ms, s.id, true)
                    .map_err(refused)?;
            }
        }
        None => {
            let id = core.patch().next_id();
            core.add(
                now_ms,
                unix_ms,
                Subscription {
                    id,
                    label: receiver_label(first, outputs),
                    name: stream.name.clone(),
                    identity: None,
                    enabled: true,
                    last_ptp: false,
                    redundant_set: 0,
                    map,
                    paths: vec![PathEntry {
                        endpoint: id,
                        sdp: Some(sdp),
                    }],
                },
            )
            .map_err(refused)?;
        }
    }
    Ok(())
}

/// Applies a Sender's parameters: its destination (`auto`: the one it has), then enabled or
/// disabled.
pub fn activate_sender(
    core: &mut Core,
    (now_ms, unix_ms): (u64, u64),
    send: u32,
    params: &SenderStaged,
) -> Result<(), NmosError> {
    let on = params.master_enable
        && params
            .transport_params
            .first()
            .and_then(|l| l.rtp_enabled)
            .unwrap_or(true);
    let current = core
        .patch()
        .send(send)
        .ok_or_else(|| NmosError::not_found("no such send"))?
        .clone();
    check_destination(params)?;
    if let Some(leg) = params.transport_params.first() {
        let group = match leg.destination_ip {
            Some(IpOrAuto::Ip(IpAddr::V4(g))) => g,
            _ => current.group,
        };
        let port = match leg.destination_port {
            Some(PortOrAuto::Port(p)) => p,
            _ => current.port,
        };
        if (group, port) != (current.group, current.port) {
            core.set_send_destination(now_ms, unix_ms, send, group, port)
                .map_err(refused)?;
        }
    }
    let enabled = current.enabled;
    if enabled != on {
        core.set_send_enabled(now_ms, unix_ms, send, on)
            .map_err(refused)?;
    }
    Ok(())
}

// ---- The face. ----

/// Clocks: the engine's (`now_ms`, `unix_ms`), and TAI.
pub type Now = Arc<dyn Fn() -> (u64, u64) + Send + Sync>;
pub type Tai = Arc<dyn Fn() -> TaiTime + Send + Sync>;

/// The Connection API's face on the engine's core. Every change it applies moves `edits`
/// (after the core's lock is let go), so a snapshot taken across it is known to be stale.
pub struct CoreFace {
    pub core: Shared,
    pub settings: NodeSettings,
    pub now: Now,
    pub tai: Tai,
    pub edits: Arc<AtomicU64>,
    /// Who the history names: NMOS, and the peer (none for a scheduled activation).
    pub who: FaceSource,
}

impl CoreFace {
    /// The history's source for a change from NMOS, from `peer`.
    pub fn source(peer: Option<SocketAddr>) -> FaceSource {
        let grant = Grant::new(Principal::anonymous(), Role::Operator, Via::Nmos);
        FaceSource::of(&match peer {
            Some(p) => grant.with_peer(p),
            None => grant,
        })
    }

    fn send_of(&self, core: &Core, id: Uuid) -> Option<u32> {
        let ids = ids(core);
        core.patch()
            .sends
            .iter()
            .find(|s| ids.sender(&s.uid) == id)
            .map(|s| s.id)
    }

    fn first_of(&self, core: &Core, id: Uuid) -> Option<u16> {
        let ids = ids(core);
        receiver_firsts(core.patch().outputs.len()).find(|&f| receiver_id(&ids, f) == id)
    }
}

impl Face for CoreFace {
    fn check_sender(&mut self, _id: Uuid, staged: &SenderStaged) -> Result<(), NmosError> {
        check_destination(staged)
    }

    fn check_receiver(&mut self, id: Uuid, staged: &ReceiverStaged) -> Result<(), NmosError> {
        if staged.transport_file.data.is_some() {
            read_sdp(&staged.transport_file)?;
        }
        let _ = id;
        Ok(())
    }

    fn read_transport_file(
        &mut self,
        _id: Uuid,
        file: &TransportFile,
    ) -> Result<Vec<ReceiverLeg>, NmosError> {
        transport_file_legs(file)
    }

    fn activate_sender(
        &mut self,
        id: Uuid,
        params: &SenderStaged,
        _due: TaiTime,
    ) -> Result<Applied<SenderStaged>, NmosError> {
        let now = (self.now)();
        let applied = {
            let mut c = lock(&self.core);
            let send = self
                .send_of(&c, id)
                .ok_or_else(|| NmosError::not_found("no such Sender"))?;
            c.made_by(self.who.clone(), |c| activate_sender(c, now, send, params))?;
            let send = c.patch().send(send).cloned();
            send.map(|s| sender_active(&self.settings, &s))
        };
        self.edits.fetch_add(1, Ordering::SeqCst);
        let mut params_now = applied.ok_or_else(|| NmosError::not_found("no such Sender"))?;
        params_now.receiver_id = params.receiver_id;
        Ok(Applied {
            params: params_now,
            at: (self.tai)(),
        })
    }

    fn activate_receiver(
        &mut self,
        id: Uuid,
        params: &ReceiverStaged,
        _due: TaiTime,
    ) -> Result<Applied<ReceiverStaged>, NmosError> {
        let now = (self.now)();
        let result = {
            let mut c = lock(&self.core);
            let first = self
                .first_of(&c, id)
                .ok_or_else(|| NmosError::not_found("no such Receiver"))?;
            let r = c.made_by(self.who.clone(), |c| {
                activate_receiver(c, now, first, params)
            });
            r.map(|()| {
                let now = receiver_active(&c, &self.settings, first);
                // Parked with nothing in the patch: IS-05's parameters are what is shown.
                if !params.master_enable && now.transport_file.data.is_none() {
                    parked(&self.settings, params)
                } else {
                    now
                }
            })
        };
        self.edits.fetch_add(1, Ordering::SeqCst);
        let mut params_now = result?;
        params_now.sender_id = params.sender_id;
        Ok(Applied {
            params: params_now,
            at: (self.tai)(),
        })
    }

    fn sender_transport_file(&self, id: Uuid) -> Option<TransportFileAnswer> {
        let c = lock(&self.core);
        let send = self.send_of(&c, id)?;
        let sdp = c.send_state(send)?.sdp.clone()?;
        Some(TransportFileAnswer::Sdp(sdp.into_bytes()))
    }
}

/// The parameters as active, `id` fields aside: what tells a change made elsewhere.
pub fn same_receiver(a: &ReceiverStaged, b: &ReceiverStaged) -> bool {
    let mut a = a.clone();
    a.sender_id = b.sender_id;
    &a == b
}

/// The same for a Sender.
pub fn same_sender(a: &SenderStaged, b: &SenderStaged) -> bool {
    let mut a = a.clone();
    a.receiver_id = b.receiver_id;
    &a == b
}

// ---- Keeping the Connection API in line with the core. ----

/// The Senders and Receivers on the Connection API.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Served {
    pub senders: BTreeSet<Uuid>,
    pub receivers: BTreeSet<Uuid>,
}

/// What [`sync`] did: the resources whose versions moved (to register again), and the
/// registrations the handler had queued, when the handler was made anew.
#[derive(Debug, Default)]
pub struct Synced {
    pub changes: Changes,
    pub queued: Vec<Registration>,
}

/// Brings `api` in line with a snapshot at TAI time `now`: the IS-04 resources (versions
/// carried; `receiver_id` and `sender_id` kept while what IS-05 set is still what is active),
/// and the Connection API (a Sender or Receiver added; its `/active` set again, and its
/// staging reset, when it was changed from elsewhere). When a Sender or Receiver is gone, the
/// handler is made anew (it has no way to drop one), keeping the others' staging; the
/// registrations it had queued are returned.
pub fn sync(
    api: &mut Api,
    served: &mut Served,
    cors: &Cors,
    snap: Snapshot,
    now: TaiTime,
) -> Synced {
    let Snapshot {
        mut resources,
        senders,
        receivers,
    } = snap;
    for (id, active, _) in &senders {
        if let Some(a) = api
            .sender_active(*id)
            .filter(|a| same_sender(active, &a.params))
        {
            if let Some(s) = resources.senders.iter_mut().find(|s| s.core.id == *id) {
                // Parked (not enabled): subscribed to nothing (IS-04's subscription names only
                // what is active; the handler names what was staged).
                s.subscription.receiver_id =
                    a.params.receiver_id.filter(|_| a.params.master_enable);
            }
        }
    }
    for (id, active, _) in &receivers {
        if let Some(a) = api
            .receiver_active(*id)
            .filter(|a| receiver_stands(active, &a.params))
        {
            if let Some(r) = resources.receivers.iter_mut().find(|r| r.core.id == *id) {
                r.subscription.sender_id = a.params.sender_id.filter(|_| a.params.master_enable);
            }
        }
    }
    let changes = Versions::carry(Some(api.resources()), &mut resources, now);
    let next = Served {
        senders: senders.iter().map(|s| s.0).collect(),
        receivers: receivers.iter().map(|r| r.0).collect(),
    };
    let mut queued = Vec::new();
    if !(served.senders.is_subset(&next.senders) && served.receivers.is_subset(&next.receivers)) {
        queued = api.take_changed();
        let mut fresh = Api::new(resources.clone(), cors.clone());
        for (id, _, _) in &senders {
            if let (Some(c), Some(a)) = (api.sender(*id), api.sender_active(*id)) {
                let _ = fresh.add_sender(*id, c.clone(), a.params.clone());
            }
        }
        for (id, _, _) in &receivers {
            if let (Some(c), Some(a)) = (api.receiver(*id), api.receiver_active(*id)) {
                let _ = fresh.add_receiver(*id, c.clone(), a.params.clone());
            }
        }
        *api = fresh;
        served.senders.retain(|id| next.senders.contains(id));
        served.receivers.retain(|id| next.receivers.contains(id));
    } else {
        *api.resources_mut() = resources;
    }
    for (id, active, constraints) in senders {
        if !served.senders.contains(&id) {
            if let Ok(c) = Connection::new(active.clone(), constraints) {
                if api.add_sender(id, c, active).is_ok() {
                    served.senders.insert(id);
                }
            }
            continue;
        }
        let differs = api
            .sender_active(id)
            .is_some_and(|a| !same_sender(&active, &a.params));
        let constraints_moved = api
            .sender(id)
            .is_some_and(|c| c.constraints() != &constraints);
        if constraints_moved {
            if let Some(c) = api.sender_mut(id) {
                let _ = c.set_constraints(constraints);
            }
        }
        if differs || constraints_moved {
            if let Some(c) = api.sender_mut(id) {
                let _ = c.reset(active.clone());
            }
            api.set_sender_active(id, active, now);
        }
    }
    for (id, active, constraints) in receivers {
        if !served.receivers.contains(&id) {
            if let Ok(c) = Connection::new(active.clone(), constraints) {
                if api.add_receiver(id, c, active).is_ok() {
                    served.receivers.insert(id);
                }
            }
            continue;
        }
        let differs = api
            .receiver_active(id)
            .is_some_and(|a| !receiver_stands(&active, &a.params));
        if differs {
            if let Some(c) = api.receiver_mut(id) {
                let _ = c.reset(active.clone());
            }
            api.set_receiver_active(id, active, now);
        }
    }
    Synced { changes, queued }
}
