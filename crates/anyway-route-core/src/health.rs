// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Network health: a short history of the engine's PTP clock and of each subscription, and the
//! alerts read from it. Pure: no I/O, no threads, no clock but the times each call is given.
//!
//! **The history.** Once a second ([`SAMPLE_MS`]) the engine's clock (offset, path delay,
//! jitter, leader, lock) and each subscription's counts (lost, late and resyncs in that second,
//! whether it was missing, its tightest margin) are kept as one point, in rings of
//! [`HISTORY_POINTS`] points (5 minutes). Each ring is allocated once, when the clock or the
//! subscription is first seen; a point is a few plain numbers, so taking one allocates
//! nothing, and no packet ever passes through here (the engine's passes give the counts its
//! sessions keep).
//!
//! **The alerts**, each with hysteresis: raised only once its condition has held for the time
//! given, and cleared only once the opposite has held for the time given, so a condition that
//! comes and goes stays raised rather than raised and cleared by turns. Times are measured on
//! the points, so in fact they are up to a second longer.
//!
//! | Alert | Level | Raised when | Cleared when |
//! |---|---|---|---|
//! | clock unlocked | fail | a PTP clock runs and is not locked for 10 s | locked for 10 s, or no clock runs for 10 s |
//! | leader changed | warn | the leader followed changes from one known leader to another | no change for 60 s |
//! | silence | fail | an enabled subscription is missing (no packet for 2 s, rule 9) for 5 s | receiving for 5 s; at once when disabled |
//! | sync lost | warn | the clock a subscription is timed by lost its lock (flag 4, clock holdover) for 2 s | the flag down for 10 s |
//! | resyncing | warn | flag 512 (rule 18, its own hysteresis) is set | it is cleared |
//! | still heard | warn | a stream chosen for an output has not come for 2 s, and the one before is heard there | it has come, or the output plays nothing any more |
//! | margin low | warn | receiving, with a headroom under 1 ms in every second for 3 s | 2 ms or more in every second for 10 s |
//!
//! Four more are about the patch file and stand for the engine's life, from its start
//! ([`Health::stand`]); a restart that reads the file whole clears them:
//!
//! | Alert | Level | Raised when |
//! |---|---|---|
//! | patch recovered | warn | the patch file was damaged and its previous copy was read in its place |
//! | patch unreadable | fail | neither the patch file nor its previous copy could be read: an empty patch |
//! | changes not kept | warn | read-only (`--read-only`): changes are kept in memory only |
//! | pinned | warn | pinned (`--pinned`): the file decides, and changes are refused |
//!
//! The headroom is the tightest margin of a second (between the newest frame received and the
//! furthest one a block needed) plus the reach of the player's resampler: how much later the
//! packets could have come before silence was played. A second with no block played moves
//! neither way; a second between 1 and 2 ms agrees with the alert as it stands, so it stops a
//! raise or a clear on its way (each needs its whole time held without a break). For silence,
//! likewise, a second neither missing nor receiving (found, say) agrees with it as it stands.
//!
//! **Why these numbers** (all provisional):
//! - Clock unlocked, 10 s: a best-master election, or a leader's restart, unlocks a follower for
//!   a few seconds as a matter of course; an alert should mean it did not settle.
//! - Leader changed, held 60 s: a change is worth seeing, but once is enough; a further change
//!   within the minute holds it again rather than raising another.
//! - Silence, 5 s on top of rule 9's 2 s: a sender that restarts, or a switch port that comes
//!   back, is missing for a few seconds; 7 s in all with no packet is a stream that went.
//! - Sync lost, 2 s up, 10 s down: holdover plays on, so it is a warning; quick to say, slow to
//!   take back, as the lock tends to come and go before it holds.
//! - Margin low, under 1 ms, back at 2 ms: 1 ms is one AES67 packet time (the default), so under
//!   it one late packet more is a gap; 2 ms, two packets, is a clear margin again, and the gap
//!   between them keeps a link that sits at the edge from raising and clearing by turns.
//!
//! **What an alert says.** Its English, always; and for the clock's alerts the message's number and
//! details it was made from ([`crate::words`]), for a screen in another language. The two are set
//! together, and only when the English changes: a step of 1.50001 ms after one of 1.5 ms reads the
//! same, so it is no change.
//!
//! **Cost.** Each subscription keeps HISTORY_POINTS points of 32 bytes (about 9.4 KiB); the
//! clock keeps HISTORY_POINTS of 80 bytes (about 23.4 KiB) once. A point is taken once a second,
//! and costs one step for each subscription.

use crate::entry;
use crate::line::{self, Area, Line};
use std::collections::{BTreeMap, BTreeSet};

use crate::dropouts::Counts;
use crate::network::{ClockRole, ClockState};
use crate::resolve::{Fine, Flags};
use crate::words::Said;

/// How often a point is taken.
pub const SAMPLE_MS: u64 = 1_000;
/// Points kept in each ring: 5 minutes at one a second.
pub const HISTORY_POINTS: usize = 300;
/// The span the summaries are read over (GetHealth, /metrics).
pub const SUMMARY_MS: u64 = 60_000;
/// The span the tightest headroom and the counts that grade a link are read over.
pub const RECENT_MS: u64 = 10_000;

pub const CLOCK_UNLOCKED_RAISE_MS: u64 = 10_000;
pub const CLOCK_UNLOCKED_CLEAR_MS: u64 = 10_000;
pub const LEADER_CHANGED_HOLD_MS: u64 = 60_000;
/// Leader changes within this span that make thrashing (ER 1009 5.11), and how long without a
/// change clears it.
pub const THRASHING_SPAN_MS: u64 = 600_000;
pub const THRASHING_CHANGES: usize = 3;
/// How long a contested master, a step of the leader's time or a path delay jump stays raised
/// after the newest.
pub const PTP_EVENT_HOLD_MS: u64 = 600_000;
/// The window the PTP counts are compared over.
pub const PTP_WINDOW_MS: u64 = 10_000;
/// Syncs beyond this many times the stated rate are excess traffic (ER 1009 review, S2).
pub const PTP_EXCESS_RATIO: f64 = 1.5;
/// Excess traffic clears after this long within.
pub const PTP_EXCESS_CLEAR_MS: u64 = 60_000;
/// How long a clock role set from another host stays raised.
pub const ROLE_CHANGED_HOLD_MS: u64 = 3_600_000;
pub const SILENCE_RAISE_MS: u64 = 5_000;
pub const SILENCE_CLEAR_MS: u64 = 5_000;
pub const SYNC_LOST_RAISE_MS: u64 = 2_000;
pub const SYNC_LOST_CLEAR_MS: u64 = 10_000;
pub const MARGIN_LOW_RAISE_MS: u64 = 3_000;
pub const MARGIN_LOW_CLEAR_MS: u64 = 10_000;
/// Headroom under this is low.
pub const MARGIN_LOW_MS: f64 = 1.0;
/// Headroom at or over this is enough again.
pub const MARGIN_OK_MS: f64 = 2.0;

/// A ring of at most its capacity of points, oldest dropped first. Allocated once.
#[derive(Clone, Debug)]
pub struct Ring<T: Copy + Default> {
    buf: Box<[T]>,
    /// The index of the oldest point.
    start: usize,
    len: usize,
}

impl<T: Copy + Default> Ring<T> {
    pub fn new(capacity: usize) -> Ring<T> {
        Ring {
            buf: vec![T::default(); capacity.max(1)].into_boxed_slice(),
            start: 0,
            len: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Adds a point, dropping the oldest when full. Never allocates.
    pub fn push(&mut self, value: T) {
        let cap = self.buf.len();
        if self.len < cap {
            self.buf[(self.start + self.len) % cap] = value;
            self.len += 1;
        } else {
            self.buf[self.start] = value;
            self.start = (self.start + 1) % cap;
        }
    }

    /// The points, newest first.
    pub fn newest_first(&self) -> impl Iterator<Item = &T> + '_ {
        let cap = self.buf.len();
        (0..self.len)
            .rev()
            .map(move |i| &self.buf[(self.start + i) % cap])
    }

    pub fn newest(&self) -> Option<&T> {
        self.newest_first().next()
    }
}

/// One point of the clock's history.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClockPoint {
    /// When it was taken on the engine's monotonic clock, which the summaries' windows are
    /// measured on (a step of the wall clock does not stretch or shrink them).
    pub at_ms: u64,
    /// When it was taken, in milliseconds since 1970 (for people, and GetClockHistory).
    pub unix_ms: u64,
    pub role: ClockRole,
    pub locked: bool,
    pub offset_ns: Option<i64>,
    pub path_delay_ns: Option<i64>,
    pub jitter_ns: Option<i64>,
    /// The leader's clock identity.
    pub leader: Option<[u8; 8]>,
}

/// One point of a subscription's history: what happened in the second before it. Kept small
/// (32 bytes), since each subscription keeps HISTORY_POINTS of them: a second's counts fit a
/// u32 (they saturate there), and a headroom an f32.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinkPoint {
    /// When it was taken on the engine's monotonic clock (see [`ClockPoint::at_ms`]).
    pub at_ms: u64,
    pub lost: u32,
    pub late: u32,
    pub resyncs: u32,
    /// Its tightest headroom in the second, in ms; NaN when no block was played (see
    /// [`LinkPoint::headroom`]).
    pub headroom_ms: f32,
    /// It was missing (fine state Missing) at the point.
    pub missing: bool,
}

