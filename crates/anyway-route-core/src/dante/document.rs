// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The system's Dante output blocks as one document (docs/dante-lines-file.md): the computers that
//! carry them, each block with its name, labels, delay, home and what its channels carry, and the
//! blocks' order, which is their priority. Every computer of a system keeps a copy, so what is
//! written here means the same on each: a block is known by its `uid`, a source by its stream's name.
//! In Rust a block keeps the name of what it was before version 2, [`Line`]; version 1, beta.8's
//! lines for one receiver each, is read by [`v1`].
//!
//! **Names** are compared by [`name_key`], as Dante Controller lists transmitters by name: "Stage
//! Amps" is the name of "Stage amps".
//!
//! **Which copy is newer** is counted, not timed. The chain, the order and each line hold a count of
//! persons' changes for each computer that made some, and the marks of the versions they came from
//! ([`Past`]). A version is newer than another when it came from it: none of its counts is lower, and
//! it names the other's mark. (Counts alone do not tell a computer that was put back to an old copy,
//! or whose disk was cloned, and counted on from there.) Of two that both went on while apart, the
//! one whose last change was made on the computer that stands earlier in the chain holds, and the
//! other is kept beside it ([`Document::kept_lines`]) until a person changes that line again. A line
//! removed anywhere stays removed. So [`Document::merge`] gives the same whatever the order copies
//! meet in.
//!
//! **What never changes.** A line's number, session, origin, group, port and channels are what a
//! person subscribed its receiver to. Nothing in here writes them again, and no text brings other
//! ones for a line that is here ([`Document::agrees`]): not another computer's, not a file put back.
//!
//! What an engine learns by itself (a source's description and unit, a receiver's new name) is not
//! counted: it is no person's change, and each computer learns it alone.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;

use anyway_control_face::adaptation::{sendable_group, sendable_port};
use anyway_stream_proto::sdp::Sdp;
use serde::{Deserialize, Serialize};

use crate::entry;
use crate::ident::session_id_from;
use crate::line::{self, Level};
use crate::patch::{check_sdp, check_text, MAX_ROUTE_CHANNEL, SEND_PORT};
use crate::profile::{audio_bytes, in_mb, Profile};
use crate::unit::{By, Likeness, Unit};

/// The version of the document's form this program writes, and the newest it reads. 1 is beta.8's
/// lines, read as blocks ([`v1`]).
pub const DOCUMENT_VERSION: u32 = 2;
/// The sizes a new block may have, in channels (Task 0, MEASURED 12-29: a Dante receiver took any
/// channel of an 8-channel flow). A block read from version 1 keeps the size its line had, 1 to 8.
pub const BLOCK_SIZES: [u16; 4] = [1, 2, 4, 8];
/// What a block read from a version 1 line is called (Task 0, MEASURED 12-29: Dante Controller kept
/// a subscription when the session's name changed).
pub const MIGRATED_NAME: MigratedName = MigratedName::Receiver;
/// What a block's description says it is (`a=keywds`), in Anyway Stream's words too. Never with the word
/// "Dante": Dante Controller takes such a session for one of a Dante device's own and does not list it
/// (measured 2026-12-30: "Anyway Dante out" is not listed, "Anyway out" is).
pub const BLOCK_KEYWORDS: &str = "Anyway out";
/// Whether a block's labels are written in its description (`i=`), as a Dante device writes its own
/// (firmware 4.3.0). Dante Controller lists the session and shows the channels' numbers all the same.
pub const LABELS_IN_SDP: bool = true;
/// The bytes of a block's name at most.
pub const MAX_NAME_BYTES: usize = 63;
/// The bytes of a channel's label at most.
pub const MAX_LABEL_BYTES: usize = 40;
/// The rules by which packets are made that this program knows. 1: L24 at 48 kHz, 48 frames a
/// packet; a packet's sequence number is its first media frame divided by 48, by the full count;
/// the SSRC is the first four bytes of the line's `uid` (1 when they are zero).
pub const RULES: u32 = 1;
/// The channels of a line at most.
pub const MAX_LINE_CHANNELS: u16 = 8;
/// The computers in a chain at most.
pub const MAX_CHAIN: usize = 16;
/// The lines a document holds at most, run or not: two systems' halves may join to more than one
/// computer carries ([`crate::profile::Profile::blocks`]).
pub const MAX_LINES_HELD: usize = 256;
/// The removed lines remembered at most; past it the smallest `uid` goes.
pub const MAX_GONE: usize = 1024;
/// The versions of a line, or of the chain, kept beside the one that holds, at most: more than
/// computers can make apart.
pub const MAX_KEPT: usize = MAX_CHAIN;
/// The computers whose changes to one line, or to the chain, are counted at most.
const MAX_CHANGERS: usize = 256;
/// The highest count of changes read.
const MAX_COUNT: u64 = 1 << 53;
/// How far past the highest count here one of a document given may be: past what persons do while two
/// are apart, and far from [`MAX_COUNT`], where nothing could be counted any more.
const MAX_AHEAD: u64 = 1 << 20;
/// The marks of earlier versions that a version names at most.
pub(crate) const MAX_BEFORE: usize = 256;
/// The delays from a source's timestamp to a Dante receiver's output, in milliseconds.
pub const DELAYS_MS: [u16; 2] = [5, 10];
/// What a Dante receiver in AES67 mode adds of its own (measured on an adapter's default).
pub const DANTE_AES67_LATENCY_MS: u16 = 2;
/// The highest number a line gets: past it, those that are free again.
pub const MOST_NUMBER: u16 = 3_190;
/// A line's name, before its number.
pub const LINE_NAME: &str = "Anyway Out";

/// How a block read from a version 1 line is named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigratedName {
    /// "Anyway Out 3", the session's name as it was.
    LineName,
    /// After its receiver; of two receivers of one name, the second's gets " 2".
    Receiver,
}

/// What kind of engine a computer of the chain is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// On a Pi or a small device.
    #[default]
    Node,
    /// On a PC.
    Conductor,
}

/// Which of two conductors takes over first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rank {
    #[default]
    None,
    Primary,
    Secondary,
}

pub mod v1;

/// What tells two names apart for a person reading a list: not case, not spaces around them, not
/// how many between their words. One function for every check of a name.
pub fn name_key(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// An identity of 16 bytes, written as 32 lower-case hexadecimal digits: a computer's or a
/// receiver's device ID, a line's `uid`, a system's number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Id(pub [u8; 16]);

impl Id {
    pub fn parse(text: &str) -> Option<Id> {
        crate::ident::read_hex(text).map(Id)
    }

    pub fn random(random: &mut dyn FnMut() -> u64) -> Id {
        let mut id = [0; 16];
        id[..8].copy_from_slice(&random().to_be_bytes());
        id[8..].copy_from_slice(&random().to_be_bytes());
        if id == [0; 16] {
            id[15] = 1;
        }
        Id(id)
    }

    fn is_none(&self) -> bool {
        self.0 == [0; 16]
    }
}

impl std::fmt::Display for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::ident::hex(&self.0))
    }
}

impl Serialize for Id {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Id, D::Error> {
        let text = String::deserialize(d)?;
        Id::parse(&text).ok_or_else(|| {
            serde::de::Error::custom("an identity is 32 lower-case hexadecimal digits")
        })
    }
}

/// How many changes persons made, by the computer they made them on.
pub type Changes = BTreeMap<Id, u64>;

/// The mark of one version: the changes that led to it, and a number made of what it says and what it
/// came from. The same change made to the same version has the same mark. Short, as a version names
/// 256 of them: with 16 lines changed that often the document still fits what a small
/// device passes on ([`crate::profile::Profile::document_bytes`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark {
    pub count: u64,
    pub id: u32,
}

impl std::fmt::Display for Mark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{:08x}", self.count, self.id)
    }
}

impl Serialize for Mark {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Mark {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Mark, D::Error> {
        let text = String::deserialize(d)?;
        let read = text.split_once('-').and_then(|(count, id)| {
            let mark = Mark {
                count: count.parse().ok()?,
                id: u32::from_str_radix(id, 16).ok()?,
            };
            (mark.to_string() == text).then_some(mark)
        });
        read.ok_or_else(|| serde::de::Error::custom("a mark is a count, a dash and 8 digits"))
    }
}

/// Which versions a version came from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Past {
    pub mark: Mark,
    /// Those before it, newest first, as many as are named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<Mark>,
    /// The highest count among those that are not named any more: up to it, the counts alone say
    /// what is older.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub forgotten: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

fn is_no_number(n: &u16) -> bool {
    *n == 0
}

impl Past {
    /// That of a version made from all of `versions`; its own mark is still to be made.
    fn after<'a>(versions: impl Iterator<Item = &'a Past>) -> Past {
        let mut out = Past::default();
        for p in versions {
            out.before.push(p.mark);
            out.before.extend(&p.before);
            out.forgotten = out.forgotten.max(p.forgotten);
        }
        out.before.sort_unstable_by(|a, b| b.cmp(a));
        out.before.dedup();
        if let Some(first) = out.before.get(MAX_BEFORE) {
            out.forgotten = out.forgotten.max(first.count);
        }
        out.before.truncate(MAX_BEFORE);
        out.before.retain(|m| m.count > out.forgotten);
        out
    }

    fn check(&self, changes: &Changes) -> Result<(), String> {
        let falls = self.before.windows(2).all(|w| w[0] > w[1]);
        let within = |m: &Mark| m.count < self.mark.count && m.count > self.forgotten;
        let ok = self.mark.count == changes_in(changes)
            && self.forgotten < self.mark.count
            && self.before.len() <= MAX_BEFORE
            && falls
            && self.before.iter().all(within);
        ok.then_some(())
            .ok_or_else(|| "its marks do not match its changes".into())
    }
}

fn changes_in(changes: &Changes) -> u64 {
    changes.values().fold(0, |a, n| a.saturating_add(*n))
}

/// FNV-1a, its halves as one: tells texts apart, and keeps nobody out.
fn hash(text: &str) -> u32 {
    let all = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    (all >> 32) as u32 ^ all as u32
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub version: u32,
    /// Which system's lines these are: made at random with the first line. Two systems never mix.
    pub system: Id,
    /// The device ID of the computer this copy is on: this copy's own, never passed on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_id: Option<Id>,
    /// The highest number a line of this system has had. One that is removed leaves its number unused: a
    /// receiver may still ask for a transmitter of that name.
    #[serde(default, skip_serializing_if = "is_no_number")]
    pub last_number: u16,
    pub chain: Chain,
    /// The blocks' priority, top first.
    pub order: Order,
    /// By number, then `uid`.
    #[serde(default, rename = "line", skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Line>,
    /// The lines removed, by `uid`, so that a copy that was away cannot bring them back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone: Vec<Id>,
    /// What was chosen on another computer while the two were apart, and does not hold.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_chains: Vec<Chain>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_orders: Vec<Order>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_lines: Vec<Line>,
}

