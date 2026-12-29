// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Dante lines over AES70 (AnywayEngine class version 5): the core's document and states as the
//! face's entries, and the face's changes as the core's calls. What a person reads comes from the core
//! word for word; nothing here says that a Dante receiver plays.

use std::net::Ipv4Addr;

use anyway_control_face::numbers::{
    dante_carrier, dante_line, dante_line_flags, dante_receiver, dante_source,
};
use anyway_control_face::wire::{
    DanteCarrierEntry, DanteChannelEntry, DanteLineEntry, DanteLinesEntry, DanteReceiverEntry,
    DanteSourceEntry,
};
use anyway_control_face::{Applied, Change, Refused as FaceRefused};

use super::host::wire_time;
use crate::core::lines::{Carrier, LineNow};
use crate::core::{Core, Refused};
use crate::dante::document::{session_of, Id, LineError, Receiver};
use crate::dante::line::{ReceiverState, SourceState};
use crate::send_state::SendFine;

pub(super) fn refused(e: LineError) -> FaceRefused {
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
        | LineError::NobodyHere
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
        LineError::Looking(_) => FaceRefused::NotYet,
        LineError::Paired(_)
        | LineError::OtherSystem(_)
        | LineError::SameAddress(_)
        | LineError::NotCarrier(_)
        | LineError::Elsewhere { .. }
        | LineError::StillSent(_)
        | LineError::NoDocument(_)
        | LineError::Namesake { .. } => FaceRefused::InTheWay,
        LineError::NoAddress | LineError::Newer(_) => FaceRefused::Failed,
        LineError::TooManyBlocks { .. } | LineError::TooManyChannels { .. } => FaceRefused::TooMany,
        LineError::BadSize(_) | LineError::BadOrder => FaceRefused::OutOfRange,
        LineError::BadName | LineError::BadLabel => FaceRefused::BadText,
        LineError::NameTaken(_) | LineError::HomeOfBlocks(_) => FaceRefused::InTheWay,
    }
}

/// One of the changes of the Dante lines; None: it is none.
pub(super) fn edit(
    core: &mut Core,
    now_ms: u64,
    unix_ms: u64,
    change: &Change,
) -> Option<Result<Applied, Refused>> {
    let done = |r: Result<(), Refused>| r.map(|()| Applied::Done);
    Some(match change {
        Change::AddDanteLine { receiver, channels } => {
            let receiver = Receiver {
                device: Id(receiver.device_id),
                name: receiver.name.clone(),
                model: receiver.model.clone(),
                paired_unix_ms: unix_ms,
            };
            core.add_line(now_ms, unix_ms, receiver, *channels)
                .map(|uid| Applied::DanteLine(uid.0))
        }
        Change::RemoveDanteLine { uid } => done(core.remove_line(now_ms, unix_ms, Id(*uid))),
        Change::SetDanteRoute {
            uid,
            channel,
            source,
        } => {
            // Whose stream it is: the name alone would take whoever has it.
            let found = source.as_ref().map(|s| {
                let origin: Option<Ipv4Addr> = s.origin.parse().ok();
                core.line_source(&s.stream, s.channel, origin, s.session)
            });
            match found.transpose() {
                Ok(s) => done(core.route_line(now_ms, unix_ms, Id(*uid), *channel, s)),
                Err(e) => Err(core.line_refused(unix_ms, e)),
            }
        }
        Change::AcceptDanteReceiver { uid, device_id } => {
            done(core.accept_line_receiver(now_ms, unix_ms, Id(*uid), Id(*device_id)))
        }
        Change::SetDanteDelay { ms } => done(core.set_line_delay(now_ms, unix_ms, *ms)),
        Change::SetDanteChain(ids) => match ids.as_slice() {
            [id] => done(core.choose_carrier(now_ms, unix_ms, Id(*id))),
            _ => Err(core.line_refused(unix_ms, LineError::BadChain.into())),
        },
        Change::PutDanteDocument(_) => Err(core.refuse_document(unix_ms)),
        _ => return None,
    })
}