impl LinkPoint {
    /// Its tightest headroom in the second, in ms; None when no block was played.
    pub fn headroom(&self) -> Option<f64> {
        (!self.headroom_ms.is_nan()).then_some(f64::from(self.headroom_ms))
    }
}

/// What an alert is about. Numbered for the wire (the extension's Alerts); new kinds take new
/// numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AlertKind {
    ClockUnlocked,
    LeaderChanged,
    Silence,
    SyncLost,
    Resyncing,
    MarginLow,
    PatchRecovered,
    PatchUnreadable,
    ChangesNotKept,
    Pinned,
    PatchEdited,
    StreamsSeenFull,
    DevicesFoundFull,
    KeysNotAnnounced,
    /// The leader changed 3 or more times in 10 minutes (ER 1009 5.11).
    LeaderThrashing,
    /// Another host sends in the name of the master followed (Anyway Stream's MasterContested;
    /// ER 1009 5.4, 5.5).
    MasterContested,
    /// The leader's time stepped while the leader stayed the same (ER 1009 5.12, 5.13).
    LeaderStepped,
    /// The path delay to the leader jumped beyond the lock bound (ER 1009 5.12, 5.13).
    PathDelayJumped,
    /// The clock role was set by a controller on another host (ER 1009 5.14, over AES70).
    ClockRoleChanged,
    /// Syncs from the master followed at more than 1.5 times the rate it states, or management
    /// messages refused for their rate (ER 1009 5.4, 5.5, 5.8, 5.9).
    PtpExcessTraffic,
    /// The opt-in step guard (`--ptp-max-step`) holds a step of the leader's time: the old time
    /// is kept until the step is accepted (ER 1009 5.12, 5.13).
    StepHeld,
    /// The trusted-leader list (off by default) refused a grandmaster heard: it is not followed
    /// (ER 1009 5.2).
    LeaderRefused,
    /// A subscription's stream is gone and another name is announced at its address: it is
    /// silent rather than playing that device (the resolver's rule 20).
    AddressTaken,
    /// A subscription plays another unit than the one it is known by, or one that cannot be told
    /// to be the same (rule 22): until a person accepts it.
    UnitReplaced,
    /// Another device states this device's ID: two systems made from one image. Controllers
    /// that go by the ID may take one for the other.
    SameDeviceId,
    /// The NMOS System API (IS-09) read at start is of another system than the last time.
    OtherSystem,
    /// The NMOS system's PTP domain is not the engine's.
    SystemDomain,
    /// The NMOS system asks for heartbeats so far apart that a registry may drop the engine.
    SlowHeartbeat,
    /// Another name is announced at the address a subscription plays from: it plays on, since its
    /// sender was confirmed and has not stopped (rule 20).
    AddressShared,
    /// The patch holds more streams or sends that are on than this engine's profile takes:
    /// some do not run.
    PatchOverProfile,
    /// The NMOS registry refuses the engine, or some of its entries.
    RegistryRefuses,
    /// The engine was ended for a sound that stands still so often (`--watchdog-sound`) that it
    /// is not any more.
    SoundGivenUp,
    /// A subscription plays from its device's address under another session, and DNS-SD finds the
    /// device at another address (rule 24): it may be another device. Nothing is changed for it.
    MayBeAnother,
    /// A subscription receives a stream that has not all the channels it uses; the others play.
    ChannelsMissing,
    /// A sound output that something is routed to is not here (pulled out): silent, and never
    /// played on another in its place.
    OutputAway,
    /// A sound output that something is routed to is here and could not be opened.
    OutputFailed,
    /// The patch file could not be written: what runs is not what the next start reads.
    PatchNotSaved,
    /// What is routed to a sound output plays on another device of its name, as that one is gone
    /// (a spare), until a person has it otherwise.
    SparePlays,
    /// Another device sends to a Dante output block's address: the line is not started beside it,
    /// or goes on.
    LineAddressShared,
    /// Withdrawn with the receivers (class version 7): nothing raises it. Its number, 40, is kept
    /// and never given again.
    LineReceiver,
    /// A channel of a Dante output block has a source and is silent: that is missing, or not told
    /// to be its own.
    LineSilent,
    /// A Dante output block's source is not timed by the PTP leader the line is timed by.
    LineOtherClock,
    /// Another system on the network announces a Dante output block named like one of this
    /// system's (by its description's words and [`crate::dante::document::name_key`]), or two of
    /// this system's are named alike.
    LineNameTaken,
    /// The file of the Dante output blocks was damaged, or is a newer program's.
    LinesFile,
    /// The source a Dante output block carries may be another device than the one chosen.
    LineSource,
    /// A document given by another computer took Dante output blocks away.
    LinesTakenAway,
    /// A Dante output block, or who carries them, was changed on two computers that were apart: one
    /// version holds, the other waits.
    LineVersions,
    /// A channel of a Dante output block loses audio all the time: late, or lost on the way.
    LineLoses,
    /// A stream chosen for an output has not come, and the one before is still heard there. (An
    /// output is not silenced for one that brings nothing.)
    StillHeard,
    /// Another PTP program runs on this computer beside the engine's clock: they may not hear each other,
    /// so only one of them is to serve.
    AnotherPtp,
}

/// How the name of a sound output ends that was found by its name alone, and is not the device it
/// was (alert 38): a screen offers a button then, to give its routes to the first one once that
/// is back.
pub const SPARE_NAME: &str = " (spare)";

/// How alert 23 ends when pointing the subscription at its stream again would play it: a screen
/// offers a button for that then.
pub const ROUTE_AGAIN: &str = "Route it again to play it";

/// Ends alert 23 when pointing the subscription at the other name helps, if that is its own
/// device's new one: exactly one other name is announced at its address (its first path's group
/// and port), and the device IDs do not say that it is another device.
pub const SAME_DEVICE: &str = "If it is the same device, take its new name to play it";

/// How alert 23 says why the other name may be the same device's, between the name and
/// [`SAME_DEVICE`]; nothing when nothing tells.
pub const SAME_BY_ID: &str = ", the same device by its ID";
pub const SAME_BY_SESSION: &str = ", announced as the same session";

/// How alert 33 ends, before the address where DNS-SD finds the subscription's device.
pub const FOUND_AT: &str = "Its device is found at ";

impl AlertKind {
    pub const ALL: [AlertKind; 50] = [
        AlertKind::ClockUnlocked,
        AlertKind::LeaderChanged,
        AlertKind::Silence,
        AlertKind::SyncLost,
        AlertKind::Resyncing,
        AlertKind::MarginLow,
        AlertKind::PatchRecovered,
        AlertKind::PatchUnreadable,
        AlertKind::ChangesNotKept,
        AlertKind::Pinned,
        AlertKind::PatchEdited,
        AlertKind::StreamsSeenFull,
        AlertKind::DevicesFoundFull,
        AlertKind::KeysNotAnnounced,
        AlertKind::LeaderThrashing,
        AlertKind::MasterContested,
        AlertKind::LeaderStepped,
        AlertKind::PathDelayJumped,
        AlertKind::ClockRoleChanged,
        AlertKind::PtpExcessTraffic,
        AlertKind::StepHeld,
        AlertKind::LeaderRefused,
        AlertKind::AddressTaken,
        AlertKind::UnitReplaced,
        AlertKind::SameDeviceId,
        AlertKind::OtherSystem,
        AlertKind::SystemDomain,
        AlertKind::SlowHeartbeat,
        AlertKind::AddressShared,
        AlertKind::PatchOverProfile,
        AlertKind::RegistryRefuses,
        AlertKind::SoundGivenUp,
        AlertKind::MayBeAnother,
        AlertKind::ChannelsMissing,
        AlertKind::OutputAway,
        AlertKind::OutputFailed,
        AlertKind::PatchNotSaved,
        AlertKind::SparePlays,
        AlertKind::LineAddressShared,
        AlertKind::LineReceiver,
        AlertKind::LineSilent,
        AlertKind::LineOtherClock,
        AlertKind::LineNameTaken,
        AlertKind::LinesFile,
        AlertKind::LineSource,
        AlertKind::LinesTakenAway,
        AlertKind::LineVersions,
        AlertKind::LineLoses,
        AlertKind::StillHeard,
        AlertKind::AnotherPtp,
    ];

