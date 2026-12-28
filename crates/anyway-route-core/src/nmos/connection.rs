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
//!   parameters are kept and shown; parked with a transport file, a disabled subscription keeps
//!   it). Enabled with no transport file and none held, the file is looked for (see
//!   [`FindTransportFile`]): the `sender_id`'s, from the registry this node is registered with,
//!   used only if it agrees with the group, port and source given; else the stream discovery
//!   (SAP, RAVENNA) holds at the group, port and source given. If neither has one, the
//!   activation is refused with 500 (IS-05: a failure not caused by the schema or the
//!   constraints) and nothing changes: no format is assumed. A one-channel stream takes
//!   the pair's first output only. An activation is one edit of the patch: all of it or none.
//!   `master_enable` false disables the subscription (or, if it also feeds other outputs, takes
//!   this pair's outputs from it).
//! - **A Sender** (a send) is enabled and disabled (`master_enable`), and sent to another
//!   multicast group and port (`destination_ip`, `destination_port`: one that can be sent to and
//!   no other send uses). Its `source_port` is shown as its destination port and not applied:
//!   the stream is sent from a port the system picks, which the engine does not read yet.
//!
//! An activation is made as a change from NMOS: the history says so, with the peer.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use anyway_control_device::{Grant, Principal, Role, Via};
use anyway_control_face::Source as FaceSource;
use anyway_control_nmos::api::{Api, Applied, Face, NodeResources, TransportFileAnswer};
use anyway_control_nmos::is04::Registration;
use anyway_control_nmos::is05::{
    Connection, Constraint, Constraints, IpOrAuto, NmosError, PortOrAuto, ReceiverLeg,
    ReceiverStaged, SenderLeg, SenderStaged, TransportFile,
};
use anyway_control_nmos::{TaiTime, Uuid};
use anyway_stream_proto::sdp::{Sdp, StreamInfo};

use super::mapping::{known_of, Mapped, SharedKnown};
use super::{
    describe, holder, ids, receiver_firsts, receiver_id, receiver_label, Changes, NodeSettings,
    Versions,
};
use crate::core::{lock, Core, Refused, Shared};
use crate::patch::{Follow, MapEntry, PathEntry, Played, SendStream, Subscription, MAX_SDP};
use crate::send_state::SendFine;
use crate::store::Mode;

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
    /// What each Output of the Channel Mapping API carries (IS-08), and the streams it shows
    /// as Inputs.
    pub mapped: Mapped,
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
            mapped: Mapped::default(),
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
                sender_active(core, settings, send),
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
        mapped: Mapped::of(core),
    }
}

// ---- Senders. ----

/// A send's parameters as active now. One held over the engine's limit is not active.
pub fn sender_active(core: &Core, settings: &NodeSettings, send: &SendStream) -> SenderStaged {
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
        master_enable: send.enabled && !core.is_held(send.id),
        transport_params: vec![leg],
    }
}

/// A send's constraints: its interface; a multicast group a send may use as `destination_ip`;
/// any `destination_port` and `source_port` (checked by the face); `rtp_enabled` true.
pub fn sender_constraints(settings: &NodeSettings, _send: &SendStream) -> Constraints {
    let mut leg = BTreeMap::new();
    leg.insert(
        "source_ip".to_string(),
        Constraint::addresses(&[IpAddr::V4(settings.address)]),
    );
    leg.insert("destination_ip".to_string(), Constraint::multicast_group());
    for k in ["destination_port", "source_port"] {
        leg.insert(k.to_string(), Constraint::any());
    }
    // A send is on or off by `master_enable`; its one leg is not turned off alone.
    leg.insert(
        "rtp_enabled".to_string(),
        Constraint::one_of([serde_json::Value::Bool(true)]),
    );
    Constraints(vec![leg])
}

