// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The patch: which streams the engine receives and which output each channel goes to.

use crate::profile::Profile;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;

mod delay;
mod message;
mod send;
mod sound;
mod subscription;
mod take;
mod text;

pub use delay::*;
pub use message::*;
pub use send::*;
pub use sound::*;
pub use subscription::*;
pub use take::*;
pub use text::*;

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
/// Version 7 is version 6 with a chosen delay (`delay_us`), a send's channel with no input (0 in its
/// `sources`) and `[message]` added. Written only by a patch that has one of them.
pub const CHOICES_VERSION: u32 = 7;
/// The newest version this Anyway Route reads; a larger one is refused.
pub const NEWEST_VERSION: u32 = CHOICES_VERSION;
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
    /// Whom the engine tells of its alerts; None: nobody. New in version 7, where a `[message]` that
    /// does not read refuses the file; in an older file it is read past.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_message"
    )]
    pub message: Option<Message>,
    #[serde(default, rename = "subscription")]
    pub subscriptions: Vec<Subscription>,
    #[serde(default, rename = "send")]
    pub sends: Vec<SendStream>,
    /// How many of both it takes: the engine's, never in the file.
    #[serde(skip)]
    pub profile: Profile,
}

fn decided_by_default() -> bool {
    true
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
        if p.version < CHOICES_VERSION {
            // Not fields of that version: read past.
            p.message = None;
            for s in &mut p.subscriptions {
                s.delay_us = None;
            }
        } else {
            check_message(text).map_err(ReadError::Contradicts)?;
            check_delays(text).map_err(ReadError::Contradicts)?;
        }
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
            message: None,
            subscriptions: Vec::new(),
            sends: Vec::new(),
            profile: Profile::default(),
        }
    }

    /// The version a save writes this patch as: [`CHOICES_VERSION`] with a chosen delay, a send's
    /// channel with no input or `[message]`, [`OUTPUTS_VERSION`] with outputs beside the
    /// card, [`LOCATION_VERSION`] with a location, [`CARD_VERSION`] with a virtual card, else [`PATCH_VERSION`].
    pub fn file_version(&self) -> u32 {
        let delay = self.subscriptions.iter().any(|s| s.delay_us.is_some());
        let gap = self.sends.iter().any(|s| s.sources.contains(&0));
        if delay || gap || self.message.is_some() {
            CHOICES_VERSION
        } else if !self.known_outputs.is_empty() {
            OUTPUTS_VERSION
        } else if !self.location.is_empty() {
            LOCATION_VERSION
        } else if self.card.is_some() {
            CARD_VERSION
        } else {
            PATCH_VERSION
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
        if let Some(m) = &self.message {
            m.check()?;
        }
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
            // No version before 7 has a channel with no input.
            let sources = match self.version < CHOICES_VERSION {
                true => self.check_sources(&s.sources),
                false => self.check_sources_saved(&s.sources),
            };
            if let Err(e) = sources {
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
}

#[cfg(test)]
mod tests;