/// What is chosen for the system as a whole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chain {
    /// By which rules packets are made ([`RULES`]): all the computers that send must know them.
    pub rules: u32,
    /// From a source's timestamp to the receiver's output: one of [`DELAYS_MS`]. Version 1's: each
    /// block sends by its own [`Line::delay_ms`], and nothing sends by this or changes it any more;
    /// written only where it is not the first of them (expand, then contract: it goes with its last
    /// reader).
    #[serde(default = "first_delay", skip_serializing_if = "is_first_delay")]
    pub delay_ms: u16,
    /// The computers that carry the lines, first to last. The first version knows one.
    pub computers: Vec<Computer>,
    pub changes: Changes,
    /// The computer the last change was made on.
    pub by: Id,
    pub past: Past,
}

fn first_delay() -> u16 {
    DELAYS_MS[0]
}

fn is_first_delay(ms: &u16) -> bool {
    *ms == DELAYS_MS[0]
}

/// An engine of the chain, as it wrote itself in when it joined.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Computer {
    pub id: Id,
    pub name: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "is_default")]
    pub rank: Rank,
    /// The blocks it sends at most; 0: the ordinary profile's ([`Computer::limits`]).
    #[serde(default, skip_serializing_if = "is_default")]
    pub max_blocks: u16,
    /// Their channels at most; 0: the ordinary profile's.
    #[serde(default, skip_serializing_if = "is_default")]
    pub max_channels: u16,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

impl Computer {
    /// The blocks, and their channels, it sends at most.
    pub fn limits(&self) -> (usize, usize) {
        let ordinary = Profile::Ordinary;
        let or = |n: u16, of: usize| if n == 0 { of } else { usize::from(n) };
        (
            or(self.max_blocks, ordinary.blocks()),
            or(self.max_channels, ordinary.block_channels()),
        )
    }
}

/// The blocks' priority, top first: which are kept first when engines go offline. One setting of
/// the system, a version as the chain is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Order {
    /// Blocks by `uid`, top first; one removed since is passed over, and one it does not name comes
    /// after those it does ([`Document::block_order`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<Id>,
    /// How often a person pressed Rebalance.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rebalance: u64,
    /// The one block the last of those was for: dragged above one that plays, it takes over, and no
    /// other block moves for it but what it displaces. None: all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<Id>,
    pub changes: Changes,
    pub by: Id,
    pub past: Past,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub uid: Id,
    /// "Anyway Out 3"; one that no line had before. Like all to `channels`, never changed.
    pub number: u16,
    pub session_id: u64,
    /// The address in the session's `o=` line: that of the computer that made it.
    pub origin: Ipv4Addr,
    pub group: Ipv4Addr,
    pub port: u16,
    pub channels: u16,
    pub changes: Changes,
    pub by: Id,
    pub past: Past,
    /// How often this version, or one it came from, went on holding over another by what a person
    /// changed elsewhere (the chain): the higher one holds, whoever stands first by then.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub confirmed: u64,
    /// What Dante Controller lists it by, its session's name ([`name_key`]).
    pub name: String,
    /// One for each channel; "" where there is none.
    pub labels: Vec<String>,
    /// From a source's timestamp to the receiver's output: one of [`DELAYS_MS`].
    pub delay_ms: u16,
    /// The engine that sends it, where that is heard.
    pub home: Id,
    /// A person's word that its receiver is set up in Dante Controller ([`Line::is_set_up`]), or that it
    /// is to be; nobody checked it. None in a file before 0.1.0-beta.9, and an older program passes over
    /// it; a block has no receiver, and none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_up: Option<bool>,
    /// A beta.8 line's, read from its file (version 1) alone: a block has none, and none is written.
    #[serde(default, skip_serializing_if = "Receiver::is_none")]
    pub receiver: Receiver,
    /// By channel.
    #[serde(default, rename = "route", skip_serializing_if = "Vec::is_empty")]
    pub routes: Vec<Route>,
}

/// The Dante device a line is for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Receiver {
    /// As [`crate::unit::Unit::device`] has it: Dante's 8 bytes, then 8 zero bytes.
    pub device: Id,
    /// Followed when the device is renamed (learned).
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    pub paired_unix_ms: u64,
}

/// What a channel of a line carries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Route {
    /// Of the line, from 1.
    pub channel: u16,
    /// The source: the stream's name, and the channel of it, from 1.
    pub stream: String,
    pub from: u16,
    /// The unit accepted for it, as [`crate::unit::Unit::to_text`] writes it (learned; forgotten
    /// when a person routes the source again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Its description as last known (learned).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdp: Option<String>,
}

/// A source to route to a line's channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub stream: String,
    pub from: u16,
    /// Its description, where it is announced.
    pub sdp: Option<String>,
}

/// Why a change to the lines was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineError {
    /// `of` lines are in use, the most.
    TooManyLines {
        of: usize,
    },
    /// Lines carry `of` different sources already, the most.
    TooManySources {
        of: usize,
    },
    /// With a document given this computer would have `lines` lines to send, and sends `of`.
    LinesPast {
        lines: usize,
        of: usize,
    },
    /// The same for the different sources of its lines.
    SourcesPast {
        sources: usize,
        of: usize,
    },
    /// The audio of the lines' sources would take `needs` bytes on this computer, and it has `most`.
    NoRoom {
        needs: u64,
        most: u64,
    },
    /// Of two devices of this name, a block carries the other one already: that block's name, the
    /// name, and where that device is.
    Namesake {
        line: String,
        stream: String,
        at: Ipv4Addr,
    },
    /// The change could not be saved (the reason).
    NotSaved(String),
    UnknownLine,
    UnknownChannel(u16),
    BadChannels(u16),
    BadDelay(u16),
    BadChain,
    /// The receiver has this line already.
    Paired(u16),
    /// It announces no device ID, so it could not be told from another of its name.
    NoIdentity,
    BadText(&'static str),
    /// The source is a Dante output block, of this system or another.
    Loop,
    /// The source is not announced, and not known as one of the lines'.
    NoSource(String),
    /// The device that was to be accepted is not the one seen under that name now.
    NotThatOne,
    /// Other systems' lines are looked for first, for this many seconds more.
    Looking(u64),
    /// The document is another system's.
    OtherSystem(Id),
    /// It has another address, session or number for this line, which never change.
    Moved(u16),
    /// Its counts of changes are far past those here.
    Ahead,
    /// It has no lines, and is not this system's.
    Empty,
    /// It is longer than this computer passes on.
    TooLong {
        most: usize,
    },
    /// Two different lines in it, this one and an earlier, have one address.
    SameAddress(u16),
    /// Another computer carries the lines: this one.
    NotCarrier(String),
    /// Another computer announces this line: a second one makes none.
    Elsewhere {
        at: Ipv4Addr,
        line: String,
    },
    /// The computer at this address still sends the lines.
    StillSent(Ipv4Addr),
    /// No computer here has the ID that is to carry them.
    NobodyHere,
    /// One computer carries the lines (which, where that is known), and no document changes that.
    NoDocument(Option<String>),
    /// It was written by a newer program (the reason): left as it is.
    Newer(line::Line),
    /// It does not read (the reason).
    Unreadable(String),
    /// The engine has no network address, which a line's session names.
    NoAddress,
    /// The engine does not carry Dante output blocks.
    NotHere,
    /// A new block has 1, 2, 4 or 8 channels ([`BLOCK_SIZES`]).
    BadSize(u16),
    /// A block's name is empty, past [`MAX_NAME_BYTES`] or not text.
    BadName,
    /// A channel's label is past [`MAX_LABEL_BYTES`], not text, or has a comma, CR or LF.
    BadLabel,
    /// Another block, or a stream announced, has a name like the one given ([`name_key`]); this is
    /// the other's own name.
    NameTaken(String),
    /// The engine of this name sends `of` blocks already, the most.
    TooManyBlocks {
        on: String,
        of: usize,
    },
    /// The same for their channels.
    TooManyChannels {
        on: String,
        of: usize,
    },
    /// The engine is the home of these blocks.
    HomeOfBlocks(Vec<String>),
    /// The engine is the only one of the chain that can carry these blocks.
    OnlyCarrier(Vec<String>),
    /// An order names a block twice, or one that is not there.
    BadOrder,
    /// The engine of this name could send nothing now ([`Presence::cannot_send`]).
    ///
    /// [`Presence::cannot_send`]: super::peers::Presence::cannot_send
    CannotSend(String),
    /// This block was dragged over one that plays, and no engine could send it with its sources, though
    /// every block below it went silent.
    NoPlaceFor(String),
}

/// The words of a refusal.
macro_rules! refusal {
    ($($words:tt)*) => { entry!(Warn, Control, $($words)*) };
}

impl std::fmt::Display for LineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.line())
    }
}

