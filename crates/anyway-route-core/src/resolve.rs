// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The resolver: from what discovery reports (a stream appeared, changed, went), what the audio
//! side observed and the passing of time, what each subscription should do and what state it is
//! in. Pure: no I/O, no threads, no clock but the `now_ms` each call is given.
//!
//! Each numbered rule of the design is marked `Rule N` where it is applied. Rules added after
//! the design are stated here, where their tests look for them:
//!
//! - **Rule 8, channels that are gone.** Of a stream that has not all the channels its map uses, those
//!   it has play, and `State::not_sent` names the others; with none left it is a format mismatch.
//! - **Rule 7, moving while missing.** A missing streak runs from the moment a subscription first
//!   falls silent after audio (or after a join that brought none) until it has audio again; it
//!   also ends when the subscription is left for any other reason (disabled, no device, no
//!   outputs, a conflict, a format mismatch) or removed, or renamed. Within one streak, every
//!   change of the session's address, whatever rule asks for it, waits until
//!   [`REJOIN_MISSING_MS`] have passed since the session last left that address; the first move
//!   to an address is made at once, and so is the first return to the address the streak began
//!   at (where audio was last heard), so a sender back after a gap beside a silent rival is
//!   played again about 2 s after the rival was found silent, not 30 s. A move is remembered (the patch's description changed) only
//!   once packets arrive at the new address; until then the stored description stays what it
//!   was (a change of identity or name found with the move is stored at once, with the old
//!   description), and wherever the rules ask for the stored description (rule 6, and which
//!   source stands for a stream) the description it moved to stands in for it, so a session
//!   that has just moved stays where it is until it falls silent there. While a move waits, its
//!   own announcement (the same key) moving to a new address is followed there at once; if its
//!   description is announced nowhere any more and its key is gone, the pending move is dropped
//!   and the stored description decides, as if the move had not been made (a return to the
//!   stored address waits as any other move does; a missing session is evaluated on every
//!   tick, so it ends joined once the wait is over). "moved to" is said at most once per
//!   address per streak, and "back to" for the first return; going back to an address already
//!   moved to in the streak keeps the state Missing and says once that the addresses are tried
//!   in turn. So two silent announcers of one name are tried in turn, after the first move and
//!   the first return, at most once every 30 s, and nothing is written to the patch until one
//!   of them sends.
//! - **Rule 17, a sender restarted under a new session id.** Paradiso's SAP directory reports a
//!   session once, and again only for a new version; it does not pass on repeats. Among the SAP
//!   sources of one announcer (the key's host) and one stream name, the one whose key was first
//!   sighted last (a new version of a known key changes nothing) replaces each older one when
//!   that is safe: the older one is at the same address and port
//!   (the new description stands there, and rule 2 restarts the session for a new format), or no
//!   enabled subscription holds it: joined to it, or with it as its stored description (or the
//!   one a pending move went to), while it is Found or Receiving. So a subscription just joined,
//!   or waiting for PTP, or receiving, keeps its source; once it is Missing, or in any other
//!   state (disabled, no outputs, no device, conflict, format mismatch), it holds nothing and the
//!   older one is replaced. A session that followed a replaced source follows the newest. When
//!   a subscription is receiving from the older one and the newer is at another address, both
//!   are kept and rule 6 applies (conflict flag, audio kept); once that
//!   subscription falls silent, the older one is replaced then, and the ordinary rule 7 move
//!   follows the newer (within rule 7's 30 s limit). Sources from different announcers, and
//!   RAVENNA sources, are never replaced so. Which one stands in front is not remembered: it is
//!   drawn anew from all that are announced at every change (`Resolver::derive`), so when the
//!   session in front goes, or gets another name, the one behind it counts again. A new version
//!   of a session keeps its rank for as long as it keeps its name. So one packet with a forged
//!   origin hides the real announcement only while the forged one lasts (300 s after its last
//!   packet), not until the real one changes.
//! - **Rule 18, resyncing.** While a subscription is receiving, the playout's jumps (the
//!   session's resync count, in each report) are counted over the last
//!   [`RESYNCING_WINDOW_MS`], sampled once a second: [`RESYNCING_JUMPS`] or more set the flag
//!   `resyncing`, said `resyncing: N resyncs in the last 10 s`; only a window with no jump
//!   clears it, said `no longer resyncing: no resyncs in the last 10 s`, so a playout that jumps
//!   every few seconds stays flagged. The window is 10 to 11 s, as sampled. Leaving Receiving
//!   clears it with no line of its own (the new state's line is said), and the count starts
//!   again. A new player's count (each report says which player counted) is counted from 0, on
//!   top of the old player's jumps, which stay in the window; a report with no player leaves the
//!   count as it was. Every packet may arrive while it is set: the
//!   fine state stays Receiving.
//! - **Rule 14, a second path.** A subscription with two paths is joined on both, as one stream
//!   sent twice (SMPTE ST 2022-7). The first path is the stream the rules above find. The second
//!   is the second section for the same stream in the announcement the first follows (an
//!   `a=group:DUP` description), when it has one: so a sender that moves or redescribes its
//!   second path is followed, and a new version that changes only its second section joins
//!   again. Else it is the stored second path's address (destination, port, ttl, source) with
//!   the rest of the first path's description, so the two always agree in format; its name is
//!   not looked at, so a rename keeps it. A second path with no description that can be read
//!   is not joined (the flag "second path not played" is up and the first is joined alone). An
//!   announced second path is stored (RememberSecond) once it brings the stream, as a move of
//!   the first is. A second path added, changed or removed while joined is taken by joining
//!   again. When the runner cannot take both, it says why, the flag is up, and the session runs
//!   on one path while the runner tries both again. While both are played, a path that brings
//!   nothing for [`PATH_DOWN_MS`] while the other brings the stream is said to be down (with the
//!   reason when what it brings disagrees with the other path), and back as soon as it brings
//!   it again; when neither brings it the stream is missing (rule 9), and the paths' flags are
//!   left as they were.
//! - **Rule 19, an address a controller set.** NMOS IS-05 connects to an address, where the rules
//!   above follow a name. So an address given that way (`upsert_set`: the first path's group,
//!   port and source filter, the second path's) stands against an announcement of the name that
//!   says another: only a source at that group and port is followed, and an announced second
//!   path elsewhere is not taken. It stands until the stream is announced at that group and port
//!   (from then on the sender is followed as ever, also when it moves), or until the address is
//!   changed another way. The filter given stands apart from it, in the same way, until one like
//!   it is announced. Neither is kept in the patch file: after a restart the name is followed
//!   again.
//! - **A changed source filter in an announcement** joins nothing again while its path plays or
//!   waits for its first packets: the session keeps the filter it has. A stream that is missing
//!   is joined with the new one, once in [`MISSING_AFTER_MS`] at most, so that it has the time to
//!   come up whatever is announced. While one path of two plays, a path that is down is not
//!   joined for a filter: a session opened anew is a click in what plays. Its sender is known
//!   already, or rule 21's look hears a new one send the stream there, and joins it then.
//! - **Rule 20, never another device's stream.** A subscription never plays a device that
//!   announces another name. While its own name is not announced at the address it is joined to
//!   (or has stored) and another name is, it leaves at once, at that announcement, and stays
//!   silent (Missing, with `State::taken` naming the other). A sender confirmed as its own while
//!   its name was announced there, that has sent since with no gap of [`MISSING_AFTER_MS`], plays
//!   on (`State::shared` names the other), unless the other name is tied to it: the other
//!   announcement gives its address, or is of the origin and session its own was (a unit renamed in
//!   place), or of its origin while that one announces its name no more. Of two names one
//!   host gives one address, by SAP or in its listings, the one first sighted last stands (as rule 17 does within a
//!   name): the unit was renamed; and while the older has not timed out (300 s), a sender that
//!   comes more than [`RENAMED_MS`] after the newer's announcement (or a person's word) is not
//!   taken for it, since either may send. Two names are one stream when both were announced there at once from one
//!   origin with one session, one by SAP and the other by RAVENNA. A unit that is renamed is not
//!   followed under its new name; `State::renamed` says when a person may point the subscription
//!   at that.
//! - **Rule 21, who sends.** A session on a multicast group takes the packets of one sender per
//!   path, by source address: what any other sends there is silence from its first packet. So a
//!   join listens first (`Action::Join::listen`): the runner reports who sends in windows of
//!   [`LISTEN_MS`], and the table in `who` decides, here alone. A second path that is closed or down
//!   while the first plays is looked at once a second, and joined over the session that runs once
//!   its sender is known. While the second plays alone, by a sender that no announcement gives and of
//!   which nothing is known, the sender of the only announcement of the name on the first path is
//!   played as soon as it sends something else there. The unit it is known by plays on, and so does
//!   one that a person accepted while it played there, with alert 24 up at once. Where another has
//!   taken the place of the unit known and is gone again, that one is played on the path it still
//!   sends on. A session that falls silent stays with its senders for as long as the
//!   table would take them again, and is listened beside. A sender that an announcement of its
//!   name gives, or that a person routed,
//!   is kept in the patch ([`Unit::by`]); one that has only played for long is not. An entry is
//!   played by its address alone (bare), and not moved from there, when the patch says so
//!   ([`Follow`]): for good, or until it is announced as its SDP says; or, when the patch says
//!   nothing, until its name is announced. A unicast stream takes any sender: only one
//!   socket gets its packets, so nothing can listen.
//! - **Rule 22, another unit.** While it receives, the unit it plays is weighed against the one it
//!   is known by ([`Unit::like`]): another, or one that cannot be told, is played (a spare takes
//!   over by name) and flagged `unit_replaced`, until a person points the subscription at its
//!   stream again ([`Resolver::accept`]) or the unit turns out to be, or is again, the known one.
//!   At the address the known device had, after a silence, the old announcement and DNS-SD's word
//!   from before it say nothing of who sends now: it plays, and is flagged at once, unless it is
//!   the same start of the same sender (its RTP counts went on) or DNS-SD has found the device
//!   there since (`Sub::is_stand_in`); and once DNS-SD finds only another device there, it is
//!   not played ([`Stranger::Another`]). That is kept in the patch: an engine started again goes on
//!   refusing it until DNS-SD finds the device there, or nobody within [`REFUSED_WAITS_MS`]. After any
//!   other start the sender at the known address plays at once, and is left when DNS-SD has found only
//!   another device there for [`ANOTHER_STANDS_MS`].
//!   One that plays in doubt (rule 21) is flagged too, for as long as it plays, and nothing of it
//!   is kept. A person's word is for what plays when it is given, or, given in a silence, for who
//!   plays next.

//! - **Rule 23, a newer version of the same session.** One host may give a session in two ways, by
//!   SAP and in its RAVENNA listing, and a listing's description is read once, when it is listed.
//!   So of the descriptions one host gives of one stream (the origin and the session id of its
//!   `o=` line, and its name or its address) one stands, the others stand behind it, and a session
//!   that followed one of those follows it: a change of what the packets hold is taken from the
//!   first that tells it. What SAP says since the listing was read stands, also with a lower
//!   version (a sender that started again and counts anew) or the same one; else the higher
//!   version does. A version another host gives counts for nothing here (rule 25).
//! - **Rule 24, a device whose address changed.** Its old announcement stands for up to 300 s, and
//!   a source filter in it lets nobody else be played. So of the announcements of the name at one
//!   group, one that gives another sender is taken before the stored one when that sender is the
//!   device: DNS-SD finds the device ID the unit is known by at that address, and not at the
//!   stored one any more (`Sub::moved_to`). The name, the session and the group being the same
//!   tell nothing, as anybody can say them: then it is silent, says who sends
//!   ([`Stranger::Moved`]), and a person who routes it again means that one. When the old
//!   announcement has timed out, rules 21 and 22 decide as for any device of the name. Nobody at
//!   an address the device has left is played, whatever name it announces ([`Stranger::Left`]),
//!   and what plays from there is left at once. It has left it when DNS-SD finds it only elsewhere
//!   and one thing more: its stream has been announced from there since (not from an address that
//!   DNS-SD has named together with the old one: it has two then, and losing one is no move), or was played from there,
//!   or DNS-SD finds another device at the old address. DNS-SD alone does not say it: it may name
//!   the device's other card, or a copy of its ID, and a device that never moved is not to be cut.
//!   So one that takes over address, name and group within 2 s, while the device announces nothing
//!   from its new address (it does not send beside another at its group), plays on.
//!   Where such a one comes under another session than the device's, that is said, and no more
//!   ([`State::elsewhere`]): the device itself, with two addresses, may have started again. A
//!   person says which it is. An address left is the device's again when DNS-SD finds it there, when
//!   its own session is announced anew from there while nothing plays, or when a person says so.
//!   After a restart of the engine the addresses left before the last one are not known.
//! - **Rule 25, announced by another.** A SAP packet may come from another address than the origin it
//!   names: a gateway or a controller that speaks for a device that cannot, the second address of
//!   the device itself, or somebody in its name. Such an announcement never stands for the
//!   origin's own: it moves, silences and takes the address of nothing. A subscription goes by one
//!   only while no stream's own host announces its name, nor that very origin another name for the
//!   address; and only if it is the one it went by already, or gives the stored stream as it is
//!   stored, or nothing is stored yet, or the packets are not as the stored one says (rule 8) and it
//!   gives the same origin and address; who sent it is said, and what is not followed too
//!   (`Resolver::admit`). Another name announced so at an address only keeps a
//!   sender that nothing tells from being played there. (That the addresses agree is no proof: they
//!   can be forged on the same network.)
//! - **Rule 26, after a start.** An engine just started hears the devices one after the other, in any
//!   order. So the stream its patch gives has [`MISSING_AFTER_MS`] to be heard there before a namesake
//!   at another address is followed, as every silence has; only its own announcement from a new
//!   address is followed at once. Of several namesakes the one heard first is played. Who plays then
//!   is a guess, flagged by rule 22, for [`GUESS_MS`] from the start: the other may take longer to
//!   start. For so long the runner listens at that one's address beside what plays
//!   ([`Action::Beside`]), and once its own device has sent there for [`BACK_AFTER_MS`] the
//!   subscription goes back to it: known by DNS-SD or an announcement of the name, or by its address
//!   alone if it has no device ID. So nothing is left for an address where nobody sends, nor for a
//!   format that its map cannot play. After that, or once the device has been heard, the ordinary
//!   rule holds: who plays, plays on until a person picks again.
//! - **Rule 27, received for a Dante output block.** A subscription the core holds for the Dante
//!   output blocks
//!   (in a resolver of their own, `Resolver::for_lines`) is received though no output uses it and with
//!   no sound device: an empty map and an absent device do not stop its join. A line needs its source
//!   timed by PTP, so one that names a PTP clock and is timed by its own is joined again for it: after
//!   [`RETRY_MS`] where it named none when it was joined, after [`REJOIN_MISSING_MS`] where the lock
//!   was missing or too noisy then, and every [`LINE_CLOCK_AGAIN_MS`] where its timestamps did not keep
//!   to the clock it names. Every other rule holds as it is: what may be played may be sent on, and
//!   nothing else. "Receiving" then says that its audio came to a line. Rule 26 counts from when a
//!   source is first held for a line, as a start of the engine adds them all.
//! - **Rule 29, a stand-in accepted.** Whom a person was asked about and said to be right, by pointing
//!   the subscription at its stream again, plays before the one that is announced, also after a gap
//!   and a start of the engine (`accepted` in the unit the patch keeps). While it is silent for
//!   [`MISSING_AFTER_MS`] the announced one plays, flagged by rule 22, and plays on when it is back.
//!   Whichever plays, the other one heard beside it is said ([`State::beside`]), and a person may
//!   change over. The word ends when they do, when the subscription is routed to another stream, and
//!   when its stream moves to another address.
//! - **Rule 28, two unicast paths.** They take any sender (rule 21), and whoever brings the stream first
//!   is the one. While that one is silent, another that sends there is not played, also when the
//!   subscription is joined again: it is said who sends ([`Stranger::NotIts`]), and a person who routes
//!   it again plays that one. If it is the device itself, at another address, its own announcements give that
//!   address, and once no older one gives another it is joined again at once. On one path of two it is said to be there ([`PathState::Another`]).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::Ipv4Addr;
use std::sync::Arc;

use anyway_stream_proto::sdp::{RefClock, Sdp, StreamInfo};

use crate::dante::document::{is_block, name_key};
use crate::entry;
use crate::line::{self, Area, Level, Line};
use crate::network::Devices;
use crate::patch::{Follow, MapEntry, Subscription, MAX_CHANNELS};
use crate::unit::{By, Last, Likeness, Unit, MOST_AGAINST};

mod who;
pub(crate) use who::{
    line as on_line, LineGroup, OnLine, Sound, Stands, LINE_ALONE_MS, LINE_COVERS_MS,
    LINE_SETTLE_MS,
};
use who::{Group, Other, Who};
pub use who::{Heard, LineHeard, LINE_WATCH_MS, LISTEN_MS, NEWCOMER_MS};

/// Rules 1 and 9: what a subscription with no description says while no stream of its name is
/// announced. It is missing, and keeps looking for as long as it is enabled: every sighting is
/// weighed against it as it comes, however late (a SAP sender that started long before repeats
/// about every 30 s; a RAVENNA listing is found as soon as it is asked for).
pub const NOT_ANNOUNCED: &str = "missing: not announced yet; still looking";

/// Rule 8: what a subscription says whose packets come and are not as its description says.
pub const MISREAD: &str =
    "format mismatch: its packets are not as its description says; asking for a new one";
/// Rule 8: that long before it is said: a new description often comes at once.
pub const MISREAD_MS: u64 = 500;

/// Rule 9: this long without a packet is "missing".
pub const MISSING_AFTER_MS: u64 = 2_000;
/// Rule 1: how long a session last timed by PTP waits for a lock at start.
pub const PTP_WAIT_MS: u64 = 5_000;
/// Rule 11: how often a failed session is joined again.
pub const RETRY_MS: u64 = 5_000;
/// Rule 8: the only sample rate the engine plays.
pub const ENGINE_RATE: u32 = 48_000;
/// Rule 12: how long a lost PTP lock is ridden out before the stream's own clock takes over.
const HOLDOVER_MS: u64 = 60_000;
/// Rule 12: how long "clock changed" stays up after a new grandmaster.
const CLOCK_CHANGED_MS: u64 = 10_000;
/// Rule 9: how long a joined session is missing before it is left and joined again (and again
/// as often while it stays missing), for an interface that went and came back.
pub const REJOIN_MISSING_MS: u64 = 30_000;

/// Rule 27: how often a line's source that did not keep to the PTP clock it names is tried again.
pub const LINE_CLOCK_AGAIN_MS: u64 = 600_000;

/// Rule 18: the jumps of a playout, within [`RESYNCING_WINDOW_MS`], that make a subscription
/// that receives "resyncing".
pub const RESYNCING_JUMPS: u64 = 3;
/// Rule 18: the window the jumps are counted in.
pub const RESYNCING_WINDOW_MS: u64 = 10_000;
/// Rule 20: how long after its announcement the sender of a name that took another's place at one
/// announcer's address must be there to be told from the older one's, which may send again.
pub const RENAMED_MS: u64 = 3_000;
/// Rule 16: the most sources held; a new one past this is not looked at. Discovery tells each
/// announcement once: one left out here would be missing for as long as it is announced. So there is
/// room for all it can hold ([`crate::profile::Profile::heard`]).
pub const MAX_SOURCES: usize = crate::profile::Profile::Ordinary.heard();
/// Rule 14: how long one path of two brings nothing while the other brings the stream before
/// it is said to be down.
pub const PATH_DOWN_MS: u64 = 1_000;
/// Rule 21: how often the runner looks at who sends to a session's addresses.
pub const LOOK_EVERY_MS: u64 = 1_000;
/// Rule 21: a stream received this long with nothing announcing it is said to be played by its
/// address alone (discovery itself gives up on an announcement not repeated for as long).
pub const UNANNOUNCED_MS: u64 = 300_000;
/// Rule 24: how long a sender announced from another address is heard before it is said that nothing
/// tells whether it is the same device: DNS-SD finds one whose address changed 1 to 3 s after it
/// sends again (measured), and alert 3 (silence) comes 7 s after the last packet.
pub const MOVED_SAID_MS: u64 = 4_000;
/// Rule 24: how long a new session of the unit counts as new when DNS-SD then finds the device
/// elsewhere: DNS-SD may name the old address for some minutes after the device has gone.
const RENEWED_MS: u64 = 300_000;
/// Rule 22: DNS-SD's word of a device is no older than this: one that says nothing more is lost
/// after two minutes (its SRV and A records live 120 s, RFC 6762 clause 10).
pub const DNS_SD_LIVES_MS: u64 = 125_000;
/// Rule 22: how long after a silence it is waited for a look at who sends (one a second) before
/// the sender counts as one that has started since.
pub const START_SEEN_MS: u64 = 1_500;
/// Rule 22: how long after a start DNS-SD has to find only another device at a unit's address before
/// it is believed: two rounds of its questions (at 0 and 1 s), so that a lost packet is no word.
pub const ANOTHER_STANDS_MS: u64 = 3_000;
/// Rule 22: how long after a start one refused before it stays refused with no word of DNS-SD.
pub const REFUSED_WAITS_MS: u64 = 10_000;
/// Rule 26: how long after a start of the engine a namesake that plays is a guess. Big switches take
/// some minutes to start, consoles and computers one or two.
pub const GUESS_MS: u64 = 300_000;
/// Rule 26: how long the device that played before has to have sent again before it is gone back to.
pub const BACK_AFTER_MS: u64 = 2_000;
/// Rule 24: the most addresses its device has left that a subscription remembers.
const LEFT_MOST: usize = 8;
/// Rule 25: who sent it, for the key of a SAP announcement sent from another address than the
/// origin it names (`sap <host> <session id> by <sender>`); None for other keys.
pub fn announced_by_another(key: &str) -> Option<&str> {
    let of = key.strip_prefix("sap ")?;
    of.split_once(" by ").map(|(_, sender)| sender)
}

/// Rule 17: the announcer part of a SAP key ("sap <host> <session id>"), None for other keys.
fn sap_announcer(key: &str) -> Option<&str> {
    key.strip_prefix("sap ")
        .filter(|_| announced_by_another(key).is_none())?
        .rsplit_once(' ')
        .map(|(host, _)| host)
}

/// Rule 23: the host a key's announcement is of ("sap <host> <session id>", "ravenna <host>
/// <listed name>").
fn announcer(key: &str) -> Option<&str> {
    let host = key
        .strip_prefix("ravenna ")
        .and_then(|k| k.split(' ').next());
    sap_announcer(key).or(host)
}

/// A stream's address: destination and port.
type Address = (std::net::Ipv4Addr, u16);

fn address(s: &StreamInfo) -> Address {
    (s.destination, s.port)
}

/// Rule 7: one missing streak, from the last audio until audio again.
struct Streak {
    /// When the subscription last had audio (or was joined), as rule 9 counts it.
    since_ms: u64,
    /// Each address left in this streak, and when.
    left: Vec<(Address, u64)>,
    /// The address joined when the streak began, where audio was last heard.
    first: Address,
    /// The session has gone back to `first` once in this streak.
    returned: bool,
    /// The addresses "moved to" has been said for.
    moved_said: Vec<Address>,
    /// That the addresses are tried in turn has been said.
    turns_said: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fine {
    Disabled,
    Missing,
    Found,
    Receiving,
    Conflict,
    FormatMismatch,
    NoOutputDevice,
    NoOutputs,
    /// On, and not run: the engine's limit is reached (see [`crate::running`]).
    Held,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub unit_replaced: bool,
    pub renamed: bool,
    pub clock_holdover: bool,
    pub clock_changed: bool,
    pub stream_clock: bool,
    /// Rule 14: a second path is stored but not played (its description cannot be read, or
    /// the session could not take it).
    pub second_path_not_played: bool,
    /// Rule 6: another source has the name, and the stream being received is kept.
    pub name_conflict: bool,
    /// Rule 14: both paths are played and the first has brought nothing for [`PATH_DOWN_MS`]
    /// while the second brings the stream.
    pub first_path_down: bool,
    /// Rule 14: the same for the second path.
    pub second_path_down: bool,
    /// Rule 18: receiving, but the playout jumped [`RESYNCING_JUMPS`] times or more within the
    /// last [`RESYNCING_WINDOW_MS`], and has jumped within it since.
    pub resyncing: bool,
    /// Rule 8: receiving, and the stream does not have all the channels its map uses
    /// (`State::not_sent`); the others play.
    pub channels_missing: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub fine: Fine,
    pub flags: Flags,
    /// Never set here (the resolver has no wall clock); Core fills it in.
    pub last_heard_unix_ms: Option<u64>,
    pub delay_ms: Option<f32>,
    pub counters: [u64; 4],
    /// Rule 20: the name now announced at its address, when it is silent for that.
    pub taken: Option<String>,
    /// Rule 20: with `taken`: its own name is announced there too, and which of the two sends
    /// cannot be told. A person who routes it again plays what is there ([`Resolver::accept`]).
    pub untold: bool,
    /// Rule 20: with `untold`: a person who routes it again plays it, since the announcement of its
    /// name gives the sender.
    pub again: bool,
    /// Rule 20: with `taken`: that name may be its own unit's, renamed, and the only one there: a
    /// person can point the subscription at it.
    pub renamed: Option<Renamed>,
    /// Rules 19 and 21: where its name is announced, while an entry that goes by its SDP, or stands
    /// at the address a controller set, is silent and that is not its address: it is not followed
    /// there until a person says so.
    pub announced_at: Option<(Ipv4Addr, u16)>,
    /// Rule 21: who sends to its address while it is silent, and why that is not played.
    pub stranger: Option<Stranger>,
    /// Rule 20: the other name announced at the address it plays from.
    pub shared: Option<String>,
    /// Rule 22: what changed, while `flags.unit_replaced` is set.
    pub replaced: Option<Line>,
    /// Rule 24: it plays from the first address under another session than its device had there,
    /// and DNS-SD finds the device at the second: it may be another device.
    pub elsewhere: Option<(Ipv4Addr, Ipv4Addr)>,
    /// Rule 29: who plays, and who sends beside it: one of them is the one a person accepted, or
    /// the one announced. A press changes over to the second ([`Resolver::change_over`]).
    pub beside: Option<(Ipv4Addr, Ipv4Addr)>,
    /// Rule 8: the channels its map uses that the stream it receives does not have.
    pub not_sent: Vec<u16>,
}

/// Rule 20: why another name at a subscription's address may be its unit's new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renamed {
    /// Its device ID is the one the unit is known by.
    SameDevice,
    /// Its announcement is of the origin and session the unit's was.
    SameSession,
    /// Nothing says that it is not.
    Unknown,
}

/// Rule 21: who sends to a silent subscription's address and is not played.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stranger {
    /// New in the place of the one known, whom nothing tells apart yet: played once it has
    /// waited [`NEWCOMER_MS`], or at once when a person routes the subscription again.
    NotYet(Ipv4Addr),
    /// Nothing is announced where it sends, and the subscription's unit is announced, or was
    /// received, elsewhere.
    Elsewhere(Ipv4Addr),
    /// One of several, none of them told to be its own.
    Several(Ipv4Addr),
    /// Its name is announced from this new address, which sends, and nothing tells that it is the
    /// same device: a person may say (rule 24).
    Moved(Ipv4Addr),
    /// It sends from an address that the subscription's device had, and has left (rule 24).
    Left(Ipv4Addr),
    /// It sends from the address that the subscription's device had, and DNS-SD finds only another
    /// device there (rule 22).
    Another(Ipv4Addr),
    /// It sends to the two unicast addresses of the subscription, and is not the one that played from
    /// there (rule 28).
    NotIts(Ipv4Addr),
    /// Both its name and this one are announced there, and neither tells whose the sender is.
    Contested(String),
    /// Its announcer gave the address this name before, and nothing tells whose the sender is: a
    /// person may say.
    Before(String),
}

/// A stream as discovery reports it. One source per announcement: `key` names the announcement
/// (for SAP, the announcing host and the description's session id; for RAVENNA, the device and
/// the name it lists the session under), and a new sighting under a known key replaces that
/// announcer's earlier one, whatever its address. Rule 17: among SAP sources of one announcer and
/// one name, the session first sighted last replaces an older one when that is safe (at the same
/// address, or no subscription receiving from the older one). Sources of one name at one address
/// (SAP and RAVENNA sightings of one stream) are one stream.
#[derive(Clone, Debug, PartialEq)]
pub struct Sighting {
    pub stream: StreamInfo,
    pub key: String,
    /// The address the announcement was heard from.
    pub heard_from: Option<Ipv4Addr>,
    /// Rule 14: the announcement's second section for the same stream (an `a=group:DUP`
    /// description, SMPTE ST 2022-7), when it has one: the stream's second path as its sender
    /// describes it now.
    pub second: Option<StreamInfo>,
    /// Every address (group and port) the announcement's streams are sent to.
    pub addresses: Vec<(Ipv4Addr, u16)>,
    /// What its description says it is (`a=keywds`, [`crate::dante::document::keywords_of`]).
    pub keywords: Option<String>,
}

