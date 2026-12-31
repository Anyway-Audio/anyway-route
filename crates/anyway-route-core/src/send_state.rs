// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The send machine: from the patch's sends, what the network link is, what the PTP clock is
//! doing, what input device there is, what other origins announce, what the runner observed and
//! the passing of time, what each send should do and what state it is in. The send side's twin
//! of the resolver. Pure: no I/O, no threads, no clock but the `now_ms` each call is given.
//!
//! Each rule is marked `S N` where it is applied:
//!
//! - **S1, the state.** The first condition that holds decides it: the send is disabled
//!   (Disabled); its format is not L24, 48 kHz, 48 frames a packet (Unsupported); there is no
//!   network (NoNetwork); the network is not wired and Wi-Fi is not allowed (NeedsWired);
//!   another origin announces the send's group and port (Conflict); there is no input device
//!   (NoSource); a source picked is beyond the device's inputs (SourceMissing); the send is
//!   timed by PTP and there is no lock (NoClock); it failed and waits to try again, or tries
//!   again and has had no packet out yet (Failed); it is open and no packet has left yet
//!   (Opening); else Sending. Before it is told, the machine knows no network, no lock and no
//!   input device: a send starts NoNetwork.
//! - **S2, the link.** Wireless is not wired, and nor is Unknown (said, in the line for
//!   NeedsWired). With `allow_wifi` (a start option, not stored) a send on a link that is not
//!   wired opens on its own clock, flagged `high_latency` and `own_clock`; when a wired link
//!   returns it reopens on PTP by itself (rule S7). A send to a unicast address (a phone's,
//!   packet-timed and on Wi-Fi itself) is always on its own clock, wired or not, with or
//!   without `allow_wifi` and a PTP lock: never NeedsWired nor NoClock, and it counts for no
//!   NeedsWiredNetwork (S8).
//! - **S3, the clock.** The clock service says one of: no lock (Unlocked), following a master
//!   on the network (Following), or the engine serving as the master itself, there being no
//!   other (Serving). A short loss of lock is not this machine's to hold: the engine says
//!   Unlocked only once a lock had has been gone for 3 s (`PTP_LOSS_HOLD_MS` in the engine), so
//!   a moment's loss closes nothing here. Following and Serving both time a send; Serving is flagged
//!   `serving_clock`, said when it starts and when a master takes over. The time a send is timed
//!   by may change (a new grandmaster, the served time seeded): Slewed, it carries on (said
//!   once until the clock service next says something new, so slews cannot flood the history);
//!   Stepped, each open send is told to resynchronise (`Resync`, said) and its wait for packets
//!   (rule S6) starts again. A send on its own clock hears none of this.
//! - **S4, a conflict.** An announcement under another session id at the send's group and port
//!   is another origin's: the send stops (Withdraw) and is in Conflict, said once. It leaves the
//!   state only when that address is free again: every such announcement is withdrawn (a timed
//!   out announcement is reported withdrawn by the browser, which holds the timers), or a person
//!   picks another address. Nothing here ever changes the stored address. An announcement under
//!   the send's own session id is its own (from whatever origin address the engine had). A
//!   person picking an address that is in conflict too is told of the new conflict (a Say: the
//!   state shown is still Conflict). At most [`MAX_ANNOUNCED`] announcements are held; past
//!   that, a new key at a send's group and port takes the place of the oldest at no send's
//!   address, and any other new key is not looked at.
//! - **S5, the source.** No input device is NoSource; a device with fewer inputs than a source
//!   picked is SourceMissing.
//! - **S6, opening, sending, failing.** An open send is Opening until the runner reports `sent`
//!   rising; then Sending. It Fails when the runner reports it died, or when the reports show
//!   no rise in `sent` for [`STALL_MS`], counted from the first report that showed none since
//!   the last rise, the open, a resync or a wait (never moved by later ones, so it holds at any
//!   pass rate). A stall is judged only when a report is read, so a pass that was slow, or that
//!   read none, never makes one, and neither does a pass that reads a risen count after a long
//!   wait; and the first flat report after a long wait starts the count, not ends it. A send
//!   that nothing has been heard of for [`NO_REPORT_MS`] fails as a path that died. A stalled
//!   send is closed leaving the description announced, and opened again every [`RETRY_MS`]
//!   while it stays failed. The failure is said once per streak; the retries are silent and the
//!   state stays Failed until a packet leaves ("sending again"). An open the engine holds back
//!   for a moment (it says so with `open_waits`, at each pass) is waited for, not a stall.
//!   Packets reported failed with none leaving since are
//!   flagged `packets_failing`, said when it starts and when it ends. Each open has a
//!   generation (1, 2, ... per send, in `SendSpec` and `SendReport`); a report from another
//!   open is late and changes nothing, and a report of no open path (`open` false) is a death.
//! - **S7, closing.** A rename, a new pick of sources, or a new clock (Wi-Fi allowed, a wired
//!   link going or coming) closes with LeaveAnnounced and opens again on the same session and
//!   group. A new group or port closes with Withdraw and opens at the new address. A disable, a
//!   removal, and every other state in S1 before Failed close with Withdraw. The announcement
//!   is up from an open until a Withdraw, path or no path: a failed send waiting to retry
//!   still has it up, so each of those (and a new address picked while it waits) sends a
//!   `Close { how: Withdraw }` though no path is open, and the runner then only withdraws.
//!   Leaving it up while a retry waits is chosen over withdrawing at each failure: a stall is
//!   most often brief, and receivers that see a silent announcement wait for its packets (the
//!   resolver's Missing), where a withdrawal every 5 s would make them drop and rejoin.
//! - **S8, the device.** NeedsWiredNetwork holds while the link is not wired (and not absent),
//!   Wi-Fi is not allowed, and a send is enabled. NoInputDevice holds while a send is enabled
//!   and there is no input device. Each change is one `Device` and one engine line (id 0).
//! - **S10, a Dante output block** ([`SendMachine::upsert_line`]). A send whose audio is what the
//!   engine
//!   receives: it needs no input device (S5) and is sent with silence while its channels carry
//!   nothing, so that its receiver's subscription stays good; what they carry is no part of what it
//!   is opened as, so a change of that opens and closes nothing. It is timed by PTP or not at all: on
//!   a link that is not wired it is NeedsWired whatever `allow_wifi` says, and with sends on
//!   their own clock it is NoClock. An announcement at its address does not stop it (S4): who sends
//!   there does, as a listener on its group tells (`Listen`, [`SendMachine::line_heard`];
//!   the table in `resolve/who.rs`). It opens when it has been listened for [`LINE_LISTEN_MS`] with
//!   nobody else there; another that sends there first keeps it in Conflict until it has been gone
//!   for [`RETRY_MS`], or, where it is this very line from another computer, for [`COPY_GONE_MS`] and
//!   three windows;
//!   another device that comes while the line is sent is said, and the line goes on. Of two computers
//!   that send one line, the later in the block's order gives way (`resolve::on_line`). One
//!   that stands by and is seated by the placement takes over the same way, [`COPY_GONE_MS`] and three
//!   windows after it last heard the other; it compares what the other sends with its own sources, and
//!   where the other lacks some of the channels, or its packets come late or not at all, that is said
//!   (`Backs`), never a reason to send. Its
//!   announcement is withdrawn only when the line is removed: whether a receiver keeps its
//!   subscription to a stream withdrawn is not known.
//! - **S9, saying.** Each call ends with one Changed and one Say for each send whose state shown
//!   (fine state and flags) changed, and a Say alone for one with something to say without a
//!   change; nothing is said again while it stays so, however often it is told or ticked.

use crate::entry;
use crate::line::{self, Area, Level, Line};
use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;

use crate::dante::document::{Line as DanteLine, DANTE_AES67_LATENCY_MS, DELAYS_MS, LABELS_IN_SDP};
use crate::patch::{Format, SendStream};
pub use crate::resolve::LINE_WATCH_MS;
use crate::resolve::{
    on_line, Heard, LineGroup, LineHeard, OnLine, Sound, Stands, LINE_ALONE_MS, LINE_COVERS_MS,
    LINE_SETTLE_MS,
};

/// S6: this long of reports that show no packet leaving, an open send has failed.
pub const STALL_MS: u64 = 1_000;
/// S6: an open send that nothing has been heard of for this long (no report of any kind, no
/// word that the engine holds the open back) has failed. The runner reports every running send
/// at each pass, so this is a backstop for a runner that has stopped doing so; it is far longer
/// than any pass the engine has been seen to take.
pub const NO_REPORT_MS: u64 = 10_000;
/// S6: how often a failed send is opened again.
pub const RETRY_MS: u64 = 5_000;
/// S10: how long a line's group is listened to before the line is sent: a switch may take a moment
/// to pass a group on after it was joined.
pub const LINE_LISTEN_MS: u64 = 500;
/// S10: how long a line is not heard from the other computer that sent it before this engine sends
/// it. Short, unlike [`RETRY_MS`]: its receiver is silent meanwhile, and should the other one only
/// have paused, one of the two gives way again. (Three to five windows of listening and a pass: the
/// receiver is silent for about 0.5 s.)
pub const COPY_GONE_MS: u64 = 400;
/// S10: and how many windows of listening in a row have not had it.
const COPY_GONE_WINDOWS: u32 = 3;
/// S10: over how long the packets of the computer that sends are counted and timed by one that stands by.
const BACKS_MS: u64 = 3_000;
/// Windows of listening no further apart are one after the other, with nothing between them that was not
/// heard: [`Listening::Closely`], not the one each second of [`Listening::Steadily`].
const IN_A_ROW_MS: u64 = 500;
/// S10: a packet of 1 ms leaves once it is full, and a Dante receiver plays it [`DANTE_AES67_LATENCY_MS`]
/// after its first sample's time; one that comes later than this, in frames, is of no use to it.
const TOO_OLD: i32 = 48 * (DANTE_AES67_LATENCY_MS as i32 + 1);
/// S10: taking a line over this often in ten minutes is no single fault.
const TAKES_OFTEN: usize = 3;
const TAKES_OFTEN_MS: u64 = 600_000;
/// S10: a channel whose audio has not gone out for this long is not sent, nor one of which less than
/// half has in a span of this length. (A pass is far shorter.)
pub const NOT_CARRIED_MS: u64 = 1_000;
/// S10: a packet of a line that leaves later than this after it was due reaches a Dante receiver, which
/// gives it 1 ms, too late.
pub const LEFT_LATE_NS: i64 = 800_000;
/// S10: over how long it is counted how much of a channel's audio came too late.
const SOME_LATE_MS: u64 = 10_000;
/// S10: one that has lost more than one frame in a hundred in this many such spans in a row loses audio
/// all the time.
const LOSES_SPANS: u32 = 2;
/// S10: after this many with nothing lost, nothing is said of it any more.
const WHOLE_SPANS: u32 = 3;
/// S10: why a line that nothing stops is not sent yet.
pub(crate) const OPENING: &str = "it is being opened";
/// S4: the most announcements held.
pub const MAX_ANNOUNCED: usize = 1024;

