// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The records, enums and error the app sees (aes-coordination
//! `notes/mobile/2026-12-20-ios-core-api.md`).
//!
//! The device and stream records are anyway-route-core's (`view`), the one routing model every
//! controller shares. What is declared here, in `phone`, `pairing` and `listen_life` for the
//! phone is written once more in anyway-route-mobile, for UniFFI, documentation and all: its
//! `tests/copies.rs` fails when the two differ. `ListenStats` and `CoreError` are the
//! phone's own. Numbers: channels, outputs and inputs 1-based
//! `u16`; send ids `u32` (the engine's own); counters `u64`; times in ms and rates in ppm as
//! `f64`. Names from the network come through as they are in `name`: any length, any script,
//! possibly empty; `display_name` is the same name as every controller shows it.

pub use anyway_route_core::view::{
    DeviceKind, Ear, FeedGroup, FeedOption, Health, ListenColumn, ListenPatch, ListenSource,
    OutputPick, SendPick, StreamRow,
};

/// One device in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceRow {
    /// The core's key for the device: stable while the core runs; not to be parsed.
    pub id: String,
    /// Its name as the network gives it.
    pub name: String,
    /// Its name as shown: the whole name, or "(no name)" when blank. The list shows this one.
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
    /// It is reachable and answers what it is asked, if only now and then (for a Dante device: an
    /// engine does).
    pub answers: bool,
    /// What is shown of it is old, though it is reachable: the line that says so, and of when it
    /// is. None: it is as it is now.
    pub old: Option<String>,
}

#[cfg(feature = "listen")]
impl DeviceRow {
    /// `row`, of a device that is connected and does not answer (`old`: how, and the line that
    /// says so), or does (None).
    pub(crate) fn of(
        row: anyway_route_core::view::DeviceRow,
        old: Option<(crate::control::Old, String)>,
    ) -> DeviceRow {
        let silent = old.as_ref().is_some_and(|(o, _)| !o.now_and_then);
        DeviceRow {
            id: row.id,
            name: row.name,
            display_name: row.display_name,
            kind: row.kind,
            // Of one that does not answer nothing is known now.
            health: match old {
                Some(_) => Health::Unknown,
                None => row.health,
            },
            clock_role: row.clock_role,
            clock_state: row.clock_state,
            reachable: row.reachable,
            answers: row.reachable && !silent,
            old: old.map(|(_, line)| line),
        }
    }
}

/// A device opened.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceDetail {
    pub row: DeviceRow,
    pub outputs: Vec<OutputPick>,
    pub sends: Vec<SendPick>,
    pub alerts: Vec<String>,
}

/// How the ears are timed now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListenTiming {
    /// Nothing is listened to.
    Silent,
    /// One receive, on one ear.
    OneEar,
    /// One receive on both ears: the same samples.
    OneStream,
    /// Two receives, aligned by RTP timestamp.
    SharedClock,
    /// Two receives, each timed by its own packets; `why` says why.
    ByArrival { why: String },
}

/// One ear while it plays: what it plays and the counts of the receive that plays it (when
/// both ears play one stream, both carry that one receive's counts).
#[derive(Clone, Debug, PartialEq)]
pub struct ListenEarReport {
    pub ear: Ear,
    pub source: ListenSource,
    pub stats: ListenStats,
}

/// The listening: each ear (None: silent) and how the two are timed.
#[derive(Clone, Debug, PartialEq)]
pub struct ListenReport {
    pub left: Option<ListenEarReport>,
    pub right: Option<ListenEarReport>,
    pub timing: ListenTiming,
}

/// Whose a device the phone mirrors is, and why it is not connected when the rule keeps it away.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceTrust {
    /// As in [`DeviceRow::id`].
    pub id: String,
    /// The person added or paired with it (or a saved list says it is theirs): connected to on
    /// any network.
    pub own: bool,
    /// Why it is not connected, only when the rule keeps it away (`view::KEPT_AWAY`): None for
    /// one reached, for the person's own, and for one the rule takes that simply does not answer.
    pub reason: Option<String>,
    /// The button that makes it the person's (`view::ADD_AS_MINE`), and the line under it
    /// (`view::ADD_AS_MINE_LINE`); None for the person's own. It calls
    /// `MobileCore::add_as_mine`.
    pub add: Option<String>,
    pub add_line: Option<String>,
    /// Where the phone reaches it (`address:port`), shown with its name wherever it is offered
    /// to be the person's: a name is the device's own to claim, its address is not.
    pub address: String,
}

/// While listening: the counts in cielo's names. A value not known yet is NaN (the ms and ppm
/// fields) or 0 (the counts).
#[derive(Clone, Debug, PartialEq)]
pub struct ListenStats {
    /// The subscription's state in the routing page's words ("playing", "the stream is not seen
    /// on the network" and the rest); "starting" before the engine has said.
    pub state: String,
    /// Nothing has arrived since the listening began, `listen::NOT_HEARD_AFTER` or
    /// more ago; `state` then says why it may be (`"not heard: …"`).
    pub unheard: bool,
    pub received: u64,
    pub lost: u64,
    pub late: u64,
    pub duplicated: u64,
    pub reordered: u64,
    pub dropouts: u64,
    pub underrun_frames: u64,
    pub resyncs: u64,
    pub jitter_ms: f64,
    pub longest_dropout_ms: f64,
    pub delay_ms: f64,
    pub margin_ms: f64,
    pub rate_correction_ppm: f64,
}

/// Why a call did not do what was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoreError {
    /// The engine (or the core, before asking it) said no; `reason` is one short line.
    Refused { reason: String },
    /// No answer within 3 s, or no connection.
    Unreachable,
    /// No such device or stream.
    NotFound,
}

impl CoreError {
    pub(crate) fn refused(reason: impl Into<String>) -> CoreError {
        CoreError::Refused {
            reason: reason.into(),
        }
    }
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CoreError::Refused { reason } => write!(f, "refused: {reason}"),
            CoreError::Unreachable => f.write_str("unreachable"),
            CoreError::NotFound => f.write_str("not found"),
        }
    }
}

impl std::error::Error for CoreError {}