/// Why a session is timed by the stream's own clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamClockWhy {
    /// The PTP clock it names had no lock when it started.
    NoLock,
    /// The lock was too noisy to time it by (Wi-Fi, say).
    NoisyLock,
    /// It was asked for, or the stream names no PTP clock.
    Other,
}

/// What the runner observed about a subscription's session since the last report.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// A session exists.
    pub joined: bool,
    /// Since the last packet; None = none yet.
    pub packet_age_ms: Option<u64>,
    /// Audio from this feed has reached the output.
    pub playing: bool,
    /// Some(true) timed by PTP, Some(false) by the stream's clock, None = no session.
    pub ptp: Option<bool>,
    /// The PTP service this stream names is locked.
    pub ptp_locked: bool,
    /// It is locked well enough to time a stream by (its jitter is a wire's).
    pub ptp_usable: bool,
    /// Why the session is timed by the stream's clock, when it is.
    pub stream_clock_why: Option<StreamClockWhy>,
    pub grandmaster_changed: bool,
    /// Health::Failing's error, or "stopped".
    pub failed: Option<String>,
    /// There is no room for its audio: how many of its channels are used here. The runner starts
    /// it by itself once there is.
    pub no_room: Option<u16>,
    /// Part of its map waits for room; what fits plays.
    pub change_waits: bool,
    /// For how long its packets have not been what its description says (another format, or
    /// timestamps that do not fit its media clock offset): nothing of them is played.
    pub misread_ms: Option<u64>,
    /// What its received audio takes, in bytes, as Anyway Stream says; 0 with no session.
    pub audio_bytes: u64,
    pub delay_ms: Option<f32>,
    /// Lost packets, late packets, gaps played, resyncs.
    pub counters: [u64; 4],
    /// Which player the resyncs are counted by: a new number is a new player, whose count
    /// starts at 0. 0 = there is no player now, so nothing is counted.
    pub player: u64,
    /// Rule 14: what became of a second path the join asked for.
    pub second_path: SecondPath,
    /// Rule 21: the newest window of listening.
    pub look: Look,
    /// Rule 26: the newest window at the address asked for with [`Action::Beside`].
    pub beside: Option<Window>,
    /// Rule 28: on two unicast paths, nobody brings the stream but another sender than the one that
    /// has: this one, which is not played.
    pub not_its_sender: Option<Ipv4Addr>,
}

/// Rule 26: who sent to one address in a window of [`LISTEN_MS`].
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    /// Rises with each window.
    pub number: u64,
    pub heard: Vec<Heard>,
}

/// Rule 21: who sent to each multicast path in the runner's newest window of [`LISTEN_MS`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// Rises with each window; 0 before the first of a join.
    pub number: u64,
    pub paths: [Vec<Heard>; 2],
}

/// Rule 14: a session's second path, as the runner saw it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum SecondPath {
    /// None was asked for, or there is no session.
    #[default]
    None,
    /// One was asked for, and the session runs on the first path only, for this reason.
    NotPlayed(String),
    /// Both paths are received (SMPTE ST 2022-7) and played as one stream; how each is doing
    /// now (first, second).
    Played { paths: [PathState; 2] },
}

/// Rule 14: how one of two paths is doing, as the runner saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathState {
    /// It brings the stream.
    Active,
    /// It brings nothing (never heard, or not lately).
    Silent,
    /// It brings packets the merge leaves out: another stream, or copies whose bytes disagree
    /// with the other path's.
    Disagrees,
    /// Rule 28: another sender is on it, and not played.
    Another(Ipv4Addr),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Start (or restart, with a fade) a session.
    Join {
        id: u32,
        stream: StreamInfo,
        /// Rule 14: the second path's stream, to receive with the first as one (SMPTE ST
        /// 2022-7), when the subscription has a second path whose description can be read.
        second: Option<StreamInfo>,
        wait_for_ptp_ms: u64,
        stream_clock: bool,
        /// Rule 21: look at who sends there while it plays, too: who plays is not given by any
        /// announcement, and yields to one that is.
        watch: bool,
        /// Rule 21: start no session yet: report who sends to each path, until told whom to take.
        listen: bool,
        /// Rule 21: per path, the one sender to take packets from. None: the path is closed (and
        /// looked at while the other plays); on a unicast path, any.
        from: [Option<Ipv4Addr>; 2],
        /// The session that plays goes on until this one sounds, so that joining again for one
        /// path does not break the other.
        over_running: bool,
    },
    Leave {
        id: u32,
    },
    /// The subscription's map changed while it has a session: replace its feed with one from the
    /// same running session and the current map. Changes no state and says nothing.
    Refeed {
        id: u32,
    },
    /// Store in the patch. `sdp` is always the description to keep; a None field is unchanged.
    Remember {
        id: u32,
        sdp: String,
        identity: Option<String>,
        name: Option<String>,
        last_ptp: Option<bool>,
    },
    /// Rule 14: store this as the second path's description (`paths[1]`).
    RememberSecond {
        id: u32,
        sdp: String,
    },
    /// Rule 21: look at who sends beside the session that runs from now on, or no more (`watch` of
    /// its Join).
    Watch {
        id: u32,
        on: bool,
    },
    /// Rule 26: listen at this stream's address too, all the time, beside what plays; None: no more.
    /// It ends with a Leave, and goes on over a Join.
    Beside {
        id: u32,
        stream: Option<StreamInfo>,
    },
    /// Rule 21: its name has been announced: store that it is followed by it (`follow`), which
    /// the patch did not say.
    FollowName {
        id: u32,
    },
    /// The state shown changed.
    Changed {
        id: u32,
        state: State,
    },
    /// A history line.
    Say {
        id: u32,
        line: Line,
    },
}

/// One announcement on the network, with its own description.
#[derive(Clone)]
struct Announced {
    key: String,
    stream: StreamInfo,
    heard_from: Option<Ipv4Addr>,
    /// Rule 14: its description's second section for the stream (see Sighting).
    second: Option<StreamInfo>,
    addresses: Vec<Address>,
    /// When it was last sighted (a new announcement or a new version; repeats are not told).
    at_ms: u64,
    /// When it was last sighted, in sightings: a higher number is newer.
    seen: u64,
    /// When its key was first sighted, in sightings, and in time.
    born: u64,
    born_ms: u64,
    /// Rule 17: since which sighting it has had its name; a new version alone does not change it.
    named: u64,
    /// Rule 20: since which sighting it has had its name at its address.
    placed: u64,
    /// What its description says it is (`a=keywds`).
    keywords: Option<String>,
}

impl Announced {
    /// Rule 23: whose session it is: the host its key gives, and the origin and session id of its
    /// description.
    fn session(&self) -> Option<(&str, Ipv4Addr, u64)> {
        let s = &self.stream;
        announcer(&self.key).map(|host| (host, s.origin, s.session_id))
    }

    /// Whether two give the same version of a stream, at the same address in the same format.
    fn says_as(&self, other: &Announced) -> bool {
        let (a, b) = (&self.stream, &other.stream);
        a.session_version == b.session_version && same_address(a, b) && same_format(a, b)
    }
}

/// An announcement that no other stands in front of (rules 17 and 20), as `Resolver::derive`
/// draws it from all that are held.
#[derive(Clone)]
struct Source {
    says: Arc<Announced>,
    /// Rule 20: another name the same announcer gave the same address before (the newest of
    /// `behind`): which of the two sends there cannot be told after a silence.
    over: Option<String>,
    /// Those it stands in front of. Discovery does not tell when one of their units sends
    /// again, so their names still count at their addresses.
    behind: Vec<Source>,
}

impl std::ops::Deref for Source {
    type Target = Announced;
    fn deref(&self) -> &Announced {
        &self.says
    }
}

/// The session the runner holds for a subscription.
struct Joined {
    stream: StreamInfo,
    /// Rule 14: the second section of the announcement it follows, when it has one.
    announced_second: Option<StreamInfo>,
    /// Rule 14: the second path joined with it, if any.
    second: Option<StreamInfo>,
    /// The announcement it follows; None when joined from the stored description alone.
    key: Option<String>,
    /// When it was (re)started.
    at_ms: u64,
    last_packet_ms: Option<u64>,
    /// Rule 9: since when it has been missing (its last packet, or its join).
    missing_since_ms: u64,
    /// Rule 11: when to join again while failing.
    retry_at_ms: Option<u64>,
    /// Rule 12: since when the PTP clock it is timed by has been unlocked.
    unlocked_since_ms: Option<u64>,
    /// Rule 9: when to leave and join again while missing.
    rejoin_at_ms: Option<u64>,
    /// Rule 7: the description to remember once packets arrive here (it moved here).
    pending: Option<(String, StreamInfo)>,
    /// Rule 21: it only listens; else per path, whose packets it takes.
    listening: bool,
    from: [Option<Ipv4Addr>; 2],
    /// Rule 21: the runner was told to look beside it.
    watch: bool,
    /// Rule 26: where the runner was told to listen beside it.
    beside: Option<Address>,
    /// Rule 21: the last window taken in.
    look: u64,
    /// Rule 21: since when the session has these senders and could have brought their audio.
    from_ms: u64,
    /// Rule 27: it was (re)started on the stream's own clock: it named no PTP clock, or that had
    /// lost its lock.
    own_clock: bool,
}

/// Whether a stream names a PTP clock.
pub(crate) fn names_ptp(stream: &StreamInfo) -> bool {
    matches!(
        stream.ref_clock,
        RefClock::Ptp { .. } | RefClock::PtpTraceable
    )
}

/// Rule 21: a sender played that no announcement of the name gave.
#[derive(Clone, Copy, Debug)]
struct Doubt {
    since_ms: u64,
    /// It yields to its own announced elsewhere.
    weak: bool,
    /// Why it is weak: it took the place of the one known; else nothing was announced.
    newcomer: bool,
}

/// Rule 22: a silence of a unit known by its device ID, until it is proven that this one sends
/// again.
#[derive(Clone, Copy, Debug)]
struct Silence {
    /// Its last packet before.
    since_ms: u64,
    /// When packets came again from its address.
    back_ms: Option<u64>,
    /// DNS-SD has not found the device there at some time since: found there, it is a new word.
    lost: bool,
    /// Whether what sends now has started since, once a look has told.
    started: Option<bool>,
}

/// Rule 22: an engine just started, of a unit known by its device ID: who sends from its address may
/// be another one by now, and DNS-SD has not said yet who is there.
#[derive(Clone, Copy, Debug)]
struct Begun {
    since_ms: u64,
    /// Since when DNS-SD finds only another device there.
    other_ms: Option<u64>,
}

/// Rule 26: the stream the patch gave when the engine started, until its device has been heard, or a
/// person says otherwise, or [`GUESS_MS`] have passed.
struct Before {
    since_ms: u64,
    stream: StreamInfo,
    second: Option<StreamInfo>,
    /// Who sent it.
    from: Ipv4Addr,
    /// What that one was announced as. (The description may be another's at the same address.)
    session: Option<(Ipv4Addr, u64)>,
    /// That is the unit it is known by.
    is_unit: bool,
    /// Another device was found at its address: only DNS-SD can say that it is back.
    refused: bool,
    /// It has the time that every silence has to be heard before a namesake is followed.
    waits: bool,
    /// Heard beside a namesake: the window, since when, and when last.
    heard: (u64, Option<(u64, u64)>),
    /// When it was last gone back to.
    back_ms: Option<u64>,
}

/// Per subscription: the stored facts, the current state and its timers.
struct Sub {
    id: u32,
    name: String,
    /// Rule 22: the unit it is known by, as the patch keeps it; None until it is first
    /// received while announced.
    unit: Option<Unit>,
    /// Rule 21: per path, the address its audio comes from, and where it is sent to.
    known: [Option<(Address, Ipv4Addr)>; 2],
    /// Which of these are confirmed as its own, by an announcement or a description that gives
    /// the sender or by a person. The others only played last: a new one waits in their place,
    /// and nothing of them is kept in the patch.
    certain: [bool; 2],
    /// Rule 22: the sender that alert 24 was up for, until it is confirmed or forgotten.
    strange: Option<Ipv4Addr>,
    /// Rule 20: per path, the sender it plays, confirmed as its own while its name was announced
    /// there, and the origin and session of that announcement; gone with its first gap.
    confirmed: [Option<(Ipv4Addr, (Ipv4Addr, u64))>; 2],
    /// Rule 20: with a sender that no announcement gives, the origins and sessions of all that
    /// have announced its name there since it plays: any of them may be its own.
    under: Vec<(Ipv4Addr, u64)>,
    /// The sender that is; until its first gap of 2 s.
    under_of: Option<Ipv4Addr>,
    /// Rule 22: a person routed it while it played: what plays is its own, unless another name is
    /// there.
    vouched: bool,
    /// Its unit has changed and is not written yet.
    unwritten: bool,
    /// Rule 22: `flags.unit_replaced` says that what plays is not confirmed as its own. It holds
    /// while that plays.
    unconfirmed: bool,
    /// Rule 21: who is heard alone while nobody is played, since when, and when last.
    newcomer: Option<(Ipv4Addr, u64, u64)>,
    /// Rule 21: what plays was taken though no announcement gives its address.
    doubt: Option<Doubt>,
    /// Rule 21: the addresses where DNS-SD finds the device it is known by, and whether it finds
    /// another one where what plays comes from.
    device_at: Vec<Ipv4Addr>,
    device_other: bool,
    /// Rule 25: the key of the announcement sent by another host that it goes by, and of one that it
    /// does not.
    goes_by: Option<String>,
    not_by: Option<String>,
    /// The origin and session that the first of them gave, also when it is taken back.
    goes_by_of: Option<(Ipv4Addr, u64)>,
    /// Rule 25: the other names that hosts announce for others, and where.
    hints: Vec<(Address, String)>,
    /// Rule 22: a sender that an announcement of its name gives, heard beside the one that plays,
    /// which none gives, though it was confirmed under another; and the one a person has said is
    /// not theirs.
    rival: Option<Ipv4Addr>,
    not_rival: Vec<Ipv4Addr>,
    /// Rule 29: the one a person accepted is heard beside the one that plays in its place.
    back: Option<Ipv4Addr>,
    /// Rule 29: a person was asked about whom they accepted last.
    asked: bool,
    /// Rule 29: whom a person changed over to: played as soon as it is heard.
    over_to: Option<Ipv4Addr>,
    /// Rule 21: the second path's sender of the unit it is known by, and where its two paths are
    /// sent to, also while another plays in its place.
    its_second: Option<([Option<Address>; 2], Ipv4Addr)>,
    /// Rule 21: the second path's sender known was heard with the first's, or is at its address.
    paired: bool,
    /// Rule 22: whom a person accepted while it played on the second path alone, and where that is
    /// sent: a yes ends where it moves.
    accepted: Option<(Option<Address>, Ipv4Addr)>,
    /// Rule 8: its packets are not as described: joined, and shown as a format mismatch.
    misread: bool,
    /// Rule 21: its name has been announced at some time.
    ever: bool,
    /// Rule 21: what the patch says of how it is followed.
    follow: Option<Follow>,
    /// Rule 20: the announcements of other names that are its own stream, for as long as they say
    /// what they said then (their key and the sighting that gave them name and address), and the
    /// keys of those that have had its name.
    aliases: Vec<(String, u64)>,
    named: Vec<String>,
    /// When it last had a packet.
    heard_ms: Option<u64>,
    /// Who is played, at which address, and since when: with no gap of 2 s but one in which the
    /// entry was off, as announcements are heard meanwhile.
    plays_since: Option<(Address, [Option<Ipv4Addr>; 2], u64)>,
    /// Who was played last, for what is said of a silence.
    last_from: Option<Ipv4Addr>,
    /// When a person last pointed it at its stream.
    accepted_ms: Option<u64>,
    /// Rule 24: the sender a person meant, who routed it again when it was said to have moved.
    person_moved: Option<Ipv4Addr>,
    /// Rule 24: the addresses its device has had and has left, and since when, the newest last.
    left: Vec<(Ipv4Addr, u64)>,
    /// Since when its unit sends from where it does, and whether an announcement has given that.
    from_ms: u64,
    from_told: bool,
    /// Rule 24: the addresses that DNS-SD has named for its device together with that one, and the
    /// device IDs it has found there with its own (two programs on one computer).
    with_it: Vec<Ipv4Addr>,
    beside: BTreeSet<String>,
    /// Rule 24: when its unit was last heard under another session at the address it had.
    renewed_ms: Option<u64>,
    /// Where DNS-SD finds the device, while another may play from the address it is known at.
    elsewhere: Option<Ipv4Addr>,
    /// Rule 24: who sends from another address, and since when: not said at once.
    moved: Option<(Ipv4Addr, u64)>,
    /// Rule 22: the silence after which it is not proven that its own unit sends.
    silence: Option<Silence>,
    /// Rule 22: its own unit's packets as last looked at, and when.
    start: Option<(Heard, u64)>,
    /// Rule 22: DNS-SD finds only another device where its unit was.
    another: bool,
    /// Until DNS-SD has found the device at its address, or it falls silent.
    begun: Option<Begun>,
    before: Option<Before>,
    /// The time now, as of the call under way.
    now_ms: u64,
    /// Rule 21: that its name is announced for another stream than its SDP's has been said.
    namesake_said: bool,
    /// Rule 21: that it is played by its address alone has been said.
    unannounced_said: bool,
    /// Since when it has been received with nothing announcing it.
    unannounced_since: Option<u64>,
    /// Rule 22: a person accepted the unit while nothing was received: the next one received is
    /// the one it is known by.
    accept_next: bool,
    enabled: bool,
    held: bool,
    /// Rule 27.
    for_line: bool,
    last_ptp: bool,
    map: Vec<MapEntry>,
    two_paths: bool,
    /// Rule 14: what `paths[1].sdp` parses to (its name is not looked at).
    second: Option<StreamInfo>,
    /// Rule 14: set by update when `second` changed, for upsert to join again.
    second_changed: bool,
    /// Rule 14: the path (0 first, 1 second) that brings nothing while the other brings the
    /// stream, and since when.
    path_down: Option<(usize, u64)>,
    /// paths[0].sdp, and what it parses to; both None if it does not parse.
    stored_sdp: Option<String>,
    stored: Option<StreamInfo>,
    /// Rule 19: the address of the first path, and of the second, is one a controller set.
    set: [bool; 2],
    /// Rule 21: for a bare entry, the name last said to be heard there.
    heard_name: Option<String>,
    /// Rule 19: the same for their source filters.
    filter_set: [bool; 2],
    /// The path's session keeps another source filter than the one announced.
    filter_waits: [bool; 2],
    joined: Option<Joined>,
    /// Rule 12: ptp_locked and ptp_usable in the last report, to see them become true.
    ptp_locked: bool,
    ptp_usable: bool,
    /// Rule 9: "joining again" has been said in this streak of missing.
    rejoin_said: bool,
    /// Rule 7: the current missing streak, if any.
    streak: Option<Streak>,
    clock_changed_until_ms: Option<u64>,
    /// Rule 8: the last sighting did not fit, so the stored description is known to be out of date.
    misfit_seen: Option<Line>,
    state: State,
    /// The fine state and flags last announced with Changed; None = never announced.
    shown: Option<(Fine, Flags)>,
    /// Lines to say at the end of this call.
    lines: Vec<Line>,
    /// Rule 18: the session's resync count, sampled at most once a second while receiving:
    /// (time, count), oldest first, the first at or before the window's start.
    resync_samples: VecDeque<(u64, u64)>,
    /// Rule 18: the player in the last report that had one, and its count then.
    resync_last: (u64, u64),
    /// Rule 18: what earlier players counted: a new player's count starts at 0 and is counted
    /// on top, so the window keeps the old player's jumps.
    resync_offset: u64,
}

/// A stored description counts only if it parses and is for the subscription's name: one for
/// another name is left over from before a person renamed the subscription.
fn parse_stored(sdp: Option<&str>, name: &str) -> (Option<String>, Option<StreamInfo>) {
    let stream = sdp
        .and_then(|t| Sdp::parse(t).ok())
        .and_then(|s| s.streams().into_iter().next())
        .filter(|s| s.name == name);
    match stream {
        Some(s) => (sdp.map(str::to_string), Some(s)),
        None => (None, None),
    }
}

/// Why a stream is held that finds no room for its audio, as the history says it.
fn held_no_room(used: u16) -> Line {
    let (used, are) = no_room_of(used);
    entry!(
        Warn,
        Stream,
        "held: no room for its audio: {} {} used here",
        used,
        are
    )
}

/// The reason alone.
pub fn no_room(used: u16) -> String {
    let (used, are) = no_room_of(used);
    format!("no room for its audio: {used} {are} used here")
}

fn no_room_of(used: u16) -> (u16, &'static str) {
    let one = "channel is";
    (used, if used == 1 { one } else { "channels are" })
}

impl Sub {
    fn new(s: &Subscription) -> Sub {
        let mut sub = Sub {
            id: s.id,
            name: String::new(),
            unit: None,
            known: [None; 2],
            certain: [false; 2],
            strange: None,
            confirmed: [None; 2],
            under: Vec::new(),
            under_of: None,
            vouched: false,
            unwritten: false,
            unconfirmed: false,
            newcomer: None,
            doubt: None,
            device_at: Vec::new(),
            device_other: false,
            goes_by: None,
            goes_by_of: None,
            not_by: None,
            hints: Vec::new(),
            back: None,
            asked: false,
            over_to: None,
            rival: None,
            not_rival: Vec::new(),
            its_second: None,
            paired: false,
            accepted: None,
            misread: false,
            ever: false,
            follow: None,
            aliases: Vec::new(),
            named: Vec::new(),
            heard_ms: None,
            plays_since: None,
            last_from: None,
            person_moved: None,
            left: Vec::new(),
            from_ms: 0,
            from_told: false,
            with_it: Vec::new(),
            beside: BTreeSet::new(),
            renewed_ms: None,
            elsewhere: None,
            moved: None,
            accepted_ms: None,
            silence: None,
            start: None,
            begun: None,
            before: None,
            another: false,
            now_ms: 0,
            namesake_said: false,
            unannounced_said: false,
            unannounced_since: None,
            accept_next: false,
            enabled: false,
            held: false,
            for_line: false,
            last_ptp: false,
            map: Vec::new(),
            two_paths: false,
            second: None,
            second_changed: false,
            path_down: None,
            stored_sdp: None,
            stored: None,
            set: [false; 2],
            heard_name: None,
            filter_set: [false; 2],
            filter_waits: [false; 2],
            joined: None,
            ptp_locked: false,
            ptp_usable: false,
            rejoin_said: false,
            resync_samples: VecDeque::new(),
            resync_last: (0, 0),
            resync_offset: 0,
            streak: None,
            clock_changed_until_ms: None,
            misfit_seen: None,
            state: State {
                fine: Fine::Missing,
                flags: Flags::default(),
                last_heard_unix_ms: None,
                delay_ms: None,
                counters: [0; 4],
                taken: None,
                untold: false,
                again: false,
                renamed: None,
                announced_at: None,
                stranger: None,
                shared: None,
                replaced: None,
                elsewhere: None,
                beside: None,
                not_sent: Vec::new(),
            },
            shown: None,
            lines: Vec::new(),
        };
        sub.update(s);
        // Rule 21: whom it was playing before the engine started.
        sub.ever = sub.unit.is_some() && sub.follow.is_none();
        sub.know();
        // Rule 29: what was answered before the engine started.
        sub.not_rival = sub.unit.iter().flat_map(|u| u.against.clone()).collect();
        // Rule 22: refused before, it is refused from the first moment on.
        sub.another = sub.unit.as_ref().is_some_and(|u| u.refused);
        sub.begun = (sub.unit.as_ref())
            .filter(|u| u.device.is_some() && u.from.is_some())
            .map(|_| Begun {
                since_ms: 0,
                other_ms: None,
            });
        sub
    }

    /// Rules 20 to 22: nothing is known of who sends.
    fn forget_unit(&mut self) {
        self.unit = None;
        (self.its_second, self.accepted) = (None, None);
        (self.back, self.asked, self.over_to) = (None, false, None);
        self.known = [None; 2];
        self.strange = None;
        self.confirmed = [None; 2];
        (self.vouched, self.unwritten) = (false, false);
        self.newcomer = None;
        self.doubt = None;
        self.heard_ms = None;
        self.plays_since = None;
        self.under_of = None;
        self.person_moved = None;
        self.left.clear();
        (self.renewed_ms, self.elsewhere) = (None, None);
        (self.silence, self.start, self.another) = (None, None, false);
        (self.begun, self.before) = (None, None);
        self.state.stranger = None;
        self.state.shared = None;
        self.unannounced_said = false;
        self.unannounced_since = None;
        self.heard_name = None;
        self.accept_next = false;
        self.state.taken = None;
        self.state.replaced = None;
        self.state.flags.unit_replaced = false;
        self.unconfirmed = false;
    }

    /// Takes the patch's facts. Returns true when a person or a controller pointed it at another
    /// stream (another name, or another device's session of the same name): the old one must be
    /// left.
    fn update(&mut self, s: &Subscription) -> bool {
        let renamed = !self.name.is_empty() && s.name != self.name;
        self.enabled = s.enabled;
        let goes_by = std::mem::replace(&mut self.follow, s.follow) != s.follow;
        self.last_ptp = s.last_ptp;
        self.map = s.map.clone();
        self.two_paths = s.paths.len() == 2;
        let given = s.paths.first().and_then(|p| p.sdp.as_deref());
        let mut chosen = false;
        if renamed {
            // A new source: what was known about the old one no longer applies. A description
            // given with the rename is used only if it is for the new name.
            let old = std::mem::replace(&mut self.name, s.name.clone());
            self.forget_unit();
            self.misfit_seen = None;
            self.streak = None;
            (self.stored_sdp, self.stored) = parse_stored(given, &s.name);
            self.set = [false; 2];
            self.filter_set = [false; 2];
            self.state.flags.renamed = false;
            self.say(entry!(
                Info,
                Stream,
                "now subscribed to {} (was {})",
                line::name(&s.name),
                line::name(&old)
            ));
        } else {
            self.name = s.name.clone();
            self.unit = s.identity.as_deref().and_then(Unit::parse);
            let (sdp, stream) = parse_stored(given, &s.name);
            if sdp != self.stored_sdp {
                if !same_leg_opt(stream.as_ref(), self.stored.as_ref()) {
                    (self.set[0], self.filter_set[0]) = (false, false);
                }
                let session = |s: &StreamInfo| (s.origin, s.session_id);
                chosen = matches!((&stream, &self.stored), (Some(a), Some(b)) if session(a) != session(b));
                (self.stored_sdp, self.stored) = (sdp, stream);
                self.misfit_seen = None;
                if chosen {
                    self.forget_unit();
                }
            }
        }
        // Rule 14: a second path is received with the first when its description can be read.
        // Its name is not looked at: only its address is used, so a rename keeps it.
        let second = if self.two_paths {
            s.paths
                .get(1)
                .and_then(|p| p.sdp.as_deref())
                .and_then(|t| Sdp::parse(t).ok())
                .and_then(|d| d.streams().into_iter().next())
        } else {
            None
        };
        self.second_changed = !same_leg_opt(second.as_ref(), self.second.as_ref());
        self.set[1] &= !self.second_changed;
        self.filter_set[1] &= !self.second_changed;
        self.second = second;
        if !self.two_paths {
            let f = &mut self.state.flags;
            if f.second_path_not_played || f.first_path_down || f.second_path_down {
                (
                    f.second_path_not_played,
                    f.first_path_down,
                    f.second_path_down,
                ) = (false, false, false);
                self.path_down = None;
                self.say("second path removed");
            }
        } else if self.second.is_none() {
            self.set_flag(
                |f| &mut f.second_path_not_played,
                true,
                "second path not played: its description cannot be read",
            );
        } else if self.second_changed {
            // Taken at the next join; the runner says if it cannot be.
            self.set_flag(
                |f| &mut f.second_path_not_played,
                false,
                "second path stored",
            );
        }
        if goes_by && self.joined.as_ref().is_some_and(|j| !j.listening) {
            // Who plays was found by what it went by before.
            (self.known, self.confirmed) = ([None; 2], [None; 2]);
            self.doubt = Some(Doubt {
                since_ms: self.now_ms,
                weak: false,
                newcomer: false,
            });
        }
        if renamed || chosen || goes_by {
            (self.ever, self.namesake_said) = (false, false);
            (self.goes_by, self.not_by, self.goes_by_of) = (None, None, None);
            self.aliases.clear();
            self.named.clear();
        }
        renamed || chosen
    }

    fn say(&mut self, line: impl Into<Line>) {
        self.lines.push(line.into().of(Area::Stream));
    }

    fn set_fine(&mut self, fine: Fine, line: impl Into<Line>) {
        if self.state.fine != fine || self.shown.is_none() {
            if self.state.fine == Fine::Receiving {
                // Rule 22: a person's word is for what played then, not for whoever is next.
                self.accept_next = false;
            }
            self.state.fine = fine;
            let heard = matches!(
                fine,
                Fine::Found | Fine::Receiving | Fine::Disabled | Fine::NoOutputs
            );
            let level = if heard { Level::Info } else { Level::Warn };
            self.say(line.into().at(level));
        }
        if fine != Fine::Receiving {
            // Rule 18: the new state says why; the count starts again when it receives.
            self.state.flags.resyncing = false;
            self.resync_samples.clear();
            self.confirm("what was not told to be its own plays no more");
        }
    }