impl LineError {
    /// Its words, with the private parts marked.
    pub fn line(&self) -> line::Line {
        let numbered = |n: &u16| line::name(line_name(*n));
        match self {
            LineError::TooManyLines { of } => refusal!("{} of {} Dante output blocks in use", of, of),
            LineError::TooManySources { of } => refusal!(
                "the Dante output blocks carry {} different sources already, the most",
                of
            ),
            LineError::LinesPast { lines, of } => refusal!(
                "there would be {} Dante output blocks, and this engine sends {}: remove {} first, or let another engine send them",
                lines,
                of,
                lines.saturating_sub(*of)
            ),
            LineError::SourcesPast { sources, of } => refusal!(
                "the Dante output blocks would carry {} different sources, and this engine receives {} for them: take {} away first, or let another engine send them",
                sources,
                of,
                sources.saturating_sub(*of)
            ),
            LineError::NoRoom { needs, most } => refusal!(
                "the audio of the Dante output blocks' sources would take {} MB, and this engine has {} MB for it: use fewer of their channels, or let another engine send the blocks",
                line::Built(in_mb(*needs)),
                line::Built(in_mb(*most))
            ),
            LineError::Namesake { line, stream, at } => refusal!(
                "{} carries the other {}, the one at {}: take that away there first, or give one of the two another name",
                line::name(line),
                line::name(stream),
                at
            ),
            LineError::NotSaved(why) => {
                refusal!("the Dante output blocks could not be saved: {}", line::other(why)).at(Level::Error)
            }
            LineError::UnknownLine => refusal!("there is no such Dante output block"),
            LineError::UnknownChannel(c) => refusal!("the Dante output block has no channel {}", c),
            LineError::BadChannels(n) => refusal!(
                "a Dante output block has 1 to {} channels, not {}",
                MAX_LINE_CHANNELS,
                n
            ),
            LineError::BadDelay(ms) => refusal!("the delay is 5 or 10 ms, not {}", ms),
            LineError::BadChain => refusal!("the chain is not one that can be: 1 to {} engines, each once, one primary at most", MAX_CHAIN),
            LineError::Paired(n) => refusal!("it has a block already: {}", numbered(n)),
            LineError::NoIdentity => {
                refusal!("it announces no device ID, so it could not be told from another of its name")
            }
            LineError::BadText(what) => refusal!("the {} is empty, too long or not text", what),
            LineError::Loop => refusal!("a Dante output block cannot carry a Dante output block"),
            LineError::NotThatOne => refusal!("another device has that name by now"),
            LineError::Looking(s) => refusal!("Looking for other blocks first ({} s)", s),
            LineError::OtherSystem(id) => refusal!(
                "these are another system's blocks ({}): to take them, remove the blocks here first",
                line::id(id)
            ),
            LineError::NoSource(name) => {
                refusal!("{} is not announced from there", line::name(name))
            }
            LineError::Moved(n) => refusal!(
                "it has another address, session or number for {}, which never change",
                numbered(n)
            ),
            LineError::Ahead => refusal!("its counts of changes are out of range"),
            LineError::Empty => refusal!("it has no blocks"),
            LineError::TooLong { most } => refusal!("it is longer than {} bytes", most),
            LineError::SameAddress(n) => refusal!(
                "another block has the address of {} too: remove one of the two first",
                numbered(n)
            ),
            LineError::NotCarrier(who) => {
                refusal!("{} carries the Dante output blocks: add it there", line::name(who))
            }
            LineError::Elsewhere { at, line } => refusal!(
                "{} carries the Dante output blocks ({}): add it there. When that engine is off for good, its blocks are forgotten here within five minutes",
                at,
                line::name(line)
            ),
            LineError::StillSent(at) => refusal!(
                "{} sends them, and one engine does: stop it there first, or switch it off",
                at
            ),
            LineError::NobodyHere => refusal!("no engine found here has that ID"),
            LineError::NoDocument(Some(who)) => refusal!(
                "one engine carries the Dante output blocks, {}, and no document changes that",
                line::name(who)
            ),
            LineError::NoDocument(None) => {
                refusal!("one engine carries the Dante output blocks: add them on the one that is to")
            }
            LineError::Newer(why) => refusal!("{}", why),
            LineError::Unreadable(why) => refusal!("{}", line::other(why)),
            LineError::NoAddress => refusal!("this engine has no network address"),
            LineError::NotHere => refusal!("this engine carries no Dante output blocks"),
            LineError::BadSize(n) => refusal!(
                "a Dante output block has 1, 2, 4 or 8 channels, not {}",
                n
            ),
            LineError::BadName => refusal!(
                "a block's name is 1 to {} bytes of text",
                MAX_NAME_BYTES
            ),
            LineError::BadLabel => refusal!(
                "a channel's label is up to {} bytes of text, without a comma or a line break",
                MAX_LABEL_BYTES
            ),
            LineError::NameTaken(name) => refusal!(
                "a name like {} is taken: Dante Controller would list the two alike. Give the block another name",
                line::name(name)
            ),
            LineError::TooManyBlocks { on, of } => refusal!(
                "{} of {} Dante output blocks on {}. Add a conductor, or put the block on another engine",
                of,
                of,
                line::name(on)
            ),
            LineError::TooManyChannels { on, of } => refusal!(
                "{} of {} Dante output channels on {}. Add a conductor, or put the block on another engine",
                of,
                of,
                line::name(on)
            ),
            LineError::HomeOfBlocks(names) => refusal!(
                "it is the home of {}: give them another home first",
                line::name(names.join(", "))
            ),
            LineError::OnlyCarrier(names) => refusal!(
                "it is the only engine that can carry {}: add another first",
                line::name(names.join(", "))
            ),
            LineError::BadOrder => {
                refusal!("the order names a block twice, or one that is not there")
            }
            LineError::CannotSend(name) => refusal!(
                "{} cannot send now: it has no PTP clock, or no wired network",
                line::name(name)
            ),
            LineError::NoPlaceFor(name) => refusal!(
                "no engine has room for {} and its sources, though those below it went silent",
                line::name(name)
            ),
        }
    }
}

impl std::error::Error for LineError {}

/// Why the text of a document was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// Not TOML, or not the shape of a document.
    Syntax(String),
    /// A version above [`DOCUMENT_VERSION`].
    Newer(u32),
    /// Readable, but it contradicts itself or passes a limit.
    Contradicts(String),
}

/// What a new line must not take: what is announced on the network, and the patch's sends.
pub struct Avoid<'a> {
    pub groups: BTreeSet<Ipv4Addr>,
    pub sessions: Vec<u64>,
    /// Asked with a [`name_key`]: the exact name of the stream announced under it, if any.
    pub name: &'a dyn Fn(&str) -> Option<String>,
}

/// Whose version holds after [`Document::merge`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    /// The one given.
    Given,
    /// The one that was here.
    Kept,
    /// One made of both.
    Joined,
}

/// What this computer takes at most of a document it is given.
#[derive(Clone, Copy, Debug)]
pub struct Most {
    /// Bytes that the received audio of its sources takes, where it alone carries the lines.
    pub audio: u64,
    /// Different sources, where it alone carries the lines.
    pub sources: usize,
    /// Lines, where it alone carries them.
    pub lines: usize,
    /// Bytes of the text it passes on.
    pub bytes: usize,
    /// Blocks it sends, where it is their home.
    pub blocks: usize,
    /// Their channels.
    pub channels: usize,
}

/// A part of the document that is changed as a whole.
trait Version: Clone + PartialEq {
    fn changes(&self) -> &Changes;
    fn past(&self) -> &Past;
    /// Itself without what is learned.
    fn chosen(&self) -> Self;
    /// Takes what `other`, the same version, has learned and this one has not.
    fn learn(&mut self, other: &Self);
    /// The same line, or the chain.
    fn of(&self) -> Id;
}

impl Version for Chain {
    fn changes(&self) -> &Changes {
        &self.changes
    }
    fn past(&self) -> &Past {
        &self.past
    }
    fn chosen(&self) -> Chain {
        self.clone()
    }
    fn learn(&mut self, _: &Chain) {}
    fn of(&self) -> Id {
        Id::default()
    }
}

impl Version for Order {
    fn changes(&self) -> &Changes {
        &self.changes
    }
    fn past(&self) -> &Past {
        &self.past
    }
    fn chosen(&self) -> Order {
        self.clone()
    }
    fn learn(&mut self, _: &Order) {}
    fn of(&self) -> Id {
        Id::default()
    }
}

impl Version for Line {
    fn changes(&self) -> &Changes {
        &self.changes
    }
    fn past(&self) -> &Past {
        &self.past
    }
    fn chosen(&self) -> Line {
        let mut line = self.clone();
        line.receiver.name.clear();
        for r in &mut line.routes {
            (r.unit, r.sdp) = (None, None);
        }
        line
    }
    fn learn(&mut self, other: &Line) {
        for (mine, theirs) in self.routes.iter_mut().zip(&other.routes) {
            if mine.unit.is_none() {
                mine.unit = theirs.unit.clone();
            }
            if mine.sdp.is_none() {
                mine.sdp = theirs.sdp.clone();
            }
        }
    }
    fn of(&self) -> Id {
        self.uid
    }
}

/// Whether `a` holds every change that `b` does.
fn covers(a: &Changes, b: &Changes) -> bool {
    b.iter().all(|(id, n)| a.get(id).is_some_and(|m| m >= n))
}

/// The counts of both, the higher of each.
fn joined<'a>(all: impl Iterator<Item = &'a Changes>) -> Changes {
    let mut out = Changes::new();
    for (id, n) in all.flatten() {
        let most = out.entry(*id).or_default();
        *most = (*most).max(*n);
    }
    out
}

fn count(changes: &mut Changes, own: Id) {
    let n = changes.entry(own).or_default();
    *n = (*n + 1).min(MAX_COUNT);
}

/// Whether version `b` came from `a`.
fn is_older<V: Version>(a: &V, b: &V) -> bool {
    let (mark, past) = (a.past().mark, b.past());
    let named = past.before.contains(&mark) || mark.count <= past.forgotten;
    mark != past.mark && named && covers(b.changes(), a.changes())
}

/// Of several versions of one part, those that no other came from.
fn newest<V: Version>(all: Vec<V>) -> Vec<V> {
    let mut out: Vec<V> = Vec::new();
    for v in all {
        let same = |o: &&mut V| o.past().mark == v.past().mark && o.chosen() == v.chosen();
        if let Some(same) = out.iter_mut().find(same) {
            same.learn(&v);
            continue;
        }
        if out.iter().any(|o| is_older(&v, o)) {
            continue;
        }
        out.retain(|o| !is_older(o, &v));
        out.push(v);
    }
    out
}

/// Where `id` stands in the chain; past its end when it does not.
fn place(computers: &[Computer], id: Id) -> usize {
    let found = computers.iter().position(|c| c.id == id);
    found.unwrap_or(computers.len())
}

/// What decides between two versions of one place in the chain: anything that is the same on
/// every computer.
fn tie<V: Version + Serialize>(v: &V) -> String {
    toml::to_string(&v.chosen()).unwrap_or_default()
}

impl Line {
    pub fn name(&self) -> String {
        line_name(self.number)
    }

    pub fn route(&self, channel: u16) -> Option<&Route> {
        self.routes.iter().find(|r| r.channel == channel)
    }

    /// Whether a person said that its receiver is set up in Dante Controller. A route says nothing of
    /// it, but for a line made before the word was kept: one that is in use is not asked for.
    pub fn is_set_up(&self) -> bool {
        self.set_up.unwrap_or(!self.routes.is_empty())
    }

    /// Whether a person chose the same in both: the name, labels, delay, home, receiver, and what
    /// each channel carries.
    pub fn says_the_same(&self, other: &Line) -> bool {
        let of = |l: &Line| -> Vec<(u16, String, u16)> {
            let routes = l.routes.iter();
            routes
                .map(|r| (r.channel, r.stream.clone(), r.from))
                .collect()
        };
        let set = |l: &Line| {
            let named = (l.name.clone(), l.labels.clone());
            (named, l.delay_ms, l.home, l.receiver.device)
        };
        set(self) == set(other) && of(self) == of(other)
    }