    pub fn number(self) -> u8 {
        match self {
            AlertKind::ClockUnlocked => 1,
            AlertKind::LeaderChanged => 2,
            AlertKind::Silence => 3,
            AlertKind::SyncLost => 4,
            AlertKind::Resyncing => 5,
            AlertKind::MarginLow => 6,
            AlertKind::PatchRecovered => 7,
            AlertKind::PatchUnreadable => 8,
            AlertKind::ChangesNotKept => 9,
            AlertKind::Pinned => 10,
            AlertKind::PatchEdited => 11,
            AlertKind::StreamsSeenFull => 12,
            AlertKind::DevicesFoundFull => 13,
            AlertKind::KeysNotAnnounced => 14,
            AlertKind::LeaderThrashing => 15,
            AlertKind::MasterContested => 16,
            AlertKind::LeaderStepped => 17,
            AlertKind::PathDelayJumped => 18,
            AlertKind::ClockRoleChanged => 19,
            AlertKind::PtpExcessTraffic => 20,
            AlertKind::StepHeld => 21,
            AlertKind::LeaderRefused => 22,
            AlertKind::AddressTaken => 23,
            AlertKind::UnitReplaced => 24,
            AlertKind::SameDeviceId => 25,
            AlertKind::OtherSystem => 26,
            AlertKind::SystemDomain => 27,
            AlertKind::SlowHeartbeat => 28,
            AlertKind::AddressShared => 29,
            AlertKind::PatchOverProfile => 30,
            AlertKind::RegistryRefuses => 31,
            AlertKind::SoundGivenUp => 32,
            AlertKind::MayBeAnother => 33,
            AlertKind::ChannelsMissing => 34,
            AlertKind::OutputAway => 35,
            AlertKind::OutputFailed => 36,
            AlertKind::PatchNotSaved => 37,
            AlertKind::SparePlays => 38,
            AlertKind::LineAddressShared => 39,
            AlertKind::LineReceiver => 40,
            AlertKind::LineSilent => 41,
            AlertKind::LineOtherClock => 42,
            AlertKind::LineNameTaken => 43,
            AlertKind::LinesFile => 44,
            AlertKind::LineSource => 45,
            AlertKind::LinesTakenAway => 46,
            AlertKind::LineVersions => 47,
            AlertKind::LineLoses => 48,
            AlertKind::StillHeard => 49,
            AlertKind::AnotherPtp => 50,
        }
    }

    /// Whether it is about the Dante output blocks: about the engine, then, though several may
    /// stand.
    pub fn is_of_lines(self) -> bool {
        AlertKind::is_number_of_lines(self.number())
    }

    /// The same by a kind's number, as a controller reads it.
    pub fn is_number_of_lines(kind: u8) -> bool {
        (39..=48).contains(&kind)
    }

    /// Its name, as /metrics labels it.
    pub fn name(self) -> &'static str {
        match self {
            AlertKind::ClockUnlocked => "clock_unlocked",
            AlertKind::LeaderChanged => "leader_changed",
            AlertKind::Silence => "silence",
            AlertKind::SyncLost => "sync_lost",
            AlertKind::Resyncing => "resyncing",
            AlertKind::MarginLow => "margin_low",
            AlertKind::PatchRecovered => "patch_recovered",
            AlertKind::PatchUnreadable => "patch_unreadable",
            AlertKind::ChangesNotKept => "changes_not_kept",
            AlertKind::Pinned => "pinned",
            AlertKind::PatchEdited => "patch_edited",
            AlertKind::StreamsSeenFull => "streams_seen_full",
            AlertKind::DevicesFoundFull => "devices_found_full",
            AlertKind::KeysNotAnnounced => "keys_not_announced",
            AlertKind::LeaderThrashing => "leader_thrashing",
            AlertKind::MasterContested => "master_contested",
            AlertKind::LeaderStepped => "leader_stepped",
            AlertKind::PathDelayJumped => "path_delay_jumped",
            AlertKind::ClockRoleChanged => "clock_role_changed",
            AlertKind::PtpExcessTraffic => "ptp_excess_traffic",
            AlertKind::StepHeld => "step_held",
            AlertKind::LeaderRefused => "leader_refused",
            AlertKind::AddressTaken => "address_taken",
            AlertKind::UnitReplaced => "unit_replaced",
            AlertKind::SameDeviceId => "same_device_id",
            AlertKind::OtherSystem => "nmos_other_system",
            AlertKind::SystemDomain => "nmos_system_ptp_domain",
            AlertKind::SlowHeartbeat => "nmos_slow_heartbeat",
            AlertKind::AddressShared => "address_shared",
            AlertKind::PatchOverProfile => "patch_over_profile",
            AlertKind::RegistryRefuses => "nmos_registry_refuses",
            AlertKind::SoundGivenUp => "sound_given_up",
            AlertKind::MayBeAnother => "may_be_another",
            AlertKind::ChannelsMissing => "channels_missing",
            AlertKind::OutputAway => "output_away",
            AlertKind::OutputFailed => "output_failed",
            AlertKind::PatchNotSaved => "patch_not_saved",
            AlertKind::SparePlays => "spare_plays",
            AlertKind::LineAddressShared => "line_address_shared",
            AlertKind::LineReceiver => "line_receiver",
            AlertKind::LineSilent => "line_silent",
            AlertKind::LineOtherClock => "line_other_clock",
            AlertKind::LineNameTaken => "line_name_taken",
            AlertKind::LinesFile => "lines_file",
            AlertKind::LineSource => "line_source",
            AlertKind::LinesTakenAway => "lines_taken_away",
            AlertKind::LineVersions => "line_versions",
            AlertKind::LineLoses => "line_loses",
            AlertKind::StillHeard => "still_heard",
            AlertKind::AnotherPtp => "another_ptp_program",
        }
    }

    pub fn level(self) -> Level {
        match self {
            AlertKind::ClockUnlocked
            | AlertKind::Silence
            | AlertKind::PatchUnreadable
            | AlertKind::LeaderThrashing
            | AlertKind::MasterContested
            | AlertKind::StepHeld
            | AlertKind::AddressTaken
            | AlertKind::PatchOverProfile
            | AlertKind::SoundGivenUp
            | AlertKind::OutputAway
            | AlertKind::OutputFailed
            | AlertKind::PatchNotSaved
            | AlertKind::LineAddressShared
            | AlertKind::LineSilent
            | AlertKind::LineOtherClock
            | AlertKind::LineLoses
            | AlertKind::LinesFile
            | AlertKind::LinesTakenAway => Level::Fail,
            // A choice made when the engine was set up, not a fault: said, not warned of.
            AlertKind::Pinned | AlertKind::SparePlays => Level::Info,
            _ => Level::Warn,
        }
    }

    /// A line about it at the level and in the area that the log has for it.
    pub(crate) fn filed(self, line: Line) -> Line {
        let level = match self.level() {
            Level::Fail => line::Level::Error,
            Level::Warn => line::Level::Warn,
            Level::Info => line::Level::Info,
        };
        line.at(level).of(self.area())
    }

    /// What one that stands says by now, in place of what it said.
    pub(crate) fn told_again(self, line: Line) -> Line {
        self.filed(line).of_kind("says now: ", self.words())
    }

    /// Where the log files it.
    fn area(self) -> Area {
        match self {
            AlertKind::ClockUnlocked
            | AlertKind::LeaderChanged
            | AlertKind::SyncLost
            | AlertKind::LeaderThrashing
            | AlertKind::MasterContested
            | AlertKind::LeaderStepped
            | AlertKind::PathDelayJumped
            | AlertKind::ClockRoleChanged
            | AlertKind::PtpExcessTraffic
            | AlertKind::StepHeld
            | AlertKind::LeaderRefused
            | AlertKind::AnotherPtp
            | AlertKind::LineOtherClock => Area::Clock,
            AlertKind::PatchRecovered
            | AlertKind::PatchUnreadable
            | AlertKind::PatchEdited
            | AlertKind::PatchNotSaved
            | AlertKind::ChangesNotKept
            | AlertKind::Pinned
            | AlertKind::LinesFile
            | AlertKind::LinesTakenAway
            | AlertKind::LineVersions => Area::File,
            AlertKind::StreamsSeenFull
            | AlertKind::DevicesFoundFull
            | AlertKind::KeysNotAnnounced
            | AlertKind::SameDeviceId
            | AlertKind::LineNameTaken => Area::Discovery,
            AlertKind::OtherSystem
            | AlertKind::SystemDomain
            | AlertKind::SlowHeartbeat
            | AlertKind::RegistryRefuses => Area::Control,
            AlertKind::SoundGivenUp
            | AlertKind::OutputAway
            | AlertKind::OutputFailed
            | AlertKind::SparePlays => Area::Sound,
            // Each is named, so that a new one is not filed here by chance.
            AlertKind::Silence
            | AlertKind::Resyncing
            | AlertKind::MarginLow
            | AlertKind::AddressTaken
            | AlertKind::UnitReplaced
            | AlertKind::AddressShared
            | AlertKind::PatchOverProfile
            | AlertKind::MayBeAnother
            | AlertKind::ChannelsMissing
            | AlertKind::LineAddressShared
            | AlertKind::LineReceiver
            | AlertKind::LineSilent
            | AlertKind::LineSource
            | AlertKind::LineLoses
            | AlertKind::StillHeard => Area::Stream,
        }
    }

    /// Words for people.
    fn words(self) -> &'static str {
        match self {
            AlertKind::ClockUnlocked => "the PTP clock is not locked",
            AlertKind::LeaderChanged => "the PTP leader changed",
            AlertKind::Silence => "silence: no packets",
            AlertKind::SyncLost => "sync lost: the PTP lock it is timed by is gone",
            AlertKind::Resyncing => "resyncing: the playout keeps jumping",
            AlertKind::MarginLow => "margin low: packets arrive close to when they are played",
            AlertKind::PatchRecovered => {
                "the patch file was damaged: the engine runs on its previous copy"
            }
            AlertKind::PatchUnreadable => {
                "the patch file cannot be read: the engine runs with an empty patch"
            }
            AlertKind::ChangesNotKept => {
                "read-only: changes are kept in memory only, and lost at a restart"
            }
            AlertKind::Pinned => "pinned: the patch file decides, and changes are refused",
            AlertKind::PatchEdited => {
                "the patch file was edited by hand (or damaged and still whole): read as it is"
            }
            AlertKind::StreamsSeenFull => {
                "the streams seen are more than the engine lists: some are not listed"
            }
            AlertKind::DevicesFoundFull => {
                "the devices found are more than the engine lists: some are not listed"
            }
            AlertKind::KeysNotAnnounced => {
                "DNS-SD does not carry this engine's device ID, capabilities and state as they are"
            }
            AlertKind::LeaderThrashing => "PTP leader thrashing",
            AlertKind::MasterContested => "PTP leader contested: another host sends as it",
            AlertKind::LeaderStepped => "PTP leader's time jumped",
            AlertKind::PathDelayJumped => "PTP path delay jumped",
            AlertKind::ClockRoleChanged => "clock role set from another host",
            AlertKind::PtpExcessTraffic => "PTP traffic beyond what the leader states",
            AlertKind::StepHeld => {
                "PTP step held: the leader's time moved beyond --ptp-max-step, and the old time is kept"
            }
            AlertKind::LeaderRefused => {
                "PTP leader refused: not in the trusted-leader list, so it is not followed"
            }
            AlertKind::AddressTaken => "silent, not playing another device",
            AlertKind::UnitReplaced => "unit replaced: check that it is the right one",
            AlertKind::SameDeviceId => "Another device has this device's ID",
            AlertKind::OtherSystem => "another NMOS system than the last time",
            AlertKind::SystemDomain => "the NMOS system uses another PTP domain",
            AlertKind::SlowHeartbeat => "NMOS controllers may lose sight of this engine",
            AlertKind::AddressShared => "two devices share an address",
            AlertKind::PatchOverProfile => {
                "the patch holds more than this device runs: some of it is not running"
            }
            AlertKind::RegistryRefuses => "NMOS",
            AlertKind::SoundGivenUp => "the sound keeps standing still",
            AlertKind::MayBeAnother => "another device may be playing",
            AlertKind::LineAddressShared => "another device sends to a Dante output block's address",
            AlertKind::LineReceiver => "another unit answers to the name of a Dante output block's receiver",
            AlertKind::LineSilent => "a Dante output block is silent",
            AlertKind::LineOtherClock => "a Dante output block's source is on another clock",
            AlertKind::LineNameTaken => "two Dante output blocks are named alike",
            AlertKind::LinesFile => "the file of the Dante output blocks",
            AlertKind::LineSource => "a Dante output block may carry another device",
            AlertKind::LinesTakenAway => "Dante output blocks were taken away",
            AlertKind::LineVersions => "two versions of a Dante output block",
            AlertKind::LineLoses => "a Dante output block loses audio",
            AlertKind::StillHeard => "the stream before is still heard",
            AlertKind::AnotherPtp => "another PTP program runs on this computer",
            AlertKind::ChannelsMissing => "channels not sent",
            AlertKind::OutputAway => "silent",
            AlertKind::OutputFailed => "silent, could not be opened",
            AlertKind::PatchNotSaved => "changes are not saved, and lost at a restart",
            AlertKind::SparePlays => "a spare plays",
        }
    }
}