/// S2: the kind of link the send interface has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Wired,
    Wireless,
    /// No interface, or no address on it.
    Absent,
    /// Up, of a kind not known: treated as not wired.
    Unknown,
}

/// What a send is timed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendClock {
    Ptp { domain: u8 },
    Own,
}

/// Start options; never stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendRules {
    /// S2: send on a link that is not wired, on its own clock, marked high latency.
    pub allow_wifi: bool,
    pub clock: SendClock,
}

impl Default for SendRules {
    fn default() -> SendRules {
        SendRules {
            allow_wifi: false,
            clock: SendClock::Ptp { domain: 0 },
        }
    }
}

/// S3: what the clock service says of PTP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtpState {
    /// No lock yet, or lost.
    Unlocked,
    /// Locked to a master on the network.
    Following,
    /// No other master: the engine serves as the master, at the lowest priority.
    Serving,
}

/// S3: the time sends are timed by changed (a new grandmaster, or the served time moved).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockChange {
    /// Moved gently: a send carries on.
    Slewed,
    /// Jumped: an open send must resynchronise.
    Stepped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendFine {
    Disabled,
    Sending,
    Opening,
    NeedsWired,
    NoNetwork,
    NoClock,
    NoSource,
    SourceMissing,
    Failed,
    Unsupported,
    /// S4: another origin announces this send's group and port.
    Conflict,
    /// Another origin announces a stream of this send's name, and the host was asked to halt
    /// on that (strict names; the sound card's rule). Anyway Route's engine never sets it.
    NameConflict,
    /// On, and not sent: the engine's limit is reached (see [`crate::running`]).
    Held,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SendFlags {
    pub high_latency: bool,
    pub own_clock: bool,
    pub packets_failing: bool,
    /// S3: timed by the engine's own PTP master.
    pub serving_clock: bool,
    /// Another origin announces a stream of this send's name; the send goes on (the sound
    /// card's rule). Anyway Route's engine never sets it.
    pub name_taken: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SendState {
    pub fine: SendFine,
    pub flags: SendFlags,
    /// The description the runner announces, while open.
    pub sdp: Option<String>,
    /// Packets sent, packets failed, resyncs, source gaps: as the runner last reported.
    pub counters: [u64; 4],
    /// S6: the generation of the open the counters count (they start from zero at each); 0
    /// before the first.
    pub generation: u64,
}

/// What a send is fed from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Feed {
    /// The input device's channels, 1-based, in the stream's order.
    Inputs(Vec<u16>),
    /// S10: what the engine receives, as the newest [`LineRoutes`] says; silence elsewhere.
    Line {
        channels: u16,
        /// A sample leaves with its source's timestamp and this many frames more.
        shift_frames: u32,
        /// The packets' SSRC; they are numbered from the clock.
        ssrc: u32,
        /// The address in the session's `o=` line: that of the computer that made the line.
        origin: Ipv4Addr,
        /// What its description calls each channel (`i=`), as [`channel_names`] makes them; none
        /// where they are not written.
        channel_names: Vec<String>,
    },
}

/// What a block's description calls its channels (`i=8 channels: Amp L, 2, 3`), where
/// [`LABELS_IN_SDP`]: its labels, and the channel's number where a label is empty or could not be
/// written there (a comma, more than a description's channel name holds).
pub fn channel_names(line: &DanteLine) -> Vec<String> {
    if !LABELS_IN_SDP {
        return Vec::new();
    }
    let label = |n: u16| line.labels.get(usize::from(n) - 1).map(String::as_str);
    let written = |l: &&str| anyway_stream_proto::sdp::check_channel_name(l).is_ok();
    let name = |n: u16| {
        label(n)
            .filter(written)
            .map_or(n.to_string(), str::to_string)
    };
    (1..=line.channels).map(name).collect()
}

/// S10: why a line is not sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LineWhy {
    /// What holds for every line of this engine: its network, its clock.
    AllOfThem(Line),
    It(Line),
}

/// S10: what each channel of a line carries from now on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineRoutes {
    /// The line's send.
    pub line: u32,
    /// In the line's order: a subscription's ID and a channel of its stream, from 1; None is
    /// silence.
    pub channels: Vec<Option<(u32, u16)>>,
}

/// What the runner opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendSpec {
    pub id: u32,
    pub name: String,
    pub uid: String,
    pub session_id: u64,
    pub group: Ipv4Addr,
    pub port: u16,
    pub feed: Feed,
    pub clock: SendClock,
    /// S6: which open of this send this is, counting from 1; the runner puts it in its reports.
    pub generation: u64,
}

/// What the runner observed of a send since it was opened.
#[derive(Clone, Debug, PartialEq)]
pub struct SendReport {
    /// It holds an open path.
    pub open: bool,
    /// Packets that left, since the open.
    pub sent: u64,
    /// Packets that failed to leave, since the open.
    pub failed: u64,
    pub resyncs: u64,
    pub source_gaps: u64,
    /// Packets that left later than [`LEFT_LATE_NS`] after they were due, since the open.
    pub late: u64,
    pub sdp: Option<String>,
    /// The path died, and why.
    pub died: Option<String>,
    /// The `SendSpec::generation` of the open this is about.
    pub generation: u64,
}

/// S10: what one channel of a line really puts on the network, as the runner sees it
/// (`Core::line_carries`, once a pass while the line is open). The counts are frames since the open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Carried {
    /// What is given to the relay for it, as [`LineRoutes`] named it: the source before goes on until
    /// the new one is taken over. None: nothing.
    pub from: Option<(u32, u16)>,
    /// Why the channel routed has no tap, in words that go on after "Mic: ".
    pub no_tap: Option<Line>,
    /// Sent with their audio.
    pub audio: u64,
    /// Silent: their packets had not arrived when they were needed.
    pub late: u64,
    /// Silent: never arrived, though later packets did.
    pub lost: u64,
    /// Silent: not there for another reason (not timed by PTP, its channel not kept, no packet).
    pub not_held: u64,
    /// How late its source's audio is here, measured by the runner: the most its newest frame lagged
    /// behind the clock in the last second, in ms. None: not measured (no clock, no packet yet).
    pub late_ms: Option<u32>,
}

/// How long after its timestamp a block of `delay_ms` sends a frame, in frames at 48 kHz: the
/// delay less what a Dante receiver adds ([`DANTE_AES67_LATENCY_MS`]).
pub fn line_shift_frames(delay_ms: u16) -> u32 {
    u32::from(delay_ms.saturating_sub(DANTE_AES67_LATENCY_MS)) * 48
}

/// What a channel whose audio comes too late for a delay of `delay_ms` says after "its audio comes"
/// or "its packets come", by how late its source is measured to be (`late_ms`): 10 ms is offered
/// only where it covers that. A line sends a frame `delay_ms` less [`DANTE_AES67_LATENCY_MS`] after
/// its time; a source later than the longest delay covers is too late for any.
fn too_late(late_ms: Option<u32>, delay_ms: u32) -> Line {
    let covers = |d: u32| d.saturating_sub(u32::from(DANTE_AES67_LATENCY_MS));
    let most = DELAYS_MS.iter().copied().map(u32::from).max().unwrap_or(10);
    let cures = DELAYS_MS
        .iter()
        .copied()
        .map(u32::from)
        .filter(|d| *d > delay_ms);
    let Some(ms) = late_ms else {
        return entry!(
            Error,
            Stream,
            "too late for a delay of {} ms; how late is not measured yet",
            delay_ms
        );
    };
    if ms > covers(most) {
        return entry!(Error, Stream, "up to {} ms late, too late for any delay: its sender sends late (an old one may), or the network between it and this computer holds it", ms);
    }
    match cures.into_iter().find(|d| ms <= covers(*d)) {
        Some(d) if ms > covers(delay_ms) => entry!(Error, Stream, "too late for a delay of {} ms: choose {} ms (up to {} ms late)", delay_ms, d, ms),
        _ => entry!(Error, Stream, "too late for a delay of {} ms now and then: look at the network between it and this computer", delay_ms),
    }
}

/// S10: what a line does with a channel's source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Goes {
    /// Its audio goes out; and what is amiss with some of it.
    Out(Option<Line>),
    /// Nothing of it does, and why.
    Not(Line),
    /// The line itself is not sent now: [`SendMachine::line_why_not`] and
    /// [`SendMachine::line_who`] say why.
    NoLine,
}

/// How a send is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    /// Its announcement is withdrawn: receivers are told it went.
    Withdraw,
    /// Its announcement stays: it opens again on the same session and group.
    LeaveAnnounced,
}

/// S8: states of the device as a whole, with their extension codes. 16 to 19 are reserved for
/// the card: driver missing, too old, too new, owned by another program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeviceState {
    NeedsWiredNetwork = 1,
    NoInputDevice = 2,
}

impl DeviceState {
    pub fn code(self) -> u16 {
        self as u16
    }
}

/// S4: a stream another origin (or this engine) announces, as the browser sees it. `key` names
/// the announcement, as a `Sighting`'s does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announced {
    pub key: String,
    pub session_id: u64,
    pub group: Ipv4Addr,
    pub port: u16,
}

