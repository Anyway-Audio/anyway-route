// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The alerts: each kind's number, level and words, and one that stands.

use super::*;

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
    /// Another host sends in the name of the leader followed (Anyway Stream's LeaderContested;
    /// ER 1009 5.4, 5.5).
    LeaderContested,
    /// The leader's time stepped while the leader stayed the same (ER 1009 5.12, 5.13).
    LeaderStepped,
    /// The path delay to the leader jumped beyond the lock bound (ER 1009 5.12, 5.13).
    PathDelayJumped,
    /// The clock role was set by a controller on another host (ER 1009 5.14, over AES70).
    ClockRoleChanged,
    /// Syncs from the leader followed at more than 1.5 times the rate it states, or management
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
    /// Two devices announce one stream name, at one address or on the two paths: who is who cannot be
    /// told. (51 to 53 are raised by nothing yet.)
    TwoOfOneName,
    /// The device that another stands in for, by a person's word, is back; nothing changes over by
    /// itself.
    OriginalBack,
    /// Another computer has this one's place: this one is silent until a person says otherwise.
    PlaceTaken,
    /// Two networks joined by this computer ([`crate::join`]): no cable to the other one.
    JoinNoCable,
    /// Another clock leads in the network joined.
    JoinOtherClock,
    /// The network joined does not get the time of home.
    JoinNotFollowed,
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

/// How alert 24 ends, before the address of the other one that a person may change over to: the
/// one they accepted and the one announced both send.
pub const ALSO_SENDING: &str = "Also sending: ";