    /// The SSRC of its packets (rules 1).
    pub fn ssrc(&self) -> u32 {
        let b = self.uid.0;
        u32::from_be_bytes([b[0], b[1], b[2], b[3]]).max(1)
    }

    /// Persons' changes to it, on all computers.
    pub fn change_count(&self) -> u64 {
        changes_in(&self.changes)
    }

    /// What is the same in every version of it.
    fn fixed(&self) -> (u16, u64, Ipv4Addr, Ipv4Addr, u16, u16) {
        let at = (self.group, self.port, self.channels);
        (self.number, self.session_id, self.origin, at.0, at.1, at.2)
    }

    /// The mark of the version it has become.
    fn mark(&mut self) {
        self.past.mark = Mark {
            count: changes_in(&self.changes),
            id: 0,
        };
        self.past.mark.id = hash(&tie(self));
    }

    fn check(&self) -> Result<(), String> {
        let n = self.number;
        let fail = |why: String| Err(format!("line {n}: {why}"));
        if self.uid.is_none() || n == 0 {
            return fail("a uid and a number are not zero".into());
        }
        if self.session_id == 0 || self.session_id > u64::from(u32::MAX) {
            return fail(format!(
                "session_id {} is not 1 to 4294967295",
                self.session_id
            ));
        }
        let o = self.origin;
        if o.is_unspecified() || o.is_multicast() || o.is_broadcast() {
            return fail(format!("origin {o} is no computer's address"));
        }
        if !sendable_group(self.group) || !sendable_port(self.port) {
            return fail(format!("{}:{} cannot be sent to", self.group, self.port));
        }
        if !(1..=MAX_LINE_CHANNELS).contains(&self.channels) {
            return fail(format!(
                "{} channels, not 1 to {MAX_LINE_CHANNELS}",
                self.channels
            ));
        }
        if check_name(&self.name).is_err() || self.name.trim() != self.name {
            return fail("its name is empty, too long or not text".into());
        }
        if self.labels.len() != usize::from(self.channels) {
            return fail(format!(
                "{} labels for {} channels",
                self.labels.len(),
                self.channels
            ));
        }
        if self.labels.iter().any(|l| check_label(l).is_err()) {
            return fail("a label is too long or not text".into());
        }
        if !DELAYS_MS.contains(&self.delay_ms) {
            return fail(format!("delay_ms {} is not 5 or 10", self.delay_ms));
        }
        if self.home.is_none() {
            return fail("it has no home".into());
        }
        let text = |what, t: &str| check_text(what, t).map_err(|e| format!("line {n}: {e}"));
        text("receiver's name", &self.receiver.name)?;
        text("receiver's model", &self.receiver.model)?;
        let mut last = 0;
        for r in &self.routes {
            if r.channel <= last || r.channel > self.channels {
                return fail(format!("channel {} is not there, or twice", r.channel));
            }
            last = r.channel;
            if r.stream.is_empty() || r.from == 0 || r.from > MAX_ROUTE_CHANNEL {
                return fail(format!("channel {} has no source", r.channel));
            }
            text("stream's name", &r.stream)?;
            text("unit", r.unit.as_deref().unwrap_or_default())?;
            check_sdp(r.sdp.as_deref()).map_err(|e| format!("line {n}: {e}"))?;
        }
        let of = check_changes(&self.changes, self.by);
        of.and_then(|()| self.past.check(&self.changes))
            .or_else(fail)
    }
}

fn check_changes(changes: &Changes, by: Id) -> Result<(), String> {
    if !changes.contains_key(&by) || changes.len() > MAX_CHANGERS {
        return Err("its changes do not say who made the last".into());
    }
    if changes.values().any(|n| *n == 0 || *n > MAX_COUNT) {
        return Err("a count of changes is out of range".into());
    }
    Ok(())
}

pub fn line_name(number: u16) -> String {
    format!("{LINE_NAME} {number}")
}

/// A block's name as a person may give it, without the spaces around it.
fn check_name(name: &str) -> Result<&str, LineError> {
    let name = name.trim();
    let ok = !name.is_empty() && name.len() <= MAX_NAME_BYTES && check_text("name", name).is_ok();
    ok.then_some(name).ok_or(LineError::BadName)
}

/// A channel's label: also no comma, which Anyway Stream's list of them would split at.
fn check_label(label: &str) -> Result<(), LineError> {
    let ok = label.len() <= MAX_LABEL_BYTES
        && !label.contains([',', '\r', '\n'])
        && check_text("label", label).is_ok();
    ok.then_some(()).ok_or(LineError::BadLabel)
}

impl Receiver {
    /// None: a block's.
    pub fn is_none(&self) -> bool {
        self.device.is_none()
    }
}

/// Whether two units, as [`crate::unit::Unit::to_text`] writes them, are told apart. False where one
/// is not known.
pub fn is_another_unit(a: Option<&str>, b: Option<&str>) -> bool {
    let of = |t: Option<&str>| t.and_then(Unit::parse);
    let both = of(a).zip(of(b));
    both.is_some_and(|(a, b)| a.like(&b) == Likeness::Other)
}

/// A session, by the address in its `o=` line and its number.
pub type Session = (Ipv4Addr, u64);

/// The session a description is of.
pub fn session_of(sdp: Option<&str>) -> Option<Session> {
    let sdp = Sdp::parse(sdp?).ok()?;
    let s = sdp.streams().into_iter().next()?;
    Some((s.origin, s.session_id))
}

/// The unit of a source that a person picked by its description: all that is known of it before it is
/// heard. (Not where its packets come from: that need not be the address in the `o=` line.)
fn unit_picked(session: Session) -> String {
    let unit = Unit {
        session: Some(session),
        by: Some(By::Announcement),
        ..Unit::default()
    };
    unit.to_text()
}

/// Whether a name is one that beta.8 gave its lines, "Anyway Out 3": none other is named so by us.
pub fn is_legacy_name(name: &str) -> bool {
    let number = name.strip_prefix(LINE_NAME).map(str::trim_start);
    let number = number.and_then(|n| n.parse::<u16>().ok());
    number.is_some_and(|n| line_name(n) == name)
}

/// What a description says it is (`a=keywds`): the one place that reads it. None where it does not
/// parse, or says nothing.
pub fn keywords_of(sdp: &str) -> Option<String> {
    Sdp::parse(sdp).ok()?.keywords().map(str::to_string)
}

/// Whether a stream is a Dante output block, of whatever system: its description says so
/// ([`BLOCK_KEYWORDS`]), whatever its name. One whose description says nothing is a block by its
/// name alone, as beta.8's lines were ("Anyway Out 3"; until the release after the next, F9).
pub fn is_block(name: &str, keywords: Option<&str>) -> bool {
    match keywords {
        Some(words) => words == BLOCK_KEYWORDS,
        None => is_legacy_name(name),
    }
}

impl Chain {
    /// Whether a person chose the same in both.
    pub fn says_the_same(&self, other: &Chain) -> bool {
        let ids = |c: &Chain| {
            c.computers
                .iter()
                .map(|c| (c.id, c.rank))
                .collect::<Vec<_>>()
        };
        self.delay_ms == other.delay_ms && ids(self) == ids(other)
    }

    fn check(&self) -> Result<(), String> {
        if !DELAYS_MS.contains(&self.delay_ms) {
            return Err(format!("delay_ms {} is not 5 or 10", self.delay_ms));
        }
        check_computers(&self.computers).map_err(|e| format!("chain: {e}"))?;
        check_changes(&self.changes, self.by)?;
        self.past.check(&self.changes)
    }

    /// The mark of the version it has become.
    fn mark(&mut self) {
        self.past.mark = Mark {
            count: changes_in(&self.changes),
            id: 0,
        };
        self.past.mark.id = hash(&tie(self));
    }
}

impl Order {
    fn check(&self) -> Result<(), String> {
        let fail = |why: &str| Err(format!("the order: {why}"));
        if self.blocks.len() > MAX_LINES_HELD {
            return fail("more blocks than a document holds");
        }
        let mut seen = BTreeSet::new();
        if self.blocks.iter().any(|b| b.is_none() || !seen.insert(*b)) {
            return fail("a block is there twice, or has no uid");
        }
        if self.rebalance > MAX_COUNT {
            return fail("its count of Rebalance is out of range");
        }
        if self.scope.is_some_and(|b| b.is_none()) {
            return fail("the block that takes over has no uid");
        }
        check_changes(&self.changes, self.by)?;
        self.past.check(&self.changes)
    }

    /// The mark of the version it has become.
    fn mark(&mut self) {
        self.past.mark = Mark {
            count: changes_in(&self.changes),
            id: 0,
        };
        self.past.mark.id = hash(&tie(self));
    }
}

fn check_computers(computers: &[Computer]) -> Result<(), String> {
    if computers.is_empty() || computers.len() > MAX_CHAIN {
        return Err(format!(
            "{} computers, not 1 to {MAX_CHAIN}",
            computers.len()
        ));
    }
    for (i, c) in computers.iter().enumerate() {
        if c.id.is_none() || computers[..i].iter().any(|o| o.id == c.id) {
            return Err("a computer is there twice, or has no ID".into());
        }
        check_text("computer's name", &c.name).map_err(|e| e.to_string())?;
    }
    Ok(())
}

impl Document {
    /// The document of a new system, with no line yet: `own` carries its lines.
    pub fn new(own: Id, name: &str, random: &mut dyn FnMut() -> u64) -> Document {
        let mut doc = Document {
            version: DOCUMENT_VERSION,
            system: Id::random(random),
            own_id: Some(own),
            last_number: 0,
            chain: Chain {
                rules: RULES,
                delay_ms: DELAYS_MS[0],
                computers: vec![Computer {
                    id: own,
                    name: crate::patch::cut_text(name).to_string(),
                    ..Computer::default()
                }],
                changes: Changes::from([(own, 1)]),
                by: own,
                past: Past::default(),
            },
            order: Order {
                blocks: Vec::new(),
                rebalance: 0,
                scope: None,
                changes: Changes::from([(own, 1)]),
                by: own,
                past: Past::default(),
            },
            lines: Vec::new(),
            gone: Vec::new(),
            kept_chains: Vec::new(),
            kept_orders: Vec::new(),
            kept_lines: Vec::new(),
        };
        doc.chain.mark();
        doc.order.mark();
        doc
    }