/// S10: how closely a line's address is listened to.
///
/// **A window** is 100 ms (`resolve::LISTEN_MS`) in which whoever sends there is counted, told of with
/// `Core::line_heard` as soon as it is over: **an empty one too**, since nobody heard is what a line
/// is opened by. It counts only once the group has been joined for [`LINE_LISTEN_MS`], or a packet
/// of it has come: before, a switch may not pass the group on yet, and an empty window would say
/// nothing. The engine's own packets are among those heard, and are told by its address.
///
/// **A missing window** says that nothing listens: an ear that cannot be opened, or has died, tells
/// none, never an empty one. Without a window a line that is not sent is not opened, and that is
/// said after 7 s; one that stands by, or whose address was taken, no longer knows whether the other
/// still sends after 3 s, and says so; one that is sent goes on, as nobody would be
/// helped by its silence.
///
/// **Who listens:** every computer that has the lines' document. The one that carries them, to each
/// line it sends or would; the others, now and then, to know whether the lines are sent at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listening {
    /// One window after the other: before a line is opened, until it has been alone for a while,
    /// while another computer sends it (its place is taken 0.4 s after it falls silent), while both do,
    /// and while a channel of it is silent here that another computer may have. All that the other
    /// sends arrives here too.
    Closely,
    /// A window a second at least, the group joined all the while: a line that is sent, or whose
    /// address another device has.
    Steadily,
    /// A window every 5 s ([`LINE_WATCH_MS`]), the group joined only for that: another computer's
    /// line. Not all lines in one moment.
    Seldom,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SendAction {
    Open {
        spec: SendSpec,
    },
    Close {
        id: u32,
        how: Close,
    },
    /// A Dante output block's description changed, and nothing else of it: the open send takes its
    /// new name and channel names as a new version of the same session, announced at once, and goes
    /// on sending (its relay too). The send's open spec has them from now on.
    Describe {
        id: u32,
        name: String,
        channel_names: Vec<String>,
    },
    /// S3: the clock stepped; the open send resynchronises.
    Resync {
        id: u32,
    },
    /// S10: listen to who sends at this address, as closely as `how` says, and tell of each window
    /// ([`Listening`]); None: no more. Said again where only `how` changes.
    Listen {
        id: u32,
        at: Option<(Ipv4Addr, u16)>,
        how: Listening,
    },
    /// S10: what a line's channels carry changed; also told right after each `Open` of a line that
    /// carries something, which begins with silence.
    Routes(LineRoutes),
    /// The state shown changed.
    Changed {
        id: u32,
        state: SendState,
    },
    /// A history line; 0 is the engine.
    Say {
        id: u32,
        line: Line,
    },
    /// S8: the device states changed; the new set.
    Device {
        states: Vec<DeviceState>,
    },
}

/// What the machine has been told about the world.
struct World {
    rules: SendRules,
    link: LinkKind,
    ptp: PtpState,
    source: Option<usize>,
    announced: Vec<Announced>,
    /// Of those held at most.
    most_announced: usize,
}

impl World {
    /// S2.
    fn wired(&self) -> bool {
        self.link == LinkKind::Wired
    }
}

/// The path the runner holds for a send.
struct Opened {
    spec: SendSpec,
    /// S6: the first report that showed no rise since the count last rose, the open, a resync or
    /// a wait the engine said it was holding the open for; None until there is one. It is never
    /// moved by later flat reports, so the time they span is measured from it at any pass rate.
    flat_since: Option<u64>,
    /// S6: when a report was last read, the open made, or the engine said it held the open back:
    /// the last time anything was heard of it.
    seen_ms: u64,
    sent: u64,
    failed: u64,
}

/// S10: what a line has beyond a send.
struct LineSend {
    feed: Feed,
    /// Since when its group is listened to; None while it is not.
    listening_since: Option<u64>,
    /// How closely, as the runner was last told; and when it was.
    how: Listening,
    how_ms: u64,
    /// When somebody else was last heard there, while it is not open.
    other_ms: Option<u64>,
    /// That one sent this very line, from another computer.
    other_copy: bool,
    /// A window of listening has told since it began; and when the last one did.
    looked: bool,
    window_ms: u64,
    /// None has for a while.
    deaf: bool,
    /// How many windows since have not had them.
    empty: u32,
    /// What the placement says of it here ([`crate::dante::place`]).
    placed: Placed,
    /// Another computer may send it too, and a channel that has a source is silent here.
    lacks: bool,
    /// Of its packets that left, how many left too late for a Dante receiver.
    lateness: Lateness,
    /// What each other computer that sends the line has of it, beside this one's.
    sound: BTreeMap<Ipv4Addr, Beside>,
    /// What one that stands by finds of the packets of the one that sends.
    backs: Backs,
    count: Count,
    /// When it took the line over from another, of late.
    took: Vec<u64>,
    stands: Standing,
    who: OnLine,
    /// S6: why it failed last.
    failed: Line,
    /// What its channels put on the network, since it was opened.
    flows: Vec<Flow>,
    /// When the runner last said so.
    flows_ms: u64,
}

/// S10: what one computer has of a line that another has not, and since when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Beside {
    /// The channels, a bit each: this computer's, and the other's.
    ours: u8,
    theirs: u8,
    since_ms: u64,
}

impl Beside {
    /// 1: this computer has more; -1: the other one; 0: neither.
    fn more(&self) -> i8 {
        let (only_ours, only_theirs) = (self.ours & !self.theirs, self.theirs & !self.ours);
        i8::from(only_theirs == 0 && only_ours != 0) - i8::from(only_ours == 0 && only_theirs != 0)
    }

    fn sound(&self, now: u64) -> Sound {
        let ms = now.saturating_sub(self.since_ms);
        let silent = self.theirs == 0;
        match self.more() {
            0 => Sound::Alike {
                silent: silent && self.ours == 0,
            },
            1 => Sound::More { ms, silent },
            _ => Sound::Less(ms),
        }
    }
}

/// S10: what one that stands by finds wrong with the line as the other computer sends it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Backs {
    /// The channels, a bit each, that the other sends silent, and that this computer has audio for.
    pub silent: u8,
    /// Of a hundred packets this many arrive here.
    pub arrive: Option<u8>,
    /// They are this many ms late, all of them.
    pub late_ms: Option<u32>,
    /// It has taken the line over several times in ten minutes.
    pub often: bool,
}

/// S10: the packets of the one that sends, counted by one that stands by.
#[derive(Clone, Copy, Debug, Default)]
struct Count {
    since_ms: Option<u64>,
    /// When the last window was told, and its newest packet.
    last_ms: Option<u64>,
    newest: Option<u32>,
    came: u64,
    due: u64,
    /// Windows with time between them ([`Listening::Seldom`]): how many, and the most packets in one.
    apart: u32,
    most: u32,
    /// The least any was late by, in frames.
    age: Option<i32>,
}

impl Count {
    /// Takes in one window; what is wrong, each [`BACKS_MS`].
    fn window(&mut self, now: u64, h: &LineHeard) -> Option<(Option<u8>, Option<u32>)> {
        let at = h.heard.timestamp;
        let was = self.newest.replace(at);
        let last = self.last_ms.replace(now);
        if last.is_some_and(|t| now.saturating_sub(t) > IN_A_ROW_MS) {
            // What came between is not known: each counts by itself, for the packets of its own time.
            self.apart += 1;
            self.most = self.most.max(h.heard.packets);
        } else if let Some(was) = was {
            let on = at.wrapping_sub(was) / 48;
            // Longer than between two of them: it began again.
            if u64::from(on) <= 2 * IN_A_ROW_MS {
                self.due += u64::from(on);
                self.came += u64::from(h.heard.packets);
            }
        }
        self.age = match (self.age, h.age) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let since = *self.since_ms.get_or_insert(now);
        // By the windows in a row, where there were enough of them; else by those that stood apart. One of
        // these by itself may have been the bad one, or the first of a send or of listening closely.
        let in_a_row = self.due >= 1_000 || self.apart == 0;
        if now.saturating_sub(since) < BACKS_MS || (!in_a_row && self.apart == 1) {
            return None;
        }
        let of = match (self.came * 100).checked_div(self.due) {
            Some(of) if in_a_row => of,
            None if in_a_row => 100,
            _ => u64::from(self.most) * 100 / crate::resolve::LISTEN_MS,
        };
        let late = self.age.filter(|age| *age > TOO_OLD);
        let late = late.map(|age| (age - 48) as u32 / 48);
        *self = Count {
            since_ms: Some(now),
            last_ms: self.last_ms,
            newest: self.newest,
            ..Count::default()
        };
        Some(((of < 90).then_some(of as u8), late))
    }
}

/// A part of the whole, rounded so that a word of it stands still while the figure wavers.
fn part(of: u64, all: u64) -> Line {
    let near = [1, 2, 5, 10, 20, 30, 50, 75, 100];
    let hundredths = of * 100 / all.max(1);
    match hundredths {
        0 => "less than 1 %".into(),
        n => entry!(
            Warn,
            Stream,
            "about {} %",
            near.iter().min_by_key(|m| n.abs_diff(**m)).unwrap_or(&100)
        ),
    }
}

/// S10: how many of a line's packets left late, over spans of [`SOME_LATE_MS`].
#[derive(Clone, Debug, Default)]
struct Lateness {
    began: Option<(u64, u64, u64)>,
    spans: u32,
    whole: u32,
    said: Option<Line>,
}

impl Lateness {
    fn told(&mut self, now_ms: u64, sent: u64, late: u64) {
        let (began, had, was) = *self.began.get_or_insert((now_ms, sent, late));
        if sent < had || late < was {
            // Opened again.
            *self = Lateness {
                began: Some((now_ms, sent, late)),
                ..Lateness::default()
            };
            return;
        }
        if now_ms.saturating_sub(began) < SOME_LATE_MS {
            return;
        }
        let (all, late_now) = (sent - had, late - was);
        let much = late_now * 100 > all;
        self.spans = if much { self.spans + 1 } else { 0 };
        self.whole = if much { 0 } else { self.whole + 1 };
        if self.spans >= LOSES_SPANS {
            let how = part(late_now, all);
            self.said = Some(entry!(Error, Stream, "{} of its packets leave this computer too late for a Dante receiver: it is too busy, or the engine has no real-time priority. 10 ms do not help", how));
        } else if self.whole >= WHOLE_SPANS {
            self.said = None;
        }
        self.began = Some((now_ms, sent, late));
    }
}

/// S10: one channel of an open line.
#[derive(Clone, Debug, Default)]
struct Flow {
    now: Carried,
    /// When its audio last went out, and the counts then.
    audio_ms: Option<u64>,
    then: Carried,
    /// The count of the second under way; and that of the last whole one, where less than half of it
    /// was audio: what gets through now and then is not a source that is sent.
    second_ms: u64,
    second: Carried,
    poor: Option<Carried>,
    /// The count that began [`SOME_LATE_MS`] or less ago, and what came of the one before.
    began_ms: u64,
    began: Carried,
    some: Option<Line>,
    /// How many spans in a row lost more than one in a hundred, and how many nothing.
    loses: u32,
    whole: u32,
}