    /// Rule 22: what plays, by the sender `from` and with its name announced there or not, is not
    /// confirmed as its own: that is said for as long as it plays, and nothing of it is kept.
    /// Where nothing is known of its unit, its name announced there alone is enough (rule 21), and
    /// so is the address its description gives.
    fn doubted(&mut self, from: Ipv4Addr, own: bool, given: bool, same_device: bool) {
        let unit = self.unit.as_ref();
        let was = unit.filter(|u| u.is_known()).map(Unit::words);
        let another = self.known.iter().flatten().any(|(_, a)| *a != from);
        let open = was.is_none() && !another && !unit.is_some_and(|u| u.disputed);
        let open = open && self.strange != Some(from);
        if same_device || self.vouched || (open && (own || given)) {
            return self.confirm("nothing speaks against what plays");
        }
        let line = entry!(
            Warn,
            Stream,
            "{} sends, and nothing says that it is {}",
            from,
            line::name(&self.name)
        );
        let line = match was {
            Some(was) => {
                let was = entry!(Info, Stream, "was {}", was);
                entry!(Warn, Stream, "{}, {}", line, was)
            }
            None => line,
        };
        let text = line.clone();
        if !open {
            // In the place of another: its name announced there does not make it that one.
            self.strange = Some(from);
        }
        if self.state.replaced.as_ref() != Some(&text) {
            self.unconfirmed = true;
            self.set_flag(
                |f| &mut f.unit_replaced,
                true,
                entry!(Warn, Stream, "not told to be its own: {}", line),
            );
            self.state.replaced = Some(text);
        }
    }

    /// Rule 22: the unit it is known by plays: whatever alert 24 said of another is over.
    fn recognised(&mut self) {
        (self.state.replaced, self.unconfirmed) = (None, false);
        let line = "it is the unit it was known by";
        self.set_flag(|f| &mut f.unit_replaced, false, line);
    }

    /// Ends what `doubted` said.
    fn confirm(&mut self, line: &'static str) {
        if std::mem::take(&mut self.unconfirmed) {
            self.state.replaced = None;
            self.set_flag(|f| &mut f.unit_replaced, false, line);
        }
    }

    /// Rule 8: the map that decides whether its stream can be played at all. Rule 27: with a line,
    /// the outputs' alone do not.
    fn played_map(&self) -> &[MapEntry] {
        match self.for_line {
            true => &[],
            false => &self.map,
        }
    }

    /// Rule 8: which of its channels the stream it receives has not, said when it changes.
    fn count_channels(&mut self) {
        let receives = self.state.fine == Fine::Receiving;
        let j = self.joined.as_ref().filter(|_| receives);
        let gone = j.map_or_else(Vec::new, |j| not_sent(&self.map, &j.stream));
        if self.state.not_sent != gone {
            if !gone.is_empty() {
                let are = if gone.len() == 1 { "is" } else { "are" };
                let gone = channels_line(&gone);
                self.say(entry!(
                    Warn,
                    Stream,
                    "{} {} not sent now: playing the others",
                    gone,
                    are
                ));
            } else if receives {
                self.say("all its channels are sent");
            }
            self.state.flags.channels_missing = !gone.is_empty();
            self.state.not_sent = gone;
        }
    }

    /// Rule 18: the session's resync count, read at `now`: the flag set when the playout jumped
    /// [`RESYNCING_JUMPS`] times or more within about the last [`RESYNCING_WINDOW_MS`] (at
    /// most a second more: the count is sampled once a second), cleared when it jumped not once
    /// within it.
    fn resyncs_seen(&mut self, now: u64, player: u64, count: u64) {
        // All that was counted before this report, by every player.
        let before = self.resync_offset.saturating_add(self.resync_last.1);
        if player != 0 {
            // A new player counts from zero, whatever its first count seen: its jumps are all
            // new, and are counted on top of the old one's, which stay in the window until they
            // leave it. (A count that falls is a new player's too, whatever its number says.)
            if player != self.resync_last.0 || count < self.resync_last.1 {
                self.resync_offset = before;
            }
            self.resync_last = (player, count);
        }
        // With no player for a moment, the total stays.
        let count = self.resync_offset.saturating_add(self.resync_last.1);
        if self.state.fine != Fine::Receiving {
            return;
        }
        let samples = &mut self.resync_samples;
        if samples.is_empty() {
            samples.push_back((now, before));
        }
        if samples
            .back()
            .is_none_or(|&(at, _)| now >= at.saturating_add(1_000))
        {
            samples.push_back((now, count));
        }
        while samples.len() > 1 && samples[1].0.saturating_add(RESYNCING_WINDOW_MS) <= now {
            samples.pop_front();
        }
        let jumps = count - samples.front().map_or(count, |&(_, base)| base.min(count));
        // Set at RESYNCING_JUMPS, cleared only when none is left in the window: a playout that
        // jumps every few seconds stays resyncing rather than flapping.
        let on = if self.state.flags.resyncing {
            jumps > 0
        } else {
            jumps >= RESYNCING_JUMPS
        };
        if on != self.state.flags.resyncing {
            self.state.flags.resyncing = on;
            self.say(if on {
                entry!(
                    Warn,
                    Stream,
                    "resyncing: {} resyncs in the last 10 s",
                    jumps
                )
            } else {
                "no longer resyncing: no resyncs in the last 10 s".into()
            });
        }
    }

    /// Rule 6: the name-conflict flag, said when it changes.
    fn set_conflict(&mut self, on: bool) {
        self.set_flag(
            |f| &mut f.name_conflict,
            on,
            if on {
                "conflict: another source has this name; staying with the stream received"
            } else {
                "no other source has this name"
            },
        );
    }

    fn set_flag(&mut self, pick: fn(&mut Flags) -> &mut bool, on: bool, line: impl Into<Line>) {
        let flag = pick(&mut self.state.flags);
        if *flag != on {
            *flag = on;
            let level = if on { Level::Warn } else { Level::Info };
            self.say(line.into().at(level));
        }
    }

    fn leave(&mut self, acts: &mut Vec<Action>) {
        if self.joined.take().is_some() {
            acts.push(Action::Leave { id: self.id });
            self.end_session_clock();
        }
    }

    /// Rule 12's clock state belongs to one session: it ends with a Leave and starts afresh with a join.
    fn end_session_clock(&mut self) {
        self.ptp_locked = false;
        self.ptp_usable = false;
        self.clock_changed_until_ms = None;
        self.set_flag(|f| &mut f.clock_holdover, false, "clock holdover ended");
        self.set_flag(|f| &mut f.stream_clock, false, "off the stream's clock");
        self.set_flag(|f| &mut f.clock_changed, false, "clock settled");
        self.unwatch_paths();
    }

    /// Rule 14: which path is down is known of one session.
    fn unwatch_paths(&mut self) {
        self.path_down = None;
        self.set_flag(
            |f| &mut f.first_path_down,
            false,
            "path 1 no longer watched",
        );
        self.set_flag(
            |f| &mut f.second_path_down,
            false,
            "path 2 no longer watched",
        );
    }

    /// Rule 14: what the runner saw of the second path.
    fn second_path_seen(&mut self, seen: &SecondPath, now: u64) {
        match seen {
            SecondPath::None => {}
            SecondPath::NotPlayed(why) => {
                if !self.state.flags.second_path_not_played {
                    self.state.flags.second_path_not_played = true;
                    let why = line::other(why);
                    self.say(entry!(Warn, Stream, "second path not played: {}", why));
                }
            }
            SecondPath::Played { paths } => {
                self.set_flag(
                    |f| &mut f.second_path_not_played,
                    false,
                    "second path played",
                );
                let active = paths.map(|p| p == PathState::Active);
                let down = match active {
                    [true, true] => None,
                    [true, false] => Some(1),
                    [false, true] => Some(0),
                    // Neither brings it: the stream is missing (rule 9), not one path.
                    [false, false] => return,
                };
                let since = match (down, self.path_down) {
                    (Some(p), Some((q, t))) if p == q => Some(t),
                    (Some(p), _) => {
                        self.path_down = Some((p, now));
                        Some(now)
                    }
                    (None, _) => {
                        self.path_down = None;
                        None
                    }
                };
                let long = since.is_some_and(|t| now.saturating_sub(t) >= PATH_DOWN_MS);
                for (path, pick) in [
                    (
                        0,
                        (|f| &mut f.first_path_down) as fn(&mut Flags) -> &mut bool,
                    ),
                    (1, |f| &mut f.second_path_down),
                ] {
                    let flag = *pick(&mut self.state.flags);
                    let is_down = down == Some(path);
                    if is_down && long && !flag {
                        let line = match paths[path] {
                            PathState::Disagrees => entry!(
                                Warn,
                                Stream,
                                "path {} down: what it brings disagrees with path {}",
                                path + 1,
                                2 - path
                            ),
                            PathState::Another(a) => entry!(
                                Warn,
                                Stream,
                                "path {} down: another sender, {}, is on it",
                                path + 1,
                                a
                            ),
                            _ => entry!(Warn, Stream, "path {} down", path + 1),
                        };
                        self.set_flag(pick, true, line);
                    } else if !is_down && flag {
                        let line = entry!(Info, Stream, "path {} back", path + 1);
                        self.set_flag(pick, false, line);
                    }
                }
            }
        }
    }

    /// Rule 14: the second path to join with `first`: the second section of the announcement
    /// followed, when it has one (its sender's description now); else the stored second path's
    /// address with the rest taken from `first`, so that the two always agree in format.
    fn leg_two(&self, first: &StreamInfo, announced: Option<&StreamInfo>) -> Option<StreamInfo> {
        if !self.two_paths {
            return None;
        }
        // Rule 19.
        if let Some(a) = announced.filter(|_| !self.stands(1)) {
            let mut a = a.clone();
            if let (true, Some(set)) = (self.filter_set[1], &self.second) {
                a.source = set.source;
            }
            return Some(a);
        }
        let stored = self.second.as_ref()?;
        Some(StreamInfo {
            destination: stored.destination,
            port: stored.port,
            ttl: stored.ttl,
            source: stored.source,
            ..first.clone()
        })
    }

    /// Rule 19: whether the first path's address (0), or the second's (1), is one a controller
    /// set, which no announcement has agreed with yet.
    fn stands(&self, path: usize) -> bool {
        self.set[path] && [&self.stored, &self.second][path].is_some()
    }

    /// Whether the session keeps the source filters it has when others are announced: while it
    /// plays, on one path of two as well, and until it has been silent long enough to have come
    /// up with those it has.
    fn keeps_filter(&self, now: u64) -> bool {
        self.state.fine != Fine::Missing
            || self
                .joined
                .as_ref()
                .is_some_and(|j| now.saturating_sub(j.at_ms) < MISSING_AFTER_MS)
    }

    /// The source filter a path is joined with: `announced`, unless the session keeps `has`.
    fn filter_for(
        &mut self,
        path: usize,
        has: Option<std::net::Ipv4Addr>,
        announced: Option<std::net::Ipv4Addr>,
        now: u64,
    ) -> Option<std::net::Ipv4Addr> {
        let keeps = self.keeps_filter(now);
        self.filter_waits[path] = keeps && has != announced;
        if keeps {
            has
        } else {
            announced
        }
    }

    /// Rule 17: whether it is on the stream of this announcement, found or received.
    fn holds(&self, s: &Announced) -> bool {
        let joined = self.joined.as_ref().is_some_and(|j| match &j.key {
            Some(k) => *k == s.key,
            None => same_address(&j.stream, &s.stream),
        });
        let stored = || {
            let now = self.stored_now();
            now.is_some_and(|st| st.name == s.stream.name && same_address(st, &s.stream))
        };
        self.enabled
            && !self.held
            && matches!(self.state.fine, Fine::Found | Fine::Receiving)
            && (joined || stored())
    }

    /// Rule 19: whether a source may be followed: any, unless the first path's address was set;
    /// then one at that address.
    fn may_follow(&self, s: &Source) -> bool {
        !self.stands(0)
            || self
                .stored
                .as_ref()
                .is_some_and(|st| same_address(st, &s.stream))
    }

    fn join_action(
        &self,
        stream: StreamInfo,
        second: Option<StreamInfo>,
        force_stream_clock: bool,
    ) -> Action {
        let stream_clock = force_stream_clock || !names_ptp(&stream);
        Action::Join {
            id: self.id,
            second,
            // Rule 26: nor is a stream that plays left for one that waits.
            wait_for_ptp_ms: match self.last_ptp && !self.goes_back() {
                true => PTP_WAIT_MS,
                false => 0,
            },
            stream_clock,
            stream,
            // Filled in by `settle`, which sees every join before the runner does.
            listen: false,
            watch: false,
            from: [None; 2],
            over_running: false,
        }
    }

    /// Joins a stream it was not joined on.
    #[allow(clippy::too_many_arguments)]
    fn join(
        &mut self,
        acts: &mut Vec<Action>,
        stream: StreamInfo,
        announced_second: Option<StreamInfo>,
        key: Option<String>,
        now: u64,
    ) {
        let second = self.leg_two(&stream, announced_second.as_ref());
        let own_clock = !names_ptp(&stream);
        acts.push(self.join_action(stream.clone(), second.clone(), false));
        self.end_session_clock();
        self.joined = Some(Joined {
            stream,
            announced_second,
            second,
            key,
            at_ms: now,
            last_packet_ms: None,
            missing_since_ms: now,
            retry_at_ms: None,
            unlocked_since_ms: None,
            rejoin_at_ms: None,
            pending: None,
            listening: false,
            from: [None; 2],
            watch: false,
            beside: None,
            look: 0,
            from_ms: now,
            own_clock,
        });
    }

    /// Rule 7: within a streak, notes that the joined address is being left now for `to`.
    fn note_move(&mut self, now: u64, to: &StreamInfo) {
        if let (Some(streak), Some(j)) = (self.streak.as_mut(), self.joined.as_ref()) {
            let at = address(&j.stream);
            streak.left.retain(|(a, _)| *a != at);
            streak.left.push((at, now));
            if address(to) == streak.first {
                streak.returned = true;
            }
        }
    }

    /// Rule 7: whether the session may go to this stream now: always when it stays at its address
    /// or has no session; else as [`Sub::may_try`] says.
    fn may_move_to(&self, stream: &StreamInfo, now: u64) -> bool {
        match &self.joined {
            Some(j) if !same_address(&j.stream, stream) => self.may_try(stream, now),
            _ => true,
        }
    }

    /// Rule 7: whether a move to this address may be made now: the first move to an address,
    /// and the first return to where the streak began, at once; else once 30 s have passed
    /// since the session left it.
    fn may_try(&self, stream: &StreamInfo, now: u64) -> bool {
        let to = address(stream);
        self.streak.as_ref().is_none_or(|s| {
            (to == s.first && !s.returned)
                || s.left
                    .iter()
                    .all(|(a, t)| *a != to || now.saturating_sub(*t) >= REJOIN_MISSING_MS)
        })
    }

    /// Rule 7: the description that stands for the stored one: while a move waits for its first
    /// packets, the one it moved to; else the stored one.
    fn stored_now(&self) -> Option<&StreamInfo> {
        self.joined
            .as_ref()
            .and_then(|j| j.pending.as_ref().map(|(_, s)| s))
            .or(self.stored.as_ref())
    }

    /// Leaves for a reason other than silence: the missing streak, if any, ends with it.
    fn drop_out(&mut self, acts: &mut Vec<Action>) {
        self.leave(acts);
        self.streak = None;
    }

    /// Joins the same stream again (the runner fades); the state shown carries on.
    fn restart(&mut self, acts: &mut Vec<Action>, now: u64, force_stream_clock: bool) {
        let Some(j) = self.joined.as_mut() else {
            return;
        };
        j.at_ms = now;
        j.unlocked_since_ms = None;
        j.own_clock = force_stream_clock || !names_ptp(&j.stream);
        let stream = j.stream.clone();
        let announced = j.announced_second.clone();
        let second = self.leg_two(&stream, announced.as_ref());
        if let Some(j) = self.joined.as_mut() {
            j.second = second.clone();
        }
        acts.push(self.join_action(stream, second, force_stream_clock));
    }

    /// Rule 12: stores which clock it was last timed by.
    fn remember_clock(&mut self, acts: &mut Vec<Action>, ptp: bool) {
        self.last_ptp = ptp;
        let sdp = match (&self.stored_sdp, &self.joined) {
            (Some(s), _) => s.clone(),
            (None, Some(j)) => j.stream.to_sdp(),
            (None, None) => return,
        };
        acts.push(Action::Remember {
            id: self.id,
            sdp,
            identity: None,
            name: None,
            last_ptp: Some(ptp),
        });
    }

    /// Rule 9: no packet for too long (or none since the join) is "missing".
    fn check_missing(&mut self, now: u64) {
        let Some(j) = self.joined.as_mut() else {
            return;
        };
        if !matches!(self.state.fine, Fine::Found | Fine::Receiving) {
            return;
        }
        let since = j.last_packet_ms.unwrap_or(0).max(j.at_ms);
        if now.saturating_sub(since) > MISSING_AFTER_MS {
            j.missing_since_ms = since;
            j.rejoin_at_ms = Some(since + REJOIN_MISSING_MS);
            // Rule 7: a streak starts with the first silence since audio.
            let first = address(&j.stream);
            self.streak.get_or_insert(Streak {
                since_ms: since,
                left: Vec::new(),
                first,
                returned: false,
                moved_said: Vec::new(),
                turns_said: false,
            });
            self.plays_since = None;
            self.under_of = None;
            if let Some(before) = self.before.as_mut() {
                before.waits = false;
            }
            // Rule 22: of a device that played from the address it is known at.
            let device = self.unit.as_ref().is_some_and(|u| u.device.is_some());
            if device && self.last_from == self.known_from() {
                let was = self.known_from();
                let lost = !was.is_some_and(|a| self.device_at.contains(&a));
                let silence = self.silence.get_or_insert(Silence {
                    since_ms: since,
                    back_ms: None,
                    lost,
                    started: None,
                });
                // One that is not proven stays so.
                (silence.back_ms, silence.started) = (None, None);
            }
            self.set_fine(Fine::Missing, "missing");
        }
    }

    /// Rule 28: whether every announcement of its name where it is joined gives `a` as the sender.
    fn is_announced_from(&self, sources: &[Source], a: Ipv4Addr) -> bool {
        let at = self.joined.as_ref().map(|j| address(&j.stream));
        let own = sources.iter().filter(|s| s.stream.name == self.name);
        let mut there = own.filter(|s| at.is_some_and(|at| is_at(s, at))).peekable();
        there.peek().is_some() && there.all(|s| sender(&s.stream) == a)
    }

    /// Rule 11 (retry) and rule 12 (holdover running out, "clock changed" ending), from time alone.
    fn check_timers(&mut self, acts: &mut Vec<Action>, now: u64) {
        if let Some(j) = self.joined.as_ref() {
            if j.retry_at_ms.is_some_and(|t| now >= t) {
                self.restart(acts, now, false);
                if let Some(j) = self.joined.as_mut() {
                    j.retry_at_ms = Some(now + RETRY_MS);
                }
            }
        }
        let holdover_over = self
            .joined
            .as_ref()
            .and_then(|j| j.unlocked_since_ms)
            .is_some_and(|t| now.saturating_sub(t) >= HOLDOVER_MS);
        if holdover_over {
            self.remember_clock(acts, false);
            self.restart(acts, now, true);
            self.set_flag(
                |f| &mut f.clock_holdover,
                false,
                "no clock for 60 s: timed by the stream's clock",
            );
        }
        if self.clock_changed_until_ms.is_some_and(|t| now >= t) {
            self.clock_changed_until_ms = None;
            self.set_flag(|f| &mut f.clock_changed, false, "clock settled");
        }
        // Rule 9: missing that long, the session is left and joined again (the interface may
        // have gone and come back), and again as often while it stays missing.
        let rejoin = self.state.fine == Fine::Missing
            && self
                .joined
                .as_ref()
                .and_then(|j| j.rejoin_at_ms)
                .is_some_and(|t| now >= t);
        if rejoin {
            self.restart(acts, now, false);
            if let Some(j) = self.joined.as_mut() {
                j.rejoin_at_ms = Some(now + REJOIN_MISSING_MS);
            }
            if !self.rejoin_said {
                self.rejoin_said = true;
                self.say(entry!(
                    Warn,
                    Stream,
                    "missing for {} s: joining again, and every {} s while it stays missing",
                    REJOIN_MISSING_MS / 1000,
                    REJOIN_MISSING_MS / 1000
                ));
            }
        }
    }
}

/// Rule 8: why a stream cannot be played through this subscription's map.
fn misfit(map: &[MapEntry], stream: &StreamInfo) -> Option<Line> {
    if stream.channels > MAX_CHANNELS {
        return Some(entry!(
            Warn,
            Stream,
            "format mismatch: {} channels, at most {} are received",
            stream.channels,
            MAX_CHANNELS
        ));
    }
    if stream.sample_rate != ENGINE_RATE {
        let rate = stream.sample_rate;
        return Some(entry!(Warn, Stream, "format mismatch: {} Hz", rate));
    }
    // What is left of the channels it uses is played; with none left, nothing can be.
    let highest = map.iter().map(|m| m.channel).max().unwrap_or(0);
    let gone = not_sent(map, stream);
    if !gone.is_empty() && map.iter().all(|m| gone.contains(&m.channel)) {
        return Some(entry!(
            Warn,
            Stream,
            "format mismatch: channel {} of {}",
            highest,
            stream.channels
        ));
    }
    None
}

/// Rule 8: the channels of the map that the stream does not have, in order.
fn not_sent(map: &[MapEntry], stream: &StreamInfo) -> Vec<u16> {
    let gone = map.iter().map(|m| m.channel);
    let gone: BTreeSet<u16> = gone.filter(|c| *c > stream.channels).collect();
    gone.into_iter().collect()
}

/// "channel 3", "channels 3 and 4", "channels 3, 4 and 7".
pub fn channels_words(channels: &[u16]) -> String {
    channels_line(channels).into()
}

pub(crate) fn channels_line(channels: &[u16]) -> Line {
    match channels {
        [] => "no channel".into(),
        [one] => entry!(Info, Stream, "channel {}", one),
        [most @ .., last] => {
            let most = line::joined(most, ", ");
            entry!(Info, Stream, "channels {} and {}", most, last)
        }
    }
}

fn same_address(a: &StreamInfo, b: &StreamInfo) -> bool {
    a.destination == b.destination && a.port == b.port
}

/// Rule 14: whether two descriptions of a path are received alike: the same address, format,
/// media clock offset and source. A new version, origin or reference clock alone is not a
/// change of the path.
fn same_leg(a: &StreamInfo, b: &StreamInfo) -> bool {
    same_address(a, b)
        && same_format(a, b)
        && a.media_clock_offset == b.media_clock_offset
        && a.source == b.source
}

/// Rule 14: `same_leg` for paths that may be absent.
fn same_leg_opt(a: Option<&StreamInfo>, b: Option<&StreamInfo>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same_leg(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// The media clock offset a stream timed by PTP is read with: a sender that starts again may pick
/// another, and read with the old one it is silent.
fn clock_offset(s: &StreamInfo) -> u32 {
    let ptp = matches!(s.ref_clock, RefClock::Ptp { .. } | RefClock::PtpTraceable);
    s.media_clock_offset.filter(|_| ptp).unwrap_or(0)
}

/// What a session must be restarted for at the same address.
fn same_format(a: &StreamInfo, b: &StreamInfo) -> bool {
    clock_offset(a) == clock_offset(b)
        && a.encoding == b.encoding
        && a.sample_rate == b.sample_rate
        && a.channels == b.channels
        && a.payload_type == b.payload_type
        && a.frames_per_packet == b.frames_per_packet
}

enum Target<'a> {
    Follow(&'a Source),
    /// Rule 6: keep the session as it is; another source has the name.
    Stay,
    /// Rule 7: the source chosen is at another address that the session left, within this missing
    /// streak, less than 30 s ago: keep the session as it is for now (a missing session is
    /// evaluated again on every tick, so the move is made once the 30 s are up).
    Wait,
    Conflict,
    Nothing,
}

/// Rule 6: which of the sources of one stream (one name at one address) stands for it: the one
/// whose description is the stored one, else the announcement the session follows, else the
/// newest. So a second announcer cannot change the format of a stream being received.
fn best<'a>(sub: &Sub, group: &[&'a Source]) -> &'a Source {
    let stored = sub.stored_now();
    let followed = sub.joined.as_ref().and_then(|j| j.key.as_deref());
    let moved = sub.moved_to(group);
    let is_stored = |s: &Source, st: &StreamInfo| {
        same_address(st, &s.stream) && same_format(st, &s.stream) && st.source == s.stream.source
    };
    // Rule 8: what comes is not as the one followed says: one told later may say it.
    let newer = || {
        let j = sub.joined.as_ref().filter(|_| sub.misread)?;
        let followed = group.iter().find(|s| Some(&s.key) == j.key.as_ref());
        let since = followed.map_or(0, |s| s.seen);
        let others = group.iter().copied();
        let others = others.filter(|s| s.seen > since && !same_format(&j.stream, &s.stream));
        others.max_by_key(|s| s.seen)
    };
    moved
        .or_else(newer)
        // Of two with no source filter, the one that is its sender's: else the two would take turns.
        .or_else(|| {
            group
                .iter()
                .copied()
                .find(|s| stored.is_some_and(|st| is_stored(s, st) && st.origin == s.stream.origin))
        })
        .or_else(|| {
            group
                .iter()
                .copied()
                .find(|s| stored.is_some_and(|st| is_stored(s, st)))
        })
        .or_else(|| {
            group.iter().copied().find(|s| {
                stored.is_some_and(|st| same_address(st, &s.stream) && same_format(st, &s.stream))
            })
        })
        .or_else(|| {
            group
                .iter()
                .copied()
                .find(|s| Some(s.key.as_str()) == followed)
        })
        .or_else(|| group.iter().copied().max_by_key(|s| s.seen))
        .expect("a group is never empty")
}

/// Rules 2, 3, 6 and 7: which sighted source a subscription follows.
fn choose<'a>(sub: &Sub, sources: &'a [Source]) -> Target<'a> {
    // Rule 19.
    let sources: Vec<&'a Source> = sources
        .iter()
        .filter(|s| sub.may_follow(s) && !sub.is_untold(s))
        .collect();
    let named: Vec<&'a Source> = sources
        .iter()
        .copied()
        .filter(|s| s.stream.name == sub.name)
        .collect();
    // The streams with the name, one per address.
    let mut streams: Vec<Vec<&Source>> = Vec::new();
    for s in named {
        match streams
            .iter_mut()
            .find(|g| same_address(&g[0].stream, &s.stream))
        {
            Some(g) => g.push(s),
            None => streams.push(vec![s]),
        }
    }
    let at = |stream: &StreamInfo| streams.iter().find(|g| same_address(&g[0].stream, stream));
    let follow = |g: &Vec<&'a Source>| Target::Follow(best(sub, g));
    // Rule 26: only namesakes are announced yet.
    let before = sub.before.as_ref().filter(|b| {
        let joined = sub.joined.as_ref();
        b.waits
            && joined.is_none_or(|j| same_address(&j.stream, &b.stream))
            && at(&b.stream).is_none()
            && misfit(&sub.map, &b.stream).is_none()
    });
    if let (Some(before), false) = (before, streams.is_empty()) {
        let its = streams.iter().flatten().filter(|s| sub.is_its(before, s));
        return match its.max_by_key(|s| s.seen) {
            Some(its) => Target::Follow(its),
            None if sub.joined.is_some() => Target::Wait,
            None => Target::Nothing,
        };
    }
    match streams.as_slice() {
        [] => Target::Nothing,
        [one] => follow(one), // Rules 2, 3, 7
        _ => {
            if let Some(j) = &sub.joined {
                // Rule 7: a move waiting for its first packets follows its own announcement
                // (the same key) to a new address at once: the same announcer moving.
                if sub.state.fine != Fine::Receiving && j.pending.is_some() {
                    let moved = sources.iter().find(|s| {
                        Some(s.key.as_str()) == j.key.as_deref()
                            && s.stream.name == sub.name
                            && !same_address(&s.stream, &j.stream)
                    });
                    if let Some(g) = moved.and_then(|s| at(&s.stream)) {
                        return follow(g);
                    }
                }
                // Rule 6: packets still arrive: the stream received stays, whoever else
                // claims the name.
                if sub.state.fine == Fine::Receiving {
                    return at(&j.stream).map_or(Target::Stay, follow);
                }
                // Rule 7: silent where it was joined, and one other address has the name:
                // it moved (or someone else took the name while it was silent; the two
                // cannot be told apart).
                if sub.state.fine == Fine::Missing {
                    let others: Vec<&Vec<&Source>> = streams
                        .iter()
                        .filter(|g| !same_address(&g[0].stream, &j.stream))
                        .collect();
                    if let [one] = others.as_slice() {
                        return follow(one);
                    }
                }
            }
            // Rule 6: stay with the one matching the stored description (rule 7: the one it
            // moved to, while that move waits for its first packets).
            match sub.stored_now().and_then(at) {
                Some(g) => follow(g),
                // Rule 26: after a start its own device, else the one heard first, is played.
                None => sub.before.as_ref().map_or(Target::Conflict, |before| {
                    let all = || streams.iter().flatten().copied();
                    let its = all().filter(|s| sub.is_its(before, s));
                    let its = its.max_by_key(|s| s.seen);
                    let one = its.or_else(|| all().min_by_key(|s| s.born));
                    one.map_or(Target::Conflict, Target::Follow)
                }),
            }
        }
    }
}