/// All the lines, for GetDanteLines; None where the engine does not carry any.
pub(super) fn lines(core: &Core, now_ms: u64) -> Option<DanteLinesEntry> {
    let now = core.lines()?;
    let doc = now.document;
    let chain = core
        .line_carriers()
        .into_iter()
        .map(|(c, state)| DanteCarrierEntry {
            device_id: c.id.0,
            name: c.name,
            state: match state {
                Carrier::Unknown => dante_carrier::UNKNOWN,
                Carrier::Sends => dante_carrier::SENDS,
                Carrier::Ready => dante_carrier::READY,
                Carrier::NotHere => dante_carrier::NOT_HERE,
            },
        });
    Some(DanteLinesEntry {
        system: doc.map_or([0; 16], |d| d.system.0),
        delay_ms: doc.map_or(crate::dante::document::DELAYS_MS[0], |d| d.chain.delay_ms),
        chain: chain.collect(),
        max_lines: core.patch().profile.lines() as u16,
        wait: core.lines_wait_s(now_ms) as u16,
        // The face counts and numbers them.
        total: 0,
        generation: 0,
        text: now.why_not.map(String::from).unwrap_or_default(),
        lines: now.lines.into_iter().map(line).collect(),
    })
}

fn line(l: LineNow<'_>) -> DanteLineEntry {
    let of = l.line;
    let state = match (&l.standby, l.shared, l.send.map(|s| s.fine)) {
        (Some(_), ..) => dante_line::NOT_OUR_TURN,
        (_, Some((_, false)), _) => dante_line::TAKEN,
        (.., None) => dante_line::UNKNOWN,
        (.., Some(SendFine::Sending)) => dante_line::SENDING,
        (.., Some(SendFine::NoClock)) => dante_line::NO_CLOCK,
        (.., Some(SendFine::Failed)) => dante_line::FAILED,
        _ => dante_line::NOT_SENT,
    };
    let mut flags = 0;
    for (on, bit) in [
        (
            matches!(l.shared, Some((_, true))),
            dante_line_flags::INTRUDER,
        ),
        (l.name_taken, dante_line_flags::NAME_TAKEN),
        (l.two_versions, dante_line_flags::TWO_VERSIONS),
    ] {
        flags |= if on { bit } else { 0 };
    }
    let all = (1..=of.channels).zip(l.channels).zip(l.acceptable);
    let channels = all.map(|((c, (state, text)), acceptable)| {
        let source = of.route(c).map(|r| {
            let session = session_of(r.sdp.as_deref());
            DanteSourceEntry {
                stream: r.stream.clone(),
                origin: session.map_or_else(String::new, |s| s.0.to_string()),
                session: session.map_or(0, |s| s.1),
                channel: r.from,
            }
        });
        DanteChannelEntry {
            source: source.unwrap_or_default(),
            // Those with no number of their own are silent, and their text says why.
            state: match state {
                SourceState::Sent if acceptable => dante_source::MAY_BE_ANOTHER,
                _ if acceptable => dante_source::ANOTHER,
                SourceState::Unknown => dante_source::UNKNOWN,
                SourceState::None => dante_source::NONE,
                SourceState::Sent => dante_source::SENT,
                SourceState::OtherClock => dante_source::OTHER_CLOCK,
                SourceState::NoClock => dante_source::NO_CLOCK,
                SourceState::NotSent
                | SourceState::Silent
                | SourceState::NoChannel
                | SourceState::Loop => dante_source::SILENT,
            },
            text: text.map(String::from).unwrap_or_default(),
        }
    });
    DanteLineEntry {
        uid: of.uid.0,
        number: of.number,
        name: of.name(),
        group: of.group.to_string(),
        port: of.port,
        channels: channels.collect(),
        receiver: DanteReceiverEntry {
            device_id: of.receiver.device.0,
            name: of.receiver.name.clone(),
            model: of.receiver.model.clone(),
        },
        paired: wire_time(of.receiver.paired_unix_ms),
        receiver_state: match l.receiver {
            ReceiverState::Unknown => dante_receiver::UNKNOWN,
            ReceiverState::Here => dante_receiver::HERE,
            ReceiverState::Renamed { .. } => dante_receiver::RENAMED,
            ReceiverState::OtherUnit { .. } => dante_receiver::OTHER_UNIT,
            ReceiverState::ByNameOnly => dante_receiver::BY_NAME_ONLY,
            ReceiverState::Gone { .. } => dante_receiver::GONE,
        },
        heard: match l.receiver {
            ReceiverState::OtherUnit { device, .. } => device.0,
            _ => [0; 16],
        },
        changes: of.change_count(),
        state,
        flags,
        text: l.why.map(String::from).unwrap_or_default(),
    }
}

/// The document as the computers of a system pass it on; None before the first line.
pub(super) fn document(core: &Core) -> Option<Vec<u8>> {
    let text = core.lines()?.document?.to_shared_text().ok()?;
    Some(text.into_bytes())
}