impl Flow {
    fn told(&mut self, now_ms: u64, c: &Carried, delay_ms: u32) {
        let rose = c.audio > self.now.audio;
        if c.from != self.now.from {
            // Another source is judged by its own audio.
            (self.audio_ms, self.some, self.loses) = (None, None, 0);
            (self.began_ms, self.began) = (now_ms, c.clone());
            (self.second_ms, self.second, self.poor) = (now_ms, c.clone(), None);
            self.then = self.now.clone();
        }
        if rose {
            (self.audio_ms, self.then) = (Some(now_ms), c.clone());
        }
        self.now = c.clone();
        if now_ms.saturating_sub(self.second_ms) >= NOT_CARRIED_MS {
            let all = |c: &Carried| c.audio + c.late + c.lost + c.not_held;
            let audio = c.audio.saturating_sub(self.second.audio);
            let whole = all(c).saturating_sub(all(&self.second));
            let was = std::mem::replace(&mut self.second, c.clone());
            self.poor = (audio * 2 < whole).then_some(was);
            self.second_ms = now_ms;
            if self.poor.is_some() {
                // It is not sent, which has words of its own.
                (self.loses, self.some) = (0, None);
                (self.began_ms, self.began) = (now_ms, c.clone());
            }
        }
        if now_ms.saturating_sub(self.began_ms) >= SOME_LATE_MS {
            let since = |f: fn(&Carried) -> u64| f(c).saturating_sub(f(&self.began));
            let (late, lost) = (since(|c| c.late), since(|c| c.lost));
            let all = (since(|c| c.audio) + since(|c| c.not_held) + late + lost).max(1);
            let much = (late + lost) * 100 > all;
            self.loses = if much { self.loses + 1 } else { 0 };
            self.whole = if late + lost == 0 { self.whole + 1 } else { 0 };
            if late + lost > 0 {
                let how = part(late + lost, all);
                self.some = Some(match late >= lost {
                    true => entry!(Error, Stream, "{} of its audio comes {}", how, too_late(c.late_ms, delay_ms)),
                    false => entry!(Error, Stream, "{} of its audio is lost on its way: look at the network between it and this computer", how),
                });
            } else if self.whole >= WHOLE_SPANS {
                self.some = None;
            }
            (self.began_ms, self.began) = (now_ms, c.clone());
        }
    }

    /// Why nothing of it goes out, or next to nothing, though its source arrives.
    fn why_not(&self, delay_ms: u32) -> Line {
        let then = self.poor.as_ref().unwrap_or(&self.then);
        let since = |f: fn(&Carried) -> u64| f(&self.now).saturating_sub(f(then));
        let (late, lost) = (since(|c| c.late), since(|c| c.lost));
        let not_held = since(|c| c.not_held);
        if let Some(why) = &self.now.no_tap {
            return why.clone();
        }
        match late.max(lost).max(not_held) {
            0 => "nothing of it goes out".into(),
            n if n == late => entry!(
                Error,
                Stream,
                "its packets come {}",
                too_late(self.now.late_ms, delay_ms)
            ),
            n if n == lost => {
                "its packets are lost on their way: look at the network between it and this computer"
                    .into()
            }
            _ => "none of its audio is there when it is to be sent".into(),
        }
    }
}

/// S10: what the placement says of a block on this engine ([`LineGroup`]). Until the core says,
/// the block is this engine's alone, as one that a chain of one carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Placed {
    pub seated: bool,
    /// This engine's index in the block's fresh order, and each other engine's by its addresses.
    pub place: Option<usize>,
    pub places: BTreeMap<Ipv4Addr, usize>,
    pub yield_until: Option<u64>,
    pub settled: bool,
    /// The chain has no other engine.
    pub single: bool,
}

impl Default for Placed {
    fn default() -> Placed {
        Placed {
            seated: true,
            place: Some(0),
            places: BTreeMap::new(),
            yield_until: None,
            settled: true,
            single: true,
        }
    }
}

/// S10: [`Stands`], by when it began.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    Waits,
    New {
        since_ms: u64,
    },
    /// Since when another computer has sent it too.
    Settled {
        beside_ms: Option<u64>,
    },
}

impl LineSend {
    fn new(feed: Feed) -> LineSend {
        LineSend {
            feed,
            listening_since: None,
            how: Listening::Closely,
            how_ms: 0,
            other_ms: None,
            other_copy: false,
            looked: false,
            window_ms: 0,
            deaf: false,
            empty: 0,
            placed: Placed::default(),
            lacks: false,
            lateness: Lateness::default(),
            sound: BTreeMap::new(),
            backs: Backs::default(),
            count: Count::default(),
            took: Vec::new(),
            stands: Standing::Waits,
            who: OnLine::Ours,
            failed: "".into(),
            flows: Vec::new(),
            flows_ms: 0,
        }
    }

    /// The whole delay to a Dante receiver's output that its audio is sent for.
    fn delay_ms(&self) -> u32 {
        let shift = match self.feed {
            Feed::Line { shift_frames, .. } => shift_frames,
            Feed::Inputs(_) => 0,
        };
        shift / 48 + u32::from(DANTE_AES67_LATENCY_MS)
    }

    /// The path is opened: from here on it holds its place, though no report says so yet. (Were
    /// that waited for, two that opened together would each hear the other first and both close.)
    fn opened(&mut self, now: u64) {
        (self.flows, self.flows_ms) = (Vec::new(), now);
        if self.stands == Standing::Waits {
            self.stands = Standing::New { since_ms: now };
            (self.count, self.backs) = (Count::default(), Backs::default());
        }
        self.lateness = Lateness::default();
    }

    /// What this computer has of the line beside each other one that sends it, by the packets of both,
    /// or, while it stands by, by its own sources (`sources`).
    fn compare(&mut self, now: u64, ours: &[Ipv4Addr], ssrc: u32, all: &[LineHeard], sources: u8) {
        let mine = all.iter().filter(|h| h.heard.ssrc == ssrc);
        let (mine, copies): (Vec<LineHeard>, Vec<LineHeard>) =
            mine.partition(|h| ours.contains(&h.heard.from));
        let own = match self.stands {
            Standing::Waits => Some(sources),
            _ => mine.first().map(|h| h.sounds),
        };
        let was = std::mem::take(&mut self.sound);
        for h in copies {
            // Not known: as the other's.
            let mut new = Beside {
                ours: own.unwrap_or(h.sounds),
                theirs: h.sounds,
                since_ms: now,
            };
            if let Some(old) = was.get(&h.heard.from) {
                if (old.more(), old.theirs == 0) == (new.more(), new.theirs == 0) {
                    new.since_ms = old.since_ms;
                }
            }
            self.sound.insert(h.heard.from, new);
        }
    }

    /// What is wrong with the line as `h`, the computer that sends it, does.
    fn back(&mut self, now: u64, h: &LineHeard) {
        let lacks = self
            .sound
            .get(&h.heard.from)
            .filter(|b| matches!(b.sound(now), Sound::More { ms, .. } if ms >= LINE_COVERS_MS));
        self.backs.silent = lacks.map_or(0, |b| b.ours & !b.theirs);
        if let Some((arrive, late_ms)) = self.count.window(now, h) {
            (self.backs.arrive, self.backs.late_ms) = (arrive, late_ms);
        }
        self.took
            .retain(|t| now.saturating_sub(*t) < TAKES_OFTEN_MS);
        self.backs.often = self.took.len() >= TAKES_OFTEN;
    }

    /// Takes one window of listening.
    fn heard(&mut self, now: u64, ours: &[Ipv4Addr], all: &[LineHeard], sources: u8) {
        let Feed::Line { ssrc, .. } = self.feed else {
            return;
        };
        (self.looked, self.window_ms, self.deaf) = (true, now, false);
        let all = all.iter().filter(|h| h.is_steady());
        let all: Vec<LineHeard> = all.copied().collect();
        self.compare(now, ours, ssrc, &all, sources);
        let steady: Vec<Heard> = all.iter().map(|h| h.heard).collect();
        let since = |t: u64| now.saturating_sub(t);
        let stands = match self.stands {
            Standing::Waits => Stands::Waits,
            Standing::New { since_ms } => Stands::New(since(since_ms)),
            Standing::Settled { beside_ms } => Stands::Settled(beside_ms.map_or(0, since)),
        };
        let p = &self.placed;
        let place_of = |a: Ipv4Addr| p.places.get(&a).copied();
        // Since when nobody else has been heard there.
        let quiet = self.other_ms.or(self.listening_since).map(since);
        let who = on_line(
            LineGroup {
                ours,
                ssrc,
                stands,
                seated: p.seated,
                place: p.place,
                yield_until: p.yield_until,
                alone: p.single,
                settled: p.settled,
                now_ms: now,
                quiet_ms: quiet,
                place_of: &place_of,
            },
            &steady,
        );
        match who {
            OnLine::Taken(_) | OnLine::Standby(_) => {
                (self.stands, self.other_ms, self.empty) = (Standing::Waits, Some(now), 0);
                self.other_copy = matches!(who, OnLine::Standby(_));
                if let OnLine::Standby(a) = who {
                    if let Some(h) = all.iter().find(|h| h.heard.from == a) {
                        self.back(now, h);
                    }
                }
            }
            OnLine::Waits => {
                self.stands = Standing::Waits;
            }
            OnLine::Beside(_) | OnLine::Intruder(_) => {
                if let Standing::Settled { beside_ms } = &mut self.stands {
                    // A device that has come beside them is no reason to begin again.
                    let copy = steady
                        .iter()
                        .any(|h| h.ssrc == ssrc && !ours.contains(&h.from));
                    *beside_ms = beside_ms.or(Some(now)).filter(|_| copy);
                }
            }
            OnLine::Ours => {
                // It may have waited since for the placement to seat it here.
                let copy = self.other_ms.is_some() && self.other_copy;
                let gone_ms = if copy { COPY_GONE_MS } else { RETRY_MS };
                self.empty = self.empty.saturating_add(1);
                // Gone for a moment is not gone. (One that is not seated has waited longer than
                // this by its place in the block's order.)
                let gone = |t: u64| since(t) >= gone_ms && self.empty >= COPY_GONE_WINDOWS;
                let p = &self.placed;
                let waited = self.stands == Standing::Waits && !p.single && !p.seated;
                if !waited && self.other_ms.is_some_and(|t| !gone(t)) {
                    return;
                }
                if copy {
                    self.took.push(now);
                }
                self.other_ms = None;
                let alone = |t: u64| since(t) >= LINE_ALONE_MS;
                self.stands = match self.stands {
                    Standing::New { since_ms } if alone(since_ms) => {
                        Standing::Settled { beside_ms: None }
                    }
                    Standing::Settled { .. } => Standing::Settled { beside_ms: None },
                    other => other,
                };
            }
        }
        self.who = who;
    }

