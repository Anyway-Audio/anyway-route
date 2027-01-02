// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Dante output blocks over AES70 (AnywayEngine class version 7): the core's document and states
//! as the face's entries, and the face's changes as the core's calls. What a person reads comes from
//! the core word for word; nothing here says that a Dante receiver plays.

use std::net::Ipv4Addr;

use anyway_control_face::numbers::{
    dante_carrier, dante_document, dante_engine_kind, dante_fit, dante_line, dante_line_flags,
    dante_rank, dante_source,
};
use anyway_control_face::wire::{
    DanteBlockChannelEntry, DanteBlockEntry, DanteBlocksEntry, DanteEngineEntry, DanteFitEntry,
    DantePresenceEntry, DanteSourceEntry,
};
use anyway_control_face::{Applied, Change, Refused as FaceRefused};

use crate::core::lines::{Carrier, LineNow};
use crate::core::{Core, Refused};
use crate::dante::document::{session_of, Holds, Id, Kind, LineError, Rank};
use crate::dante::line::SourceState;
use crate::dante::peers::{Fit, Presence, FITS_MAX, SENDING_MAX};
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
        LineError::Looking(_) | LineError::CannotSend(_) => FaceRefused::NotYet,
        LineError::Paired(_)
        | LineError::OtherSystem(_)
        | LineError::SameAddress(_)
        | LineError::NotCarrier(_)
        | LineError::Elsewhere { .. }
        | LineError::StillSent(_)
        | LineError::NoDocument(_)
        | LineError::Namesake { .. } => FaceRefused::InTheWay,
        LineError::NoAddress | LineError::Newer(_) => FaceRefused::Failed,
        LineError::TooManyBlocks { .. }
        | LineError::TooManyChannels { .. }
        | LineError::NoPlaceFor(_) => FaceRefused::TooMany,
        LineError::BadSize(_) | LineError::BadOrder => FaceRefused::OutOfRange,
        LineError::BadName | LineError::BadLabel => FaceRefused::BadText,
        LineError::NameTaken(_) | LineError::HomeOfBlocks(_) | LineError::OnlyCarrier(_) => {
            FaceRefused::InTheWay
        }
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
    Some(match change {
        Change::SetDanteBlockDelay { uid, ms } => {
            done(core.set_block_delay(now_ms, unix_ms, Id(*uid), *ms))
        }
        Change::TakeOverDanteBlocks(to) => done(core.take_over(now_ms, unix_ms, Id(*to))),
        Change::SetDanteBlockOrder { uids, take_over } => {
            let order: Vec<Id> = uids.iter().map(|b| Id(*b)).collect();
            done(core.set_block_order(now_ms, unix_ms, &order, *take_over))
        }
        Change::RebalanceDanteBlocks => done(core.rebalance(now_ms, unix_ms)),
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
        // The chain, with a rank for each engine; from an older controller, none.
        Change::SetDanteBlockChain(ids) => {
            let chain: Option<Vec<(Id, Rank)>> = ids
                .iter()
                .map(|(id, r)| Some((Id(*id), rank_of(*r)?)))
                .collect();
            match chain {
                Some(chain) => done(core.set_block_chain(now_ms, unix_ms, &chain)),
                None => Err(core.line_refused(unix_ms, LineError::BadChain.into())),
            }
        }
        Change::SetDanteChain(ids) => {
            let chain: Vec<(Id, Rank)> = ids.iter().map(|id| (Id(*id), Rank::None)).collect();
            done(core.set_block_chain(now_ms, unix_ms, &chain))
        }
        // From a page or another engine of the chain alike: joined with this one's.
        // From a page or another engine of the chain alike: joined with this one's. Bytes that are
        // no text do not read as a document either, and are said so.
        Change::PutDanteDocument(bytes) => {
            let text = String::from_utf8_lossy(bytes);
            core.take_lines(now_ms, unix_ms, &text).map(|h| {
                Applied::DanteDocument(match h {
                    Holds::Given => dante_document::GIVEN,
                    Holds::Kept => dante_document::KEPT,
                    Holds::Joined => dante_document::JOINED,
                })
            })
        }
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
    let senders = core.block_senders(now_ms);
    let chain = core.line_carriers(now_ms).into_iter().map(|(c, state)| {
        let (max_blocks, max_channels) = match Some(c.id) == own {
            true => (profile.blocks(), profile.block_channels()),
            false => c.limits(),
        };
        DanteEngineEntry {
            device_id: c.id.0,
            name: c.name.clone(),
            kind: kind_number(c.kind),
            rank: rank_number(c.rank),
            state: match state {
                Carrier::Unknown => dante_carrier::UNKNOWN,
                Carrier::Sends => dante_carrier::SENDS,
                Carrier::Ready => dante_carrier::READY,
                Carrier::NotHere => dante_carrier::NOT_HERE,
            },
            sends: {
                let its = senders.values().filter(|s| s.contains(&c.id)).count();
                u16::try_from(its).unwrap_or(u16::MAX)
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
        blocks: all
            .into_iter()
            .map(|l| {
                let its = senders.get(&l.line.uid);
                // Of several for a moment: this engine, else the one that is to.
                let seat = core.block_seat(l.line.uid);
                let sender = its.and_then(|s| {
                    let one = own.into_iter().chain(seat).find(|e| s.contains(e));
                    one.or(s.first().copied())
                });
                block(l, sender)
            })
            .collect(),
        text: now.why_not.map(String::from).unwrap_or_default(),
    })
}

/// Every text that [`blocks`] gives now, with what it was made from.
pub(super) fn texts(core: &Core) -> Vec<crate::line::Line> {
    let Some(now) = core.lines() else {
        return Vec::new();
    };
    let of = |l: LineNow<'_>| l.channels.into_iter().filter_map(|c| c.1).chain(l.why);
    let all = now.lines.into_iter().flat_map(of).chain(now.why_not);
    all.collect()
}

/// `sender`: the engine heard sending it.
fn block(l: LineNow<'_>, sender: Option<Id>) -> DanteBlockEntry {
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

/// What another engine of the chain reads of this one (GetDantePresence); None where it carries no
/// blocks.
pub(super) fn presence(core: &Core) -> Option<DantePresenceEntry> {
    core.lines()?;
    Some(presence_entry(&core.presence()))
}

fn kind_number(k: Kind) -> u8 {
    match k {
        Kind::Node => dante_engine_kind::NODE,
        Kind::Conductor => dante_engine_kind::CONDUCTOR,
    }
}

fn rank_of(n: u8) -> Option<Rank> {
    match n {
        dante_rank::NONE => Some(Rank::None),
        dante_rank::PRIMARY => Some(Rank::Primary),
        dante_rank::SECONDARY => Some(Rank::Secondary),
        _ => None,
    }
}

fn rank_number(r: Rank) -> u8 {
    match r {
        Rank::None => dante_rank::NONE,
        Rank::Primary => dante_rank::PRIMARY,
        Rank::Secondary => dante_rank::SECONDARY,
    }
}

pub fn presence_entry(p: &Presence) -> DantePresenceEntry {
    let fit = |f: Fit| match f {
        Fit::Unknown => dante_fit::UNKNOWN,
        Fit::Within5 => dante_fit::WITHIN_5,
        Fit::Within10 => dante_fit::WITHIN_10,
        Fit::TooLate => dante_fit::TOO_LATE,
    };
    DantePresenceEntry {
        device_id: p.id.0,
        kind: kind_number(p.kind),
        rank: rank_number(p.rank),
        max_blocks: p.max_blocks,
        max_channels: p.max_channels,
        sending: p.sending.iter().take(SENDING_MAX).map(|id| id.0).collect(),
        fits: p
            .fits
            .iter()
            .take(FITS_MAX)
            .map(|(stream, f)| DanteFitEntry {
                stream: stream.clone(),
                fit: fit(*f),
            })
            .collect(),
        digest: p.digest,
        changes: p.changes,
        rebalance: p.rebalance,
        cannot_send: p.cannot_send,
    }
}

/// Another engine's presence, as it answered: untrusted. Its numbers are known ones, its lists
/// within what an answer carries, each stream's name text ([`crate::patch::check_text`]), and no ID
/// zero; then sorted, as the rule reads them.
pub fn presence_of(e: &DantePresenceEntry) -> Result<Presence, LineError> {
    let bad = |why: &str| LineError::Unreadable(format!("a presence: {why}"));
    let id = Id(e.device_id);
    if id == Id::default() {
        return Err(bad("no device ID"));
    }
    let kind = match e.kind {
        dante_engine_kind::NODE => Kind::Node,
        dante_engine_kind::CONDUCTOR => Kind::Conductor,
        _ => return Err(bad("a kind not known here")),
    };
    let rank = match e.rank {
        dante_rank::NONE => Rank::None,
        dante_rank::PRIMARY => Rank::Primary,
        dante_rank::SECONDARY => Rank::Secondary,
        _ => return Err(bad("a rank not known here")),
    };
    if e.sending.len() > SENDING_MAX || e.fits.len() > FITS_MAX {
        return Err(bad("longer lists than an answer carries"));
    }
    let mut sending: Vec<Id> = e.sending.iter().map(|b| Id(*b)).collect();
    if sending.contains(&Id::default()) {
        return Err(bad("a block of ID zero"));
    }
    sending.sort_unstable();
    sending.dedup();
    let mut fits = Vec::with_capacity(e.fits.len());
    for f in &e.fits {
        crate::patch::check_text("a stream's name", &f.stream).map_err(|_| bad("a name"))?;
        let fit = match f.fit {
            dante_fit::UNKNOWN => Fit::Unknown,
            dante_fit::WITHIN_5 => Fit::Within5,
            dante_fit::WITHIN_10 => Fit::Within10,
            dante_fit::TOO_LATE => Fit::TooLate,
            _ => return Err(bad("a fit not known here")),
        };
        fits.push((f.stream.clone(), fit));
    }
    fits.sort();
    fits.dedup_by(|a, b| a.0 == b.0);
    Ok(Presence {
        id,
        kind,
        rank,
        max_blocks: e.max_blocks,
        max_channels: e.max_channels,
        sending,
        fits,
        digest: e.digest,
        changes: e.changes,
        rebalance: e.rebalance,
        cannot_send: e.cannot_send,
    })
}
