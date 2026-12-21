// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The records, enums and error the app sees (aes-coordination
//! `notes/mobile/2026-12-20-ios-core-api.md`).
//!
//! The device and stream records are anyway-route-core's (`view`), the one routing model every
//! controller shares; they are declared again here only for UniFFI (`uniffi::remote`), which
//! the compiler holds to the originals field for field. `ListenStats` and `CoreError` are the
//! phone's own. Numbers: channels, outputs and inputs 1-based
//! `u16`; send ids `u32` (the engine's own); counters `u64`; times in ms and rates in ppm as
//! `f64`. Names from the network come through as they are in `name`: any length, any script,
//! possibly empty; `display_name` is the same name as every controller shows it.

pub use anyway_route::core::view::{
    DeviceDetail, DeviceKind, DeviceRow, FeedGroup, FeedOption, Health, ListenSelection,
    OutputPick, SendPick, StreamRow,
};

/// What a device is.
#[uniffi::remote(Enum)]
pub enum DeviceKind {
    /// An Anyway Route engine (it has AnywayEngine): patched from the phone.
    Engine,
    /// Any other AES70 device.
    Aes70,
    /// A Dante device an engine found by Dante's own DNS-SD; no AES70.
    Dante,
}

/// A device's health, as one word: red in the app only for `Attention`.
#[uniffi::remote(Enum)]
pub enum Health {
    Fine,
    Attention,
    Unknown,
}

/// One device in the list.
#[uniffi::remote(Record)]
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
}

/// One choice of what feeds an output: stream `stream`'s channel `channel` (1-based).
#[uniffi::remote(Record)]
pub struct FeedOption {
    /// A stream id, as in [`StreamRow::id`].
    pub stream: String,
    pub channel: u16,
    /// As the routing page labels it: the stream's name and the channel.
    pub label: String,
}

/// The choices from one stream, in channel order.
#[uniffi::remote(Record)]
pub struct FeedGroup {
    pub stream: String,
    pub options: Vec<FeedOption>,
}

/// One receive channel (an output) of an engine and what can feed it.
#[uniffi::remote(Record)]
pub struct OutputPick {
    pub output: u16,
    pub label: String,
    /// What feeds it now; None for nothing.
    pub current: Option<FeedOption>,
    pub groups: Vec<FeedGroup>,
}

/// One channel of a send and the inputs it can carry.
#[uniffi::remote(Record)]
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
#[uniffi::remote(Record)]
pub struct DeviceDetail {
    pub row: DeviceRow,
    pub outputs: Vec<OutputPick>,
    pub sends: Vec<SendPick>,
    pub alerts: Vec<String>,
}

/// A stream on the network.
#[uniffi::remote(Record)]
pub struct StreamRow {
    /// The core's key for the stream: its destination and name. Not to be parsed.
    pub id: String,
    /// Its name as the network gives it.
    pub name: String,
    /// Its name as shown: the whole name, or "(no name)" when blank.
    pub display_name: String,
    /// The address it is announced from ("" when not known).
    pub origin: String,
    /// "L24 48 kHz" and the like ("" when not known).
    pub format: String,
    pub channels: u16,
    /// Not to be listened to: from the list kept from the last run (not seen since the core
    /// started: no engine read yet and nothing heard by SAP), or no longer sent (its engine no
    /// longer answers). One no longer sent goes from the list after a while.
    pub stale: bool,
    /// The send of an engine that answers, switched off: shown as off, not to be listened to.
    pub off: bool,
}

/// The channels listened to, 1-based: one, played in both outputs (dual mono), or two (left,
/// right). Made and changed only with the `listen_*` functions, which hold the rules.
#[uniffi::remote(Record)]
pub struct ListenSelection {
    pub channels: Vec<u16>,
}

/// Listening starts on `channel`, in both outputs.
#[uniffi::export]
pub fn listen_first(channel: u16) -> ListenSelection {
    ListenSelection::first(channel)
}

/// `channel` on the right: stereo. The left channel again changes nothing; a new one replaces
/// the right.
#[uniffi::export]
pub fn listen_add(selection: ListenSelection, channel: u16) -> ListenSelection {
    selection.add(channel)
}

/// Back to the left channel alone, in both outputs.
#[uniffi::export]
pub fn listen_remove_second(selection: ListenSelection) -> ListenSelection {
    selection.remove_second()
}

/// One channel, played in both outputs.
#[uniffi::export]
pub fn listen_is_dual_mono(selection: ListenSelection) -> bool {
    selection.is_dual_mono()
}

/// One or two distinct channels, each one of a stream of `channel_count` channels: what
/// `listen` takes (it checks again).
#[uniffi::export]
pub fn listen_valid(selection: ListenSelection, channel_count: u16) -> bool {
    selection.valid(channel_count)
}

/// A name from the network as shown (one the rows do not carry already): the whole name, or
/// "(no name)" when blank.
#[uniffi::export]
pub fn display_name(name: String) -> String {
    anyway_route::core::view::display_name(&name)
}

/// While listening: the counts in cielo's names. A value not known yet is NaN (the ms and ppm
/// fields) or 0 (the counts).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ListenStats {
    /// The subscription's state in the routing page's words ("playing", "the stream is not seen
    /// on the network" and the rest); "starting" before the engine has said.
    pub state: String,
    /// Nothing has arrived since the listening began, [`crate::listen::NOT_HEARD_AFTER`] or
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
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Error)]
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