    /// How closely it is to be listened to from here on.
    fn listening(&self) -> Listening {
        let next = self.placed.seated;
        match (self.stands, self.who) {
            // The other one, once it is heard, is to have the line soon: its packets have the same
            // numbers, and this one's silence covers them.
            (Standing::Settled { beside_ms: None }, _) if !self.lacks => Listening::Steadily,
            (Standing::Waits, OnLine::Taken(_)) => Listening::Steadily,
            // A backup: now and then, and the group left between.
            (Standing::Waits, OnLine::Standby(_) | OnLine::Waits) if !next => Listening::Seldom,
            _ => Listening::Closely,
        }
    }

    /// Settled with time alone where nothing listens any more. Nor does it stand by then for one that
    /// it cannot hear: it listens anew, and is said to be deaf where that comes to nothing.
    fn age(&mut self, now: u64) {
        // (The windows of one that listened now and then came seconds apart.)
        let since = self.window_ms.max(self.how_ms);
        let since = since.max(self.listening_since.unwrap_or(now));
        let deaf_ms = match self.how {
            Listening::Seldom => LINE_WATCH_MS + LINE_SETTLE_MS,
            _ => LINE_SETTLE_MS,
        };
        self.deaf = now.saturating_sub(since) >= deaf_ms;
        if self.deaf
            && matches!(
                self.who,
                OnLine::Standby(_) | OnLine::Taken(_) | OnLine::Waits
            )
        {
            (self.who, self.looked, self.other_ms) = (OnLine::Ours, false, None);
        }
        if let Standing::New { since_ms } = self.stands {
            let on = now.saturating_sub(since_ms);
            if on >= LINE_SETTLE_MS && self.who == OnLine::Ours {
                self.stands = Standing::Settled { beside_ms: None };
            }
        }
    }
}

/// Per send: the stored facts, the current state and its timers.
struct Send {
    stream: SendStream,
    line: Option<LineSend>,
    held: bool,
    open: Option<Opened>,
    /// S6: within a failing streak, when to open again (None while a retry is open).
    failing: Option<Option<u64>>,
    /// S7: the address whose announcement is up: from an open until a Withdraw, whether or
    /// not a path is open (a failed send waiting to retry leaves it up).
    announced: Option<(Ipv4Addr, u16)>,
    /// S6: the generation of the last open; 0 before the first.
    generation: u64,
    /// S4: the address the Conflict shown is about.
    conflict_at: Option<(Ipv4Addr, u16)>,
    state: SendState,
    /// The fine state and flags last announced with Changed; None = never announced.
    shown: Option<(SendFine, SendFlags)>,
    lines: Vec<Line>,
}

/// S1: the stored format is the one format sent.
fn supported(f: &Format) -> bool {
    f.encoding == "L24" && f.sample_rate == 48_000 && f.frames_per_packet == 48
}

fn clock_words(spec: &SendSpec, world: &World) -> Line {
    if !spec.group.is_multicast() {
        return "timed by its own clock: a send to a unicast address is packet-timed, wired or not"
            .into();
    }
    match spec.clock {
        SendClock::Ptp { domain } => entry!(Info, Stream, "timed by PTP domain {}", domain),
        SendClock::Own if !world.wired() => {
            "timed by its own clock, high latency: the network is not wired, and the start options allow that".into()
        }
        SendClock::Own => "timed by its own clock".into(),
    }
}

impl Send {
    fn new(stream: &SendStream) -> Send {
        Send {
            stream: stream.clone(),
            line: None,
            held: false,
            open: None,
            failing: None,
            announced: None,
            generation: 0,
            conflict_at: None,
            state: SendState {
                fine: SendFine::NoNetwork,
                flags: SendFlags::default(),
                sdp: None,
                counters: [0; 4],
                generation: 0,
            },
            shown: None,
            lines: Vec::new(),
        }
    }

    fn id(&self) -> u32 {
        self.stream.id
    }

    fn say(&mut self, line: impl Into<Line>) {
        self.lines.push(line.into().of(Area::Stream));
    }

    fn set_fine(&mut self, fine: SendFine, line: impl Into<Line>) {
        if self.state.fine != fine || self.shown.is_none() {
            self.state.fine = fine;
            self.say(line.into().at(match fine {
                SendFine::Failed => Level::Error,
                SendFine::Sending | SendFine::Opening | SendFine::Disabled => Level::Info,
                _ => Level::Warn,
            }));
        }
    }

    fn set_flag(&mut self, pick: fn(&mut SendFlags) -> &mut bool, on: bool, line: &'static str) {
        let flag = pick(&mut self.state.flags);
        if *flag != on {
            *flag = on;
            self.say(line);
        }
    }

    /// S7: closes the path, if one is open; a Withdraw also takes down an announcement left up
    /// without a path (the runner then only withdraws it).
    fn close(&mut self, acts: &mut Vec<SendAction>, how: Close) {
        let was_open = self.open.take().is_some();
        let withdraw = how == Close::Withdraw && self.announced.is_some();
        if was_open || withdraw {
            acts.push(SendAction::Close { id: self.id(), how });
        }
        if how == Close::Withdraw {
            self.announced = None;
        }
        self.state.sdp = None;
        self.state.flags.packets_failing = false;
    }

    fn open(&mut self, acts: &mut Vec<SendAction>, mut spec: SendSpec, now: u64) {
        self.generation += 1;
        spec.generation = self.generation;
        self.announced = Some((spec.group, spec.port));
        self.state.counters = [0; 4];
        self.state.generation = self.generation;
        acts.push(SendAction::Open { spec: spec.clone() });
        if let Some(l) = self.line.as_mut() {
            l.opened(now);
        }
        self.open = Some(Opened {
            spec,
            flat_since: None,
            seen_ms: now,
            sent: 0,
            failed: 0,
        });
    }

    /// S1, the states before Failed: what stops the send, and the line for it.
    fn blocked(&self, world: &World) -> Option<(SendFine, Line)> {
        let s = &self.stream;
        let f = &s.format;
        if !s.enabled {
            return Some((SendFine::Disabled, "disabled".into()));
        }
        if self.held {
            return Some((SendFine::Held, "held: over this device's limit".into()));
        }
        if !supported(f) {
            return Some((
                SendFine::Unsupported,
                entry!(
                    Warn,
                    Stream,
                    "unsupported format: {} at {} Hz, {} frames a packet; only L24 at 48000 Hz, 48 frames a packet is sent",
                    line::other(&f.encoding), f.sample_rate, f.frames_per_packet
                ),
            ));
        }
        if world.link == LinkKind::Absent {
            return Some((SendFine::NoNetwork, "no network".into()));
        }
        // S2 and S10.
        let wifi = world.rules.allow_wifi && self.line.is_none();
        if !world.wired() && !wifi && !s.is_unicast() {
            let line = if world.link == LinkKind::Unknown {
                "needs a wired network (the network's kind is not known, so it is treated as not wired)"
            } else {
                "needs a wired network"
            };
            return Some((SendFine::NeedsWired, line.into()));
        }
        if let Some(line) = &self.line {
            return self.line_blocked(line, world);
        }
        // S4.
        if world
            .announced
            .iter()
            // (Not one that a host announces in another's name: this engine's own, heard from its
            // second address, or a packet that would stop the send.)
            .filter(|a| crate::resolve::announced_by_another(&a.key).is_none())
            .any(|a| a.group == s.group && a.port == s.port && a.session_id != s.session_id)
        {
            return Some((
                SendFine::Conflict,
                entry!(
                    Warn,
                    Stream,
                    "conflict: another origin announces a stream at {}:{}; not sent until another address is picked or that one goes",
                    s.group, s.port
                ),
            ));
        }
        // S5.
        let Some(channels) = world.source else {
            return Some((SendFine::NoSource, "no input device".into()));
        };
        // Version 7's channel with no input: not sent yet, and never another input in its place.
        if let Some(gap) = s.sources.iter().position(|&n| n == 0) {
            return Some((
                SendFine::SourceMissing,
                entry!(
                    Warn,
                    Stream,
                    "channel {} has no input: this version of Anyway Route cannot send that",
                    gap + 1
                ),
            ));
        }
        if let Some(&beyond) = s.sources.iter().find(|&&n| usize::from(n) > channels) {
            return Some((
                SendFine::SourceMissing,
                entry!(
                    Warn,
                    Stream,
                    "input {} is picked and the input device has {} inputs",
                    beyond,
                    channels
                ),
            ));
        }
        // S3.
        if matches!(self.spec(world).clock, SendClock::Ptp { .. })
            && world.ptp == PtpState::Unlocked
        {
            return Some((SendFine::NoClock, "waiting for a PTP clock".into()));
        }
        None
    }

    /// S10.
    fn line_blocked(&self, line: &LineSend, world: &World) -> Option<(SendFine, Line)> {
        if !matches!(world.rules.clock, SendClock::Ptp { .. }) {
            let why =
                "a Dante output block is timed by PTP, and this engine sends on its own clock";
            return Some((SendFine::NoClock, why.into()));
        }
        if world.ptp == PtpState::Unlocked {
            return Some((SendFine::NoClock, "waiting for the clock".into()));
        }
        match line.who {
            OnLine::Taken(a) => {
                let name = line::name(&self.stream.name);
                let why = entry!(
                    Error,
                    Stream,
                    "{} already sends to {}'s address: not sent beside it",
                    a,
                    name
                );
                Some((SendFine::Conflict, why))
            }
            OnLine::Standby(a) => {
                let name = line::name(&self.stream.name);
                let why = entry!(
                    Info,
                    Stream,
                    "{} sends {}: this computer stands by",
                    a,
                    name
                );
                Some((SendFine::Conflict, why))
            }
            OnLine::Waits => {
                let why = "another engine of the chain is to send it: this one stands by";
                Some((SendFine::Conflict, why.into()))
            }
            OnLine::Ours | OnLine::Intruder(_) | OnLine::Beside(_) => None,
        }
    }

