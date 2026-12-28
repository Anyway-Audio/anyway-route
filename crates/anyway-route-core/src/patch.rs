// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The patch: which streams the engine receives and which output each channel goes to.

use crate::profile::Profile;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;

/// The version a patch without a virtual sound card is written as (and an older file is brought
/// up to). A patch with one is written as [`CARD_VERSION`].
pub const PATCH_VERSION: u32 = 3;
/// The first version that holds `clock_role`: a pin the user chose must not be dropped by an
/// Anyway Route that does not know it, so it raised the version (docs/patch-file.md, Frozen).
pub const CLOCK_ROLE_VERSION: u32 = 3;
/// The first version that holds `[card]`, a virtual sound card and the counts a person set for
/// it: written only by a patch that has one, so a patch on a hardware device stays version 3,
/// which earlier Anyway Routes read.
pub const CARD_VERSION: u32 = 4;
/// The first version that holds `location`, where the engine is: something a person chose and
/// would lose, so it raised the version (docs/patch-file.md, Frozen). Written only by a patch
/// that has one, so a patch with none stays version 3 or 4.
pub const LOCATION_VERSION: u32 = 5;
/// Version 6 is version 5 with the sound outputs beside the engine's card added
/// ([`KnownOutput`]): their numbers go on after the card's, so an older Anyway Route would take
/// a route on one for damage, or drop the table that says what a number is. Written only by a
/// patch that has one.
pub const OUTPUTS_VERSION: u32 = 6;
/// The newest version this Anyway Route reads; a larger one is refused.
pub const NEWEST_VERSION: u32 = OUTPUTS_VERSION;
/// How many output numbers each sound output has: 1 to 256 are the engine's card, the next 256
/// the Speakers, and so on by [`KnownOutput::block`].
pub const BLOCK_OUTPUTS: u16 = 256;
/// The most sound outputs beside the engine's card that are remembered.
pub const MAX_KNOWN_OUTPUTS: usize = 30;
/// The most outputs those have together: every one is a port a controller reads.
pub const MAX_KNOWN_CHANNELS: usize = 1_024;
/// The block of the Speakers: the output the computer uses.
pub const SPEAKERS_BLOCK: u8 = 1;
/// The most outputs, and the most inputs, a virtual sound card has (the device core's
/// `MAX_SETTABLE_PORTS`).
pub const MAX_CARD_PORTS: u16 = 64;
/// The outputs and the inputs a virtual sound card has when it is first chosen for a patch
/// that has none.
pub const DEFAULT_CARD_PORTS: u16 = 2;
pub const MAX_SUBSCRIPTIONS: usize = 32;
/// The most sends a patch may hold.
pub const MAX_SENDS: usize = 16;
/// The most of them that may go to a unicast address: each a controller session's (a phone's,
/// say), for that session's life, and never written to the patch file.
pub const MAX_UNICAST_SENDS: usize = 4;
/// The most sources one send may pick (Paradiso's sender takes 8 channels).
pub const MAX_SEND_CHANNELS: usize = 8;
/// The port a send's stream goes to.
pub const SEND_PORT: u16 = 5004;
/// The most characters in a subscription's name, label and identity, and in an output's name.
pub const MAX_TEXT: usize = 255;
/// The most bytes in a path's stored description.
pub const MAX_SDP: usize = 4096;
/// The most channels a stream may have: an endpoint's map names channels 1 to this, and a
/// stream with more is a format the engine does not play (AES67 streams carry 1 to 8; this
/// covers a MADI-sized stream). Anyway Route's own: Paradiso's receiver takes wider streams (up to
/// 256 channels), and this does not follow its constant.
pub const MAX_CHANNELS: u16 = 64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub version: u32,
    /// The engine's name, shown by the AES70 device manager.
    pub name: String,
    /// Where the engine is, as levels split by "/" (`FOH Booth / Rack B`); the engine's name is
    /// not part of it. Kept as given, set over AES70 as the device manager's DeviceRole. Empty:
    /// no location, and not written. New in version 5, where one that breaks the rules of
    /// [`check_location`] refuses the file; in an older file the key is read past.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub location: String,
    /// Part of the sound device's name; None = the default output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// One name per output of the device, fixed when the device was first chosen.
    pub outputs: Vec<String>,
    /// Part of the sound input device's name; None = the default input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_device: Option<String>,
    /// One name per input of the input device, fixed when the device was first chosen; a
    /// send's `sources` count these from 1.
    #[serde(default)]
    pub inputs: Vec<String>,
    /// Whether the default send has been settled. False in a store made for the first time,
    /// until the first of these, when it becomes true and never false again: the default send
    /// is made (inputs and the computer's name known, no other send held); or the inputs are
    /// known and there is none (said once in the history); or inputs and name are known and
    /// a send is already held (a person's own; none is made, nothing is said). A save that
    /// fails leaves it as it was. A file lacking it (version 1, migrated; or version 2 without
    /// it) has it true, so such a store never gets a default send.
    #[serde(default = "decided_by_default")]
    pub default_send_decided: bool,
    /// The highest endpoint ID ever present in the file; subscriptions and sends share it.
    #[serde(default)]
    pub last_id: u32,
    /// The engine's clock role: `auto` (by its true quality; the default, not written), or
    /// pinned `primary` or `backup`, which lead ahead of every clock left automatic. New in
    /// version 3, where any other value refuses the file; a version 1 or 2 file is automatic
    /// (a `clock_role` key in one is a field version 2 does not know, read past).
    #[serde(
        default,
        skip_serializing_if = "ClockPin::is_auto",
        deserialize_with = "lenient_pin"
    )]
    pub clock_role: ClockPin,
    /// The engine's sound card when it is virtual, with the counts a person set; None: a
    /// hardware device (or none), whose outputs and inputs are fixed. New in version 4, where a
    /// `[card]` that does not read refuses the file; in an older file it is read past.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_card"
    )]
    pub card: Option<Card>,
    /// Whether the patch had a virtual card when its sends were last checked against it (at
    /// each start and each change of card): `true` with one, `false` without. Absent in a file
    /// from an earlier release, never checked. A patch read with no card and this not `false`
    /// has every enabled send switched off at its start, said: such a send was made for a card
    /// (which is gone), or by an earlier release's default send, and would now carry the sound
    /// device's input, a laptop's microphone, with nobody having asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sends_on_card: Option<bool>,
    /// The computer's sound outputs beside the engine's card, each with output numbers of its
    /// own. New in version 6.
    #[serde(
        default,
        rename = "known_output",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub known_outputs: Vec<KnownOutput>,
    #[serde(default, rename = "subscription")]
    pub subscriptions: Vec<Subscription>,
    #[serde(default, rename = "send")]
    pub sends: Vec<SendStream>,
    /// How many of both it takes: the engine's, never in the file.
    #[serde(skip)]
    pub profile: Profile,
}

/// A sound output of the computer beside the engine's card, whose outputs have numbers of their
/// own for good: `block` times 256, and on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnownOutput {
    /// 1 the Speakers ([`SPEAKERS_BLOCK`]), then the others in the order first seen.
    pub block: u8,
    /// The system's ID of it; none for the Speakers, which are the output the computer uses.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// The system's name of it.
    pub name: String,
    /// The ID of the device it was before, where this one was found by its name (a spare).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    /// One name for each of its outputs.
    pub outputs: Vec<String>,
}

impl KnownOutput {
    /// The number of its first output.
    pub fn first(&self) -> u16 {
        u16::from(self.block) * BLOCK_OUTPUTS + 1
    }

    fn check(&self) -> Result<(), String> {
        let at = format!("known_output {}", self.block);
        if self.block == 0 || usize::from(self.block) > MAX_KNOWN_OUTPUTS {
            return Err(format!("{at}: a block is 1 to {MAX_KNOWN_OUTPUTS}"));
        }
        if self.outputs.is_empty() || self.outputs.len() > usize::from(BLOCK_OUTPUTS) {
            return Err(format!("{at}: it has 1 to {BLOCK_OUTPUTS} outputs"));
        }
        let texts = [&self.id, &self.name].into_iter().chain(&self.was);
        for text in texts.chain(&self.outputs) {
            check_text_saved("known_output", text).map_err(|e| format!("{at}: {e}"))?;
        }
        Ok(())
    }
}

fn decided_by_default() -> bool {
    true
}

/// A clock role as the file gives it: `primary` or `backup`, else automatic, whatever it is.
/// Lenient so that a version 2 file holding the key still parses; [`Patch::parse_file`] then
/// refuses a version 3 file whose value is not a role, and drops it from an older one.
fn lenient_pin<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ClockPin, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Text(String),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Given::deserialize(d)? {
        Given::Text(t) if t == "primary" => ClockPin::Primary,
        Given::Text(t) if t == "backup" => ClockPin::Backup,
        _ => ClockPin::Auto,
    })
}

/// A `[card]` as the file gives it, or none when it does not read: lenient so that an older
/// file holding the key still parses; [`Patch::parse_file`] then refuses a version 4 file whose
/// card does not read, and drops it from an older one.
fn lenient_card<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Card>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Card(Card),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Given::deserialize(d)? {
        Given::Card(c) => Some(c),
        Given::Other(_) => None,
    })
}

/// A virtual sound card: its outputs (what programs on the machine hear: where received
/// channels play) and its inputs (what programs play into it: what sends take) are as many as
/// a person sets, 0 to [`MAX_CARD_PORTS`] each. They are the first `outputs` names of the
/// patch's `outputs` and the first `inputs` of its `inputs`; the names past them are kept for
/// channels that were removed, so that a route on one stays in the patch (missing) and comes
/// back, named as it was, when the count is raised again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub kind: CardKind,
    pub outputs: u16,
    pub inputs: u16,
}

/// Which virtual card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardKind {
    /// The system's own virtual sound card (PipeWire's on Linux, the Anyway Card on macOS),
    /// which programs on the machine play to and record from.
    Virtual,
    /// A card in the engine alone: nothing on the machine hears its outputs, and its inputs are
    /// silence. Streams are still received and sent; for routing on a machine with no sound.
    Null,
}

impl CardKind {
    pub fn words(self) -> &'static str {
        match self {
            CardKind::Virtual => "the system's virtual sound card",
            CardKind::Null => "a null virtual card (no sound in or out of the machine)",
        }
    }
}

/// priority1 a pinned primary announces: 1, ahead of every clock at a default (Dante units in
/// AES67 mode 249, computers by quality 250, the 1588 default 128) whatever its quality, which
/// IEEE 1588-2019 9.3.4 compares only after priority1. 0 is left free, so a person can still
/// set a clock above Anyway's pins by hand.
pub const PRIMARY_PRIORITY1: u8 = 1;
/// priority1 a pinned backup announces: 2, behind the primary and ahead of everything else.
pub const BACKUP_PRIORITY1: u8 = 2;

/// An engine's clock role, as the patch keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClockPin {
    /// Ranked by its true quality behind any pinned clock: priority1 250, a computer's.
    #[default]
    Auto,
    /// Leads whenever it runs: priority1 [`PRIMARY_PRIORITY1`].
    Primary,
    /// Leads when the primary is gone: priority1 [`BACKUP_PRIORITY1`].
    Backup,
}

impl ClockPin {
    pub fn is_auto(&self) -> bool {
        *self == ClockPin::Auto
    }

    /// The priority1 the role announces; None for `Auto`, which serves by quality at the
    /// engine's own priority1.
    pub fn priority1(self) -> Option<u8> {
        match self {
            ClockPin::Auto => None,
            ClockPin::Primary => Some(PRIMARY_PRIORITY1),
            ClockPin::Backup => Some(BACKUP_PRIORITY1),
        }
    }

    /// The role that announces `priority1`, with `auto` the engine's own priority1 for `Auto`;
    /// None for any other value (a role this engine does not keep).
    pub fn from_priority1(priority1: u8, auto: u8) -> Option<ClockPin> {
        match priority1 {
            PRIMARY_PRIORITY1 => Some(ClockPin::Primary),
            BACKUP_PRIORITY1 => Some(ClockPin::Backup),
            p if p == auto => Some(ClockPin::Auto),
            _ => None,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            ClockPin::Auto => "automatic (by quality)",
            ClockPin::Primary => "pinned primary",
            ClockPin::Backup => "pinned backup",
        }
    }
}

/// A stream the engine sends: what it is, where it goes and which inputs it carries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SendStream {
    /// 1 and up, from the same counter as subscriptions' ids, never reused while the file lives.
    pub id: u32,
    /// 32 hexadecimal digits, made once and never changed.
    pub uid: String,
    /// The SDP session id (o= line), 1 to u32::MAX, made once and never changed.
    pub session_id: u64,
    /// The stream's session name (SDP s=); only a rename changes it.
    pub name: String,
    pub enabled: bool,
    /// The multicast group, picked once; or, for a send a controller session asked for, the
    /// unicast address it goes to (see [`SendStream::is_unicast`]).
    pub group: Ipv4Addr,
    pub port: u16,
    /// Inputs of the device, 1-based, in the order of the stream's channels; 1 to
    /// MAX_SEND_CHANNELS of them.
    pub sources: Vec<u16>,
    #[serde(default)]
    pub format: Format,
}

/// What a send puts on the wire. A format this engine cannot send is kept, not refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Format {
    /// The SDP encoding name ("L24").
    pub encoding: String,
    pub sample_rate: u32,
    /// Samples per channel in a packet (48 at 48 kHz is 1 ms).
    pub frames_per_packet: u32,
}

impl Default for Format {
    fn default() -> Format {
        Format {
            encoding: "L24".to_string(),
            sample_rate: 48_000,
            frames_per_packet: 48,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    /// 1 and up, never reused while the file lives; the AES70 endpoint ID of path 1.
    pub id: u32,
    pub label: String,
    /// The stream's session name (SDP s=), matched exactly.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    pub enabled: bool,
    /// What it goes by. None (as an older file): its name once that has ever been announced (it
    /// has an `identity`), its address until.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_follow"
    )]
    pub follow: Option<Follow>,
    /// Whether it was last timed by PTP.
    pub last_ptp: bool,
    /// 0 = none.
    pub redundant_set: u16,
    #[serde(default)]
    pub map: Vec<MapEntry>,
    /// 1 or 2; the engine runs the first.
    #[serde(default, rename = "path")]
    pub paths: Vec<PathEntry>,
}