/// How many addresses carry a stream of this name.
fn addresses_named(name: &str, sources: &[Source]) -> usize {
    let mut seen: Vec<&StreamInfo> = Vec::new();
    for s in sources.iter().filter(|s| s.stream.name == name) {
        if !seen.iter().any(|x| same_address(x, &s.stream)) {
            seen.push(&s.stream);
        }
    }
    seen.len()
}

/// Rule 6: while packets arrive on the joined session, a source from another announcement that
/// would move it or change its format is a claim on the name, not the stream: it is not
/// followed. Only the announcement the session follows moves it then.
fn holds_against(sub: &Sub, source: &Source) -> bool {
    let Some(j) = sub.joined.as_ref() else {
        return false;
    };
    // Rule 19: it is at the address a controller set.
    if sub.stands(0) {
        return false;
    }
    // Rule 8: what plays is not as the one followed says.
    if sub.state.fine != Fine::Receiving || sub.misread {
        return false;
    }
    // Joined from the stored description alone, the first announcement at its address is the
    // one it follows.
    let followed = match j.key.as_deref() {
        Some(k) => k == source.key,
        None => same_address(&j.stream, &source.stream),
    };
    let changes =
        !same_address(&j.stream, &source.stream) || !same_format(&j.stream, &source.stream);
    changes && !followed
}

/// Decides what one subscription should do now, from the sources sighted and the device.
fn evaluate(sub: &mut Sub, sources: &[Source], device: bool, now: u64, acts: &mut Vec<Action>) {
    sub.now_ms = now;
    // Rule 27.
    let (no_device, no_outputs) = match sub.for_line {
        true => (false, false),
        false => (!device, sub.map.is_empty()),
    };
    if no_device || !sub.enabled || no_outputs || sub.held {
        sub.state.taken = None;
        sub.state.stranger = None;
        sub.state.shared = None;
    }
    if sub.enabled && sub.held {
        sub.drop_out(acts);
        sub.set_conflict(false);
        return sub.set_fine(Fine::Held, "held: over this device's limit");
    }
    // Rule 13.
    if no_device {
        sub.drop_out(acts);
        sub.set_conflict(false);
        return sub.set_fine(Fine::NoOutputDevice, "no output device");
    }
    if !sub.enabled {
        sub.drop_out(acts);
        sub.set_conflict(false);
        return sub.set_fine(Fine::Disabled, "disabled");
    }
    if no_outputs {
        sub.drop_out(acts);
        sub.set_conflict(false);
        return sub.set_fine(Fine::NoOutputs, "no outputs");
    }
    // Rule 21: what plays is a guess, and its own is announced since: here, it is its own; else
    // that is where it is.
    if let Some(doubt) = sub.doubt.filter(|d| d.weak) {
        let playing = sub.joined.as_ref().map(|j| j.from).unwrap_or_default();
        let at = [0, 1].map(|p| sub.paths_at()[p].filter(|_| playing[p].is_some()));
        let mut own = sources.iter().filter(|s| s.stream.name == sub.name);
        let here = |s: &Source| at.iter().flatten().any(|at| is_at(s, *at));
        if own.clone().any(here) {
            if !doubt.newcomer {
                sub.doubt = Some(Doubt {
                    weak: false,
                    ..doubt
                });
            }
        } else if own.any(|s| s.at_ms >= doubt.since_ms) {
            (sub.known, sub.doubt) = ([None; 2], None);
            sub.drop_out(acts);
            sub.set_fine(
                Fine::Found,
                "its own stream is announced elsewhere: joining it",
            );
        }
    }
    // Rule 20.
    let mut taken = taken_by(sub, sources, now);
    let joined_at = sub.joined.as_ref().map(|j| address(&j.stream));
    if taken.is_some() && joined_at.is_some_and(|at| sub.stored.as_ref().map(address) != Some(at)) {
        // Only where it was: it goes where its description says now, if that is its own.
        sub.drop_out(acts);
        taken = taken_by(sub, sources, now);
    }
    if let Some(other) = taken {
        if let Some(before) = sub.before.as_mut() {
            before.waits = false;
        }
        if sub.state.taken.as_ref() != Some(&other) {
            let line = entry!(
                Warn,
                Stream,
                "{} is gone; its address is now used by {}",
                line::name(&sub.name),
                line::name(&other)
            );
            sub.drop_out(acts);
            sub.set_conflict(false);
            // Rule 19: what the controller asked for is not there: the name is followed again.
            (sub.set, sub.filter_set) = ([false; 2], [false; 2]);
            let at = sub.stored.as_ref().map(address);
            let mut untold = sources
                .iter()
                .filter(|s| Some(address(&s.stream)) == at && sub.is_untold(s));
            let gives = |s: &Source| sub.last_from.is_none_or(|a| claims(s).any(|c| c == a));
            let said = (untold.clone().next().is_some(), untold.any(gives));
            (sub.state.untold, sub.state.again) = said;
            sub.state.taken = Some(other);
            sub.dispute(acts);
            (sub.state.stranger, sub.state.shared) = (None, None);
            if sub.state.fine == Fine::Missing {
                sub.say(line);
            } else {
                sub.set_fine(Fine::Missing, line);
            }
        }
        // Announced at another address, it is followed there; else it is silent.
        let mut own = sources.iter().filter(|s| s.stream.name == sub.name);
        if !own.any(|s| !sub.is_untold(s)) {
            return;
        }
    } else {
        sub.state.taken = None;
    }
    // Rule 21: an entry that goes by its address is not moved away from it; what is announced
    // there under its name still describes it.
    let there: Vec<Source>;
    let sources = if sub.is_bare() {
        let at = sub.stored.as_ref().map(address);
        let own =
            |s: &&Source| sub.follow == Some(Follow::Address) && at.is_some_and(|at| is_at(s, at));
        there = sources.iter().filter(own).cloned().collect();
        &there
    } else {
        sources
    };
    // Rule 7: a move waiting for its first packets whose description is announced nowhere
    // now (and whose announcement did not move) is dropped: the stored description decides.
    if let Some(j) = sub.joined.as_mut() {
        if let Some((_, to)) = &j.pending {
            let named = |s: &&Source| s.stream.name == sub.name;
            let announced = sources
                .iter()
                .filter(named)
                .any(|s| same_address(&s.stream, to));
            let key_held = sources
                .iter()
                .filter(named)
                .any(|s| Some(s.key.as_str()) == j.key.as_deref());
            let back = sub.before.as_ref().is_some_and(|b| b.waits);
            if !announced && !key_held && !back {
                j.pending = None;
            }
        }
    }
    let target = match choose(sub, sources) {
        Target::Follow(source) if holds_against(sub, source) => Target::Stay,
        // Rule 7: within a streak, every change of address waits its 30 s.
        Target::Follow(source) if !sub.may_move_to(&source.stream, now) => Target::Wait,
        other => other,
    };
    match target {
        Target::Conflict => {
            sub.drop_out(acts);
            sub.set_conflict(false);
            sub.set_fine(Fine::Conflict, "conflict: two sources have this name");
        }
        Target::Stay => sub.set_conflict(true),
        Target::Wait => {}
        Target::Follow(source) => {
            sub.state.taken = None;
            sub.set_conflict(addresses_named(&sub.name, sources) > 1);
            follow(sub, source, now, acts);
        }
        // Rules 1, 9 and 10: nothing sighted; the last description stays joined.
        Target::Nothing => {
            sub.set_conflict(false);
            match sub.stored.clone() {
                None => {
                    sub.leave(acts);
                    sub.set_fine(Fine::Missing, NOT_ANNOUNCED);
                }
                Some(stored) => {
                    // Rule 8: only a sighting that fits clears a mismatch seen on the network.
                    if let Some(why) = sub
                        .misfit_seen
                        .clone()
                        .or_else(|| misfit(sub.played_map(), &stored))
                    {
                        sub.drop_out(acts);
                        return sub.set_fine(Fine::FormatMismatch, why);
                    }
                    if let Some(j) = sub
                        .joined
                        .as_mut()
                        .filter(|j| same_address(&j.stream, &stored))
                    {
                        // The same address, another source filter or format: joined again.
                        if j.stream.source != stored.source || !same_format(&j.stream, &stored) {
                            j.stream = stored;
                            sub.restart(acts, now, false);
                        }
                        return;
                    }
                    if !sub.may_move_to(&stored, now) {
                        return;
                    }
                    sub.note_move(now, &stored);
                    sub.leave(acts);
                    sub.join(acts, stored, None, None, now);
                    sub.set_fine(Fine::Found, "joining the last known description");
                }
            }
        }
    }
}

/// Rules 2 to 8 for a sighted source.
fn follow(sub: &mut Sub, source: &Source, now: u64, acts: &mut Vec<Action>) {
    let mut stream = source.stream.clone();
    // Rule 19: it is announced where the controller said (`may_follow`): followed from now. The
    // filter given stands until one like it is announced.
    sub.set[0] = false;
    sub.filter_set[0] &= sub
        .stored
        .as_ref()
        .is_some_and(|s| s.source != stream.source);
    if let (Some(set), Some(a)) = (&sub.second, &source.second) {
        sub.set[1] &= !same_address(set, a);
        sub.filter_set[1] &= set.source != a.source;
    }
    sub.filter_waits = [false; 2];
    match (&sub.stored, &sub.joined) {
        (Some(set), _) if sub.filter_set[0] => stream.source = set.source,
        // Rule 24: whoever sends from the old address is not it.
        (_, Some(j)) if j.stream.source.is_some_and(|a| sub.has_left(a)) => {}
        // An announcement's new filter waits until the path is silent.
        (_, Some(j)) if same_address(&j.stream, &stream) => {
            let has = j.stream.source;
            stream.source = sub.filter_for(0, has, stream.source, now);
        }
        _ => {}
    }
    // Rule 8: a stream that does not fit is not played, and not remembered.
    if let Some(line) = misfit(sub.played_map(), &stream) {
        sub.misfit_seen = Some(line.clone());
        sub.drop_out(acts);
        return sub.set_fine(Fine::FormatMismatch, line);
    }
    sub.misfit_seen = None;
    let sdp = stream.to_sdp();
    let remember = sub.stored_sdp.as_deref() != Some(sdp.as_str());
    // Rule 7: a move (or a new sighting where it moved to, before its packets came) is
    // remembered once packets arrive there.
    let moving = sub
        .joined
        .as_ref()
        .is_some_and(|j| !same_address(&j.stream, &stream) || j.pending.is_some());
    let mut pending = None;
    let remember = match &sub.stored_sdp {
        Some(old) if moving => {
            if old != &sdp {
                pending = Some((sdp.clone(), stream.clone()));
            }
            None
        }
        _ => {
            let remember = remember.then(|| Action::Remember {
                id: sub.id,
                sdp: sdp.clone(),
                identity: None,
                name: None,
                last_ptp: None,
            });
            if remember.is_some() {
                sub.stored_sdp = Some(sdp);
                sub.stored = Some(stream.clone());
            }
            remember
        }
    };

    let key = Some(source.key.clone());
    match sub.joined.as_mut() {
        None => {
            sub.join(acts, stream, source.second.clone(), key, now);
            sub.set_fine(Fine::Found, "found");
        }
        // Rule 7: it moved.
        Some(j) if !same_address(&j.stream, &stream) => {
            let to = address(&stream);
            // Rule 7: back where the streak began (the first return is made at once).
            let back = sub.streak.as_ref().is_some_and(|s| s.first == to);
            let line = entry!(
                Info,
                Stream,
                "{} {}:{}",
                if back { "back to" } else { "moved to" },
                stream.destination,
                stream.port
            );
            sub.note_move(now, &stream);
            sub.leave(acts);
            sub.join(acts, stream, source.second.clone(), key, now);
            match sub.streak.as_mut() {
                // Back to an address already moved to in this streak: still missing.
                Some(streak) if streak.moved_said.contains(&to) => {
                    if let Some(j) = sub.joined.as_mut() {
                        j.missing_since_ms = streak.since_ms;
                        j.rejoin_at_ms = Some(now + REJOIN_MISSING_MS);
                    }
                    if !streak.turns_said {
                        streak.turns_said = true;
                        sub.say(entry!(
                            Warn,
                            Stream,
                            "silent at every address with this name: trying each in turn, at most every {} s",
                            REJOIN_MISSING_MS / 1000
                        ));
                    }
                }
                streak => {
                    if let Some(streak) = streak {
                        streak.moved_said.push(to);
                    }
                    if sub.state.fine == Fine::Found {
                        sub.say(line);
                    } else {
                        sub.set_fine(Fine::Found, line);
                    }
                }
            }
        }
        // A new format or source filter at the same address.
        Some(j) if !same_format(&j.stream, &stream) || j.stream.source != stream.source => {
            // Routes go by the channels' numbers, which say nothing of what is on them now.
            let (had, has) = (j.stream.channels, stream.channels);
            if had != has {
                sub.lines.push(entry!(
                    Warn,
                    Stream,
                    "its sender sends {} channels now, before {}: check what plays, they may have moved",
                    has,
                    had
                ));
            }
            j.stream = stream;
            j.announced_second = source.second.clone();
            j.key = key;
            sub.restart(acts, now, false);
            if std::mem::take(&mut sub.misread) {
                sub.set_fine(Fine::Found, "joining its new description");
            }
        }
        // Rule 2: the same stream; a new version restarts nothing, unless (rule 14) the second
        // path it announces changed for a subscription with two paths.
        Some(j) => {
            j.stream = stream;
            j.key = key;
            j.announced_second = source.second.clone();
            // Only what changes how the second path is received joins again; a new version, origin
            // or reference clock alone is kept without a restart, and a new filter waits as the
            // first path's does.
            let had = j.second.clone();
            let mut next = sub
                .joined
                .as_ref()
                .and_then(|j| sub.leg_two(&j.stream, j.announced_second.as_ref()));
            if let (Some(had), Some(next)) = (&had, &mut next) {
                if same_address(had, next) && !sub.filter_set[1] {
                    next.source = sub.filter_for(1, had.source, next.source, now);
                }
            }
            if !same_leg_opt(had.as_ref(), next.as_ref()) {
                sub.restart(acts, now, false);
            }
        }
    }
    if moving {
        if let Some(j) = sub.joined.as_mut() {
            j.pending = pending;
        }
    }
    acts.extend(remember);
}

impl Before {
    /// Of a subscription as the patch gives it, at a start of the engine.
    fn of(sub: &Sub, now: u64) -> Option<Before> {
        let stream = sub.stored.clone().filter(|_| !sub.is_bare())?;
        let unit = sub.unit.clone().unwrap_or_default();
        let last = unit.last.filter(|l| l.at == address(&stream));
        let its = |a: &Ipv4Addr| *a == sender(&stream) || unit.session == Some(session(&stream));
        let from = last.map(|l| l.from.0).or(unit.from.filter(its));
        let from = from.unwrap_or(sender(&stream));
        let is_unit = unit.from == Some(from);
        let described = (from == sender(&stream)).then_some(session(&stream));
        Some(Before {
            since_ms: now,
            session: unit.session.filter(|_| is_unit).or(described),
            second: sub.second.clone(),
            from,
            is_unit,
            refused: unit.refused,
            waits: true,
            heard: (0, None),
            back_ms: None,
            stream,
        })
    }
}

/// Rule 26.
impl Sub {
    /// Whether this announcement of its name is the one of the device that played before the start.
    fn is_its(&self, before: &Before, s: &Announced) -> bool {
        let from = sender(&s.stream);
        let gone = self.has_left(from) || self.another && self.known_from() == Some(from);
        let same = from == before.from || before.session == Some(session(&s.stream));
        !gone && (same || before.is_unit && self.device_at.contains(&from))
    }

    /// Whether it is being gone back to.
    fn goes_back(&self) -> bool {
        let before = self.before.as_ref();
        before.is_some_and(|b| b.waits && b.back_ms.is_some())
    }

    /// Where the device that played before the start is looked for, while a namesake is at another
    /// address: where it is announced, or else where it was.
    fn its_place<'a>(&self, sources: &'a [Source]) -> Option<(StreamInfo, Option<&'a Source>)> {
        let before = self.before.as_ref().filter(|b| b.is_unit && !b.waits)?;
        let j = self.joined.as_ref()?;
        let named = sources.iter().filter(|s| s.stream.name == self.name);
        let its = named.filter(|s| self.is_its(before, s) && !self.is_untold(s));
        let its = its.max_by_key(|s| s.seen);
        let stream = its.map_or(&before.stream, |s| &s.stream);
        let elsewhere = !same_address(stream, &j.stream);
        let elsewhere = elsewhere && misfit(&self.map, stream).is_none();
        (elsewhere && stream.destination.is_multicast()).then(|| (stream.clone(), its))
    }

    /// The device that played before the start is there, or the time for it is over.
    fn weigh_before(&mut self) {
        let Some(before) = self.before.as_ref() else {
            return;
        };
        let its = |a: Ipv4Addr| a == before.from || before.is_unit && self.device_at.contains(&a);
        let j = self.joined.as_ref();
        let plays = j.filter(|_| self.state.fine == Fine::Receiving);
        let heard = plays.is_some_and(|j| match j.from[0] {
            Some(a) => its(a),
            None => same_address(&j.stream, &before.stream),
        });
        let over = self.now_ms.saturating_sub(before.since_ms) >= GUESS_MS;
        if heard || (over && !self.goes_back()) {
            self.before = None;
        }
    }

    /// A window at its place: it is gone back to once it has sent for a while, or at once where
    /// nobody plays.
    fn heard_beside(
        &mut self,
        window: &Window,
        sources: &[Source],
        now: u64,
        acts: &mut Vec<Action>,
    ) {
        let Some((stream, source)) = self.its_place(sources) else {
            return;
        };
        let steady = window.heard.iter().filter(|h| h.is_steady());
        let steady: Vec<Heard> = steady.copied().collect();
        let mut there = group(self, sources, 0, address(&stream), stream.source, now);
        // What plays says nothing of who sends there.
        (there.confirmed, there.waited) = (None, None);
        let who = who::first(&there, &steady);
        let certain = |a: Ipv4Addr| who::is_certain(&there, a);
        // Rule 22: another device may be at its address by now. What plays is not left for one that
        // neither DNS-SD nor an announcement of the name says to be there.
        let refused = self.before.as_ref().is_some_and(|b| b.refused);
        let own = there.own.as_deref().unwrap_or_default();
        let told = |a| match self.begun {
            _ if self.device_at.contains(&a) => true,
            _ if refused => false,
            Some(begun) => begun.other_ms.is_none() && own.contains(&a),
            None => true,
        };
        let its = matches!(who, Who::Play(a) if certain(a) && told(a));
        let receiving = self.state.fine == Fine::Receiving;
        let Some(before) = self.before.as_mut() else {
            return;
        };
        if std::mem::replace(&mut before.heard.0, window.number) == window.number {
            return;
        }
        let since = before
            .heard
            .1
            .filter(|(_, last)| now.saturating_sub(*last) <= 1_000);
        if !its {
            before.heard.1 = since;
            return;
        }
        let (since, _) = *before.heard.1.insert((since.map_or(now, |(t, _)| t), now));
        // One that stops again as soon as it plays is not tried without end.
        let tried = before
            .back_ms
            .is_some_and(|t| now.saturating_sub(t) < REJOIN_MISSING_MS);
        if tried || (receiving && now.saturating_sub(since) < BACK_AFTER_MS) {
            return;
        }
        (before.waits, before.back_ms, before.heard.1) = (true, Some(now), None);
        before.stream = stream.clone();
        self.streak = None;
        self.say("its own device sends now: going back to it");
        if let Some(source) = source {
            return follow(self, source, now, acts);
        }
        // Nothing announces it yet: as it was described.
        let second = self.before.as_ref().and_then(|b| b.second.clone());
        let sdp = stream.to_sdp();
        self.leave(acts);
        self.join(acts, stream.clone(), second, None, now);
        if let Some(j) = self.joined.as_mut() {
            j.pending = Some((sdp, stream));
        }
        self.set_fine(Fine::Found, "joining it as it was described");
    }
}

/// Rule 25: the announcements that subscription `id` looks at: those of the streams' own hosts, and
/// the one it goes by that another sent.
fn view<'a>(views: &'a BTreeMap<u32, Vec<Source>>, sources: &'a [Source], id: u32) -> &'a [Source] {
    views.get(&id).map_or(sources, Vec::as_slice)
}

/// Rule 25: who announced it, for whom, as the history says it.
fn by_words(s: &Source, end: &'static str) -> Line {
    entry!(
        Info,
        Stream,
        "{} is announced by {}, for {}{}",
        line::name(&s.stream.name),
        line::Marked::address(announced_by_another(&s.key).unwrap_or_default()),
        s.stream.origin,
        end
    )
}

/// The addresses that could be the sender of the stream this announcement describes: its origin,
/// its source filter, and the host that announced it.
fn claims(source: &Announced) -> impl Iterator<Item = Ipv4Addr> + '_ {
    let sections = std::iter::once(&source.stream).chain(&source.second);
    sections
        .flat_map(|s| [Some(s.origin), s.source])
        .chain([source.heard_from])
        .flatten()
}

/// The address a description says its stream is sent from: its source filter, else its origin.
fn sender(stream: &StreamInfo) -> Ipv4Addr {
    stream.source.unwrap_or(stream.origin)
}

/// Whether the announcement has a stream at this address.
fn is_at(source: &Announced, at: Address) -> bool {
    address(&source.stream) == at
        || source.second.as_ref().is_some_and(|s| address(s) == at)
        || source.addresses.contains(&at)
}

/// Whether an announcement came by SAP; else RAVENNA lists it.
fn by_sap(source: &Announced) -> bool {
    source.key.starts_with("sap ")
}

/// Whether two announcements are of one stream, told two ways: by SAP and in a listing, with one
/// origin and session.
fn one_stream(a: &Announced, b: &Announced) -> bool {
    by_sap(a) != by_sap(b) && session(&a.stream) == session(&b.stream)
}

/// The origin and session of the stream an announcement describes.
fn session(stream: &StreamInfo) -> (Ipv4Addr, u64) {
    (stream.origin, stream.session_id)
}

/// Whether an announcement of its name is taken for the stream a description gives: it is at its
/// group and port, or from its origin with its session.
fn is_as_given(source: &Announced, given: &StreamInfo) -> bool {
    is_at(source, address(given)) || session(&source.stream) == session(given)
}

/// The announcements at `at` under the subscription's own name, and those of other names.
///
/// One of its own name that cannot be told from another's (`is_untold`) is among the others, and
/// its aliases are its own. A description a controller gave (rule 19) may name the stream
/// otherwise than its sender's announcement does: the same origin and session is its own.
fn announced_at<'a>(
    sub: &Sub,
    sources: &'a [Source],
    at: Address,
) -> (Vec<&'a Source>, Vec<&'a Source>) {
    // Until its own name is heard: then that is how its sender announces it.
    let given = sub.stored.as_ref().filter(|_| sub.stands(0) && !sub.ever);
    let given = given.map(session);
    let same = |s: &Source| {
        given == Some(session(&s.stream)) || sub.aliases.iter().any(|(k, _)| *k == s.key)
    };
    // Behind its own name at the same address, another was the unit's before.
    let behind = sources
        .iter()
        .flat_map(|s| {
            let own = s.stream.name == sub.name;
            let before = move |b: &&Source| own && address(&b.stream) == address(&s.stream);
            s.behind.iter().filter(move |b| !before(b))
        })
        .filter(|s| s.stream.name != sub.name && !same(s));
    let (mut own, mut others): (Vec<&Source>, Vec<&Source>) = sources
        .iter()
        .chain(behind)
        .filter(|s| is_at(s, at))
        .partition(|s| (s.stream.name == sub.name || same(s)) && !sub.is_untold(s));
    // Of one announcer's names for one address the newest stands (rule 20), also when rule 17 put
    // it behind another stream of its name elsewhere.
    let newer = |a: &Source, b: &Source| {
        let host = announcer(&a.key);
        host.is_some()
            && host == announcer(&b.key)
            && !one_stream(a, b)
            && address(&a.stream) == address(&b.stream)
            && a.stream.name != b.stream.name
            && a.placed > b.placed
    };
    let all = others.clone();
    others.retain(|o| !own.iter().any(|m| m.stream.name == sub.name && newer(m, o)));
    own.retain(|m| !all.iter().any(|o| newer(o, m)));
    (own, others)
}