    /// The one door a document's text comes through, from the file and from another computer.
    pub fn parse(text: &str) -> Result<Document, ReadError> {
        #[derive(Deserialize)]
        struct VersionOnly {
            version: u32,
        }
        let syntax = |e: toml::de::Error| ReadError::Syntax(e.message().to_string());
        // Before its shape, which a newer version may have changed.
        let v: VersionOnly = toml::from_str(text).map_err(syntax)?;
        if v.version > DOCUMENT_VERSION {
            return Err(ReadError::Newer(v.version));
        }
        let mut doc: Document = match v.version {
            1 => v1::read(text, MIGRATED_NAME)?,
            _ => toml::from_str(text).map_err(syntax)?,
        };
        doc.check().map_err(ReadError::Contradicts)?;
        doc.settle();
        Ok(doc)
    }

    /// The file's text.
    pub fn to_text(&self) -> Result<String, toml::ser::Error> {
        toml::to_string(self)
    }

    /// The text another computer is given: nothing of this copy alone, and no descriptions, which
    /// each engine learns by itself.
    pub fn to_shared_text(&self) -> Result<String, toml::ser::Error> {
        let mut doc = self.clone();
        doc.own_id = None;
        for line in doc.lines.iter_mut().chain(&mut doc.kept_lines) {
            line.routes.iter_mut().for_each(|r| r.sdp = None);
        }
        toml::to_string(&doc)
    }

    fn check(&self) -> Result<(), String> {
        if self.version == 0 {
            return Err("there is no version 0".into());
        }
        if self.system.is_none() || self.own_id.is_some_and(|id| id.is_none()) {
            return Err("an identity is not zero".into());
        }
        self.chain.check()?;
        self.kept_chains.iter().try_for_each(Chain::check)?;
        self.order.check()?;
        self.kept_orders.iter().try_for_each(Order::check)?;
        if self.lines.len() > MAX_LINES_HELD
            || self.kept_chains.len() > MAX_KEPT
            || self.kept_orders.len() > MAX_KEPT
            || self.gone.len() > MAX_GONE
        {
            return Err("more lines than a document holds".into());
        }
        let mut uids = BTreeSet::new();
        for line in &self.lines {
            line.check()?;
            if !uids.insert(line.uid) {
                return Err(format!("line {} is there twice", line.uid));
            }
        }
        for line in &self.kept_lines {
            line.check()?;
            if !uids.contains(&line.uid) {
                return Err(format!("kept line {} is not among the lines", line.uid));
            }
        }
        for line in &self.lines {
            let n = line.number;
            let of = || self.kept_lines.iter().filter(|l| l.uid == line.uid);
            if of().count() > MAX_KEPT {
                return Err(format!("line {n}: more than {MAX_KEPT} versions of it"));
            }
            if of().any(|l| l.fixed() != line.fixed()) {
                return Err(format!("line {n}: its address and session never change"));
            }
            // One more is to find a place among them: the computer that changes it next.
            let all = of().map(|l| &l.changes).chain([&line.changes]);
            if joined(all).len() >= MAX_CHANGERS {
                return Err(format!("line {n}: changed on too many computers"));
            }
        }
        let chains = self.kept_chains.iter().map(|c| &c.changes);
        if joined(chains.chain([&self.chain.changes])).len() >= MAX_CHANGERS {
            return Err("the chain: changed on too many computers".into());
        }
        let orders = self.kept_orders.iter().map(|o| &o.changes);
        if joined(orders.chain([&self.order.changes])).len() >= MAX_CHANGERS {
            return Err("the order: changed on too many computers".into());
        }
        if self.gone.iter().any(|g| uids.contains(g)) {
            return Err("a line is there and removed".into());
        }
        Ok(())
    }

    /// Puts each part's versions in their order: the one that holds first, the others kept.
    fn settle(&mut self) {
        let mut chains = vec![self.chain.clone()];
        chains.append(&mut self.kept_chains);
        let mut chains = newest(chains);
        // Each by the chain it gives itself, as no other is agreed.
        chains.sort_by_cached_key(|c| (place(&c.computers, c.by), c.by, tie(c)));
        self.chain = chains.remove(0);
        self.kept_chains = chains;

        let mut orders = vec![self.order.clone()];
        orders.append(&mut self.kept_orders);
        let mut orders = newest(orders);
        // By the chain that holds, as a line's versions are.
        let computers = &self.chain.computers;
        orders.sort_by_cached_key(|o| (place(computers, o.by), o.by, tie(o)));
        self.order = orders.remove(0);
        self.kept_orders = orders;

        let mut by_line: BTreeMap<Id, Vec<Line>> = BTreeMap::new();
        for line in self.lines.drain(..).chain(self.kept_lines.drain(..)) {
            by_line.entry(line.of()).or_default().push(line);
        }
        self.gone.sort_unstable();
        self.gone.dedup();
        let over = self.gone.len().saturating_sub(MAX_GONE);
        for (uid, versions) in by_line {
            if self.gone.binary_search(&uid).is_ok() {
                continue;
            }
            let mut versions = newest(versions);
            versions.sort_by_cached_key(|l| {
                let place = place(&self.chain.computers, l.by);
                (std::cmp::Reverse(l.confirmed), place, l.by, tie(l))
            });
            self.lines.push(versions.remove(0));
            self.kept_lines.append(&mut versions);
        }
        self.gone.drain(..over);
        self.lines.sort_by_key(|l| (l.number, l.uid));
        let most = self.lines.iter().map(|l| l.number).max().unwrap_or(0);
        self.last_number = self.last_number.max(most.min(MOST_NUMBER));
    }

    /// Whether both have the same address, session and number for each line that both know; else
    /// the number of one where they do not. They never change, so one of the two is wrong.
    pub fn agrees(&self, other: &Document) -> Result<(), u16> {
        let all = |d: &Document| -> BTreeMap<Id, _> {
            let lines = d.lines.iter().chain(&d.kept_lines);
            lines.map(|l| (l.uid, l.fixed())).collect()
        };
        let theirs = all(other);
        let odd = all(self).into_iter().find(|(uid, mine)| {
            let its = theirs.get(uid);
            its.is_some_and(|its| its != mine)
        });
        odd.map_or(Ok(()), |(_, fixed)| Err(fixed.0))
    }

    /// The highest count of changes in it.
    fn top(&self) -> u64 {
        let lines = self.lines.iter().chain(&self.kept_lines);
        let chains = self.kept_chains.iter().chain([&self.chain]);
        let orders = self.kept_orders.iter().chain([&self.order]);
        let all = lines.map(|l| &l.changes).chain(chains.map(|c| &c.changes));
        let all = all.chain(orders.map(|o| &o.changes));
        all.flat_map(BTreeMap::values).copied().max().unwrap_or(0)
    }

    /// The one door for a document from elsewhere: another computer's, or a person's copy given back.
    /// What this computer has from then on, `here` being what it has now, and whose that is. Nothing
    /// of an existing line but what a person chooses can change by it, and no line that is here loses
    /// its place to one that comes.
    ///
    /// **Nothing on the air is silenced by it.** What is sent here now is what counts, not what is
    /// merely held; and it counts also where the document gives the lines to another computer, which
    /// may have refused what this one sends. So a computer may refuse the document that would relieve
    /// it: it goes on sending, and the other stands by.
    pub fn take(
        here: Option<&Document>,
        own: Id,
        text: &str,
        most: Most,
    ) -> Result<(Document, Holds), LineError> {
        if text.len() > most.bytes {
            return Err(LineError::TooLong { most: most.bytes });
        }
        let mut given = Document::parse(text).map_err(|e| match e {
            ReadError::Newer(v) => LineError::Newer(refusal!(
                "version {} of the Dante output blocks is not known here",
                v
            )),
            ReadError::Syntax(why) | ReadError::Contradicts(why) => LineError::Unreadable(why),
        })?;
        // It says which computer that copy was on, which is not this one's to have.
        given.own_id = None;
        let rules = given.kept_chains.iter().map(|c| c.rules);
        let odd = rules.chain([given.chain.rules]).find(|r| *r != RULES);
        if let Some(r) = odd {
            let why = refusal!(
                "the rules {} of the Dante output blocks are not known here",
                r
            );
            return Err(LineError::Newer(why));
        }
        let on_air = here.filter(|d| d.is_carried_by(own));
        let had = on_air.map_or((0, 0, 0), |d| {
            (d.lines.len(), d.streams().len(), d.audio_bytes())
        });
        // One with no line left is no system any more.
        let here = here.filter(|d| d.system == given.system || !d.lines.is_empty());
        let (doc, holds) = match here {
            Some(here) => {
                let mut doc = here.merge(&given)?;
                let holds = here.whose(&given, &doc);
                // A description is not passed on; what this computer has learned of it, it keeps.
                for r in doc.lines.iter_mut().flat_map(|l| &mut l.routes) {
                    let (unit, sdp) = here.known_of(&r.stream);
                    if r.sdp.is_none() && !is_another_unit(r.unit.as_deref(), unit.as_deref()) {
                        r.sdp = sdp;
                    }
                }
                (doc, holds)
            }
            None if given.lines.is_empty() => return Err(LineError::Empty),
            None if given.top() > MAX_AHEAD => return Err(LineError::Ahead),
            None => {
                given.own_id = Some(own);
                (given, Holds::Given)
            }
        };
        // In a chain of several each sends what the placement gives it, within its own limits; and
        // each holds the whole document, the smallest too, or it could back nobody up.
        let alone = doc.chain.computers.len() <= 1;
        if alone && (on_air.is_some() || doc.is_carried_by(own)) {
            let (lines, sources) = (doc.lines.len(), doc.streams().len());
            if lines > most.lines.max(had.0) {
                let of = most.lines;
                return Err(LineError::LinesPast { lines, of });
            }
            if sources > most.sources.max(had.1) {
                let of = most.sources;
                return Err(LineError::SourcesPast { sources, of });
            }
            let needs = doc.audio_bytes();
            if needs > most.audio.max(had.2) {
                let most = most.audio;
                return Err(LineError::NoRoom { needs, most });
            }
        }
        // One that shares an address here already loses nothing by it.
        let shared =
            |l: &Line| here.is_some_and(|h| h.line(l.uid).is_some_and(|l| h.shares_address(l)));
        let mut both = doc.lines.iter().filter(|l| doc.shares_address(l));
        if let Some(l) = both.find(|l| !shared(l)) {
            return Err(LineError::SameAddress(l.number));
        }
        if doc.to_shared_text().map_or(0, |t| t.len()) > most.bytes {
            return Err(LineError::TooLong { most: most.bytes });
        }
        Ok((doc, holds))
    }