/// Checks a Sender's staged parameters: a multicast group that can be sent to, a port that
/// can; `rtp_enabled` not false. `source_port` is not checked: the port the stream is sent
/// from is the system's, so it is ignored (a value kept in `/staged` from `/active` would
/// otherwise refuse a change of destination port).
pub fn check_destination(staged: &SenderStaged, _send: &SendStream) -> Result<(), NmosError> {
    use anyway_control_face::adaptation::{sendable_group, sendable_port};
    for leg in &staged.transport_params {
        if leg.rtp_enabled == Some(false) {
            return Err(NmosError::bad_request(
                "a send's leg is not turned off alone: master_enable turns the send off",
            ));
        }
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

/// The second of the two legs of the stream `first` when the description sends it twice (SMPTE
/// ST 2022-7: an `a=group:DUP` whose first leg it is). Two streams with no such group are two
/// streams.
fn second_of(sdp: &str, first: &StreamInfo) -> Option<StreamInfo> {
    let groups = Sdp::parse(sdp).ok()?.duplicates();
    let legs = groups.into_iter().flatten().find(|d| {
        let one = d.streams().first();
        one.is_some_and(|s| {
            (s.destination, s.port, s.source) == (first.destination, first.port, first.source)
        })
    })?;
    legs.streams().get(1).cloned()
}

/// The first stream an SDP describes, if it reads.
pub(super) fn first_stream(sdp: &str) -> Option<StreamInfo> {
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
    let held = held_by(core.patch(), first);
    let sdp = held
        .and_then(|s| s.paths.first())
        .and_then(|p| p.sdp.clone());
    // While it is received, the legs are what is joined, which the sender's announcement may
    // have moved; else what the patch holds.
    let joined = held.and_then(|s| core.joined(s.id));
    let joined = |i: usize| match (i, joined) {
        (0, Some((one, _))) => Some(one.clone()),
        (1, Some((_, two))) => two.cloned(),
        _ => None,
    };
    let transport_params = leg_addresses(settings)
        .into_iter()
        .enumerate()
        .map(|(i, at)| {
            let path = held.and_then(|s| s.paths.get(i));
            let stream =
                path.and_then(|p| joined(i).or_else(|| p.sdp.as_deref().and_then(first_stream)));
            // The first leg is what a Receiver receives on: on, whatever is held.
            receiver_leg(at, stream.as_ref(), i == 0 || path.is_some())
        })
        .collect();
    ReceiverStaged {
        sender_id: None,
        master_enable: held.is_some_and(|s| s.enabled && !core.is_held(s.id)),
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

/// The legs a transport file gives: its stream's addresses on the first leg, on the first
/// interface (a second leg, the `--second-interface`, is left to the handler: not received).
pub fn transport_file_legs(
    settings: &NodeSettings,
    file: &TransportFile,
) -> Result<Vec<ReceiverLeg>, NmosError> {
    let (sdp, s) = read_sdp(file)?;
    let second = second_of(&sdp, &s);
    // A file with no second leg turns the Receiver's off and takes away the address it had,
    // which was another stream's.
    Ok(leg_addresses(settings)
        .into_iter()
        .zip([Some(s), second])
        .map(|(at, s)| receiver_leg(at, s.as_ref(), s.is_some()))
        .collect())
}

/// Checks a stream can be received: a multicast group outside the control blocks and SAP's
/// groups (or a unicast destination), a port other than 0, PTP's and SAP's.
pub fn check_receivable(s: &StreamInfo) -> Result<(), NmosError> {
    use anyway_control_face::adaptation::{sendable_group, sendable_port};
    if s.destination.is_multicast() && !sendable_group(s.destination) {
        return Err(NmosError::bad_request(format!(
            "{}: not a group the engine joins (a control block or SAP's)",
            s.destination
        )));
    }
    if !sendable_port(s.port) {
        return Err(NmosError::bad_request(format!(
            "{}: not a port the engine receives on (0, PTP's 319 and 320, SAP's 9875)",
            s.port
        )));
    }
    Ok(())
}

/// The SDP with the leg's `multicast_ip`, `destination_port` and `source_ip` written in, where
/// they differ from it: only its `c=` address, its `m=` port and its `a=source-filter` line
/// change, so the rest is kept as received. An SDP of more than one media section is not
/// rewritten (400 if it would need to be). The result is checked as `read_sdp` checks a file.
pub fn with_leg(sdp: &str, leg: Option<&ReceiverLeg>) -> Result<String, NmosError> {
    let s = first_stream(sdp).ok_or_else(|| NmosError::bad_request("the SDP does not read"))?;
    let Some(leg) = leg else {
        check_receivable(&s)?;
        return Ok(sdp.to_string());
    };
    let group = match leg.multicast_ip {
        Some(Some(IpAddr::V4(g))) if g != s.destination => {
            if !g.is_multicast() {
                return Err(NmosError::bad_request(format!(
                    "{g} is not a multicast group"
                )));
            }
            Some(g)
        }
        Some(Some(IpAddr::V6(_))) => {
            return Err(NmosError::bad_request("IPv6 streams are not received"))
        }
        _ => None,
    };
    let port = match leg.destination_port {
        Some(PortOrAuto::Port(p)) if p != s.port => Some(p),
        _ => None,
    };
    let source: Option<Option<Ipv4Addr>> = match leg.source_ip {
        Some(Some(IpAddr::V4(a))) if s.source != Some(a) => Some(Some(a)),
        Some(Some(IpAddr::V6(_))) => {
            return Err(NmosError::bad_request("IPv6 sources are not received"))
        }
        Some(None) if s.source.is_some() => Some(None),
        _ => None,
    };
    if group.is_none() && port.is_none() && source.is_none() {
        check_receivable(&s)?;
        return Ok(sdp.to_string());
    }
    if sdp.lines().filter(|l| l.starts_with("m=")).count() > 1 {
        return Err(NmosError::bad_request(
            "an SDP of more than one stream is not rewritten: give a transport file instead",
        ));
    }
    let dest = group.unwrap_or(s.destination);
    let src = source.unwrap_or(s.source);
    let eol = if sdp.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out: Vec<String> = Vec::new();
    let mut filtered = false;
    for line in sdp.lines() {
        if let Some(rest) = line.strip_prefix("c=IN IP4 ") {
            // A multicast group needs its TTL (RFC 4566); a unicast address has none.
            let suffix = match rest.find('/') {
                Some(i) if dest.is_multicast() => rest[i..].to_string(),
                None if dest.is_multicast() => "/32".to_string(),
                _ => String::new(),
            };
            out.push(format!("c=IN IP4 {dest}{suffix}"));
        } else if let Some(rest) = line.strip_prefix("m=") {
            let mut words: Vec<&str> = rest.split(' ').collect();
            let p = port.map(|p| p.to_string());
            if let (Some(p), Some(w)) = (p.as_deref(), words.get_mut(1)) {
                *w = p;
            }
            out.push(format!("m={}", words.join(" ")));
        } else if line.starts_with("a=source-filter:") {
            filtered = true;
            if let Some(a) = src {
                out.push(format!("a=source-filter: incl IN IP4 {dest} {a}"));
            }
        } else {
            out.push(line.to_string());
        }
    }
    if let (false, Some(a)) = (filtered, src) {
        // The media section's last attribute (one media section: the end), so the fields
        // keep RFC 4566's order.
        out.push(format!("a=source-filter: incl IN IP4 {dest} {a}"));
    }
    let mut text = out.join(eol);
    text.push_str(eol);
    let back = first_stream(&text)
        .filter(|b| b.destination == dest && b.source == src && b.port == port.unwrap_or(s.port))
        .ok_or_else(|| {
            NmosError::bad_request("the SDP could not be rewritten with these parameters")
        })?;
    check_receivable(&back)?;
    if text.len() > MAX_SDP {
        return Err(NmosError::bad_request(format!(
            "the SDP is longer than {MAX_SDP} bytes"
        )));
    }
    Ok(text)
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

pub(super) fn refused(e: Refused) -> NmosError {
    match e {
        Refused::Patch(p) => NmosError::bad_request(p.to_string()),
        // Not a fault of the engine: it is locked, as it reads over AES70.
        Refused::Pinned => NmosError::new(423, e.to_string()),
        // Nor is this: the device is full, and takes it once something is switched off.
        Refused::Held { .. } | Refused::NoRoom { .. } => NmosError::new(423, e.to_string()),
        other => NmosError::internal(other.to_string()),
    }
}

/// A pinned engine takes no change as long as it runs (`--pinned`), so none is staged either, to
/// be refused only when it is due.
fn not_pinned(core: &Core) -> Result<(), NmosError> {
    match core.store_mode() {
        Mode::Pinned => Err(refused(Refused::Pinned)),
        _ => Ok(()),
    }
}

/// What `output` plays, kept past the next change.
fn plays(core: &Core, output: u16) -> Played {
    let now = core.patch().plays(output);
    now.map(|(name, channel)| (name.to_string(), channel))
}

/// The outputs of the pair starting at `first`, of `outputs`.
fn pair(first: u16, outputs: usize) -> Vec<u16> {
    if usize::from(first) < outputs {
        vec![first, first + 1]
    } else {
        vec![first]
    }
}

/// The subscription a Receiver stands for: the one holding its outputs, else one parked for it
/// over IS-05 (disabled, no outputs, the Receiver's label).
pub fn held_by(patch: &crate::patch::Patch, first: u16) -> Option<&Subscription> {
    let label = receiver_label(first, patch.outputs.len());
    holder(patch, first).or_else(|| {
        patch
            .subscriptions
            .iter()
            .find(|s| !s.enabled && s.map.is_empty() && s.label == label)
    })
}

/// The SDP a Receiver's activation would receive (the staged file, else the held
/// subscription's), the leg written in and checked; none if there is neither.
pub fn receiver_sdp(
    core: &Core,
    first: u16,
    params: &ReceiverStaged,
) -> Result<Option<String>, NmosError> {
    let held = held_by(core.patch(), first);
    let base = match &params.transport_file.data {
        Some(_) => Some(read_sdp(&params.transport_file)?.0),
        None => held
            .and_then(|s| s.paths.first())
            .and_then(|p| p.sdp.clone()),
    };
    base.map(|b| with_leg(&b, params.transport_params.first()))
        .transpose()
}

/// What an activation makes of the subscription's second path: `None` leaves it as it is (the
/// Receiver has one leg), `Some(None)` has none, `Some(Some(sdp))` has this one.
type SecondPath = Option<Option<String>>;

/// Whether two descriptions are of one stream: the same session of one origin (SDP `o=`), of one
/// name, at one group and port. Some devices give all their streams one session number, and
/// nothing stops two having one name; so one that differs in any of these counts as another, and
/// a second path is never taken from it.
fn same_stream(a: &StreamInfo, b: &StreamInfo) -> bool {
    (a.origin, a.session_id, &a.name) == (b.origin, b.session_id, &b.name)
        && (a.destination, a.port) == (b.destination, b.port)
}

/// The second path the parameters ask for, beside the first's description `sdp`: the second
/// leg's, when it is on. Its stream is the transport file's own second leg; with no file, the
/// second path held (the stream is the one held); else the first at the address given. The
/// leg's parameters win. 400 when it is on and nothing says where this stream's is, and when
/// the first leg is off (the engine does not receive on the second alone).
fn second_path(
    core: &Core,
    first: u16,
    params: &ReceiverStaged,
    sdp: &str,
) -> Result<SecondPath, NmosError> {
    let on = |i: usize| params.transport_params.get(i).and_then(|l| l.rtp_enabled);
    if params.master_enable && on(0) == Some(false) {
        return Err(NmosError::bad_request(
            "the first leg is not turned off alone: master_enable turns the Receiver off",
        ));
    }
    let one = first_stream(sdp).ok_or_else(|| NmosError::bad_request("the SDP does not read"))?;
    let file = params.transport_file.data.as_deref();
    let of_file = file.and_then(first_stream);
    // The path held is this stream's only if the stream held is this one: it is with no file (the
    // held description is used), whatever address the first leg is given.
    let held = held_by(core.patch(), first).filter(|s| {
        let was = s.paths.first().and_then(|p| p.sdp.as_deref());
        let was = was.and_then(first_stream);
        of_file
            .as_ref()
            .is_none_or(|f| was.is_some_and(|w| same_stream(&w, f)))
    });
    let Some(leg) = params.transport_params.get(1) else {
        // One leg (the engine is on one network): a second path given another way stays with
        // its stream, and goes with it.
        return Ok(held.is_none().then_some(None));
    };
    if leg.rtp_enabled != Some(true) {
        return Ok(Some(None));
    }
    let known = match (file, of_file) {
        (Some(d), Some(f)) => second_of(d, &f),
        _ => held.and_then(|s| first_stream(s.paths.get(1)?.sdp.as_deref()?)),
    };
    let v6 = || NmosError::bad_request("the second leg: IPv6 streams are not received");
    let destination = match leg.multicast_ip {
        Some(Some(IpAddr::V4(g))) if g.is_multicast() => g,
        Some(Some(IpAddr::V4(g))) => {
            return Err(NmosError::bad_request(format!(
                "the second leg: {g} is not a multicast group"
            )))
        }
        Some(Some(IpAddr::V6(_))) => return Err(v6()),
        _ => known.as_ref().map(|k| k.destination).ok_or_else(|| {
            NmosError::bad_request(
                "the second leg is on, and neither its multicast_ip nor the transport file says where this stream's is",
            )
        })?,
    };
    let port = match (leg.destination_port, &known) {
        (Some(PortOrAuto::Port(p)), _) => p,
        (_, Some(k)) => k.port,
        _ => one.port,
    };
    let source = match leg.source_ip {
        Some(Some(IpAddr::V4(a))) => Some(a),
        Some(Some(IpAddr::V6(_))) => return Err(v6()),
        Some(None) => None,
        None => known.as_ref().and_then(|k| k.source),
    };
    let two = StreamInfo {
        destination,
        port,
        source,
        ttl: known.as_ref().map_or(one.ttl, |k| k.ttl),
        ..one
    };
    check_receivable(&two)?;
    let text = two.to_sdp();
    if text.len() > MAX_SDP {
        return Err(NmosError::bad_request(format!(
            "the second leg's SDP is longer than {MAX_SDP} bytes"
        )));
    }
    Ok(Some(Some(text)))
}

/// The second leg, left on, of a Receiver that moves to another stream by a transport file
/// that was found, not given: the file's own second leg (`second`), or off when it has none.
/// The address staged may be left from the stream before (`held`, its second path), which is
/// not this one's. One that is neither is the controller's, and whether it was given for this
/// stream cannot be told: 400, with what to do.
fn found_second_leg(
    leg: &mut ReceiverLeg,
    held: Option<&StreamInfo>,
    second: Option<&StreamInfo>,
) -> Result<(), NmosError> {
    if leg.rtp_enabled != Some(true) {
        return Ok(());
    }
    let group = |s: &StreamInfo| Some(Some(IpAddr::V4(s.destination)));
    let known = [held, second].into_iter().flatten();
    if !matches!(leg.multicast_ip, None | Some(None))
        && !known.map(group).any(|g| g == leg.multicast_ip)
    {
        return Err(NmosError::bad_request(
            "the second leg's multicast_ip is not one the transport file found for this Sender gives: give the transport file with it, or turn the leg off",
        ));
    }
    leg.rtp_enabled = Some(second.is_some());
    leg.multicast_ip = second.map_or(Some(None), group);
    leg.source_ip = Some(second.and_then(|s| s.source).map(IpAddr::V4));
    leg.destination_port = second.map(|s| PortOrAuto::Port(s.port));
    Ok(())
}

/// A path of endpoint `endpoint` with no description yet.
fn new_path(endpoint: u32) -> PathEntry {
    PathEntry {
        endpoint,
        sdp: None,
    }
}

/// `paths` with the first's description and the second path given; a second path that is new
/// has the endpoint `next`.
fn paths_with(
    mut paths: Vec<PathEntry>,
    sdp: Option<String>,
    second: SecondPath,
    next: u32,
) -> Vec<PathEntry> {
    if let (Some(p), Some(sdp)) = (paths.first_mut(), sdp) {
        p.sdp = Some(sdp);
    }
    match (second, paths.get_mut(1)) {
        (None, _) => {}
        (Some(None), _) => paths.truncate(1),
        (Some(sdp), Some(p)) => p.sdp = sdp,
        (Some(sdp), None) => paths.push(PathEntry {
            endpoint: next,
            sdp,
        }),
    }
    paths
}

/// Applies a Receiver's parameters to the patch in one edit (see the module's notes): all of
/// it, or (refused) none of it. `by_address`: the controller gave neither an SDP nor a Sender, so
/// no device is named and it is played by its address (the resolver's rule 21).
pub fn activate_receiver(
    core: &mut Core,
    (now_ms, unix_ms): (u64, u64),
    first: u16,
    params: &ReceiverStaged,
    by_address: bool,
) -> Result<(), NmosError> {
    let outputs = core.patch().outputs.len();
    let pair = pair(first, outputs);
    let held = held_by(core.patch(), first).cloned();
    // What a Receiver held by its address shows as its file is what the engine made of it.
    let shown = held.as_ref().is_some_and(|s| {
        let file = s.paths.first().and_then(|p| p.sdp.as_ref());
        s.follow == Some(Follow::Address)
            && params.sender_id.is_none()
            && params.transport_file.data.as_ref() == file
    });
    let follow = Some(match by_address || shown {
        true => Follow::Address,
        false => Follow::Name,
    });
    let only_this = |s: &Subscription| s.map.iter().all(|m| pair.contains(&m.output));
    if !params.master_enable {
        // Off: nothing is received here. The map is kept, no output is taken from anyone, and
        // a held SDP is not checked (one that could not be received now is still let go).
        let file = match params.transport_file.data {
            Some(_) => receiver_sdp(core, first, params)?,
            None => None,
        };
        return match (held, file) {
            // It feeds other outputs too: this pair's are taken from it.
            (Some(s), _) if !only_this(&s) => {
                let map = s
                    .map
                    .iter()
                    .copied()
                    .filter(|m| !pair.contains(&m.output))
                    .collect();
                core.set_map(now_ms, unix_ms, s.id, map).map_err(refused)
            }
            (Some(s), file) => {
                let mut sub = Subscription {
                    enabled: false,
                    ..s
                };
                if let Some(sdp) = file {
                    sub.name = first_stream(&sdp)
                        .ok_or_else(|| NmosError::bad_request("the SDP does not read"))?
                        .name;
                    let second = second_path(core, first, params, &sdp)?;
                    let next = core.patch().next_id();
                    sub.follow = follow;
                    sub.paths = paths_with(sub.paths, Some(sdp), second, next);
                } else if params.transport_params.get(1).and_then(|l| l.rtp_enabled) == Some(false)
                {
                    sub.paths.truncate(1);
                }
                core.replace_subscription(now_ms, unix_ms, sub)
                    .map_err(refused)
            }
            // Parked with a file: kept by a disabled subscription that takes no output.
            (None, Some(sdp)) => {
                let name = first_stream(&sdp)
                    .ok_or_else(|| NmosError::bad_request("the SDP does not read"))?
                    .name;
                let second = second_path(core, first, params, &sdp)?;
                let id = core.patch().next_id();
                core.add_set(
                    now_ms,
                    unix_ms,
                    Subscription {
                        id,
                        label: receiver_label(first, outputs),
                        name,
                        identity: None,
                        enabled: false,
                        follow,
                        last_ptp: false,
                        redundant_set: 0,
                        delay_us: None,
                        map: Vec::new(),
                        paths: paths_with(vec![new_path(id)], Some(sdp), second, id + 1),
                    },
                )
                .map(|_| ())
                .map_err(refused)
            }
            (None, None) => Ok(()),
        };
    }
    let Some(sdp) = receiver_sdp(core, first, params)? else {
        return match held {
            // Held by name only (no SDP kept): enabled as it is.
            Some(s) => core
                .set_enabled(now_ms, unix_ms, s.id, true)
                .map_err(refused),
            // The face looks for a file first (`CoreFace::find_file`); this is reached only
            // when the subscription it saw went meanwhile. Not the schema's or the
            // constraints' fault: 500.
            None => Err(NmosError::internal(
                "nothing is received here yet and no transport file was given",
            )),
        };
    };
    let stream =
        first_stream(&sdp).ok_or_else(|| NmosError::bad_request("the SDP does not read"))?;
    let channels = stream.channels.min(pair.len() as u16);
    let map: Vec<MapEntry> = (0..channels)
        .map(|i| MapEntry {
            output: first + i,
            channel: i + 1,
        })
        .collect();
    let second = second_path(core, first, params, &sdp)?;
    let next = core.patch().next_id();
    match held.filter(only_this) {
        Some(s) => {
            let paths = paths_with(s.paths.clone(), Some(sdp), second, next);
            core.replace_subscription(
                now_ms,
                unix_ms,
                Subscription {
                    name: stream.name.clone(),
                    enabled: true,
                    follow,
                    map,
                    paths,
                    ..s
                },
            )
            .map_err(refused)
        }
        None => {
            let id = core.patch().next_id();
            core.add_set(
                now_ms,
                unix_ms,
                Subscription {
                    id,
                    label: receiver_label(first, outputs),
                    name: stream.name.clone(),
                    identity: None,
                    enabled: true,
                    follow,
                    last_ptp: false,
                    redundant_set: 0,
                    delay_us: None,
                    map,
                    paths: paths_with(vec![new_path(id)], Some(sdp), second, id + 1),
                },
            )
            .map(|_| ())
            .map_err(refused)
        }
    }
}

/// Where a Receiver enabled with transport parameters and no transport file (and none held)
/// looks for one before discovery: the registry this node is registered with. The engine's
/// program gives one; with none, only discovery is asked.
pub trait FindTransportFile: Send + Sync {
    /// The transport file (an SDP) of the NMOS Sender `sender`, as its `manifest_href` gives it,
    /// read through the registry's Query API; or why there is none (not registered, the Sender
    /// not known, no answer in time). Called with the core's lock let go; the implementation
    /// bounds its time (the caller holds the NMOS node's lock throughout).
    fn sender_sdp(&self, sender: Uuid) -> Result<String, String>;
}

/// What a Receiver given no transport file asks for, from its first leg: what was given, not
/// null or `auto`.
#[derive(Clone, Copy, Debug, Default)]
struct Wanted {
    group: Option<Ipv4Addr>,
    port: Option<u16>,
    source: Option<Ipv4Addr>,
}

impl Wanted {
    /// A Receiver with nothing held shows (and so stages, until a controller changes it)
    /// [`DEFAULT_RTP_PORT`] with no group and no source: that port alone is not taken as
    /// asked for, so a controller that gives only a `sender_id` gets the Sender wherever it is.
    fn of(leg: Option<&ReceiverLeg>) -> Wanted {
        let v4 = |a: Option<Option<IpAddr>>| match a {
            Some(Some(IpAddr::V4(a))) => Some(a),
            _ => None,
        };
        let mut w = Wanted {
            group: leg.and_then(|l| v4(l.multicast_ip)),
            port: leg.and_then(|l| match l.destination_port {
                Some(PortOrAuto::Port(p)) => Some(p),
                _ => None,
            }),
            source: leg.and_then(|l| v4(l.source_ip)),
        };
        if w.group.is_none() && w.source.is_none() && w.port == Some(DEFAULT_RTP_PORT) {
            w.port = None;
        }
        w
    }

    /// Where it was looked for: `239.69.3.3:5030`, `239.69.3.3 (any port)`, `port 5030`.
    fn place(&self) -> String {
        let at = match (self.group, self.port) {
            (Some(g), Some(p)) => format!("{g}:{p}"),
            (Some(g), None) => format!("{g} (any port)"),
            (None, Some(p)) => format!("port {p}"),
            (None, None) => "any group and port".into(),
        };
        match self.source {
            Some(a) => format!("{at} from {a}"),
            None => at,
        }
    }

    /// Where the stream is, if it is not where the leg asks: a group, port or source filter
    /// that differs from one given.
    fn clash(&self, s: &StreamInfo) -> Option<String> {
        let group = self.group.is_some_and(|g| g != s.destination);
        let port = self.port.is_some_and(|p| p != s.port);
        let source = self
            .source
            .is_some_and(|a| s.source.is_some_and(|f| f != a));
        (group || port || source).then(|| {
            let from = s.source.map(|a| format!(" from {a}")).unwrap_or_default();
            format!("{}:{}{from}", s.destination, s.port)
        })
    }
}

/// The parameters with a transport file found for them: the first leg's fields not asked for
/// (see [`Wanted::of`]) filled from it, as a transport file given in the request fills them,
/// so only what was asked for is written into it.
fn with_found(
    params: &ReceiverStaged,
    want: Wanted,
    sdp: String,
    s: &StreamInfo,
    held: [Option<&StreamInfo>; 2],
) -> Result<ReceiverStaged, NmosError> {
    let mut p = params.clone();
    let moves = !held[0].is_some_and(|h| same_stream(h, s));
    if let Some(leg) = p.transport_params.get_mut(1).filter(|_| moves) {
        found_second_leg(leg, held[1], second_of(&sdp, s).as_ref())?;
    }
    p.transport_file = TransportFile::sdp(sdp);
    if let Some(leg) = p.transport_params.first_mut() {
        if want.group.is_none() {
            leg.multicast_ip = Some(
                s.destination
                    .is_multicast()
                    .then_some(IpAddr::V4(s.destination)),
            );
        }
        if want.source.is_none() {
            leg.source_ip = Some(s.source.map(IpAddr::V4));
        }
        if want.port.is_none() {
            leg.destination_port = Some(PortOrAuto::Port(s.port));
        }
    }
    Ok(p)
}

/// Applies a Sender's parameters in one edit: its destination (`auto`: the one it has), and
/// enabled or not.
pub fn activate_sender(
    core: &mut Core,
    (now_ms, unix_ms): (u64, u64),
    send: u32,
    params: &SenderStaged,
) -> Result<(), NmosError> {
    let current = core
        .patch()
        .send(send)
        .ok_or_else(|| NmosError::not_found("no such send"))?
        .clone();
    check_destination(params, &current)?;
    let leg = params.transport_params.first();
    let group = match leg.and_then(|l| l.destination_ip) {
        Some(IpOrAuto::Ip(IpAddr::V4(g))) => g,
        _ => current.group,
    };
    let port = match leg.and_then(|l| l.destination_port) {
        Some(PortOrAuto::Port(p)) => p,
        _ => current.port,
    };
    core.route_send_to(now_ms, unix_ms, send, (group, port), params.master_enable)
        .map_err(refused)
}

// ---- What an activation changed. ----

/// A number for what a Receiver receives: the groups, ports and sources of its legs, and the
/// format of its stream. The same for an activation that changes none of these (another
/// `sender_id`, another text of the same description), however often it is made: by this the
/// status monitors tell a repeated activation, which is a new start only once in 30 s.
pub fn receives(p: &ReceiverStaged) -> u64 {
    let streams = (p.transport_file.data.as_deref())
        .and_then(|t| Sdp::parse(t).ok())
        .map(|s| s.streams())
        .unwrap_or_default();
    let streams: Vec<_> = streams
        .iter()
        .map(|s| {
            let format = (s.sample_rate, s.channels, s.frames_per_packet);
            let to = (s.destination, s.port, s.source);
            (to, s.payload_type, s.encoding, format)
        })
        .collect();
    // A leg that is off receives nothing, whatever address it holds.
    let legs: Vec<_> = (p.transport_params.iter())
        .map(|l| {
            let to = (l.multicast_ip, l.source_ip, l.destination_port);
            (l.rtp_enabled == Some(true)).then_some(to)
        })
        .collect();
    number(&(streams, legs))
}

/// The same for what a Sender sends to: where.
pub fn sends(p: &SenderStaged) -> u64 {
    let legs: Vec<_> = (p.transport_params.iter())
        .map(|l| (l.destination_ip, l.destination_port))
        .collect();
    number(&legs)
}

/// A number for the activation a Receiver or Sender is in: another one at each, also at one
/// that changes nothing. None after a change made elsewhere, which is no activation.
pub fn taken<P>(active: &anyway_control_nmos::is05::Response<P>) -> Option<u64> {
    active.activation.activation_time.map(|t| number(&t))
}

fn number(what: &impl std::fmt::Debug) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    format!("{what:?}").hash(&mut h);
    h.finish()
}

// ---- The face. ----

/// Clocks: the engine's (`now_ms`, `unix_ms`), and TAI.
pub type Now = Arc<dyn Fn() -> (u64, u64) + Send + Sync>;
pub type Tai = Arc<dyn Fn() -> TaiTime + Send + Sync>;

/// What the faces of one node keep of their Receivers between requests, shared by them.
pub type Activated = Arc<Mutex<Activations>>;

/// See [`Activated`].
#[derive(Debug, Default)]
pub struct Activations {
    /// The Receivers activated since [`settle`] last took them.
    new: BTreeSet<Uuid>,
    /// The Receivers connected to an address given beside a `sender_id` whose own transport
    /// file says another, and that `sender_id`: the address stands when it is set again, where
    /// otherwise a staged address that is the held stream's is only a copy of `/active`.
    against: BTreeMap<Uuid, Uuid>,
}

fn activations(a: &Activated) -> MutexGuard<'_, Activations> {
    a.lock().unwrap_or_else(|p| p.into_inner())
}

/// After each request and each scheduled activation: the legs staged for a Receiver that was
/// activated become the legs that are active, as they are after an IS-05 activation. They
/// differ when the engine found the stream itself (a `sender_id` and no transport file): what
/// was staged was the stream before, and the next activation would join its addresses. A port
/// or an interface staged as `auto` stays so.
pub fn settle(api: &mut Api, activated: &Activated) {
    let ids = std::mem::take(&mut activations(activated).new);
    for id in ids {
        let Some(active) = api.receiver_active(id).map(|a| a.params.clone()) else {
            continue;
        };
        let Some(c) = api.receiver_mut(id).filter(|c| !c.locked()) else {
            continue;
        };
        let mut staged = c.staged().clone();
        let legs = staged.transport_params.iter_mut();
        for (leg, now) in legs.zip(&active.transport_params) {
            leg.multicast_ip = now.multicast_ip;
            leg.source_ip = now.source_ip;
            leg.rtp_enabled = now.rtp_enabled;
            if leg.destination_port != Some(PortOrAuto::Auto) {
                leg.destination_port = now.destination_port;
            }
        }
        if &staged != c.staged() {
            // Legs that are active meet the constraints.
            let _ = c.reset(staged);
        }
    }
}

/// The Connection API's face on the engine's core. Every change it applies moves `edits`
/// (after the core's lock is let go), so a snapshot taken across it is known to be stale.
pub struct CoreFace {
    pub core: Shared,
    pub settings: NodeSettings,
    pub now: Now,
    pub tai: Tai,
    pub edits: Arc<AtomicU64>,
    /// Shared with the channel map's face, which counts whose changes have their lines.
    pub known: SharedKnown,
    /// The Receivers activated through this face, for [`settle`].
    pub activated: Activated,
    /// Who the history names: NMOS, and the peer (none for a scheduled activation).
    pub who: FaceSource,
    /// The registry asked for a Sender's transport file (see [`FindTransportFile`]); none:
    /// discovery only.
    pub find: Option<Arc<dyn FindTransportFile>>,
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

    /// Makes `edit` as this face's peer. Of many in a minute from one address only the first
    /// have their lines; the rest are counted, or a controller that switches a Receiver back and
    /// forth would leave nothing else in the history.
    fn made<T>(&self, core: &mut Core, now_ms: u64, edit: impl FnOnce(&mut Core) -> T) -> T {
        let mut known = known_of(&self.known);
        let told = known.tells(&self.who);
        let (out, says) = core.made_by_telling(self.who.clone(), told, edit);
        if says {
            known.changed(now_ms, &self.who);
        }
        out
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

    /// For a Receiver enabled with no transport file: the parameters with one found (see the
    /// module's notes), or 500 saying where it was looked for. None: nothing to find (parked,
    /// or a file given), or a subscription held and the registry gave no file that fits (the
    /// held one is used, as before). With a subscription held and a `sender_id`, the registry
    /// is still asked, so a Receiver moved to another Sender takes that Sender's file and does
    /// not go on receiving the old stream under the new `sender_id`. The registry is asked with
    /// the core's lock let go; a change made meanwhile is met by the activation, which takes
    /// the lock again and uses the file found as a file given.
    fn find_file(
        &self,
        id: Uuid,
        params: &ReceiverStaged,
    ) -> Result<Option<ReceiverStaged>, NmosError> {
        if !params.master_enable || params.transport_file.data.is_some() {
            activations(&self.activated).against.remove(&id);
            return Ok(None);
        }
        let (held, held_stream, held_second) = {
            let c = lock(&self.core);
            let first = self
                .first_of(&c, id)
                .ok_or_else(|| NmosError::not_found("no such Receiver"))?;
            let h = held_by(c.patch(), first);
            // As /active shows them: what is joined, else what the patch holds.
            let joined = h.and_then(|s| c.joined(s.id));
            let saved = |i: usize| first_stream(h?.paths.get(i)?.sdp.as_deref()?);
            let stream = joined.map(|j| j.0.clone()).or_else(|| saved(0));
            let second = joined.and_then(|j| j.1.cloned()).or_else(|| saved(1));
            (h.is_some(), stream, second)
        };
        if held && (params.sender_id.is_none() || self.find.is_none()) {
            return Ok(None);
        }
        let mut want = Wanted::of(params.transport_params.first());
        // Held: the staging starts as a copy of /active, the held stream's addresses. Those
        // are not taken as asked for, so a sender_id alone moves the Receiver to that Sender
        // wherever it sends; an address given that differs from the held stream still is.
        let against = activations(&self.activated).against.remove(&id);
        let copied = against.is_none() || against != params.sender_id;
        if let Some(h) = held_stream.as_ref().filter(|_| copied) {
            if want.group == Some(h.destination) {
                want.group = None;
            }
            if want.port == Some(h.port) {
                want.port = None;
            }
            if want.source.is_some() && want.source == h.source {
                want.source = None;
            }
        }
        let mut why = Vec::new();
        let mut clashed = false;
        if let (Some(sender), Some(find)) = (params.sender_id, &self.find) {
            match find.sender_sdp(sender).map(|sdp| (first_stream(&sdp), sdp)) {
                Ok((Some(s), sdp)) => match want.clash(&s) {
                    None => {
                        let held = [held_stream.as_ref(), held_second.as_ref()];
                        return with_found(params, want, sdp, &s, held).map(Some);
                    }
                    // The Sender is not where the parameters say: one of the two is wrong,
                    // and which cannot be told, so its format is not used for another stream.
                    Some(at) => {
                        clashed = true;
                        let given = want.place();
                        why.push(format!(
                            "the registry's transport file for Sender {sender} is for {at}, not {given} as given"
                        ));
                    }
                },
                Ok((None, _)) => why.push(format!(
                    "the registry's transport file for Sender {sender} is not an SDP the engine reads"
                )),
                Err(e) => why.push(format!("Sender {sender}: {e}")),
            }
        }
        if held {
            if let Some(sender) = params.sender_id.filter(|_| clashed) {
                activations(&self.activated).against.insert(id, sender);
            }
            return Ok(None);
        }
        match want.group {
            Some(g) => {
                let found = lock(&self.core).sighted_at(g, want.port, want.source);
                if let Some(s) = found {
                    return with_found(
                        params,
                        want,
                        s.to_sdp(),
                        &s,
                        [held_stream.as_ref(), held_second.as_ref()],
                    )
                    .map(Some);
                }
                why.push("discovery (SAP, RAVENNA) holds no stream there".into());
            }
            None => why.push("no multicast_ip was given to look for a stream at".into()),
        }
        Err(NmosError::internal(format!(
            "no transport file was given and none was found for {}: {}",
            want.place(),
            why.join("; ")
        )))
    }
}

impl Face for CoreFace {
    fn check_sender(&mut self, id: Uuid, staged: &SenderStaged) -> Result<(), NmosError> {
        let c = lock(&self.core);
        not_pinned(&c)?;
        let send = self
            .send_of(&c, id)
            .and_then(|s| c.patch().send(s).cloned())
            .ok_or_else(|| NmosError::not_found("no such Sender"))?;
        check_destination(staged, &send)
    }

    /// What staging can tell now: the SDP the activation would receive, with the legs written
    /// in, reads and can be received (a bad group or port is 400 when staged, not when a
    /// scheduled activation comes due).
    fn check_receiver(&mut self, id: Uuid, staged: &ReceiverStaged) -> Result<(), NmosError> {
        let c = lock(&self.core);
        not_pinned(&c)?;
        let first = self
            .first_of(&c, id)
            .ok_or_else(|| NmosError::not_found("no such Receiver"))?;
        // Off, with no new file, whatever is held is let go unchecked (see
        // `activate_receiver`); the legs given are still checked.
        let off = !staged.master_enable && staged.transport_file.data.is_none();
        let sdp = if off {
            None
        } else {
            receiver_sdp(&c, first, staged)?
        };
        if let Some(sdp) = &sdp {
            second_path(&c, first, staged, sdp)?;
        } else {
            // Nothing to write the legs into: a group given must still be one to join.
            if let Some(leg) = staged.transport_params.first() {
                use anyway_control_face::adaptation::{sendable_group, sendable_port};
                if let Some(Some(ip)) = leg.multicast_ip {
                    match ip {
                        IpAddr::V4(g) if g.is_multicast() && sendable_group(g) => {}
                        _ => {
                            return Err(NmosError::bad_request(format!(
                                "{ip}: not a multicast group the engine joins"
                            )))
                        }
                    }
                }
                if let Some(PortOrAuto::Port(p)) = leg.destination_port {
                    if !sendable_port(p) {
                        return Err(NmosError::bad_request(format!(
                            "{p}: not a port the engine receives on"
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    fn read_transport_file(
        &mut self,
        _id: Uuid,
        file: &TransportFile,
    ) -> Result<Vec<ReceiverLeg>, NmosError> {
        transport_file_legs(&self.settings, file)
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
            let before = c.patch().send(send).cloned();
            let after = self.made(&mut c, now.0, |c| {
                activate_sender(c, now, send, params)?;
                let after = c.patch().send(send).cloned();
                // The same again: applied again (IS-05 "Re-Activating"), not only answered.
                if before == after {
                    c.set_send_again(now.0, now.1, send);
                }
                Ok::<_, NmosError>(after)
            })?;
            if before != after {
                // Moved before the core's lock goes: a snapshot taken after this sees it.
                self.edits.fetch_add(1, Ordering::SeqCst);
            }
            after.map(|s| sender_active(&c, &self.settings, &s))
        };
        let mut params_now = applied.ok_or_else(|| NmosError::not_found("no such Sender"))?;
        wait_reopened(&self.core, id, self);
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
        // As staged, before a file found by discovery is filled in: a file or a Sender names a
        // device; an address alone is played by its address (the resolver's rule 21).
        let by_address = params.transport_file.data.is_none() && params.sender_id.is_none();
        let found = self.find_file(id, params)?;
        let params = found.as_ref().unwrap_or(params);
        let now = (self.now)();
        let result = {
            let mut c = lock(&self.core);
            let first = self
                .first_of(&c, id)
                .ok_or_else(|| NmosError::not_found("no such Receiver"))?;
            let before = c.patch().subscriptions.clone();
            let outputs = pair(first, c.patch().outputs.len());
            let played: Vec<_> = outputs.iter().map(|o| plays(&c, *o)).collect();
            let r = self.made(&mut c, now.0, |c| {
                activate_receiver(c, now, first, params, by_address)?;
                // As a channel map's: what was written over is named.
                for (output, was) in outputs.iter().zip(&played) {
                    let now_plays = plays(c, *output);
                    if now_plays != *was {
                        c.say_output(now.1, *output, was, &now_plays);
                    }
                }
                // As for a Sender.
                if params.master_enable && c.patch().subscriptions == before {
                    if let Some(id) = held_by(c.patch(), first).map(|s| s.id) {
                        c.set_again(now.0, now.1, id);
                    }
                }
                Ok::<_, NmosError>(())
            });
            if c.patch().subscriptions != before {
                self.edits.fetch_add(1, Ordering::SeqCst);
            }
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
        let mut params_now = result?;
        activations(&self.activated).new.insert(id);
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

/// The longest an activation waits for its send to reopen (see `wait_reopened`). Well under
/// a controller's patience (AMWA nmos-testing gives an answer 1 s); a send opens in tens of
/// milliseconds.
pub const REOPEN_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// IS-05: an immediate activation answers "only once the transport parameters have been
/// applied to the underlying sender". A send the activation reopened is Opening, with no
/// description, until the engine's runner reports it sending (tens of milliseconds); until
/// then its transport file is 404. So the activation waits, the core's lock not held, for the
/// send to leave Opening, at most [`REOPEN_WAIT`]. A send that cannot open (disabled, no
/// network, no clock) is not Opening, and is not waited for. A scheduled activation waits the
/// same way, so `/active` and the transport file change together.
///
/// The caller holds the NMOS node's lock throughout (the listener and the refresh both do), so
/// other NMOS requests queue behind the wait: bounded by [`REOPEN_WAIT`]. A send held Opening
/// while the engine waits out a lost lock (`open_waits`) costs the full wait and gains nothing;
/// the answer is still right.
fn wait_reopened(core: &Shared, id: Uuid, face: &CoreFace) {
    let until = std::time::Instant::now() + REOPEN_WAIT;
    loop {
        let opening = {
            let c = lock(core);
            face.send_of(&c, id)
                .and_then(|s| c.send_state(s))
                .is_some_and(|st| st.fine == SendFine::Opening && st.sdp.is_none())
        };
        if !opening || std::time::Instant::now() >= until {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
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
/// registrations the handler had queued, when one was dropped.
#[derive(Debug, Default)]
pub struct Synced {
    pub changes: Changes,
    pub queued: Vec<Registration>,
}

/// The resources the Connection API changed since the last call, to register again. The handler
/// writes the `receiver_id` a controller gave over IS-05 into the Sender's IS-04 subscription;
/// that is taken out here, from the resource served as well.
pub fn take_changed(api: &mut Api) -> Vec<Registration> {
    names_no_receiver(api);
    let mut changed = api.take_changed();
    for r in &mut changed {
        if let Registration::Sender(s) = r {
            s.subscription.receiver_id = None;
        }
    }
    changed
}

/// IS-04 "Behaviour: Nodes": a Sender's `subscription.receiver_id` is null, except for a unicast
/// one that sends to an NMOS Receiver. Every NMOS Sender of the engine is multicast
/// (`describe`), so it is always null; `/active` shows what a controller gave.
fn names_no_receiver(api: &mut Api) {
    for s in &mut api.resources_mut().senders {
        s.subscription.receiver_id = None;
    }
}

/// Brings `api` in line with a snapshot at TAI time `now`: the IS-04 resources (versions
/// carried; a Receiver's `sender_id` kept while what IS-05 set is still what is active),
/// and the Connection API (a Sender or Receiver added; its `/active` set again when it was
/// changed from elsewhere, its staging left alone). One that is gone is dropped; the registrations
/// queued by then are returned, without its own.
pub fn sync(api: &mut Api, served: &mut Served, snap: Snapshot, now: TaiTime) -> Synced {
    let Snapshot {
        mut resources,
        senders,
        receivers,
        mapped: _,
    } = snap;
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
    // One that is gone is dropped alone: the others keep their staging and the activation they
    // are in.
    let mut queued = Vec::new();
    let gone: Vec<Uuid> = (served.senders.difference(&next.senders))
        .chain(served.receivers.difference(&next.receivers))
        .copied()
        .collect();
    if !gone.is_empty() {
        for id in &gone {
            api.remove_sender(*id);
            api.remove_receiver(*id);
        }
        // What was waiting to be registered, but for what is gone.
        queued = take_changed(api);
        queued.retain(|r| !gone.contains(&r.core().id));
        served.senders.retain(|id| next.senders.contains(id));
        served.receivers.retain(|id| next.receivers.contains(id));
    }
    *api.resources_mut() = resources;
    for (id, active, constraints) in senders {
        if !served.senders.contains(&id) {
            if let Ok(c) = Connection::new(active.clone(), constraints) {
                if api.add_sender(id, c, active).is_ok() {
                    served.senders.insert(id);
                }
            }
            continue;
        }
        // A change from elsewhere: /active follows; what a controller staged (and any
        // activation pending) is left as it is (IS-05 keeps staged apart from active).
        if api
            .sender(id)
            .is_some_and(|c| c.constraints() != &constraints)
        {
            if let Some(c) = api.sender_mut(id) {
                let _ = c.set_constraints(constraints);
            }
        }
        if api
            .sender_active(id)
            .is_some_and(|a| !same_sender(&active, &a.params))
        {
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
            api.set_receiver_active(id, active, now);
        }
    }
    names_no_receiver(api);
    Synced { changes, queued }
}