    /// S10: listens while nothing but another sender keeps the line from being sent, and says
    /// whether it may open: it has been heard that nobody else sends there.
    fn listen(&mut self, world: &World, now: u64, acts: &mut Vec<SendAction>) -> bool {
        let blocked = self.blocked(world).map(|(fine, _)| fine);
        let (id, at) = (self.id(), (self.stream.group, self.stream.port));
        let Some(line) = self.line.as_mut() else {
            return true;
        };
        if blocked.is_some_and(|fine| fine != SendFine::Conflict) {
            // It is not sent: whoever comes now is there first.
            (line.stands, line.looked, line.other_ms) = (Standing::Waits, false, None);
            line.who = OnLine::Ours;
            if line.listening_since.take().is_some() {
                let how = line.how;
                acts.push(SendAction::Listen { id, at: None, how });
            }
            return false;
        }
        let how = line.listening();
        if line.listening_since.is_none() || line.how != how {
            (line.how, line.how_ms) = (how, now);
            let at = Some(at);
            acts.push(SendAction::Listen { id, at, how });
        }
        let since = *line.listening_since.get_or_insert(now);
        line.stands != Standing::Waits
            || (line.looked && now.saturating_sub(since) >= LINE_LISTEN_MS)
    }

    /// What it would be opened as now.
    fn spec(&self, world: &World) -> SendSpec {
        let s = &self.stream;
        // S2.
        let clock = if world.wired() && !s.is_unicast() {
            world.rules.clock
        } else {
            SendClock::Own
        };
        SendSpec {
            id: s.id,
            name: s.name.clone(),
            uid: s.uid.clone(),
            session_id: s.session_id,
            group: s.group,
            port: s.port,
            feed: match &self.line {
                Some(line) => line.feed.clone(),
                None => Feed::Inputs(s.sources.clone()),
            },
            clock,
            generation: 0,
        }
    }

    /// S2 and S3: the flags that follow from how it is opened.
    fn set_clock_flags(&mut self, spec: &SendSpec, world: &World) {
        let own = spec.clock == SendClock::Own;
        // Said with the open that changes them.
        self.state.flags.own_clock = own;
        // A send to a unicast address is packet-timed wherever it is: high latency, wired or not.
        self.state.flags.high_latency = own && (!world.wired() || !spec.group.is_multicast());
        let serving = !own && world.ptp == PtpState::Serving;
        self.set_flag(
            |f| &mut f.serving_clock,
            serving,
            if serving {
                "the engine serves as the PTP master: no other master is on the network"
            } else {
                "the send now follows the network's PTP master"
            },
        );
    }

    /// S6: a death or a stall.
    fn fail(&mut self, acts: &mut Vec<SendAction>, now: u64, why: Line) {
        self.close(acts, Close::LeaveAnnounced);
        if let Some(l) = self.line.as_mut() {
            l.failed.clone_from(&why);
            // S10: nothing leaves it now, so whoever comes meanwhile is there first.
            if matches!(l.who, OnLine::Ours | OnLine::Beside(_)) {
                l.stands = Standing::Waits;
            }
        }
        if self.failing.is_none() {
            self.set_fine(
                SendFine::Failed,
                entry!(
                    Error,
                    Stream,
                    "failed: {}; trying again every {} s",
                    why,
                    RETRY_MS / 1000
                ),
            );
        }
        self.failing = Some(Some(now.saturating_add(RETRY_MS)));
    }
}

/// The new name and channel names of a Dante output block whose open spec `was` differs from `now`
/// in those alone; None where anything else differs too (it opens again), or where it is no line (a
/// send from the inputs opens again on a rename: the RAVENNA listing knows it by its name).
fn described_anew(was: &SendSpec, now: &SendSpec) -> Option<(String, Vec<String>)> {
    let (Feed::Line { channel_names, .. }, Feed::Line { .. }) = (&now.feed, &was.feed) else {
        return None;
    };
    let mut as_was = now.clone();
    as_was.generation = was.generation;
    as_was.name.clone_from(&was.name);
    if let (
        Feed::Line {
            channel_names: names,
            ..
        },
        Feed::Line {
            channel_names: old, ..
        },
    ) = (&mut as_was.feed, &was.feed)
    {
        names.clone_from(old);
    }
    (as_was == *was).then(|| (now.name.clone(), channel_names.clone()))
}

/// Decides what one send should do now.
fn evaluate(send: &mut Send, world: &World, now: u64, acts: &mut Vec<SendAction>) {
    let may_open = send.listen(world, now, acts);
    if let Some((fine, line)) = send.blocked(world) {
        // S7 and S10.
        let how = match send.line {
            Some(_) => Close::LeaveAnnounced,
            None => Close::Withdraw,
        };
        send.close(acts, how);
        send.failing = None;
        send.state.flags = SendFlags::default();
        // S4: a conflict at another address than the one shown is said too.
        let at = (send.stream.group, send.stream.port);
        if fine == SendFine::Conflict {
            let again = send.state.fine == SendFine::Conflict
                && send.shown.is_some()
                && send.conflict_at != Some(at);
            send.conflict_at = Some(at);
            if again {
                return send.say(line);
            }
        } else {
            send.conflict_at = None;
        }
        return send.set_fine(fine, line);
    }
    send.conflict_at = None;
    // S10.
    if !may_open {
        let line = entry!(
            Info,
            Stream,
            "listening whether somebody else sends to {}",
            send.stream.group
        );
        return send.set_fine(SendFine::Opening, line);
    }
    let spec = send.spec(world);
    if let Some(o) = &send.open {
        if o.spec
            == (SendSpec {
                generation: o.spec.generation,
                ..spec.clone()
            })
        {
            return;
        }
        if let Some((name, channel_names)) = described_anew(&o.spec, &spec) {
            let id = spec.id;
            if let Some(o) = send.open.as_mut() {
                o.spec.name.clone_from(&name);
                if let Feed::Line {
                    channel_names: names,
                    ..
                } = &mut o.spec.feed
                {
                    names.clone_from(&channel_names);
                }
            }
            acts.push(SendAction::Describe {
                id,
                name,
                channel_names,
            });
            return;
        }
        // S7: same session and group stays announced; a new address withdraws the old.
        let moved = (o.spec.group, o.spec.port) != (spec.group, spec.port);
        let (how, line) = if moved {
            (
                Close::Withdraw,
                entry!(
                    Info,
                    Stream,
                    "opening again at {}:{}",
                    spec.group,
                    spec.port
                ),
            )
        } else {
            (
                Close::LeaveAnnounced,
                entry!(
                    Info,
                    Stream,
                    "opening again on the same session and group, {}",
                    clock_words(&spec, world)
                ),
            )
        };
        send.close(acts, how);
        send.set_clock_flags(&spec, world);
        send.open(acts, spec, now);
        send.failing = None;
        if send.state.fine == SendFine::Opening {
            send.say(line);
        } else {
            send.set_fine(SendFine::Opening, line);
        }
        return;
    }
    // S7: an announcement left up at an address the send no longer has is withdrawn now, not
    // at the retry.
    if send
        .announced
        .is_some_and(|at| at != (spec.group, spec.port))
    {
        send.close(acts, Close::Withdraw);
    }
    match send.failing {
        // S6: a retry is due: opened again, silently; the state stays Failed.
        Some(Some(at)) if now >= at => {
            send.failing = Some(None);
            send.set_clock_flags(&spec, world);
            send.open(acts, spec, now);
        }
        Some(_) => {}
        None => {
            let line = entry!(
                Info,
                Stream,
                "opening to {}:{}, {}",
                spec.group,
                spec.port,
                clock_words(&spec, world)
            );
            send.set_clock_flags(&spec, world);
            send.open(acts, spec, now);
            send.set_fine(SendFine::Opening, line);
        }
    }
}

pub struct SendMachine {
    sends: BTreeMap<u32, Send>,
    /// Those that are on and do not run.
    held: BTreeSet<u32>,
    world: World,
    /// S8: the device states last announced.
    device: Vec<DeviceState>,
    /// S3: a slew has been said since the clock service last changed what it says.
    slew_said: bool,
}

impl SendMachine {
    /// At start: the machine knows no network, no lock and no input device (S1), so every
    /// enabled send that can be sent is NoNetwork until told.
    pub fn new(
        sends: &[SendStream],
        rules: SendRules,
        now_ms: u64,
    ) -> (SendMachine, Vec<SendAction>) {
        SendMachine::new_holding(sends, BTreeSet::new(), rules, now_ms)
    }

    /// The same, `held` on and not sent.
    pub fn new_holding(
        sends: &[SendStream],
        held: BTreeSet<u32>,
        rules: SendRules,
        now_ms: u64,
    ) -> (SendMachine, Vec<SendAction>) {
        let mut m = SendMachine {
            sends: sends.iter().map(|s| (s.id, Send::new(s))).collect(),
            held: BTreeSet::new(),
            world: World {
                rules,
                link: LinkKind::Absent,
                ptp: PtpState::Unlocked,
                source: None,
                announced: Vec::new(),
                most_announced: MAX_ANNOUNCED,
            },
            device: Vec::new(),
            slew_said: false,
        };
        m.set_held(held);
        let acts = m.evaluate_all(now_ms, Vec::new());
        (m, acts)
    }

    /// The sends that are on and do not run; each one that changes is to be upserted.
    pub fn set_held(&mut self, held: BTreeSet<u32>) {
        for (id, send) in &mut self.sends {
            send.held = held.contains(id);
        }
        self.held = held;
    }

    /// Holds at most `most` announcements, [`MAX_ANNOUNCED`] at the most.
    pub fn set_most_announced(&mut self, most: usize) {
        self.world.most_announced = most.min(MAX_ANNOUNCED);
    }

    /// Added, enabled, disabled, renamed, given new sources, a new address or a new format.
    pub fn upsert(&mut self, now_ms: u64, s: &SendStream) -> Vec<SendAction> {
        let mut acts = Vec::new();
        let send = self.sends.entry(s.id).or_insert_with(|| Send::new(s));
        send.held = self.held.contains(&s.id);
        let old = std::mem::replace(&mut send.stream, s.clone());
        if old.name != s.name {
            let (now, was) = (line::name(&s.name), line::name(&old.name));
            send.say(entry!(
                Info,
                Stream,
                "renamed \"{}\" (was \"{}\")",
                now,
                was
            ));
        }
        if (old.group, old.port) != (s.group, s.port) {
            send.say(entry!(
                Info,
                Stream,
                "now sent to {}:{} (was {}:{})",
                s.group,
                s.port,
                old.group,
                old.port
            ));
        }
        if old.sources != s.sources {
            let sources = line::joined(&s.sources, ", ");
            send.say(entry!(Info, Stream, "now carries inputs [{}]", sources));
        }
        evaluate(send, &self.world, now_ms, &mut acts);
        self.finish(acts)
    }