    /// This document and `other`, a copy from another computer, as one. The order in which copies
    /// meet changes nothing. A line of its own for each: two that were made apart may have one
    /// number, or one address ([`Document::shares_address`]).
    pub fn merge(&self, other: &Document) -> Result<Document, LineError> {
        if self.system != other.system {
            return Err(LineError::OtherSystem(other.system));
        }
        self.agrees(other).map_err(LineError::Moved)?;
        if other.top() > self.top().saturating_add(MAX_AHEAD) {
            return Err(LineError::Ahead);
        }
        let mut both = self.clone();
        both.kept_chains.push(other.chain.clone());
        both.kept_chains.extend(other.kept_chains.iter().cloned());
        both.kept_orders.push(other.order.clone());
        both.kept_orders.extend(other.kept_orders.iter().cloned());
        both.kept_lines.extend(other.lines.iter().cloned());
        both.kept_lines.extend(other.kept_lines.iter().cloned());
        both.gone.extend(&other.gone);
        both.last_number = both.last_number.max(other.last_number);
        both.settle();
        both.check().map_err(LineError::Unreadable)?;
        Ok(both)
    }

    /// What was changed last on computer `own`, and is in `merged` neither as a version nor named as
    /// one that led there: the one that holds came too many changes later to tell whether it knew of
    /// it. Lines, by `uid`, and whether the chain is among them; not where both say the same.
    pub fn overtaken(&self, own: Id, merged: &Document) -> (Vec<Id>, bool) {
        fn lost<'a, V: Version + 'a>(
            v: &V,
            own: Id,
            by: Id,
            mut then: impl Iterator<Item = &'a V>,
        ) -> bool {
            let mark = v.past().mark;
            by == own && !then.any(|t| t.past().mark == mark || t.past().before.contains(&mark))
        }
        let lines = self.lines.iter().filter(|l| {
            let versions = merged.lines.iter().chain(&merged.kept_lines);
            let mut versions = versions.filter(|v| v.uid == l.uid).peekable();
            let holds = versions.peek().copied();
            holds.is_some_and(|h| !l.says_the_same(h)) && lost(*l, own, l.by, versions)
        });
        let chains = std::iter::once(&merged.chain).chain(&merged.kept_chains);
        let chain = !self.chain.says_the_same(&merged.chain)
            && lost(&self.chain, own, self.chain.by, chains);
        (lines.map(|l| l.uid).collect(), chain)
    }