impl AlertKind {
    pub const ALL: [AlertKind; 56] = [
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
        AlertKind::LeaderContested,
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
        AlertKind::TwoOfOneName,
        AlertKind::OriginalBack,
        AlertKind::PlaceTaken,
        AlertKind::JoinNoCable,
        AlertKind::JoinOtherClock,
        AlertKind::JoinNotFollowed,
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
            AlertKind::LeaderContested => 16,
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
            AlertKind::TwoOfOneName => 51,
            AlertKind::OriginalBack => 52,
            AlertKind::PlaceTaken => 53,
            AlertKind::JoinNoCable => 54,
            AlertKind::JoinOtherClock => 55,
            AlertKind::JoinNotFollowed => 56,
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

    /// The name a kind had before, which /metrics writes beside [`AlertKind::name`] for one
    /// release, for dashboards that ask for it.
    pub fn deprecated_name(self) -> Option<&'static str> {
        (self == AlertKind::LeaderContested).then_some("master_contested")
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
            AlertKind::LeaderContested => "leader_contested",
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
            AlertKind::TwoOfOneName => "two_of_one_name",
            AlertKind::OriginalBack => "original_back",
            AlertKind::PlaceTaken => "place_taken",
            AlertKind::JoinNoCable => "join_no_cable",
            AlertKind::JoinOtherClock => "join_other_clock",
            AlertKind::JoinNotFollowed => "join_not_followed",
        }
    }

    pub fn level(self) -> Level {
        match self {
            AlertKind::ClockUnlocked
            | AlertKind::Silence
            | AlertKind::PatchUnreadable
            | AlertKind::LeaderThrashing
            | AlertKind::LeaderContested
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
            | AlertKind::LinesTakenAway
            | AlertKind::PlaceTaken
            | AlertKind::JoinNoCable
            | AlertKind::JoinOtherClock => Level::Fail,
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
    pub(super) fn area(self) -> Area {
        match self {
            AlertKind::ClockUnlocked
            | AlertKind::LeaderChanged
            | AlertKind::SyncLost
            | AlertKind::LeaderThrashing
            | AlertKind::LeaderContested
            | AlertKind::LeaderStepped
            | AlertKind::PathDelayJumped
            | AlertKind::ClockRoleChanged
            | AlertKind::PtpExcessTraffic
            | AlertKind::StepHeld
            | AlertKind::LeaderRefused
            | AlertKind::AnotherPtp
            | AlertKind::LineOtherClock
            | AlertKind::JoinNoCable
            | AlertKind::JoinOtherClock
            | AlertKind::JoinNotFollowed => Area::Clock,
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
            | AlertKind::PlaceTaken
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
            | AlertKind::TwoOfOneName
            | AlertKind::OriginalBack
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
    pub(crate) fn words(self) -> &'static str {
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
            AlertKind::LeaderContested => "PTP leader contested: another host sends as it",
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
            AlertKind::TwoOfOneName => "two devices have one name",
            AlertKind::OriginalBack => "the device that another stands in for is back",
            AlertKind::PlaceTaken => "silent: another computer has this one's place",
            AlertKind::JoinNoCable => "no cable to the joined network",
            AlertKind::JoinOtherClock => "another clock leads in the joined network",
            AlertKind::JoinNotFollowed => "time not followed in the joined network",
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
    /// What `text` says, sentence by sentence: each with its number and details (`words/`).
    pub parts: Vec<Said>,
}

/// What an alert says: its English, and what that was made from.
#[derive(Clone, Debug)]
pub(super) struct Says {
    pub(super) text: String,
    pub(super) said: Option<Said>,
    pub(super) marked: Option<Line>,
}

impl Says {
    /// A sentence of the table's.
    pub(super) fn numbered(kind: AlertKind, said: Said) -> Says {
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
    pub(super) fn plain(kind: AlertKind, detail: &str) -> Says {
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

    /// The sentences with their numbers and details, as controllers are given them. What the table
    /// lacks goes in the engine's English, after the kind's own words.
    pub(super) fn parts(&self, kind: AlertKind) -> Vec<Said> {
        if let Some(said) = &self.said {
            return vec![said.clone()];
        }
        let words = Line::from(kind.words());
        let detail = self.text.strip_prefix(kind.words()).unwrap_or(&self.text);
        let line = match &self.marked {
            Some(line) => line.said(),
            None if detail.is_empty() => words.said(),
            // A reason that came as a text.
            None => words.said().and_then(|mut all| {
                let of = crate::words::of_plain(detail);
                let found = !of.is_empty();
                all.extend(of);
                found.then_some(all)
            }),
        };
        line.unwrap_or_else(|| {
            #[cfg(test)]
            unnumbered(kind, &self.text);
            let rest = detail.trim_start_matches([':', ' ']);
            let mut all = words.said().unwrap_or_default();
            all.push(Said::as_it_is(rest));
            all
        })
    }

    /// A line that is the whole alert, its headline too.
    pub(super) fn line(line: Line) -> Says {
        Says {
            text: line.to_string(),
            said: None,
            marked: Some(line),
        }
    }

    /// The same, of a `detail` that knows its private parts.
    pub(super) fn marked(kind: AlertKind, detail: Line) -> Says {
        if detail.is_empty() {
            return Says::plain(kind, "");
        }
        let line = entry!(Info, Engine, "{}: {}", kind.words(), detail);
        Says {
            text: line.to_string(),
            said: None,
            marked: Some(line),
        }
    }
}

/// A new alert, or a new reason in one, needs its sentence in `words/` (its README): a controller
/// in another language could not say it.
#[cfg(test)]
fn unnumbered(kind: AlertKind, text: &str) {
    if let Some(path) = std::env::var_os("ANYWAY_ROUTE_UNNUMBERED") {
        use std::io::Write;
        let file = std::fs::File::options()
            .append(true)
            .create(true)
            .open(path);
        let _ = writeln!(file.unwrap(), "{kind:?}\t{text}");
        return;
    }
    panic!("alert {kind:?} has a sentence that words/ lacks: {text}");
}

impl Alert {
    /// Says `says` from now on; whether that reads otherwise than before. While the text is the
    /// same the alert is the same, its details too.
    pub(super) fn say(&mut self, says: Says) -> bool {
        let news = self.text != says.text;
        if news {
            self.parts = says.parts(self.kind);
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