    /// S10: a Dante output block added, or changed as a whole (its own delay, its name, its
    /// labels). `id`: its send's.
    pub fn upsert_line(&mut self, now_ms: u64, id: u32, line: &DanteLine) -> Vec<SendAction> {
        let feed = Feed::Line {
            channels: line.channels,
            shift_frames: line_shift_frames(line.delay_ms),
            ssrc: line.ssrc(),
            origin: line.origin,
            channel_names: channel_names(line),
        };
        let stream = SendStream {
            id,
            uid: line.uid.to_string(),
            session_id: line.session_id,
            name: line.name.clone(),
            enabled: true,
            group: line.group,
            port: line.port,
            sources: Vec::new(),
            format: Format::default(),
        };
        let send = self.sends.entry(id).or_insert_with(|| Send::new(&stream));
        send.stream = stream;
        match &mut send.line {
            Some(l) => l.feed = feed,
            None => send.line = Some(LineSend::new(feed)),
        }
        let mut acts = Vec::new();
        evaluate(send, &self.world, now_ms, &mut acts);
        self.finish(acts)
    }

    /// S10: a line this engine does not carry any more. Removed for good, its announcement is
    /// withdrawn; else it is left, for the computer that carries it now.
    pub fn end_line(&mut self, id: u32, removed: bool) -> Vec<SendAction> {
        let mut acts = Vec::new();
        if let Some(mut send) = self.sends.remove(&id) {
            let how = match removed {
                true => Close::Withdraw,
                false => Close::LeaveAnnounced,
            };
            send.close(&mut acts, how);
            let line = send.line.filter(|l| l.listening_since.is_some());
            if let Some(how) = line.map(|l| l.how) {
                acts.push(SendAction::Listen { id, at: None, how });
            }
        }
        self.finish(acts)
    }

    /// S10: who was heard sending to a line's address in one window of listening. `ours`: this
    /// engine's own addresses. `sources`: the channels, a bit each, that this engine has audio for, where
    /// it does not send the line.
    pub fn line_heard(
        &mut self,
        now_ms: u64,
        id: u32,
        ours: &[Ipv4Addr],
        heard: &[LineHeard],
        sources: u8,
    ) -> Vec<SendAction> {
        let mut acts = Vec::new();
        let Some(send) = self.sends.get_mut(&id) else {
            return acts;
        };
        let name = line::name(send.stream.name.clone());
        // A window from before the listening ended is late.
        let Some(line) = send.line.as_mut().filter(|l| l.listening_since.is_some()) else {
            return acts;
        };
        let was = line.who;
        line.heard(now_ms, ours, heard, sources);
        let who = line.who;
        match (was, who) {
            _ if was == who => {}
            (_, OnLine::Intruder(a)) => send.say(entry!(
                Warn,
                Stream,
                "{} sends to {}'s address too: {} goes on",
                a,
                name,
                name
            )),
            (_, OnLine::Beside(a)) => send.say(entry!(
                Warn,
                Stream,
                "{} sends {} too: one of the two gives way",
                a,
                name
            )),
            (OnLine::Intruder(a) | OnLine::Beside(a), OnLine::Ours) => send.say(entry!(
                Info,
                Stream,
                "{} sends to {}'s address no more",
                a,
                name
            )),
            _ => {}
        }
        evaluate(send, &self.world, now_ms, &mut acts);
        self.finish(acts)
    }

    /// S10: what each channel of an open line puts on the network. `generation`: the open it is about.
    pub fn line_carries(&mut self, now_ms: u64, id: u32, generation: u64, all: &[Carried]) {
        let Some(send) = self.sends.get_mut(&id) else {
            return;
        };
        let open = send.open.as_ref().map(|o| o.spec.generation);
        let Some(line) = send.line.as_mut().filter(|_| open == Some(generation)) else {
            return;
        };
        let delay = line.delay_ms();
        line.flows.resize(all.len(), Flow::default());
        for (flow, c) in line.flows.iter_mut().zip(all) {
            flow.told(now_ms, c, delay);
        }
        line.flows_ms = now_ms;
    }

    /// S10: whether a channel of a line that has a source is silent here, and another computer of the
    /// chain may have it.
    pub(crate) fn line_lacks(&mut self, id: u32, lacks: bool) {
        if let Some(l) = self.sends.get_mut(&id).and_then(|s| s.line.as_mut()) {
            l.lacks = lacks;
        }
    }

    /// S10: what the placement says of a block here, for who sends it ([`LineGroup`]).
    pub(crate) fn line_placed(&mut self, id: u32, placed: Placed) {
        if let Some(l) = self.sends.get_mut(&id).and_then(|s| s.line.as_mut()) {
            l.placed = placed;
        }
    }

    /// S10: how late the source of channel `channel` (from 1) of an open line is here, in ms, as
    /// the runner measured it; None where it is not measured.
    pub(crate) fn line_late_ms(&self, id: u32, channel: u16) -> Option<u32> {
        let send = self.sends.get(&id).filter(|s| s.open.is_some())?;
        let flow = send
            .line
            .as_ref()?
            .flows
            .get(usize::from(channel).wrapping_sub(1))?;
        flow.now.late_ms
    }

    /// S10: that too much of an open line leaves this computer late.
    pub(crate) fn line_leaves_late(&self, id: u32) -> Option<&Line> {
        let send = self.sends.get(&id).filter(|s| s.open.is_some())?;
        send.line.as_ref()?.lateness.said.as_ref()
    }

    /// S10: what is wrong with a line as the other computer sends it, while this one stands by.
    pub(crate) fn line_backs(&self, id: u32) -> Option<&Backs> {
        let line = self.sends.get(&id).and_then(|s| s.line.as_ref())?;
        matches!(line.who, OnLine::Standby(_)).then_some(&line.backs)
    }

    /// S10: whether channel `channel` (from 1) of a line puts the audio of `from` on the network.
    pub(crate) fn line_goes(&self, now_ms: u64, id: u32, channel: u16, from: (u32, u16)) -> Goes {
        let send = self.sends.get(&id);
        let send = send.filter(|s| s.open.is_some() && s.state.fine == SendFine::Sending);
        let Some(line) = send.and_then(|s| s.line.as_ref()) else {
            return Goes::NoLine;
        };
        let old = |t: u64| now_ms.saturating_sub(t) >= NOT_CARRIED_MS;
        if old(line.flows_ms) {
            return Goes::Not("whether it goes out is not known: the engine does not say".into());
        }
        let Some(flow) = line.flows.get(usize::from(channel).wrapping_sub(1)) else {
            return Goes::Not("it is being connected".into());
        };
        if flow.now.from != Some(from) {
            let why = flow.now.no_tap.clone();
            return Goes::Not(why.unwrap_or("it is being connected".into()));
        }
        match flow.audio_ms {
            Some(t) if !old(t) && flow.poor.is_none() => Goes::Out(flow.some.clone()),
            _ => Goes::Not(flow.why_not(line.delay_ms())),
        }
    }

    /// S10: what is said of a channel that is sent and loses audio all the time.
    pub(crate) fn line_loses(&self, id: u32, channel: u16) -> Option<Line> {
        let line = self.sends.get(&id).and_then(|s| s.line.as_ref())?;
        let flow = line.flows.get(usize::from(channel).wrapping_sub(1))?;
        flow.some.clone().filter(|_| flow.loses >= LOSES_SPANS)
    }

    /// S10: whether a line could be sent now, as far as the clock and the network go.
    pub(crate) fn can_send_lines(&self) -> bool {
        let w = &self.world;
        let timed = matches!(w.rules.clock, SendClock::Ptp { .. });
        w.wired() && timed && w.ptp != PtpState::Unlocked
    }

    /// S10: who else sends to a line's address.
    pub(crate) fn line_who(&self, id: u32) -> OnLine {
        let line = self.sends.get(&id).and_then(|s| s.line.as_ref());
        line.map_or(OnLine::Ours, |l| l.who)
    }

    /// S10: why a line is not sent, where that is not who sends to its address
    /// ([`SendMachine::line_who`]). None: it is sent.
    pub(crate) fn line_why_not(&self, id: u32) -> Option<LineWhy> {
        let send = self.sends.get(&id)?;
        let line = send.line.as_ref()?;
        if let Some((_, why)) = send.blocked(&self.world) {
            return Some(LineWhy::AllOfThem(why));
        }
        match send.state.fine {
            SendFine::Sending => None,
            SendFine::Failed => Some(LineWhy::It(entry!(
                Error,
                Stream,
                "it cannot be sent: {}",
                line.failed
            ))),
            _ if !line.looked && line.deaf => Some(LineWhy::It(
                "it cannot be told whether somebody else sends to its address: nothing listens there"
                    .into(),
            )),
            // At a start that holds for all of them.
            _ => Some(LineWhy::AllOfThem(OPENING.into())),
        }
    }

    /// Opens a send again as it is, on the same session and group (a controller set it again
    /// with nothing changed); one waiting to retry, at once. Nothing when something stops it.
    pub fn open_again(&mut self, now_ms: u64, id: u32) -> Vec<SendAction> {
        let mut acts = Vec::new();
        if let Some(send) = self.sends.get_mut(&id) {
            if send.blocked(&self.world).is_none() {
                send.close(&mut acts, Close::LeaveAnnounced);
                send.failing = None;
                evaluate(send, &self.world, now_ms, &mut acts);
            }
        }
        self.finish(acts)
    }

    /// S7: a removed send is withdrawn and forgotten.
    pub fn remove(&mut self, _now_ms: u64, id: u32) -> Vec<SendAction> {
        let mut acts = Vec::new();
        match self.sends.remove(&id) {
            Some(mut send) => send.close(&mut acts, Close::Withdraw),
            None => return acts,
        }
        self.finish(acts)
    }

    /// S2: the send interface's link.
    pub fn link(&mut self, now_ms: u64, kind: LinkKind) -> Vec<SendAction> {
        self.world.link = kind;
        self.evaluate_all(now_ms, Vec::new())
    }

    /// S3: what the clock service says of PTP.
    pub fn clock(&mut self, now_ms: u64, ptp: PtpState) -> Vec<SendAction> {
        if self.world.ptp != ptp {
            self.slew_said = false;
        }
        self.world.ptp = ptp;
        let mut acts = Vec::new();
        for send in self.sends.values_mut() {
            evaluate(send, &self.world, now_ms, &mut acts);
            // An open send whose open spec is unchanged learns who serves the clock here.
            if let Some(spec) = send.open.as_ref().map(|o| o.spec.clone()) {
                send.set_clock_flags(&spec, &self.world);
            }
        }
        self.finish(acts)
    }