    /// What tells copies apart: the same on every engine that holds the same, whatever each has
    /// learned for itself. FNV-1a of [`Document::chosen`]'s shared text.
    pub fn digest(&self) -> u64 {
        let text = self.chosen().to_shared_text().unwrap_or_default();
        text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    /// Every version's changes, summed: of the blocks, kept ones included, the chain and the order.
    pub fn change_total(&self) -> u64 {
        let lines = self
            .lines
            .iter()
            .chain(&self.kept_lines)
            .map(|l| &l.changes);
        let chains = self
            .kept_chains
            .iter()
            .chain([&self.chain])
            .map(|c| &c.changes);
        let orders = self
            .kept_orders
            .iter()
            .chain([&self.order])
            .map(|o| &o.changes);
        let all = lines.chain(chains).chain(orders);
        all.fold(0, |a, c| a.saturating_add(changes_in(c)))
    }

    /// Whether the order of blocks was changed last on computer `own` and is in `merged` neither as
    /// a version nor named as one that led there, as [`Document::overtaken`] tells it of the chain.
    pub fn order_overtaken(&self, own: Id, merged: &Document) -> bool {
        let mark = self.order.past.mark;
        let mut then = std::iter::once(&merged.order).chain(&merged.kept_orders);
        let lost = !then.any(|t| t.past.mark == mark || t.past.before.contains(&mark));
        self.order.by == own && self.order.blocks != merged.order.blocks && lost
    }

    /// Without what is learned and what is this copy's own, to compare copies by.
    pub fn chosen(&self) -> Document {
        Document {
            own_id: None,
            lines: self.lines.iter().map(Version::chosen).collect(),
            kept_lines: self.kept_lines.iter().map(Version::chosen).collect(),
            ..self.clone()
        }
    }

    /// Whose version `merged` is, of this one and `given`.
    pub fn whose(&self, given: &Document, merged: &Document) -> Holds {
        let merged = merged.chosen();
        if merged == self.chosen() {
            Holds::Kept
        } else if merged == given.chosen() {
            Holds::Given
        } else {
            Holds::Joined
        }
    }

    pub fn line(&self, uid: Id) -> Option<&Line> {
        self.lines.iter().find(|l| l.uid == uid)
    }

    /// Whether `id` is one of the computers that carry the lines.
    pub fn is_carried_by(&self, id: Id) -> bool {
        self.chain.computers.iter().any(|c| c.id == id)
    }

    /// Whether a line made before this one, on a computer that was apart, has its address: only the
    /// first of the two is sent.
    pub fn shares_address(&self, line: &Line) -> bool {
        let at = |l: &Line| (l.group, l.port);
        let before = self.lines.iter().take_while(|l| l.uid != line.uid);
        before.into_iter().any(|l| at(l) == at(line))
    }

    /// The names of the streams its channels carry, each once.
    pub fn streams(&self) -> BTreeSet<&str> {
        let routes = self.lines.iter().flat_map(|l| &l.routes);
        routes.map(|r| r.stream.as_str()).collect()
    }

    /// What the received audio of its sources takes on the computer that carries the lines: each once,
    /// with the channels of it that are used; at 48 kHz where nothing describes it here.
    pub fn audio_bytes(&self) -> u64 {
        let mut used: BTreeMap<&str, BTreeSet<u16>> = BTreeMap::new();
        for r in self.lines.iter().flat_map(|l| &l.routes) {
            used.entry(&r.stream).or_default().insert(r.from);
        }
        let of = |(stream, channels): (&&str, &BTreeSet<u16>)| {
            let sdp = self.known_of(stream).1.and_then(|t| Sdp::parse(&t).ok());
            let rate = sdp.and_then(|s| s.streams().first().map(|s| s.sample_rate));
            audio_bytes(rate.unwrap_or(48_000), channels.len() as u16)
        };
        used.iter().map(of).sum()
    }

    /// Whether a stream, described so, is at the address of one of the lines.
    fn is_a_line(&self, sdp: Option<&str>) -> bool {
        let at = sdp.and_then(|t| Sdp::parse(t).ok());
        let at = at.and_then(|s| s.streams().into_iter().next());
        at.is_some_and(|s| self.is_ours(s.destination))
    }

    /// Whether `group` is the address of one of this system's blocks.
    pub fn is_ours(&self, group: Ipv4Addr) -> bool {
        self.lines.iter().any(|l| l.group == group)
    }

    /// One change by a person on computer `own`: the newest of all, whatever was kept beside it.
    fn count_line(&mut self, own: Id, uid: Id) {
        let of = |l: &&Line| l.uid == uid;
        let versions = || self.lines.iter().chain(&self.kept_lines).filter(of);
        let mut changes = joined(versions().map(|l| &l.changes));
        count(&mut changes, own);
        let past = Past::after(versions().map(|l| &l.past));
        let confirmed = versions().map(|l| l.confirmed).max().unwrap_or(0);
        self.kept_lines.retain(|l| l.uid != uid);
        if let Some(l) = self.lines.iter_mut().find(|l| l.uid == uid) {
            (l.changes, l.by, l.past, l.confirmed) = (changes, own, past, confirmed);
            l.mark();
        }
    }

    /// The version of a line that holds goes on, by what a person changed elsewhere on computer
    /// `own`; what is kept beside it and says something else stays kept. Kept versions that say
    /// the same as the one that holds (each engine carried it on apart) become part of it, as
    /// nothing a person chose is lost by that: else every change of the chain made apart would add
    /// one more, until the document holds no more of them.
    fn go_on(&mut self, own: Id, uid: Id) {
        let Some(i) = self.lines.iter().position(|l| l.uid == uid) else {
            return;
        };
        let holds = self.lines[i].clone();
        let same = |l: &Line| l.uid == uid && l.says_the_same(&holds);
        let (alike, kept): (Vec<Line>, Vec<Line>) = self.kept_lines.drain(..).partition(same);
        self.kept_lines = kept;
        let over = self.kept_lines.iter().filter(|l| l.uid == uid);
        let over = over.map(|l| l.confirmed).max();
        let l = &mut self.lines[i];
        for a in &alike {
            l.learn(a);
        }
        l.past = Past::after(std::iter::once(&holds.past).chain(alike.iter().map(|a| &a.past)));
        l.changes = joined(std::iter::once(&holds.changes).chain(alike.iter().map(|a| &a.changes)));
        count(&mut l.changes, own);
        l.by = own;
        let confirmed = alike
            .iter()
            .map(|a| a.confirmed)
            .fold(l.confirmed, u64::max);
        l.confirmed = over.map_or(confirmed, |o| o.max(confirmed).saturating_add(1));
        l.mark();
    }

    fn count_chain(&mut self, own: Id) {
        let versions = || std::iter::once(&self.chain).chain(&self.kept_chains);
        let mut changes = joined(versions().map(|c| &c.changes));
        count(&mut changes, own);
        let past = Past::after(versions().map(|c| &c.past));
        self.kept_chains.clear();
        (self.chain.changes, self.chain.by, self.chain.past) = (changes, own, past);
        self.chain.mark();
        // Another computer first in the chain is no word on what a line carries.
        let waiting: BTreeSet<Id> = self.kept_lines.iter().map(|l| l.uid).collect();
        for uid in waiting {
            self.go_on(own, uid);
        }
        self.settle();
    }

    /// A new line or block, not yet marked: a number, session, group and `uid` that nobody has. Its
    /// name is its number's, its home the computer it is made on. None when every number is taken.
    fn made(
        &self,
        own: Id,
        origin: Ipv4Addr,
        channels: u16,
        avoid: &Avoid<'_>,
        random: &mut dyn FnMut() -> u64,
    ) -> Option<Line> {
        let free = |n: &u16| {
            !self.lines.iter().any(|l| l.number == *n)
                && (avoid.name)(&name_key(&line_name(*n))).is_none()
        };
        let new = self.last_number.saturating_add(1)..=MOST_NUMBER;
        let number = new.chain(1..=MOST_NUMBER).find(free)?;
        let mut taken = avoid.sessions.clone();
        taken.extend(self.lines.iter().map(|l| l.session_id));
        let mut groups = avoid.groups.clone();
        groups.extend(self.lines.iter().map(|l| l.group));
        Some(Line {
            uid: Id::random(random),
            number,
            session_id: session_id_from(&mut || random() as u32, &taken),
            origin,
            group: crate::patch::free_group(&groups, random() as u32),
            port: SEND_PORT,
            channels,
            changes: Changes::from([(own, 1)]),
            by: own,
            past: Past::default(),
            confirmed: 0,
            name: line_name(number),
            labels: vec![String::new(); usize::from(channels)],
            delay_ms: DELAYS_MS[0],
            home: own,
            set_up: None,
            receiver: Receiver::default(),
            routes: Vec::new(),
        })
    }

    /// A Dante output block of `channels` named `name`, silent, made on computer `own` at address
    /// `origin`, to be sent by `home`: one of the chain, or put at its end with its name and limits.
    /// It comes last in the order. Refused before anything changes where `home` has no room: the
    /// blocks it sends first, then their channels; `most` is this computer's own.
    #[allow(clippy::too_many_arguments)]
    pub fn add_block(
        &mut self,
        own: Id,
        origin: Ipv4Addr,
        name: &str,
        channels: u16,
        home: &Computer,
        most: Most,
        avoid: &Avoid<'_>,
        random: &mut dyn FnMut() -> u64,
    ) -> Result<Id, LineError> {
        if !BLOCK_SIZES.contains(&channels) {
            return Err(LineError::BadSize(channels));
        }
        let name = self.free_name(None, name, avoid)?;
        let known = self.chain.computers.iter().find(|c| c.id == home.id);
        if known.is_none() && check_computers(std::slice::from_ref(home)).is_err() {
            return Err(LineError::BadChain);
        }
        if known.is_none() && self.chain.computers.len() >= MAX_CHAIN {
            return Err(LineError::BadChain);
        }
        // (By its own word, where it was read: `home`, not what the chain has.)
        let limits = match home.id == own {
            true => (most.blocks, most.channels),
            false => home.limits(),
        };
        self.room_on(home, limits, channels)?;
        if self.lines.len() >= MAX_LINES_HELD {
            return Err(LineError::TooManyLines { of: MAX_LINES_HELD });
        }
        let line = self.made(own, origin, channels, avoid, random);
        let mut line = line.ok_or(LineError::TooManyLines { of: MAX_LINES_HELD })?;
        (line.name, line.home) = (name, home.id);
        line.mark();
        let uid = line.uid;
        self.lines.push(line);
        match known {
            Some(_) => self.settle(),
            None => {
                self.chain.computers.push(home.clone());
                self.count_chain(own);
            }
        }
        Ok(uid)
    }

    /// Where `on`, which sends `limits` at most, has room for one more block of `channels`.
    fn room_on(
        &self,
        on: &Computer,
        limits: (usize, usize),
        channels: u16,
    ) -> Result<(), LineError> {
        let (blocks, used) = self.blocks_on(on.id);
        let name = || on.name.clone();
        if blocks >= limits.0 {
            return Err(LineError::TooManyBlocks {
                on: name(),
                of: limits.0,
            });
        }
        if used + usize::from(channels) > limits.1 {
            return Err(LineError::TooManyChannels {
                on: name(),
                of: limits.1,
            });
        }
        Ok(())
    }

    /// The blocks whose home `home` is, and their channels.
    pub fn blocks_on(&self, home: Id) -> (usize, usize) {
        let on = self.lines.iter().filter(|l| l.home == home);
        on.fold((0, 0), |(n, c), l| (n + 1, c + usize::from(l.channels)))
    }

    /// `name` as block `except` (None: a new one) may have it: no other block's, and no stream's
    /// announced, by [`name_key`]. Its own in other letters is its own.
    fn free_name(
        &self,
        except: Option<Id>,
        name: &str,
        avoid: &Avoid<'_>,
    ) -> Result<String, LineError> {
        let name = check_name(name)?;
        let key = name_key(name);
        let other = |l: &&Line| Some(l.uid) != except && name_key(&l.name) == key;
        if let Some(l) = self.lines.iter().find(other) {
            return Err(LineError::NameTaken(l.name.clone()));
        }
        let its = except.and_then(|uid| self.line(uid));
        if !its.is_some_and(|l| name_key(&l.name) == key) {
            if let Some(other) = (avoid.name)(&key) {
                return Err(LineError::NameTaken(other));
            }
        }
        Ok(name.to_string())
    }

    /// Whether another computer's version of block `uid` is kept beside the one that holds.
    fn has_kept(&self, uid: Id) -> bool {
        self.kept_lines.iter().any(|l| l.uid == uid)
    }

    /// Changes block `uid` by `change`, one change of a person's on `own`; false where it was so
    /// already and no other version is kept beside it (chosen again, that one settles it).
    fn change_block(
        &mut self,
        own: Id,
        uid: Id,
        change: impl FnOnce(&mut Line) -> bool,
    ) -> Result<bool, LineError> {
        let kept = self.has_kept(uid);
        let line = self.lines.iter_mut().find(|l| l.uid == uid);
        let changed = change(line.ok_or(LineError::UnknownLine)?);
        if !changed && !kept {
            return Ok(false);
        }
        self.count_line(own, uid);
        self.settle();
        Ok(true)
    }

    /// What Dante Controller lists the block by from now on. Asks nothing: a Dante receiver keeps
    /// its subscription when the session's name changes (Task 0, T-B2).
    pub fn rename_block(
        &mut self,
        own: Id,
        uid: Id,
        name: &str,
        avoid: &Avoid<'_>,
    ) -> Result<bool, LineError> {
        self.line(uid).ok_or(LineError::UnknownLine)?;
        let name = self.free_name(Some(uid), name, avoid)?;
        self.change_block(own, uid, |l| {
            l.name != name && {
                l.name = name;
                true
            }
        })
    }

    /// The label of channel `channel` (from 1) of a block; "" takes it away.
    pub fn set_label(
        &mut self,
        own: Id,
        uid: Id,
        channel: u16,
        label: &str,
    ) -> Result<bool, LineError> {
        let line = self.line(uid).ok_or(LineError::UnknownLine)?;
        if channel == 0 || channel > line.channels {
            return Err(LineError::UnknownChannel(channel));
        }
        check_label(label)?;
        let i = usize::from(channel - 1);
        self.change_block(own, uid, |l| {
            l.labels[i] != label && {
                l.labels[i] = label.to_string();
                true
            }
        })
    }

    /// From a source's timestamp to the block's receivers' output: one of [`DELAYS_MS`].
    pub fn set_block_delay(&mut self, own: Id, uid: Id, ms: u16) -> Result<bool, LineError> {
        if !DELAYS_MS.contains(&ms) {
            return Err(LineError::BadDelay(ms));
        }
        self.change_block(own, uid, |l| {
            l.delay_ms != ms && {
                l.delay_ms = ms;
                true
            }
        })
    }

    /// The engine of the chain that sends the block where it is heard, if it has room: by `limits`,
    /// its own word, else by what the chain has of it.
    pub fn set_home(
        &mut self,
        own: Id,
        uid: Id,
        home: Id,
        limits: Option<(usize, usize)>,
    ) -> Result<bool, LineError> {
        let line = self.line(uid).ok_or(LineError::UnknownLine)?;
        let known = self.chain.computers.iter().find(|c| c.id == home);
        let at = known.ok_or(LineError::NobodyHere)?;
        if line.home != home {
            self.room_on(at, limits.unwrap_or(at.limits()), line.channels)?;
        }
        self.change_block(own, uid, |l| {
            l.home != home && {
                l.home = home;
                true
            }
        })
    }

    /// The blocks' priority from now on, top first. Those it does not name follow, by number.
    pub fn set_order(&mut self, own: Id, blocks: &[Id]) -> Result<bool, LineError> {
        let mut seen = BTreeSet::new();
        if blocks
            .iter()
            .any(|b| self.line(*b).is_none() || !seen.insert(*b))
        {
            return Err(LineError::BadOrder);
        }
        if self.order.blocks == blocks && self.kept_orders.is_empty() {
            return Ok(false);
        }
        self.order.blocks = blocks.to_vec();
        self.count_order(own);
        Ok(true)
    }

    /// A person pressed Rebalance: one change of the order.
    pub fn rebalance(&mut self, own: Id) -> bool {
        self.count_rebalance(own, None);
        true
    }

    /// As [`Document::set_order`], and `block` takes over at once from what it needs the place of:
    /// one change.
    pub fn set_order_over(&mut self, own: Id, blocks: &[Id], block: Id) -> Result<(), LineError> {
        if self.line(block).is_none() {
            return Err(LineError::BadOrder);
        }
        let mut new = self.clone();
        new.set_order(own, blocks)?;
        // One change, not two: counted from what was.
        self.order.blocks = new.order.blocks;
        self.count_rebalance(own, Some(block));
        Ok(())
    }

    fn count_rebalance(&mut self, own: Id, scope: Option<Id>) {
        self.order.rebalance = (self.order.rebalance + 1).min(MAX_COUNT);
        self.order.scope = scope;
        self.count_order(own);
    }

    /// `to` is the home of every block it can carry from now on, those it is the home of already
    /// first, then the others, top first, as long as it has room (and `can` says so); and the blocks
    /// are rebalanced. It comes last into the chain where it is not in it. The blocks that changed
    /// their home.
    pub fn take_over(
        &mut self,
        own: Id,
        to: &Computer,
        can: &dyn Fn(&Line) -> bool,
    ) -> Result<Vec<Id>, LineError> {
        if !self.is_carried_by(to.id) {
            let mut chain = self.chain.computers.clone();
            chain.push(to.clone());
            self.set_chain(own, chain)?;
        }
        let (blocks, channels) = to.limits();
        let mut has = self.blocks_on(to.id);
        let mut moved = Vec::new();
        for uid in self.block_order() {
            let Some(l) = self.lines.iter_mut().find(|l| l.uid == uid) else {
                continue;
            };
            let wide = usize::from(l.channels);
            let room = has.0 < blocks && has.1 + wide <= channels;
            if l.home == to.id || !room || !can(l) {
                continue;
            }
            has = (has.0 + 1, has.1 + wide);
            l.home = to.id;
            moved.push(uid);
        }
        for uid in &moved {
            self.count_line(own, *uid);
        }
        self.count_rebalance(own, None);
        Ok(moved)
    }

    /// Every block once, top first: those the order names that are here, then the others by
    /// number and `uid`.
    pub fn block_order(&self) -> Vec<Id> {
        let mut out: Vec<Id> = Vec::with_capacity(self.lines.len());
        for uid in &self.order.blocks {
            if self.line(*uid).is_some() && !out.contains(uid) {
                out.push(*uid);
            }
        }
        let named: BTreeSet<Id> = out.iter().copied().collect();
        let rest = self.lines.iter().filter(|l| !named.contains(&l.uid));
        out.extend(rest.map(|l| l.uid));
        out
    }

    fn count_order(&mut self, own: Id) {
        let versions = || std::iter::once(&self.order).chain(&self.kept_orders);
        let mut changes = joined(versions().map(|o| &o.changes));
        count(&mut changes, own);
        let past = Past::after(versions().map(|o| &o.past));
        self.kept_orders.clear();
        (self.order.changes, self.order.by, self.order.past) = (changes, own, past);
        self.order.mark();
        self.settle();
    }

    pub fn remove_line(&mut self, uid: Id) -> Result<Line, LineError> {
        let i = self.lines.iter().position(|l| l.uid == uid);
        let line = self.lines.remove(i.ok_or(LineError::UnknownLine)?);
        self.gone.push(uid);
        self.settle();
        Ok(line)
    }

    /// What channel `channel` of a line carries from now on. The source it has already, given
    /// again, is a person's word that the unit found for it now is the right one: what was known
    /// of its unit is forgotten. One picked by its own description is known by that from here on, before
    /// it is heard; where that is another device than the one of its name before, so for every channel
    /// that carries it (whoever calls sees to it that nobody is surprised by that).
    /// False when nothing changed.
    pub fn set_route(
        &mut self,
        own: Id,
        uid: Id,
        channel: u16,
        source: Option<Source>,
        most: usize,
    ) -> Result<bool, LineError> {
        let line = self.line(uid).ok_or(LineError::UnknownLine)?;
        if channel == 0 || channel > line.channels {
            return Err(LineError::UnknownChannel(channel));
        }
        if source.is_none() && line.route(channel).is_none() {
            return Ok(false);
        }
        let mut route = None;
        let mut forgot = BTreeSet::new();
        if let Some(s) = source {
            if s.stream.is_empty() || check_text("stream", &s.stream).is_err() {
                return Err(LineError::BadText("stream's name"));
            }
            if s.from == 0 || s.from > MAX_ROUTE_CHANNEL {
                return Err(LineError::UnknownChannel(s.from));
            }
            if check_sdp(s.sdp.as_deref()).is_err() {
                return Err(LineError::BadText("stream's description"));
            }
            let keywords = s.sdp.as_deref().and_then(keywords_of);
            if is_block(&s.stream, keywords.as_deref()) || self.is_a_line(s.sdp.as_deref()) {
                return Err(LineError::Loop);
            }
            // The place the old source leaves is free.
            let others = self
                .lines
                .iter()
                .flat_map(|l| l.routes.iter().map(move |r| (l.uid, r)));
            let others = others.filter(|(u, r)| (*u, r.channel) != (uid, channel));
            let others: BTreeSet<&str> = others.map(|(_, r)| r.stream.as_str()).collect();
            if !others.contains(s.stream.as_str()) && others.len() >= most {
                return Err(LineError::TooManySources { of: most });
            }
            let (unit, sdp) = self.known_of(&s.stream);
            let same = |r: &Route| (&r.stream, r.from) == (&s.stream, s.from);
            let picked = session_of(s.sdp.as_deref());
            let was = self.known_session(&s.stream);
            let other = was.zip(picked).is_some_and(|(a, b)| a != b);
            let again = line.route(channel).is_some_and(same);
            let its = unit.as_deref().and_then(Unit::parse);
            // Back to the one accepted, after a spare: all that is known of it stays.
            let back = picked.is_some() && its.and_then(|u| u.session) == picked;
            let unit = match (other, again) {
                (true, _) if !back => picked.map(unit_picked),
                (false, true) => None,
                _ => unit.or_else(|| picked.map(unit_picked)),
            };
            // One source, received once: what is known of it is known for every channel.
            for l in self.lines.iter_mut().filter(|_| again || other) {
                for r in l.routes.iter_mut().filter(|r| r.stream == s.stream) {
                    if r.unit.is_some() && r.unit != unit && l.uid != uid {
                        forgot.insert(l.uid);
                    }
                    r.unit.clone_from(&unit);
                    if s.sdp.is_some() {
                        r.sdp.clone_from(&s.sdp);
                    }
                }
            }
            route = Some(Route {
                channel,
                from: s.from,
                unit,
                sdp: s.sdp.or(sdp),
                stream: s.stream,
            });
        }
        let i = self.lines.iter().position(|l| l.uid == uid);
        let line = &mut self.lines[i.ok_or(LineError::UnknownLine)?];
        // One of before the word was kept: it stays as it was, whatever is routed from here on. A
        // block has no receiver to set up.
        if !line.receiver.is_none() {
            line.set_up = Some(line.is_set_up());
        }
        line.routes.retain(|r| r.channel != channel);
        line.routes.extend(route);
        line.routes.sort_by_key(|r| r.channel);
        self.count_line(own, uid);
        // The word holds for the source on every line: else another computer's copy, which still
        // knows the old unit, would count as the same.
        for uid in forgot {
            self.go_on(own, uid);
        }
        self.settle();
        Ok(true)
    }

    /// A person says that the line's receiver is set up in Dante Controller, or that it is not. False
    /// when that was said already.
    pub fn say_set_up(&mut self, own: Id, uid: Id, set_up: bool) -> Result<bool, LineError> {
        let line = self.lines.iter_mut().find(|l| l.uid == uid);
        let line = line.ok_or(LineError::UnknownLine)?;
        if line.set_up == Some(set_up) {
            return Ok(false);
        }
        line.set_up = Some(set_up);
        self.count_line(own, uid);
        self.settle();
        Ok(true)
    }

    /// A person says that `device` is the line's receiver from here on. It has none of the settings of
    /// the one before.
    pub fn accept_receiver(
        &mut self,
        own: Id,
        uid: Id,
        device: Id,
        model: &str,
        unix_ms: u64,
    ) -> Result<(), LineError> {
        if device.is_none() {
            return Err(LineError::NoIdentity);
        }
        let other = |l: &&Line| l.uid != uid && l.receiver.device == device;
        if let Some(l) = self.lines.iter().find(other) {
            return Err(LineError::Paired(l.number));
        }
        let line = self.lines.iter_mut().find(|l| l.uid == uid);
        let line = line.ok_or(LineError::UnknownLine)?;
        line.set_up = Some(false);
        let r = &mut line.receiver;
        (r.device, r.paired_unix_ms) = (device, unix_ms);
        r.model = crate::patch::cut_text(model).to_string();
        if check_text("model", &r.model).is_err() {
            r.model.clear();
        }
        self.count_line(own, uid);
        Ok(())
    }

    /// Every block's home is `to` from now on, each one change of a person's on `own`: the one
    /// engine that carries them (a chain of one, as beta.8's was). Answers the blocks moved.
    pub fn home_all_on(&mut self, own: Id, to: Id) -> Vec<Id> {
        let away: Vec<Id> = self
            .lines
            .iter()
            .filter(|l| l.home != to)
            .map(|l| l.uid)
            .collect();
        for uid in &away {
            if let Some(l) = self.lines.iter_mut().find(|l| l.uid == *uid) {
                l.home = to;
            }
            self.count_line(own, *uid);
        }
        if !away.is_empty() {
            self.settle();
        }
        away
    }

    /// The engines of the chain, first to last, up to [`MAX_CHAIN`], each with its rank. Refused,
    /// before anything changes, where it leaves out the home of a block, or the only engine that can
    /// carry one (by its limits), naming the blocks.
    pub fn set_chain(&mut self, own: Id, computers: Vec<Computer>) -> Result<bool, LineError> {
        if check_computers(&computers).is_err() {
            return Err(LineError::BadChain);
        }
        let stays = |id: Id| computers.iter().any(|c| c.id == id);
        let names = |of: &dyn Fn(&Line) -> bool| -> Vec<String> {
            let all = self.block_order().into_iter().filter_map(|b| self.line(b));
            all.filter(|l| of(l)).map(|l| l.name.clone()).collect()
        };
        let was_home = |l: &Line| self.is_carried_by(l.home) && !stays(l.home);
        let homes = names(&was_home);
        if !homes.is_empty() {
            return Err(LineError::HomeOfBlocks(homes));
        }
        let carries = |c: &Computer, l: &Line| {
            let (blocks, channels) = c.limits();
            blocks >= 1 && channels >= usize::from(l.channels)
        };
        let only = |l: &Line| {
            let now = self.chain.computers.iter().any(|c| carries(c, l));
            now && !computers.iter().any(|c| carries(c, l))
        };
        let only = names(&only);
        if !only.is_empty() {
            return Err(LineError::OnlyCarrier(only));
        }
        if self.chain.computers == computers && self.kept_chains.is_empty() {
            return Ok(false);
        }
        self.chain.computers = computers;
        self.count_chain(own);
        Ok(true)
    }

    /// The unit and the description of the source of this name, as far as any of its routes has
    /// them.
    pub fn known_of(&self, stream: &str) -> (Option<String>, Option<String>) {
        let its = || {
            let routes = self.lines.iter().flat_map(|l| &l.routes);
            routes.filter(|r| r.stream == stream)
        };
        (
            its().find_map(|r| r.unit.clone()),
            its().find_map(|r| r.sdp.clone()),
        )
    }

    /// The session that the source of this name was last known by: as it was described, else that of
    /// its unit (a description is not passed on to another computer).
    pub fn known_session(&self, stream: &str) -> Option<Session> {
        let (unit, sdp) = self.known_of(stream);
        let unit = || unit.as_deref().and_then(Unit::parse)?.session;
        session_of(sdp.as_deref()).or_else(unit)
    }

    /// Takes what an engine learned of the source of this name. True when something changed; no
    /// change of a person's is counted. `unit`: empty, nothing is known of it any more.
    pub fn learn_source(&mut self, stream: &str, unit: Option<&str>, sdp: Option<&str>) -> bool {
        let unit = unit.filter(|u| check_text("unit", u).is_ok());
        let unit = unit.map(|u| Some(u.to_string()).filter(|u| !u.is_empty()));
        let sdp = sdp.filter(|s| check_sdp(Some(s)).is_ok());
        let mut changed = false;
        let routes = self.lines.iter_mut().flat_map(|l| &mut l.routes);
        for r in routes.filter(|r| r.stream == stream) {
            if let Some(unit) = unit.as_ref().filter(|u| **u != r.unit) {
                (r.unit, changed) = (unit.clone(), true);
            }
            if let Some(sdp) = sdp.filter(|s| Some(*s) != r.sdp.as_deref()) {
                (r.sdp, changed) = (Some(sdp.to_string()), true);
            }
        }
        changed
    }

    /// The receiver, the same device, has another name now (learned).
    pub fn learn_receiver(&mut self, uid: Id, name: &str) -> bool {
        let line = self.lines.iter_mut().find(|l| l.uid == uid);
        let ok = !name.is_empty() && check_text("name", name).is_ok();
        match line.filter(|l| ok && l.receiver.name != name) {
            Some(l) => {
                l.receiver.name = name.to_string();
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
