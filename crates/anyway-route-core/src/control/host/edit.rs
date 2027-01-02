// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! One change of the face, as the core's own call.

use super::*;

/// A refusal of the core as the face answers it.
pub fn refused(e: Refused) -> FaceRefused {
    match e {
        Refused::NotSaved(_) => FaceRefused::NotSaved,
        // The engine's patch is fixed by its file (--pinned): locked, as a controller's lock would.
        Refused::Pinned => FaceRefused::Locked,
        // A pin the engine could not honour: it runs no clock that may serve.
        Refused::CannotServe => FaceRefused::NotImplemented,
        Refused::Line(e) => dante::refused(e),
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

/// The core's own words for a refusal, and their numbers.
pub(super) fn reason(e: &Refused) -> ReasonEntry {
    let line = e.line();
    ReasonEntry {
        text: line.to_string(),
        parts: part_entries(&line.numbers()),
    }
}

/// Whether `id` is a send's endpoint (else a subscription's or a path's).
pub(super) fn is_send(core: &Core, id: u32) -> bool {
    core.patch().send(id).is_some()
}

/// Applies one change to the core, at `now`, for the session whose peer is `peer` (None: the
/// engine's own code, or a session inside this process).
pub(crate) fn edit(
    core: &mut Core,
    now: &FaceTime,
    change: Change,
    peer: Option<SocketAddr>,
    why: &mut Option<ReasonEntry>,
) -> Result<Applied, FaceRefused> {
    let mut refused = |e: Refused| {
        *why = Some(reason(&e));
        refused(e)
    };
    let (now_ms, unix_ms) = (now.mono_ms, now.epoch_ms());
    let r: Result<Applied, Refused> = {
        let done = |r: Result<(), Refused>| r.map(|()| Applied::Done);
        if let Some(r) = dante::edit(core, now_ms, unix_ms, &change) {
            return r.map_err(refused);
        }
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
                    delay_us: None,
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
            Change::Take(t) => return routes::take(core, now_ms, unix_ms, t, &mut refused),
            // Whether it is protected matters to who may: the face has asked.
            Change::PutSet { set, .. } => return routes::put_set(core, unix_ms, set),
            Change::TakePlace { place, known } => {
                return routes::take_place(core, unix_ms, place, known)
            }
            Change::SetPlacePlays(on) => return routes::set_place_plays(core, unix_ms, on),
            Change::SetLinkOffset { id, us } => {
                return sound::set_delay(core, now_ms, unix_ms, id.0, us, &mut refused)
            }
            Change::SetSenderAddress { id, at } => {
                return sound::set_send_address(core, now_ms, unix_ms, id.0, at, &mut refused)
            }
            // Not kept by the engine: it has no phantom power; it is
            // restarted by its service manager, and its patch file is its own to reset.
            _ => return Err(FaceRefused::NotImplemented),
        }
    };
    r.map_err(refused)
}

/// The core's name for one of the face's objects; None for an object a later face adds.
pub(super) fn label_of(object: FaceObject) -> Option<LabelOf> {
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
pub(super) fn may_send_to(
    src: &ChangeSource,
    change: &Change,
) -> Result<(), anyway_control_device::Refusal> {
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