    /// S3: the time sends are timed by changed.
    pub fn clock_changed(&mut self, now_ms: u64, how: ClockChange) -> Vec<SendAction> {
        let mut acts = Vec::new();
        let slew_said = self.slew_said;
        for send in self.sends.values_mut() {
            let Some(o) = send.open.as_mut() else {
                continue;
            };
            if o.spec.clock == SendClock::Own {
                continue;
            }
            match how {
                // Once per take-over (until the clock service says something new), so a
                // stream of slews does not fill the history.
                ClockChange::Slewed if slew_said => {}
                ClockChange::Slewed => {
                    self.slew_said = true;
                    send.say("the PTP clock changed and is followed gently: the send carries on")
                }
                ClockChange::Stepped => {
                    o.flat_since = None;
                    o.seen_ms = now_ms;
                    acts.push(SendAction::Resync { id: send.stream.id });
                    send.say("the PTP clock stepped: resynchronising");
                }
            }
        }
        self.finish(acts)
    }

    /// S5: the input device's inputs; None = no input device.
    pub fn source(&mut self, now_ms: u64, channels: Option<usize>) -> Vec<SendAction> {
        self.world.source = channels;
        self.evaluate_all(now_ms, Vec::new())
    }

    /// S6: what the runner observed of an open send.
    pub fn report(&mut self, now_ms: u64, id: u32, report: SendReport) -> Vec<SendAction> {
        let mut acts = Vec::new();
        let Some(send) = self.sends.get_mut(&id) else {
            return acts;
        };
        // S6: only a report about the open now held counts; one from an earlier open is late.
        let Some(o) = send
            .open
            .as_mut()
            .filter(|o| o.spec.generation == report.generation)
        else {
            return acts;
        };
        send.state.counters = [
            report.sent,
            report.failed,
            report.resyncs,
            report.source_gaps,
        ];
        send.state.sdp = report.sdp;
        let died = match report.died {
            Some(why) => Some(Line::from(why)),
            None if !report.open => Some("the runner holds no open path for it".into()),
            None => None,
        };
        if let Some(why) = died {
            send.fail(&mut acts, now_ms, why);
            return self.finish(acts);
        }
        let rose = report.sent > o.sent;
        let failing = report.failed > o.failed;
        o.sent = report.sent;
        o.failed = report.failed;
        let stalled = if rose {
            o.flat_since = None;
            false
        } else {
            // The first report with no rise starts the count; a later one ends it when it is
            // STALL_MS on.
            let from = *o.flat_since.get_or_insert(now_ms);
            now_ms.saturating_sub(from) >= STALL_MS
        };
        o.seen_ms = now_ms;
        if let Some(l) = &mut send.line {
            l.lateness.told(now_ms, report.sent, report.late);
        }
        if failing {
            send.set_flag(
                |f| &mut f.packets_failing,
                true,
                "packets are failing to leave",
            );
        } else if rose {
            send.set_flag(|f| &mut f.packets_failing, false, "packets leave again");
        }
        if rose {
            let s = &send.stream;
            let line = entry!(Info, Stream, "sending to {}:{}", s.group, s.port);
            match send.state.fine {
                SendFine::Opening => send.set_fine(SendFine::Sending, line),
                SendFine::Failed => {
                    send.failing = None;
                    send.set_fine(SendFine::Sending, "sending again");
                }
                _ => {}
            }
        }
        if stalled {
            send.fail(
                &mut acts,
                now_ms,
                entry!(Error, Stream, "no packet left for {} s", STALL_MS / 1000),
            );
        }
        self.finish(acts)
    }

    /// S4: an announcement of one stream seen, or seen again; it replaces what is held under
    /// its key.
    pub fn announced(&mut self, now_ms: u64, a: Announced) -> Vec<SendAction> {
        let key = a.key.clone();
        self.announced_streams(now_ms, &key, vec![a])
    }

    /// S4: every stream of one announcement, all under `key`; they replace whatever was held
    /// under it, so a clash is seen on any of its streams, and a stream dropped from a new
    /// version of it is let go.
    pub fn announced_streams(
        &mut self,
        now_ms: u64,
        key: &str,
        streams: Vec<Announced>,
    ) -> Vec<SendAction> {
        let streams: Vec<Announced> = streams.into_iter().filter(|a| a.key == key).collect();
        let most = self.world.most_announced;
        let list = &mut self.world.announced;
        let held: Vec<&Announced> = list.iter().filter(|x| x.key == key).collect();
        if held.len() == streams.len() && held.iter().zip(&streams).all(|(x, a)| *x == a) {
            return Vec::new();
        }
        let addresses: Vec<(Ipv4Addr, u16)> = self
            .sends
            .values()
            .map(|s| (s.stream.group, s.stream.port))
            .collect();
        let at_a_send = |x: &Announced| addresses.contains(&(x.group, x.port));
        list.retain(|x| x.key != key);
        for a in streams {
            if list.len() < most {
                list.push(a);
                continue;
            }
            // Full: one at a send's address takes the place of the oldest at no send's
            // address, so a real conflict is never missed for the bound; others are not held.
            if at_a_send(&a) {
                if let Some(i) = list.iter().position(|x| !at_a_send(x)) {
                    list.remove(i);
                    list.push(a);
                }
            }
        }
        self.evaluate_all(now_ms, Vec::new())
    }

    /// S4: the announcement under this key was withdrawn or timed out.
    pub fn withdrawn(&mut self, now_ms: u64, key: &str) -> Vec<SendAction> {
        let before = self.world.announced.len();
        self.world.announced.retain(|a| a.key != key);
        if self.world.announced.len() == before {
            return Vec::new();
        }
        self.evaluate_all(now_ms, Vec::new())
    }

    /// S6: the engine holds this send's open back (the clock service has no lock for a moment
    /// and Paradiso would refuse it), and says so at each pass: its wait is not a stall. The
    /// stall is counted from the last time said. It does nothing for a send with no open.
    pub fn open_waits(&mut self, now_ms: u64, id: u32) {
        if let Some(o) = self.sends.get_mut(&id).and_then(|s| s.open.as_mut()) {
            o.flat_since = None;
            o.seen_ms = now_ms;
        }
    }

    /// S6: retries. A stall is judged only from reports (see `report`), never from the time
    /// that passed without one.
    pub fn tick(&mut self, now_ms: u64) -> Vec<SendAction> {
        let mut acts = Vec::new();
        for send in self.sends.values_mut() {
            let unheard = send
                .open
                .as_ref()
                .is_some_and(|o| now_ms.saturating_sub(o.seen_ms) >= NO_REPORT_MS);
            if unheard {
                send.fail(
                    &mut acts,
                    now_ms,
                    entry!(
                        Error,
                        Stream,
                        "no report from the send for {} s",
                        NO_REPORT_MS / 1000
                    ),
                );
            }
            if let Some(l) = send.line.as_mut() {
                l.age(now_ms);
            }
            if send.failing.is_some() || (send.line.is_some() && send.open.is_none()) {
                evaluate(send, &self.world, now_ms, &mut acts);
            }
        }
        self.finish(acts)
    }

    /// What multicast sends are timed by where the network allows it.
    pub fn clock_rule(&self) -> SendClock {
        self.world.rules.clock
    }

    pub fn state(&self, id: u32) -> Option<&SendState> {
        self.sends.get(&id).map(|s| &s.state)
    }

    /// S4: the groups of the announcements held, of every origin (this engine's own too), for
    /// picking a group no announced stream uses.
    pub fn announced_groups(&self) -> BTreeSet<Ipv4Addr> {
        self.world.announced.iter().map(|a| a.group).collect()
    }

    /// S8.
    pub fn device_states(&self) -> &[DeviceState] {
        &self.device
    }

    fn evaluate_all(&mut self, now_ms: u64, mut acts: Vec<SendAction>) -> Vec<SendAction> {
        for send in self.sends.values_mut() {
            evaluate(send, &self.world, now_ms, &mut acts);
        }
        self.finish(acts)
    }

    /// S8: the device states as they are now.
    fn device_now(&self) -> Vec<DeviceState> {
        let on = |s: &Send| s.stream.enabled && !s.held;
        let enabled = self.sends.values().any(|s| on(s) && s.line.is_none());
        // A send to a unicast address needs no wired network (S2).
        let needs_wired = self.sends.values().any(|s| on(s) && !s.stream.is_unicast());
        let w = &self.world;
        let mut states = Vec::new();
        if needs_wired && !w.wired() && w.link != LinkKind::Absent && !w.rules.allow_wifi {
            states.push(DeviceState::NeedsWiredNetwork);
        }
        if enabled && w.source.is_none() {
            states.push(DeviceState::NoInputDevice);
        }
        states
    }

    /// S9 and S8: one Changed and one Say for each send whose state shown changed, a Say alone
    /// for one with something to say; one Device and one engine line when the device changed.
    fn finish(&mut self, mut acts: Vec<SendAction>) -> Vec<SendAction> {
        for send in self.sends.values_mut() {
            let now = (send.state.fine, send.state.flags);
            if send.shown != Some(now) {
                send.shown = Some(now);
                acts.push(SendAction::Changed {
                    id: send.stream.id,
                    state: send.state.clone(),
                });
            }
            if !send.lines.is_empty() {
                acts.push(SendAction::Say {
                    id: send.stream.id,
                    line: Line::joined(std::mem::take(&mut send.lines)),
                });
            }
        }
        let device = self.device_now();
        if device != self.device {
            let mut lines: Vec<Line> = Vec::new();
            for (state, on, off) in [
                (
                    DeviceState::NeedsWiredNetwork,
                    "the device needs a wired network to send",
                    "the device has a wired network, or no send needs one",
                ),
                (
                    DeviceState::NoInputDevice,
                    "the device has no input device to send from",
                    "the device has an input device, or no send needs one",
                ),
            ] {
                match (self.device.contains(&state), device.contains(&state)) {
                    (false, true) => lines.push(Line::from(on).at(Level::Warn)),
                    (true, false) => lines.push(off.into()),
                    _ => {}
                }
            }
            self.device = device.clone();
            acts.push(SendAction::Device { states: device });
            acts.push(SendAction::Say {
                id: 0,
                line: Line::joined(lines).of(Area::Sound),
            });
        }
        acts
    }
}

#[cfg(test)]
mod tests;
