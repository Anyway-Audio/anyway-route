// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The resolver: from what discovery reports (a stream appeared, changed, went), what the audio
//! side observed and the passing of time, what each subscription should do and what state it is
//! in. Pure: no I/O, no threads, no clock but the `now_ms` each call is given.
//!
//! Each numbered rule of the design is marked `Rule N` where it is applied. Rules added after
//! the design are stated here, where their tests look for them:
//!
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
//!   RAVENNA sources, are never replaced so. A replaced session is not forgotten: it is still
//!   announced until its own announcement goes (Paradiso does not pass on its repeats), so when
//!   the session that replaced it goes first, it is given back and weighed again; and a new
//!   version of it keeps its rank (when its key was first sighted). So one packet with a forged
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
//!   come up whatever is announced. So is a path that has been down that long while the other
//!   plays (its sender may have a new address), over the session that runs, so with no break of
//!   the other, once in [`FILTER_AGAIN_MS`] at most.
//! - **Rule 20, never another device's stream.** A subscription never plays a device that
//!   announces another name. While its own name is not announced at the address it is joined to
//!   (or has stored) and another name is, it leaves at once, at that announcement, and stays
//!   silent (Missing, with `State::taken` naming the other). One exception: while audio it was
//!   already playing goes on from the address it is known to come from, and the other name's
//!   sender is at another address, the audio is still its own, and is kept. Of two names one SAP
//!   announcer gives one address, the one first sighted last stands (as rule 17 does within a
//!   name): the unit was renamed; and while the older has not timed out (300 s) and nothing is
//!   announced anew, silence that ends is not taken for the newer's return, since either may
//!   send. A unit that is renamed is not followed under its new name.
//! - **Rule 21, who sends.** A session on a multicast group takes packets from one sender per path,
//!   by their source address; what any other sends there is silence from its first packet. It is
//!   the sender the stream was last played from, when that is known ([`TakeFrom::Only`]), kept in
//!   the patch too ([`Unit`]); else ([`TakeFrom::Find`]) the runner listens first, and holds to the
//!   first sender its name's announcements give (origin, source filter, announcer), or, when none
//!   of those sends for [`LISTEN_MS`], to the only one heard, where no other name is announced: some
//!   devices send from another address than their description says. The known sender is let go of
//!   when its name is announced anew (a sighting later than its last packet: a unit back with a
//!   new address from DHCP), when it announces another name there, or when it is silent and a
//!   sender announced under the name (a spare), or the same device by DNS-SD, is heard (the runner
//!   looks every [`LOOK_EVERY_MS`]). Of two paths, the second's sender is the one whose RTP packets
//!   are the first's (the same SSRC, sequence and timestamps, SMPTE ST 2022-7), whatever its
//!   address, so two units are never joined as one stream; until it is heard, that path is closed
//!   and the other plays alone. The second plays alone from the start only when nobody at all is
//!   heard on the first, or an announcement gives its sender. A stream never announced (typed in by a person), or set by a
//!   controller as an address alone (`by_address`), has no name to go by: it takes whoever sends
//!   there, one sender until that falls silent, which is said, once. A unicast stream takes any
//!   sender: only one socket gets its packets, so nothing can listen first.
//! - **Rule 22, another unit.** While it receives, the unit it plays is weighed against the one it
//!   is known by ([`Unit::like`]): another, or one that cannot be told, is played (a spare takes
//!   over by name) and flagged `unit_replaced`, until a person points the subscription at its
//!   stream again ([`Resolver::accept`]) or the unit turns out to be, or is again, the known one.

use std::collections::{BTreeMap, VecDeque};
use std::net::Ipv4Addr;

use anyway_stream_proto::sdp::{RefClock, Sdp, StreamInfo};

use crate::patch::{MapEntry, Subscription, MAX_CHANNELS};
use crate::unit::{Likeness, Unit};

/// Rules 1 and 9: what a subscription with no description says while no stream of its name is
/// announced. It is missing, and keeps looking for as long as it is enabled: every sighting is
/// weighed against it as it comes, however late (a SAP sender that started long before repeats
/// about every 30 s; a RAVENNA listing is found as soon as it is asked for).
pub const NOT_ANNOUNCED: &str = "missing: not announced yet; still looking";

/// Rule 9: this long without a packet is "missing".
pub const MISSING_AFTER_MS: u64 = 2_000;
/// A path that is down is joined with the source filter announced now, while the other path plays,
/// this often at most.
pub const FILTER_AGAIN_MS: u64 = 30_000;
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

/// Rule 18: the jumps of a playout, within [`RESYNCING_WINDOW_MS`], that make a subscription
/// that receives "resyncing".
pub const RESYNCING_JUMPS: u64 = 3;
/// Rule 18: the window the jumps are counted in.
pub const RESYNCING_WINDOW_MS: u64 = 10_000;
/// Rule 16: the most sources held; a new one past this is not looked at.
pub const MAX_SOURCES: usize = 1024;
/// Rule 14: how long one path of two brings nothing while the other brings the stream before
/// it is said to be down.
pub const PATH_DOWN_MS: u64 = 1_000;
/// Rule 21: how often the runner looks at who sends to a session's addresses.
pub const LOOK_EVERY_MS: u64 = 1_000;
/// Rule 21: a stream received this long with nothing announcing it is said to be played by its
/// address alone (discovery itself gives up on an announcement not repeated for as long).
pub const UNANNOUNCED_MS: u64 = 300_000;
/// Rule 21: how long the runner listens for a sender its announcements give before it takes
/// another that no other name announces.
pub const LISTEN_MS: u64 = 100;

/// Rule 17: the announcer part of a SAP key ("sap <host> <session id>"), None for other keys.
fn sap_announcer(key: &str) -> Option<&str> {
    key.strip_prefix("sap ")?
        .rsplit_once(' ')
        .map(|(host, _)| host)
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
    /// Rule 22: what changed, while `flags.unit_replaced` is set.
    pub replaced: Option<String>,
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
    pub delay_ms: Option<f32>,
    /// Lost packets, late packets, gaps played, resyncs.
    pub counters: [u64; 4],
    /// Which player the resyncs are counted by: a new number is a new player, whose count
    /// starts at 0. 0 = there is no player now, so nothing is counted.
    pub player: u64,
    /// Rule 14: what became of a second path the join asked for.
    pub second_path: SecondPath,
    /// Rule 21: the newest look at who sends to each path.
    pub senders: Senders,
    /// Rule 21: per path, the one sender the session takes packets from; None: any (unicast),
    /// or none found yet.
    pub from: [Option<Ipv4Addr>; 2],
}