/// How bad an alert, or a link, is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Said, not a fault: the engine runs as it was set up to (pinned). Grades nothing.
    Info,
    Warn,
    Fail,
}

impl Level {
    pub fn number(self) -> u8 {
        match self {
            Level::Info => 0,
            Level::Warn => 1,
            Level::Fail => 2,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Fail => "fail",
        }
    }
}

/// One alert raised.
#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    /// Rises by one for each alert raised.
    pub seq: u64,
    pub kind: AlertKind,
    /// The subscription it is about; 0 = the engine (the clock).
    pub endpoint: u32,
    /// When it was raised, in unix milliseconds.
    pub since_unix_ms: u64,
    /// For people.
    pub text: String,
    /// What `text` was made from; `None` for an alert whose sentence has no number yet.
    pub said: Option<Said>,
    /// `text` with its private parts marked, where no `said` has them.
    pub marked: Option<Line>,
}

/// What an alert says: its English, and what that was made from.
#[derive(Clone, Debug)]
struct Says {
    text: String,
    said: Option<Said>,
    marked: Option<Line>,
}

impl Says {
    /// A sentence of the table's.
    fn numbered(kind: AlertKind, said: Said) -> Says {
        match said.english() {
            Some(text) => Says {
                text,
                said: Some(said),
                marked: None,
            },
            // Not reached: the constructors fill every place. The headline alone is still true.
            None => Says::plain(kind, ""),
        }
    }

    /// A sentence without a number yet: the kind's words, and `detail` if there is one.
    fn plain(kind: AlertKind, detail: &str) -> Says {
        let mut text = kind.words().to_string();
        if !detail.is_empty() {
            text = format!("{text}: {detail}");
        }
        Says {
            text,
            said: None,
            marked: None,
        }
    }

    /// The same, of a `detail` that knows its private parts.
    fn marked(kind: AlertKind, detail: Line) -> Says {
        let line = entry!(Info, Engine, "{}: {}", kind.words(), detail);
        Says {
            text: line.to_string(),
            said: None,
            marked: Some(line),
        }
    }
}

impl Alert {
    /// Says `says` from now on; whether that reads otherwise than before. While the text is the
    /// same the alert is the same, its details too.
    fn say(&mut self, says: Says) -> bool {
        let news = self.text != says.text;
        if news {
            self.text = says.text;
            (self.said, self.marked) = (says.said, says.marked);
        }
        news
    }

    pub fn level(&self) -> Level {
        self.kind.level()
    }

    /// The endpoint a controller is told: a Dante output block has none (`endpoint` tells its
    /// alerts apart).
    pub fn about(&self) -> u32 {
        match self.kind.is_of_lines() {
            true => 0,
            false => self.endpoint,
        }
    }

    /// As the log keeps it, after `before`. Of a sentence with no number yet the kind's own words
    /// are shown, and the rest, which may name anybody, is private as a whole; a Dante output
    /// block's knows its private parts.
    pub fn line(&self, before: &'static str) -> Line {
        let said = self.said.as_ref().and_then(Said::line);
        let line = said.or_else(|| self.marked.clone()).unwrap_or_else(|| {
            let words = self.kind.words();
            match self.text.strip_prefix(words) {
                Some(rest) => entry!(Info, Engine, "{}{}", words, line::other(rest)),
                None => self.text.clone().into(),
            }
        });
        let line = entry!(Info, Engine, "{}{}", before, line);
        // Each alert is a kind of its own, whatever its sentence was made from.
        self.kind.filed(line).of_kind(before, self.kind.words())
    }
}

/// A link's grade, as the page shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grade {
    /// Disabled: nothing to grade.
    Off,
    Ok,
    Warn,
    Fail,
}

impl Grade {
    pub fn number(self) -> u8 {
        match self {
            Grade::Off => 0,
            Grade::Ok => 1,
            Grade::Warn => 2,
            Grade::Fail => 3,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Grade::Off => "off",
            Grade::Ok => "ok",
            Grade::Warn => "warn",
            Grade::Fail => "fail",
        }
    }
}

/// What the alerts said at a point.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Raised(Alert),
    Cleared(Alert),
    /// The leader followed changed (from a known leader, or from none).
    LeaderChanged {
        from: Option<[u8; 8]>,
        to: Option<[u8; 8]>,
    },
}

/// What the engine's PTP clock (Anyway Stream) told of, that the alerts say.
#[derive(Clone, Debug, PartialEq)]
pub enum ClockEvent {
    /// Another host sends in the name of the master followed (`master`, its port identity
    /// `<clock identity>/<port>`).
    Contested { master: String },
    /// The time given stepped by `by_ns` while the leader stayed `leader`.
    Stepped { leader: String, by_ns: i64 },
    /// The path delay to `leader` moved from `from_ns` to `to_ns`, beyond the lock bound.
    PathDelayChanged {
        leader: String,
        from_ns: i64,
        to_ns: i64,
    },
}

impl ClockEvent {
    /// Its words for people, as its alert says it.
    pub fn text(&self) -> String {
        let (kind, said) = self.alert();
        Says::numbered(kind, said).text
    }

    /// The same as a line: the clocks' identities marked.
    pub fn line(&self) -> Line {
        let line = self.alert().1.line().unwrap_or_else(|| self.text().into());
        line.at(line::Level::Warn).of(Area::Clock)
    }