/// What a subscription goes by, to tell whose audio is its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Follow {
    /// Its stream's name, as the network announces it.
    Name,
    /// Its address, whoever sends there: set by an NMOS controller that named no device.
    Address,
    /// The SDP it was made with: its address, until its name is announced as the same stream's,
    /// which makes it [`Follow::Name`]: at the SDP's group and port, or from its origin with its
    /// session. The name announced otherwise may be another stream's.
    Sdp,
}

/// A `follow` that is none of these is none, not a damaged file.
fn lenient_follow<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Follow>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given {
        Follow(Follow),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Given::deserialize(d)? {
        Given::Follow(f) => Some(f),
        Given::Other(_) => None,
    })
}

/// Both numbers are 1-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapEntry {
    pub output: u16,
    pub channel: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PathEntry {
    /// AES70 endpoint ID; path 1's equals Subscription::id.
    pub endpoint: u32,
    /// Last known description, as StreamInfo::to_sdp() wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdp: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatchError {
    /// As many streams as the engine takes are already there: so many.
    TooMany(usize),
    UnknownOutput(u16),
    UnknownId(u32),
    EmptyName,
    DuplicateOutputInMap(u16),
    /// A channel number of 0 (channels start at 1).
    BadChannel(u16),
    /// The id is not above every id ever used, or path 1's endpoint is not the id; for a send,
    /// also an id, uid, session id or group another send already has.
    BadId(u32),
    /// This field is longer than MAX_TEXT characters (MAX_SDP bytes for "sdp").
    TooLong(&'static str),
    /// This field holds a control character (a newline, a tab, ...).
    BadText(&'static str),
    /// As many sends as the engine takes are already there: so many.
    TooManySends(usize),
    /// A send's source that is not an input of the device.
    UnknownSource(u16),
    /// A send picks no source, or more than MAX_SEND_CHANNELS.
    BadSources,
    /// Another send has this name.
    DuplicateSendName,
    /// The inputs are already set, and are fixed.
    InputsFixed,
    /// The outputs are already set, and are fixed.
    OutputsFixed,
    /// A send's group is not an IPv4 multicast address.
    BadGroup(Ipv4Addr),
    /// A send's port is 0.
    BadPort,
    /// A name that must not be empty (or only spaces) is.
    EmptyText(&'static str),
    /// The outputs and inputs are a hardware device's, fixed: only a virtual card's are set.
    PortsFixed,
    /// A take of more than MAX_TAKE_LINES routes.
    TooManyRoutes,
    /// A take that names this output twice.
    DuplicateOutputInTake(u16),
    /// A take's route to a stream name that cannot be a stream's (empty, too long, a control
    /// character), on this output.
    BadStreamName(u16),
    /// A take expected this output to play something else than it does: it was changed since
    /// the take was made up. Nothing of the take is applied.
    Changed(u16),
}

/// The most routes one take changes: an engine's most outputs.
pub const MAX_TAKE_LINES: usize = 64;

/// The highest channel of a stream a route may name.
pub const MAX_ROUTE_CHANNEL: u16 = 64;

/// What an output plays: a stream's session name and its channel (1 and up), or nothing.
pub type Played = Option<(String, u16)>;

/// One route of a take ([`Patch::with_routes`]): what one output is to play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteLine {
    /// The output, 1 and up.
    pub output: u16,
    /// The stream's session name and its channel (1 and up); None: nothing.
    pub to: Played,
    /// What the output played when the line was made up ([`Patch::plays`]), to be compared
    /// before anything is changed; None: not asked.
    pub expects: Option<Played>,
}

/// Which stream a subscription is to, where two devices may send one session name: the name, and
/// the origin and the session number of its description (SDP `o=`), once it has one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StreamKey {
    pub name: String,
    pub origin: Option<(Ipv4Addr, u64)>,
}

/// A stream a channel map can route: its key, and what a new subscription to it starts from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapStream {
    pub key: StreamKey,
    pub identity: Option<String>,
    /// What it goes by, as the subscription it was found in.
    pub follow: Option<Follow>,
    /// The description of each of its paths, one or two.
    pub sdps: Vec<Option<String>>,
}

impl MapStream {
    pub fn of(s: &Subscription) -> MapStream {
        MapStream {
            key: s.stream_key(),
            identity: s.identity.clone(),
            follow: s.follow,
            sdps: s.paths.iter().map(|p| p.sdp.clone()).collect(),
        }
    }
}

/// One output of a channel map ([`Patch::with_map`]): the stream and its channel (from 1) it is
/// to play, or nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapLine {
    pub output: u16,
    pub to: Option<(MapStream, u16)>,
}

/// A patch with the routes of a take made ([`Patch::with_routes`]), and what differs from the
/// patch it was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutesEdit {
    pub patch: Patch,
    /// The subscriptions whose map changed or that were turned on, in the patch's order.
    pub changed: Vec<u32>,
    /// The subscriptions added, oldest first.
    pub added: Vec<u32>,
    /// The subscriptions removed (left with no output), as they were.
    pub removed: Vec<Subscription>,
    /// Each output that now plays something else: the output, what it played, what it plays.
    pub outputs: Vec<(u16, Played, Played)>,
}

impl RoutesEdit {
    /// Nothing differs: the take asked for what was there already.
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.added.is_empty() && self.removed.is_empty()
    }
}

impl std::fmt::Display for PatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PatchError::TooMany(most) => {
                write!(f, "too many subscriptions (at most {most})")
            }
            PatchError::UnknownOutput(o) => write!(f, "no output {o}"),
            PatchError::UnknownId(i) => write!(f, "no subscription or send {i}"),
            PatchError::EmptyName => write!(f, "the stream name is empty"),
            PatchError::DuplicateOutputInMap(o) => write!(f, "output {o} appears twice in the map"),
            PatchError::BadChannel(c) => write!(f, "bad channel {c}"),
            PatchError::BadId(i) => write!(f, "bad id {i}"),
            PatchError::TooLong("sdp") => {
                write!(f, "the description is longer than {MAX_SDP} bytes")
            }
            PatchError::TooLong("location") => {
                write!(f, "the location is longer than {MAX_TEXT} bytes")
            }
            PatchError::BadText("location") => {
                write!(f, "the location holds a control character (a newline, a tab, ...)")
            }
            PatchError::EmptyText("location") => write!(f, "the location is only spaces"),
            PatchError::TooLong(field) => {
                write!(f, "the {field} is longer than {MAX_TEXT} bytes")
            }
            PatchError::BadText(field) => write!(f, "the {field} holds a control character"),
            PatchError::TooManySends(most) => write!(
                f,
                "too many sends (at most {most}, {MAX_UNICAST_SENDS} of them to unicast addresses)"
            ),
            PatchError::UnknownSource(s) => write!(f, "no input {s}"),
            PatchError::BadSources => write!(f, "a send takes 1 to {MAX_SEND_CHANNELS} sources"),
            PatchError::DuplicateSendName => write!(f, "another send has this name"),
            PatchError::InputsFixed => write!(f, "the inputs are already set"),
            PatchError::PortsFixed => write!(
                f,
                "the outputs and inputs are the hardware device's, fixed (only a virtual card's are set)"
            ),
            PatchError::OutputsFixed => write!(f, "the outputs are already set"),
            PatchError::TooManyRoutes => {
                write!(f, "too many routes in one take (at most {MAX_TAKE_LINES})")
            }
            PatchError::DuplicateOutputInTake(o) => {
                write!(f, "output {o} is named twice in one take")
            }
            PatchError::BadStreamName(o) => {
                write!(f, "the stream named for output {o} has no name a stream may have")
            }
            PatchError::Changed(o) => write!(
                f,
                "output {o} no longer plays what it did when the take was made up; nothing was changed"
            ),
            PatchError::BadGroup(g) => write!(f, "{g} is not a group or address a send may use"),
            PatchError::BadPort => write!(f, "the port is 0"),
            PatchError::EmptyText(field) => write!(f, "the {field}'s name is empty"),
        }
    }
}

impl std::error::Error for PatchError {}

impl Subscription {
    /// Which stream it is to (its first path's).
    pub fn stream_key(&self) -> StreamKey {
        let sdp = self.paths.first().and_then(|p| p.sdp.as_deref());
        let stream = sdp.and_then(|s| {
            let s = anyway_stream_proto::sdp::Sdp::parse(s).ok()?;
            s.streams().into_iter().next()
        });
        StreamKey {
            name: self.name.clone(),
            origin: stream.map(|s| (s.origin, s.session_id)),
        }
    }

    /// Checks its text against the limits: MAX_TEXT bytes and no control characters in
    /// the name, label and identity, MAX_SDP bytes in each path's description.
    pub fn check(&self) -> Result<(), PatchError> {
        self.check_from(None)
    }

    /// As [`Subscription::check`], for one changed from `old`: a name, label or identity that
    /// is as it was is held to the file's rule only ([`check_text_change`]).
    pub fn check_change(&self, old: &Subscription) -> Result<(), PatchError> {
        self.check_from(Some(old))
    }

    /// As a file may hold it ([`check_text_saved`]).
    pub fn check_saved(&self) -> Result<(), PatchError> {
        self.check_from(Some(self))
    }

    fn check_from(&self, old: Option<&Subscription>) -> Result<(), PatchError> {
        let text = |field, now: &str, was: Option<&str>| match was {
            Some(was) => check_text_change(field, now, was),
            None => check_text(field, now),
        };
        text("name", &self.name, old.map(|o| o.name.as_str()))?;
        text("label", &self.label, old.map(|o| o.label.as_str()))?;
        if let Some(id) = &self.identity {
            text("identity", id, old.and_then(|o| o.identity.as_deref()))?;
        }
        for p in &self.paths {
            check_sdp(p.sdp.as_deref())?;
        }
        Ok(())
    }
}

impl SendStream {
    /// Whether it goes to a unicast address: a send a controller session asked for, which ends
    /// with the session and is never written to the patch file.
    pub fn is_unicast(&self) -> bool {
        !self.group.is_multicast()
    }

    /// Checks its name against the limits (not empty, MAX_TEXT bytes at most, no control
    /// characters), its group (multicast, or a unicast address a stream may go to) and its port
    /// (not 0).
    pub fn check(&self) -> Result<(), PatchError> {
        self.check_from(None)
    }

    /// As [`SendStream::check`], for one changed from `old`: a name that is as it was is held
    /// to the file's rule only ([`check_text_change`]).
    pub fn check_change(&self, old: &SendStream) -> Result<(), PatchError> {
        self.check_from(Some(&old.name))
    }

    /// As a file may hold it ([`check_text_saved`]).
    pub fn check_saved(&self) -> Result<(), PatchError> {
        self.check_from(Some(&self.name))
    }

    fn check_from(&self, old_name: Option<&str>) -> Result<(), PatchError> {
        if self.name.is_empty() {
            return Err(PatchError::EmptyName);
        }
        match old_name {
            Some(old) => check_text_change("name", &self.name, old)?,
            None => check_text("name", &self.name)?,
        }
        check_text("encoding", &self.format.encoding)?;
        let unicast_ok = anyway_control_face::adaptation::unicast_destination(self.group);
        if !self.group.is_multicast() && !unicast_ok {
            return Err(PatchError::BadGroup(self.group));
        }
        if self.port == 0 {
            return Err(PatchError::BadPort);
        }
        Ok(())
    }
}

/// The groups a send or a Dante line may be given: 239.69.0.1 to 239.69.255.254.
const GROUPS: u32 = 256 * 254;

fn nth_group(n: u32) -> Ipv4Addr {
    let n = n % GROUPS;
    Ipv4Addr::new(239, 69, (n / 254) as u8, (n % 254) as u8 + 1)
}

/// The first of them that is not in `taken`, counting on from a place `start` chose.
pub(crate) fn free_group(taken: &BTreeSet<Ipv4Addr>, start: u32) -> Ipv4Addr {
    let mut all = (0..GROUPS).map(|k| nth_group(start % GROUPS + k));
    all.find(|g| !taken.contains(g))
        .unwrap_or_else(|| nth_group(start))
}

/// Text as it may be set: MAX_TEXT **bytes** of UTF-8 at most (the AES70 face's limit for a
/// name or a label, so one limit everywhere), and no control characters.
pub fn check_text(field: &'static str, text: &str) -> Result<(), PatchError> {
    if text.len() > MAX_TEXT {
        return Err(PatchError::TooLong(field));
    }
    if text.chars().any(char::is_control) {
        return Err(PatchError::BadText(field));
    }
    Ok(())
}

/// Text as a file may hold it: what was saved while the limit was MAX_TEXT characters still
/// loads and is shown as it is (up to four times MAX_TEXT bytes); it meets [`check_text`]
/// when it is next changed.
pub fn check_text_saved(field: &'static str, text: &str) -> Result<(), PatchError> {
    if text.chars().nth(MAX_TEXT).is_some() {
        return Err(PatchError::TooLong(field));
    }
    if text.chars().any(char::is_control) {
        return Err(PatchError::BadText(field));
    }
    Ok(())
}

/// Text that is being changed from `old`: the same text is kept by the file's rule
/// ([`check_text_saved`]), so that a longer name saved before does not refuse a change of
/// something else; another text meets [`check_text`].
pub fn check_text_change(field: &'static str, text: &str, old: &str) -> Result<(), PatchError> {
    if text == old {
        check_text_saved(field, text)
    } else {
        check_text(field, text)
    }
}