/// Rule 21: whose packets a path's session is to take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TakeFrom {
    /// This sender's.
    Only(Ipv4Addr),
    /// The one [`choose_sender`] finds: `own` are the addresses its announcements give, `others`
    /// those other names' announcements give.
    Find {
        own: Vec<Ipv4Addr>,
        others: Vec<Ipv4Addr>,
    },
    /// For a second path: whoever sends the first path's packets there, and nobody while the
    /// first is not heard. The announcement followed gives no second path, so the one stored may
    /// be another unit's.
    Paired,
}

impl Default for TakeFrom {
    fn default() -> TakeFrom {
        TakeFrom::Find {
            own: Vec::new(),
            others: Vec::new(),
        }
    }
}

/// Rule 21: which of the senders `heard`, in the order they were heard, to take; None: none yet.
/// `listened`: for [`LISTEN_MS`] since the first was heard. One that none of its announcements
/// gives is taken only when it is alone, and no other name is announced there: else which is its
/// own cannot be told, and none is.
pub fn choose_sender(
    heard: &[Ipv4Addr],
    own: &[Ipv4Addr],
    others: &[Ipv4Addr],
    listened: bool,
) -> Option<Ipv4Addr> {
    if let Some(a) = heard.iter().find(|a| own.contains(a)) {
        return Some(*a);
    }
    // Where another name is announced too, a sender nobody claims may be that one's.
    match heard {
        _ if !others.is_empty() => None,
        [first, ..] if own.is_empty() => Some(*first),
        [only] if listened => Some(*only),
        _ => None,
    }
}

/// Rule 21: which addresses packets came from, as the runner last looked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Senders {
    /// Rises with each look; 0 before the first of a session.
    pub look: u64,
    /// Per path, each address heard; empty when none was, or when the path cannot be looked at
    /// (a unicast one, whose packets only one socket gets).
    pub paths: [Vec<Ipv4Addr>; 2],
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
        /// Rule 21: per path, whose packets are taken.
        from: [TakeFrom; 2],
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
    /// The state shown changed.
    Changed {
        id: u32,
        state: State,
    },
    /// A history line.
    Say {
        id: u32,
        line: String,
    },
}

/// One announcement on the network, with its own description.
#[derive(Clone)]
struct Source {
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
    /// Rule 17: when its key was first sighted; a new version does not change it.
    first_seen: u64,
    /// Rule 20: another name the same announcer gave the same address before, while that
    /// announcement has not gone: which of the two sends there cannot be told after a silence.
    over: Option<String>,
    /// Rule 20: those it replaced (rules 17 and 20) that have not timed out: discovery does not
    /// tell when one of their units sends again, so their names still count at their addresses.
    behind: Vec<Source>,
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
    /// Rule 21: per path, whose packets it takes, as the runner was told.
    from: [TakeFrom; 2],
    /// Rule 21: the last look taken.
    look: u64,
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
    /// Rule 21: the second path's sender last heard while the first path played too, so that its
    /// packets are known to be the first's.
    paired: Option<Ipv4Addr>,
    /// When it last had a packet.
    heard_ms: Option<u64>,
    /// Rule 21: that another device sends at its address, or that it is played by its address
    /// alone, has been said.
    stranger_said: bool,
    unannounced_said: bool,
    /// Since when it has been received with nothing announcing it.
    unannounced_since: Option<u64>,
    /// Rule 22: a person accepted the unit while nothing was received: the next one received is
    /// the one it is known by.
    accept_next: bool,
    enabled: bool,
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
    /// Rule 21: a controller set the address and named no device (no SDP, no Sender): it is
    /// played by its address, until its source is changed another way.
    by_address: bool,
    /// Rule 21: with `by_address`, the name last said to be heard there.
    heard_name: Option<String>,
    /// Rule 19: the same for their source filters.
    filter_set: [bool; 2],
    /// The path's session keeps another source filter than the one announced.
    filter_waits: [bool; 2],
    /// When a path that was down was last joined with a new filter while the other played.
    filter_joined_ms: Option<u64>,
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
    misfit_seen: Option<String>,
    state: State,
    /// The fine state and flags last announced with Changed; None = never announced.
    shown: Option<(Fine, Flags)>,
    /// Lines to say at the end of this call.
    lines: Vec<String>,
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

impl Sub {
    fn new(s: &Subscription) -> Sub {
        let mut sub = Sub {
            id: s.id,
            name: String::new(),
            unit: None,
            known: [None; 2],
            paired: None,
            heard_ms: None,
            stranger_said: false,
            unannounced_said: false,
            unannounced_since: None,
            accept_next: false,
            enabled: false,
            last_ptp: false,
            map: Vec::new(),
            two_paths: false,
            second: None,
            second_changed: false,
            path_down: None,
            stored_sdp: None,
            stored: None,
            set: [false; 2],
            by_address: false,
            heard_name: None,
            filter_set: [false; 2],
            filter_waits: [false; 2],
            filter_joined_ms: None,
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
                replaced: None,
            },
            shown: None,
            lines: Vec::new(),
        };
        sub.update(s);
        // Rule 21: whom it was playing before the engine started.
        if let (Some(unit), Some(stored)) = (&sub.unit, &sub.stored) {
            // The description stored may be another unit's than the one it is known by (one not
            // accepted yet): then its origin is all that is known of the sender.
            let same = unit.session == Some((stored.origin, stored.session_id));
            let from = |path: usize, s: &StreamInfo| {
                let sender = if same {
                    unit.from[path]
                } else {
                    Some(s.source.unwrap_or(s.origin))
                };
                sender.map(|a| (address(s), a))
            };
            sub.known = [
                from(0, stored),
                sub.second.as_ref().and_then(|s| from(1, s)),
            ];
        }
        sub
    }

    /// Rules 20 to 22: nothing is known of who sends.
    fn forget_unit(&mut self) {
        self.unit = None;
        self.known = [None; 2];
        self.paired = None;
        self.heard_ms = None;
        self.stranger_said = false;
        self.unannounced_said = false;
        self.unannounced_since = None;
        self.heard_name = None;
        self.accept_next = false;
        self.state.taken = None;
        self.state.replaced = None;
        self.state.flags.unit_replaced = false;
    }

