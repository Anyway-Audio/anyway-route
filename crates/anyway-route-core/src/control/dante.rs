// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Dante output blocks over AES70 (AnywayEngine class version 7): the core's document and states
//! as the face's entries, and the face's changes as the core's calls. What a person reads comes from
//! the core word for word; nothing here says that a Dante receiver plays.

use std::net::Ipv4Addr;

use anyway_control_face::numbers::{
    dante_carrier, dante_engine_kind, dante_line, dante_line_flags, dante_rank, dante_source,
};
use anyway_control_face::wire::{
    DanteBlockChannelEntry, DanteBlockEntry, DanteBlocksEntry, DanteEngineEntry, DanteSourceEntry,
};
use anyway_control_face::{Applied, Change, Refused as FaceRefused};

use crate::core::lines::{Carrier, LineNow};
use crate::core::{Core, Refused};
use crate::dante::document::{session_of, Id, Kind, LineError, Rank};
use crate::dante::line::SourceState;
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
        LineError::NotHere | LineError::NotBuilt(_) => FaceRefused::NotImplemented,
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

/// One of the changes of the Dante output blocks; None: it is none. Those of the lines alone
/// (AddDanteLine, AcceptDanteReceiver, SetDanteDelay, SetDanteSetUp) the face answers
/// NotImplemented itself from class version 7 on, as this engine has blocks.
pub(super) fn edit(
    core: &mut Core,
    now_ms: u64,
    unix_ms: u64,
    change: &Change,
) -> Option<Result<Applied, Refused>> {
    let done = |r: Result<(), Refused>| r.map(|()| Applied::Done);
    // Built in a later task of the blocks; until then refused, and said.
    let mut later =
        |what: &'static str| Err(core.line_refused(unix_ms, LineError::NotBuilt(what).into()));
    Some(match change {
        Change::SetDanteBlockDelay { uid, ms } => {
            done(core.set_block_delay(now_ms, unix_ms, Id(*uid), *ms))
        }
        Change::TakeOverDanteBlocks(_) => later("Take over now"),
        Change::SetDanteBlockOrder { .. } => later("the order of the blocks"),
        Change::RebalanceDanteBlocks => later("Rebalance"),
        Change::AddDanteBlock {
            name,
            channels,
            home,
        } => core
            .add_block(now_ms, unix_ms, name, *channels, Id(*home))
            .map(|uid| Applied::DanteLine(uid.0)),
        Change::RenameDanteBlock { uid, name } => {
            done(core.rename_block(now_ms, unix_ms, Id(*uid), name))
        }
        Change::SetDanteLabel {
            uid,
            channel,
            label,
        } => done(core.set_block_label(now_ms, unix_ms, Id(*uid), *channel, label)),
        Change::SetDanteBlockHome { uid, home } => {
            done(core.set_block_home(now_ms, unix_ms, Id(*uid), Id(*home)))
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
        // One engine sends the blocks in this version; the ranks wait for several.
        Change::SetDanteBlockChain(ids) => match ids.as_slice() {
            [(id, _)] => done(core.choose_carrier(now_ms, unix_ms, Id(*id))),
            _ => Err(core.line_refused(unix_ms, LineError::BadChain.into())),
        },
        Change::SetDanteChain(ids) => match ids.as_slice() {
            [id] => done(core.choose_carrier(now_ms, unix_ms, Id(*id))),
            _ => Err(core.line_refused(unix_ms, LineError::BadChain.into())),
        },
        Change::PutDanteDocument(_) => Err(core.refuse_document(unix_ms)),
        Change::AddDanteLine { .. }
        | Change::AcceptDanteReceiver { .. }
        | Change::SetDanteDelay { .. }
        | Change::SetDanteSetUp { .. } => Err(LineError::NotHere.into()),
        _ => return None,
    })
}

/// All the blocks, in their order, for GetDanteBlocks (the face makes the pages, 8 at most); None
/// where the engine does not carry any.
pub(super) fn blocks(core: &Core, now_ms: u64) -> Option<DanteBlocksEntry> {
    let now = core.lines()?;
    let doc = now.document;
    let own = core.own_line_id();
    let profile = core.patch().profile;
    let sent = now.lines.iter().filter(|l| l.send.is_some()).count();
    let chain = core.line_carriers().into_iter().map(|(c, state)| {
        let (max_blocks, max_channels) = match Some(c.id) == own {
            true => (profile.blocks(), profile.block_channels()),
            false => c.limits(),
        };
        DanteEngineEntry {
            device_id: c.id.0,
            name: c.name.clone(),
            kind: match c.kind {
                Kind::Node => dante_engine_kind::NODE,
                Kind::Conductor => dante_engine_kind::CONDUCTOR,
            },
            rank: match c.rank {
                Rank::None => dante_rank::NONE,
                Rank::Primary => dante_rank::PRIMARY,
                Rank::Secondary => dante_rank::SECONDARY,
            },
            state: match state {
                Carrier::Unknown => dante_carrier::UNKNOWN,
                Carrier::Sends => dante_carrier::SENDS,
                Carrier::Ready => dante_carrier::READY,
                Carrier::NotHere => dante_carrier::NOT_HERE,
            },
            // What another sends, Task 7 asks it.
            sends: match Some(c.id) == own {
                true => u16::try_from(sent).unwrap_or(u16::MAX),
                false => 0,
            },
            max_blocks: u16::try_from(max_blocks).unwrap_or(u16::MAX),
            max_channels: u16::try_from(max_channels).unwrap_or(u16::MAX),
        }
    });
    let order = doc.map(|d| d.block_order()).unwrap_or_default();
    let mut all = now.lines;
    all.sort_by_key(|l| order.iter().position(|u| *u == l.line.uid));
    Some(DanteBlocksEntry {
        system: doc.map_or([0; 16], |d| d.system.0),
        chain: chain.collect(),
        wait: core.lines_wait_s(now_ms) as u16,
        // The face counts and numbers them.
        total: 0,
        generation: 0,
        blocks: all.into_iter().map(|l| block(l, own)).collect(),
        text: now.why_not.map(String::from).unwrap_or_default(),
    })
}

fn block(l: LineNow<'_>, own: Option<Id>) -> DanteBlockEntry {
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
    // Who is heard sending it: this engine, where it does. (Another's ID comes with Task 7.)
    let sender = match l.send.map(|s| s.fine) {
        Some(SendFine::Sending) => own,
        _ => None,
    };
    let mut flags = 0;
    for (on, bit) in [
        (
            matches!(l.shared, Some((_, true))),
            dante_line_flags::INTRUDER,
        ),
        (l.name_taken, dante_line_flags::NAME_TAKEN),
        (l.two_versions, dante_line_flags::TWO_VERSIONS),
        (
            sender.is_some_and(|s| s != l.home),
            dante_line_flags::AWAY_FROM_HOME,
        ),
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
        DanteBlockChannelEntry {
            label: l
                .labels
                .get(usize::from(c) - 1)
                .cloned()
                .unwrap_or_default(),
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
            // Measured for the block's own delay, Task 6.
            late_ms: 0,
        }
    });
    DanteBlockEntry {
        uid: of.uid.0,
        number: of.number,
        name: l.name.to_string(),
        group: of.group.to_string(),
        port: of.port,
        channels: channels.collect(),
        delay_ms: l.delay_ms,
        home: l.home.0,
        sender: sender.map_or([0; 16], |s| s.0),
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