/// The longest start of `text` that is at most MAX_TEXT bytes, cut between characters.
pub fn cut_text(text: &str) -> &str {
    let mut end = text.len().min(MAX_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A system's ID of a sound output as the patch file and a controller take it: itself, or, where it
/// is longer than MAX_TEXT bytes or has control characters, its start and a number made of all of
/// it (FNV-1a), so that two such are still two. The same for what it answers.
pub fn output_key(id: &str) -> String {
    if check_text("id", id).is_ok() {
        return id.to_string();
    }
    let mix = |h: u64, b: &u8| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
    let number = id.as_bytes().iter().fold(0xcbf2_9ce4_8422_2325, mix);
    let start: String = id.chars().filter(|c| !c.is_control()).take(40).collect();
    format!("{start}#{number:016x}")
}

/// A location (the engine's DeviceRole): empty is allowed (no location); else at most MAX_TEXT
/// **bytes**, no control character, and not only spaces. Kept as given: no trimming.
pub fn check_location(text: &str) -> Result<(), PatchError> {
    if text.is_empty() {
        return Ok(());
    }
    if text.len() > MAX_TEXT {
        return Err(PatchError::TooLong("location"));
    }
    if text.chars().any(char::is_control) {
        return Err(PatchError::BadText("location"));
    }
    if text.trim().is_empty() {
        return Err(PatchError::EmptyText("location"));
    }
    Ok(())
}

/// MAX_SDP bytes at most.
pub fn check_sdp(sdp: Option<&str>) -> Result<(), PatchError> {
    match sdp {
        Some(s) if s.len() > MAX_SDP => Err(PatchError::TooLong("sdp")),
        _ => Ok(()),
    }
}

/// Why the text of a patch file was refused by [`Patch::parse_file`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// Not TOML, or not the shape of a patch (the parser's own words).
    Syntax(String),
    /// A version above [`NEWEST_VERSION`].
    Newer(u32),
    /// Readable, but it contradicts itself or passes a limit (the reason).
    Contradicts(String),
}

impl Patch {
    /// Reads the text of a patch file: parses it, refuses a newer version, checks every rule
    /// of the format (`validate`) and brings an older version up to date (`migrate`). Returns
    /// the patch and the version it was read as when that was older than [`PATCH_VERSION`]
    /// (a version 3 or 4 file keeps its version in memory; a save writes [`Patch::file_version`]).
    /// This is the one door a patch file's bytes come through; the loader and the fuzz target
    /// both use it, and it never panics on any text.
    pub fn parse_file(text: &str) -> Result<(Patch, Option<u32>), ReadError> {
        #[derive(Deserialize)]
        struct VersionOnly {
            version: u32,
        }
        // The version first: a newer file may have changed the type of any other field, and
        // would then be taken for a damaged one instead of a newer one the person still owns.
        let v: VersionOnly =
            toml::from_str(text).map_err(|e| ReadError::Syntax(e.to_string()))?;
        if v.version > NEWEST_VERSION {
            return Err(ReadError::Newer(v.version));
        }
        let mut p: Patch = toml::from_str(text).map_err(|e| ReadError::Syntax(e.to_string()))?;
        if p.version < OUTPUTS_VERSION {
            // Not a field of that version: read past.
            p.known_outputs.clear();
        }
        if p.version < LOCATION_VERSION {
            // Not a field of that version: read past.
            p.location.clear();
        }
        if p.version < CARD_VERSION {
            // Not a field of that version: read past.
            p.card = None;
        } else {
            #[derive(Deserialize)]
            struct CardOnly {
                #[allow(dead_code)]
                card: Option<Card>,
            }
            toml::from_str::<CardOnly>(text).map_err(|e| {
                ReadError::Contradicts(format!(
                    "card: must be a table with kind = \"virtual\" or \"null\", outputs and inputs ({})",
                    e.message()
                ))
            })?;
        }
        if p.version < CLOCK_ROLE_VERSION {
            // Not a field of that version: read past, as version 2 reads any field it does
            // not know.
            p.clock_role = ClockPin::Auto;
        } else {
            #[derive(Deserialize)]
            struct RoleOnly {
                #[serde(default)]
                #[allow(dead_code)]
                clock_role: ClockPin,
            }
            toml::from_str::<RoleOnly>(text).map_err(|e| {
                ReadError::Contradicts(format!(
                    "clock_role: must be \"auto\", \"primary\" or \"backup\" ({})",
                    e.message()
                ))
            })?;
        }
        p.validate().map_err(ReadError::Contradicts)?;
        let was = p.migrate();
        Ok((p, was))
    }

    pub fn new(name: &str, device: Option<&str>, outputs: Vec<String>) -> Patch {
        Patch {
            version: PATCH_VERSION,
            name: name.to_string(),
            location: String::new(),
            device: device.map(str::to_string),
            // A device's output names are cut to the limit, so the file can always be read.
            outputs: outputs
                .into_iter()
                .map(|o| cut_text(&o).to_string())
                .collect(),
            input_device: None,
            inputs: Vec::new(),
            default_send_decided: false,
            last_id: 0,
            clock_role: ClockPin::Auto,
            card: None,
            // New, with no send: nothing to check.
            sends_on_card: Some(false),
            known_outputs: Vec::new(),
            subscriptions: Vec::new(),
            sends: Vec::new(),
            profile: Profile::default(),
        }
    }

    /// The version a save writes this patch as: [`OUTPUTS_VERSION`] with outputs beside the
    /// card, [`LOCATION_VERSION`] with a location, [`CARD_VERSION`] with a virtual card, else [`PATCH_VERSION`].
    pub fn file_version(&self) -> u32 {
        if !self.known_outputs.is_empty() {
            OUTPUTS_VERSION
        } else if !self.location.is_empty() {
            LOCATION_VERSION
        } else if self.card.is_some() {
            CARD_VERSION
        } else {
            PATCH_VERSION
        }
    }

    /// The device's outputs: every name in `outputs`, or with a virtual card the first as many
    /// as it has; the first [`BLOCK_OUTPUTS`] at most, as the numbers after those are other sound
    /// outputs'.
    pub fn active_outputs(&self) -> &[String] {
        let most = usize::from(self.card.map_or(BLOCK_OUTPUTS, |c| c.outputs));
        &self.outputs[..most.min(self.outputs.len())]
    }

    /// The sound output beside the card that output number `output` is of, and which of its
    /// outputs, from 0.
    fn known_output(&self, output: u16) -> Option<(&KnownOutput, usize)> {
        let n = output.checked_sub(1)?;
        let known = |k: &&KnownOutput| u16::from(k.block) == n / BLOCK_OUTPUTS;
        let found = self.known_outputs.iter().find(known)?;
        Some((found, usize::from(n % BLOCK_OUTPUTS)))
    }

    /// The name of output number `output`, one a virtual card no longer has too; None: the patch
    /// has no such output.
    pub fn output_name(&self, output: u16) -> Option<&str> {
        let names = match self.known_output(output) {
            Some((known, n)) => known.outputs.get(n),
            None => self.outputs.get(usize::from(output.checked_sub(1)?)),
        };
        names.map(String::as_str)
    }

    /// The same, to give it another.
    pub fn output_name_mut(&mut self, output: u16) -> Option<&mut String> {
        let n = usize::from(output.checked_sub(1)?);
        let (block, at) = (
            n / usize::from(BLOCK_OUTPUTS),
            n % usize::from(BLOCK_OUTPUTS),
        );
        let mut known = self.known_outputs.iter_mut();
        match known.find(|k| usize::from(k.block) == block) {
            Some(known) => known.outputs.get_mut(at),
            None => self.outputs.get_mut(n),
        }
    }

    /// Whether a route may be made to this output: one the card has now, or one of another sound
    /// output that is known, there or not.
    pub fn has_output(&self, output: u16) -> bool {
        match self.known_output(output) {
            Some((known, n)) => n < known.outputs.len(),
            None => output > 0 && usize::from(output) <= self.active_outputs().len(),
        }
    }

    /// The device's inputs, as [`Patch::active_outputs`].
    pub fn active_inputs(&self) -> &[String] {
        match self.card {
            Some(c) => &self.inputs[..usize::from(c.inputs).min(self.inputs.len())],
            None => &self.inputs,
        }
    }

    /// Brings a patch read from a version 1 or 2 file up to PATCH_VERSION. Returns the version
    /// it was, or None when it already is version 3 or 4 (kept as it was read). Every field an
    /// older file has keeps its value; the new ones take their defaults (no input device, no
    /// inputs, no sends, no virtual card).
    pub fn migrate(&mut self) -> Option<u32> {
        if self.version >= PATCH_VERSION {
            return None;
        }
        let was = self.version;
        self.version = PATCH_VERSION;
        Some(was)
    }

    /// One more than the highest endpoint ID ever present in the file.
    pub fn next_id(&self) -> u32 {
        self.last_id.saturating_add(1)
    }

    /// The part of [`Patch::validate`] about the sound outputs beside the card.
    pub fn check_outputs(&self) -> Result<(), String> {
        for (i, k) in self.known_outputs.iter().enumerate() {
            k.check()?;
            if self.known_outputs[..i].iter().any(|o| o.block == k.block) {
                return Err(format!("known_output {} is there twice", k.block));
            }
        }
        let known: usize = self.known_outputs.iter().map(|k| k.outputs.len()).sum();
        if known > MAX_KNOWN_CHANNELS {
            return Err(format!(
                "the sound outputs have {known} channels: at most {MAX_KNOWN_CHANNELS} are kept"
            ));
        }
        if !self.known_outputs.is_empty() && self.outputs.len() > usize::from(BLOCK_OUTPUTS) {
            return Err(format!(
                "{} outputs: beside another sound output the card has at most {BLOCK_OUTPUTS}",
                self.outputs.len()
            ));
        }
        Ok(())
    }

    /// Checks a patch that came from a file, which may have been edited by hand, and raises
    /// `last_id` to the highest id and endpoint present. Returns the first contradiction found.
    pub fn validate(&mut self) -> Result<(), String> {
        if self.subscriptions.len() > MAX_SUBSCRIPTIONS {
            return Err(format!(
                "{} subscriptions, at most {MAX_SUBSCRIPTIONS} are allowed",
                self.subscriptions.len()
            ));
        }
        for (i, o) in self.outputs.iter().enumerate() {
            if o.chars().nth(MAX_TEXT).is_some() {
                return Err(format!(
                    "output {}: the name is longer than {MAX_TEXT} characters",
                    i + 1
                ));
            }
        }
        if self.sends.len() > MAX_SENDS {
            return Err(format!(
                "{} sends, at most {MAX_SENDS} are allowed",
                self.sends.len()
            ));
        }
        for (i, o) in self.inputs.iter().enumerate() {
            if o.chars().nth(MAX_TEXT).is_some() {
                return Err(format!(
                    "input {}: the name is longer than {MAX_TEXT} characters",
                    i + 1
                ));
            }
        }
        if let Some(c) = self.card {
            if c.outputs > MAX_CARD_PORTS || c.inputs > MAX_CARD_PORTS {
                return Err(format!(
                    "card: {} outputs and {} inputs, at most {MAX_CARD_PORTS} of each are allowed",
                    c.outputs, c.inputs
                ));
            }
            if usize::from(c.outputs) > self.outputs.len() {
                return Err(format!(
                    "card: {} outputs, and only {} are named in outputs",
                    c.outputs,
                    self.outputs.len()
                ));
            }
            if usize::from(c.inputs) > self.inputs.len() {
                return Err(format!(
                    "card: {} inputs, and only {} are named in inputs",
                    c.inputs,
                    self.inputs.len()
                ));
            }
        }
        check_location(&self.location).map_err(|e| e.to_string())?;
        self.check_outputs()?;
        let mut highest = self.last_id;
        let mut endpoints: Vec<u32> = Vec::new();
        let mut outputs: Vec<u16> = Vec::new();
        for (i, s) in self.subscriptions.iter().enumerate() {
            if s.id == 0 {
                return Err("a subscription has id 0 (ids start at 1)".into());
            }
            if self.subscriptions[..i].iter().any(|o| o.id == s.id) {
                return Err(format!("subscription id {} is used twice", s.id));
            }
            if s.name.is_empty() {
                return Err(format!("subscription {} has an empty name", s.id));
            }
            if let Err(e) = s.check_saved() {
                return Err(format!("subscription {}: {e}", s.id));
            }
            if s.paths.is_empty() || s.paths.len() > 2 {
                return Err(format!(
                    "subscription {} has {} paths (1 or 2 are allowed)",
                    s.id,
                    s.paths.len()
                ));
            }
            if s.paths[0].endpoint != s.id {
                return Err(format!(
                    "subscription {}: path 1 has endpoint {}, not {}",
                    s.id, s.paths[0].endpoint, s.id
                ));
            }
            for p in &s.paths {
                if endpoints.contains(&p.endpoint) {
                    return Err(format!("endpoint {} is used twice", p.endpoint));
                }
                endpoints.push(p.endpoint);
                highest = highest.max(p.endpoint);
            }
            if let Err(e) = self.check_map(&s.map) {
                return Err(format!("subscription {}: {e}", s.id));
            }
            for m in &s.map {
                if outputs.contains(&m.output) {
                    return Err(format!(
                        "output {} is mapped by more than one subscription",
                        m.output
                    ));
                }
                outputs.push(m.output);
            }
        }
        for (i, s) in self.sends.iter().enumerate() {
            if s.id == 0 {
                return Err("a send has id 0 (ids start at 1)".into());
            }
            if self.sends[..i].iter().any(|o| o.id == s.id) {
                return Err(format!("send id {} is used twice", s.id));
            }
            if endpoints.contains(&s.id) {
                return Err(format!("send id {} is also a subscription's", s.id));
            }
            if let Err(e) = s.check_saved() {
                return Err(format!("send {}: {e}", s.id));
            }
            if !is_uid(&s.uid) {
                return Err(format!(
                    "send {}: the uid is not 32 hexadecimal digits",
                    s.id
                ));
            }
            if s.session_id == 0 || s.session_id > u64::from(u32::MAX) {
                return Err(format!("send {}: the session id is out of range", s.id));
            }
            if let Err(e) = self.check_sources(&s.sources) {
                return Err(format!("send {}: {e}", s.id));
            }
            for o in &self.sends[..i] {
                if o.uid == s.uid {
                    return Err(format!("sends {} and {} have one uid", o.id, s.id));
                }
                if o.session_id == s.session_id {
                    return Err(format!("sends {} and {} have one session id", o.id, s.id));
                }
                if o.group == s.group {
                    return Err(format!("sends {} and {} have one group", o.id, s.id));
                }
                if o.name == s.name {
                    return Err(format!("sends {} and {} have one name", o.id, s.id));
                }
            }
            highest = highest.max(s.id);
        }
        self.last_id = highest;
        Ok(())
    }

    /// Checks a pick of inputs for a send: 1 to MAX_SEND_CHANNELS of them, each an input of the
    /// device (1-based). The order is the stream's channel order and is kept.
    pub fn check_sources(&self, sources: &[u16]) -> Result<(), PatchError> {
        if sources.is_empty() || sources.len() > MAX_SEND_CHANNELS {
            return Err(PatchError::BadSources);
        }
        match sources
            .iter()
            .find(|&&s| s == 0 || usize::from(s) > self.inputs.len())
        {
            Some(&s) => Err(PatchError::UnknownSource(s)),
            None => Ok(()),
        }
    }

    /// A group in 239.69.0.1 to 239.69.255.254 that no send uses and no stream in `announced`
    /// (the groups seen announced on the network) uses, counting on from a place `random`
    /// chose, so it ends even when many are taken. Should every group be taken (more than the
    /// announcements held and the sends allowed can take), the first no send uses.
    pub fn pick_group(
        &self,
        announced: &BTreeSet<Ipv4Addr>,
        random: &mut dyn FnMut() -> u32,
    ) -> Ipv4Addr {
        let start = random() % GROUPS;
        let sends_free = |g: &Ipv4Addr| !self.sends.iter().any(|s| s.group == *g);
        let mut all = (0..GROUPS).map(|k| nth_group(start + k));
        all.clone()
            .find(|g| sends_free(g) && !announced.contains(g))
            .or_else(|| all.find(sends_free))
            .unwrap_or_else(|| nth_group(start))
    }

    /// Adds a send as it is: the id must be `next_id()`, and the uid, session id, group and name
    /// must be ones no other send has.
    pub fn add_send(&mut self, s: SendStream) -> Result<(), PatchError> {
        s.check()?;
        let most = self.profile.sends();
        if self.sends.len() >= most || self.last_id == u32::MAX {
            return Err(PatchError::TooManySends(most));
        }
        let unicast = self.sends.iter().filter(|o| o.is_unicast()).count();
        if s.is_unicast() && unicast >= MAX_UNICAST_SENDS {
            return Err(PatchError::TooManySends(most));
        }
        // A group is one send's; a unicast address may take several sends, each to its own port.
        let same_place =
            |o: &SendStream| o.group == s.group && (!s.is_unicast() || o.port == s.port);
        let clash = self
            .sends
            .iter()
            .any(|o| o.uid == s.uid || o.session_id == s.session_id || same_place(o));
        if s.id <= self.last_id || !is_uid(&s.uid) || s.session_id == 0 || clash {
            return Err(PatchError::BadId(s.id));
        }
        if s.session_id > u64::from(u32::MAX) {
            return Err(PatchError::BadId(s.id));
        }
        self.check_sources(&s.sources)?;
        if self.sends.iter().any(|o| o.name == s.name) {
            return Err(PatchError::DuplicateSendName);
        }
        self.last_id = s.id;
        self.sends.push(s);
        Ok(())
    }

    pub fn remove_send(&mut self, id: u32) -> Result<SendStream, PatchError> {
        let i = self
            .sends
            .iter()
            .position(|s| s.id == id)
            .ok_or(PatchError::UnknownId(id))?;
        Ok(self.sends.remove(i))
    }

    pub fn send(&self, id: u32) -> Option<&SendStream> {
        self.sends.iter().find(|s| s.id == id)
    }

    pub fn send_mut(&mut self, id: u32) -> Option<&mut SendStream> {
        self.sends.iter_mut().find(|s| s.id == id)
    }

    fn check_map(&self, map: &[MapEntry]) -> Result<(), PatchError> {
        for (i, e) in map.iter().enumerate() {
            if self.output_name(e.output).is_none() {
                return Err(PatchError::UnknownOutput(e.output));
            }
            if e.channel == 0 {
                return Err(PatchError::BadChannel(e.channel));
            }
            if map[..i].iter().any(|p| p.output == e.output) {
                return Err(PatchError::DuplicateOutputInMap(e.output));
            }
        }
        Ok(())
    }

    /// Removes the outputs in `map` from every subscription but `except`; returns the ids that lost some.
    fn take_outputs(&mut self, except: u32, map: &[MapEntry]) -> Vec<u32> {
        let mut lost = Vec::new();
        for s in self.subscriptions.iter_mut().filter(|s| s.id != except) {
            let before = s.map.len();
            s.map.retain(|e| !map.iter().any(|m| m.output == e.output));
            if s.map.len() != before {
                lost.push(s.id);
            }
        }
        lost
    }

    /// Adds it, taking each output in its map away from every other subscription. Returns the ids that lost outputs.
    pub fn add(&mut self, sub: Subscription) -> Result<Vec<u32>, PatchError> {
        if sub.name.is_empty() {
            return Err(PatchError::EmptyName);
        }
        sub.check()?;
        let most = self.profile.subscriptions();
        if self.subscriptions.len() >= most || self.last_id == u32::MAX {
            return Err(PatchError::TooMany(most));
        }
        let first_ok = sub.paths.first().is_some_and(|p| p.endpoint == sub.id);
        if sub.id <= self.last_id || !first_ok {
            return Err(PatchError::BadId(sub.id));
        }
        self.check_map(&sub.map)?;
        let lost = self.take_outputs(sub.id, &sub.map);
        self.last_id = sub.paths.iter().map(|p| p.endpoint).fold(sub.id, u32::max);
        self.subscriptions.push(sub);
        Ok(lost)
    }

    pub fn remove(&mut self, id: u32) -> Result<Subscription, PatchError> {
        let i = self
            .subscriptions
            .iter()
            .position(|s| s.id == id)
            .ok_or(PatchError::UnknownId(id))?;
        Ok(self.subscriptions.remove(i))
    }

    pub fn set_map(&mut self, id: u32, map: Vec<MapEntry>) -> Result<Vec<u32>, PatchError> {
        if self.get(id).is_none() {
            return Err(PatchError::UnknownId(id));
        }
        self.check_map(&map)?;
        let lost = self.take_outputs(id, &map);
        self.get_mut(id).expect("checked above").map = map;
        Ok(lost)
    }

    /// What `output` plays: the stream's name and the channel of the subscription, turned on,
    /// whose map has the output. None: nothing (a subscription turned off plays nothing).
    pub fn plays(&self, output: u16) -> Option<(&str, u16)> {
        let (s, channel) = self.playing(output)?;
        Some((s.name.as_str(), channel))
    }

    /// The subscription, turned on, that plays `output`, and the channel.
    pub fn playing(&self, output: u16) -> Option<(&Subscription, u16)> {
        self.subscriptions
            .iter()
            .filter(|s| s.enabled)
            .find_map(|s| {
                let e = s.map.iter().find(|e| e.output == output)?;
                Some((s, e.channel))
            })
    }

    /// This patch with every line of a channel map (NMOS IS-08) made, as one edit. A map says
    /// what each output it names is to play and nothing of any other, so this differs from a
    /// click ([`Patch::with_routes`]) in two ways:
    ///
    /// - It never turns a subscription on, since that starts its other outputs too. A stream
    ///   whose only subscription is off gets one of its own for the outputs named.
    /// - A stream is one device's ([`StreamKey`]), not whichever has the name.
    ///
    /// As with a click, an output is in one subscription's map at most: the one that had it
    /// loses it, and goes when it has none left. An output that plays nothing already is left
    /// as it is by a line to nothing, also when a subscription that is off has it.
    pub fn with_map(&self, lines: &[MapLine]) -> Result<RoutesEdit, PatchError> {
        for (i, l) in lines.iter().enumerate() {
            if !self.has_output(l.output) {
                return Err(PatchError::UnknownOutput(l.output));
            }
            if lines[..i].iter().any(|p| p.output == l.output) {
                return Err(PatchError::DuplicateOutputInTake(l.output));
            }
            if let Some((_, channel)) = &l.to {
                if !(1..=MAX_ROUTE_CHANNEL).contains(channel) {
                    return Err(PatchError::BadChannel(*channel));
                }
            }
        }
        let mut copy = self.clone();
        // A subscription's key is read from its description: once each.
        let mut keys: BTreeMap<u32, StreamKey> = copy
            .subscriptions
            .iter()
            .map(|s| (s.id, s.stream_key()))
            .collect();
        for l in lines {
            let has = |s: &&Subscription| s.map.iter().any(|e| e.output == l.output);
            let holder = copy.subscriptions.iter().find(has);
            let playing = holder.filter(|s| s.enabled).map(|s| s.id);
            let holder = holder.map(|s| s.id);
            let Some((stream, channel)) = &l.to else {
                if let Some(h) = playing {
                    copy.drop_output(h, l.output);
                }
                continue;
            };
            let entry = MapEntry {
                output: l.output,
                channel: *channel,
            };
            let to_it = |id: &u32| keys.get(id) == Some(&stream.key);
            let target = playing.filter(to_it).or_else(|| {
                let mut on = copy.subscriptions.iter().filter(|s| s.enabled);
                on.find(|s| to_it(&s.id)).map(|s| s.id)
            });
            if let Some(h) = holder.filter(|h| Some(*h) != target) {
                copy.drop_output(h, l.output);
            }
            if let Some(t) = target.and_then(|t| copy.get_mut(t)) {
                if !t.map.contains(&entry) {
                    t.map.retain(|e| e.output != l.output);
                    t.map.push(entry);
                }
                continue;
            }
            let taken = |n: &u16| copy.subscriptions.iter().any(|s| s.redundant_set == *n);
            let redundant_set = (1..=u16::MAX).find(|n| !taken(n)).unwrap_or(0);
            let id = copy.next_id();
            let last = u32::try_from(stream.sdps.len().clamp(1, 2) - 1)
                .ok()
                .and_then(|more| id.checked_add(more))
                .filter(|_| copy.last_id != u32::MAX)
                .ok_or(PatchError::TooMany(self.profile.subscriptions()))?;
            let sdp = |i: u32| stream.sdps.get(i as usize).cloned().flatten();
            let paths = (id..=last).map(|endpoint| PathEntry {
                endpoint,
                sdp: sdp(endpoint - id),
            });
            let sub = Subscription {
                id,
                label: String::new(),
                name: stream.key.name.clone(),
                identity: stream.identity.clone(),
                follow: stream.follow,
                enabled: true,
                last_ptp: false,
                redundant_set,
                map: vec![entry],
                paths: paths.collect(),
            };
            sub.check()?;
            copy.last_id = last;
            keys.insert(id, sub.stream_key());
            copy.subscriptions.push(sub);
        }
        // Two devices' streams of one name read alike by the name alone.
        let plays = |p: &Patch, output: u16| -> Played {
            let (s, channel) = p.playing(output)?;
            let key = s.stream_key();
            let alike = |s: &Subscription| s.name == key.name && s.stream_key() != key;
            let twice = [self, p]
                .into_iter()
                .any(|p| p.subscriptions.iter().any(alike));
            let name = match key.origin {
                Some((from, _)) if twice => format!("{} ({from})", key.name),
                _ => key.name,
            };
            Some((name, channel))
        };
        let of = |l: &MapLine| (l.output, plays(self, l.output), plays(&copy, l.output));
        let played = lines.iter().map(of).filter(|(_, was, now)| was != now);
        let played = played.collect();
        self.edited(copy, played)
    }

    /// This patch with every route in `lines` made, as one edit: the routes a take asks for
    /// (Hold and Take, a saved set recalled).
    ///
    /// First every line's `expects` is compared with what its output plays now; one that
    /// differs refuses the whole take ([`PatchError::Changed`]). Then each line is made by the
    /// rules of one click (`view::route_plan`), on the patch as the lines before it left it:
    /// the subscription to that stream (the one that has the output already, else one turned
    /// on, else any) gets the output in its map, in place of whatever the output played in
    /// it, and is turned on; with none, one is added with that route alone. The subscription
    /// that had the output loses it, and one left with no output at all is removed (one that
    /// played on nothing before is left alone; a route on a channel a virtual card no longer
    /// has is an output still, and keeps its subscription). A line to nothing takes the
    /// output out of the subscription that has it.
    ///
    /// The limit of [`MAX_SUBSCRIPTIONS`] holds for the patch that results, not on the way: a
    /// full engine takes a change that ends within it.
    pub fn with_routes(&self, lines: &[RouteLine]) -> Result<RoutesEdit, PatchError> {
        if lines.len() > MAX_TAKE_LINES {
            return Err(PatchError::TooManyRoutes);
        }
        for (i, l) in lines.iter().enumerate() {
            if !self.has_output(l.output) {
                return Err(PatchError::UnknownOutput(l.output));
            }
            if lines[..i].iter().any(|p| p.output == l.output) {
                return Err(PatchError::DuplicateOutputInTake(l.output));
            }
            if let Some((name, channel)) = &l.to {
                if !(1..=MAX_ROUTE_CHANNEL).contains(channel) {
                    return Err(PatchError::BadChannel(*channel));
                }
                let bad = name.trim().is_empty()
                    || name.chars().count() > MAX_TEXT
                    || name.chars().any(char::is_control);
                if bad {
                    return Err(PatchError::BadStreamName(l.output));
                }
            }
        }
        let owned = |p: Option<(&str, u16)>| p.map(|(n, c)| (n.to_string(), c));
        for l in lines {
            if let Some(expected) = &l.expects {
                if owned(self.plays(l.output)) != *expected {
                    return Err(PatchError::Changed(l.output));
                }
            }
        }
        let mut copy = self.clone();
        for l in lines {
            let holder = copy
                .subscriptions
                .iter()
                .find(|s| s.map.iter().any(|e| e.output == l.output))
                .map(|s| s.id);
            match &l.to {
                None => {
                    let Some(h) = holder else { continue };
                    copy.drop_output(h, l.output);
                }
                Some((name, channel)) => {
                    let entry = MapEntry {
                        output: l.output,
                        channel: *channel,
                    };
                    let held = holder.and_then(|h| copy.get(h));
                    if held.is_some_and(|h| h.name == *name && h.enabled && h.map.contains(&entry))
                    {
                        continue;
                    }
                    let target = match held {
                        Some(h) if h.name == *name => Some(h.id),
                        _ => {
                            let mut mine = copy.subscriptions.iter().filter(|s| s.name == *name);
                            let first = mine.clone().next().map(|s| s.id);
                            mine.find(|s| s.enabled).map(|s| s.id).or(first)
                        }
                    };
                    // A new subscription's redundant set is the lowest none has, counted
                    // before the one that had the output goes: as the clicks leave it, which
                    // add the new one first.
                    let free_set = {
                        let taken =
                            |n: &u16| copy.subscriptions.iter().any(|s| s.redundant_set == *n);
                        (1..=u16::MAX).find(|n| !taken(n)).unwrap_or(0)
                    };
                    if let Some(h) = holder.filter(|h| Some(*h) != target) {
                        copy.drop_output(h, l.output);
                    }
                    match target.and_then(|t| copy.get_mut(t)) {
                        Some(t) => {
                            t.map.retain(|e| e.output != l.output);
                            t.map.push(entry);
                            t.enabled = true;
                        }
                        None => {
                            if copy.last_id == u32::MAX {
                                return Err(PatchError::TooMany(self.profile.subscriptions()));
                            }
                            let id = copy.next_id();
                            let sub = Subscription {
                                id,
                                label: String::new(),
                                name: name.clone(),
                                identity: None,
                                follow: Some(Follow::Name),
                                enabled: true,
                                last_ptp: false,
                                redundant_set: free_set,
                                map: vec![entry],
                                paths: vec![PathEntry {
                                    endpoint: id,
                                    sdp: None,
                                }],
                            };
                            sub.check()?;
                            copy.last_id = id;
                            copy.subscriptions.push(sub);
                        }
                    }
                }
            }
        }
        let outputs = lines
            .iter()
            .filter_map(|l| {
                let (was, now) = (owned(self.plays(l.output)), owned(copy.plays(l.output)));
                (was != now).then_some((l.output, was, now))
            })
            .collect();
        self.edited(copy, outputs)
    }

    /// `copy`, made from this patch, as an edit: what differs. More subscriptions than the profile
    /// takes refuse it.
    fn edited(
        &self,
        copy: Patch,
        outputs: Vec<(u16, Played, Played)>,
    ) -> Result<RoutesEdit, PatchError> {
        // One that holds more already may shrink, or change.
        let most = self.profile.subscriptions();
        let len = copy.subscriptions.len();
        if len > most && len > self.subscriptions.len() {
            return Err(PatchError::TooMany(most));
        }
        let before = |id: u32| self.get(id);
        let changed = copy
            .subscriptions
            .iter()
            .filter(|s| before(s.id).is_some_and(|b| b != *s))
            .map(|s| s.id)
            .collect();
        let added = copy
            .subscriptions
            .iter()
            .filter(|s| before(s.id).is_none())
            .map(|s| s.id)
            .collect();
        let removed = self
            .subscriptions
            .iter()
            .filter(|s| copy.get(s.id).is_none())
            .cloned()
            .collect();
        Ok(RoutesEdit {
            patch: copy,
            changed,
            added,
            removed,
            outputs,
        })
    }

    /// Takes `output` out of subscription `id`'s map; left with no output at all, the
    /// subscription is removed.
    fn drop_output(&mut self, id: u32, output: u16) {
        let Some(s) = self.get_mut(id) else { return };
        s.map.retain(|e| e.output != output);
        if s.map.is_empty() {
            self.subscriptions.retain(|s| s.id != id);
        }
    }

    /// Gives subscription `id` a second path, whose endpoint is `next_id()`, with this
    /// description. Returns the new endpoint.
    pub fn add_path(&mut self, id: u32, sdp: Option<String>) -> Result<u32, PatchError> {
        check_sdp(sdp.as_deref())?;
        let endpoint = self.next_id();
        let top = self.last_id == u32::MAX;
        let s = self.get_mut(id).ok_or(PatchError::UnknownId(id))?;
        if s.paths.len() >= 2 || top {
            return Err(PatchError::TooMany(self.profile.subscriptions()));
        }
        s.paths.push(PathEntry { endpoint, sdp });
        self.last_id = endpoint;
        Ok(endpoint)
    }

    /// Removes the second path whose endpoint this is. Returns its subscription's id.
    pub fn remove_path(&mut self, endpoint: u32) -> Result<u32, PatchError> {
        let s = self
            .subscriptions
            .iter_mut()
            .find(|s| s.paths.get(1).is_some_and(|p| p.endpoint == endpoint))
            .ok_or(PatchError::UnknownId(endpoint))?;
        s.paths.truncate(1);
        Ok(s.id)
    }

    pub fn get(&self, id: u32) -> Option<&Subscription> {
        self.subscriptions.iter().find(|s| s.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Subscription> {
        self.subscriptions.iter_mut().find(|s| s.id == id)
    }

    /// By the outputs as [`Patch::feed_map`] has them: the subscription that is on and is to play each.
    pub fn wanted(&self) -> Vec<Option<u32>> {
        let mut out = Vec::new();
        for s in self.subscriptions.iter().filter(|s| s.enabled) {
            let map = self.feed_map(s.id).unwrap_or_default();
            out.resize(out.len().max(map.len()), None);
            for (to, _) in out.iter_mut().zip(map).filter(|(_, c)| c.is_some()) {
                *to = Some(s.id);
            }
        }
        out
    }

    /// map[output index] = Some(stream channel index), both 0-based. Its length is outputs.len(),
    /// the card's, or with other sound outputs known up to the last of theirs; the runner takes
    /// it apart by [`BLOCK_OUTPUTS`].
    pub fn feed_map(&self, id: u32) -> Option<Vec<Option<u16>>> {
        let s = self.get(id)?;
        let ends = self.known_outputs.iter().map(|k| {
            let last = usize::from(k.block) * usize::from(BLOCK_OUTPUTS);
            last + k.outputs.len()
        });
        let mut out = vec![None; ends.fold(self.outputs.len(), usize::max)];
        for e in &s.map {
            if let Some(slot) = usize::from(e.output)
                .checked_sub(1)
                .and_then(|i| out.get_mut(i))
            {
                *slot = e.channel.checked_sub(1);
            }
        }
        Some(out)
    }
}

/// 32 hexadecimal digits.
fn is_uid(uid: &str) -> bool {
    uid.len() == 32 && uid.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(id: u32, name: &str, map: &[(u16, u16)]) -> Subscription {
        Subscription {
            id,
            label: format!("label {id}"),
            name: name.to_string(),
            identity: None,
            follow: None,
            enabled: true,
            last_ptp: false,
            redundant_set: 0,
            map: map
                .iter()
                .map(|&(output, channel)| MapEntry { output, channel })
                .collect(),
            paths: vec![PathEntry {
                endpoint: id,
                sdp: None,
            }],
        }
    }

    fn patch() -> Patch {
        Patch::new(
            "Anyway Route test",
            None,
            (1..=4).map(|n| format!("Out {n}")).collect(),
        )
    }

    #[test]
    fn adding_a_map_takes_the_output_from_the_earlier_subscription() {
        let mut p = patch();
        p.add(sub(1, "a", &[(1, 1), (2, 2)])).unwrap();
        let lost = p.add(sub(2, "b", &[(2, 1)])).unwrap();
        assert_eq!(lost, vec![1]);
        assert_eq!(
            p.get(1).unwrap().map,
            vec![MapEntry {
                output: 1,
                channel: 1
            }]
        );
        assert_eq!(
            p.get(2).unwrap().map,
            vec![MapEntry {
                output: 2,
                channel: 1
            }]
        );
    }

    #[test]
    fn set_map_takes_outputs_too() {
        let mut p = patch();
        p.add(sub(1, "a", &[(1, 1), (2, 2)])).unwrap();
        p.add(sub(2, "b", &[(3, 1)])).unwrap();
        let lost = p
            .set_map(
                2,
                vec![MapEntry {
                    output: 1,
                    channel: 1,
                }],
            )
            .unwrap();
        assert_eq!(lost, vec![1]);
        assert_eq!(
            p.get(1).unwrap().map,
            vec![MapEntry {
                output: 2,
                channel: 2
            }]
        );
        assert_eq!(p.set_map(9, vec![]), Err(PatchError::UnknownId(9)));
    }

    fn line(output: u16, to: Option<(&str, u16)>) -> RouteLine {
        RouteLine {
            output,
            to: to.map(|(n, c)| (n.to_string(), c)),
            expects: None,
        }
    }

    fn expecting(output: u16, to: Option<(&str, u16)>, was: Option<(&str, u16)>) -> RouteLine {
        RouteLine {
            expects: Some(was.map(|(n, c)| (n.to_string(), c))),
            ..line(output, to)
        }
    }

    /// Outputs 1 to 4; A on 1 and 2, B on 3, C turned off on 4.
    fn routed() -> Patch {
        let mut p = Patch::new(
            "Engine",
            None,
            (1..=4).map(|n| format!("Out {n}")).collect(),
        );
        p.add(sub(1, "A", &[(1, 1), (2, 2)])).unwrap();
        p.add(sub(2, "B", &[(3, 1)])).unwrap();
        let mut c = sub(3, "C", &[(4, 1)]);
        c.enabled = false;
        p.add(c).unwrap();
        p
    }

    #[test]
    fn an_output_plays_the_turned_on_subscription_that_has_it() {
        let p = routed();
        assert_eq!(p.plays(1), Some(("A", 1)));
        assert_eq!(p.plays(2), Some(("A", 2)));
        assert_eq!(p.plays(3), Some(("B", 1)));
        assert_eq!(p.plays(4), None, "turned off: nothing plays");
        assert_eq!(p.plays(5), None);
    }

    #[test]
    fn a_take_makes_every_route_in_one_edit() {
        let p = routed();
        // 1 moves to B's channel 2; 3 goes silent, and B keeps 1; 4 gets A.
        let e = p
            .with_routes(&[
                line(1, Some(("B", 2))),
                line(3, None),
                line(4, Some(("A", 3))),
            ])
            .unwrap();
        let q = &e.patch;
        assert_eq!(q.plays(1), Some(("B", 2)));
        assert_eq!(q.plays(2), Some(("A", 2)));
        assert_eq!(q.plays(3), None);
        assert_eq!(q.plays(4), Some(("A", 3)));
        assert_eq!(e.changed, [1, 2]);
        assert!(e.added.is_empty());
        // C was turned off on output 4, and has no output left.
        assert_eq!(e.removed.iter().map(|s| s.id).collect::<Vec<_>>(), [3]);
        assert_eq!(
            e.outputs,
            [
                (1, Some(("A".to_string(), 1)), Some(("B".to_string(), 2))),
                (3, Some(("B".to_string(), 1)), None),
                (4, None, Some(("A".to_string(), 3))),
            ]
        );
        assert_eq!(p, routed(), "the patch it was made from is as it was");
    }

    #[test]
    fn two_outputs_swap_in_one_take() {
        let p = routed();
        let e = p
            .with_routes(&[line(1, Some(("B", 1))), line(3, Some(("A", 1)))])
            .unwrap();
        assert_eq!(e.patch.plays(1), Some(("B", 1)));
        assert_eq!(e.patch.plays(3), Some(("A", 1)));
        assert_eq!(e.patch.plays(2), Some(("A", 2)));
        assert_eq!(e.changed, [1, 2]);
        assert!(e.added.is_empty() && e.removed.is_empty());
    }

    #[test]
    fn a_take_to_a_stream_not_subscribed_adds_one_subscription_for_all_its_routes() {
        let p = routed();
        let e = p
            .with_routes(&[line(1, Some(("New", 1))), line(2, Some(("New", 2)))])
            .unwrap();
        assert_eq!(e.added, [4]);
        // A had outputs 1 and 2 only.
        assert_eq!(e.removed.iter().map(|s| s.id).collect::<Vec<_>>(), [1]);
        let new = e.patch.get(4).unwrap();
        assert_eq!((new.name.as_str(), new.enabled), ("New", true));
        assert_eq!(
            new.paths,
            [PathEntry {
                endpoint: 4,
                sdp: None
            }]
        );
        assert_eq!(new.redundant_set, 1, "the lowest set no subscription has");
        assert_eq!(e.patch.plays(1), Some(("New", 1)));
        assert_eq!(e.patch.plays(2), Some(("New", 2)));
        assert_eq!(e.patch.next_id(), 5);
    }

    #[test]
    fn a_take_turns_on_the_subscription_it_routes_to_and_leaves_an_idle_one_alone() {
        let mut p = routed();
        // D plays on nothing, and is not of this take.
        p.add(sub(4, "D", &[])).unwrap();
        let e = p.with_routes(&[line(4, Some(("C", 1)))]).unwrap();
        assert_eq!(e.changed, [3]);
        assert!(e.patch.get(3).unwrap().enabled);
        assert_eq!(e.patch.plays(4), Some(("C", 1)));
        assert!(
            e.patch.get(4).is_some(),
            "one that played on nothing before stays"
        );
        assert!(e.removed.is_empty());
    }

    #[test]
    fn a_take_that_asks_for_what_is_there_changes_nothing() {
        let p = routed();
        let e = p
            .with_routes(&[
                line(1, Some(("A", 1))),
                line(3, Some(("B", 1))),
                // Nothing has an entry on no output 5 here; output 4's is C's, turned off.
            ])
            .unwrap();
        assert!(e.is_empty());
        assert!(e.outputs.is_empty());
        assert_eq!(e.patch, p);
        assert!(p.with_routes(&[]).unwrap().is_empty());
    }

    #[test]
    fn one_unexpected_output_refuses_the_whole_take() {
        let p = routed();
        let lines = [
            expecting(1, Some(("B", 2)), Some(("A", 1))),
            // Output 3 plays B's channel 1, not nothing.
            expecting(3, Some(("A", 3)), None),
        ];
        assert_eq!(p.with_routes(&lines), Err(PatchError::Changed(3)));
        // What is expected is compared with the patch before the take, not with the lines
        // before: both hold here.
        let e = p
            .with_routes(&[
                expecting(1, Some(("B", 1)), Some(("A", 1))),
                expecting(3, Some(("A", 1)), Some(("B", 1))),
                expecting(4, None, None),
            ])
            .unwrap();
        assert_eq!(e.patch.plays(1), Some(("B", 1)));
        assert_eq!(e.patch.plays(3), Some(("A", 1)));
    }

    #[test]
    fn a_take_the_patch_cannot_hold_is_refused() {
        let p = routed();
        let bad = |lines: &[RouteLine]| p.with_routes(lines).unwrap_err();
        assert_eq!(bad(&[line(5, None)]), PatchError::UnknownOutput(5));
        assert_eq!(bad(&[line(0, None)]), PatchError::UnknownOutput(0));
        assert_eq!(
            bad(&[line(1, None), line(1, Some(("A", 1)))]),
            PatchError::DuplicateOutputInTake(1)
        );
        assert_eq!(bad(&[line(1, Some(("A", 0)))]), PatchError::BadChannel(0));
        assert_eq!(bad(&[line(1, Some(("A", 65)))]), PatchError::BadChannel(65));
        assert_eq!(
            bad(&[line(2, Some((" ", 1)))]),
            PatchError::BadStreamName(2)
        );
        assert_eq!(
            bad(&[line(2, Some(("a\nb", 1)))]),
            PatchError::BadStreamName(2)
        );
        let long = "n".repeat(MAX_TEXT + 1);
        assert_eq!(
            bad(&[line(2, Some((&long, 1)))]),
            PatchError::BadStreamName(2)
        );
        let many: Vec<RouteLine> = (0..=MAX_TAKE_LINES).map(|_| line(1, None)).collect();
        assert_eq!(bad(&many), PatchError::TooManyRoutes);
    }

    #[test]
    fn a_full_engine_takes_a_change_that_ends_within_the_limit() {
        let outputs = (1..=MAX_SUBSCRIPTIONS)
            .map(|n| format!("Out {n}"))
            .collect();
        let mut p = Patch::new("Engine", None, outputs);
        for n in 1..=MAX_SUBSCRIPTIONS as u16 {
            p.add(sub(u32::from(n), &format!("S{n}"), &[(n, 1)]))
                .unwrap();
        }
        // One click's calls would add the 33rd before they removed the one it replaces.
        let e = p.with_routes(&[line(1, Some(("New", 1)))]).unwrap();
        assert_eq!(e.patch.subscriptions.len(), MAX_SUBSCRIPTIONS);
        assert_eq!(e.patch.plays(1), Some(("New", 1)));
        // A 33rd that replaces nothing is refused: output 1's subscription keeps an output.
        let mut two = p.clone();
        two.set_map(
            1,
            vec![MapEntry {
                output: 1,
                channel: 1,
            }],
        )
        .unwrap();
        let wide = Patch {
            outputs: (1..=MAX_SUBSCRIPTIONS + 1)
                .map(|n| format!("Out {n}"))
                .collect(),
            ..two
        };
        assert_eq!(
            wide.with_routes(&[line(33, Some(("New", 1)))]),
            Err(PatchError::TooMany(MAX_SUBSCRIPTIONS))
        );
    }

    #[test]
    fn a_route_on_a_channel_the_card_no_longer_has_keeps_its_subscription() {
        let mut p = routed();
        // A virtual card cut to 2 outputs: B's route on 3 and C's on 4 are kept, missing.
        p.card = Some(Card {
            kind: CardKind::Null,
            outputs: 2,
            inputs: 0,
        });
        let mut a = p.get(1).unwrap().clone();
        a.map.push(MapEntry {
            output: 3,
            channel: 3,
        });
        p.set_map(2, vec![]).unwrap();
        p.get_mut(1).unwrap().map = a.map;
        assert_eq!(
            p.with_routes(&[line(3, None)]),
            Err(PatchError::UnknownOutput(3))
        );
        // A loses both outputs the card has, and stays for the one it has no longer.
        let e = p.with_routes(&[line(1, None), line(2, None)]).unwrap();
        assert!(e.removed.is_empty());
        assert_eq!(
            e.patch.get(1).unwrap().map,
            [MapEntry {
                output: 3,
                channel: 3
            }]
        );
    }

    #[test]
    fn an_unknown_output_is_refused_and_nothing_changes() {
        let mut p = patch();
        p.add(sub(1, "a", &[(1, 1)])).unwrap();
        let before = p.clone();
        assert_eq!(
            p.add(sub(2, "b", &[(1, 1), (5, 1)])),
            Err(PatchError::UnknownOutput(5))
        );
        assert_eq!(
            p.add(sub(2, "b", &[(0, 1)])),
            Err(PatchError::UnknownOutput(0))
        );
        assert_eq!(
            p.set_map(
                1,
                vec![MapEntry {
                    output: 9,
                    channel: 1
                }]
            ),
            Err(PatchError::UnknownOutput(9))
        );
        assert_eq!(p, before);
    }

    #[test]
    fn bad_maps_are_refused() {
        let mut p = patch();
        assert_eq!(
            p.add(sub(1, "a", &[(1, 1), (1, 2)])),
            Err(PatchError::DuplicateOutputInMap(1))
        );
        assert_eq!(
            p.add(sub(1, "a", &[(1, 0)])),
            Err(PatchError::BadChannel(0))
        );
        assert_eq!(p.add(sub(1, "", &[])), Err(PatchError::EmptyName));
        assert!(p.subscriptions.is_empty());
    }

    #[test]
    fn an_id_is_not_reused_after_a_remove() {
        let mut p = patch();
        assert_eq!(p.next_id(), 1);
        p.add(sub(1, "a", &[])).unwrap();
        p.add(sub(2, "b", &[])).unwrap();
        let gone = p.remove(2).unwrap();
        assert_eq!(gone.id, 2);
        assert_eq!(p.next_id(), 3);
        assert_eq!(p.remove(2), Err(PatchError::UnknownId(2)));
        assert_eq!(p.add(sub(2, "c", &[])), Err(PatchError::BadId(2)));
    }

    #[test]
    fn the_33rd_subscription_is_refused() {
        let mut p = patch();
        for _ in 0..MAX_SUBSCRIPTIONS {
            let id = p.next_id();
            p.add(sub(id, "s", &[])).unwrap();
        }
        let id = p.next_id();
        assert_eq!(
            p.add(sub(id, "s", &[])),
            Err(PatchError::TooMany(MAX_SUBSCRIPTIONS))
        );
    }

    #[test]
    fn a_second_path_endpoint_raises_the_high_water_mark() {
        let mut p = patch();
        let mut s = sub(1, "a", &[]);
        s.paths.push(PathEntry {
            endpoint: 2,
            sdp: None,
        });
        p.add(s).unwrap();
        assert_eq!(p.next_id(), 3);
    }

    #[test]
    fn next_id_at_the_top_refuses() {
        let mut p = patch();
        p.last_id = u32::MAX;
        assert_eq!(p.next_id(), u32::MAX);
        assert_eq!(
            p.add(sub(u32::MAX, "a", &[])),
            Err(PatchError::TooMany(MAX_SUBSCRIPTIONS))
        );
        assert!(p.subscriptions.is_empty());
    }

    #[test]
    fn validate_raises_last_id_and_names_contradictions() {
        let mut p = patch();
        p.subscriptions.push(sub(5, "a", &[(1, 1)]));
        p.validate().unwrap();
        assert_eq!(p.last_id, 5);
        p.subscriptions[0].paths.push(PathEntry {
            endpoint: 9,
            sdp: None,
        });
        p.validate().unwrap();
        assert_eq!(p.last_id, 9);
        p.subscriptions.push(sub(6, "b", &[(1, 1)]));
        assert!(p.validate().unwrap_err().contains("output 1"));
        p.subscriptions[1] = sub(9, "b", &[]);
        assert!(p.validate().unwrap_err().contains("endpoint 9"));
        p.subscriptions[1] = sub(6, "b", &[]);
        p.subscriptions[0].paths.push(PathEntry {
            endpoint: 10,
            sdp: None,
        });
        assert!(p.validate().is_err());
    }

    #[test]
    fn a_second_path_takes_the_next_id_and_can_be_removed() {
        let mut p = patch();
        p.add(sub(1, "a", &[])).unwrap();
        p.add(sub(2, "b", &[])).unwrap();
        assert_eq!(p.add_path(1, Some("v=0".into())), Ok(3));
        assert_eq!(p.get(1).unwrap().paths[1].endpoint, 3);
        assert_eq!(p.get(1).unwrap().paths[1].sdp.as_deref(), Some("v=0"));
        assert_eq!(p.next_id(), 4);
        // A third path, or a path for a subscription that does not exist, is refused.
        assert_eq!(
            p.add_path(1, None),
            Err(PatchError::TooMany(MAX_SUBSCRIPTIONS))
        );
        assert_eq!(p.add_path(9, None), Err(PatchError::UnknownId(9)));
        // Path 1's endpoint is not a second path.
        assert_eq!(p.remove_path(1), Err(PatchError::UnknownId(1)));
        assert_eq!(p.remove_path(3), Ok(1));
        assert_eq!(p.get(1).unwrap().paths.len(), 1);
        assert_eq!(p.remove_path(3), Err(PatchError::UnknownId(3)));
        // The endpoint id is not reused.
        assert_eq!(p.add_path(2, None), Ok(4));
        p.validate().unwrap();
    }

    #[test]
    fn text_past_the_limits_or_with_control_characters_is_refused() {
        let long = "x".repeat(MAX_TEXT + 1);
        // 255 bytes: 127 two-byte characters and one more byte.
        let most = format!("{}x", "\u{e9}".repeat(MAX_TEXT / 2));
        assert_eq!(most.len(), MAX_TEXT);
        let mut p = patch();
        type Set = fn(&mut Subscription, &str);
        let cases: [(Set, PatchError, PatchError); 3] = [
            (
                |s, t| s.name = t.into(),
                PatchError::TooLong("name"),
                PatchError::BadText("name"),
            ),
            (
                |s, t| s.label = t.into(),
                PatchError::TooLong("label"),
                PatchError::BadText("label"),
            ),
            (
                |s, t| s.identity = Some(t.into()),
                PatchError::TooLong("identity"),
                PatchError::BadText("identity"),
            ),
        ];
        for (set, too_long, bad) in cases {
            let mut s = sub(1, "a", &[]);
            set(&mut s, &long);
            assert_eq!(p.add(s), Err(too_long));
            let mut s = sub(1, "a", &[]);
            set(&mut s, "a\nb");
            assert_eq!(p.add(s), Err(bad));
            let mut s = sub(1, "a", &[]);
            set(&mut s, &most);
            assert_eq!(s.check(), Ok(()));
        }
        let mut s = sub(1, "a", &[]);
        s.paths[0].sdp = Some("v".repeat(MAX_SDP + 1));
        assert_eq!(p.add(s), Err(PatchError::TooLong("sdp")));
        assert!(p.subscriptions.is_empty());
        p.add(sub(1, "a", &[])).unwrap();
        assert_eq!(
            p.add_path(1, Some("v".repeat(MAX_SDP + 1))),
            Err(PatchError::TooLong("sdp"))
        );
        assert_eq!(p.add_path(1, Some("v".repeat(MAX_SDP))), Ok(2));
    }

    #[test]
    fn validate_refuses_text_past_the_limits() {
        let mut p = patch();
        p.subscriptions.push(sub(1, &"x".repeat(MAX_TEXT + 1), &[]));
        assert!(p.validate().unwrap_err().contains("name"));
        let mut p = patch();
        p.subscriptions.push(sub(1, "a", &[]));
        p.subscriptions[0].label = "a\u{7}b".into();
        assert!(p.validate().unwrap_err().contains("label"));
        let mut p = patch();
        p.outputs[1] = "x".repeat(MAX_TEXT + 1);
        assert!(p.validate().unwrap_err().contains("output 2"));
        // A device's long output names are cut when a patch is made, between characters.
        let p = Patch::new("a", None, vec!["x".repeat(MAX_TEXT + 9)]);
        assert_eq!(p.outputs[0].len(), MAX_TEXT);
        let p = Patch::new("a", None, vec![format!("xx{}", "\u{1F3B5}".repeat(64))]);
        assert_eq!(p.outputs[0], format!("xx{}", "\u{1F3B5}".repeat(63)));
    }

    #[test]
    fn text_is_limited_to_255_bytes_at_a_change() {
        assert_eq!(MAX_TEXT, 255);
        assert_eq!(check_text("name", &"x".repeat(255)), Ok(()));
        assert_eq!(
            check_text("name", &"x".repeat(256)),
            Err(PatchError::TooLong("name"))
        );
        // A four-byte character across the limit: bytes 253 to 256.
        let across = format!("{}\u{1F3B5}", "x".repeat(252));
        assert_eq!(across.len(), 256);
        assert_eq!(
            check_text("name", &across),
            Err(PatchError::TooLong("name"))
        );
        // The same character ending on the limit.
        let fits = format!("{}\u{1F3B5}", "x".repeat(251));
        assert_eq!(fits.len(), 255);
        assert_eq!(check_text("name", &fits), Ok(()));
        // Cut between characters, never inside one.
        assert_eq!(cut_text(&across), "x".repeat(252));
        assert_eq!(cut_text(&fits), fits);
        assert_eq!(cut_text("short"), "short");
        assert_eq!(cut_text(""), "");
    }

    #[test]
    fn a_longer_name_saved_before_still_loads_and_is_kept_until_it_is_changed() {
        // Saved while the limit was 255 characters: 255 four-byte characters, 1,020 bytes.
        let old = "\u{1F3B5}".repeat(MAX_TEXT);
        let mut p = patch();
        p.subscriptions.push(sub(1, &old, &[]));
        p.subscriptions[0].label = old.clone();
        assert_eq!(p.validate(), Ok(()));
        // From a file, as it is: read, checked, and the name and label whole.
        let text = format!(
            "version = 2\nname = \"n\"\noutputs = [\"o\"]\nlast_id = 1\n[[subscription]]\nid = 1\nlabel = \"{old}\"\nname = \"{old}\"\nenabled = true\nlast_ptp = false\nredundant_set = 0\n[[subscription.path]]\nendpoint = 1\n"
        );
        let (again, _) = Patch::parse_file(&text).unwrap();
        assert_eq!(again.subscriptions[0].name, old);
        assert_eq!(again.subscriptions[0].label, old);
        // More than 255 characters never loaded, and still does not.
        let mut p = patch();
        p.subscriptions
            .push(sub(1, &"\u{1F3B5}".repeat(MAX_TEXT + 1), &[]));
        assert!(p.validate().unwrap_err().contains("name"));
        // As it was, it passes a change of something else; changed, it meets the limit.
        let was = sub(1, &old, &[]);
        let mut now = was.clone();
        now.enabled = false;
        assert_eq!(now.check_change(&was), Ok(()));
        now.name = format!("{old}x");
        assert_eq!(now.check_change(&was), Err(PatchError::TooLong("name")));
        now.name = "\u{1F3B5}".repeat(64);
        assert_eq!(now.check_change(&was), Err(PatchError::TooLong("name")));
        now.name = "\u{1F3B5}".repeat(63);
        assert_eq!(now.check_change(&was), Ok(()));
        // A new one never takes it.
        assert_eq!(was.check(), Err(PatchError::TooLong("name")));
    }

    #[test]
    fn feed_map_is_by_output_and_zero_based() {
        let mut p = patch();
        p.add(sub(1, "a", &[(3, 1), (4, 2)])).unwrap();
        assert_eq!(p.feed_map(1), Some(vec![None, None, Some(0), Some(1)]));
        assert_eq!(p.feed_map(2), None);
    }

    fn with_speakers() -> Patch {
        let mut p = patch();
        p.known_outputs.push(KnownOutput {
            block: SPEAKERS_BLOCK,
            was: None,
            id: String::new(),
            name: "Speakers".into(),
            outputs: vec!["Speakers 1".into(), "Speakers 2".into()],
        });
        p
    }

    /// Outputs beside the card have numbers of their own from 257 on, and the card's stay what
    /// they were: in a map, by name, in a take, and in the file, which only then is version 6.
    #[test]
    fn outputs_beside_the_card_have_their_own_numbers() {
        let card = patch();
        let outputs = card.outputs.len() as u16;
        let mut p = with_speakers();
        assert_eq!(p.output_name(1), card.output_name(1));
        assert_eq!(p.output_name(257), Some("Speakers 1"));
        for n in [0, outputs + 1, 256, 259, 512, 513, u16::MAX] {
            assert!(!p.has_output(n) && p.output_name(n).is_none(), "{n}");
        }
        p.add(sub(1, "a", &[(1, 1), (258, 2)])).unwrap();
        let map = p.feed_map(1).unwrap();
        assert_eq!(map.len(), 258);
        let played: Vec<_> = (0..).zip(&map).filter(|(_, c)| c.is_some()).collect();
        assert_eq!(played, [(0, &Some(0)), (257, &Some(1))]);
        assert_eq!(
            p.add(sub(2, "b", &[(259, 1)])),
            Err(PatchError::UnknownOutput(259))
        );
        // A route to the speakers takes nothing from the card.
        let line = RouteLine {
            output: 257,
            to: Some(("b".into(), 1)),
            expects: Some(None),
        };
        let taken = p.with_routes(&[line]).unwrap().patch;
        assert_eq!(taken.plays(1), Some(("a", 1)));
        assert_eq!(taken.plays(257), Some(("b", 1)));

        assert_eq!((card.file_version(), p.file_version()), (3, 6));
        p.version = p.file_version();
        let text = toml::to_string(&p).unwrap();
        let (read, _) = Patch::parse_file(&text).unwrap();
        assert_eq!(read, p);
        // In an older file the table is no field, and a route on it is a contradiction.
        let old = text.replace("version = 6", "version = 5");
        assert!(matches!(
            Patch::parse_file(&old),
            Err(ReadError::Contradicts(_))
        ));
        for (was, bad) in [
            ("block = 1", "block = 0"),
            ("block = 1", "block = 31"),
            ("\"Speakers 1\", \"Speakers 2\"", ""),
        ] {
            assert!(text.contains(was), "{text}");
            let bad = Patch::parse_file(&text.replace(was, bad));
            assert!(matches!(bad, Err(ReadError::Contradicts(_))), "{bad:?}");
        }
        p.known_outputs.push(p.known_outputs[0].clone());
        assert!(p.validate().unwrap_err().contains("twice"));
    }

    const UID_A: &str = "00112233445566778899aabbccddeeff";
    const UID_B: &str = "ffeeddccbbaa99887766554433221100";

    fn with_inputs(n: usize) -> Patch {
        let mut p = patch();
        p.inputs = (1..=n).map(|i| format!("In {i}")).collect();
        p
    }

    fn send(id: u32, name: &str, uid: &str, session: u64, group_last: u8) -> SendStream {
        SendStream {
            id,
            uid: uid.to_string(),
            session_id: session,
            name: name.to_string(),
            enabled: true,
            group: Ipv4Addr::new(239, 69, 0, group_last),
            port: SEND_PORT,
            sources: vec![1, 2],
            format: Format::default(),
        }
    }

    #[test]
    fn a_version_1_patch_migrates_and_keeps_what_it_had() {
        let mut p = patch();
        p.version = 1;
        p.add(sub(1, "a", &[(1, 1)])).unwrap();
        let before = p.clone();
        assert_eq!(p.migrate(), Some(1));
        assert_eq!(p.version, PATCH_VERSION);
        assert_eq!(p.subscriptions, before.subscriptions);
        assert_eq!(p.outputs, before.outputs);
        assert_eq!(p.last_id, before.last_id);
        assert!(p.sends.is_empty() && p.inputs.is_empty() && p.input_device.is_none());
        assert_eq!(p.migrate(), None);
    }

    #[test]
    fn the_default_format_is_l24_48k_1_ms() {
        let f = Format::default();
        assert_eq!(
            (f.encoding.as_str(), f.sample_rate, f.frames_per_packet),
            ("L24", 48_000, 48)
        );
    }

    #[test]
    fn sources_keep_their_order_and_nine_unknown_or_none_are_refused() {
        let p = with_inputs(8);
        assert_eq!(p.check_sources(&[3, 1, 2]), Ok(()));
        assert_eq!(p.check_sources(&[1, 2, 3, 4, 5, 6, 7, 8]), Ok(()));
        assert_eq!(
            p.check_sources(&[1, 2, 3, 4, 5, 6, 7, 8, 1]),
            Err(PatchError::BadSources)
        );
        assert_eq!(p.check_sources(&[]), Err(PatchError::BadSources));
        assert_eq!(p.check_sources(&[1, 9]), Err(PatchError::UnknownSource(9)));
        assert_eq!(p.check_sources(&[0]), Err(PatchError::UnknownSource(0)));
        let mut q = with_inputs(4);
        q.add_send(send(1, "s", UID_A, 7, 1)).unwrap();
        let mut again = send(2, "t", UID_B, 8, 2);
        again.sources = vec![4, 2, 3];
        q.add_send(again).unwrap();
        assert_eq!(q.send(2).unwrap().sources, vec![4, 2, 3]);
    }

    #[test]
    fn a_seventeenth_send_is_refused() {
        let mut p = with_inputs(2);
        for n in 1..=16u32 {
            let uid = format!("{n:032x}");
            p.add_send(send(n, &format!("s{n}"), &uid, u64::from(n), n as u8))
                .unwrap();
        }
        let uid = format!("{:032x}", 17);
        assert_eq!(
            p.add_send(send(17, "s17", &uid, 17, 17)),
            Err(PatchError::TooManySends(MAX_SENDS))
        );
        assert_eq!(p.sends.len(), 16);
    }

    #[test]
    fn two_sends_never_share_a_group_session_or_name() {
        let mut p = with_inputs(2);
        p.add_send(send(1, "a", UID_A, 7, 1)).unwrap();
        assert_eq!(
            p.add_send(send(2, "a", UID_B, 8, 2)),
            Err(PatchError::DuplicateSendName)
        );
        assert_eq!(
            p.add_send(send(2, "b", UID_B, 7, 2)),
            Err(PatchError::BadId(2))
        );
        assert_eq!(
            p.add_send(send(2, "b", UID_B, 8, 1)),
            Err(PatchError::BadId(2))
        );
        assert_eq!(
            p.add_send(send(2, "b", UID_A, 8, 2)),
            Err(PatchError::BadId(2))
        );
        assert_eq!(p.sends.len(), 1);
        p.add_send(send(2, "b", UID_B, 8, 2)).unwrap();
    }

    #[test]
    fn a_send_id_must_be_above_every_id_and_is_not_reused() {
        let mut p = with_inputs(2);
        p.add(sub(1, "a", &[])).unwrap();
        assert_eq!(
            p.add_send(send(1, "s", UID_A, 7, 1)),
            Err(PatchError::BadId(1))
        );
        p.add_send(send(2, "s", UID_A, 7, 1)).unwrap();
        assert_eq!(p.last_id, 2);
        p.remove_send(2).unwrap();
        assert_eq!(p.next_id(), 3);
        assert_eq!(p.remove_send(2), Err(PatchError::UnknownId(2)));
    }

    #[test]
    fn a_group_is_picked_in_the_range_and_not_one_in_use() {
        let none = BTreeSet::new();
        let mut p = with_inputs(2);
        let g = p.pick_group(&none, &mut || 0);
        assert_eq!(g, Ipv4Addr::new(239, 69, 0, 1));
        p.add_send(SendStream {
            group: g,
            ..send(1, "a", UID_A, 7, 1)
        })
        .unwrap();
        assert_eq!(p.pick_group(&none, &mut || 0), Ipv4Addr::new(239, 69, 0, 2));
        let last = p.pick_group(&none, &mut || u32::MAX);
        let o = last.octets();
        assert_eq!((o[0], o[1]), (239, 69));
        assert!(!(o[2] == 0 && o[3] == 0) && o[3] != 255, "{last}");
        for r in [1u32, 12345, 65023, 65024, 65025, u32::MAX] {
            let g = p.pick_group(&none, &mut || r).octets();
            assert!(g[3] >= 1 && g[3] <= 254, "{g:?}");
        }
    }

    #[test]
    fn a_group_seen_in_an_announcement_is_not_picked() {
        let mut p = with_inputs(2);
        p.add_send(send(1, "a", UID_A, 7, 1)).unwrap();
        let announced: BTreeSet<Ipv4Addr> = [2, 3, 4]
            .into_iter()
            .map(|n| Ipv4Addr::new(239, 69, 0, n))
            .collect();
        assert_eq!(
            p.pick_group(&announced, &mut || 0),
            Ipv4Addr::new(239, 69, 0, 5)
        );
        // Groups outside the range picked from change nothing.
        let elsewhere: BTreeSet<Ipv4Addr> = [Ipv4Addr::new(239, 1, 2, 3)].into();
        assert_eq!(
            p.pick_group(&elsewhere, &mut || 0),
            Ipv4Addr::new(239, 69, 0, 2)
        );
    }

    #[test]
    fn validate_refuses_what_a_send_may_not_be() {
        let good = {
            let mut p = with_inputs(2);
            p.add_send(send(1, "a", UID_A, 7, 1)).unwrap();
            p.add_send(send(2, "b", UID_B, 8, 2)).unwrap();
            p
        };
        let mut p = good.clone();
        p.last_id = 0;
        assert_eq!(p.validate(), Ok(()));
        assert_eq!(p.last_id, 2);
        let breaks: [fn(&mut Patch); 14] = [
            |p| p.sends[1].id = 1,
            |p| p.sends[1].uid = UID_A.into(),
            |p| p.sends[1].session_id = 7,
            |p| p.sends[1].group = Ipv4Addr::new(239, 69, 0, 1),
            |p| p.sends[1].name = "a".into(),
            |p| p.sends[1].sources = vec![3],
            |p| p.sends[1].sources = vec![],
            |p| p.sends[1].sources = vec![1; 9],
            |p| p.sends[1].uid = "xyz".into(),
            |p| p.sends[1].session_id = 0,
            |p| p.sends[1].session_id = u64::from(u32::MAX) + 1,
            |p| p.sends[1].name = String::new(),
            |p| p.sends[1].id = 0,
            (|p| {
                p.add(sub(2, "x", &[])).unwrap_err();
                p.subscriptions.push(sub(2, "x", &[]));
            }),
        ];
        for (i, b) in breaks.iter().enumerate() {
            let mut p = good.clone();
            b(&mut p);
            assert!(p.validate().is_err(), "break {i}");
        }
        let mut p = with_inputs(2);
        for n in 1..=17u32 {
            let uid = format!("{n:032x}");
            p.sends
                .push(send(n, &format!("s{n}"), &uid, u64::from(n), n as u8));
        }
        assert!(p.validate().is_err());
    }

    #[test]
    fn an_unsupported_format_is_kept() {
        let mut p = with_inputs(2);
        let mut s = send(1, "a", UID_A, 7, 1);
        s.format = Format {
            encoding: "L16".into(),
            sample_rate: 96_000,
            frames_per_packet: 12,
        };
        p.add_send(s.clone()).unwrap();
        assert_eq!(p.validate(), Ok(()));
        assert_eq!(p.send(1).unwrap().format, s.format);
    }

    #[test]
    fn a_send_needs_a_group_or_a_unicast_address_and_a_port() {
        let mut p = with_inputs(2);
        let mut s = send(1, "a", UID_A, 7, 1);
        for none in [
            Ipv4Addr::UNSPECIFIED,
            Ipv4Addr::new(240, 0, 0, 1),
            Ipv4Addr::BROADCAST,
        ] {
            s.group = none;
            assert_eq!(p.add_send(s.clone()), Err(PatchError::BadGroup(none)));
        }
        // A unicast address: a controller session's send.
        let mut one = s.clone();
        one.group = Ipv4Addr::new(192, 0, 2, 1);
        assert!(one.is_unicast());
        assert_eq!(one.check(), Ok(()));
        s.group = Ipv4Addr::new(239, 69, 0, 1);
        s.port = 0;
        assert_eq!(p.add_send(s.clone()), Err(PatchError::BadPort));
        s.port = SEND_PORT;
        p.add_send(s).unwrap();
        let mut q = p.clone();
        q.sends[0].group = Ipv4Addr::UNSPECIFIED;
        assert!(q.validate().unwrap_err().contains("group"));
        let mut q = p.clone();
        q.sends[0].port = 0;
        assert!(q.validate().unwrap_err().contains("port"));
        assert_eq!(p.validate(), Ok(()));
    }

    #[test]
    fn a_new_patch_has_not_decided_its_default_send_and_a_file_without_the_field_has() {
        assert!(!patch().default_send_decided);
        let mut p = patch();
        p.default_send_decided = true;
        let text = toml::to_string(&p).unwrap();
        assert!(text.contains("default_send_decided = true"), "{text}");
        let without: String = text
            .lines()
            .filter(|l| !l.starts_with("default_send_decided"))
            .map(|l| format!("{l}\n"))
            .collect();
        assert!(
            toml::from_str::<Patch>(&without)
                .unwrap()
                .default_send_decided
        );
    }

    // The one entry that reads a patch file's text (Store::load and the fuzz target use it).
    // A table of hostile inputs: each must come back as a value, never a panic or a hang.
    #[test]
    fn hostile_text_is_refused_or_read_and_never_panics() {
        let big_sdp = "x".repeat(MAX_SDP + 1);
        let deep = format!("a = {}1{}", "[".repeat(100_000), "]".repeat(100_000));
        let nested_tables = format!("[{}]\nx = 1", vec!["a"; 20_000].join("."));
        let huge_outputs = format!(
            "version = 2\nname = \"n\"\noutputs = [{}]\n",
            vec!["\"o\""; 200_000].join(",")
        );
        let many_subs: String = (0..5000)
            .map(|i| {
                format!(
                    "[[subscription]]\nid = {}\nlabel = \"l\"\nname = \"n{}\"\nenabled = true\nlast_ptp = false\nredundant_set = 0\n",
                    i + 1,
                    i
                )
            })
            .collect();
        // (what, text, whether it is read). The top-level name, device and input_device have no limit.
        let cases: Vec<(&str, String, bool)> = vec![
            ("empty", String::new(), false),
            ("oversize name", format!("version = 2\nname = \"{}\"\noutputs = []\n", "n".repeat(10_000_000)), true),
            ("deep array", deep, false),
            ("tables", nested_tables, false),
            ("duplicate key", "version = 2\nversion = 2\nname = \"n\"\noutputs = []\n".into(), false),
            ("duplicate table", "version = 2\nname = \"n\"\noutputs = []\n[send.format]\nencoding = \"L24\"\n[send.format]\nencoding = \"L24\"\n".into(), false),
            ("huge array", huge_outputs, true),
            ("too many subscriptions", format!("version = 2\nname = \"n\"\noutputs = []\n{many_subs}"), false),
            ("oversize sdp", format!("version = 2\nname = \"n\"\noutputs = [\"o\"]\n[[subscription]]\nid = 1\nlabel = \"l\"\nname = \"s\"\nenabled = true\nlast_ptp = false\nredundant_set = 0\n[[subscription.path]]\nendpoint = 1\nsdp = \"{big_sdp}\"\n"), false),
            ("control character", "version = 2\nname = \"a\\u0000b\"\noutputs = []\n".into(), true),
            ("version out of range", "version = 99999999999\nname = \"n\"\noutputs = []\n".into(), false),
            ("negative id", "version = 2\nname = \"n\"\noutputs = []\nlast_id = -1\n".into(), false),
            ("wrong type", "version = \"2\"\nname = 5\noutputs = 1\n".into(), false),
            ("nul bytes as text", "\u{0}\u{0}\u{0}".into(), false),
            ("bom", "\u{feff}version = 2\nname = \"n\"\noutputs = []\n".into(), true),
        ];
        for (what, text, may_be_read) in cases {
            let r = Patch::parse_file(&text);
            assert_eq!(r.is_ok(), may_be_read, "{what}: {:?}", r.err());
        }
    }

    #[test]
    fn a_newer_file_whose_fields_changed_type_is_newer_not_damaged() {
        let text = "version = 99\nname = [\"now a list\"]\noutputs = 5\n";
        assert_eq!(Patch::parse_file(text), Err(ReadError::Newer(99)));
    }

    #[test]
    fn parse_file_reports_which_way_a_file_is_refused() {
        assert!(matches!(
            Patch::parse_file("not [toml"),
            Err(ReadError::Syntax(_))
        ));
        assert!(matches!(
            Patch::parse_file("version = 7\nname = \"n\"\noutputs = []\n"),
            Err(ReadError::Newer(7))
        ));
        assert!(matches!(
            Patch::parse_file("version = 2\nname = \"n\"\noutputs = []\nlast_id = 0\n[[subscription]]\nid = 1\nlabel = \"l\"\nname = \"s\"\nenabled = true\nlast_ptp = false\nredundant_set = 0\n[[subscription.map]]\noutput = 1\nchannel = 1\n"),
            Err(ReadError::Contradicts(_))
        ));
        let (p, was) = Patch::parse_file("version = 1\nname = \"n\"\noutputs = []\n").unwrap();
        assert_eq!((p.version, was), (PATCH_VERSION, Some(1)));
    }

    #[test]
    fn a_clock_role_is_read_from_version_3_and_read_past_in_an_older_file() {
        let v3 = "version = 3\nname = \"n\"\noutputs = []\n";
        for (line, want) in [
            ("", ClockPin::Auto),
            ("clock_role = \"auto\"\n", ClockPin::Auto),
            ("clock_role = \"primary\"\n", ClockPin::Primary),
            ("clock_role = \"backup\"\n", ClockPin::Backup),
        ] {
            let (p, was) = Patch::parse_file(&format!("{v3}{line}")).unwrap();
            assert_eq!((p.clock_role, was), (want, None), "{line}");
        }
        // In version 3 a value that is not a role refuses the file: it is never dropped.
        for line in [
            "clock_role = \"tertiary\"\n",
            "clock_role = \"Primary\"\n",
            "clock_role = 1\n",
            "clock_role = { x = 1 }\n",
        ] {
            match Patch::parse_file(&format!("{v3}{line}")) {
                Err(ReadError::Contradicts(why)) => assert!(why.starts_with("clock_role"), "{why}"),
                other => panic!("{line}: {other:?}"),
            }
        }
        // Version 1 and 2 do not have the field: whatever it holds is read past, as version 2
        // reads past any field it does not know, and the engine is automatic.
        for version in [1, 2] {
            for line in [
                "clock_role = \"primary\"\n",
                "clock_role = \"tertiary\"\n",
                "clock_role = 3\n",
            ] {
                let text = format!("version = {version}\nname = \"n\"\noutputs = []\n{line}");
                let (p, was) = Patch::parse_file(&text).unwrap();
                assert_eq!(
                    (p.clock_role, p.version, was),
                    (ClockPin::Auto, 3, Some(version)),
                    "{text}"
                );
            }
        }
        let mut p = patch();
        p.clock_role = ClockPin::Backup;
        let text = toml::to_string(&p).unwrap();
        assert!(text.contains("clock_role = \"backup\""), "{text}");
        assert_eq!(
            Patch::parse_file(&text).unwrap().0.clock_role,
            ClockPin::Backup
        );
        assert_eq!(
            [ClockPin::Auto, ClockPin::Primary, ClockPin::Backup].map(ClockPin::priority1),
            [None, Some(PRIMARY_PRIORITY1), Some(BACKUP_PRIORITY1)]
        );
        assert_eq!(ClockPin::from_priority1(250, 250), Some(ClockPin::Auto));
        assert_eq!(ClockPin::from_priority1(128, 250), None);
    }

    #[test]
    fn a_card_is_read_from_version_4_read_past_in_an_older_file_and_checked() {
        let v4 = "version = 4\nname = \"n\"\noutputs = [\"a\", \"b\", \"c\"]\ninputs = [\"i\"]\n";
        let (p, was) = Patch::parse_file(&format!(
            "{v4}[card]\nkind = \"null\"\noutputs = 2\ninputs = 1\n"
        ))
        .unwrap();
        assert_eq!(was, None);
        assert_eq!(p.version, CARD_VERSION);
        assert_eq!(
            p.card,
            Some(Card {
                kind: CardKind::Null,
                outputs: 2,
                inputs: 1
            })
        );
        assert_eq!(p.active_outputs(), ["a", "b"]);
        assert_eq!(p.active_inputs(), ["i"]);
        assert_eq!(p.file_version(), CARD_VERSION);
        // Without a card: every name is a port, and it is written as version 3.
        let (p, _) = Patch::parse_file(v4).unwrap();
        assert_eq!((p.card, p.active_outputs().len()), (None, 3));
        assert_eq!(p.file_version(), PATCH_VERSION);
        // In version 4 a card that does not read, or holds more than it may, refuses the file.
        for bad in [
            "[card]\nkind = \"usb\"\noutputs = 2\ninputs = 1\n",
            "[card]\nkind = \"null\"\noutputs = 2\n",
            "card = 3\n",
            "[card]\nkind = \"null\"\noutputs = 4\ninputs = 1\n",
            "[card]\nkind = \"null\"\noutputs = 2\ninputs = 2\n",
        ] {
            assert!(
                matches!(
                    Patch::parse_file(&format!("{v4}{bad}")),
                    Err(ReadError::Contradicts(_))
                ),
                "{bad}"
            );
        }
        let many = format!(
            "version = 4\nname = \"n\"\noutputs = [{}]\n[card]\nkind = \"null\"\noutputs = 65\ninputs = 0\n",
            vec!["\"o\""; 65].join(", ")
        );
        assert!(matches!(
            Patch::parse_file(&many),
            Err(ReadError::Contradicts(_))
        ));
        // Versions 1 to 3 do not have the field: whatever it holds is read past.
        for version in [1, 2, 3] {
            for card in [
                "[card]\nkind = \"null\"\noutputs = 2\ninputs = 0\n",
                "card = 3\n",
            ] {
                let text =
                    format!("version = {version}\nname = \"n\"\noutputs = [\"a\", \"b\"]\n{card}");
                let (p, _) = Patch::parse_file(&text).unwrap();
                assert_eq!(p.card, None, "{text}");
            }
        }
        // A version above 6 is refused as newer.
        assert!(matches!(
            Patch::parse_file("version = 7\nname = \"n\"\noutputs = []\n"),
            Err(ReadError::Newer(7))
        ));
    }

    #[test]
    fn a_location_makes_the_file_version_5_and_clearing_it_goes_back() {
        let mut p = patch();
        assert_eq!(p.file_version(), PATCH_VERSION);
        p.location = "FOH Booth / Rack B".into();
        assert_eq!(p.file_version(), LOCATION_VERSION);
        p.card = Some(Card {
            kind: CardKind::Null,
            outputs: 1,
            inputs: 0,
        });
        assert_eq!(p.file_version(), LOCATION_VERSION);
        p.location.clear();
        assert_eq!(p.file_version(), CARD_VERSION);
        p.card = None;
        assert_eq!(p.file_version(), PATCH_VERSION);
        assert!(!toml::to_string_pretty(&p).unwrap().contains("location"));
        p.location = "Stage".into();
        assert!(toml::to_string_pretty(&p)
            .unwrap()
            .contains("location = \"Stage\""));
    }

    #[test]
    fn a_version_5_file_reads_its_location_and_an_older_one_reads_past_it() {
        let head = "name = \"n\"\noutputs = [\"a\"]\nlocation = \"Stage\"\n";
        let (p, was) = Patch::parse_file(&format!("version = 5\n{head}")).unwrap();
        assert_eq!((p.location.as_str(), was), ("Stage", None));
        for v in [3, 4] {
            let (p, _) = Patch::parse_file(&format!("version = {v}\n{head}")).unwrap();
            assert_eq!(p.location, "", "version {v}");
        }
    }

    #[test]
    fn a_version_5_location_the_rules_refuse_refuses_the_file() {
        let text = |l: &str| {
            format!(
                "version = 5\nname = \"n\"\noutputs = []\nlocation = {}\n",
                toml::Value::String(l.to_string())
            )
        };
        for bad in [
            "a\u{7}b".to_string(),
            "   ".to_string(),
            "\u{e9}".repeat(128),
        ] {
            match Patch::parse_file(&text(&bad)) {
                Err(ReadError::Contradicts(why)) => assert!(why.contains("location"), "{why}"),
                other => panic!("{bad:?}: {other:?}"),
            }
        }
        let (p, _) = Patch::parse_file(&text(&"\u{e9}".repeat(127))).unwrap();
        assert_eq!(p.location.len(), 254);
        assert_eq!(check_location(""), Ok(()));
        assert_eq!(
            check_location("a\u{7}b").unwrap_err().to_string(),
            "the location holds a control character (a newline, a tab, ...)"
        );
    }

    #[test]
    fn a_version_7_file_is_refused() {
        assert!(matches!(
            Patch::parse_file("version = 7\nname = \"n\"\noutputs = []\n"),
            Err(ReadError::Newer(7))
        ));
    }
}