impl Sub {
    /// Rule 24: of the announcements of its stream at one address, the newest whose sender is the
    /// device it is known by, at another address than the stored one; None while what is stored
    /// is still that device's, or plays.
    fn moved_to<'a>(&self, group: &[&'a Source]) -> Option<&'a Source> {
        let stored = self.stored_now()?;
        let is_it = |a: Ipv4Addr| match self.person_moved {
            Some(person) => person == a,
            None => self.device_at.contains(&a),
        };
        let plays = self.state.fine == Fine::Receiving;
        let held = plays && (self.person_moved.is_some() || !self.has_left(sender(stored)));
        if held || is_it(sender(stored)) {
            return None;
        }
        let its = group
            .iter()
            .filter(|s| is_it(sender(&s.stream)) || !plays && self.is_back(s));
        its.max_by_key(|s| s.seen).copied()
    }

    /// Rule 21: where DNS-SD finds the device it is known by.
    fn locate(&mut self, devices: &Devices, sources: &[Source]) {
        let device = self.unit.as_ref().and_then(|u| u.device.as_ref());
        self.device_at = device
            .map(|id| {
                let its = devices.iter().filter(|(_, d)| d.contains(id));
                its.map(|(a, _)| *a).collect()
            })
            .unwrap_or_default();
        let ids = |a: &Ipv4Addr| devices.get(a).into_iter().flatten();
        let was = self.unit.as_ref().and_then(|u| u.from);
        self.weigh_silence(was, devices, sources);
        let Some(was) = was else {
            return;
        };
        let gives = |s: &StreamInfo| s.name == self.name && sender(s) == was;
        self.from_told |=
            self.stored.as_ref().is_some_and(gives) || sources.iter().any(|s| gives(&s.stream));
        // Where it plays from now it is, whatever DNS-SD names.
        let device_at = &self.device_at;
        self.left
            .retain(|(a, _)| *a != was && !device_at.contains(a));
        if device_at.contains(&was) {
            self.elsewhere = None;
            // Who and what else is there with it: losing one of the two is no move.
            let new = |a: &&Ipv4Addr| !self.with_it.contains(a);
            let more: Vec<Ipv4Addr> = device_at.iter().filter(new).copied().collect();
            self.with_it.extend(more);
            // Since a silence, who else is there may be there in its place.
            if self.silence.is_none() {
                self.beside.extend(ids(&was).cloned());
            }
        }
        if device_at.is_empty() || device_at.contains(&was) {
            return;
        }
        // DNS-SD alone says little: it may name another card of the device, or a copy of its ID.
        let another = ids(&was).any(|id| !self.beside.contains(id));
        let announced = self.from_told
            && sources.iter().any(|s| {
                s.stream.name == self.name
                    && device_at.contains(&sender(&s.stream))
                    && !self.with_it.contains(&sender(&s.stream))
                    && s.born_ms > self.from_ms
            });
        // Another session there says that it may be another device: that is only said, since the
        // device itself, with two addresses, may have started again.
        let id = self.unit.as_ref().and_then(|u| u.session).map(|(_, id)| id);
        let other = |s: &Source| gives(&s.stream) && id.is_some_and(|id| id != s.stream.session_id);
        let renewed = self
            .renewed_ms
            .is_some_and(|t| self.now_ms.saturating_sub(t) <= RENEWED_MS);
        let sign = self.elsewhere.is_some() || renewed || sources.iter().any(other);
        self.elsewhere = device_at
            .first()
            .copied()
            .filter(|_| sign && !self.accept_next);
        if another || announced {
            self.leave_address(was);
        }
    }

    /// Rule 22: what DNS-SD says since a silence of its unit, whose address was `was`.
    fn weigh_silence(&mut self, was: Option<Ipv4Addr>, devices: &Devices, sources: &[Source]) {
        if let (Some(was), Some(begun), None) = (was, self.begun, self.silence) {
            self.another = self.weigh_start(was, begun, devices);
            return;
        }
        (self.another, self.begun) = (false, None);
        let (Some(was), Some(mut silence)) = (was, self.silence) else {
            return;
        };
        let there = self.device_at.contains(&was);
        silence.lost |= !there;
        let old = self.now_ms.saturating_sub(silence.since_ms) <= DNS_SD_LIVES_MS;
        // The device is there, by a word that is not from before the silence: whoever else is there
        // too, and whatever session it has now.
        let proven = there && (silence.lost || !old);
        let plays = self.state.fine == Fine::Receiving;
        self.silence = (!(plays && proven)).then_some(silence);
        if self.silence.is_some() && !proven && silence.started != Some(false) {
            let new = self.has_new_device(was, devices);
            self.another = new && (!there || self.is_told_anew(was, sources));
        }
    }

    /// Rule 22: the same after a start of the engine, when there was no silence yet. Whether another
    /// device is at `was`: known from before the start, or by DNS-SD, whose word has to stand for a
    /// moment first, as a computer may give the ID of another program of its sooner than this one's.
    fn weigh_start(&mut self, was: Ipv4Addr, mut begun: Begun, devices: &Devices) -> bool {
        if begun.since_ms == 0 {
            begun.since_ms = self.now_ms;
        }
        if self.device_at.contains(&was) {
            self.begun = None;
            return false;
        }
        let new = self.has_new_device(was, devices);
        begun.other_ms = new.then(|| begun.other_ms.unwrap_or(self.now_ms));
        self.begun = Some(begun);
        if new {
            // Whose packets were heard since the start is not known then.
            self.start = None;
        }
        let past = |since: u64, ms| self.now_ms.saturating_sub(since) >= ms;
        let refused = self.unit.as_ref().is_some_and(|u| u.refused);
        match begun.other_ms {
            Some(since) => refused || past(since, ANOTHER_STANDS_MS),
            None => refused && !past(begun.since_ms, REFUSED_WAITS_MS),
        }
    }

    /// Whether DNS-SD finds a device at `was` that was not there together with its own.
    fn has_new_device(&self, was: Ipv4Addr, devices: &Devices) -> bool {
        let own = self.unit.as_ref().and_then(|u| u.device.as_ref());
        let mut ids = devices.get(&was).into_iter().flatten();
        ids.any(|id| Some(id) != own && !self.beside.contains(id))
    }

    /// Whether its name has been announced from `was` as another session than its unit's since the
    /// silence began.
    fn is_told_anew(&self, was: Ipv4Addr, sources: &[Source]) -> bool {
        let id = self.unit.as_ref().and_then(|u| u.session).map(|(_, id)| id);
        self.silence.is_some_and(|silence| {
            sources.iter().any(|s| {
                s.stream.name == self.name
                    && sender(&s.stream) == was
                    && s.at_ms > silence.since_ms
                    && id.is_some_and(|id| id != s.stream.session_id)
            })
        })
    }

    /// Rule 22: whether what plays from its unit's address may be another one, since a silence:
    /// neither its packets go on where they were, nor has DNS-SD found the device there since.
    fn is_stand_in(&self, a: Ipv4Addr, devices: &Devices, sources: &[Source]) -> bool {
        let Some(silence) = self.silence else {
            return false;
        };
        if self.unit.as_ref().and_then(|u| u.from) != Some(a) || silence.started == Some(false) {
            return false;
        }
        let waited =
            (silence.back_ms).is_some_and(|t| self.now_ms.saturating_sub(t) >= START_SEEN_MS);
        let started = silence.started.is_some() || waited;
        let there = self.device_at.contains(&a);
        self.is_told_anew(a, sources) || started && (!there || self.has_new_device(a, devices))
    }

    /// Rule 22: a look at who sends, of whom `plays` plays, or is about to: whether its unit, or
    /// one that has started since, is there after a silence.
    fn start_seen(&mut self, heard: &[Heard], plays: Option<Ipv4Addr>, stream: &StreamInfo) {
        if self.begun.is_some_and(|b| b.other_ms.is_some()) {
            return;
        }
        let its = self.known_from().or(plays);
        let Some(h) = heard.iter().find(|h| Some(h.from) == its) else {
            return;
        };
        if let Some(silence) = self.silence.as_mut() {
            let same = self.start.is_some_and(|(before, at)| {
                h.goes_on(&before, self.now_ms.saturating_sub(at), stream)
            });
            silence.started = Some(!same);
            if !same {
                return;
            }
            self.silence = None;
        }
        self.start = Some((*h, self.now_ms));
    }

    /// Rule 24: its device is not at `was` any more.
    fn leave_address(&mut self, was: Ipv4Addr) {
        if self.left.iter().any(|(a, _)| *a == was) {
            return;
        }
        if self.left.len() == LEFT_MOST {
            self.left.remove(0);
        }
        self.left.push((was, self.now_ms));
    }

    /// Rule 24: whether nobody at `a` is played.
    fn has_left(&self, a: Ipv4Addr) -> bool {
        self.left.iter().any(|(b, _)| *b == a)
    }

    /// Rule 24: whether this is the session of its device, announced anew from an address since the
    /// device left that.
    fn is_back(&self, s: &Source) -> bool {
        let from = sender(&s.stream);
        let its = self.unit.as_ref().and_then(|u| u.session);
        its.is_some_and(|(_, id)| id == s.stream.session_id)
            && (self.left.iter()).any(|(a, since)| *a == from && s.at_ms > *since)
    }

    /// Rule 21: whether it is an address with no name to go by.
    fn is_bare(&self) -> bool {
        match self.follow {
            Some(Follow::Name) => false,
            Some(Follow::Address) => true,
            Some(Follow::Sdp) | None => !self.ever,
        }
    }

    /// Rule 20: whether this announcement of its name cannot be told from another name's: its unit
    /// gave the address another name before, or that name's unit gave it this one, and after a
    /// silence, with nothing announced since, either may send.
    fn is_untold(&self, s: &Source) -> bool {
        // What plays, when that is this one's as far as is known.
        let from = self
            .joined
            .as_ref()
            .filter(|j| !j.listening)
            .map(|j| j.from);
        let of = self
            .confirmed
            .iter()
            .flatten()
            .any(|(_, of)| *of == session(&s.stream));
        let its = |from: [Option<Ipv4Addr>; 2]| {
            of || self.confirmed == [None; 2] || claims(s).any(|c| from.contains(&Some(c)))
        };
        let playing = self.state.fine == Fine::Receiving && from.is_some_and(its);
        // Told apart for a short while from its announcement, or from a person's word, on.
        let told = s.at_ms.max(self.accepted_ms.unwrap_or(0));
        let gap = self.heard_ms.is_some_and(|t| told <= t);
        s.over.is_some() && !playing && (gap || self.now_ms.saturating_sub(told) > RENAMED_MS)
    }

    /// Rule 21: the sender last played on path `path`, when that is still sent to `at`.
    fn known_at(&self, path: usize, at: Address) -> Option<Ipv4Addr> {
        // The second path's belongs to the first it was heard with.
        let first = self.paths_at()[0];
        if path == 1 && self.known[0].map(|(a, _)| a) != first {
            return None;
        }
        self.known[path].filter(|(a, _)| *a == at).map(|(_, s)| s)
    }

    /// Rule 21: the senders last played, as the patch keeps them; else the one of the unit it is
    /// known by.
    fn know(&mut self) {
        let first = self.stored.as_ref().map(address);
        self.its_second = None;
        let Some(unit) = self.unit.as_ref() else {
            return;
        };
        if unit.disputed {
            self.known = [None; 2];
            return;
        }
        self.known = match unit.last.as_ref() {
            Some(last) => {
                let second = last.from.1.zip(self.second.as_ref());
                let second = second.map(|(a, s)| (address(s), a));
                [Some((last.at, last.from.0)), second]
            }
            None => [first.zip(unit.from), None],
        };
        // A second port that nothing says was heard with the first (an older engine wrote one
        // with no such check) counts once it is heard paired again, and no sooner.
        let unchecked = self.known[1].is_some() && !unit.last.is_some_and(|l| l.paired);
        let its = unit.last.is_some_and(|l| Some(l.from.0) == unit.from);
        let at = self.known.map(|k| k.map(|(at, _)| at));
        self.its_second = self.known[1]
            .filter(|_| its && !unchecked)
            .map(|(_, a)| (at, a));
        self.paired = !unchecked;
        self.certain = [true, !unchecked];
    }

    /// Rules 20 and 21: it falls silent because it cannot be told who sends, or because another
    /// name has the address: whom it played is not known any more, and an engine started again
    /// is to be no wiser.
    fn dispute(&mut self, acts: &mut Vec<Action>) {
        self.known = [None; 2];
        self.vouched = false;
        (self.its_second, self.accepted) = (None, None);
        let unit = self.unit.clone().unwrap_or_default();
        let disputed = Unit {
            last: None,
            disputed: true,
            accepted: None,
            against: Vec::new(),
            ..unit
        };
        remember_unit(self, disputed, acts);
    }

    /// Rule 22: the address that the unit it is known by sends from, on the first path.
    fn known_unit(&self) -> Option<Ipv4Addr> {
        let unit = self.unit.as_ref().filter(|u| !u.disputed)?;
        unit.from.filter(|_| unit.by.is_some())
    }

    /// Rule 21: who sent the second path of the unit it is known by, where its two are sent to now.
    fn its_second_here(&self) -> Option<Ipv4Addr> {
        let here = self.its_second.filter(|(at, _)| *at == self.paths_at());
        here.map(|(_, a)| a)
    }

    /// Rule 29: the unit a person was asked about and accepted, where the first path is sent to now.
    fn stand_in(&self) -> Option<Ipv4Addr> {
        let unit = self.unit.as_ref().filter(|u| !u.disputed)?;
        let here = unit.accepted.is_some() && unit.accepted == self.paths_at()[0];
        unit.from.filter(|_| here)
    }

    /// Rule 29: of whom a person has said that they are not meant, the newest, for the patch.
    fn answers(&self) -> Vec<Ipv4Addr> {
        let all = self.not_rival.iter().rev().take(MOST_AGAINST);
        all.copied().collect()
    }

    /// Rule 22: whom a person accepted on the second path alone, where that is sent to now.
    fn accepted_here(&self) -> Option<Ipv4Addr> {
        let here = self.accepted.filter(|(at, _)| *at == self.paths_at()[1]);
        here.map(|(_, a)| a)
    }

    /// Rule 21: from where the unit it is known by may send the second path, by all that is known of
    /// it. (That it does, only [`Sub::its_second_here`] and its own address say.)
    fn its_seconds(&self) -> impl Iterator<Item = Ipv4Addr> + '_ {
        let unit = self.unit.as_ref();
        let unit = unit.filter(|u| !u.disputed && u.by.is_some());
        // (One that announces for others sends no stream of theirs.)
        let filters = [&self.stored, &self.second].map(|s| s.as_ref().and_then(|s| s.source));
        let sends = |o: &Ipv4Addr| {
            let other = |a: Option<Ipv4Addr>| a.is_some_and(|a| a != *o);
            !unit.is_some_and(|u| other(u.from)) && !filters.into_iter().any(other)
        };
        let origin = unit.and_then(|u| u.session).map(|(origin, _)| origin);
        let origin = origin.filter(sends);
        let of = [
            self.its_second.map(|(_, a)| a),
            unit.and_then(|u| u.from),
            origin,
        ];
        of.into_iter().flatten()
    }

    /// Whether what plays on the second path may be from the unit it is known by.
    fn is_its_second(&self, a: Ipv4Addr) -> bool {
        self.device_at.contains(&a) || self.its_seconds().any(|b| b == a)
    }

    /// The address its unit was last known to send from.
    fn known_from(&self) -> Option<Ipv4Addr> {
        self.unit.as_ref().and_then(|u| u.from)
    }

    /// Rule 21: whether it is looked for others beside what plays: in doubt, and for as long as
    /// its name is announced there with another address than the one that plays. The very sender
    /// an announcement gives is its own before any other.
    fn looks_on(&self, sources: &[Source]) -> bool {
        let unseen = self.silence.is_some_and(|s| s.started.is_none());
        let plays = self.joined.as_ref().and_then(|j| j.from[0]);
        let instead = plays.is_some() && self.stand_in().is_some_and(|a| Some(a) != plays);
        let asked = self.doubt.is_some() || self.over_to.is_some();
        asked || unseen || instead || self.is_ungiven(sources)
    }

    /// Rule 21: whether what plays gives way to a sender that its own announcement gives. With
    /// two announcements of the name, one confirmed plays on: it may be the other's.
    fn yields(&self, sources: &[Source]) -> bool {
        let one = self.joined.as_ref().is_some_and(|j| {
            let (own, _) = announced_at(self, sources, address(&j.stream));
            own.len() == 1
        });
        let plays = self.joined.as_ref().and_then(|j| j.from[0]);
        let accepted = plays.is_some() && plays == self.stand_in();
        !accepted && self.is_ungiven(sources) && (one || self.confirmed[0].is_none())
    }

    /// Whether its name is announced where it plays, and no announcement gives who plays.
    fn is_ungiven(&self, sources: &[Source]) -> bool {
        let Some(j) = self.joined.as_ref().filter(|j| !j.listening) else {
            return false;
        };
        let Some(a) = j.from[0].filter(|_| j.stream.destination.is_multicast()) else {
            return false;
        };
        let (own, _) = announced_at(self, sources, address(&j.stream));
        let given = own.iter().any(|s| claims(s).any(|c| c == a));
        let described = j.stream.source == Some(a);
        !self.is_bare() && !own.is_empty() && !given && !described
    }

    /// Rule 21: what plays is its own with no doubt: from now on its sender is known.
    fn settle_dispute(&mut self) {
        if let Some(unit) = self.unit.as_mut().filter(|u| u.disputed) {
            // Written with the unit, at the end of the report.
            unit.disputed = false;
            self.unwritten = true;
        }
    }

    /// The addresses of the session's paths, or, with none, of the stored description.
    fn paths_at(&self) -> [Option<Address>; 2] {
        match &self.joined {
            Some(j) => [Some(address(&j.stream)), j.second.as_ref().map(address)],
            None => [
                self.stored.as_ref().map(address),
                self.second.as_ref().filter(|_| self.two_paths).map(address),
            ],
        }
    }

    /// Rule 21: the sender the first path plays now, as a window would hear it.
    fn playing(&self) -> Option<Heard> {
        let j = self.joined.as_ref().filter(|j| !j.listening)?;
        let from = j.from[0].filter(|_| self.state.fine == Fine::Receiving)?;
        // While the second path plays alone, the first's is not heard.
        (self.path_down.is_none_or(|(p, _)| p != 0)).then(|| playing_from(from))
    }

    /// Rule 20: learns which announcements of other names are of its own stream: announced at its
    /// address together with its own, from the same origin and session, and found the other way.
    /// Each counts for as long as it lasts.
    fn learn_aliases(&mut self, sources: &[Source]) {
        self.aliases
            .retain(|(k, placed)| sources.iter().any(|s| s.key == *k && s.placed == *placed));
        // As long as it is announced, in front or behind.
        let held = |k: &str| {
            let mut all = sources
                .iter()
                .flat_map(|s| std::iter::once(s).chain(&s.behind));
            all.any(|s| s.key == k)
        };
        self.named.retain(|k| held(k));
        let sdp = self
            .stored
            .as_ref()
            .filter(|_| self.follow == Some(Follow::Sdp));
        let sdp = sdp.cloned();
        for s in sources.iter().filter(|s| s.stream.name == self.name) {
            if !self.ever && sdp.as_ref().is_some_and(|sdp| !is_as_given(s, sdp)) {
                // Another stream of this name.
                if !self.namesake_said {
                    self.namesake_said = true;
                    self.lines.push(entry!(
                        Warn,
                        Stream,
                        "another {} is announced, at {}:{} by {}; staying at the address of its description",
                        line::name(&self.name), s.stream.destination, s.stream.port, s.stream.origin
                    ));
                }
                continue;
            }
            if self.is_bare() && self.follow != Some(Follow::Address) {
                // Played by its address until now: its own as far as this announcement says.
                let plays = self.joined.as_ref().is_some_and(|j| !j.listening);
                self.doubt = plays.then_some(Doubt {
                    since_ms: self.now_ms,
                    weak: true,
                    newcomer: false,
                });
            }
            self.ever = true;
            if !self.named.contains(&s.key) {
                self.named.push(s.key.clone());
            }
        }
        let own: Vec<&Source> = sources
            .iter()
            .filter(|s| s.stream.name == self.name)
            .collect();
        for s in sources.iter().filter(|s| s.stream.name != self.name) {
            // One that had its name before was renamed, and the other way has not heard of it yet.
            let alias = !self.named.contains(&s.key)
                && own.iter().any(|m| {
                    by_sap(m) != by_sap(s)
                        && session(&m.stream) == session(&s.stream)
                        && same_address(&m.stream, &s.stream)
                });
            let its = (s.key.clone(), s.placed);
            if alias && !self.aliases.contains(&its) {
                self.aliases.push(its);
            }
        }
    }
}

/// The sender of what plays, as a window would hear it.
fn playing_from(from: Ipv4Addr) -> Heard {
    Heard {
        from,
        packets: u32::MAX,
        ssrc: 0,
        sequence: 0,
        timestamp: 0,
    }
}

/// Rule 21: what is known of `at`, where path `path` is sent, with the source filter `filter`.
fn group(
    sub: &Sub,
    sources: &[Source],
    path: usize,
    at: Address,
    filter: Option<Ipv4Addr>,
    now: u64,
) -> Group {
    let (own, others) = announced_at(sub, sources, at);
    let confirmed = sub.confirmed[path];
    // What the sender confirmed is announced by: the announcement it was confirmed under, and, when
    // it is the unit it is known by, that one's.
    let unit = sub.unit.as_ref();
    let unit = unit.filter(|u| {
        let second = sub.its_second_here().filter(|_| path == 1);
        let its = |a| [u.from, second].contains(&Some(a)) || sub.device_at.contains(&a);
        // (On the second path it may play by what is known of it alone, not confirmed there.)
        let there = sub.joined.as_ref().filter(|j| path == 1 && !j.listening);
        let plays = confirmed.map(|(a, _)| a);
        let plays = plays.or_else(|| there.and_then(|j| j.from[1]));
        !sub.device_other && plays.is_some_and(its)
    });
    let ofs = [confirmed.map(|(_, of)| of), unit.and_then(|u| u.session)];
    let under = sub.under.iter().filter(|_| confirmed.is_some());
    let ofs: Vec<(Ipv4Addr, u64)> = ofs.into_iter().flatten().chain(under.copied()).collect();
    let announces = |origin| own.iter().any(|m| m.stream.origin == origin);
    let list = |s: &Source| claims(s).collect::<Vec<Ipv4Addr>>();
    let mut others: Vec<Other> = others
        .iter()
        .map(|o| Other {
            name: match &o.over {
                Some(name) if o.stream.name == sub.name => name.clone(),
                _ => o.stream.name.clone(),
            },
            claims: list(o),
            // The same session, or another of one announcer that announces the old one no more.
            renamed: ofs.iter().any(|of| {
                *of == session(&o.stream) || (of.0 == o.stream.origin && !announces(of.0))
            }) || (unit.is_some() && claims(o).any(|a| sub.device_at.contains(&a))),
            before: false,
        })
        .collect();
    // An announcer that gave the address another name may send that one still, or for another
    // unit: only a sender that its own announcement gives is told, whatever a person says.
    others.extend(own.iter().filter_map(|m| {
        Some(Other {
            name: m.over.clone()?,
            claims: Vec::new(),
            renamed: false,
            before: true,
        })
    }));
    let disputed = sub.unit.as_ref().is_some_and(|u| u.disputed);
    Group {
        bare: sub.is_bare(),
        filter,
        own: (!own.is_empty()).then(|| own.iter().flat_map(|s| list(s)).collect()),
        senders: own.iter().map(|s| sender(&s.stream)).collect(),
        others,
        hint: {
            let mut here = sub.hints.iter().filter(|(a, _)| *a == at);
            here.next().map(|(_, name)| name.clone())
        },
        known: sub.known_at(path, at),
        certain: sub.certain[path],
        // (Whom a person accepted on the second path alone is meant, not who comes on the first.)
        vouched: sub.vouched && sub.accepted_here().is_none(),
        accepted: sub.stand_in().filter(|_| path == 0),
        accepted_waits: sub
            .joined
            .as_ref()
            .is_some_and(|j| j.listening && now.saturating_sub(j.from_ms) < MISSING_AFTER_MS),
        // The device may have another name now, when it was in dispute.
        device: match disputed {
            true => Vec::new(),
            // The unit known is known wherever its stream moves, and after others played.
            false => {
                let unit = sub.known_unit().filter(|_| path == 0);
                let second = sub.its_seconds().chain(sub.accepted_here());
                let second = second.filter(|_| path == 1);
                let device = sub.device_at.iter().copied();
                device.chain(unit).chain(second).collect()
            }
        },
        disputed,
        left: {
            let left = sub.left.iter().map(|(a, _)| *a);
            let back = |a: &Ipv4Addr| {
                own.iter()
                    .any(|s| sender(&s.stream) == *a && sub.is_back(s))
            };
            let another = sub.known_from().filter(|_| sub.another);
            left.filter(|a| !back(a)).chain(another).collect()
        },
        elsewhere: own.is_empty() && sources.iter().any(|s| s.stream.name == sub.name),
        waited: sub
            .newcomer
            .filter(|(_, since, _)| now.saturating_sub(*since) >= NEWCOMER_MS)
            .map(|(a, ..)| a),
        confirmed: confirmed.map(|(a, _)| a),
        alive: own.iter().any(|s| sub.heard_ms.is_none_or(|t| s.at_ms > t)),
    }
}

/// Rule 20: the name that has the address where this subscription is joined (or would be, from
/// its stored description), its own not being announced there, unless what plays is its own.
fn taken_by(sub: &Sub, sources: &[Source], now: u64) -> Option<String> {
    let at = sub.paths_at()[0]?;
    let g = group(sub, sources, 0, at, None, now);
    if g.bare || g.own.is_some() {
        return None;
    }
    // With only its second path heard, the first's sender is as it was.
    let kept = sub.confirmed[0].filter(|_| sub.state.fine == Fine::Receiving);
    let playing = sub.playing().or(kept.map(|(a, _)| playing_from(a)));
    match who::first(&g, playing.as_slice()) {
        Who::Anothers(name) => Some(name),
        _ => None,
    }
}

/// The device at an address, for a subscription known by the device `own`: that one if it is there,
/// else the only one there; None where several are, and nothing tells which of them sends.
fn device_of(devices: &Devices, at: Ipv4Addr, own: Option<&String>) -> Option<String> {
    let there = devices.get(&at)?;
    match own.filter(|own| there.contains(*own)) {
        Some(own) => Some(own.clone()),
        None => there.first().filter(|_| there.len() == 1).cloned(),
    }
}

/// Rule 20: whether the name that has the address of a silent subscription may be its unit's new
/// one: the only one there, told from its old one, and not known to be another device's.
fn renamed(
    sub: &Sub,
    sources: &[Source],
    devices: &Devices,
    names: &[(u32, String)],
) -> Option<Renamed> {
    let name = sub.state.taken.as_ref().filter(|_| !sub.state.untold)?;
    // Another stream of the patch.
    if names.iter().any(|(id, n)| *id != sub.id && n == name) {
        return None;
    }
    let (_, others) = announced_at(sub, sources, sub.paths_at()[0]?);
    if others.iter().any(|o| o.stream.name != *name) {
        return None;
    }
    let was = sub.unit.as_ref();
    // Another stream that was somewhere else, or had another name, before: of this device, maybe,
    // but not this one, unless it is the very session.
    let of = |o: &&Source| was.is_some_and(|u| u.session == Some(session(&o.stream)));
    if others.iter().any(|o| o.placed != o.born && !of(o)) {
        return None;
    }
    let known = was.and_then(|u| u.device.as_ref());
    let same_session = others
        .iter()
        .any(|o| was.is_some_and(|u| u.session == Some(session(&o.stream))));
    let device = others
        .iter()
        .flat_map(|o| claims(o))
        .find_map(|a| device_of(devices, a, known));
    match (known, device.as_ref()) {
        (Some(a), Some(b)) if a != b => None,
        (Some(_), Some(_)) => Some(Renamed::SameDevice),
        _ if same_session => Some(Renamed::SameSession),
        _ => Some(Renamed::Unknown),
    }
}

/// Rule 21: the sender that one of its own announcements gives and another name's does not, heard
/// beside the one that plays (`from`), which none gives.
fn yields_to(g: &Group, from: Option<Ipv4Addr>, heard: &[Heard]) -> Option<Ipv4Addr> {
    let own = g
        .own
        .as_ref()
        .filter(|own| !own.contains(&from.unwrap_or(own[0])))?;
    let theirs = |a: &Ipv4Addr| g.others.iter().any(|o| o.claims.contains(a));
    let mut given = heard.iter().map(|h| h.from).filter(|a| own.contains(a));
    given.find(|a| !theirs(a))
}