    /// Takes the patch's facts. Returns true when a person or a controller pointed it at another
    /// stream (another name, or another device's session of the same name): the old one must be
    /// left.
    fn update(&mut self, s: &Subscription) -> bool {
        let renamed = !self.name.is_empty() && s.name != self.name;
        self.enabled = s.enabled;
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
            self.by_address = false;
            self.filter_set = [false; 2];
            self.state.flags.renamed = false;
            self.say(format!("now subscribed to {} (was {old})", s.name));
        } else {
            self.name = s.name.clone();
            self.unit = s.identity.as_deref().and_then(Unit::parse);
            let (sdp, stream) = parse_stored(given, &s.name);
            if sdp != self.stored_sdp {
                if !same_leg_opt(stream.as_ref(), self.stored.as_ref()) {
                    (self.set[0], self.filter_set[0]) = (false, false);
                    self.by_address = false;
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
        renamed || chosen
    }

    fn say(&mut self, line: impl Into<String>) {
        self.lines.push(line.into());
    }

    fn set_fine(&mut self, fine: Fine, line: impl Into<String>) {
        if self.state.fine != fine || self.shown.is_none() {
            if fine == Fine::Receiving && self.state.fine != Fine::Receiving {
                // Rule 18: counted from here.
                self.resync_samples.clear();
            }
            self.state.fine = fine;
            self.say(line);
        }
        if fine != Fine::Receiving {
            // Rule 18: the new state says why; the count starts again when it receives.
            self.state.flags.resyncing = false;
            self.resync_samples.clear();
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
                format!("resyncing: {jumps} resyncs in the last 10 s")
            } else {
                "no longer resyncing: no resyncs in the last 10 s".to_string()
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

    fn set_flag(&mut self, pick: fn(&mut Flags) -> &mut bool, on: bool, line: &str) {
        let flag = pick(&mut self.state.flags);
        if *flag != on {
            *flag = on;
            self.say(line);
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
                    self.say(format!("second path not played: {why}"));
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
                            PathState::Disagrees => format!(
                                "path {} down: what it brings disagrees with path {}",
                                path + 1,
                                2 - path
                            ),
                            _ => format!("path {} down", path + 1),
                        };
                        self.set_flag(pick, true, &line);
                    } else if !is_down && flag {
                        self.set_flag(pick, false, &format!("path {} back", path + 1));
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

    /// Whether a path's session keeps the source filter it has when another is announced: while
    /// the path plays, and until it has been silent long enough to have come up with the one it
    /// has.
    fn keeps_filter(&self, path: usize, now: u64) -> bool {
        let within = |since: u64, ms: u64| now.saturating_sub(since) < ms;
        if self.state.fine == Fine::Missing {
            return self
                .joined
                .as_ref()
                .is_some_and(|j| within(j.at_ms, MISSING_AFTER_MS));
        }
        match self.path_down {
            Some((p, since)) if p == path => {
                within(since, MISSING_AFTER_MS)
                    || self
                        .filter_joined_ms
                        .is_some_and(|t| within(t, FILTER_AGAIN_MS))
            }
            _ => true,
        }
    }

    /// The source filter a path is joined with: `announced`, unless the session keeps `has`.
    fn filter_for(
        &mut self,
        path: usize,
        has: Option<std::net::Ipv4Addr>,
        announced: Option<std::net::Ipv4Addr>,
        now: u64,
    ) -> Option<std::net::Ipv4Addr> {
        let keeps = self.keeps_filter(path, now);
        self.filter_waits[path] = keeps && has != announced;
        if keeps {
            return has;
        }
        if has != announced && self.state.fine != Fine::Missing {
            self.filter_joined_ms = Some(now);
        }
        announced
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
        let names_ptp = matches!(
            stream.ref_clock,
            RefClock::Ptp { .. } | RefClock::PtpTraceable
        );
        Action::Join {
            id: self.id,
            second,
            wait_for_ptp_ms: if self.last_ptp { PTP_WAIT_MS } else { 0 },
            stream_clock: force_stream_clock || !names_ptp,
            stream,
            // Filled in by `watch`, which sees every join before the runner does.
            from: Default::default(),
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
            from: Default::default(),
            look: 0,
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
            self.set_fine(Fine::Missing, "missing");
        }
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
                self.say(format!(
                    "missing for {} s: joining again, and every {} s while it stays missing",
                    REJOIN_MISSING_MS / 1000,
                    REJOIN_MISSING_MS / 1000
                ));
            }
        }
    }
}

/// Rule 8: why a stream cannot be played through this subscription's map.
fn misfit(map: &[MapEntry], stream: &StreamInfo) -> Option<String> {
    if stream.channels > MAX_CHANNELS {
        return Some(format!(
            "format mismatch: {} channels, at most {MAX_CHANNELS} are received",
            stream.channels
        ));
    }
    if stream.sample_rate != ENGINE_RATE {
        return Some(format!("format mismatch: {} Hz", stream.sample_rate));
    }
    let highest = map.iter().map(|m| m.channel).max().unwrap_or(0);
    if highest > stream.channels {
        return Some(format!(
            "format mismatch: channel {highest} of {}",
            stream.channels
        ));
    }
    None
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

/// What a session must be restarted for at the same address.
fn same_format(a: &StreamInfo, b: &StreamInfo) -> bool {
    a.encoding == b.encoding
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
    group
        .iter()
        .copied()
        .find(|s| {
            stored.is_some_and(|st| {
                same_address(st, &s.stream)
                    && same_format(st, &s.stream)
                    && st.source == s.stream.source
            })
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
                None => Target::Conflict,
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
    if sub.state.fine != Fine::Receiving {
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
    if !device || !sub.enabled || sub.map.is_empty() {
        sub.state.taken = None;
    }
    // Rule 13.
    if !device {
        sub.drop_out(acts);
        sub.set_conflict(false);
        return sub.set_fine(Fine::NoOutputDevice, "no output device");
    }
    if !sub.enabled {
        sub.drop_out(acts);
        sub.set_conflict(false);
        return sub.set_fine(Fine::Disabled, "disabled");
    }
    if sub.map.is_empty() {
        sub.drop_out(acts);
        sub.set_conflict(false);
        return sub.set_fine(Fine::NoOutputs, "no outputs");
    }
    // Rule 20.
    let mut taken = taken_by(sub, sources).map(str::to_string);
    let joined_at = sub.joined.as_ref().map(|j| address(&j.stream));
    if taken.is_some() && joined_at.is_some_and(|at| sub.stored.as_ref().map(address) != Some(at)) {
        // Only where it was: it goes where its description says now, if that is its own.
        sub.drop_out(acts);
        taken = taken_by(sub, sources).map(str::to_string);
    }
    if let Some(other) = taken {
        if sub.state.taken.as_ref() != Some(&other) {
            let line = format!("{} is gone; its address is now used by {other}", sub.name);
            sub.drop_out(acts);
            sub.set_conflict(false);
            // Rule 19: what the controller asked for is not there: the name is followed again.
            (sub.set, sub.filter_set) = ([false; 2], [false; 2]);
            let at = sub.stored.as_ref().map(address);
            sub.state.untold = sources
                .iter()
                .any(|s| Some(address(&s.stream)) == at && sub.is_untold(s));
            sub.state.taken = Some(other);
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
            if !announced && !key_held {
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
                        .or_else(|| misfit(&sub.map, &stored))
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
        // An announcement's new filter waits until the path is silent.
        (_, Some(j)) if same_address(&j.stream, &stream) => {
            let has = j.stream.source;
            stream.source = sub.filter_for(0, has, stream.source, now);
        }
        _ => {}
    }
    // Rule 8: a stream that does not fit is not played, and not remembered.
    if let Some(line) = misfit(&sub.map, &stream) {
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
            let line = format!(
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
                        sub.lines.push(format!(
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
            j.stream = stream;
            j.announced_second = source.second.clone();
            j.key = key;
            sub.restart(acts, now, false);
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

/// The addresses that could be the sender of the stream this announcement describes: its origin,
/// its source filter, and the host that announced it.
fn claims(source: &Source) -> impl Iterator<Item = Ipv4Addr> + '_ {
    let sections = std::iter::once(&source.stream).chain(&source.second);
    sections
        .flat_map(|s| [Some(s.origin), s.source])
        .chain([source.heard_from])
        .flatten()
}

/// Whether the announcement has a stream at this address.
fn is_at(source: &Source, at: Address) -> bool {
    address(&source.stream) == at
        || source.second.as_ref().is_some_and(|s| address(s) == at)
        || source.addresses.contains(&at)
}

/// The announcements at `at` under the subscription's own name, and those of others: other names,
/// from no origin that also announces its own there (one unit may offer one stream under two
/// names, by SAP and by RAVENNA).
///
/// One of its own name that cannot be told from another's (`is_untold`) is among the others.
/// Played by its address (`by_address`), none is another's. A description a controller gave
/// (rule 19) may name the stream otherwise than its sender's announcement does: the same origin
/// and session is its own.
fn announced_at<'a>(
    sub: &Sub,
    sources: &'a [Source],
    at: Address,
) -> (Vec<&'a Source>, Vec<&'a Source>) {
    if sub.by_address {
        return (Vec::new(), Vec::new());
    }
    let given = sub.stored.as_ref().filter(|_| sub.stands(0));
    let same = |s: &Source| {
        given.is_some_and(|g| (g.origin, g.session_id) == (s.stream.origin, s.stream.session_id))
    };
    let behind = sources
        .iter()
        .flat_map(|s| &s.behind)
        .filter(|s| s.stream.name != sub.name && !same(s));
    let (own, others): (Vec<&Source>, Vec<&Source>) = sources
        .iter()
        .chain(behind)
        .filter(|s| is_at(s, at))
        .partition(|s| (s.stream.name == sub.name || same(s)) && !sub.is_untold(s));
    let others = others
        .into_iter()
        .filter(|o| !own.iter().any(|m| m.stream.origin == o.stream.origin))
        .collect();
    (own, others)
}

/// Whether `a` is the sender of another name announced there, and of none of its own.
fn is_strange(own: &[&Source], others: &[&Source], a: Ipv4Addr) -> bool {
    let claimed = |list: &[&Source]| list.iter().any(|s| claims(s).any(|c| c == a));
    !claimed(own) && claimed(others)
}

impl Sub {
    /// Rule 20: whether this announcement of its name cannot be told from another name's: its unit
    /// gave the address another name before, or that name's unit gave it this one, and after a
    /// silence, with nothing announced since, either may send.
    fn is_untold(&self, s: &Source) -> bool {
        let playing = self.state.fine == Fine::Receiving
            && claims(s).any(|c| self.known.iter().flatten().any(|(_, k)| *k == c));
        s.over.is_some() && !playing && self.heard_ms.is_some_and(|t| s.at_ms <= t)
    }

    /// Rule 21: the known sender of path `path`, when that is still sent to `at`.
    fn known_at(&self, path: usize, at: Address) -> Option<Ipv4Addr> {
        self.known[path].filter(|(a, _)| *a == at).map(|(_, s)| s)
    }

    fn say_stranger(&mut self, a: Ipv4Addr) {
        if !self.stranger_said {
            self.stranger_said = true;
            self.say(format!(
                "not played: {a} sends to its address, and nothing announced says that is {}",
                self.name
            ));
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
}

/// Rule 20: another name announced where this subscription is joined (or would be, from its stored
/// description), and its own not: the subscription's stream is not there any more.
fn taken_by<'a>(sub: &Sub, sources: &'a [Source]) -> Option<&'a str> {
    // The first path's: a second one that is another's is closed by itself (`watch`).
    let at = sub.paths_at()[0]?;
    let (own, others) = announced_at(sub, sources, at);
    if !own.is_empty() {
        return None;
    }
    // Still playing what it played, from a sender that is none of the others.
    let playing = sub.state.fine == Fine::Receiving;
    let known = sub.known_at(0, at).filter(|_| playing);
    others
        .into_iter()
        .find(|o| known.is_none_or(|k| claims(o).any(|c| c == k)))
        .map(|o| match &o.over {
            Some(name) if o.stream.name == sub.name => name.as_str(),
            _ => o.stream.name.as_str(),
        })
}

/// Rule 21: whose packets a session is to take on path `path`, sent to `at` with the source
/// filter `filter`.
fn take_from(
    sub: &Sub,
    sources: &[Source],
    path: usize,
    at: Address,
    filter: Option<Ipv4Addr>,
) -> TakeFrom {
    if let Some(a) = filter {
        return TakeFrom::Only(a);
    }
    if !at.0.is_multicast() {
        return TakeFrom::default();
    }
    let known = sub.known_at(path, at);
    if let (Some(a), Fine::Receiving) = (known, sub.state.fine) {
        return TakeFrom::Only(a);
    }
    let (own, others) = announced_at(sub, sources, at);
    let list = |from: &[&Source]| {
        let mut all: Vec<Ipv4Addr> = from.iter().flat_map(|s| claims(s)).collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    let (own_from, mut others_from) = (list(&own), list(&others));
    others_from.retain(|a| !own_from.contains(a));
    let find = TakeFrom::Find {
        own: own_from,
        others: others_from,
    };
    match (known, own.iter().max_by_key(|s| s.at_ms)) {
        (Some(a), Some(newest)) => {
            let anew = sub.heard_ms.is_none_or(|t| newest.at_ms > t);
            if !anew || claims(newest).any(|c| c == a) {
                TakeFrom::Only(a)
            } else {
                find
            }
        }
        // Not announced now. Never announced: whoever sends, or, for a description a controller
        // gave (rule 19), its origin first.
        (Some(a), None) if sub.unit.is_some() && !sub.by_address => TakeFrom::Only(a),
        (None, None) if path == 1 && sub.unit.is_some() && !sub.by_address => TakeFrom::Paired,
        (None, None) if path == 0 && sub.stands(0) && !sub.by_address => match find {
            TakeFrom::Find { others, .. } => TakeFrom::Find {
                own: sub.stored.iter().map(|s| s.origin).collect(),
                others,
            },
            only => only,
        },
        _ => find,
    }
}

/// Rule 21: gives each join made in this call the senders it is to take packets from, and joins a
/// session with no audio again when those are to change.
fn watch(sub: &mut Sub, sources: &[Source], now: u64, acts: &mut Vec<Action>) {
    // The known sender announces another name there now (its unit was given another stream, or
    // its address another unit): whoever it was, it is not its own any more, playing or not.
    let mut evicted = false;
    // A second path that only another name is announced at brings the first's packets while the
    // first is there to compare it with; once that is down, nothing says whose they are.
    if let (Some((0, _)), Some(at)) = (sub.path_down, sub.paths_at()[1]) {
        let (own, others) = announced_at(sub, sources, at);
        let compared = sub.paired.is_some() && sub.paired == sub.known_at(1, at);
        let claimed = |a| own.iter().any(|s| claims(s).any(|c| c == a));
        let its = compared || sub.known_at(1, at).is_some_and(claimed);
        if !others.is_empty() && (own.is_empty() || !its) && sub.known[1].take().is_some() {
            evicted = sub.joined.is_some();
        }
    }
    for (path, at) in sub.paths_at().into_iter().enumerate() {
        let Some((at, known)) = at.and_then(|at| Some((at, sub.known_at(path, at)?))) else {
            continue;
        };
        let (own, others) = announced_at(sub, sources, at);
        if is_strange(&own, &others, known) {
            sub.known[path] = None;
            if path == 0 {
                sub.known[1] = None;
            }
            evicted = sub.joined.is_some();
        }
    }
    let Some(j) = &sub.joined else {
        return;
    };
    let second = j.second.as_ref();
    let mut want = [
        take_from(sub, sources, 0, address(&j.stream), j.stream.source),
        second.map_or_else(TakeFrom::default, |s| {
            take_from(sub, sources, 1, address(s), s.source)
        }),
    ];
    // The second path's sender is known with the first's: another first has a second of its own.
    if let (TakeFrom::Find { .. }, true) = (&want[0], second.is_some_and(|s| s.source.is_none())) {
        sub.known[1] = None;
        want[1] = second.map_or_else(TakeFrom::default, |s| {
            take_from(sub, sources, 1, address(s), None)
        });
    }
    let id = sub.id;
    let joined_now = acts
        .iter()
        .any(|a| matches!(a, Action::Join { id: i, .. } if *i == id));
    let silent = matches!(sub.state.fine, Fine::Missing | Fine::Found);
    let beside = sub.filter_joined_ms == Some(now) && sub.state.fine == Fine::Receiving;
    if !joined_now {
        if !evicted && !(silent && want != j.from) {
            return;
        }
        let at_ms = j.at_ms;
        sub.restart(acts, now, false);
        if let Some(j) = sub.joined.as_mut().filter(|_| !evicted) {
            // Still the join it was, for when it is missing.
            j.at_ms = at_ms;
        }
    }
    if let Some(j) = sub.joined.as_mut() {
        j.from = want.clone();
        j.look = 0;
    }
    for a in acts.iter_mut() {
        if let Action::Join {
            id: i,
            from,
            over_running,
            ..
        } = a
        {
            if *i == id {
                // For a path that is down while the other plays: over the session that runs.
                *over_running = beside;
                *from = want.clone();
            }
        }
    }
}

/// Rule 21: takes in whose packets the session plays, and, while it is silent, who else sends.
fn look_at_senders(
    sub: &mut Sub,
    sources: &[Source],
    devices: &BTreeMap<Ipv4Addr, Option<String>>,
    report: &Report,
) {
    let Some(j) = sub.joined.as_mut() else {
        return;
    };
    let new_look = report.senders.look != 0 && report.senders.look != j.look;
    j.look = report.senders.look;
    let at = [Some(address(&j.stream)), j.second.as_ref().map(address)];
    let held = j.from.clone();
    if matches!(&report.second_path, SecondPath::Played { paths } if *paths == [PathState::Active; 2])
    {
        sub.paired = report.from[1];
    }
    for path in 0..2 {
        let Some(at) = at[path] else { continue };
        if let (Some(a), Some(_)) = (report.from[path], report.packet_age_ms) {
            if path == 0 && sub.known_at(0, at) != Some(a) {
                // Another unit's: its second path is not the one known.
                sub.known[1] = None;
            }
            sub.known[path] = Some((at, a));
        }
        let heard = &report.senders.paths[path];
        if !new_look || heard.is_empty() || sub.state.fine == Fine::Receiving {
            continue;
        }
        let (own, others) = announced_at(sub, sources, at);
        let id = |a: Ipv4Addr| devices.get(&a).cloned().flatten();
        match &held[path] {
            TakeFrom::Only(only) if !heard.contains(only) => {
                let vouched = |a: &&Ipv4Addr| {
                    own.iter().any(|s| claims(s).any(|c| c == **a))
                        || (id(*only).is_some()
                            && id(*only) == id(**a)
                            && !is_strange(&own, &others, **a))
                };
                if let Some(&a) = heard.iter().find(vouched).filter(|_| path == 0) {
                    // `watch` joins again for it; its second path is found by the runner.
                    sub.known = [Some((at, a)), None];
                    return;
                } else {
                    sub.say_stranger(heard[0]);
                }
            }
            TakeFrom::Find { own, others } if choose_sender(heard, own, others, true).is_none() => {
                sub.say_stranger(heard[0]);
            }
            _ => {}
        }
    }
}

/// Rule 22: weighs the unit it plays against the one it is known by.
fn weigh_unit(
    sub: &mut Sub,
    sources: &[Source],
    devices: &BTreeMap<Ipv4Addr, Option<String>>,
    now_ms: u64,
    acts: &mut Vec<Action>,
) {
    let Some(j) = sub.joined.as_ref() else {
        return;
    };
    if sub.state.fine != Fine::Receiving {
        return;
    }
    let first = address(&j.stream);
    if sub.by_address {
        // Rule 21: whoever sends is right; which name that is, is said.
        let sender = sub.known_at(0, first);
        let heard = sources
            .iter()
            .find(|s| is_at(s, first) && sender.is_some_and(|a| claims(s).any(|c| c == a)))
            .map(|s| s.stream.name.clone());
        if heard.is_some() && heard != sub.heard_name {
            let name = heard.as_deref().unwrap_or_default();
            sub.say(format!(
                "played by the address a controller set: {name} is announced there"
            ));
            sub.heard_name = heard;
        }
        return;
    }
    // The second path's only when its packets were compared with the first's.
    let second = j.second.as_ref();
    let from = [
        sub.known_at(0, first),
        second
            .and_then(|s| sub.known_at(1, address(s)))
            .filter(|a| Some(*a) == sub.paired),
    ];
    // The announcement of the sender heard, else the one followed.
    let (own, _) = announced_at(sub, sources, first);
    let source = own
        .iter()
        .find(|s| from[0].is_some_and(|a| claims(s).any(|c| c == a)))
        .or_else(|| own.iter().find(|s| Some(&s.key) == j.key.as_ref()));
    let known_by = sub.unit.as_ref().filter(|_| !sub.accept_next);
    if source.is_none() && known_by.is_none() {
        // Rule 21: never announced.
        let since = *sub.unannounced_since.get_or_insert(now_ms);
        if !sub.unannounced_said && now_ms.saturating_sub(since) >= UNANNOUNCED_MS {
            sub.unannounced_said = true;
            sub.say("played by its address alone: nothing announces it, so which device sends there cannot be checked");
        }
        return;
    }
    sub.unannounced_since = None;
    let claimed = from[0].is_some_and(|a| source.is_some_and(|s| claims(s).any(|c| c == a)));
    if from[0].is_some() && !claimed && known_by.is_some_and(|u| u.from[0] == from[0]) {
        // The sender it is known by, which nothing announces now: what is announced under the
        // name is another's, and says nothing of this one.
        return;
    }
    let described = source.map_or(&j.stream, |s| &s.stream);
    let sender = from[0].unwrap_or(described.origin);
    let now = Unit {
        device: devices.get(&sender).cloned().flatten(),
        from,
        session: Some((described.origin, described.session_id)),
    };
    let likeness = known_by.map(|u| (u.like(&now), u.updated(&now)));
    let kept = match likeness {
        None => now,
        Some((Likeness::Same, updated)) => {
            if sub.state.flags.unit_replaced {
                sub.state.replaced = None;
                sub.set_flag(
                    |f| &mut f.unit_replaced,
                    false,
                    "it is the unit it was known by",
                );
            }
            updated
        }
        Some((other, _)) => {
            let was = sub.unit.as_ref().map(Unit::words).unwrap_or_default();
            let what = match other {
                Likeness::Other => "another unit has the name",
                _ => "a unit that cannot be told to be the same has the name",
            };
            let line = format!("unit replaced: {what}: {}, was {was}", now.words());
            sub.set_flag(|f| &mut f.unit_replaced, true, &line);
            sub.state.replaced = Some(format!("{}, was {was}", now.words()));
            return;
        }
    };
    sub.accept_next = false;
    if sub.unit.as_ref() != Some(&kept) {
        if let Some(sdp) = sub.stored_sdp.clone() {
            acts.push(Action::Remember {
                id: sub.id,
                sdp,
                identity: Some(kept.to_text()),
                name: None,
                last_ptp: None,
            });
            sub.unit = Some(kept);
        }
    }
}

pub struct Resolver {
    subs: BTreeMap<u32, Sub>,
    /// Every source sighted, one per announcement (key).
    sources: Vec<Source>,
    /// Rule 17: each source replaced by a newer session, with the key of the one that replaced
    /// it: given back if that one goes while it is still announced.
    retired: Vec<(Source, String)>,
    device_present: bool,
    /// The device ID DNS-SD gives the device at each address; None where two devices are found
    /// at one address (one of them gone, and not yet dropped).
    devices: BTreeMap<Ipv4Addr, Option<String>>,
    /// Sightings so far, to tell which source is newest.
    sightings: u64,
    /// Rule 16: that sources were turned away has been said.
    full_said: bool,
}

impl Resolver {
    /// At start: every enabled subscription with a stored description is joined at once (wait_for_ptp_ms = PTP_WAIT_MS if last_ptp, else 0).
    pub fn new(
        subs: &[Subscription],
        device_present: bool,
        now_ms: u64,
    ) -> (Resolver, Vec<Action>) {
        let mut r = Resolver {
            subs: subs.iter().map(|s| (s.id, Sub::new(s))).collect(),
            sources: Vec::new(),
            retired: Vec::new(),
            device_present,
            devices: BTreeMap::new(),
            sightings: 0,
            full_said: false,
        };
        let acts = r.evaluate_all(now_ms, Vec::new());
        (r, acts)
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
            .filter(|s| {
                let st = &s.stream;
                st.destination == group
                    && port.is_none_or(|p| p == st.port)
                    && source.is_none_or(|a| st.source.unwrap_or(st.origin) == a)
            })
            .max_by_key(|s| s.seen)
            .map(|s| &s.stream)
    }

    /// A sighting replaces the earlier one under its key, wherever that was sent; each
    /// announcement keeps its own description. Rule 16: past MAX_SOURCES a new key is turned
    /// away (said once, at the first), and nothing is evaluated for it.
    pub fn found(&mut self, now_ms: u64, sighting: Sighting) -> Vec<Action> {
        let Sighting {
            stream,
            key,
            heard_from,
            second,
            addresses,
        } = sighting;
        self.sightings += 1;
        let seen = self.sightings;
        let name = stream.name.clone();
        let sent_to = address(&stream);
        // Rule 17: a replaced session sighted again (a new version) keeps its rank, and is
        // weighed again below.
        if let Some(i) = self.retired.iter().position(|(s, _)| s.key == key) {
            let (source, _) = self.retired.remove(i);
            self.sources.push(source);
        }
        let full = self.sources.len() + self.retired.len() >= MAX_SOURCES;
        match self.sources.iter_mut().find(|s| s.key == key) {
            Some(s) => {
                s.stream = stream;
                s.heard_from = heard_from;
                s.second = second;
                s.addresses = addresses;
                s.seen = seen;
                s.at_ms = now_ms;
            }
            None if full => {
                if self.full_said {
                    return Vec::new();
                }
                self.full_said = true;
                return vec![Action::Say {
                    id: 0,
                    line: format!(
                        "{MAX_SOURCES} announcements are held: new ones are not looked at until some go"
                    ),
                }];
            }
            None => self.sources.push(Source {
                key,
                stream,
                heard_from,
                second,
                addresses,
                seen,
                first_seen: seen,
                over: None,
                behind: Vec::new(),
                at_ms: now_ms,
            }),
        }
        self.retire(&name);
        self.retire_renamed(sent_to);
        self.link_replaced();
        self.evaluate_all(now_ms, Vec::new())
    }

    /// Rule 17: among the SAP sources of one announcer and this name, ranked by when each key was
    /// first sighted (a new version changes nothing), the one first sighted last replaces each
    /// older one that is at its address, or that no enabled subscription holds: joined to it, or
    /// with it as its stored description (or the one a pending move went to), while it is Found
    /// or Receiving.
    /// A session that followed a replaced source follows the newest. Returns whether any was
    /// replaced.
    fn retire(&mut self, name: &str) -> bool {
        let holds = |sub: &Sub, s: &Source| {
            let joined = sub.joined.as_ref().is_some_and(|j| match &j.key {
                Some(k) => *k == s.key,
                None => same_address(&j.stream, &s.stream),
            });
            let stored = sub
                .stored_now()
                .is_some_and(|st| st.name == s.stream.name && same_address(st, &s.stream));
            sub.enabled
                && matches!(sub.state.fine, Fine::Found | Fine::Receiving)
                && (joined || stored)
        };
        let mut gone: Vec<(String, String)> = Vec::new();
        for s in self.sources.iter().filter(|s| s.stream.name == name) {
            let Some(announcer) = sap_announcer(&s.key) else {
                continue;
            };
            let newest = self
                .sources
                .iter()
                .filter(|t| t.stream.name == name && sap_announcer(&t.key) == Some(announcer))
                .max_by_key(|t| t.first_seen)
                .expect("s is among them");
            if newest.key == s.key {
                continue;
            }
            let safe = same_address(&s.stream, &newest.stream)
                || !self.subs.values().any(|sub| holds(sub, s));
            if safe {
                gone.push((s.key.clone(), newest.key.clone()));
            }
        }
        if gone.is_empty() {
            return false;
        }
        let (old, kept): (Vec<Source>, Vec<Source>) = std::mem::take(&mut self.sources)
            .into_iter()
            .partition(|s| gone.iter().any(|(old, _)| *old == s.key));
        self.sources = kept;
        for s in old {
            let by = gone
                .iter()
                .find(|(old, _)| *old == s.key)
                .map(|(_, new)| new.clone())
                .expect("partitioned on it");
            self.retired.push((s, by));
        }
        for sub in self.subs.values_mut() {
            if let Some(j) = sub.joined.as_mut() {
                if let Some((_, new)) = gone.iter().find(|(old, _)| j.key.as_ref() == Some(old)) {
                    j.key = Some(new.clone());
                }
            }
        }
        true
    }

    /// The announcement with this key went. Rule 17: the sessions it replaced that are still
    /// announced are given back, and weighed again against the others of their announcer.
    pub fn lost(&mut self, now_ms: u64, key: &str) -> Vec<Action> {
        let before = self.sources.len() + self.retired.len();
        self.sources.retain(|s| s.key != key);
        self.retired.retain(|(s, _)| s.key != key);
        if self.sources.len() + self.retired.len() == before {
            return Vec::new();
        }
        // Rule 20: what a source stands over is told apart from it once that has gone.
        let gone_over: Vec<String> = self
            .sources
            .iter()
            .filter(|s| s.over.is_some())
            .filter(|s| !self.retired.iter().any(|(_, by)| *by == s.key))
            .map(|s| s.key.clone())
            .collect();
        for s in self
            .sources
            .iter_mut()
            .filter(|s| gone_over.contains(&s.key))
        {
            s.over = None;
        }
        let (back, still): (Vec<_>, Vec<_>) = std::mem::take(&mut self.retired)
            .into_iter()
            .partition(|(_, by)| by == key);
        self.retired = still;
        let mut names: Vec<String> = Vec::new();
        for (source, _) in back {
            if !names.contains(&source.stream.name) {
                names.push(source.stream.name.clone());
            }
            self.sources.push(source);
        }
        for name in &names {
            self.retire(name);
        }
        self.link_replaced();
        self.evaluate_all(now_ms, Vec::new())
    }

    /// Rule 20: of the SAP sources one announcer has at `at` under different names, the one
    /// first sighted last replaces the others: one unit does not send two streams to one
    /// address, so it was renamed (or its address was given to another unit) with no
    /// withdrawal heard. Given back as rule 17's are, if the newer goes first.
    fn retire_renamed(&mut self, at: Address) {
        let here = |s: &Source| address(&s.stream) == at;
        let newest: Vec<(String, String, u64)> = self
            .sources
            .iter()
            .filter(|s| here(s))
            .filter_map(|s| Some((s, sap_announcer(&s.key)?)))
            .filter(|(s, a)| {
                !self.sources.iter().any(|t| {
                    here(t) && sap_announcer(&t.key) == Some(a) && t.first_seen > s.first_seen
                })
            })
            .map(|(s, a)| (a.to_string(), s.key.clone(), s.first_seen))
            .collect();
        for (announcer, key, first_seen) in newest {
            let (old, kept): (Vec<Source>, Vec<Source>) = std::mem::take(&mut self.sources)
                .into_iter()
                .partition(|s| {
                    here(s)
                        && sap_announcer(&s.key) == Some(&announcer)
                        && s.first_seen < first_seen
                });
            self.sources = kept;
            if let Some(other) = old.iter().map(|s| &s.stream.name).next_back().cloned() {
                if let Some(s) = self.sources.iter_mut().find(|s| s.key == key) {
                    if s.stream.name != other {
                        s.over = Some(other);
                    }
                }
            }
            self.retired
                .extend(old.into_iter().map(|s| (s, key.clone())));
        }
    }

    /// Gives each source those it stands in front of, through any replaced in between.
    fn link_replaced(&mut self) {
        let front = |key: &str| {
            let mut key = key;
            // As many steps as there are replaced ones, at most.
            for _ in 0..=self.retired.len() {
                match self.retired.iter().find(|(s, _)| s.key == key) {
                    Some((_, by)) => key = by,
                    None => break,
                }
            }
            key.to_string()
        };
        let fronts: Vec<String> = self.retired.iter().map(|(s, _)| front(&s.key)).collect();
        for s in &mut self.sources {
            s.behind = self
                .retired
                .iter()
                .zip(&fronts)
                .filter(|(_, f)| **f == s.key)
                .map(|((old, _), _)| Source {
                    behind: Vec::new(),
                    ..old.clone()
                })
                .collect();
        }
    }

    /// The device ID DNS-SD gives the device at each address (None where two are found at one):
    /// rules 21 and 22, weighed at the next reports.
    pub fn set_devices(&mut self, devices: BTreeMap<Ipv4Addr, Option<String>>) {
        self.devices = devices;
    }

    /// Rule 22: a person pointed the subscription at its stream again: the unit it plays now is
    /// the one it is known by. A silent one is looked for as a new subscription is.
    pub fn accept(&mut self, now_ms: u64, id: u32) -> Vec<Action> {
        let mut acts = Vec::new();
        if let Some(sub) = self.subs.get_mut(&id) {
            if sub.state.fine != Fine::Receiving {
                // Silent: whoever its name's announcements give is right, whatever it knew.
                sub.forget_unit();
                evaluate(sub, &self.sources, self.device_present, now_ms, &mut acts);
            }
            sub.accept_next = true;
            if sub.state.flags.unit_replaced {
                sub.state.replaced = None;
                sub.set_flag(|f| &mut f.unit_replaced, false, "the new unit is accepted");
                weigh_unit(sub, &self.sources, &self.devices, now_ms, &mut acts);
            }
        }
        self.finish(now_ms, acts)
    }

    pub fn report(&mut self, now_ms: u64, id: u32, report: Report) -> Vec<Action> {
        let mut acts = Vec::new();
        let Some(sub) = self.subs.get_mut(&id) else {
            return acts;
        };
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
        let names_ptp = matches!(
            j.stream.ref_clock,
            RefClock::Ptp { .. } | RefClock::PtpTraceable
        );

        // Rule 11: say the error once; tick joins again every RETRY_MS until healthy.
        match &report.failed {
            Some(e) if j.retry_at_ms.is_none() => {
                j.retry_at_ms = Some(now_ms + RETRY_MS);
                sub.say(format!("failed: {e}"));
            }
            Some(_) => {}
            None => j.retry_at_ms = None,
        }

        // Rule 9.
        let j = sub.joined.as_mut().expect("joined above");
        // No session and no failure: the runner holds the join for a PTP lock (at most the
        // join's wait). Nothing is expected until it starts, so the missing clock waits too.
        if !report.joined && report.failed.is_none() {
            j.at_ms = now_ms;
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
                    sub.set_fine(Fine::Receiving, format!("receiving again after {secs} s"));
                }
                _ => {}
            }
        }
        look_at_senders(sub, &self.sources, &self.devices, &report);
        if sub.state.fine == Fine::Receiving {
            weigh_unit(sub, &self.sources, &self.devices, now_ms, &mut acts);
        }
        sub.check_missing(now_ms);
        // Rule 7: fallen silent, it may follow a stream that moved while it played.
        let went_missing = !was_missing && sub.state.fine == Fine::Missing;
        if went_missing {
            evaluate(sub, &self.sources, self.device_present, now_ms, &mut acts);
        }
        let name = sub.name.clone();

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
            self.retire_and_evaluate(&name, now_ms, &mut acts);
        }
        self.finish(now_ms, acts)
    }

    /// Rule 17, once a subscription has fallen silent: an older session it held on to may now be
    /// retired, and what follows from that is evaluated.
    fn retire_and_evaluate(&mut self, name: &str, now_ms: u64, acts: &mut Vec<Action>) {
        if self.retire(name) {
            self.link_replaced();
            for sub in self.subs.values_mut() {
                evaluate(sub, &self.sources, self.device_present, now_ms, acts);
            }
        }
    }

    pub fn tick(&mut self, now_ms: u64) -> Vec<Action> {
        let mut acts = Vec::new();
        let mut went_missing = Vec::new();
        for sub in self.subs.values_mut() {
            let was_missing = sub.state.fine == Fine::Missing;
            sub.check_missing(now_ms);
            if !was_missing && sub.state.fine == Fine::Missing {
                went_missing.push(sub.name.clone());
            }
            // Rule 7: while missing, a move held back for 30 s may be due.
            let moves_due = was_missing && sub.joined.is_some() && sub.streak.is_some();
            // A new filter waited for its path to be silent.
            let filter_due = sub.joined.is_some()
                && [0, 1]
                    .into_iter()
                    .any(|p| sub.filter_waits[p] && !sub.keeps_filter(p, now_ms));
            if filter_due || (sub.state.fine == Fine::Missing && (!was_missing || moves_due)) {
                evaluate(sub, &self.sources, self.device_present, now_ms, &mut acts);
            }
            sub.check_timers(&mut acts, now_ms);
        }
        for name in went_missing {
            self.retire_and_evaluate(&name, now_ms, &mut acts);
        }
        self.finish(now_ms, acts)
    }

    /// Added, re-enabled, disabled, remapped, lost some or every output. A map that changed while
    /// the subscription stays joined is a Refeed: the patch says who owns an output at once.
    pub fn upsert(&mut self, now_ms: u64, sub: &Subscription) -> Vec<Action> {
        self.upsert_as(now_ms, sub, None)
    }

    /// The same, with the addresses in it set by a controller (rule 19).
    /// `by_address`: the controller named no device with them (rule 21).
    pub fn upsert_set(&mut self, now_ms: u64, sub: &Subscription, by_address: bool) -> Vec<Action> {
        self.upsert_as(now_ms, sub, Some(by_address))
    }

    fn upsert_as(&mut self, now_ms: u64, sub: &Subscription, set: Option<bool>) -> Vec<Action> {
        let mut acts = Vec::new();
        let before = self.subs.get(&sub.id).map(|s| s.map.clone());
        match self.subs.get_mut(&sub.id) {
            Some(s) => {
                if s.update(sub) {
                    s.leave(&mut acts);
                }
            }
            None => {
                self.subs.insert(sub.id, Sub::new(sub));
            }
        }
        if let Some(s) = self.subs.get_mut(&sub.id) {
            if let Some(by_address) = set {
                // Asked for now: no wait of rule 7.
                (s.set, s.filter_set) = ([true; 2], [true; 2]);
                s.by_address = by_address;
                s.streak = None;
            }
            evaluate(s, &self.sources, self.device_present, now_ms, &mut acts);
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
            if before.is_some_and(|m| m != s.map) && !joined_or_left && s.joined.is_some() {
                acts.push(Action::Refeed { id: sub.id });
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

    /// The streams a subscription is joined on now: its first path's, and its second's if it
    /// is joined on one. None: it has no session.
    pub fn joined(&self, id: u32) -> Option<(&StreamInfo, Option<&StreamInfo>)> {
        let j = self.subs.get(&id)?.joined.as_ref()?;
        Some((&j.stream, j.second.as_ref()))
    }

    fn evaluate_all(&mut self, now_ms: u64, mut acts: Vec<Action>) -> Vec<Action> {
        for sub in self.subs.values_mut() {
            evaluate(sub, &self.sources, self.device_present, now_ms, &mut acts);
        }
        self.finish(now_ms, acts)
    }

    /// Rule 15: one Changed and one Say for each subscription whose state shown changed; a Say
    /// alone for one that has something to say without a change (an error, a move).
    ///
    /// Rule 21 is applied here too, to every join made on the way.
    fn finish(&mut self, now_ms: u64, mut acts: Vec<Action>) -> Vec<Action> {
        for sub in self.subs.values_mut() {
            watch(sub, &self.sources, now_ms, &mut acts);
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
                    line: std::mem::take(&mut sub.lines).join("; "),
                });
            }
        }
        acts
    }
}

#[cfg(test)]
mod tests;