    fn alert(&self) -> (AlertKind, Said) {
        match self {
            ClockEvent::Contested { master } => {
                (AlertKind::MasterContested, Said::master_contested(master))
            }
            ClockEvent::Stepped { leader, by_ns } => (
                AlertKind::LeaderStepped,
                Said::leader_stepped(*by_ns, leader),
            ),
            ClockEvent::PathDelayChanged {
                leader,
                from_ns,
                to_ns,
            } => (
                AlertKind::PathDelayJumped,
                Said::path_delay_jumped(*from_ns, *to_ns, leader),
            ),
        }
    }
}

/// The path-delay changes said while the PathDelayJumped alert stands.
#[derive(Clone, Copy, Debug)]
struct PathChanges {
    /// The lowest and highest delay moved to, and how many changes.
    low_ns: i64,
    high_ns: i64,
    count: u32,
    /// The delays the event log has said (from and to of each change logged).
    logged_low_ns: i64,
    logged_high_ns: i64,
}

/// A path-delay change while its alert stands is logged again only when it moves to a delay
/// this far beyond every delay already logged: Anyway Stream's lock bound (1 ms), the size of
/// change it says at all. Stream takes path delays from -1 ms to 10 ms only, so while the alert
/// stands at most about a dozen more lines are logged, however the delay wanders within.
pub const PATH_DELAY_LOG_STEP_NS: i64 = 1_000_000;

/// The start of the PTP counts' window, and what its rate is judged against.
#[derive(Clone, Copy, Debug)]
struct PtpWindow {
    from_ms: u64,
    syncs: u64,
    limited: u64,
    master: Option<[u8; 8]>,
    log: Option<i8>,
}

/// The Sync rate a master states (logMessageInterval, log2 seconds), a second: only for -7 (128
/// a second) to 4 (one each 16 s). 127 says none is stated; any other value is out of what any
/// profile uses, perhaps forged, and is not held against the Syncs.
pub fn stated_rate(log: Option<i8>) -> Option<f64> {
    log.filter(|l| (-7..=4).contains(l))
        .map(|l| 2f64.powi(-i32::from(l)))
}

/// A condition with hysteresis.
#[derive(Clone, Copy, Debug, Default)]
struct Hyst {
    raised: bool,
    /// Since when the opposite of `raised` has held.
    since_ms: Option<u64>,
}

impl Hyst {
    /// `bad`: Some(true) the condition holds, Some(false) it does not, None neither (no
    /// reading). Returns Some(raised) when it changes.
    fn step(
        &mut self,
        now_ms: u64,
        bad: Option<bool>,
        raise_ms: u64,
        clear_ms: u64,
    ) -> Option<bool> {
        let bad = bad?;
        if bad == self.raised {
            self.since_ms = None;
            return None;
        }
        let since = *self.since_ms.get_or_insert(now_ms);
        let wait = if self.raised { clear_ms } else { raise_ms };
        if now_ms.saturating_sub(since) >= wait {
            self.raised = bad;
            self.since_ms = None;
            Some(bad)
        } else {
            None
        }
    }

    fn reset(&mut self) -> bool {
        let was = self.raised;
        *self = Hyst::default();
        was
    }
}

/// What the core gives for one subscription at a point.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkInput {
    pub id: u32,
    pub enabled: bool,
    pub fine: Fine,
    pub flags: Flags,
    /// Alert 23 says why it is silent, and that packets come: Silence does not say that none do.
    pub explained: bool,
    /// Its counts since the engine started.
    pub since_start: Counts,
}

/// One subscription's health, as GetHealth and /metrics read it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkSummary {
    pub id: u32,
    pub grade: Option<Grade>,
    /// Over the last SUMMARY_MS.
    pub lost: u64,
    pub late: u64,
    pub resyncs: u64,
    /// Seconds missing.
    pub missing_s: u64,
    /// The tightest headroom over the last RECENT_MS, in ms.
    pub headroom_ms: Option<f64>,
    /// Times it went missing since the engine started.
    pub missing_total: u64,
}

/// The clock's health over the last SUMMARY_MS.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClockSummary {
    pub path_delay_ns: Option<i64>,
    pub offset_range_ns: Option<(i64, i64)>,
    pub jitter_range_ns: Option<(i64, i64)>,
    /// Since the engine started.
    pub leader_changes: u64,
}

struct Link {
    history: Ring<LinkPoint>,
    /// The counts at the last point.
    last: Option<Counts>,
    /// The tightest headroom since the last point.
    headroom_ms: Option<f64>,
    fine: Fine,
    enabled: bool,
    was_missing: bool,
    missing_total: u64,
    silence: Hyst,
    sync_lost: Hyst,
    resyncing: Hyst,
    margin_low: Hyst,
}

impl Link {
    fn new() -> Link {
        Link {
            history: Ring::new(HISTORY_POINTS),
            last: None,
            headroom_ms: None,
            fine: Fine::Missing,
            enabled: false,
            was_missing: false,
            missing_total: 0,
            silence: Hyst::default(),
            sync_lost: Hyst::default(),
            resyncing: Hyst::default(),
            margin_low: Hyst::default(),
        }
    }
}

/// The history and the alerts.
pub struct Health {
    clock: Ring<ClockPoint>,
    clock_unlocked: Hyst,
    /// The last known leader, and when it last changed.
    leader: Option<[u8; 8]>,
    leader_changed_ms: Option<u64>,
    leader_changes: u64,
    /// The recent leader changes (when, and the leader each changed to), for thrashing.
    recent_changes: std::collections::VecDeque<(u64, [u8; 8])>,
    /// Alerts held for a time after the newest that raised them, until when (None: from the
    /// next point, which gives the time they are measured on).
    held: BTreeMap<AlertKind, (u64, Option<u64>)>,
    /// The steps of the leader said while the LeaderStepped alert stands: the largest (by
    /// size), the last, and how many.
    steps: Option<(i64, String, i64, u32)>,
    /// The path-delay changes said while the PathDelayJumped alert stands.
    path: Option<PathChanges>,
    /// The start of the PTP counts' window: when, the Syncs from the master and the management
    /// messages refused for their rate by then.
    ptp_window: Option<PtpWindow>,
    /// The StepHeld alert of each PTP domain whose clock holds a step, by sequence number.
    held_steps: BTreeMap<u8, u64>,
    /// The Sync rate from the master over the last window against the stated one.
    sync_ratio: Option<f64>,
    excess: Hyst,
    links: BTreeMap<u32, Link>,
    alerts: Vec<Alert>,
    next_seq: u64,
    next_point_ms: Option<u64>,
    /// Alerts raised since the engine started, by kind.
    raised: BTreeMap<AlertKind, u64>,
}

impl Default for Health {
    fn default() -> Health {
        Health::new()
    }
}