/// Rule 21: tells each join made in this call whom it is to take, or to listen; stops a session
/// whose sender is not its own any more; and takes in a new window of listening.
fn settle(
    sub: &mut Sub,
    sources: &[Source],
    devices: &Devices,
    look: Option<&Look>,
    now: u64,
    acts: &mut Vec<Action>,
) {
    sub.now_ms = now;
    sub.locate(devices, sources);
    // Kept in the patch, so that an engine started again does not play it for its own.
    if let Some(unit) = sub.unit.clone().filter(|u| u.refused != sub.another) {
        let refused = sub.another;
        remember_unit(sub, Unit { refused, ..unit }, acts);
    }
    let device = sub.unit.as_ref().and_then(|u| u.device.as_ref());
    let plays = sub.confirmed[0].and_then(|(a, _)| device_of(devices, a, device));
    sub.device_other = matches!((device, plays), (Some(known), Some(plays)) if *known != plays);
    let Some(j) = sub.joined.as_ref() else {
        return;
    };
    let id = sub.id;
    // A join this has not told yet whom to take.
    let joined_now = acts.iter().any(
        |a| matches!(a, Action::Join { id: i, listen: false, from: [None, None], .. } if *i == id),
    );
    let paths = [Some(&j.stream), j.second.as_ref()];
    let receiving = sub.state.fine == Fine::Receiving;
    let at = address(&j.stream);
    let groups = [0, 1].map(|p| {
        let s = paths[p]?;
        Some(group(sub, sources, p, address(s), s.source, now))
    });
    let one = groups[0].as_ref().expect("a first path");
    let multicast = at.0.is_multicast();
    let twice = paths[1].is_some_and(|s| s.destination.is_multicast());
    let frames = j.stream.frames_per_packet;
    let steady =
        |list: &[Heard]| -> Vec<Heard> { list.iter().filter(|h| h.is_steady()).copied().collect() };
    let look = look.filter(|l| l.number != 0 && l.number != j.look && !joined_now);
    // Nothing comes from whom it was told to take: the session stays with that one for as long as
    // it would be played if it sent again, and who sends is listened to beside it.
    let since = j.last_packet_ms.unwrap_or(0).max(j.from_ms);
    let silent =
        !receiving && !j.listening && !joined_now && now.saturating_sub(since) > MISSING_AFTER_MS;
    let keeps = || {
        let played = [0, 1].map(|p: usize| {
            let (a, g) = j.from[p].zip(groups[p].as_ref())?;
            if p == 1 && j.from[0].is_some() && !silent {
                // It sends the first's packets: only another name alone speaks against it. (After
                // a silence it may come back alone.)
                return Some(g.bare || g.own.is_some() || g.others.is_empty());
            }
            let mut g = g.clone();
            g.known = Some(a);
            if receiving {
                g.filter = None;
            } else {
                g.confirmed = None;
            }
            Some(who::first(&g, &[playing_from(a)]) == Who::Play(a))
        });
        played.contains(&Some(true)) && !played.contains(&Some(false))
    };

    // Whom the session is to take now: as it does (`None`), or these; both none: listen.
    let mut next: Option<[Option<Ipv4Addr>; 2]> = None;
    let (mut over, mut doubt) = (false, sub.doubt);
    let mut said: Option<Who> = None;
    let mut said_second: Option<Who> = None;
    // The first path's sender, where its description's filter named another.
    let mut moved: Option<Ipv4Addr> = None;
    // One that its announcement gives, on the first path beside the second's that plays on.
    let mut beside: Option<Ipv4Addr> = None;
    if !multicast {
        if joined_now {
            next = Some([None; 2]);
        }
    } else if joined_now {
        // A session made again goes on with its senders while they send; a new one listens. A
        // filter is the sender.
        let sends = j
            .last_packet_ms
            .is_some_and(|t| now.saturating_sub(t) <= 1_000);
        let mut from = match sends && keeps() {
            true => j.from,
            false => [None; 2],
        };
        for (p, s) in paths.iter().enumerate() {
            if let (Some(a), true) = (s.and_then(|s| s.source), from[p].is_some()) {
                from[p] = Some(a);
            }
        }
        // A second path that is somewhere else now is looked at first.
        if groups[1].as_ref().and_then(|g| g.filter.or(g.known)) != from[1] {
            from[1] = None;
        }
        next = Some(from);
    } else if let Some(playing) = sub.playing().filter(|_| !j.listening) {
        // What plays, by what is announced now.
        let mut kept = one.clone();
        // The session keeps the filter it has while it plays.
        kept.filter = None;
        kept.known = Some(playing.from);
        match who::first(&kept, &[playing]) {
            Who::Play(a) if a == playing.from => {}
            other => {
                next = Some([None; 2]);
                said = Some(other);
            }
        }
    } else if let (true, false, Some(from), Some(two)) =
        (receiving, j.listening, j.from[1], groups[1].as_ref())
    {
        // The second path alone.
        let mut kept = two.clone();
        (kept.filter, kept.known) = (None, Some(from));
        // With another name announced there too, only the one known, or given, plays on: the
        // address of a second port is in no announcement that would tell whose it is.
        let with = j.from[0].unwrap_or(from);
        let own = |a| two.own.as_ref().is_some_and(|own| own.contains(&a));
        let theirs = |a| !own(a) && two.others.iter().any(|o| o.claims.contains(&a));
        let its_second = sub.its_second_here() == Some(from);
        let unit = sub.known_unit().filter(|_| its_second);
        let accepted = sub.accepted_here() == Some(from);
        let known = [with, from].into_iter().any(|a| {
            own(a)
                || its_second
                || sub.known_unit() == Some(a)
                || sub.accepted_here() == Some(a)
                || sub.device_at.contains(&a)
        });
        let anothers = theirs(with) || theirs(from) || unit.is_some_and(theirs);
        if two.others.iter().any(|o| !o.before) && (anothers || !known) {
            kept.confirmed = None;
        } else if two.own.is_some()
            && !anothers
            && (its_second || sub.known_unit() == Some(from) || accepted)
        {
            kept.confirmed = Some(from);
        }
        if who::first(&kept, &[playing_from(from)]) != Who::Play(from) {
            next = Some([None; 2]);
        }
    } else if !receiving && !j.listening && j.from != [None; 2] && !keeps() {
        // It stopped, or it has not begun yet, and what is announced now speaks against it.
        next = Some([None; 2]);
    }
    if let (None, Some(look)) = (&next, look) {
        let heard = [steady(&look.paths[0]), steady(&look.paths[1])];
        let two = groups[1].as_ref().filter(|_| twice);
        // Whom a person accepted while it played on the second path alone, as it does now.
        let first_down = sub.path_down.is_some_and(|(p, _)| p == 0);
        let accepted_alone = two.is_some()
            && (first_down || j.from[0].is_none())
            && j.from[1].is_some()
            && j.from[1] == sub.accepted_here();
        if j.listening || silent {
            let (from, first) = match two {
                Some(two) => who::both([one, two], [&heard[0], &heard[1]], frames),
                None => match who::first(one, &heard[0]) {
                    Who::Play(a) => ([Some(a), None], Who::Play(a)),
                    other => ([None; 2], other),
                },
            };
            let waits = silent && from[0] == j.from[0] && (from[1].is_none() || from == j.from);
            if from != [None; 2] && !waits {
                next = Some(from);
                let untold = from[0].filter(|a| !one.bare && !who::is_certain(one, *a));
                // In the place of the one known, or after a dispute; else it is the first.
                let newcomer_at =
                    |g: &Group, a| g.waited == Some(a) && (g.known.is_some() || g.disputed);
                let newcomer = |a| newcomer_at(one, a);
                doubt = untold.map(|a| Doubt {
                    since_ms: now,
                    weak: one.own.is_none() || newcomer(a),
                    newcomer: newcomer(a),
                });
                // The second path alone, by nothing but its name announced there.
                let alone = from[1].filter(|_| from[0].is_none()).zip(two);
                if let Some((b, g)) = alone.filter(|(b, g)| !g.bare && !who::is_certain(g, *b)) {
                    doubt = Some(Doubt {
                        since_ms: now,
                        weak: newcomer_at(g, b),
                        newcomer: newcomer_at(g, b),
                    });
                }
            } else if from == [None; 2] {
                // Nobody on the first path: why whoever sends on the second is not played.
                let two = two.filter(|_| first == Who::Nobody && heard[0].is_empty());
                match two.map(|g| who::first(g, &heard[1])) {
                    // A guess, and its name is not announced there.
                    Some(Who::Play(a)) => said_second = Some(Who::Elsewhere(a)),
                    who => said_second = who.filter(|w| *w != Who::Nobody),
                }
                said = Some(first);
            }
        } else if let Some(a) = sub
            .over_to
            .filter(|a| heard[0].iter().any(|h| h.from == *a))
        {
            // Rule 29: a person changed over to it.
            let twin = two.and_then(|g| who::second(g, [&heard[0], &heard[1]], Some(a), frames));
            next = Some([Some(a), twin]);
            (doubt, sub.over_to) = (None, None);
        } else if let Some(a) =
            yields_to(one, j.from[0], &heard[0]).filter(|_| sub.yields(sources) && !accepted_alone)
        {
            let twin = two.and_then(|g| who::second(g, [&heard[0], &heard[1]], Some(a), frames));
            next = Some([Some(a), twin]);
            doubt = None;
        } else if let Some(two) = two {
            // One path of two is closed or down.
            match j.from {
                // Down: silent, or it brings another stream than the second, which is played.
                [Some(a), had] if !first_down => {
                    let found = who::second(two, [&heard[0], &heard[1]], Some(a), frames);
                    let there = heard[0].iter().any(|h| h.from == a);
                    if there && found.is_some() && found != had {
                        next = Some([Some(a), found]);
                        over = true;
                    }
                }
                [_, Some(b)] => {
                    // The one that sends the same on the first path is its own too; another one
                    // only when it is told there and `b` was never confirmed.
                    // So is one its announcement gives in the place of the filter's, if it sends the
                    // same: that filter is kept while a path plays. (Not one a controller set.)
                    let who = who::first(one, &heard[0]);
                    let who = match who {
                        Who::Moved(_) if sub.filter_set[0] => Who::Nobody,
                        who => who,
                    };
                    if let Who::Play(a) | Who::Moved(a) = who {
                        let same = who::second(two, [&heard[0], &heard[1]], Some(a), frames);
                        over = same == Some(b);
                        let unsure = sub.confirmed[1].is_none() || sub.doubt.is_some();
                        // One that no announcement gives, while the only announcement of the name on the
                        // first path gives another, which is heard to send something else. (Where that
                        // is for the second path too, only when its own second path is heard beside.)
                        let gives = |n| two.own.as_ref().is_some_and(|own| own.contains(&n));
                        let ungiven = who == Who::Play(a)
                            && !one.bare
                            && (j.from[0].is_none() || accepted_alone)
                            && one.senders == [a]
                            && heard[1].iter().any(|h| h.from == b)
                            && (same.is_some() || !gives(a))
                            && !over
                            && !gives(b)
                            && two.filter != Some(b);
                        // The unit known plays on. Whom a person accepted does too, and that is said.
                        let known = sub.is_its_second(b);
                        beside = (ungiven && accepted_alone && !known).then_some(a);
                        let told = unsure && who::is_told(one, a);
                        let yields =
                            who == Who::Play(a) && !accepted_alone && (told || ungiven && !known);
                        if (over || yields) && j.from != [Some(a), same] {
                            next = Some([Some(a), same]);
                            moved = (who == Who::Moved(a)).then_some(a);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    // Who has been heard there alone, for how long.
    if let (true, Some(look)) = (j.listening || silent, look) {
        let mut heard = steady(&look.paths[0]);
        if heard.is_empty() && twice {
            heard = steady(&look.paths[1]);
        }
        sub.newcomer = match (heard.as_slice(), sub.newcomer) {
            ([one], Some((a, since, _))) if a == one.from => Some((a, since, now)),
            ([one], _) => Some((one.from, now, now)),
            (_, held) => held.filter(|(_, _, t)| now.saturating_sub(*t) <= MISSING_AFTER_MS),
        };
    }
    if let Some(look) = look {
        let (stream, listens) = (j.stream.clone(), j.listening);
        let plays = next.unwrap_or(j.from)[0];
        let heard = steady(&look.paths[0]);
        let ungiven = next.is_none() && !listens && sub.is_ungiven(sources);
        sub.rival = yields_to(one, plays, &heard).filter(|_| ungiven).or(beside);
        let stand_in = sub
            .stand_in()
            .filter(|a| plays.is_some() && plays != Some(*a));
        sub.back = stand_in.filter(|a| heard.iter().any(|h| h.from == *a));
        sub.start_seen(&heard, plays, &stream);
    }
    let Some(j) = sub.joined.as_ref() else {
        return;
    };
    let number = look.map(|l| l.number);
    let (at_ms, first) = (j.at_ms, said);
    let before = one.others.iter().all(|o| o.before);
    let second_at = groups[1].as_ref().zip(j.second.as_ref());
    let second_at = second_at.map(|(g, s)| (address(s), g.others.iter().all(|o| o.before)));
    if let Some(who) = first {
        let untold = matches!(who, Who::Anothers(_) | Who::Several(_));
        match said_second.zip(second_at) {
            Some((who, (at, before))) => sub.say_who(who, before, at),
            None => sub.say_who(who, before, at),
        }
        if untold {
            sub.dispute(acts);
        }
    }
    if silent {
        sub.confirmed = [None; 2];
    }
    let Some(from) = next else {
        if let (Some(j), Some(number)) = (sub.joined.as_mut(), number) {
            j.look = number;
        }
        return;
    };
    let listen = multicast && from == [None; 2];
    if !joined_now {
        // A first session, or one that takes the place of what was silent, is still the join it
        // was, for when it is missing.
        if !over {
            sub.unwatch_paths();
        }
        if let (Some(j), Some(a)) = (sub.joined.as_mut(), moved) {
            j.stream.source = Some(a);
        }
        sub.restart(acts, now, false);
        if let Some(j) = sub.joined.as_mut().filter(|_| !receiving) {
            j.at_ms = at_ms;
        }
    }
    sub.doubt = doubt.filter(|_| !listen);
    let doubted = sub.doubt.is_some();
    for (had, a) in sub.confirmed.iter_mut().zip(from) {
        *had = had.filter(|(b, _)| receiving && a == Some(*b));
    }
    if let Some(j) = sub.joined.as_mut() {
        (j.listening, j.from, j.look, j.from_ms) = (listen, from, 0, now);
        j.watch = doubted;
    }
    let watch = sub.looks_on(sources);
    if let Some(j) = sub.joined.as_mut() {
        j.watch = watch;
    }
    for a in acts.iter_mut() {
        if let Action::Join {
            id: i,
            listen: l,
            watch: w,
            from: f,
            over_running,
            ..
        } = a
        {
            if *i == id {
                (*l, *w, *f, *over_running) = (listen, watch, from, over && !listen);
            }
        }
    }
}

impl Sub {
    /// Rule 21: why nobody is played, said when it changes and shown while it lasts.
    fn say_who(&mut self, mut who: Who, before: bool, at: Address) {
        let now = self.now_ms;
        let another = self.known_from().filter(|_| self.another);
        let another = |a| another == Some(a);
        self.moved = match who {
            // (Of `Left`, DNS-SD has found the device: there is nothing to wait for.)
            Who::Moved(a) => self.moved.filter(|(b, _)| *b == a).or(Some((a, now))),
            _ => None,
        };
        if self
            .moved
            .is_some_and(|(_, since)| now.saturating_sub(since) < MOVED_SAID_MS)
        {
            who = Who::Nobody;
        }
        let name = line::name(&self.name);
        let to = entry!(Warn, Stream, "sends to its address ({}:{})", at.0, at.1);
        let (stranger, line) = match who {
            Who::Play(_) => return,
            Who::Nobody => (None, "".into()),
            Who::NotYet(a) => (
                Some(Stranger::NotYet(a)),
                entry!(
                    Warn,
                    Stream,
                    "not played yet: {} {}, and nothing says yet that it is {}; played once it has sent for {} s, if no other name is announced there",
                    a,
                    to,
                    name,
                    NEWCOMER_MS / 1000
                ),
            ),
            Who::Elsewhere(a) => (
                Some(Stranger::Elsewhere(a)),
                entry!(Warn, Stream, "not played: {} {}, and nothing says that it is {}", a, to, name),
            ),
            Who::Moved(a) => (
                Some(Stranger::Moved(a)),
                entry!(Warn, Stream, "not played: {} is announced from another address, {}, which sends, and nothing tells whether it is the same device", name, a),
            ),
            Who::Left(a) if another(a) => (
                Some(Stranger::Another(a)),
                entry!(Warn, Stream, "not played: {} {}, and it is another device than the one that sent {}", a, to, name),
            ),
            Who::Left(a) => (
                Some(Stranger::Left(a)),
                entry!(Warn, Stream, "not played: {} {}, and the device that sent {} is found at another address", a, to, name),
            ),
            Who::Several(a) => (
                Some(Stranger::Several(a)),
                entry!(Warn, Stream, "not played: {} is one of several that {}, and nothing tells which is {}", a, to, name),
            ),
            Who::Anothers(other) if before => (
                Some(Stranger::Before(other.clone())),
                entry!(Warn, Stream, "not played: its address was {}'s before, and nothing tells which of them sends", line::name(&other)),
            ),
            Who::Anothers(other) => (
                Some(Stranger::Contested(other.clone())),
                entry!(Warn, Stream, "not played: {} is announced at its address too, and nothing tells which of them sends", line::name(&other)),
            ),
        };
        if self.state.stranger != stranger {
            self.state.stranger = stranger;
            if !line.is_empty() {
                self.say(line);
            }
        }
    }

    /// Rules 20 and 21: takes in what plays: the senders last heard, whether the first is
    /// confirmed as its own, and who else has its address.
    fn heard_playing(&mut self, sources: &[Source], report: &Report) {
        let Some(j) = self.joined.as_ref().filter(|j| !j.listening) else {
            return;
        };
        let at = address(&j.stream);
        let second = j.second.as_ref().map(address);
        let (from, both) = (
            j.from,
            matches!(&report.second_path, SecondPath::Played { paths } if *paths == [PathState::Active; 2]),
        );
        let one_down = matches!(
            &report.second_path,
            SecondPath::Played { paths } if paths[0] != PathState::Active
        );
        self.state.stranger = None;
        self.newcomer = None;
        (self.person_moved, self.moved) = (None, None);
        self.last_from = from[0].or(from[1]);
        let its = from[0].is_some() && from[0] == self.known_from();
        if let Some(silence) = self.silence.as_mut().filter(|_| its) {
            silence.back_ms.get_or_insert(self.now_ms);
        }
        let now = self.now_ms;
        let played = self.plays_since.filter(|(a, f, _)| (*a, *f) == (at, from));
        let (.., since) = *self.plays_since.insert(played.unwrap_or((at, from, now)));
        if self.under_of != self.last_from {
            // Another sender. A session joined anew with the same one is no end of it.
            (self.under_of, self.under) = (self.last_from, Vec::new());
        }
        let (mut other, mut sure_first) = (None, false);
        // The unit it was known by before a dispute, from the address it had, and its own session
        // announced there.
        let unit = self.unit.clone().unwrap_or_default();
        let returned = |a: Ipv4Addr, own: &[&Source]| {
            unit.from == Some(a) && own.iter().any(|s| unit.session == Some(session(&s.stream)))
        };
        for (p, at) in [Some(at), second].into_iter().enumerate() {
            let (Some(at), Some(a)) = (at, from[p]) else {
                continue;
            };
            if (p == 0 && one_down) || (p == 1 && !both && !one_down) {
                continue;
            }
            let (own, others) = announced_at(self, sources, at);
            let given = own.iter().find(|s| claims(s).any(|c| c == a));
            // Announced together with another name, only one its own gives is confirmed.
            // One that no announcement gives has to have sent for as long as another unit's own
            // announcement may take; and one that took the place of the one known, with an
            // announcement that may be that one's, until its name is announced anew.
            let weak = self.doubt.is_some_and(|d| {
                let anew = own.iter().any(|s| s.at_ms >= d.since_ms);
                (d.weak && !d.newcomer)
                    || (d.newcomer && !anew && !returned(a, &own))
                    || self.now_ms.saturating_sub(d.since_ms) < NEWCOMER_MS
            }) || self.now_ms.saturating_sub(since) < NEWCOMER_MS;
            if given.is_some() && (p == 0 || from[0].is_none()) {
                self.doubt = None;
            }
            // Whether it is known from now on: nothing speaks against it, and something for it.
            let over = own.iter().any(|m| m.over.is_some()) && given.is_none();
            let shared = !others.is_empty() || over;
            let vouched = self.vouched && !shared;
            // The word is used up: it stands in the unit known, or another name outweighs it.
            self.vouched = false;
            let known = self.known_at(p, at) == Some(a);
            // Confirmed: never by time. A source filter in the description is a person's word.
            let described = [&self.stored, &self.second][p].as_ref();
            let filter = described.is_some_and(|s| address(s) == at && s.source == Some(a));
            let certain = !shared
                && (given.is_some()
                    || vouched
                    || filter
                    || (known && self.certain[p])
                    || (p == 0 && self.known_unit() == Some(a))
                    || self.device_at.contains(&a)
                    || (returned(a, &own) && !weak)
                    || (p == 1 && both && sure_first));
            if p == 0 {
                sure_first = certain;
            }
            // Whoever has its place for that long is who played last, and no more.
            let played = certain || (!shared && !own.is_empty() && !weak);
            if played && !known {
                if p == 0 {
                    // Another unit's: its second path is not the one known.
                    self.known[1] = None;
                }
                self.known[p] = Some((at, a));
                self.certain[p] = false;
            }
            if p == 0 && known && !self.paired && self.known[1].map(|(_, b)| b) != from[1] {
                // Who was heard there alone meanwhile was another, or may have been.
                self.known[1] = None;
            }
            if p == 1 && self.known[1] == Some((at, a)) {
                // One heard alone, or with another than the first path's known, is not that one's.
                let first = self.known[0].map(|(_, a)| a);
                let with = first.is_some() && from[0] == first;
                self.paired = with || first == Some(a) || self.paired && known && !both;
            }
            if certain {
                self.certain[p] = true;
                self.strange = None;
                self.settle_dispute();
            }
            if vouched {
                self.doubt = None;
            }
            if let Some(s) = given.or(own.first().filter(|_| !shared && !weak)) {
                self.confirmed[p] = Some((a, session(&s.stream)));
            }
            match given {
                Some(_) => self.under.clear(),
                // From the first moment on: the one it is may be gone before it is confirmed.
                None => {
                    for of in own.iter().map(|m| session(&m.stream)) {
                        if !self.under.contains(&of) {
                            self.under.push(of);
                        }
                    }
                }
            }
            other = other.or(others.first().map(|o| o.stream.name.clone()));
        }
        // What the first path's sender is, the second's is: it sends the same packets.
        if both && self.confirmed[1].is_none() {
            let of = self.confirmed[0].map(|(_, of)| of);
            self.confirmed[1] = from[1].zip(of);
        }
        let other = other.filter(|_| !self.is_bare());
        if self.state.shared != other {
            if let Some(other) = &other {
                self.say(entry!(
                    Warn,
                    Stream,
                    "{} is announced at its address too; playing on",
                    line::name(other)
                ));
            }
            self.state.shared = other;
        }
    }
}

/// Rule 22: weighs the unit it plays against the one it is known by.
fn weigh_unit(
    sub: &mut Sub,
    sources: &[Source],
    devices: &Devices,
    now_ms: u64,
    acts: &mut Vec<Action>,
) {
    let from = sub.joined.as_ref().and_then(|j| j.from[0]);
    let person = sub.unit.as_ref().is_some_and(|u| u.by == Some(By::Person));
    // On the second path alone it may be there by its second port's address.
    let second = sub.joined.as_ref().and_then(|j| j.from[1]);
    let second = second.filter(|_| from.is_none());
    let its_own = [
        sub.known_unit(),
        sub.its_second_here().filter(|_| second.is_some()),
    ];
    let its = person && from.or(second).is_some_and(|a| its_own.contains(&Some(a)));
    // Rule 22: at its address, after a silence, maybe another one.
    let stands_in = from.is_some_and(|a| sub.is_stand_in(a, devices, sources));
    if its && !stands_in && sub.state.fine == Fine::Receiving {
        sub.recognised();
    }
    let Some(j) = sub.joined.as_ref() else {
        return;
    };
    if sub.state.fine != Fine::Receiving {
        return;
    }
    let first = address(&j.stream);
    if sub.is_bare() {
        // Rule 21: whoever sends is right; which name that is, is said.
        let sender = j.from[0];
        let heard = sources
            .iter()
            .find(|s| is_at(s, first) && sender.is_some_and(|a| claims(s).any(|c| c == a)))
            .map(|s| s.stream.name.clone());
        if heard.is_some() && heard != sub.heard_name {
            let name = heard.as_deref().unwrap_or_default();
            if name != sub.name {
                sub.say(entry!(
                    Info,
                    Stream,
                    "played by its address: {} is announced there",
                    line::name(name)
                ));
            }
            sub.heard_name = heard;
        }
        let since = *sub.unannounced_since.get_or_insert(now_ms);
        if !sub.unannounced_said && now_ms.saturating_sub(since) >= UNANNOUNCED_MS {
            sub.unannounced_said = true;
            sub.say("played by its address alone: which device sends there cannot be checked");
        }
        return;
    }
    let from = j.from[0];
    // Nothing is learned of a sender in doubt. (Of a unicast stream none is told.)
    let at = [Some(first), j.second.as_ref().map(address)];
    let sure =
        |p: usize| sub.certain[p] && at[p].is_some_and(|at| sub.known_at(p, at) == j.from[p]);
    let multicast = j.stream.destination.is_multicast();
    // The second path alone: an announcement of its name gives it there, or it is the address the
    // unit known sends from. Never the time it has played.
    let second = j.from[1].filter(|_| from.is_none());
    let plays_known = |b| [sub.known_unit(), sub.its_second_here()].contains(&Some(b));
    let given = second.zip(at[1]).is_some_and(|(b, at)| {
        let (own, _) = announced_at(sub, sources, at);
        own.iter().any(|s| claims(s).any(|c| c == b)) || plays_known(b)
    });
    let known = from.is_some() && from == sub.known_unit();
    let told = known || from.is_some() && sure(0) || j.from[1].is_some() && sure(1) || given;
    // Where what plays is sent: the first path's address, or the second's while that plays alone.
    let here = at[1].filter(|_| from.is_none()).unwrap_or(first);
    let (own, others) = announced_at(sub, sources, here);
    if multicast && !others.is_empty() && sub.state.shared.is_some() {
        // Alert 29 says that.
        return;
    }
    let rival = sub.rival.filter(|b| !sub.not_rival.contains(b));
    if let (Some(a), Some(b)) = (from.or(j.from[1]), rival) {
        // It may be the other announcement's; or a unit renamed or replaced, whose old one stands.
        let line = entry!(
            Warn,
            Stream,
            "{} plays, which no announcement gives, and {} sends too, which {} is announced from",
            a,
            b,
            line::name(&sub.name)
        );
        let text = line.clone();
        if sub.state.replaced.as_ref() != Some(&text) {
            sub.unconfirmed = true;
            sub.set_flag(|f| &mut f.unit_replaced, true, line);
            sub.state.replaced = Some(text);
        }
        return;
    }
    if multicast && !told {
        if let Some(a) = from.or(j.from[1]) {
            let own = !own.is_empty();
            let gives = |s: &StreamInfo| s.origin == a || s.source == Some(a);
            let given = [&sub.stored, &sub.second].into_iter().flatten().any(gives);
            let known = sub.unit.as_ref().and_then(|u| u.device.as_ref());
            let device = device_of(devices, a, known);
            let same = device.is_some() && device.as_ref() == known;
            sub.doubted(a, own, given, same);
            if from.is_none() {
                end_dispute(sub, sources, first, acts);
            }
        }
        return;
    }
    let last = sub.known[0].filter(|_| from.is_some()).map(|(at, a)| Last {
        at,
        from: (a, sub.known[1].filter(|_| sub.paired).map(|(_, b)| b)),
        paired: sub.known[1].is_some() && sub.paired,
    });
    if let (true, None, Some(b)) = (multicast, from, j.from[1]) {
        // Only the second path plays: its unit is the one known when the two were heard together,
        // when its session is announced there, or by its device ID.
        let unit = sub.unit.clone().unwrap_or_default();
        let twin = unit
            .last
            .filter(|l| l.at == first)
            .is_some_and(|l| Some(l.from.0) == unit.from && l.from.1 == Some(b));
        let (own, _) = at[1].map_or_else(Default::default, |at| announced_at(sub, sources, at));
        // By the announcement that gives it.
        let gives = |s: &&&Source| claims(s).any(|c| c == b);
        let given = own.iter().find(gives).map(|s| session(&s.stream));
        // (Not where the unit known sends from an address that this one does not give.)
        let from_there = |a| {
            own.iter()
                .find(gives)
                .is_some_and(|s| claims(s).any(|c| c == a))
        };
        let its = given.is_some() && unit.session == given && unit.from.is_none_or(from_there);
        let device = device_of(devices, b, unit.device.as_ref());
        let same = device.is_some() && device == unit.device;
        let its_own = [sub.known_unit(), sub.its_second_here(), sub.accepted_here()];
        let same = same || its_own.contains(&Some(b));
        let at = at[1].filter(|_| sub.certain[1]);
        if unit.is_known() && !(twin || its || same) {
            sub.doubted(b, false, false, false);
            end_dispute(sub, sources, first, acts);
            return;
        }
        if unit.is_known() {
            sub.recognised();
            if twin || its || device.is_some() && device == unit.device {
                sub.its_second = at.map(|at| ([Some(first), Some(at)], b)).or(sub.its_second);
            }
            // A dispute that is over is so in the patch too.
            if let Some(unit) = sub.unit.clone().filter(|_| sub.unwritten) {
                remember_unit(sub, unit, acts);
            }
            return;
        }
        if !unit.is_known() {
            // Its address on the first path is not known yet; the announcement that gives it is.
            let its = own.iter().find(|s| claims(s).any(|c| c == b));
            let learned = its.map(|s| Unit {
                device,
                session: Some(session(&s.stream)),
                by: Some(By::Announcement),
                ..Unit::default()
            });
            sub.confirm("it is told to be its own");
            if let Some(learned) = learned {
                sub.its_second = at.map(|at| ([Some(first), Some(at)], b));
                remember_unit(sub, learned, acts);
            }
            return;
        }
    }
    // The announcement of the sender heard, else the one followed.
    let (own, _) = announced_at(sub, sources, first);
    let source = own
        .iter()
        .find(|s| from.is_some_and(|a| claims(s).any(|c| c == a)))
        .or_else(|| own.iter().find(|s| Some(&s.key) == j.key.as_ref()));
    let known_by = sub
        .unit
        .as_ref()
        .filter(|u| u.is_known() && !sub.accept_next);
    sub.unannounced_since = None;
    let claimed = from.is_some_and(|a| source.is_some_and(|s| claims(s).any(|c| c == a)));
    // The sender it is known by, which nothing announces now: what is announced under the name is
    // another's, and says nothing of this one.
    // And whom a person accepted is that one still, whatever session it is announced by.
    let the_known = known_by
        .filter(|_| !stands_in)
        .filter(|u| from.is_some() && u.from == from && (!claimed || u.by == Some(By::Person)));
    // With nothing announced: the description's, when that gives the sender.
    let gives = |s: &&StreamInfo| from.is_some_and(|a| s.origin == a || s.source == Some(a));
    let described = source.map(|s| &s.stream);
    let described = described.or(Some(&j.stream).filter(gives));
    let filtered = from.is_some() && j.stream.source == from;
    let Some(sender) = from.or(described.map(|d| d.origin)) else {
        return;
    };
    let own_device = sub.unit.as_ref().and_then(|u| u.device.as_ref());
    // Of a stand-in, neither DNS-SD's word of the device from before nor its session says anything.
    let known_as = sub.unit.as_ref().and_then(|u| u.session);
    let now = Unit {
        device: match stands_in {
            true => devices.get(&sender).and_then(|ids| {
                let mut others = ids.iter().filter(|id| Some(*id) != own_device);
                others.next().filter(|_| others.next().is_none()).cloned()
            }),
            false => device_of(devices, sender, own_device),
        },
        from,
        session: described
            .map(session)
            .filter(|s| !stands_in || Some(*s) != known_as),
        last,
        disputed: false,
        refused: false,
        // A source filter in a description that nobody announces is a person's word too.
        by: Some(if sub.accept_next || (source.is_none() && filtered) {
            By::Person
        } else {
            By::Announcement
        }),
        accepted: (sub.accept_next && sub.asked).then_some(first),
        against: match sub.accept_next && sub.asked {
            true => sub.answers(),
            false => Vec::new(),
        },
    };
    let likeness = known_by.map(|u| match the_known {
        Some(u) => {
            let session = now.session.filter(|_| claimed).or(u.session);
            let device = u.device.clone().or(now.device.clone());
            let same = u.clone();
            (
                Likeness::Same,
                Unit {
                    last,
                    session,
                    device,
                    ..same
                },
            )
        }
        None => {
            let mut updated = u.updated(&now);
            // Another announcer's session, which does not give the sender, is not its own.
            let other = described.map(|d| d.origin);
            if !claimed && u.session.is_some_and(|(o, _)| Some(o) != other) {
                updated.session = u.session;
            }
            (u.like(&now), updated)
        }
    });
    let known = known_by.is_some();
    sub.confirm("it is told to be its own");
    let likeness = likeness.filter(|_| !stands_in).or_else(|| {
        let another = now.device.is_some();
        let like = if another {
            Likeness::Other
        } else {
            Likeness::Unknown
        };
        (stands_in && known).then(|| (like, now.clone()))
    });
    let kept = match likeness {
        None => now,
        Some((Likeness::Same, updated)) => {
            sub.recognised();
            updated
        }
        // Rule 24: alert 33 says it, of what plays from the address its own unit had.
        Some((Likeness::Unknown, _))
            if sub.elsewhere.is_some()
                && from.is_some()
                && from == sub.unit.as_ref().and_then(|u| u.from) =>
        {
            sub.recognised();
            let known = sub.unit.clone().unwrap_or_default();
            remember_unit(sub, Unit { last, ..known }, acts);
            return;
        }
        Some((other, _)) => {
            let was = sub.unit.as_ref().map(Unit::words);
            let what = match other {
                Likeness::Other => "another unit has the name",
                _ => "a unit that cannot be told to be the same has the name",
            };
            let was = entry!(Info, Stream, "was {}", was);
            let units = entry!(Warn, Stream, "{}, {}", now.words(), was);
            let line = entry!(Warn, Stream, "unit replaced: {}: {}", what, units);
            sub.set_flag(|f| &mut f.unit_replaced, true, line);
            sub.state.replaced = Some(units);
            // The unit it is known by stays, until this one is accepted; whom it played goes on.
            let known = sub.unit.clone().unwrap_or_default();
            let accepted = known.accepted.filter(|at| *at == first);
            let known = Unit { accepted, ..known };
            remember_unit(sub, Unit { last, ..known }, acts);
            return;
        }
    };
    (sub.accept_next, sub.asked) = (false, false);
    // Rule 29: the word was for where the stream was sent then.
    let accepted = kept.accepted.filter(|at| *at == first);
    let against = kept.against.clone();
    let against = accepted.map(|_| against).unwrap_or_default();
    let kept = Unit {
        accepted,
        against,
        ..kept
    };
    remember_unit(sub, kept, acts);
    let its = from.is_some() && from == sub.known_unit() && from == sub.known[0].map(|(_, a)| a);
    if let Some(second) = sub.known[1].filter(|_| its && sub.certain[1] && sub.paired) {
        sub.its_second = Some(([Some(first), Some(second.0)], second.1));
    }
}

/// A dispute that is over, because no other name has the address any more, is so in the patch too,
/// whoever sends, from whichever address: a start would wait for it else.
fn end_dispute(sub: &mut Sub, sources: &[Source], first: Address, acts: &mut Vec<Action>) {
    let (_, others) = announced_at(sub, sources, first);
    if let Some(unit) = sub.unit.clone().filter(|u| u.disputed && others.is_empty()) {
        remember_unit(
            sub,
            Unit {
                disputed: false,
                ..unit
            },
            acts,
        );
    }
}

/// Stores the unit, and whom it played, when either changed.
fn remember_unit(sub: &mut Sub, unit: Unit, acts: &mut Vec<Action>) {
    // Rule 24: its device plays from another address than before.
    let was = sub.unit.as_ref().filter(|u| u.from != unit.from);
    if let Some(was) = was {
        let same = was.device.is_some() && was.device == unit.device;
        if let Some(from) = was.from.filter(|a| same && !sub.device_at.contains(a)) {
            sub.leave_address(from);
        }
    }
    if sub.unit.as_ref().and_then(|u| u.from) != unit.from {
        // Another's, or it may be: what is heard beside the new one is learned anew.
        sub.its_second = sub.its_second.filter(|(_, a)| Some(*a) == unit.from);
        (sub.from_ms, sub.from_told) = (sub.now_ms, false);
        sub.with_it.clear();
        sub.beside.clear();
        (sub.renewed_ms, sub.elsewhere) = (None, None);
    } else if let Some((Some((_, was)), Some((_, is)))) =
        (sub.unit.as_ref().filter(|u| u.device.is_some())).map(|u| (u.session, unit.session))
    {
        if was != is {
            sub.renewed_ms = Some(sub.now_ms);
        }
    }
    if sub.unit.as_ref() == Some(&unit) && !sub.unwritten {
        return;
    }
    if let Some(sdp) = sub.stored_sdp.clone() {
        acts.push(Action::Remember {
            id: sub.id,
            sdp,
            identity: Some(unit.to_text()),
            name: None,
            last_ptp: None,
        });
        sub.unwritten = false;
    } else {
        sub.unwritten = true;
    }
    sub.unit = Some(unit);
}

pub struct Resolver {
    subs: BTreeMap<u32, Sub>,
    /// Those that are on and do not run.
    not_run: BTreeSet<u32>,
    /// Rule 27: its subscriptions are the Dante output blocks'.
    for_lines: bool,
    /// Those in front (rules 17 and 20), drawn from `held` at every change of it.
    sources: Vec<Source>,
    /// Rule 25: those that another host sent than the one they name, and the lists of the
    /// subscriptions that go by one of them.
    by_others: Vec<Source>,
    views: BTreeMap<u32, Vec<Source>>,
    /// Every announcement held, by its key.
    held: Vec<Arc<Announced>>,
    device_present: bool,
    /// The device IDs DNS-SD finds at each address.
    devices: Devices,
    /// They have changed since the last tick, which looks at every subscription then (rule 24).
    devices_new: bool,
    /// Sightings so far, to tell which source is newest.
    sightings: u64,
    /// Rule 16: that sources were turned away has been said.
    full_said: bool,
    /// Announcements held at most.
    most: usize,
}

impl Resolver {
    /// At start: every enabled subscription with a stored description is joined at once (wait_for_ptp_ms = PTP_WAIT_MS if last_ptp, else 0).
    pub fn new(
        subs: &[Subscription],
        device_present: bool,
        now_ms: u64,
    ) -> (Resolver, Vec<Action>) {
        Resolver::new_holding(subs, BTreeSet::new(), device_present, now_ms)
    }

    /// The same, `held` on and not run.
    pub fn new_holding(
        subs: &[Subscription],
        held: BTreeSet<u32>,
        device_present: bool,
        now_ms: u64,
    ) -> (Resolver, Vec<Action>) {
        let mut r = Resolver {
            subs: subs.iter().map(|s| (s.id, Sub::new(s))).collect(),
            not_run: BTreeSet::new(),
            for_lines: false,
            sources: Vec::new(),
            by_others: Vec::new(),
            views: BTreeMap::new(),
            held: Vec::new(),
            device_present,
            devices: BTreeMap::new(),
            devices_new: false,
            sightings: 0,
            full_said: false,
            most: MAX_SOURCES,
        };
        for sub in r.subs.values_mut() {
            sub.before = Before::of(sub, now_ms);
        }
        r.set_held(held);
        let acts = r.evaluate_all(now_ms, Vec::new());
        (r, acts)
    }

    /// The subscriptions that are on and do not run; each one that changes is to be upserted.
    pub fn set_held(&mut self, held: BTreeSet<u32>) {
        for (id, sub) in &mut self.subs {
            sub.held = held.contains(id);
        }
        self.not_run = held;
    }

    /// Rule 27: one for the subscriptions held for the Dante output blocks, with all that is
    /// announced and found now and none of these subscriptions. What an old announcement counts for
    /// depends on who still holds to it (rule 17): in one resolver a line would change what a
    /// person's own subscription follows, and that what the line carries.
    pub fn for_lines(&self) -> Resolver {
        let mut r = Resolver {
            subs: BTreeMap::new(),
            not_run: BTreeSet::new(),
            for_lines: true,
            sources: Vec::new(),
            by_others: Vec::new(),
            views: BTreeMap::new(),
            held: self.held.clone(),
            device_present: false,
            devices: self.devices.clone(),
            devices_new: false,
            sightings: self.sightings,
            full_said: self.full_said,
            most: self.most,
        };
        r.derive();
        r
    }

    /// Its subscriptions are the Dante output blocks' from here on, or no more.
    #[cfg(test)]
    pub(crate) fn set_for_lines(&mut self, now_ms: u64, on: bool) -> Vec<Action> {
        self.for_lines = on;
        let mut acts = Vec::new();
        for sub in self.subs.values_mut() {
            sub.for_line = on;
            let sources = view(&self.views, &self.sources, sub.id);
            evaluate(sub, sources, self.device_present, now_ms, &mut acts);
        }
        self.finish(now_ms, acts)
    }

    /// Rule 21: whether a subscription only listens yet: nothing of its stream is taken.
    pub fn is_listening(&self, id: u32) -> bool {
        let j = self.subs.get(&id).and_then(|s| s.joined.as_ref());
        j.is_some_and(|j| j.listening)
    }

    /// Holds at most `most` announcements, [`MAX_SOURCES`] at the most.
    pub fn set_most(&mut self, most: usize) {
        self.most = most.min(MAX_SOURCES);
    }

    /// The stream sighted most recently at `group`, and at `port` and from `source` where
    /// given (a stream with no source filter is from its origin's address), among the first
    /// stream of each announcement held: what discovery knows for an IS-05 Receiver given
    /// transport parameters and no transport file.
    pub fn sighted_at(
        &self,
        group: std::net::Ipv4Addr,
        port: Option<u16>,
        source: Option<std::net::Ipv4Addr>,
    ) -> Option<&StreamInfo> {
        self.sources
            .iter()
            .chain(&self.by_others)
            .filter(|s| {
                let st = &s.stream;
                st.destination == group
                    && port.is_none_or(|p| p == st.port)
                    && source.is_none_or(|a| st.source.unwrap_or(st.origin) == a)
            })
            // Rule 25: what its own host announced goes first.
            .max_by_key(|s| (announced_by_another(&s.key).is_none(), s.seen))
            .map(|s| &s.stream)
    }

    /// A sighting replaces the earlier one under its key, wherever that was sent; each
    /// announcement keeps its own description. Rule 16: past `most` a new key is turned
    /// away (said once, at the first), and nothing is evaluated for it.
    pub fn found(&mut self, now_ms: u64, sighting: Sighting) -> Vec<Action> {
        let Sighting {
            stream,
            key,
            heard_from,
            second,
            addresses,
            keywords,
        } = sighting;
        self.sightings += 1;
        let seen = self.sightings;
        let mut i = self.held.iter().position(|s| s.key == key);
        let by_another = |s: &Arc<Announced>| announced_by_another(&s.key).is_some();
        if i.is_none() && self.held.len() >= self.most && announced_by_another(&key).is_none() {
            // Rule 25: a stream's own host goes before one that speaks for another.
            i = self.held.iter().position(by_another);
        }
        if i.is_none() && self.held.len() >= self.most {
            if self.full_said || self.for_lines {
                return Vec::new();
            }
            self.full_said = true;
            return vec![Action::Say {
                id: 0,
                line: entry!(
                    Warn,
                    Discovery,
                    "{} announcements are held: new ones are not looked at until some go",
                    self.most
                ),
            }];
        }
        let was = i.map(|i| self.held[i].clone()).filter(|w| w.key == key);
        let was = was.as_deref();
        let named = was.filter(|w| w.stream.name == stream.name);
        let placed = named.filter(|w| same_address(&w.stream, &stream));
        let new = Arc::new(Announced {
            born: was.map_or(seen, |w| w.born),
            born_ms: was.map_or(now_ms, |w| w.born_ms),
            named: named.map_or(seen, |w| w.named),
            placed: placed.map_or(seen, |w| w.placed),
            key,
            stream,
            heard_from,
            second,
            addresses,
            keywords,
            seen,
            at_ms: now_ms,
        });
        match i {
            Some(i) => self.held[i] = new,
            None => self.held.push(new),
        }
        self.derive();
        self.evaluate_all(now_ms, Vec::new())
    }

    /// Draws `sources` from all that is held, as it is announced now: what stands in front of what
    /// is a conclusion, and is never kept.
    ///
    /// Rule 17: among the SAP sources of one announcer and one name, the one that has had it for
    /// the shortest time replaces each older one that is at its address, or that no enabled
    /// subscription holds: joined to it, or with it as its stored description (or the one a
    /// pending move went to), while it is Found or Receiving. A session that followed a replaced
    /// source follows the newest. Rule 20: of what is left, the newest at an address replaces
    /// the announcer's others there: one unit does not send two streams to one address, so it was
    /// renamed (or its address was given to another unit) with no withdrawal heard.
    fn derive(&mut self) {
        type Newest<'a, T> = BTreeMap<(&'a str, T), usize>;
        fn newest<'a, T: Ord>(
            of: &mut Newest<'a, T>,
            k: (&'a str, T),
            i: usize,
            newer: impl Fn(usize) -> bool,
        ) {
            let best = of.entry(k).or_insert(i);
            if newer(*best) {
                *best = i;
            }
        }
        let (others, held): (Vec<_>, Vec<_>) =
            (self.held.iter().cloned()).partition(|s| announced_by_another(&s.key).is_some());
        let held = &held;
        let alone = |says: &Arc<Announced>| Source {
            says: says.clone(),
            over: None,
            behind: Vec::new(),
        };
        self.by_others = others.iter().map(alone).collect();
        let sap = |i: usize| sap_announcer(&held[i].key);
        let mut by: Vec<Option<usize>> = vec![None; held.len()];
        let mut names: Newest<&str> = BTreeMap::new();
        for i in 0..held.len() {
            if let Some(a) = sap(i) {
                let older = |b: usize| held[b].named < held[i].named;
                newest(&mut names, (a, held[i].stream.name.as_str()), i, older);
            }
        }
        let mut followed: Vec<(usize, usize)> = Vec::new();
        for i in 0..held.len() {
            let front = sap(i).and_then(|a| names.get(&(a, held[i].stream.name.as_str())));
            let Some(front) = front.copied().filter(|f| *f != i) else {
                continue;
            };
            let there = same_address(&held[i].stream, &held[front].stream);
            if there || !self.subs.values().any(|sub| sub.holds(&held[i])) {
                by[i] = Some(front);
                followed.push((i, front));
            }
        }
        // All that each announcer has at an address.
        let mut places: BTreeMap<(&str, Address), Vec<usize>> = BTreeMap::new();
        for (i, s) in held.iter().enumerate() {
            if let Some(a) = announcer(&s.key) {
                let at = places.entry((a, address(&s.stream)));
                at.or_default().push(i);
            }
        }
        let hidden = by.clone();
        for there in places.values() {
            let shown = there.iter().copied().filter(|i| hidden[*i].is_none());
            if let Some(front) = shown.clone().max_by_key(|i| held[*i].placed) {
                // (Two listings of one name are two: which one describes it is `best`'s to say. And
                // one stream may have a name by SAP and another in its listing.)
                let name = |i: usize| held[i].stream.name.as_str();
                let both_sap = |i: usize| sap(i).is_some() && sap(front).is_some();
                let other = |i: &usize| {
                    let another = name(*i) != name(front) && !one_stream(&held[*i], &held[front]);
                    *i != front && (both_sap(*i) || another)
                };
                for i in shown.filter(other) {
                    by[i] = Some(front);
                }
            }
        }
        // Rule 23: of the descriptions a host gives of one stream of a session, the one that stands.
        let mut sessions: BTreeMap<_, Vec<usize>> = BTreeMap::new();
        for (i, a) in held.iter().enumerate() {
            if let Some(session) = a.session() {
                sessions.entry(session).or_default().push(i);
            }
        }
        for all in sessions.values().filter(|all| all.len() > 1) {
            // A session has one key by SAP at most.
            let by_sap = all.iter().copied().find(|i| sap(*i).is_some());
            // What was told later goes before what SAP says, and that before what was earlier: but
            // a listing with a lower version was read before the change and told after it.
            let rank = |i: usize| {
                let later = |s: usize| {
                    held[i].seen > held[s].seen
                        && held[i].stream.session_version >= held[s].stream.session_version
                };
                let place = match by_sap {
                    Some(s) if s == i => 1,
                    Some(s) if later(s) => 2,
                    _ => 0,
                };
                (place, held[i].stream.session_version)
            };
            for &i in all {
                let front = all.iter().copied().filter(|&f| {
                    let (a, b) = (&held[i], &held[f]);
                    let one = a.stream.name == b.stream.name || same_address(&a.stream, &b.stream);
                    one && rank(f) > rank(i) && !a.says_as(b)
                });
                if let Some(front) = front.max_by_key(|f| rank(*f)) {
                    followed.push((i, front));
                    by[i].get_or_insert(front);
                }
            }
        }
        // Each one behind goes to the one at the front: a few steps at most (a higher version, a
        // newer session of its name, another name at that one's address), and never round.
        let mut behind: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..held.len() {
            if let Some(mut front) = by[i] {
                while let Some(next) = by[front] {
                    front = next;
                }
                behind.entry(front).or_default().push(i);
            }
        }
        self.sources = (0..held.len())
            .filter(|i| by[*i].is_none())
            .map(|i| {
                let its = behind.remove(&i).unwrap_or_default();
                // Of all this announcer's at its address, in front or behind another elsewhere.
                let here = announcer(&held[i].key)
                    .and_then(|a| places.get(&(a, address(&held[i].stream))));
                let older = here.into_iter().flatten().filter(|b| {
                    held[**b].stream.name != held[i].stream.name
                        && !one_stream(&held[**b], &held[i])
                        && held[**b].placed < held[i].placed
                });
                let over = older.max_by_key(|b| held[**b].placed);
                Source {
                    over: over.map(|b| held[*b].stream.name.clone()),
                    behind: its.iter().map(|b| alone(&held[*b])).collect(),
                    ..alone(&held[i])
                }
            })
            .collect();
        for (old, new) in followed {
            let (old, new) = (&held[old].key, &held[new].key);
            for j in self.subs.values_mut().filter_map(|s| s.joined.as_mut()) {
                if j.key.as_ref() == Some(old) {
                    j.key = Some(new.clone());
                }
            }
        }
        self.admit();
        for sub in self.subs.values_mut() {
            sub.learn_aliases(view(&self.views, &self.sources, sub.id));
        }
    }

    /// Rule 25: which announcement sent by another host each subscription goes by, if any.
    fn admit(&mut self) {
        self.views.clear();
        let itself = |s: &&Arc<Announced>| announced_by_another(&s.key).is_none();
        let own: Vec<&Arc<Announced>> = self.held.iter().filter(itself).collect();
        // Not one whose very origin gives the address it sends to another name.
        let stands = |s: &&Source| {
            let host = s.key.split(' ').nth(1);
            !own.iter().any(|o| {
                let its = o.stream.origin == s.stream.origin || announcer(&o.key) == host;
                its && o.stream.name != s.stream.name && is_at(o, address(&s.stream))
            })
        };
        for sub in self.subs.values_mut() {
            let of_name = |s: &&&Arc<Announced>| s.stream.name == sub.name;
            let told: Vec<_> = own.iter().filter(of_name).collect();
            let named = |s: &&Source| s.stream.name == sub.name;
            let hints = self.by_others.iter().filter(|s| !named(s));
            sub.hints = hints
                .map(|s| (address(&s.stream), s.stream.name.clone()))
                .collect();
            let its = || self.by_others.iter().filter(named);
            let joined_by = sub.joined.as_ref().and_then(|j| j.key.clone());
            let goes_by = |s: &&Source| {
                let by = [&sub.goes_by, &joined_by].into_iter().flatten();
                by.into_iter().any(|k| *k == s.key)
            };
            let as_stored = |s: &&Source| {
                sub.stored_now().is_none_or(|st| {
                    let same = same_address(st, &s.stream) && same_format(st, &s.stream);
                    same && st.source == s.stream.source && session(st) == session(&s.stream)
                })
            };
            // Rule 8: the packets say that the stored one is not right any more. So the same origin's
            // at the same address may say what is; not that another's audio is to be taken.
            let as_heard = |s: &&Source| {
                sub.stored_now().filter(|_| sub.misread).is_some_and(|st| {
                    let from = s.stream.source;
                    let its_own = from.is_none_or(|a| a == st.origin) || from == st.source;
                    same_address(st, &s.stream) && s.stream.origin == st.origin && its_own
                })
            };
            let may = || its().filter(|_| told.is_empty()).filter(stands);
            let admitted = may()
                .find(goes_by)
                .or_else(|| may().find(as_stored))
                .or_else(|| may().find(as_heard));
            let key = admitted.map(|s| s.key.clone());
            if key.is_some() && key != sub.goes_by {
                sub.lines.extend(admitted.map(|s| by_words(s, "")));
            }
            // What only a gateway's word confirmed is not confirmed once that counts no more: nor,
            // when it has taken it back or gives another name now, once a device announces the name
            // itself, and not for that stream.
            if admitted.is_none() {
                let by = its().find(|s| Some(&s.key) == sub.goes_by.as_ref());
                let taken_back = sub.goes_by_of.filter(|of| {
                    !told.is_empty() && !told.iter().any(|s| session(&s.stream) == *of)
                });
                let of = by.map(|s| session(&s.stream)).or(taken_back);
                let its = |c: &Option<(Ipv4Addr, _)>| c.map(|(_, c)| c) == of && of.is_some();
                if sub.confirmed.iter().any(its) {
                    (sub.confirmed, sub.certain) = ([None; 2], [false; 2]);
                    sub.doubt = Some(Doubt {
                        since_ms: sub.now_ms,
                        weak: false,
                        newcomer: false,
                    });
                }
            }
            // What is not followed is said, unless it says what is, or what plays.
            let known = |s: &&Source| {
                Some(&s.key) == key.as_ref()
                    || told.iter().any(|o| same_address(&o.stream, &s.stream))
                    || admitted.is_some_and(|a| same_address(&a.stream, &s.stream))
                    || (sub.joined.as_ref()).is_some_and(|j| same_address(&j.stream, &s.stream))
            };
            let left = its().find(|s| !known(s));
            if left.map(|s| &s.key) != sub.not_by.as_ref() {
                sub.lines
                    .extend(left.map(|s| by_words(s, ": not followed")));
            }
            sub.not_by = left.map(|s| s.key.clone());
            // Whom it went by is known on while somebody announces the name itself.
            sub.goes_by = key.or(sub.goes_by.take());
            let by = its().find(|s| Some(&s.key) == sub.goes_by.as_ref());
            sub.goes_by_of = by.map(|s| session(&s.stream)).or(sub.goes_by_of);
            if let Some(admitted) = admitted {
                let mut all = self.sources.clone();
                all.push(admitted.clone());
                self.views.insert(sub.id, all);
            }
        }
    }

    pub fn lost(&mut self, now_ms: u64, key: &str) -> Vec<Action> {
        let before = self.held.len();
        self.held.retain(|s| s.key != key);
        if self.held.len() == before {
            return Vec::new();
        }
        // Full again after a tenth has gone, it is said again; not at each one that comes and goes.
        self.full_said &= self.held.len() >= self.most - self.most / 10;
        self.derive();
        self.evaluate_all(now_ms, Vec::new())
    }

    /// The device ID DNS-SD gives the device at each address (None where two are found at one):
    /// rules 21 and 22, weighed at the next reports.
    pub fn set_devices(&mut self, devices: Devices) {
        self.devices_new |= self.devices != devices;
        self.devices = devices;
    }

    /// Rule 22: a person pointed the subscription at its stream again: the unit it plays now is
    /// the one it is known by. A silent one is looked for as a new subscription is.
    pub fn accept(&mut self, now_ms: u64, id: u32) -> Vec<Action> {
        let mut acts = Vec::new();
        if let Some(sub) = self.subs.get_mut(&id) {
            // Rule 29: an ordinary routing says nothing of one that may stand in.
            let state = &sub.state;
            let asked = state.flags.unit_replaced || state.stranger.is_some() || sub.asked;
            let asked = asked || sub.stand_in().is_some();
            sub.over_to = None;
            // Rule 19: a person's word is later than the controller's address.
            (sub.set, sub.filter_set) = ([false; 2], [false; 2]);
            (sub.accept_next, sub.vouched) = (true, true);
            (sub.renewed_ms, sub.elsewhere) = (None, None);
            (sub.silence, sub.begun, sub.another) = (None, None, false);
            sub.before = None;
            // What was answered before of another one stands while the same sender plays, also where
            // that other one is off now.
            let plays = sub.joined.as_ref().and_then(|j| j.from[0]);
            let person = sub.unit.as_ref().is_some_and(|u| u.by == Some(By::Person));
            let same = person && plays.is_some() && plays == sub.known_unit();
            // Each answer stands for as long as the one it was given for plays.
            if !same {
                sub.not_rival.clear();
            }
            if let Some(b) = sub.rival.filter(|b| !sub.not_rival.contains(b)) {
                sub.not_rival.truncate(15);
                sub.not_rival.push(b);
            }
            let receiving = sub.state.fine == Fine::Receiving;
            let first_down = sub.path_down.is_some_and(|(p, _)| p == 0);
            let alone = sub.joined.as_ref();
            let alone = alone.filter(|j| receiving && (first_down || j.from[0].is_none()));
            sub.accepted = alone
                .and_then(|j| j.from[1])
                .map(|a| (sub.paths_at()[1], a));
            if sub.state.fine != Fine::Receiving {
                // Silent: it starts from nothing remembered.
                sub.set_flag(|f| &mut f.unit_replaced, false, "the new unit is accepted");
                let known = sub.unit.is_some();
                // Rule 24: the one the person was shown.
                let shown = match sub.state.stranger {
                    Some(Stranger::Moved(a)) => Some(a),
                    _ => None,
                };
                if let Some(Stranger::NotIts(_)) = sub.state.stranger {
                    // Rule 28: whoever sends there now is the right one, in a session that knows nobody.
                    sub.leave(&mut acts);
                }
                sub.forget_unit();
                sub.person_moved = shown;
                // Rule 25: whoever announces it now, for whomever.
                if sub.not_by.is_some() {
                    sub.goes_by = sub.not_by.clone();
                }
                if let Some(sdp) = sub.stored_sdp.clone().filter(|_| known) {
                    // In the patch too: an engine started again is to know no more.
                    acts.push(Action::Remember {
                        id,
                        sdp,
                        identity: Some(String::new()),
                        name: None,
                        last_ptp: None,
                    });
                }
                (sub.accept_next, sub.vouched) = (true, true);
                sub.accepted_ms = Some(now_ms);
            }
            sub.asked = asked;
        }
        self.admit();
        if let Some(sub) = self.subs.get_mut(&id) {
            evaluate(
                sub,
                view(&self.views, &self.sources, sub.id),
                self.device_present,
                now_ms,
                &mut acts,
            );
            if sub.state.flags.unit_replaced {
                (sub.state.replaced, sub.unconfirmed) = (None, false);
                sub.set_flag(|f| &mut f.unit_replaced, false, "the new unit is accepted");
                weigh_unit(
                    sub,
                    view(&self.views, &self.sources, sub.id),
                    &self.devices,
                    now_ms,
                    &mut acts,
                );
            }
        }
        self.finish(now_ms, acts)
    }

    /// Rule 24: a person says that what plays is another device: the subscription goes over to its
    /// own, where DNS-SD finds it. True when that was asked of them.
    pub fn change_over(&mut self, now_ms: u64, id: u32) -> Option<Vec<Action>> {
        let sub = self.subs.get_mut(&id)?;
        let (plays, to) = sub.state.elsewhere.or(sub.state.beside)?;
        let beside = sub.state.elsewhere.is_none();
        let mut acts = Vec::new();
        sub.now_ms = now_ms;
        let known = sub.unit.clone()?;
        // Rule 29: to the one accepted, which is the one known still; or to the one announced, of
        // which that one's device and session say nothing.
        let known = match (beside, sub.stand_in() == Some(to)) {
            (true, false) => {
                sub.not_rival.clear();
                Unit::default()
            }
            (true, true) => {
                sub.not_rival = vec![plays];
                Unit {
                    against: sub.answers(),
                    ..known
                }
            }
            (false, _) => known,
        };
        sub.over_to = beside.then_some(to);
        (sub.rival, sub.back) = (None, None);
        let moved = Unit {
            from: Some(to),
            last: None,
            by: Some(By::Person),
            ..known
        };
        remember_unit(sub, moved, &mut acts);
        (sub.known, sub.certain) = ([None; 2], [false; 2]);
        (sub.confirmed, sub.doubt) = ([None; 2], None);
        (sub.its_second, sub.accepted) = (None, None);
        (sub.silence, sub.begun, sub.start) = (None, None, None);
        sub.before = None;
        sub.say(entry!(
            Info,
            Stream,
            "changing over to its device at {}",
            to
        ));
        evaluate(
            sub,
            view(&self.views, &self.sources, sub.id),
            self.device_present,
            now_ms,
            &mut acts,
        );
        Some(self.finish(now_ms, acts))
    }

    pub fn report(&mut self, now_ms: u64, id: u32, report: Report) -> Vec<Action> {
        let mut acts = Vec::new();
        let Some(mut sub) = self.subs.get_mut(&id) else {
            return acts;
        };
        sub.locate(&self.devices, view(&self.views, &self.sources, sub.id));
        sub.state.delay_ms = report.delay_ms;
        sub.state.counters = report.counters;
        sub.resyncs_seen(now_ms, report.player, report.counters[3]);
        if sub.joined.is_none() {
            return self.finish(now_ms, acts);
        }
        if report.joined {
            sub.second_path_seen(&report.second_path, now_ms);
            // Rule 14: a second path joined from the announcement is stored once it brings the
            // stream, as a move of the first is (rule 7).
            let joined_second = sub.joined.as_ref().and_then(|j| j.second.clone());
            let brings = matches!(
                report.second_path,
                SecondPath::Played {
                    paths: [_, PathState::Active]
                }
            );
            if let (true, Some(second)) = (brings, joined_second) {
                if !same_leg_opt(sub.second.as_ref(), Some(&second)) {
                    let sdp = second.to_sdp();
                    // Kept as the next parse of the stored text gives it, as `update` reads it.
                    sub.second = Sdp::parse(&sdp)
                        .ok()
                        .and_then(|d| d.streams().into_iter().next())
                        .or(Some(second));
                    acts.push(Action::RememberSecond { id: sub.id, sdp });
                }
            }
        }
        let j = sub.joined.as_mut().expect("joined above");
        let names_ptp = names_ptp(&j.stream);

        // No room for its audio: held, until the runner has started it.
        if let Some(used) = report.no_room {
            sub.streak = None;
            sub.set_fine(Fine::Held, held_no_room(used));
        } else if sub.state.fine == Fine::Held && report.joined {
            sub.set_fine(Fine::Found, "there is room for its audio now");
        }

        // Rule 8: packets come and are not as described: that is said, not "receiving", until its
        // new description comes or they are as it says again.
        let misread = report.misread_ms.is_some_and(|ms| ms >= MISREAD_MS);
        if misread
            && matches!(
                sub.state.fine,
                Fine::Found | Fine::Receiving | Fine::Missing
            )
        {
            sub.streak = None;
            if !std::mem::replace(&mut sub.misread, true) {
                // Rule 25: a gateway's word may count now.
                self.admit();
                sub = self.subs.get_mut(&id).expect("there above");
            }
            let sources = view(&self.views, &self.sources, sub.id);
            evaluate(sub, sources, self.device_present, now_ms, &mut acts);
            if sub.joined.is_none() {
                // What is announced by now can't be played.
                return self.finish(now_ms, acts);
            }
            if sub.misread {
                sub.set_fine(Fine::FormatMismatch, MISREAD);
            }
        } else if !misread && std::mem::take(&mut sub.misread) {
            if let Some(j) = sub.joined.as_mut() {
                (j.at_ms, j.from_ms) = (now_ms, now_ms);
            }
            if sub.state.fine == Fine::FormatMismatch {
                sub.set_fine(Fine::Found, "its packets are as described again");
            }
        }
        let j = sub.joined.as_mut().expect("joined above");

        // Rule 11: say the error once; tick joins again every RETRY_MS until healthy.
        match &report.failed {
            Some(e) if j.retry_at_ms.is_none() => {
                j.retry_at_ms = Some(now_ms + RETRY_MS);
                sub.say(entry!(Error, Stream, "failed: {}", line::other(e)));
            }
            Some(_) => {}
            None => j.retry_at_ms = None,
        }

        // Rule 9.
        let j = sub.joined.as_mut().expect("joined above");
        // No session and no failure: the runner holds the join for a PTP lock (at most the
        // join's wait). Nothing is expected until it starts, so the missing clock waits too.
        if !report.joined && report.failed.is_none() {
            (j.at_ms, j.from_ms) = (now_ms, now_ms);
        }
        if let Some(age) = report.packet_age_ms {
            j.last_packet_ms = Some(now_ms.saturating_sub(age));
            sub.heard_ms = j.last_packet_ms;
        }
        let missing_since = j.missing_since_ms;
        let fresh = report.packet_age_ms.is_some_and(|a| a <= MISSING_AFTER_MS);
        let was_missing = sub.state.fine == Fine::Missing;
        // Rule 7: packets at the address it moved to: now it is remembered.
        if fresh {
            if let Some((sdp, stream)) = j.pending.take() {
                if sub.stored_sdp.as_deref() != Some(sdp.as_str()) {
                    acts.push(Action::Remember {
                        id: sub.id,
                        sdp: sdp.clone(),
                        identity: None,
                        name: None,
                        last_ptp: None,
                    });
                }
                sub.stored_sdp = Some(sdp);
                sub.stored = Some(stream);
            }
        }
        if report.playing && fresh {
            if let Some(j) = sub.joined.as_mut() {
                j.rejoin_at_ms = None;
            }
            sub.rejoin_said = false;
            sub.streak = None;
            match sub.state.fine {
                Fine::Found => sub.set_fine(Fine::Receiving, "receiving"),
                Fine::Missing => {
                    let secs = (now_ms.saturating_sub(missing_since) + 500) / 1000;
                    sub.set_fine(
                        Fine::Receiving,
                        entry!(Info, Stream, "receiving again after {} s", secs),
                    );
                }
                _ => {}
            }
        }
        if fresh {
            sub.heard_playing(view(&self.views, &self.sources, sub.id), &report);
        }
        sub.weigh_before();
        if let Some(window) = &report.beside {
            let sources = view(&self.views, &self.sources, sub.id);
            sub.heard_beside(window, sources, now_ms, &mut acts);
        }
        settle(
            sub,
            view(&self.views, &self.sources, sub.id),
            &self.devices,
            Some(&report.look),
            now_ms,
            &mut acts,
        );
        if sub.state.fine == Fine::Receiving {
            weigh_unit(
                sub,
                view(&self.views, &self.sources, sub.id),
                &self.devices,
                now_ms,
                &mut acts,
            );
        }
        sub.check_missing(now_ms);
        // Rule 28.
        let moved = report.not_its_sender.is_some_and(|a| {
            let sources = view(&self.views, &self.sources, sub.id);
            sub.is_announced_from(sources, a)
        });
        if moved {
            // It is the device, at another address: joined at once, in a session that knows nobody.
            if matches!(sub.state.stranger, Some(Stranger::NotIts(_))) {
                sub.state.stranger = None;
            }
            let since = sub.joined.as_ref().map(|j| now_ms.saturating_sub(j.at_ms));
            if sub.state.fine == Fine::Missing && since.is_some_and(|ms| ms >= RETRY_MS) {
                sub.say("its device is announced from another address: joining it again");
                sub.restart(&mut acts, now_ms, false);
            }
        }
        let not_its = report.not_its_sender.filter(|_| !moved);
        let not_its = not_its.map(Stranger::NotIts);
        if not_its.is_some() && sub.state.fine == Fine::Missing && sub.state.stranger != not_its {
            sub.state.stranger = not_its;
            if let Some(a) = report.not_its_sender {
                let name = line::name(&sub.name);
                sub.say(entry!(
                    Warn,
                    Stream,
                    "not played: {} sends to its addresses, and is not the one that sent {}",
                    a,
                    name
                ));
            }
        }
        // Rule 7: fallen silent, it may follow a stream that moved while it played.
        let went_missing = !was_missing && sub.state.fine == Fine::Missing;
        if went_missing {
            evaluate(
                sub,
                view(&self.views, &self.sources, sub.id),
                self.device_present,
                now_ms,
                &mut acts,
            );
        }
        // Rule 12.
        if let Some(by_ptp) = report.ptp {
            sub.set_flag(
                |f| &mut f.stream_clock,
                !by_ptp,
                if by_ptp {
                    "timed by ptp"
                } else {
                    "timed by the stream's clock"
                },
            );
            // Rejoined for PTP only when it started without a lock and a usable one has come
            // since; a lock too noisy to use would start it on the stream's clock again. That
            // it was timed by PTP is stored once a session is (below), not on hope.
            let usable_arrived = report.ptp_usable && !sub.ptp_usable;
            let without_lock = report.stream_clock_why == Some(StreamClockWhy::NoLock);
            if !by_ptp && usable_arrived && without_lock && names_ptp {
                sub.restart(&mut acts, now_ms, false);
            }
            // Rule 27.
            if let Some(j) = sub.joined.as_ref().filter(|_| sub.for_line) {
                let wait_ms = match report.stream_clock_why {
                    Some(StreamClockWhy::Other) if j.own_clock => RETRY_MS,
                    Some(StreamClockWhy::Other) | None => LINE_CLOCK_AGAIN_MS,
                    Some(StreamClockWhy::NoLock | StreamClockWhy::NoisyLock) => REJOIN_MISSING_MS,
                };
                let due = now_ms.saturating_sub(j.at_ms) >= wait_ms;
                if due && !by_ptp && names_ptp && report.ptp_usable {
                    sub.restart(&mut acts, now_ms, false);
                }
            }
            if by_ptp {
                if report.ptp_locked {
                    if let Some(j) = sub.joined.as_mut() {
                        j.unlocked_since_ms = None;
                    }
                    sub.set_flag(|f| &mut f.clock_holdover, false, "clock locked again");
                    if !sub.last_ptp {
                        sub.remember_clock(&mut acts, true);
                    }
                } else {
                    if let Some(j) = sub.joined.as_mut() {
                        j.unlocked_since_ms.get_or_insert(now_ms);
                    }
                    sub.set_flag(|f| &mut f.clock_holdover, true, "clock holdover");
                }
            }
            sub.ptp_locked = report.ptp_locked;
            sub.ptp_usable = report.ptp_usable;
        }
        if report.grandmaster_changed {
            sub.clock_changed_until_ms = Some(now_ms + CLOCK_CHANGED_MS);
            sub.set_flag(|f| &mut f.clock_changed, true, "clock changed");
        }
        sub.check_timers(&mut acts, now_ms);
        if went_missing {
            self.derive_and_evaluate(now_ms, &mut acts);
        }
        self.finish(now_ms, acts)
    }

    /// Rule 17, once a subscription has fallen silent: an older session it held on to may now be
    /// retired, and what follows from that is evaluated.
    fn derive_and_evaluate(&mut self, now_ms: u64, acts: &mut Vec<Action>) {
        let fronts = self.sources.len();
        self.derive();
        if self.sources.len() != fronts {
            for sub in self.subs.values_mut() {
                evaluate(
                    sub,
                    view(&self.views, &self.sources, sub.id),
                    self.device_present,
                    now_ms,
                    acts,
                );
            }
        }
    }

    pub fn tick(&mut self, now_ms: u64) -> Vec<Action> {
        let mut acts = Vec::new();
        let mut went_missing = false;
        let devices_new = std::mem::take(&mut self.devices_new);
        for sub in self.subs.values_mut() {
            sub.now_ms = now_ms;
            sub.locate(&self.devices, view(&self.views, &self.sources, sub.id));
            let was_missing = sub.state.fine == Fine::Missing;
            sub.check_missing(now_ms);
            if !was_missing && sub.state.fine == Fine::Missing {
                went_missing = true;
            }
            // Rule 7: while missing, a move held back for 30 s may be due.
            let moves_due = was_missing && sub.joined.is_some() && sub.streak.is_some();
            // A new filter waited for the stream to be silent.
            // Rule 24: DNS-SD may find the device after its announcement came.
            let filter_due = sub.path_down.is_some() && sub.joined.is_some()
                || sub.joined.is_some()
                    && sub.filter_waits != [false; 2]
                    && !sub.keeps_filter(now_ms);
            if devices_new
                || filter_due
                || (sub.state.fine == Fine::Missing && (!was_missing || moves_due))
            {
                evaluate(
                    sub,
                    view(&self.views, &self.sources, sub.id),
                    self.device_present,
                    now_ms,
                    &mut acts,
                );
            }
            sub.check_timers(&mut acts, now_ms);
        }
        if went_missing {
            self.derive_and_evaluate(now_ms, &mut acts);
        }
        self.finish(now_ms, acts)
    }

    /// Added, re-enabled, disabled, remapped, lost some or every output. A map that changed while
    /// the subscription stays joined is a Refeed: the patch says who owns an output at once.
    pub fn upsert(&mut self, now_ms: u64, sub: &Subscription) -> Vec<Action> {
        self.upsert_as(now_ms, sub, false)
    }

    /// The same, with the addresses in it set by a controller (rule 19).
    pub fn upsert_set(&mut self, now_ms: u64, sub: &Subscription) -> Vec<Action> {
        self.upsert_as(now_ms, sub, true)
    }

    fn upsert_as(&mut self, now_ms: u64, sub: &Subscription, set: bool) -> Vec<Action> {
        let mut acts = Vec::new();
        let before = self.subs.get(&sub.id).map(|s| s.map.clone());
        match self.subs.get_mut(&sub.id) {
            Some(s) => {
                if s.update(sub) {
                    s.accepted_ms = Some(now_ms);
                    s.leave(&mut acts);
                }
            }
            None => {
                let mut new = Sub::new(sub);
                new.accepted_ms = Some(now_ms);
                new.held = self.not_run.contains(&sub.id);
                new.for_line = self.for_lines;
                if self.for_lines {
                    // Rule 26: the lines' are all added, those of a start too.
                    new.before = Before::of(&new, now_ms);
                }
                self.subs.insert(sub.id, new);
            }
        }
        self.admit();
        if let Some(s) = self.subs.get_mut(&sub.id) {
            s.learn_aliases(view(&self.views, &self.sources, s.id));
            if set {
                // Asked for now: no wait of rule 7.
                (s.set, s.filter_set) = ([true; 2], [true; 2]);
                s.streak = None;
            }
            evaluate(
                s,
                view(&self.views, &self.sources, s.id),
                self.device_present,
                now_ms,
                &mut acts,
            );
            let moved = |acts: &[Action]| {
                acts.iter().any(
                    |a| matches!(a, Action::Join { id, .. } | Action::Leave { id } if *id == sub.id),
                )
            };
            if s.second_changed && s.joined.is_some() && !moved(&acts) {
                // Rule 14: a second path added, changed or removed is taken by joining again.
                s.restart(&mut acts, now_ms, false);
            }
            let joined_or_left = moved(&acts);
            if before.is_some_and(|m| m != s.map) && !joined_or_left {
                let failed = |j: &Joined| j.retry_at_ms.is_some();
                match s.joined.as_ref().map(failed) {
                    None => {}
                    // One that failed may well play on its new outputs: at once, not at its
                    // next try (rule 11).
                    Some(true) => {
                        s.restart(&mut acts, now_ms, false);
                        if let Some(j) = s.joined.as_mut() {
                            j.retry_at_ms = Some(now_ms + RETRY_MS);
                        }
                    }
                    Some(false) => acts.push(Action::Refeed { id: sub.id }),
                }
            }
        }
        self.finish(now_ms, acts)
    }

    /// Joins what a subscription is joined on once more, as it is (a controller set it again
    /// with nothing changed: the runner fades out and in). Nothing when it has no session: it
    /// is looked for all the time.
    pub fn join_again(&mut self, now_ms: u64, id: u32) -> Vec<Action> {
        let mut acts = Vec::new();
        if let Some(s) = self.subs.get_mut(&id) {
            s.restart(&mut acts, now_ms, false);
        }
        self.finish(now_ms, acts)
    }

    pub fn remove(&mut self, _now_ms: u64, id: u32) -> Vec<Action> {
        let mut acts = Vec::new();
        if let Some(mut sub) = self.subs.remove(&id) {
            sub.leave(&mut acts);
        }
        acts
    }

    pub fn device(&mut self, now_ms: u64, present: bool) -> Vec<Action> {
        self.device_present = present;
        self.evaluate_all(now_ms, Vec::new())
    }

    pub fn state(&self, id: u32) -> Option<&State> {
        self.subs.get(&id).map(|s| &s.state)
    }

    /// Whether the stream of this name is announced now as `sdp` describes it.
    pub fn is_announced_as(&self, name: &str, sdp: &str) -> bool {
        let (_, given) = parse_stored(Some(sdp), name);
        let mut named = self.sources.iter().filter(|s| s.stream.name == name);
        given.is_some_and(|given| named.any(|s| is_as_given(s, &given)))
    }

    /// The streams announced under this name now, whoever sent the announcement.
    pub fn announced_as<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a StreamInfo> {
        let named = move |a: &&Arc<Announced>| a.stream.name == name;
        self.held.iter().filter(named).map(|a| &a.stream)
    }

    /// The Dante output blocks announced under a name like `key` ([`name_key`]), whoever sends
    /// them: by their own description's words ([`is_block`]), not by the name alone.
    pub(crate) fn blocks_named<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a StreamInfo> {
        let named = move |a: &&Arc<Announced>| {
            name_key(&a.stream.name) == key && is_block(&a.stream.name, a.keywords.as_deref())
        };
        self.held.iter().filter(named).map(|a| &a.stream)
    }

    /// The names announced now, each under its [`name_key`], but for those of these sessions (a
    /// system's own blocks): what a new name must not be like.
    pub(crate) fn names_but(
        &self,
        sessions: &BTreeSet<crate::dante::document::Session>,
    ) -> BTreeMap<String, String> {
        let theirs = self
            .held
            .iter()
            .filter(|a| !sessions.contains(&(a.stream.origin, a.stream.session_id)));
        let all = theirs.map(|a| (name_key(&a.stream.name), a.stream.name.clone()));
        all.collect()
    }

    /// Whether another name than the stream's is announced at one of its addresses, and was told since
    /// `since_ms`: who sends there now may be another device. (By its own host: rule 25.)
    pub fn is_another_there(
        &self,
        of: &StreamInfo,
        second: Option<&StreamInfo>,
        since_ms: u64,
    ) -> bool {
        let at = |a: &Announced| {
            [Some(of), second]
                .into_iter()
                .flatten()
                .any(|s| is_at(a, address(s)))
        };
        self.held.iter().any(|a| {
            let new = a.at_ms >= since_ms && a.stream.name != of.name;
            new && announced_by_another(&a.key).is_none() && at(a)
        })
    }

    /// The stream of this name that is announced now by this unit: the device that DNS-SD finds at
    /// its sender's address decides, else its session.
    pub(crate) fn announced_by_unit<'a>(
        &'a self,
        name: &'a str,
        unit: &Unit,
    ) -> Option<&'a StreamInfo> {
        let all: Vec<&StreamInfo> = self.announced_as(name).collect();
        let its_device = |s: &StreamInfo| {
            let there = self.devices.get(&sender(s));
            let both = unit.device.as_ref().zip(there);
            both.map(|(d, there)| there.contains(d))
        };
        let its_session = |s: &StreamInfo| unit.session == Some((s.origin, s.session_id));
        let mut by_device = all.iter().filter(|s| its_device(s) == Some(true));
        let mut by_session = all
            .iter()
            .filter(|s| its_session(s) && its_device(s) != Some(false));
        by_device.next().or_else(|| by_session.next()).copied()
    }

    /// The sessions of every stream announced as a Dante output block, whoever's: one of them is a
    /// line under whatever other name it is announced again. Not by the word of another host (over
    /// SAP, or in a listing of its own) on a session that is announced under a name of no line's
    /// too: one packet of anybody's would make a source a line. Nor on one of `known`, the sources'
    /// own.
    pub(crate) fn line_sessions(
        &self,
        known: &[crate::dante::document::Session],
    ) -> BTreeSet<crate::dante::document::Session> {
        let block = |a: &Announced| is_block(&a.stream.name, a.keywords.as_deref());
        let of = |a: &Announced| (a.stream.origin, a.stream.session_id);
        let by_itself = |a: &Announced| {
            let its = |h: Ipv4Addr| h == a.stream.origin || h == sender(&a.stream);
            announced_by_another(&a.key).is_none() && a.heard_from.is_none_or(its)
        };
        let (mut lines, mut told) = (BTreeSet::new(), BTreeSet::new());
        for a in self.held.iter().filter(|a| block(a)) {
            match by_itself(a) {
                true => lines.insert(of(a)),
                false => told.insert(of(a)),
            };
        }
        known.iter().for_each(|s| {
            told.remove(s);
        });
        if !told.is_empty() {
            let others = self.held.iter().filter(|a| !block(a));
            others.for_each(|a| {
                told.remove(&of(a));
            });
        }
        lines.extend(told);
        lines
    }

    /// What the source of this name, known by this session, says it is (`a=keywds`) in its own
    /// announcements, of those that say: of its host, announced by that host itself. Never by the
    /// word of another host: one packet of anybody's under a source's name would make it a block, and
    /// silence it.
    pub(crate) fn keywords_announced<'a>(
        &'a self,
        name: &'a str,
        session: crate::dante::document::Session,
    ) -> impl Iterator<Item = &'a str> {
        let host = session.0;
        let its = move |a: &&Arc<Announced>| {
            let by_its_host =
                announced_by_another(&a.key).is_none() && a.heard_from.is_none_or(|h| h == host);
            a.stream.name == name && a.stream.origin == host && by_its_host
        };
        self.held
            .iter()
            .filter(its)
            .filter_map(|a| a.keywords.as_deref())
    }

    /// The Dante output blocks that another computer than the one at `own` announces: from where,
    /// and the name.
    pub(crate) fn lines_elsewhere(
        &self,
        own: Option<Ipv4Addr>,
    ) -> impl Iterator<Item = (Ipv4Addr, &str)> {
        let lines = self.held.iter();
        let lines = lines.filter(|a| is_block(&a.stream.name, a.keywords.as_deref()));
        let from = |a: &Arc<Announced>| a.heard_from.unwrap_or_else(|| sender(&a.stream));
        let all = lines.map(move |a| (from(a), a.stream.name.as_str()));
        all.filter(move |(at, _)| Some(*at) != own)
    }

    /// Whether the stream of this name and session is announced now by a host that is not its own, a
    /// gateway.
    pub(crate) fn is_announced_by_another(
        &self,
        name: &str,
        session: crate::dante::document::Session,
    ) -> bool {
        self.by_others.iter().any(|a| {
            let s = &a.stream;
            s.name == name && (s.origin, s.session_id) == session
        })
    }

    /// Who announces a stream of this session at this group.
    pub(crate) fn senders_at(
        &self,
        group: Ipv4Addr,
        session: u64,
    ) -> impl Iterator<Item = Ipv4Addr> + '_ {
        let its = move |a: &&Arc<Announced>| {
            (a.stream.destination, a.stream.session_id) == (group, session)
        };
        let from = |a: &Arc<Announced>| a.heard_from.unwrap_or_else(|| sender(&a.stream));
        self.held.iter().filter(its).map(from)
    }

    /// The streams announced now, each host's own first (one restarted, once: rules 17 and 20),
    /// with the device IDs DNS-SD finds where it is sent from.
    pub(crate) fn heard_now(
        &self,
    ) -> impl Iterator<Item = (&StreamInfo, Option<&BTreeSet<String>>)> {
        let all = self.sources.iter().chain(&self.by_others);
        all.map(|s| (&s.stream, self.devices.get(&sender(&s.stream))))
    }

    /// The name of every stream announced now.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.held.iter().map(|a| a.stream.name.as_str())
    }

    /// Whether a stream of this name is announced now.
    pub fn is_announced(&self, name: &str) -> bool {
        let mut all = self.sources.iter().chain(&self.by_others);
        all.any(|s| s.stream.name == name)
    }

    /// Whether the announcement under this key is held.
    pub fn is_held(&self, key: &str) -> bool {
        self.held.iter().any(|s| s.key == key)
    }

    /// The announcements (discovery's keys) that may describe what a subscription receives: those
    /// of its name at the address it is joined to.
    pub fn described_by(&self, id: u32) -> Vec<&str> {
        let sub = self.subs.get(&id);
        let j = sub.and_then(|s| Some((&s.name, s.joined.as_ref()?)));
        let its = self.held.iter().filter(|a| {
            j.is_some_and(|(name, j)| a.stream.name == *name && same_address(&a.stream, &j.stream))
        });
        its.map(|a| a.key.as_str()).collect()
    }

    /// The announcement a subscription follows (discovery's key).
    pub fn follows(&self, id: u32) -> Option<&str> {
        self.subs.get(&id)?.joined.as_ref()?.key.as_deref()
    }

    /// The streams a subscription is joined on now: its first path's, and its second's if it
    /// is joined on one. None: it has no session.
    pub fn joined(&self, id: u32) -> Option<(&StreamInfo, Option<&StreamInfo>)> {
        let j = self.subs.get(&id)?.joined.as_ref()?;
        Some((&j.stream, j.second.as_ref()))
    }

    /// Rule 27: the description that the sender played gives of its stream. Of two devices of one
    /// name at one address, the one followed may be the other's: what it says of the format holds
    /// for both, as long as either is played, and what it says of the clock for its own alone.
    pub fn described_by_sender(&self, id: u32) -> Option<&StreamInfo> {
        let sub = self.subs.get(&id)?;
        let j = sub.joined.as_ref()?;
        let from = j.from[0].or(j.from[1]);
        let its = self.held.iter().filter(|a| {
            let s = &a.stream;
            // Rule 25: what another says for it changes nothing.
            let own = announced_by_another(&a.key).is_none();
            own && s.name == sub.name && same_address(s, &j.stream) && Some(sender(s)) == from
        });
        // Its newest: one that has started again may have an older one still held.
        let newest = its.max_by_key(|a| a.seen).map(|a| &a.stream);
        Some(newest.unwrap_or(&j.stream))
    }

    /// Rule 26: where it listens beside what plays.
    #[cfg(test)]
    pub(crate) fn beside(&self, id: u32) -> Option<Address> {
        self.subs.get(&id)?.joined.as_ref()?.beside
    }

    #[cfg(test)]
    pub(crate) fn takes(&self, id: u32) -> [Option<Ipv4Addr>; 2] {
        let j = self.subs.get(&id).and_then(|s| s.joined.as_ref());
        j.map(|j| j.from).unwrap_or_default()
    }

    fn evaluate_all(&mut self, now_ms: u64, mut acts: Vec<Action>) -> Vec<Action> {
        for sub in self.subs.values_mut() {
            sub.now_ms = now_ms;
            sub.locate(&self.devices, view(&self.views, &self.sources, sub.id));
            evaluate(
                sub,
                view(&self.views, &self.sources, sub.id),
                self.device_present,
                now_ms,
                &mut acts,
            );
        }
        self.finish(now_ms, acts)
    }

    /// Rule 15: one Changed and one Say for each subscription whose state shown changed; a Say
    /// alone for one that has something to say without a change (an error, a move).
    ///
    /// Rule 21 is applied here too, to every join made on the way.
    fn finish(&mut self, now_ms: u64, mut acts: Vec<Action>) -> Vec<Action> {
        let names: Vec<(u32, String)> =
            self.subs.values().map(|s| (s.id, s.name.clone())).collect();
        for sub in self.subs.values_mut() {
            settle(
                sub,
                view(&self.views, &self.sources, sub.id),
                &self.devices,
                None,
                now_ms,
                &mut acts,
            );
            let watch = sub.looks_on(view(&self.views, &self.sources, sub.id));
            if let Some(j) = sub.joined.as_mut().filter(|j| !j.listening) {
                if j.watch != watch {
                    j.watch = watch;
                    acts.push(Action::Watch {
                        id: sub.id,
                        on: watch,
                    });
                }
            }
            sub.weigh_before();
            let beside = sub.its_place(view(&self.views, &self.sources, sub.id));
            let beside = beside.map(|(stream, _)| stream);
            if let Some(j) = sub.joined.as_mut() {
                let at = beside.as_ref().map(address);
                if j.beside != at {
                    j.beside = at;
                    acts.push(Action::Beside {
                        id: sub.id,
                        stream: beside,
                    });
                }
            }
            let plays = sub.joined.as_ref().and_then(|j| j.from[0]);
            let plays = plays.filter(|_| sub.state.fine == Fine::Receiving);
            sub.count_channels();
            let its = plays.filter(|a| sub.unit.as_ref().and_then(|u| u.from) == Some(*a));
            sub.state.elsewhere = its.zip(sub.elsewhere);
            let rival = sub.rival.filter(|b| !sub.not_rival.contains(b));
            sub.state.beside = plays.zip(rival.or(sub.back)).filter(|(a, b)| a != b);
            sub.state.renamed = renamed(
                sub,
                view(&self.views, &self.sources, sub.id),
                &self.devices,
                &names,
            );
            // An address a person or a controller gave stands against the name announced elsewhere.
            let stays = match sub.is_bare() {
                true => sub.follow == Some(Follow::Sdp),
                false => sub.stands(0),
            };
            let named = |s: &&Source| s.stream.name == sub.name;
            sub.state.announced_at = (stays && sub.state.fine == Fine::Missing)
                .then(|| self.sources.iter().find(named).map(|s| address(&s.stream)))
                .flatten()
                .filter(|at| sub.paths_at()[0] != Some(*at));
            if sub.ever && matches!(sub.follow, None | Some(Follow::Sdp)) {
                sub.follow = Some(Follow::Name);
                acts.push(Action::FollowName { id: sub.id });
            }
            let now = (sub.state.fine, sub.state.flags);
            let changed = sub.shown != Some(now);
            if changed {
                sub.shown = Some(now);
                acts.push(Action::Changed {
                    id: sub.id,
                    state: sub.state.clone(),
                });
            }
            if !sub.lines.is_empty() {
                acts.push(Action::Say {
                    id: sub.id,
                    line: Line::joined(std::mem::take(&mut sub.lines)),
                });
            }
        }
        acts
    }
}

#[cfg(test)]
mod tests;