/// A clock identity as `00-1D-C1-FF-FE-12-34-56` read back to its bytes.
pub fn identity_bytes(text: &str) -> Option<[u8; 8]> {
    let mut out = [0u8; 8];
    let mut parts = text.split('-');
    for byte in &mut out {
        let p = parts.next()?;
        if p.len() != 2 {
            return None;
        }
        *byte = u8::from_str_radix(p, 16).ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// The bytes of a clock identity as the extension writes it.
pub fn identity_text(id: &[u8; 8]) -> String {
    id.iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join("-")
}

impl Health {
    pub fn new() -> Health {
        Health {
            clock: Ring::new(HISTORY_POINTS),
            clock_unlocked: Hyst::default(),
            leader: None,
            leader_changed_ms: None,
            leader_changes: 0,
            recent_changes: std::collections::VecDeque::with_capacity(THRASHING_CHANGES + 1),
            held: BTreeMap::new(),
            steps: None,
            path: None,
            ptp_window: None,
            held_steps: BTreeMap::new(),
            sync_ratio: None,
            excess: Hyst::default(),
            links: BTreeMap::new(),
            alerts: Vec::new(),
            next_seq: 1,
            next_point_ms: None,
            raised: BTreeMap::new(),
        }
    }

    /// Whether [`Health::tick`] takes a point at `now_ms`: the caller can leave building its
    /// inputs until it does.
    pub fn due(&self, now_ms: u64) -> bool {
        self.next_point_ms.is_none_or(|at| now_ms >= at)
    }

    /// A subscription's tightest headroom in a pass: its margin, in ms, and its player's reach.
    /// A subscription not seen yet gets its ring here (the next point forgets it if it went).
    pub fn margin(&mut self, id: u32, margin_ms: Option<f64>, reach_frames: u32, rate: u32) {
        let (Some(margin), true) = (margin_ms, rate > 0) else {
            return;
        };
        let headroom = margin + f64::from(reach_frames) * 1000.0 / f64::from(rate);
        if !headroom.is_finite() {
            return;
        }
        let link = self.links.entry(id).or_insert_with(Link::new);
        link.headroom_ms = Some(link.headroom_ms.map_or(headroom, |h| h.min(headroom)));
    }

    /// Takes a point if one is due ([`Health::due`]: SAMPLE_MS since the last), and says what
    /// the alerts did. Subscriptions not in `links` are forgotten, their alerts cleared.
    pub fn tick(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        clock: &ClockState,
        links: &[LinkInput],
    ) -> Vec<Change> {
        if !self.due(now_ms) {
            return Vec::new();
        }
        self.next_point_ms = Some(now_ms + SAMPLE_MS);
        let mut changes = Vec::new();
        self.clock_point(now_ms, unix_ms, clock, &mut changes);
        let present: BTreeSet<u32> = links.iter().map(|l| l.id).collect();
        let gone: Vec<u32> = self
            .links
            .keys()
            .filter(|id| !present.contains(id))
            .copied()
            .collect();
        for id in gone {
            self.links.remove(&id);
            for a in self.take_alerts(|a| a.endpoint == id) {
                changes.push(Change::Cleared(a));
            }
        }
        for input in links {
            self.link_point(now_ms, unix_ms, input, &mut changes);
        }
        changes
    }

    fn clock_point(&mut self, now_ms: u64, unix_ms: u64, c: &ClockState, out: &mut Vec<Change>) {
        let leader = c.leader.as_deref().and_then(identity_bytes);
        self.clock.push(ClockPoint {
            at_ms: now_ms,
            unix_ms,
            role: c.role,
            locked: c.locked,
            offset_ns: c.offset_ns,
            path_delay_ns: c.path_delay_ns,
            jitter_ns: c.jitter_ns,
            leader,
        });
        let bad = c.role != ClockRole::None && !c.locked;
        match self.clock_unlocked.step(
            now_ms,
            Some(bad),
            CLOCK_UNLOCKED_RAISE_MS,
            CLOCK_UNLOCKED_CLEAR_MS,
        ) {
            Some(true) => {
                let says = Says::numbered(AlertKind::ClockUnlocked, Said::unlocked());
                self.raise(AlertKind::ClockUnlocked, 0, unix_ms, says, out);
            }
            Some(false) => self.clear(AlertKind::ClockUnlocked, 0, out),
            None => {}
        }
        // A change of leader is from one known leader to another: losing the leader is the
        // unlocked alert's, and the first one found is no change.
        if let Some(to) = leader {
            if self.leader.is_some_and(|from| from != to) {
                let from = self.leader;
                self.leader_changes += 1;
                self.leader_changed_ms = Some(now_ms);
                out.push(Change::LeaderChanged { from, to: Some(to) });
                let from = from.map(|f| identity_text(&f)).unwrap_or_default();
                let said = Said::leader_changed(&from, &identity_text(&to));
                // Still raised: it says the newest change and holds again.
                let says = Says::numbered(AlertKind::LeaderChanged, said);
                self.raise_or_say(AlertKind::LeaderChanged, unix_ms, says, out);
            }
            if self.leader.is_some_and(|from| from != to) {
                self.thrashing(now_ms, unix_ms, self.leader, to, out);
            }
            self.leader = Some(to);
        }
        if self
            .recent_changes
            .back()
            .is_some_and(|&(at, _)| now_ms.saturating_sub(at) >= THRASHING_SPAN_MS)
        {
            self.recent_changes.clear();
            self.clear(AlertKind::LeaderThrashing, 0, out);
        }
        self.held_point(now_ms, out);
        if self
            .leader_changed_ms
            .is_some_and(|at| now_ms.saturating_sub(at) >= LEADER_CHANGED_HOLD_MS)
        {
            self.leader_changed_ms = None;
            self.clear(AlertKind::LeaderChanged, 0, out);
        }
    }

    fn link_point(&mut self, now_ms: u64, unix_ms: u64, l: &LinkInput, out: &mut Vec<Change>) {
        let second =
            |now: u64, then: u64| u32::try_from(now.saturating_sub(then)).unwrap_or(u32::MAX);
        let link = self.links.entry(l.id).or_insert_with(Link::new);
        let c = l.since_start;
        let last = link.last.unwrap_or(c);
        let missing = l.enabled && l.fine == Fine::Missing;
        let headroom = link.headroom_ms.take();
        link.history.push(LinkPoint {
            at_ms: now_ms,
            lost: second(c.lost, last.lost),
            late: second(c.late, last.late),
            resyncs: second(c.resyncs, last.resyncs),
            headroom_ms: headroom.map_or(f32::NAN, |h| h as f32),
            missing,
        });
        link.last = Some(c);
        if missing && !link.was_missing {
            link.missing_total += 1;
        }
        link.was_missing = missing;
        link.fine = l.fine;
        link.enabled = l.enabled;
        let receiving = l.fine == Fine::Receiving;
        let mut steps = Vec::new();
        if !l.enabled {
            for (kind, h) in [
                (AlertKind::Silence, &mut link.silence),
                (AlertKind::SyncLost, &mut link.sync_lost),
                (AlertKind::Resyncing, &mut link.resyncing),
                (AlertKind::MarginLow, &mut link.margin_low),
            ] {
                if h.reset() {
                    steps.push((kind, false));
                }
            }
        } else {
            // A second neither missing nor receiving (found, or a state that plays nothing)
            // agrees with the alert as it stands: it stops a change on its way, so a raise
            // or a clear needs its whole time held without a break.
            let silence = match l.fine {
                Fine::Missing => Some(!l.explained),
                Fine::Receiving => Some(false),
                _ => Some(link.silence.raised),
            };
            // Likewise a headroom between the two thresholds; only a second with no block
            // played moves it neither way (it gives no reading).
            let margin = headroom.filter(|_| receiving).map(|h| {
                if h < MARGIN_LOW_MS {
                    true
                } else if h >= MARGIN_OK_MS {
                    false
                } else {
                    link.margin_low.raised
                }
            });
            let margin = if receiving { margin } else { Some(false) };
            let rules = [
                (
                    AlertKind::Silence,
                    &mut link.silence,
                    silence,
                    SILENCE_RAISE_MS,
                    SILENCE_CLEAR_MS,
                ),
                (
                    AlertKind::SyncLost,
                    &mut link.sync_lost,
                    Some(l.flags.clock_holdover),
                    SYNC_LOST_RAISE_MS,
                    SYNC_LOST_CLEAR_MS,
                ),
                (
                    AlertKind::Resyncing,
                    &mut link.resyncing,
                    Some(l.flags.resyncing),
                    0,
                    0,
                ),
                (
                    AlertKind::MarginLow,
                    &mut link.margin_low,
                    margin,
                    MARGIN_LOW_RAISE_MS,
                    // Leaving Receiving clears it at once: the state says why.
                    if receiving { MARGIN_LOW_CLEAR_MS } else { 0 },
                ),
            ];
            for (kind, h, bad, raise, clear) in rules {
                if let Some(up) = h.step(now_ms, bad, raise, clear) {
                    steps.push((kind, up));
                }
            }
        }
        for (kind, up) in steps {
            if up {
                self.raise(kind, l.id, unix_ms, Says::plain(kind, ""), out);
            } else {
                self.clear(kind, l.id, out);
            }
        }
    }

    /// Raises an alert about the engine (endpoint 0) that stands until the engine stops: the
    /// patch file's alerts, which no point clears.
    pub fn stand(&mut self, kind: AlertKind, unix_ms: u64, detail: String) -> Change {
        let mut out = Vec::with_capacity(1);
        self.raise(kind, 0, unix_ms, Says::plain(kind, &detail), &mut out);
        out.remove(0)
    }

    /// Raises an alert about the engine (endpoint 0) while `on`, once, and clears it when not:
    /// for a condition the engine itself tells, not a point sampled (a list at its cap). While
    /// it stands, a new `detail` replaces its text (a count that moved) and `true` is returned:
    /// the alerts changed, though none was raised or cleared.
    pub fn hold(
        &mut self,
        kind: AlertKind,
        on: bool,
        unix_ms: u64,
        detail: String,
    ) -> (Vec<Change>, bool) {
        self.hold_at(kind, 0, on, unix_ms, detail)
    }

    /// [`Health::hold`], about subscription `endpoint` (0: the engine).
    pub fn hold_at(
        &mut self,
        kind: AlertKind,
        endpoint: u32,
        on: bool,
        unix_ms: u64,
        detail: String,
    ) -> (Vec<Change>, bool) {
        let says = on.then(|| Says::plain(kind, &detail));
        self.hold_saying(kind, endpoint, unix_ms, says)
    }

    /// The same, by a sentence of the table's.
    pub(crate) fn hold_said(
        &mut self,
        kind: AlertKind,
        endpoint: u32,
        unix_ms: u64,
        said: Option<Said>,
    ) -> (Vec<Change>, bool) {
        let says = said.map(|said| Says::numbered(kind, said));
        self.hold_saying(kind, endpoint, unix_ms, says)
    }

    /// The same, of a `detail` that knows its private parts; None: it does not hold.
    pub(crate) fn hold_marked(
        &mut self,
        kind: AlertKind,
        endpoint: u32,
        unix_ms: u64,
        detail: Option<Line>,
    ) -> (Vec<Change>, bool) {
        let says = detail.map(|d| Says::marked(kind, d));
        self.hold_saying(kind, endpoint, unix_ms, says)
    }

    fn hold_saying(
        &mut self,
        kind: AlertKind,
        endpoint: u32,
        unix_ms: u64,
        says: Option<Says>,
    ) -> (Vec<Change>, bool) {
        let mut out = Vec::new();
        let standing = self
            .alerts
            .iter_mut()
            .find(|a| a.kind == kind && a.endpoint == endpoint);
        match (says, standing) {
            (Some(says), None) => self.raise(kind, endpoint, unix_ms, says, &mut out),
            (Some(says), Some(a)) => return (out, a.say(says)),
            (None, Some(_)) => self.clear(kind, endpoint, &mut out),
            (None, None) => {}
        }
        (out, false)
    }

    /// A leader change at `now_ms`: thrashing is raised (or says the newest) once
    /// THRASHING_CHANGES fall within THRASHING_SPAN_MS. Only the newest few are kept.
    fn thrashing(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        from: Option<[u8; 8]>,
        to: [u8; 8],
        out: &mut Vec<Change>,
    ) {
        if self.recent_changes.is_empty() {
            if let Some(from) = from {
                // The leader before the first change is one of the clocks taking turns.
                self.recent_changes.push_back((u64::MAX, from));
            }
        }
        self.recent_changes.push_back((now_ms, to));
        while self.recent_changes.len() > THRASHING_CHANGES + 1 {
            self.recent_changes.pop_front();
        }
        let changes = self
            .recent_changes
            .iter()
            .filter(|&&(at, _)| at != u64::MAX && now_ms.saturating_sub(at) < THRASHING_SPAN_MS)
            .count();
        if changes < THRASHING_CHANGES {
            return;
        }
        let mut clocks: Vec<String> = Vec::new();
        for (_, id) in &self.recent_changes {
            let text = identity_text(id);
            if !clocks.contains(&text) {
                clocks.push(text);
            }
        }
        let said = Said::leader_thrashing(changes as u64, THRASHING_SPAN_MS, &clocks);
        let says = Says::numbered(AlertKind::LeaderThrashing, said);
        self.raise_or_say(AlertKind::LeaderThrashing, unix_ms, says, out);
    }

    /// Raises `kind` about the engine, or, while it stands, `says` is what it says now.
    fn raise_or_say(&mut self, kind: AlertKind, unix_ms: u64, says: Says, out: &mut Vec<Change>) {
        if let Some(a) = self
            .alerts
            .iter_mut()
            .find(|a| a.kind == kind && a.endpoint == 0)
        {
            a.say(says);
        } else {
            self.raise(kind, 0, unix_ms, says, out);
        }
    }

    /// Raises `kind` about the engine (or says the newest in it), held `hold_ms` from the next
    /// point.
    fn raise_held(
        &mut self,
        kind: AlertKind,
        hold_ms: u64,
        unix_ms: u64,
        says: Says,
    ) -> Vec<Change> {
        let mut out = Vec::new();
        self.raise_or_say(kind, unix_ms, says, &mut out);
        self.held.insert(kind, (hold_ms, None));
        out
    }

    /// Clears what was held long enough; starts the hold of what was raised since the last point.
    fn held_point(&mut self, now_ms: u64, out: &mut Vec<Change>) {
        let mut done = Vec::new();
        for (kind, (hold_ms, from)) in self.held.iter_mut() {
            let from = *from.get_or_insert(now_ms);
            if now_ms.saturating_sub(from) >= *hold_ms {
                done.push(*kind);
            }
        }
        for kind in done {
            self.held.remove(&kind);
            self.clear(kind, 0, out);
        }
    }

    /// What the engine's PTP clock told of (Anyway Stream's events): raised, or the standing
    /// alert says the newest, held PTP_EVENT_HOLD_MS from the next point.
    ///
    /// A step of the leader while its alert stands is not said alone: the alert keeps the
    /// largest step, how many there were and the last, so a large step followed by a small one
    /// (a relock just over the slew limit) still reads as the large one.
    pub fn clock_event(&mut self, unix_ms: u64, event: &ClockEvent) -> Vec<Change> {
        let (kind, mut said) = event.alert();
        if let ClockEvent::Stepped { leader, by_ns } = event {
            if !self.standing(kind) {
                self.steps = None;
            }
            let (largest, largest_leader, _, count) =
                self.steps
                    .take()
                    .unwrap_or((*by_ns, leader.clone(), *by_ns, 0));
            let (largest, largest_leader) = if by_ns.unsigned_abs() > largest.unsigned_abs() {
                (*by_ns, leader.clone())
            } else {
                (largest, largest_leader)
            };
            let count = count + 1;
            if count > 1 {
                said = Said::leader_stepped_several(
                    (largest, &largest_leader),
                    count,
                    (*by_ns, leader),
                );
            }
            self.steps = Some((largest, largest_leader, *by_ns, count));
        }
        if let ClockEvent::PathDelayChanged {
            leader,
            from_ns,
            to_ns,
        } = event
        {
            let news = self.is_news(event);
            if !self.standing(kind) {
                self.path = None;
            }
            let p = self.path.get_or_insert(PathChanges {
                low_ns: *to_ns,
                high_ns: *to_ns,
                count: 0,
                logged_low_ns: (*from_ns).min(*to_ns),
                logged_high_ns: (*from_ns).max(*to_ns),
            });
            p.count += 1;
            p.low_ns = p.low_ns.min(*to_ns);
            p.high_ns = p.high_ns.max(*to_ns);
            if news {
                p.logged_low_ns = p.logged_low_ns.min(*from_ns).min(*to_ns);
                p.logged_high_ns = p.logged_high_ns.max(*from_ns).max(*to_ns);
            }
            if p.count > 1 {
                said = Said::path_delay_jumped_several(
                    (*from_ns, *to_ns),
                    leader,
                    p.count,
                    (p.low_ns, p.high_ns),
                );
            }
        }
        self.raise_held(kind, PTP_EVENT_HOLD_MS, unix_ms, Says::numbered(kind, said))
    }

    /// What the PTP clock counts now (`None` while no clock runs), read each pass (ER 1009 5.4
    /// to 5.9, 5.12). Over windows of PTP_WINDOW_MS, the Syncs from the master followed against
    /// the rate it states (kept as [`Health::sync_ratio`]) and the management messages refused
    /// for their rate: Syncs beyond PTP_EXCESS_RATIO times the stated rate, or any management
    /// message refused for its rate, raise PtpExcessTraffic at once; it clears after
    /// PTP_EXCESS_CLEAR_MS of windows within. A step held by the step guard raises StepHeld
    /// while it is held.
    pub fn ptp(
        &mut self,
        now_ms: u64,
        unix_ms: u64,
        counts: Option<&crate::network::PtpCounts>,
    ) -> Vec<Change> {
        let mut out = Vec::new();
        let Some(p) = counts else {
            self.ptp_window = None;
            self.sync_ratio = None;
            if self.excess.reset() {
                self.clear(AlertKind::PtpExcessTraffic, 0, &mut out);
            }
            return out;
        };
        let log = p.master_sync_log_interval;
        if stated_rate(log).is_none() {
            // Not following, no Sync yet, none stated (127) or a suspect interval: no rate to
            // compare.
            self.sync_ratio = None;
        }
        let now = PtpWindow {
            from_ms: now_ms,
            syncs: p.master_syncs,
            limited: p.management_rate_limited,
            master: p.master,
            log,
        };
        let Some(w) = self.ptp_window else {
            self.ptp_window = Some(now);
            return out;
        };
        if p.master_syncs < w.syncs || p.management_rate_limited < w.limited {
            // The clock started again: its counts did too.
            self.ptp_window = Some(now);
            self.sync_ratio = None;
            return out;
        }
        if p.master != w.master || log != w.log {
            // The Syncs counted span the masters, but the rate stated is the one now: the
            // window starts again, with no verdict on the one it cut.
            self.ptp_window = Some(now);
            self.sync_ratio = None;
            return out;
        }
        let span_ms = now_ms.saturating_sub(w.from_ms);
        if span_ms < PTP_WINDOW_MS {
            return out;
        }
        self.ptp_window = Some(now);
        let seconds = span_ms as f64 / 1000.0;
        let rate = (p.master_syncs - w.syncs) as f64 / seconds;
        let stated = stated_rate(log);
        self.sync_ratio = stated.map(|stated| rate / stated);
        let refused = p.management_rate_limited - w.limited;
        let said = match (self.sync_ratio, stated) {
            (Some(ratio), Some(stated)) if ratio > PTP_EXCESS_RATIO => {
                Some(Said::sync_rate(rate, stated))
            }
            _ if refused > 0 => Some(Said::management_refused(refused, span_ms)),
            _ => None,
        };
        let bad = said.is_some();
        let turned = self.excess.step(now_ms, Some(bad), 0, PTP_EXCESS_CLEAR_MS);
        if turned == Some(false) {
            self.clear(AlertKind::PtpExcessTraffic, 0, &mut out);
        } else if let (true, Some(said)) = (self.excess.raised, said) {
            let says = Says::numbered(AlertKind::PtpExcessTraffic, said);
            self.raise_or_say(AlertKind::PtpExcessTraffic, unix_ms, says, &mut out);
        }
        out
    }

    /// The steps the step guard holds now, by PTP domain (every running clock's, not only the
    /// engine's own domain's: a stream can name another): one StepHeld alert for each domain
    /// that holds one, naming it and the size, cleared when that domain holds none.
    pub fn steps_held(&mut self, unix_ms: u64, held: &[(u8, i64)]) -> Vec<Change> {
        let mut out = Vec::new();
        let gone: Vec<u8> = self
            .held_steps
            .keys()
            .filter(|d| !held.iter().any(|(h, _)| h == *d))
            .copied()
            .collect();
        for domain in gone {
            if let Some(seq) = self.held_steps.remove(&domain) {
                for a in self.take_alerts(|a| a.seq == seq) {
                    out.push(Change::Cleared(a));
                }
            }
        }
        for &(domain, by_ns) in held {
            let says = Says::numbered(AlertKind::StepHeld, Said::step_held(by_ns, domain));
            match self.held_steps.get(&domain) {
                Some(seq) => {
                    if let Some(a) = self.alerts.iter_mut().find(|a| a.seq == *seq) {
                        a.say(says);
                    }
                }
                None => {
                    self.raise(AlertKind::StepHeld, 0, unix_ms, says, &mut out);
                    self.held_steps.insert(domain, self.next_seq - 1);
                }
            }
        }
        out
    }

    /// The grandmasters the trusted-leader list refused in the last minute (F61), as the engine
    /// read them from its clocks: one LeaderRefused alert while there is any, whose text names
    /// them and follows the list; cleared when there is none.
    pub fn leaders_refused(&mut self, unix_ms: u64, refused: &[String]) -> Vec<Change> {
        let mut out = Vec::new();
        if refused.is_empty() {
            self.clear(AlertKind::LeaderRefused, 0, &mut out);
            return out;
        }
        let kind = AlertKind::LeaderRefused;
        let says = match Said::leader_refused(refused) {
            Some(said) => Says::numbered(kind, said),
            None => Says::plain(kind, &refused.join(", ")),
        };
        self.raise_or_say(kind, unix_ms, says, &mut out);
        out
    }

    /// The Sync rate from the master followed over the last window against the rate it states
    /// (1 as stated); None while not following, or before the master states its interval.
    pub fn sync_ratio(&self) -> Option<f64> {
        self.sync_ratio
    }

    /// Whether an alert of `kind` about the engine stands.
    fn standing(&self, kind: AlertKind) -> bool {
        self.alerts
            .iter()
            .any(|a| a.kind == kind && a.endpoint == 0)
    }

    /// Whether the event log takes `event`: not when its standing alert already says it word
    /// for word (a contested master said again each minute), nor a path-delay change, while its
    /// alert stands, to a delay within PATH_DELAY_LOG_STEP_NS of those already logged (a
    /// wandering Wi-Fi delay). The alert holds every one either way.
    pub fn is_news(&self, event: &ClockEvent) -> bool {
        if matches!(event, ClockEvent::Contested { .. }) && self.says_already(event) {
            return false;
        }
        match (event, self.path) {
            (ClockEvent::PathDelayChanged { to_ns, .. }, Some(p))
                if self.standing(AlertKind::PathDelayJumped) =>
            {
                *to_ns < p.logged_low_ns - PATH_DELAY_LOG_STEP_NS
                    || *to_ns > p.logged_high_ns + PATH_DELAY_LOG_STEP_NS
            }
            _ => true,
        }
    }

    /// Whether what `event` says already stands, word for word, in its alert: a repeat (a
    /// contested master said again each minute) that the event log need not take again.
    pub fn says_already(&self, event: &ClockEvent) -> bool {
        let (kind, _) = event.alert();
        let text = event.text();
        self.alerts
            .iter()
            .any(|a| a.kind == kind && a.endpoint == 0 && a.text == text)
    }

    /// The clock role was set by a controller on another host: `detail` says to what, by whom
    /// and from where. Held ROLE_CHANGED_HOLD_MS from the next point.
    pub fn role_changed(&mut self, unix_ms: u64, detail: String) -> Vec<Change> {
        self.raise_held(
            AlertKind::ClockRoleChanged,
            ROLE_CHANGED_HOLD_MS,
            unix_ms,
            Says::plain(AlertKind::ClockRoleChanged, &detail),
        )
    }

    fn raise(
        &mut self,
        kind: AlertKind,
        endpoint: u32,
        unix_ms: u64,
        says: Says,
        out: &mut Vec<Change>,
    ) {
        let alert = Alert {
            seq: self.next_seq,
            kind,
            endpoint,
            since_unix_ms: unix_ms,
            text: says.text,
            said: says.said,
            marked: says.marked,
        };
        self.next_seq += 1;
        *self.raised.entry(kind).or_default() += 1;
        self.alerts.push(alert.clone());
        out.push(Change::Raised(alert));
    }

    fn clear(&mut self, kind: AlertKind, endpoint: u32, out: &mut Vec<Change>) {
        for a in self.take_alerts(|a| a.kind == kind && a.endpoint == endpoint) {
            out.push(Change::Cleared(a));
        }
    }

    fn take_alerts(&mut self, which: impl Fn(&Alert) -> bool) -> Vec<Alert> {
        let (taken, kept) = std::mem::take(&mut self.alerts)
            .into_iter()
            .partition(which);
        self.alerts = kept;
        taken
    }

    /// The alerts raised now, oldest first.
    pub fn alerts(&self) -> &[Alert] {
        &self.alerts
    }

    /// Alerts raised since the engine started, by kind.
    pub fn raised_total(&self, kind: AlertKind) -> u64 {
        self.raised.get(&kind).copied().unwrap_or(0)
    }

    /// The clock's points, newest first.
    pub fn clock_history(&self) -> impl Iterator<Item = &ClockPoint> + '_ {
        self.clock.newest_first()
    }

    /// A subscription's points, newest first; none for one not seen.
    pub fn link_history(&self, id: u32) -> Vec<LinkPoint> {
        self.links
            .get(&id)
            .map(|l| l.history.newest_first().copied().collect())
            .unwrap_or_default()
    }

    /// A subscription's newest point; none for one not seen or with no point yet.
    pub fn link_newest(&self, id: u32) -> Option<LinkPoint> {
        self.links.get(&id)?.history.newest().copied()
    }

    pub fn clock_summary(&self) -> ClockSummary {
        let newest = self.clock.newest().map_or(0, |p| p.at_ms);
        let widen = |r: Option<(i64, i64)>, v: Option<i64>| match (r, v) {
            (r, None) => r,
            (None, Some(v)) => Some((v, v)),
            (Some((lo, hi)), Some(v)) => Some((v.min(lo), v.max(hi))),
        };
        let (mut offset, mut jitter) = (None, None);
        for p in self
            .clock
            .newest_first()
            .take_while(|p| newest.saturating_sub(p.at_ms) < SUMMARY_MS)
        {
            offset = widen(offset, p.offset_ns);
            jitter = widen(jitter, p.jitter_ns);
        }
        ClockSummary {
            path_delay_ns: self.clock.newest().and_then(|p| p.path_delay_ns),
            offset_range_ns: offset,
            jitter_range_ns: jitter,
            leader_changes: self.leader_changes,
        }
    }

    /// A subscription's summary and grade; None for one not seen yet.
    pub fn link_summary(&self, id: u32) -> Option<LinkSummary> {
        let link = self.links.get(&id)?;
        let newest = link.history.newest().map_or(0, |p| p.at_ms);
        let mut s = LinkSummary {
            id,
            missing_total: link.missing_total,
            ..LinkSummary::default()
        };
        let (mut recent_counts, mut any) = (0, false);
        for p in link.history.newest_first() {
            let age = newest.saturating_sub(p.at_ms);
            if age >= SUMMARY_MS {
                break;
            }
            any = true;
            let (lost, late, resyncs) =
                (u64::from(p.lost), u64::from(p.late), u64::from(p.resyncs));
            s.lost += lost;
            s.late += late;
            s.resyncs += resyncs;
            s.missing_s += u64::from(p.missing);
            if age < RECENT_MS {
                recent_counts += lost + late + resyncs;
                if let Some(h) = p.headroom() {
                    s.headroom_ms = Some(s.headroom_ms.map_or(h, |m: f64| m.min(h)));
                }
            }
        }
        if any {
            s.grade = Some(self.grade(id, link, recent_counts));
        }
        Some(s)
    }

    fn grade(&self, id: u32, link: &Link, recent_counts: u64) -> Grade {
        if !link.enabled {
            return Grade::Off;
        }
        let worst = self
            .alerts
            .iter()
            .filter(|a| a.endpoint == id)
            .map(Alert::level)
            .max();
        match (worst, link.fine) {
            (Some(Level::Fail), _)
            | (
                _,
                Fine::Missing
                | Fine::Conflict
                | Fine::FormatMismatch
                | Fine::NoOutputDevice
                | Fine::NoOutputs
                | Fine::Held,
            ) => Grade::Fail,
            (Some(Level::Warn), _) | (_, Fine::Found) => Grade::Warn,
            _ if recent_counts > 0 => Grade::Warn,
            _ => Grade::Ok,
        }
    }
}

#[cfg(test)]
mod tests;
