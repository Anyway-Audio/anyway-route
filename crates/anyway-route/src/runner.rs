// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The audio side of the engine: one receiving session per subscription, the PTP services they
//! are timed by, and their feeds on the one sound device. It does what it is told (Join, Leave)
//! and says what it sees (reports); it never decides to join again by itself.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyway_route_core::control::host::ENGINE_PRIORITY1;
use anyway_route_core::dropouts::Sample;
use anyway_route_core::patch::ClockPin;
use anyway_route_core::resolve::{
    self, Action, Heard, Look, PathState, Report, SecondPath, StreamClockWhy, Window, LISTEN_MS,
    LOOK_EVERY_MS,
};
use anyway_stream::clock::{ClockSource, MediaClock};
use anyway_stream::follower::LockState;
use anyway_stream::link::Membership;
use anyway_stream::net;
#[cfg(not(test))]
use anyway_stream::net::local_now_ns;
use anyway_stream::ordinary_clock::{AllowedGrandmasters, NotServing, Role};
use anyway_stream::playout::Playout;
use anyway_stream::playout::{LinkOffset, MAX_OFFSET_MS};
use anyway_stream::proto::ptp::ClockIdentity;
use anyway_stream::proto::sdp::{RefClock, StreamInfo};
use anyway_stream::ptp_service::{PtpConfig, PtpService};
use anyway_stream::ptp_unicast::UnicastConfig;
use anyway_stream::receive_session::{
    choose_timing, play_allowance_ms, Health, Leg, LegState, ReceiveClock, ReceiveOptions,
    ReceiveSession, RedundancyOptions, StreamDescription, Timing, Why, STREAM_ALLOWANCE_MS,
};
use anyway_stream::receiver::ReceiveCounts;
use anyway_stream::resample::TAPS;
use anyway_stream::ring::{ChannelSet, RingReader};
use anyway_stream_audio::mixer::MAX_FEEDS;
use anyway_stream_audio::{AddError, FeedConfig, FeedId, FeedStart, PlayerStats};

use crate::levels::{LevelHub, Points, ReceivePoint};
use crate::outputs::Outputs;
use crate::sink::Sink;

mod delay;
#[cfg(test)]
mod judge;
#[cfg(test)]
mod judge2;
mod lines;
mod local;
mod play;
use crate::hear::HearOffer;
use delay::Delay;
pub use lines::channel_set;
use local::{Local, Session};
use play::{Driven, Hush, Output, Play, Tone};

/// Whether the engine may run PTP at all. A runner option, set before the engine starts.
///
/// `Auto` (the default; only in a build with the feature `ptp`, on by default) is the engine as
/// it always was: a stream that names a PTP clock (or traceable time) starts a clock in its
/// domain, and is timed by it once it is locked, by the stream's own packets until then and when
/// it is not; a send timed by PTP serves its domain when no other leader is heard.
///
/// `Never` is for a phone, or a test on a network whose clocks must not be touched: no PTP clock
/// is ever started, so no PTP socket is opened and no packet is sent to UDP 319 or 320. Every
/// join starts at once timed by the stream's own packets (as `stream_clock` asks), with no wait
/// for a lock and no line about PTP; a stream that names PTP is received like any other. A send
/// timed by PTP cannot open (there is no clock to time it by): give the engine
/// `SendClock::Own`. In a build without the feature `ptp` it is the only policy, and the code
/// that starts a PTP clock is not compiled in.
///
/// Non-exhaustive: which variants there are depends on the features (cargo unifies features
/// across a build, so a crate that matches on `PtpPolicy` must not assume `Auto` is absent, nor
/// that it is there), and others may come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PtpPolicy {
    /// PTP where a stream or a send names it, with packet-timed fallback.
    #[cfg(feature = "ptp")]
    #[default]
    Auto,
    /// No PTP: packet-timed only.
    #[cfg_attr(not(feature = "ptp"), default)]
    Never,
}

/// Why no PTP clock is given under [`PtpPolicy::Never`].
pub const PTP_NEVER: &str = "PTP is off on this engine (PtpPolicy::Never)";

/// How a domain's clock is started: following only (`None`), or serving in a clock role.
pub fn ptp_config(domain: u8, role: Option<ClockPin>) -> PtpConfig {
    match role {
        None => PtpConfig::follow(domain),
        Some(pin) => match pin.priority1() {
            None => PtpConfig::serve_by_quality(domain),
            Some(priority1) => PtpConfig::prefer(domain, priority1),
        },
    }
}

/// A trusted-leader list as Anyway Stream's allow-list: the clocks of `list`, each once, cut to
/// the 64 an allow-list holds (the core keeps no more).
fn allow_list(list: &[ClockIdentity]) -> AllowedGrandmasters {
    let mut kept: Vec<ClockIdentity> = Vec::new();
    for id in list {
        if !kept.contains(id)
            && kept.len() < anyway_stream::ordinary_clock::MAX_ALLOWED_GRANDMASTERS
        {
            kept.push(*id);
        }
    }
    // Never refused at that length; were it, the longest list taken (the empty one always is).
    let mut n = kept.len();
    loop {
        if let Ok(list) = AllowedGrandmasters::new(&kept[..n]) {
            return list;
        }
        n = n.saturating_sub(1);
    }
}

/// Changes a running clock's priority1 and announces it at once, without starting it again:
/// Anyway Stream's `PtpService::set_priority1` (Anyway-Audio/anyway-stream#110). Err says why
/// it was not taken.
pub type SetPriority1 = Box<dyn Fn(&PtpService, u8) -> Result<(), String> + Send>;

/// How this build changes a running clock's priority1: Anyway Stream's `PtpService::set_priority1`
/// (0.1.0-beta.5, #110). A pinned clock starts automatic, follows the clock serving until it is
/// locked (or serves, if it hears no one), and only then takes its role (see
/// `Runner::take_roles`), so a returning primary takes the lead carrying the time it follows and
/// nothing on the network steps. None (as in builds on Stream 0.1.0-beta.4 and before) would start
/// a pinned clock pinned, and take a role changed while the clock is held only when it is next
/// started; the runner keeps that path for tests.
pub fn stream_set_priority1() -> Option<SetPriority1> {
    Some(Box::new(|service, priority1| {
        service.set_priority1(priority1).map_err(not_serving_words)
    }))
}

/// Why Anyway Stream refused to change a clock's priority1, in words for the history.
fn not_serving_words(why: NotServing) -> String {
    match why {
        NotServing::FollowOnly => "it is started to follow only".into(),
        NotServing::Wireless => "it is on Wi-Fi, where a clock only follows".into(),
        NotServing::UnknownLink => {
            "the kind of link it is on is not known, so it only follows".into()
        }
        NotServing::IdentityClash => "another clock on the network has its identity".into(),
        NotServing::HeardBetterClock => "a better clock was heard".into(),
        // A reason a later Anyway Stream adds.
        other => format!("{other:?}"),
    }
}

/// Whether a clock running at `priority1` may take `target` now. Lowering it (a larger number:
/// unpinned, or primary to backup) is taken at once: the clock it now ranks behind takes over
/// carrying the time on. Raising it is taken only once the clock serves (it heard no better
/// clock) or follows locked: it then takes the lead carrying the time it follows, so nothing on
/// the network steps. Listening, or following not yet locked, it waits: the owner's ruling on a
/// returning primary (F45: "once locked", no timer).
pub fn may_take_role(priority1: u8, target: u8, role: Role, locked: bool) -> bool {
    target >= priority1
        || match role {
            Role::Leader => true,
            Role::Follower => locked,
            // Listening, or a role a later Anyway Stream adds: wait.
            _ => false,
        }
}

/// Whether a clock that follows in this state is locked for [`may_take_role`]: only
/// [`LockState::Locked`]. One [`LockState::Unsure`] of its time (up to 1 ms off, Anyway Stream
/// says) has a time to give, but taking the lead with it could step the network.
pub fn locked_to_lead(state: LockState) -> bool {
    state == LockState::Locked
}

/// A domain's running clock.
struct Clock {
    service: Arc<PtpService>,
    /// The role it was started in: None when it follows only.
    started: Option<ClockPin>,
    /// The role it announces now: `started`, or the one `take_roles` gave it since.
    taken: Option<ClockPin>,
    /// What `take_roles` last said of it, not said again.
    said: Option<String>,
}

/// Starts a PTP clock on an interface: `PtpService::start_with`, except in tests.
#[cfg(feature = "ptp")]
pub type PtpStart = Box<dyn Fn(Ipv4Addr, PtpConfig) -> std::io::Result<PtpService> + Send>;

/// Opens the sound device; called at start and again while it is missing.
pub type SinkOpener = Box<dyn FnMut() -> Result<Box<dyn Sink>, String> + Send>;

/// The longest stop_all waits for the feeds to fade out and be retired before their sessions stop.
const FADE_WAIT: Duration = Duration::from_millis(250);

/// Numbers each session and feed started, so that a sample says whose counts it carries.
static STARTED: AtomicU64 = AtomicU64::new(1);

/// For tests: the time of the judge whose world this thread runs in, if any.
#[cfg(test)]
fn local_now_ns() -> i64 {
    judge::now_ns().unwrap_or_else(net::local_now_ns)
}

fn next_number() -> u64 {
    STARTED.fetch_add(1, Ordering::Relaxed)
}

/// A join that is to replace a session that plays, and could not be opened.
struct Waiting {
    action: Action,
    why: String,
    /// When it is tried again (Paradiso's local clock), and how long the wait was.
    at_ns: i64,
    wait_ns: i64,
}

/// How many outputs a block has: outputs 1 to 256 of the patch are the engine's card, the next
/// 256 those of another sound device, and so on. A map is one entry an output, all blocks in one.
pub const BLOCK_OUTPUTS: usize = anyway_route_core::patch::BLOCK_OUTPUTS as usize;

/// The sound devices played on, by block: 0 is the engine's card. Then whether the engine offers
/// others than that ([`Runner::set_card`]): if so, a device that is away, the engine's card too,
/// is only silent (and since when each of those is there). What is routed to it stays joined and keeps its memory, so that nothing takes
/// that meanwhile, and it sounds as soon as the device is back.
#[derive(Default)]
struct Cards(
    BTreeMap<usize, Box<dyn Sink>>,
    bool,
    BTreeMap<usize, i64>,
    /// By the patch's outputs, whole blocks: what is heard on each, and who is to play it.
    Vec<Output>,
    /// By block: outputs that are switched off, and heard, as the mixer has no room.
    BTreeMap<usize, Off>,
);

/// Outputs of a device that are switched off and heard yet: what is heard there is on others too, and the
/// mixer has no place for each feed that would go on without them.
#[derive(Default)]
struct Off {
    /// Since when; None: there are none, or they are about to be silent.
    since_ns: Option<i64>,
    hush: Option<Hush>,
}

/// How long a device of [`Runner::set_card`] has to find its time once it is there: what its player
/// skips and lacks meanwhile is its start, not a stream with dropouts (which is shown for a
/// minute).
const STARTS_NS: i64 = 3_000_000_000;

/// What the player of a feed has counted that is told of nothing: while nobody heard it, and while its
/// device started.
#[derive(Clone, Copy, Default)]
struct Start {
    gaps: u64,
    resyncs: u64,
    underrun_frames: u64,
}

impl Cards {
    /// Every feed on the device of `block` is to go: that of silence too.
    fn end_hush(&mut self, block: usize) {
        let hush = self.4.remove(&block).and_then(|off| off.hush);
        if let (Some(hush), Some((sink, table))) = (hush, self.both(block)) {
            hush.end(sink, table);
        }
    }

    fn get(&self, block: usize) -> Option<&dyn Sink> {
        self.0.get(&block).map(|s| &**s as &dyn Sink)
    }

    /// A device, and its outputs.
    fn both(&mut self, block: usize) -> Option<(&mut (dyn Sink + 'static), &mut [Output])> {
        let sink = self.0.get_mut(&block)?;
        let (from, to) = (block * BLOCK_OUTPUTS, (block + 1) * BLOCK_OUTPUTS);
        if self.3.len() < to {
            self.3.resize(to, Output::default());
        }
        Some((&mut **sink, &mut self.3[from..to]))
    }

    /// Whether what `map` plays can be played, now or as soon as its device is there.
    fn can_play(&self, map: &[Option<u16>]) -> bool {
        self.0.contains_key(&0) || self.1 || plays_elsewhere(map)
    }
}

/// The outputs of `block` in a map.
fn part(map: &[Option<u16>], block: usize) -> &[Option<u16>] {
    let from = (block * BLOCK_OUTPUTS).min(map.len());
    &map[from..(from + BLOCK_OUTPUTS).min(map.len())]
}

/// Puts `new` in the place of `block`'s outputs.
fn set_part(map: &mut Vec<Option<u16>>, block: usize, new: &[Option<u16>]) {
    let from = block * BLOCK_OUTPUTS;
    if map.len() < from + new.len() {
        map.resize(from + new.len(), None);
    }
    let to = (from + BLOCK_OUTPUTS).min(map.len());
    for (n, entry) in map[from.min(to)..to].iter_mut().enumerate() {
        *entry = new.get(n).copied().flatten();
    }
}

/// Whether a map plays on another device than the engine's card.
fn plays_elsewhere(map: &[Option<u16>]) -> bool {
    map.get(BLOCK_OUTPUTS..).is_some_and(plays)
}

/// One subscription's join.
struct Held {
    stream: StreamInfo,
    /// The second path's stream, received with the first as one (SMPTE ST 2022-7).
    second: Option<StreamInfo>,
    /// The sender each path's packets are taken from, as the resolver says (its rule 21). None:
    /// the path is closed, or, a unicast one, takes any.
    from: [Option<Ipv4Addr>; 2],
    /// On two unicast paths: who sends there though the stream's own senders are silent, and those: for as
    /// long as they are, nobody else is let in, by a session made anew either (the resolver's rule 28).
    not_its: Option<(Ipv4Addr, [Option<Ipv4Addr>; 2])>,
    /// No session yet: it says who sends, until the resolver says whom to take.
    listening: bool,
    /// Who sends is looked at now and then, though every path plays.
    watch: bool,
    /// Sessions replaced by another, with their numbers: they stay while a feed of theirs is left on any
    /// device, heard or not yet answered for.
    replaced: Vec<(u64, Session)>,
    /// The unicast ports that those are at ([`unicast_ports`]), or were: while any is left.
    old_ports: Vec<(Ipv4Addr, u16)>,
    /// Who sends to the paths.
    ear: Ear,
    /// Why the session runs on one path, when a second was asked for and both could not be
    /// taken; it is tried again on both at `retry_at_ns`.
    second_refused: Option<String>,
    /// The session runs on this path of two alone (0 or 1): the other could not be joined
    /// (`second_refused`), or is closed.
    alone: Option<usize>,
    /// When to try both paths again (Paradiso's local clock), and how long the wait was.
    retry_at_ns: Option<i64>,
    retry_wait_ns: i64,
    /// A join over this session that could not be opened: this one plays on, and it is tried again.
    waiting: Option<Waiting>,
    /// The newest map, by the patch's outputs: what each is asked to play.
    want: Vec<Option<u16>>,
    /// What plays: `want`, or as much of it as [`decide`] found room for; without a session,
    /// what of it played before and goes on first. Fitted to the device's channels when the
    /// feed is added.
    map: Vec<Option<u16>>,
    /// Its part on each sound device, by block.
    plays: BTreeMap<usize, Play>,
    /// While a session plays less than `want`, or did.
    waits: Option<Waits>,
    /// The PTP domain the stream names.
    domain: Option<u8>,
    stream_clock: bool,
    /// Held for a PTP lock until this local time; no session yet.
    wait_until_ns: Option<i64>,
    session: Option<Session>,
    /// One of this engine's own sends that this subscription is for, which it hears without the
    /// network (see [`crate::hear`]).
    hear: Option<HearOffer>,
    /// The join as it was asked for, to be made again where what is heard changes.
    join: Option<Action>,
    /// The session's number (see STARTED); 0 before the first.
    session_number: u64,
    /// How long the audio is that it has played, in ms; on several devices, where most of it was.
    played_ms: f64,
    /// When that was last looked at (Paradiso's local clock).
    counted_ns: Option<i64>,
    /// The delay a person chose, and what was said of it.
    delay: Delay,
    /// Why the session could not be started or played.
    failed: Option<String>,
    /// No room for its audio: tried again until there is.
    no_room: Option<NoRoom>,
    /// When the session started, and whether it gave its audio's memory back since, having
    /// had no packet for [`IDLE_NS`].
    started_ns: i64,
    idle: bool,
    /// The grandmaster last seen, to see it change.
    grandmaster: Option<ClockIdentity>,
    misread: Misread,
}

/// A stream heard on outputs that are to play something else, which is not there yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StillHeard {
    pub name: String,
    /// The origin its description gives.
    pub from: Ipv4Addr,
    /// The patch's outputs, from 0.
    pub outputs: Vec<usize>,
    /// It is what the outputs' subscription is to play, by another session, or another channel of it.
    pub own: bool,
}

pub struct Runner {
    interface: Ipv4Addr,
    /// The interface a second path is received on (None: `interface`).
    second_interface: Option<Ipv4Addr>,
    /// How long a session on one path of two waits before both are tried again, at first and
    /// at most (doubling between): SECOND_RETRY_MS.
    second_retry_ns: (i64, i64),
    cards: Cards,
    open_sink: SinkOpener,
    /// The count of outputs a virtual card was last made again for (see `reopen_device_for`).
    remade_for: Option<usize>,
    /// Why there is no sink.
    device_error: Option<String>,
    held: BTreeMap<u32, Held>,
    /// Where else each subscription listens, beside what it plays (`Action::Beside`).
    beside: BTreeMap<u32, (StreamInfo, Ear)>,
    /// What the joins just left played. A sender that moves is a Leave and a Join in one pass,
    /// and a sound device that goes away a Leave, with the Join once it is back: kept until the
    /// end of a pass with a device.
    left: BTreeMap<u32, Left>,
    /// Subscriptions that a person or a controller has just given another stream.
    chosen: BTreeSet<u32>,
    /// The delays people chose ([`Runner::set_delays`]).
    delays: BTreeMap<u32, u32>,
    /// The engine's own sends that may be heard without the network ([`Runner::set_hears`]).
    hears: Vec<HearOffer>,
    /// Who listens in the browser ([`Runner::set_listen`]): told of the sends with the hears.
    listen: Arc<crate::listen::Listen>,
    /// Joins that were left for that, or whose outputs were given to others: with nothing to play of
    /// their own, but for what is still heard of them until its successor is there.
    leaving: Vec<(u32, Held)>,
    /// One per domain, started by the first join or send that names it, with the role it
    /// serves in (None: it follows only). Kept while the runner lives, except one started in a
    /// role that no longer matches `serve` and `pin` and that nothing else holds (see
    /// keep_serving).
    ptp: BTreeMap<u8, Clock>,
    /// The domain whose clock may serve: the sends', while the engine has an enabled send
    /// timed by PTP or a pinned clock role. Every other domain follows only.
    serve: Option<u8>,
    /// The clock role the serving domain's clock is started in (see set_clock_pin).
    pin: ClockPin,
    /// False: no clock serves, whatever keep_serving says (`--no-serve`).
    may_serve: bool,
    /// The engine's PTP domain, for streams that name traceable time and no domain.
    domain: u8,
    /// Whether PTP may run at all (see set_ptp_policy).
    ptp_policy: PtpPolicy,
    /// The step guard given to every clock started (see set_ptp_max_step).
    ptp_max_step_ns: Option<i64>,
    /// PTP by address, for the clock of the engine's domain (see set_ptp_unicast).
    ptp_unicast: UnicastConfig,
    /// What of it a clock was started without, for the engine to say ([`Runner::take_ptp_note`]).
    ptp_note: Option<String>,
    /// The trusted-leader list given to every clock (see set_trusted_leaders); None: off.
    trusted: Option<Vec<ClockIdentity>>,
    #[cfg(feature = "ptp")]
    ptp_start: PtpStart,
    /// How a running clock's priority1 is changed (see stream_set_priority1): None, and a role
    /// is taken only when a clock starts.
    set_priority1: Option<SetPriority1>,
    /// Lines from `reports` for the engine to say; see take_notes.
    notes: Vec<(u32, String)>,
    /// Subscriptions said to wait for room: how often since, and when last (see `say_waits`).
    waits: BTreeMap<u32, (u32, i64)>,
    /// What the last `reports` counted; see take_samples.
    samples: Vec<(u32, Sample)>,
    /// Where the levels are said, when they are read (see set_level_hub).
    level_hub: Option<Arc<LevelHub>>,
    /// The computer's other sound outputs, until the engine takes them (see set_outputs).
    outputs: Option<Outputs>,
    /// What the Dante output blocks receive and hear.
    lines: lines::LineSide,
    /// A tone that a controller's Identify has sound on the card's outputs that nothing is routed to.
    tone: Option<Tone>,
}

/// The own send that a stream is, if it is one and has no second path.
fn pick_hear(offers: &[HearOffer], stream: &StreamInfo, two: bool) -> Option<HearOffer> {
    let is = |o: &&HearOffer| {
        (o.origin, o.session_id, &o.name) == (stream.origin, stream.session_id, &stream.name)
            && (o.rate, o.channels) == (stream.sample_rate, stream.channels)
    };
    offers.iter().find(is).filter(|_| !two).cloned()
}

/// The PTP domain a stream is timed in, if it names PTP; a stream that names traceable time
/// and no domain is timed in the engine's.
fn ptp_domain(stream: &StreamInfo, engines: u8) -> Option<u8> {
    match stream.ref_clock {
        RefClock::Ptp { domain, .. } => Some(domain),
        RefClock::PtpTraceable => Some(engines),
        _ => None,
    }
}

/// The interfaces a held join's paths come in on: the first path's, and the second's.
#[derive(Clone, Copy)]
struct Interfaces {
    first: Ipv4Addr,
    second: Ipv4Addr,
}

/// How long a session on one path of two waits before both are tried again: 5 s at first,
/// doubling to at most 60 s.
pub const SECOND_RETRY_MS: (u64, u64) = (5_000, 60_000);

/// Opens a session on both paths of a join that has two (SMPTE ST 2022-7, receiver class A).
fn open_both(
    interfaces: Interfaces,
    held: &Held,
    second: &StreamInfo,
    ptp: Option<Arc<PtpService>>,
    options: ReceiveOptions,
) -> std::io::Result<Session> {
    let leg = |interface, stream, only: Option<Ipv4Addr>| match only {
        Some(sender) => Leg::new(interface, stream).only_from(sender),
        None => Leg::new(interface, stream),
    };
    let legs = [
        leg(interfaces.first, &held.stream, held.takes(0)),
        leg(interfaces.second, second, held.takes(1)),
    ];
    ReceiveSession::start_redundant(
        &legs,
        ReceiveClock::Ptp(ptp),
        options,
        RedundancyOptions::default(),
        StreamDescription::of(&held.stream),
    )
    .map(Session::from)
}

/// Opens a session on one path, for packets from `only` alone when it is given.
fn open_one(
    interface: Ipv4Addr,
    stream: &StreamInfo,
    only: Option<Ipv4Addr>,
    ptp: Option<Arc<PtpService>>,
    options: ReceiveOptions,
) -> std::io::Result<Session> {
    match only {
        Some(sender) => ReceiveSession::start_from(interface, stream, ptp, options, sender),
        None => ReceiveSession::start(interface, stream, ptp, options),
    }
    .map(Session::from)
}

/// The most senders told apart on a path in one window, and the most packets read of one path in
/// one pass: two passes' worth of the densest stream (a packet each 0.125 ms).
const EAR_SENDERS: usize = 8;
const EAR_PACKETS: usize = 1_000;
const LISTEN_NS: i64 = LISTEN_MS as i64 * 1_000_000;
/// How long after its last packet a session counts as silent: who else sends is listened to.
const QUIET_NS: i64 = 1_000_000_000;

/// A packet's sender, with the packet's RTP header; None for one that is not RTP.
fn heard(from: Ipv4Addr, packet: &[u8]) -> Option<Heard> {
    let word = |at: usize| Some(u32::from_be_bytes(packet.get(at..at + 4)?.try_into().ok()?));
    (packet.first()? >> 6 == 2).then_some(())?;
    Some(Heard {
        from,
        packets: 1,
        ssrc: word(8)?,
        sequence: word(0)? as u16,
        timestamp: word(4)?,
    })
}

/// Counts a packet in a window's table, which when full drops who sent the fewest.
fn count(table: &mut Vec<Heard>, new: Heard) {
    if let Some(h) = table.iter_mut().find(|h| h.from == new.from) {
        *h = Heard {
            packets: h.packets.saturating_add(1),
            ..new
        };
        return;
    }
    if table.len() >= EAR_SENDERS {
        let fewest = (0..table.len()).min_by_key(|i| table[*i].packets);
        table.swap_remove(fewest.unwrap_or(0));
    }
    table.push(new);
}

/// Hears who sends to a join's multicast paths: a second socket on each group, since a session
/// does not say whom it hears. A unicast path is not heard: a second socket there would take the
/// session's packets.
#[derive(Default)]
struct Ear {
    /// Each with its membership, joined again when the cable is back (`anyway_stream::link`): a
    /// stream that went missing has no session, so this socket alone waits for it.
    sockets: [Option<(UdpSocket, Membership)>; 2],
    /// Each path's group and interface, with the membership of the last time it was open. All
    /// that hold a group leave it together when the cable is back, or the system has nothing to
    /// tell the switch; and a membership that begins only then (this one does, beside a session
    /// silent for a second) takes the cable for never away. `anyway-stream` 0.1.0-beta.17 and
    /// before; later ones see to it themselves.
    known: [Option<(Ipv4Addr, Ipv4Addr, Membership)>; 2],
    /// Why a path cannot be heard: its group cannot be joined on its interface.
    refused: [Option<String>; 2],
    table: [Vec<Heard>; 2],
    /// When the window ends and, while a session runs, when the next one starts (Paradiso's
    /// local clock).
    until_ns: i64,
    next_ns: i64,
    /// The last whole window.
    look: Look,
}

/// When in the second a stream is looked at, by its address: groups and ports one after the other
/// come far apart.
fn look_after_ns(stream: Option<&StreamInfo>) -> i64 {
    let place = stream.map_or(0, |s| {
        u64::from(u32::from(s.destination)) + u64::from(s.port)
    });
    (place * 617 % LOOK_EVERY_MS) as i64 * 1_000_000 + 1
}

impl Ear {
    fn open(&mut self, paths: [Option<(Ipv4Addr, &StreamInfo)>; 2], now_ns: i64) {
        self.until_ns = now_ns.saturating_add(LISTEN_NS);
        for (p, path) in paths.into_iter().enumerate() {
            let group = path.filter(|(_, s)| s.destination.is_multicast());
            let opened = group.map(|(interface, s)| {
                let socket = net::open_receiver(s.destination, s.port, interface, true)?;
                socket.set_nonblocking(true)?;
                let known = self.known[p].filter(|k| (k.0, k.1) == (s.destination, interface));
                let mut membership = match known {
                    Some((_, _, mut membership)) => {
                        // Of another socket: this one is joined by it afresh.
                        membership.change_sources(&socket, &[])?;
                        membership
                    }
                    None => Membership::joined(s.destination, interface),
                };
                // It is told of every packet: silent until the first.
                membership.heard(i64::MIN);
                self.known[p] = Some((s.destination, interface, membership));
                Ok::<_, std::io::Error>((socket, membership))
            });
            (self.sockets[p], self.refused[p]) = match opened {
                Some(Ok(socket)) => (Some(socket), None),
                Some(Err(e)) => (None, Some(e.to_string())),
                None => (None, None),
            };
        }
    }

    fn is_open(&self) -> bool {
        self.sockets.iter().any(Option::is_some)
    }

    fn close(&mut self) {
        for (socket, known) in self.sockets.iter_mut().zip(&mut self.known) {
            if let (Some((_, membership)), Some(known)) = (socket.take(), known) {
                known.2 = membership;
            }
        }
        self.table = Default::default();
    }

    /// Takes in what came; true when a window has ended.
    fn read(&mut self, now_ns: i64) -> bool {
        // A whole packet: Windows gives no sender for one longer than the buffer.
        let mut packet = [0u8; 2048];
        for (socket, table) in self.sockets.iter_mut().zip(&mut self.table) {
            let Some((socket, membership)) = socket else {
                continue;
            };
            membership.poll(socket, now_ns);
            for _ in 0..EAR_PACKETS {
                match socket.recv_from(&mut packet) {
                    Ok((length, SocketAddr::V4(from))) => {
                        membership.heard(now_ns);
                        if let Some(new) = heard(*from.ip(), &packet[..length]) {
                            count(table, new);
                        }
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        if now_ns < self.until_ns {
            return false;
        }
        self.until_ns = now_ns.saturating_add(LISTEN_NS);
        self.look = Look {
            number: self.look.number + 1,
            paths: std::mem::take(&mut self.table),
        };
        true
    }

    /// While a session plays and nobody else is listened to: opened once, for a pass, so that its
    /// memberships know the cable as it is now (see `known`).
    fn learn(&mut self, paths: [Option<(Ipv4Addr, &StreamInfo)>; 2], now_ns: i64) {
        if self.is_open() {
            self.read(now_ns);
            self.close();
        } else if self.known.iter().all(Option::is_none)
            && paths
                .iter()
                .flatten()
                .any(|(_, s)| s.destination.is_multicast())
        {
            self.look(paths, false, now_ns);
        }
    }

    /// While a session runs: goes on with the window under way, or starts one that is due.
    /// `always`: one after the other.
    fn look(&mut self, paths: [Option<(Ipv4Addr, &StreamInfo)>; 2], always: bool, now_ns: i64) {
        if self.is_open() {
            if self.read(now_ns) && !always {
                self.close();
            }
        } else if !always && self.next_ns == 0 {
            // The looks at many streams are spread over the second: each one joins its group, and
            // 64 in one pass held that up for 47 ms.
            self.next_ns = now_ns.saturating_add(look_after_ns(paths[0].map(|(_, s)| s)));
        } else if always || now_ns >= self.next_ns {
            self.next_ns = now_ns.saturating_add(LOOK_EVERY_MS as i64 * 1_000_000);
            self.open(paths, now_ns);
        }
    }
}

impl Held {
    /// Opens the paths' groups to say who sends there. An error when none can be.
    fn listen(&mut self, interfaces: Interfaces, now_ns: i64) -> Result<(), String> {
        let second = self.second.as_ref().map(|s| (interfaces.second, s));
        let paths = [Some((interfaces.first, &self.stream)), second];
        self.ear.open(paths, now_ns);
        self.listening = true;
        if self.ear.is_open() {
            return Ok(());
        }
        let why = self.ear.refused.iter().flatten().next();
        let why = format!(
            "the stream could not be joined: {}",
            why.map_or("it is not multicast", String::as_str)
        );
        self.failed = Some(why.clone());
        Err(why)
    }

    /// While it plays, who sends is looked at only where that can change what it plays.
    fn look(&mut self, interfaces: Interfaces, now_ns: i64) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let down = |leg| !matches!(session.leg_state(leg), Some(LegState::Active));
        let closed = self.alone.is_some() && self.second_refused.is_none();
        let legs = session.leg_count() > 1 && (down(0) || down(1));
        let silent = session
            .last_packet_ns()
            .is_none_or(|t| now_ns.saturating_sub(t) >= QUIET_NS);
        let second = self.second.as_ref().map(|s| (interfaces.second, s));
        let paths = [Some((interfaces.first, &self.stream)), second];
        if self.watch || closed || legs || silent {
            self.ear.look(paths, silent, now_ns);
        } else {
            self.ear.learn(paths, now_ns);
        }
    }
}

/// Whether a second path can be played in place of the first by the first's player.
fn plays_as(second: &StreamInfo, first: &StreamInfo) -> bool {
    (second.encoding, second.sample_rate, second.channels)
        == (first.encoding, first.sample_rate, first.channels)
}

/// Starts a held join's session and adds its feed. Errors are kept in `held.failed` as well. A
/// join with a second path is received on both paths as one stream; when Paradiso refuses the
/// two (they differ in format, or share an address, or an interface cannot be used), it is
/// received on the first alone, or, when the first cannot be joined, on the second alone; why
/// is kept, and both are tried again after a wait (see `retry_both`).
fn start(
    interfaces: Interfaces,
    cards: &mut Cards,
    ptp: Option<Arc<PtpService>>,
    held: &mut Held,
    now_ns: i64,
    retry_ns: (i64, i64),
) -> Result<(), String> {
    held.wait_until_ns = None;
    if held.listening {
        return held.listen(interfaces, now_ns);
    }
    held.second_refused = None;
    held.retry_at_ns = None;
    let no_room = held.no_room.take();
    let mut session: Option<Session> = None;
    // What played and goes on comes first, and the rest once the others of this pass have
    // started: else the first would take the room of what the next one played. One that takes
    // the place of a session that plays on beside it takes no room from any: all or that.
    let back = held.map.clone();
    let over = !held.replaced.is_empty();
    let ask = if plays(&back) && !over {
        &back
    } else {
        &held.want
    }
    .clone();
    // The memory it has just given up is back once its feed has faded: until then not in part.
    let in_part = no_room.is_some_and(|n| now_ns.saturating_sub(n.since_ns) >= NO_ROOM_SAID_NS);
    let started = decide(&back, &ask, in_part, |map, beside| {
        if beside {
            // Nothing plays beside it yet.
            return Ok(false);
        }
        if !plays(map) {
            // Which needs no session.
            return Ok(true);
        }
        let used = used_channels(map, ChannelSet::NONE);
        if let Some(session) = &session {
            return room(session.use_channels(used));
        }
        room(open(interfaces, held, ptp.clone(), used, now_ns, retry_ns).map(|s| session = Some(s)))
    });
    match started {
        Ok(map) if session.is_some() => {
            held.session = session;
            held.session_number = next_number();
            (held.started_ns, held.idle) = (now_ns, false);
            held.map = map;
            if held.map == held.want {
                held.waits = None;
            } else {
                let waits = held.waits.get_or_insert(Waits {
                    since_ns: now_ns,
                    again_ns: now_ns,
                    said: false,
                    said_long: false,
                });
                waits.again_ns = now_ns;
            }
            drive_all(cards, held, &BTreeSet::new(), true, now_ns)
        }
        Ok(_) => {
            held.retry_at_ns = None;
            held.no_room = Some(NoRoom::again(no_room, now_ns));
            Ok(())
        }
        Err(e) => {
            held.retry_at_ns = None;
            let why = format!("the stream could not be joined: {e}");
            held.failed = Some(why.clone());
            Err(why)
        }
    }
}

/// Whether there was memory for audio; any other error stays one.
fn room(asked: std::io::Result<()>) -> std::io::Result<bool> {
    match asked {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::OutOfMemory => Ok(false),
        Err(e) => Err(e),
    }
}

/// Opens a held join's session with the memory for the channels in `used`.
fn open(
    interfaces: Interfaces,
    held: &mut Held,
    ptp: Option<Arc<PtpService>>,
    used: ChannelSet,
    now_ns: i64,
    retry_ns: (i64, i64),
) -> std::io::Result<Session> {
    (held.second_refused, held.retry_at_ns) = (None, None);
    // One of the engine's own sends is not received: its thread hands over what it fills.
    if let (Some(offer), None) = (&held.hear, &held.second) {
        return Local::join(offer).map(Session::Local);
    }
    // A path with no sender is closed. A second that cannot be one stream with the first is
    // tried all the same, for that one's sender: Paradiso says why not.
    let closed = |p: usize, s: &StreamInfo| held.from[p].is_none() && s.destination.is_multicast();
    let same_packets = |s: &StreamInfo| s.frames_per_packet == held.stream.frames_per_packet;
    held.alone = match &held.second {
        Some(_) if closed(0, &held.stream) => Some(1),
        Some(s) if closed(1, s) && !(plays_as(s, &held.stream) && same_packets(s)) => {
            held.from[1] = held.from[0];
            None
        }
        Some(s) if closed(1, s) => Some(0),
        _ => None,
    };
    // `ReceiveOptions` is `#[non_exhaustive]`: start from its default and set what is asked.
    let mut options = ReceiveOptions::default();
    options.stream_clock = held.stream_clock;
    options.used = used;
    let first = interfaces.first;
    let Some(second) = held.second.clone() else {
        return open_one(first, &held.stream, held.takes(0), ptp, options);
    };
    match held.alone {
        Some(1) if !plays_as(&second, &held.stream) => {
            return Err(std::io::Error::other(
                "its second path is not like its first",
            ));
        }
        Some(1) => return open_one(interfaces.second, &second, held.takes(1), ptp, options),
        Some(_) => return open_one(first, &held.stream, held.takes(0), ptp, options),
        None => {}
    }
    let both = match open_both(interfaces, held, &second, ptp.clone(), options) {
        Ok(session) => return Ok(session),
        Err(both) => both,
    };
    held.second_refused = Some(both.to_string());
    held.retry_wait_ns = retry_ns.0;
    held.retry_at_ns = Some(now_ns.saturating_add(retry_ns.0));
    match open_one(first, &held.stream, held.takes(0), ptp.clone(), options) {
        Ok(session) => {
            held.alone = Some(0);
            Ok(session)
        }
        Err(first) if plays_as(&second, &held.stream) => {
            let alone = open_one(interfaces.second, &second, held.takes(1), ptp, options);
            held.alone = alone.is_ok().then_some(1);
            alone.map_err(|_| first)
        }
        Err(first) => Err(first),
    }
}

/// A join with no room for its audio (`ring::set_buffer_limit`). The audio of a session that was
/// just left is given back only once its feed has faded, so a stream joined again with every
/// byte taken finds no room for a moment: it is tried again at once and not told as held until
/// [`NO_ROOM_SAID_NS`] have passed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NoRoom {
    since_ns: i64,
    again_ns: i64,
}

/// How long a join finds no room before that is reported.
const NO_ROOM_SAID_NS: i64 = 1_000_000_000;

/// How long until the next try, when there has been no room for `waited`: soon at first, since
/// memory just given up is back once a feed has faded.
fn wait_ns(waited: i64) -> i64 {
    if waited < NO_ROOM_SAID_NS {
        50_000_000
    } else {
        NO_ROOM_SAID_NS
    }
}

impl NoRoom {
    fn again(before: Option<NoRoom>, now_ns: i64) -> NoRoom {
        let since_ns = before.map_or(now_ns, |b| b.since_ns);
        let wait = wait_ns(now_ns.saturating_sub(since_ns));
        NoRoom {
            since_ns,
            again_ns: now_ns.saturating_add(wait),
        }
    }
}

/// Said where a stream of two paths has the memory for one session only: the one on both would
/// have to begin beside the one that plays.
const ONE_PATH_NO_MEMORY: &str = "one path only: no memory for the second";

/// Why a session is not opened in the place of one that plays, which would go on beside it until
/// the new one sounds.
const NO_MEMORY_BESIDE: &str = "no memory for it beside what plays";

/// The part of a map that waits for room.
#[derive(Clone, Copy)]
struct Waits {
    since_ns: i64,
    again_ns: i64,
    /// That it waits has been said, and that it still does.
    said: bool,
    said_long: bool,
}

/// What a join that was left played, and of which stream.
struct Left {
    stream: String,
    map: Vec<Option<u16>>,
    waits: Option<Waits>,
}

/// How long a change waits for room before the history says that it still does. It is tried on.
const STILL_WAITS_NS: i64 = 30_000_000_000;

/// How long a session without a packet keeps the memory of its audio from another that needs
/// it. What is announced, or was there once, is no reason to: it is taken again with the first
/// packets, if there is room then.
const IDLE_NS: i64 = 5_000_000_000;

/// What of `map` still plays under `want`: each output that is asked for the same channel.
fn stays(map: &[Option<u16>], want: &[Option<u16>]) -> Vec<Option<u16>> {
    let same = |(output, channel): (usize, &Option<u16>)| {
        channel.filter(|_| map.get(output).is_some_and(|had| had == channel))
    };
    want.iter().enumerate().map(same).collect()
}

/// What a stream plays now of `want`, the newest map, when it played `map` until now. This is
/// the one place that decides it, at every join, every change and every new try, and nothing
/// remembers an older map beside `want`:
///
/// - with room for all of `want`, all of it;
/// - else each output that is asked for the channel it plays goes on, without a break; one that
///   is asked for another, or for none, stops; and the rest is added, output by output, as far
///   as there is room. Where there is none even for what goes on (its memory was given up
///   meanwhile), as many of those outputs as fit come first;
/// - but a stream that plays nothing yet begins only whole: added bit by bit, one wide stream
///   would take the room from all that fit. So does any while not `in_part`.
///
/// `room` takes the memory for a map, or says there is none and leaves what the stream has: with
/// `true` beside what it has, for what is replaced to fade, with `false` in its place. A map
/// that plays nothing: there is no room.
fn decide(
    map: &[Option<u16>],
    want: &[Option<u16>],
    in_part: bool,
    mut room: impl FnMut(&[Option<u16>], bool) -> std::io::Result<bool>,
) -> std::io::Result<Vec<Option<u16>>> {
    if room(want, true)? || room(want, false)? {
        return Ok(want.to_vec());
    }
    let stays = stays(map, want);
    let mut now = vec![None; want.len()];
    if plays(&stays) && room(&stays, false)? {
        now.clone_from(&stays);
    } else {
        // What it has of the old map goes back.
        room(&now, false)?;
    }
    if !in_part || !plays(map) {
        return Ok(now);
    }
    for from in [&stays[..], want] {
        for (output, channel) in from.iter().enumerate() {
            if channel.is_some() && now[output].is_none() {
                now[output] = *channel;
                if !room(&now, false)? {
                    now[output] = None;
                    if !plays(&now) {
                        // Every channel takes the same: there is no room for any.
                        return Ok(now);
                    }
                }
            }
        }
    }
    Ok(now)
}

/// [`decide`] for a running session, whose memory it takes.
fn decide_running(
    session: &Session,
    held: &Held,
    goal: &[Option<u16>],
) -> std::io::Result<Vec<Option<u16>>> {
    decide(&held.map, goal, true, |map, beside| {
        let also = if beside {
            session.used_channels()
        } else {
            ChannelSet::NONE
        };
        room(session.use_channels(used_channels(map, also)))
    })
}

/// Keeps whether something of the newest map waits for room, after what plays was decided. An
/// Err says that it does: at first, and once more after [`STILL_WAITS_NS`].
fn mind_wait(held: &mut Held, now_ns: i64) -> Result<(), String> {
    let before = held.waits.take();
    if held.map == held.want {
        return Ok(());
    }
    let since_ns = before.map_or(now_ns, |w| w.since_ns);
    let said = before.is_some_and(|w| w.said);
    let waited = now_ns.saturating_sub(since_ns);
    let mut waits = Waits {
        since_ns,
        again_ns: now_ns.saturating_add(wait_ns(waited)),
        said: true,
        said_long: before.is_some_and(|w| w.said_long),
    };
    let why = resolve::no_room(how_many(used_channels(&held.want, ChannelSet::NONE)));
    let line = if !said {
        Err(format!("{why}; what fits plays, the rest waits"))
    } else if waited >= STILL_WAITS_NS && !waits.said_long {
        waits.said_long = true;
        Err(format!(
            "still no room after 30 s: {why}; switch off another stream, or use fewer channels"
        ))
    } else {
        Ok(())
    };
    held.waits = Some(waits);
    line
}

/// Has a running session play as much of its newest map as [`decide`] says: on each device at once,
/// whatever changed before and however long ago ([`Play::drive`]). What is heard goes on until what is
/// to come after it is there.
///
/// `asked`: the map was changed just now. A new try for what waited takes nothing back: it would put
/// off what the change before it already brings.
fn settle(
    cards: &mut Cards,
    held: &mut Held,
    others_first: &BTreeSet<usize>,
    asked: bool,
    now_ns: i64,
) -> Result<(), String> {
    settle_feeds(cards, held, now_ns);
    let Some(session) = held.session.as_ref() else {
        return Ok(());
    };
    let map = if held.idle {
        // It has no memory now, and asks for it with its first packet (`mind_idle`).
        held.want.clone()
    } else {
        match decide_running(session, held, &held.want) {
            Ok(map) => map,
            Err(e) => {
                let _ = mind_wait(held, now_ns);
                return Err(format!("the stream could not be played: {e}"));
            }
        }
    };
    held.map = map;
    let put = drive_all(cards, held, others_first, asked, now_ns);
    keep_memory(held);
    combine([put, mind_wait(held, now_ns)])
}

/// [`drive`] on every device. `asked`: what is asked for was chosen now, and what waits gives way.
fn drive_all(
    cards: &mut Cards,
    held: &mut Held,
    others_first: &BTreeSet<usize>,
    asked: bool,
    now_ns: i64,
) -> Result<(), String> {
    let blocks = held.blocks().into_iter();
    let driven = blocks.map(|block| {
        held.play(block).asked |= asked;
        drive(cards, held, block, others_first, now_ns)
    });
    combine(driven.collect::<Vec<_>>())
}

/// Has the device of `block` play what the join's map has for it, by the session as it is now. Asked for
/// at every report: it does what is still to be done. An Err with nothing failed says which outputs the
/// device lacks; where no device takes the stream, nor is to, its session is stopped.
fn drive(
    cards: &mut Cards,
    held: &mut Held,
    block: usize,
    others_first: &BTreeSet<usize>,
    now_ns: i64,
) -> Result<(), String> {
    let map = part(&held.map, block).to_vec();
    let source = held.source();
    let play = held.play(block);
    let Some((sink, table)) = cards.both(block) else {
        // Its feed is added when there is a device.
        play.pending = source.is_some() && plays(&map);
        return Ok(());
    };
    let (Some(source), true) = (source, plays(&map)) else {
        play.silence(sink, table, now_ns);
        return Ok(());
    };
    let of = (source.session, map);
    if play.refused.as_ref() == Some(&of) {
        return Ok(());
    }
    let (_, map) = &of;
    let note = match fit_map(map, sink.channels()) {
        Ok((_, note)) => note,
        Err(why) => {
            play.silence(sink, table, now_ns);
            play.refused = Some(of);
            // What another sound output lacks is silent, as if it were away: its alert says so.
            return match block {
                0 => held.none_plays(Err(why)),
                _ => Ok(()),
            };
        }
    };
    let others_first = others_first.contains(&block);
    match play.drive(sink, table, &source, map, others_first, now_ns) {
        Ok(Driven::Added) if block == 0 => note.map_or(Ok(()), Err),
        Ok(_) => Ok(()),
        Err(e) => {
            play.refused = Some(of);
            held.none_plays(Err(format!("the stream could not be played: {e}")))
        }
    }
}

/// Whether a join played before and is about to again, with the memory it had: for a second it
/// goes before the others.
fn comes_back(held: &Held, now_ns: i64) -> bool {
    let soon = |n: NoRoom| now_ns.saturating_sub(n.since_ns) < NO_ROOM_SAID_NS;
    held.session.is_none() && plays(&held.map) && held.no_room.is_some_and(soon)
}

/// Whether a map plays anything.
fn plays(map: &[Option<u16>]) -> bool {
    map.iter().any(Option::is_some)
}

/// Gives a session's memory for audio back where another needs it and it has had no packet for
/// [`IDLE_NS`], and takes it again with the first one; with no room then it is held like a
/// stream that finds none at its start, listening on. Not while the memory is `reserved` for one
/// that comes back.
fn mind_idle(
    cards: &mut Cards,
    held: &mut Held,
    needed: bool,
    reserved: bool,
    others_first: &BTreeSet<usize>,
    now_ns: i64,
) -> Result<(), String> {
    let Some(session) = held.session.as_ref() else {
        return Ok(());
    };
    let last = session.last_packet_ns().unwrap_or(held.started_ns);
    if now_ns.saturating_sub(last) >= IDLE_NS {
        held.no_room = None;
        if needed && !held.idle && session.use_channels(ChannelSet::NONE).is_ok() {
            held.idle = true;
        }
        return Ok(());
    }
    if reserved || !held.idle || held.no_room.is_some_and(|n| now_ns < n.again_ns) {
        return Ok(());
    }
    let map = match decide_running(session, held, &held.want) {
        Ok(map) if plays(&map) => map,
        _ => {
            held.no_room = Some(NoRoom::again(held.no_room, now_ns));
            return Ok(());
        }
    };
    (held.idle, held.no_room) = (false, None);
    held.map = map;
    let put = drive_all(cards, held, others_first, false, now_ns);
    keep_memory(held);
    combine([put, mind_wait(held, now_ns)])
}

/// How long another sender is on a path before it counts: a device that gets another address without a
/// pause is one for some 50 ms.
const STRANGER_NS: i64 = 1_000_000_000;

/// How many channels a set has.
fn how_many(set: ChannelSet) -> u16 {
    (0..=255).filter(|c| set.has(*c)).count() as u16
}

/// The stream's channels that `map` plays, and those in `also`.
fn used_channels(map: &[Option<u16>], also: ChannelSet) -> ChannelSet {
    let before = (0..=255).filter(|c| also.has(*c));
    ChannelSet::of(map.iter().flatten().copied().chain(before))
}

/// Puts `session` in the place of the one that plays, which plays on until the new one sounds
/// (see [`Play`]; the mixer hands the outputs over with a crossfade): no gap. It has the
/// memory for what of the map is still asked for; the rest of the newest map comes after.
fn replace_session(
    cards: &mut Cards,
    held: &mut Held,
    session: Session,
    now_ns: i64,
) -> Result<(), String> {
    held.map = stays(&held.map, &held.want);
    let number = held.session_number;
    held.old_ports = held.unicast_ports();
    let old = held.session.replace(session);
    held.replaced.extend(old.map(|old| (number, old)));
    held.session_number = next_number();
    (held.started_ns, held.idle, held.no_room) = (now_ns, false, None);
    let driven = drive_all(cards, held, &BTreeSet::new(), true, now_ns);
    held.let_sessions_go();
    driven
}

/// A session on one path of two, because both could not be joined: once the wait is over both are
/// tried again, and the session on both replaces it with no gap; when that fails the wait
/// doubles, up to its longest.
fn retry_both(
    interfaces: Interfaces,
    cards: &mut Cards,
    ptp: Option<Arc<PtpService>>,
    held: &mut Held,
    now_ns: i64,
    retry_ns: (i64, i64),
) -> Result<(), String> {
    let due = held.session.is_some() && held.retry_at_ns.is_some_and(|at| now_ns >= at);
    let Some(second) = held.second.clone().filter(|_| due) else {
        return Ok(());
    };
    let mut options = ReceiveOptions::default();
    options.stream_clock = held.stream_clock;
    options.used = used_channels(&stays(&held.map, &held.want), ChannelSet::NONE);
    match open_both(interfaces, held, &second, ptp, options) {
        Ok(session) => {
            held.second_refused = None;
            held.alone = None;
            held.retry_at_ns = None;
            replace_session(cards, held, session, now_ns)
        }
        Err(e) => {
            held.second_refused = Some(match e.kind() {
                std::io::ErrorKind::OutOfMemory => ONE_PATH_NO_MEMORY.to_string(),
                _ => e.to_string(),
            });
            let doubled = held.retry_wait_ns.saturating_mul(2);
            held.retry_wait_ns = doubled.clamp(retry_ns.0, retry_ns.1);
            held.retry_at_ns = Some(now_ns.saturating_add(held.retry_wait_ns));
            Ok(())
        }
    }
}

/// "output 5 is not on this device, which has 2", for the 1-based outputs given.
fn not_on_device(outputs: &[usize], channels: usize) -> String {
    let names: Vec<String> = outputs.iter().map(usize::to_string).collect();
    match names.as_slice() {
        [one] => format!("output {one} is not on this device, which has {channels}"),
        [rest @ .., last] => format!(
            "outputs {} and {last} are not on this device, which has {channels}",
            rest.join(", ")
        ),
        [] => format!("no outputs are mapped on this device, which has {channels}"),
    }
}

/// The map without the channels the stream does not have (the resolver says which): the others play.
fn only_sent(mut map: Vec<Option<u16>>, stream: &StreamInfo) -> Vec<Option<u16>> {
    for channel in &mut map {
        *channel = channel.filter(|c| *c < stream.channels);
    }
    map
}

/// Fits a map made for the patch's outputs to a device of `channels`: the outputs it has, and
/// what to say about those it lacks. None of them on the device is an error.
fn fit_map(
    map: &[Option<u16>],
    channels: usize,
) -> Result<(Vec<Option<u16>>, Option<String>), String> {
    let beyond: Vec<usize> = map
        .iter()
        .enumerate()
        .skip(channels)
        .filter(|(_, entry)| entry.is_some())
        .map(|(index, _)| index + 1)
        .collect();
    let mut fitted: Vec<Option<u16>> = map.iter().take(channels).copied().collect();
    fitted.resize(channels, None);
    let note = (!beyond.is_empty()).then(|| not_on_device(&beyond, channels));
    if fitted.iter().all(Option::is_none) {
        return Err(note.unwrap_or_else(|| not_on_device(&[], channels)));
    }
    Ok((fitted, note))
}

/// Puts what was said together: the first error, then the notes.
fn combine(results: impl IntoIterator<Item = Result<(), String>>) -> Result<(), String> {
    let lines: Vec<String> = results.into_iter().filter_map(Result::err).collect();
    if lines.is_empty() {
        Ok(())
    } else {
        Err(lines.join("; "))
    }
}

/// How long packets that are as their description says come before a misread stream is over.
/// (Where some are and some are not, it is one: it does not come and go each second.)
const MISREAD_OVER_NS: i64 = 3_000_000_000;

/// How long a session holds its audio before its description is taken for wrong: after the machine
/// has slept it holds it too, for a moment.
const HELD_LONG_NS: i64 = 2_000_000_000;

/// Whether a session's packets are as its description says.
#[derive(Default)]
struct Misread {
    /// The packets counted that are not (`ReceiveCounts::misframed`).
    count: u64,
    /// Since when the session has held its audio, since its timestamps do not fit.
    held_ns: Option<i64>,
    /// Since when they are not, and when that was last seen.
    seen_ns: Option<(i64, i64)>,
}

impl Misread {
    /// For how long, in ms; None: they are as described.
    /// `comes`: packets come.
    fn seen(&mut self, count: u64, holds: bool, comes: bool, now_ns: i64) -> Option<u64> {
        self.held_ns = holds.then(|| self.held_ns.unwrap_or(now_ns));
        let held_long = self.held_ns.is_some_and(|t| now_ns - t >= HELD_LONG_NS);
        if count > std::mem::replace(&mut self.count, count) || held_long {
            let since = self.seen_ns.map_or(now_ns, |(since, _)| since);
            self.seen_ns = Some((since, now_ns));
        }
        self.seen_ns = self
            .seen_ns
            .filter(|(_, last)| comes && now_ns - last <= MISREAD_OVER_NS);
        self.seen_ns
            .map(|(since, _)| ((now_ns - since).max(0) / 1_000_000) as u64)
    }
}

/// How long what is chosen may take to be there before it is said that what was heard still is.
const OUTGOING_NS: i64 = 2_000_000_000;

/// How long what is heard on an output given to another stream may bring no packet before it is let go
/// of: it is not heard then, and whoever sends to its address later may be another device.
const GIVEN_QUIET_NS: i64 = resolve::MISSING_AFTER_MS as i64 * 1_000_000;

/// How long a subscription has not waited for room before its waits are over and counted.
const WAITS_OVER_NS: i64 = 10_000_000_000;

/// The unicast addresses and ports of this computer that a stream's paths come in at. The system hands what
/// is sent to one of them to any of the sockets that are open there, whoever they are to hear: one that is
/// left has to be closed before another is opened, or it may get that one's packets, for ever.
fn unicast_ports(stream: &StreamInfo, second: Option<&StreamInfo>) -> Vec<(Ipv4Addr, u16)> {
    let paths = std::iter::once(stream).chain(second);
    let own = paths.filter(|s| !s.destination.is_multicast());
    own.map(|s| (s.destination, s.port)).collect()
}

/// Removes a held join's feeds, on every device.
fn remove_feeds(cards: &mut Cards, held: &mut Held, now_ns: i64) {
    for (block, play) in &mut held.plays {
        if let Some((sink, table)) = cards.both(*block) {
            play.end(sink, table, now_ns);
        }
    }
    held.let_sessions_go();
}

/// Takes in what the mixers have said ([`Play::settle`]). With the feeds that go, so do the sessions
/// replaced and the memory of their channels.
fn settle_feeds(cards: &mut Cards, held: &mut Held, now_ns: i64) {
    let mut gone = false;
    for (block, play) in &mut held.plays {
        if let Some((sink, table)) = cards.both(*block) {
            gone |= play.settle(sink, table, now_ns);
        }
    }
    held.have_gone(gone);
}

/// Lets go of what is not heard any more, or is not to be ([`Play::trim`]).
fn trim_feeds(cards: &mut Cards, held: &mut Held, now_ns: i64) {
    let newest = held.session.as_ref().filter(|_| !held.idle);
    let sessions = play::Sessions {
        quiet: held.quiet(now_ns),
        newest: newest.map(|s| (held.session_number, s.used_channels())),
    };
    let mut gone = false;
    for (block, play) in &mut held.plays {
        if let Some((sink, table)) = cards.both(*block) {
            gone |= play.trim(sink, table, part(&held.map, *block), &sessions, now_ns);
        }
    }
    held.have_gone(gone);
}

/// Has the session keep the channels that are played, by the map and by every feed that is still in a
/// mixer, heard or not (as far as it still has those), and no more.
fn keep_memory(held: &Held) {
    let (Some(session), false) = (held.session.as_ref(), held.idle) else {
        return;
    };
    let has = session.used_channels();
    let plays = held.plays.values();
    let feeds = plays.flat_map(|p| p.channels_of(held.session_number));
    let feeds = ChannelSet::of(feeds.filter(|c| has.has(*c)));
    let used = used_channels(&held.map, feeds);
    if used != has {
        // Refused for the map's own, it keeps what it has: the map waits for them.
        let _ = session.use_channels(used);
    }
}

/// What a held join shows, at `now_ns` on Paradiso's local clock, and what its session and
/// player have counted. Read here, on the engine's thread: nothing on the audio thread waits
/// for it.
/// How far past the frame it plays the player reads, in stream frames: the resampler's reach
/// (`Playout::reach_ahead`: its taps, times the halvings of a stream much faster than the
/// device, plus the halfbands' delay). Without a device rate (no sink) the kernel's own half.
fn reach_frames(stream_rate: u32, device_rate: Option<u32>) -> u32 {
    device_rate.map_or((TAPS / 2) as u32, |device| {
        Playout::with_max_block(1, stream_rate, device, 1).reach_ahead()
    })
}

/// Whether none of the outputs a stream is routed to is there: it is received, and silent.
fn heard_nowhere(cards: &Cards, held: &Held) -> bool {
    let to = |map: &[Option<u16>]| {
        let blocks = (0..map.len().div_ceil(BLOCK_OUTPUTS)).filter(|b| plays(part(map, *b)));
        let has = |b: usize, sink: &dyn Sink| {
            let map = part(map, b);
            b == 0 || plays(&map[..sink.channels().min(map.len())])
        };
        let there = blocks.map(|b| cards.get(b).is_some_and(|sink| has(b, sink)));
        there.collect::<Vec<_>>()
    };
    let there = to(&held.want);
    !there.is_empty() && there.iter().all(|there| !there)
}

/// Adds what was heard since the last look, also of a feed removed since. With no device there is nothing to play, and so nothing it fails to: that time
/// counts as played, and the output's own alert says that it is silent.
fn count_played(cards: &Cards, held: &mut Held, now_ns: i64) {
    let since_ns = held.counted_ns.replace(now_ns);
    if let (Some(since_ns), true) = (since_ns, heard_nowhere(cards, held)) {
        held.played_ms += now_ns.saturating_sub(since_ns).max(0) as f64 / 1e6;
    }
    let mut most = 0.0f64;
    for (block, play) in &mut held.plays {
        let frames = play.take_frames();
        if let Some(sink) = cards.get(*block) {
            most = most.max(frames as f64 * 1_000.0 / f64::from(sink.rate().max(1)));
        }
    }
    held.played_ms += most;
}

fn report(
    cards: &Cards,
    held: &mut Held,
    ptp: Option<&PtpService>,
    now_ns: i64,
) -> (Report, Sample) {
    // Its counts are those of the first device it plays on, and of the feed that is heard there: one that
    // waits to take over plays to nobody.
    let lead = held.plays.iter().find(|(_, p)| p.shown().is_some());
    let lead = lead.map_or(0, |(block, _)| *block);
    let reach_frames = held.reach_frames(lead, cards.get(lead).map(|s| s.rate()));
    count_played(cards, held, now_ns);
    let nowhere = heard_nowhere(cards, held);
    let starts = cards.2.get(&lead);
    let starts = starts.is_some_and(|since| now_ns.saturating_sub(*since) < STARTS_NS);
    let shown = held.play(lead).shown_mut();
    if let Some(feed) = shown.filter(|f| starts || !f.heard) {
        feed.count_from_now();
    }
    let play = &held.plays[&lead];
    let feed = play.shown();
    let start = feed.map_or_else(Start::default, |f| f.uncounted);
    let session = held.session.as_ref();
    let player = feed.map(|f| &f.stats);
    // Until a session that replaces one has packets, those of the one that plays on count.
    let last_packet = session
        .into_iter()
        .chain(held.replaced.iter().map(|(_, s)| s))
        .filter_map(Session::last_packet_ns)
        .max();
    let packet_age_ms = last_packet.map(|t| (now_ns.saturating_sub(t).max(0) / 1_000_000) as u64);
    // The link offset is set once the feed's first blocks have played from a clock; with packets
    // taken, the audio of one that has begun is at the output.
    // Where the outputs it is for are away, it is received and nothing is amiss with it.
    let playing = last_packet.is_some()
        && (nowhere || feed.is_some_and(|f| f.heard && f.stats.offset().is_some()));
    let grandmaster = ptp.and_then(|p| p.status().grandmaster());
    let grandmaster_changed =
        matches!((held.grandmaster, grandmaster), (Some(a), Some(b)) if a != b);
    if grandmaster.is_some() {
        held.grandmaster = grandmaster;
    }
    let failed = held.failed.clone().or_else(|| match session?.health() {
        Health::Running => None,
        Health::Failing { error } => Some(error),
        Health::Stopped => Some("stopped".to_string()),
        // `Health` is `#[non_exhaustive]`: a state this program does not know is not a failure.
        _ => None,
    });
    let counts = session.and_then(Session::counts);
    let tally = counts.as_ref().map(Tally::of);
    // Packets in another format than described, or whose timestamps its media clock offset does
    // not fit (the session holds its audio then).
    let misframed = counts.as_ref().map_or(0, |c| c.misframed);
    let unheld = session.is_none_or(Session::is_settled);
    let comes = packet_age_ms.is_some_and(|a| a <= 100);
    let misread_ms = held
        .misread
        .seen(misframed, !unheld && comes, comes, now_ns);
    let second_path = match (session, &held.second) {
        (Some(_), _) if held.waiting.is_some() => {
            let why = held.waiting.as_ref().map_or("", |w| w.why.as_str());
            SecondPath::NotPlayed(format!("a change of its paths waits: {why}"))
        }
        (Some(_), Some(_)) if held.alone == Some(0) && held.ear.refused[1].is_some() => {
            SecondPath::NotPlayed(held.ear.refused[1].clone().unwrap_or_default())
        }
        (Some(_), Some(_))
            if held.alone == Some(1) || (held.alone.is_some() && held.second_refused.is_none()) =>
        {
            // One path alone: it brings the stream while packets come.
            let mut paths = [PathState::Silent; 2];
            if packet_age_ms.is_some_and(|a| a <= 100) {
                paths[held.alone.unwrap_or(0)] = PathState::Active;
            }
            SecondPath::Played { paths }
        }
        (Some(s), Some(_)) if s.leg_count() > 1 => {
            let other = |leg| {
                let refused = s
                    .net()
                    .and_then(|n| n.leg_senders(leg))
                    .and_then(|l| l.refused);
                let refused = refused.filter(|_| held.from[leg].is_none());
                refused.filter(|r| now_ns.saturating_sub(r.since_ns) >= STRANGER_NS)
            };
            let state = |leg| match (s.leg_state(leg), other(leg)) {
                (Some(LegState::Active), _) => PathState::Active,
                (_, Some(r)) => PathState::Another(r.address),
                (Some(LegState::Disagrees), _) => PathState::Disagrees,
                // Absent, Silent, and a state this program does not know (`#[non_exhaustive]`).
                _ => PathState::Silent,
            };
            SecondPath::Played {
                paths: [state(0), state(1)],
            }
        }
        (Some(_), Some(_)) => SecondPath::NotPlayed(
            held.second_refused
                .clone()
                .unwrap_or_else(|| "the session took the first path alone".to_string()),
        ),
        _ => SecondPath::None,
    };
    let ptp_locked = ptp.is_some_and(|p| p.clock().is_some());
    // Locked well enough that a session started now would be timed by it.
    let ptp_usable = ptp_locked
        && ptp.is_some_and(|p| {
            let jitter_ns = p.status().follower.jitter_ns;
            choose_timing(false, true, true, jitter_ns) == Timing::Ptp
        });
    let stream_clock_why = session
        .and_then(Session::net)
        .and_then(|s| match s.timing() {
            Timing::Ptp => None,
            Timing::Stream { why: Why::NoLock } => Some(StreamClockWhy::NoLock),
            Timing::Stream {
                why: Why::NoisyLock { .. },
            } => Some(StreamClockWhy::NoisyLock),
            Timing::Stream { .. } => Some(StreamClockWhy::Other),
            // `Timing` is `#[non_exhaustive]`: a timing this program does not know is said as other.
            _ => Some(StreamClockWhy::Other),
        });
    let sample = Sample {
        session: if session.is_some() {
            held.session_number
        } else {
            0
        },
        packets: tally.map_or(0, |t| t.packets),
        lost: tally.map_or(0, |t| t.lost),
        late: tally.map_or(0, |t| t.late),
        reordered: tally.map_or(0, |t| t.reordered),
        duplicates: tally.map_or(0, |t| t.duplicates),
        restarts: tally.map_or(0, |t| t.restarts),
        feed: feed.map_or(0, |f| f.number),
        resyncs: player.map_or(0, |p| p.read().2.saturating_sub(start.resyncs)),
        underrun_frames: player.map_or(0, |p| {
            p.underrun_frames().saturating_sub(start.underrun_frames)
        }),
        margin_ms: player.and_then(|p| p.take_margin_ms()),
        played_ms: held.played_ms,
        reach_frames,
        rate: held.stream.sample_rate,
        packet_frames: held.stream.frames_per_packet,
        offset_ms: player.and_then(|p| p.offset()).map(|(ms, _)| ms),
    };
    let report = Report {
        // Listening, it is joined: nothing to play has come.
        joined: session.is_some() || held.listening,
        packet_age_ms,
        playing,
        ptp: session.and_then(Session::net).map(|s| !s.stream_timed()),
        ptp_locked,
        ptp_usable,
        stream_clock_why,
        grandmaster_changed,
        failed,
        no_room: (session.is_some() && held.waits.is_some_and(|w| w.said) && !plays(&held.map)
            || held
                .no_room
                .is_some_and(|n| now_ns.saturating_sub(n.since_ns) >= NO_ROOM_SAID_NS))
        .then(|| how_many(used_channels(&held.want, ChannelSet::NONE))),
        change_waits: session.is_some() && held.waits.is_some_and(|w| w.said) && plays(&held.map),
        misread_ms,
        audio_bytes: session.map_or(0, |s| s.buffer_bytes() as u64),
        delay_ms: player.and_then(|p| p.offset()).map(|(ms, _)| ms as f32),
        counters: [
            tally.map_or(0, |t| t.lost),
            tally.map_or(0, |t| t.late),
            player.map_or(0, |p| p.gaps().saturating_sub(start.gaps)),
            player.map_or(0, |p| p.read().2.saturating_sub(start.resyncs)),
        ],
        player: sample.feed,
        second_path,
        look: held.ear.look.clone(),
        beside: None,
        not_its_sender: held.not_its.map(|(a, _)| a),
    };
    (report, sample)
}

/// What a report says a session has received, from Paradiso's exact counts (`ReceiveCounts`), not
/// the older `stats`, whose `lost` takes a sender's restart (a new sequence base) as up to 32,767
/// packets lost and a duplicate as one fewer lost. Here a restart, a duplicate, and packets missed
/// while the machine slept, its interface was away or the stream stopped are none of them lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tally {
    packets: u64,
    lost: u64,
    /// Packets too old to store at all.
    late: u64,
    reordered: u64,
    duplicates: u64,
    /// The sender's restarts Paradiso told apart from loss.
    restarts: u64,
}

impl Tally {
    fn of(c: &ReceiveCounts) -> Tally {
        Tally {
            packets: c.packets,
            lost: c.lost,
            late: c.too_late,
            reordered: c.reordered,
            duplicates: c.duplicates,
            restarts: c.restarts(),
        }
    }
}

/// Keeps a line a start or a feed returned to be said later, unless it was a failure, which the
/// report carries.
fn note(notes: &mut Vec<(u32, String)>, id: u32, held: &Held, said: Result<(), String>) {
    if let (Err(line), None) = (said, &held.failed) {
        notes.push((id, line));
    }
}

impl Held {
    /// A join that is to play `want`, and plays nothing yet.
    fn new(
        stream: &StreamInfo,
        want: Vec<Option<u16>>,
        domain: Option<u8>,
        stream_clock: bool,
    ) -> Held {
        Held {
            stream: stream.clone(),
            second: None,
            from: [None; 2],
            not_its: None,
            listening: false,
            watch: false,
            replaced: Vec::new(),
            old_ports: Vec::new(),
            ear: Ear::default(),
            second_refused: None,
            waiting: None,
            alone: None,
            retry_at_ns: None,
            retry_wait_ns: 0,
            want,
            map: Vec::new(),
            plays: BTreeMap::from([(0, Play::default())]),
            domain,
            stream_clock,
            wait_until_ns: None,
            session: None,
            hear: None,
            join: None,
            failed: None,
            no_room: None,
            waits: None,
            started_ns: 0,
            idle: false,
            grandmaster: None,
            misread: Misread::default(),
            session_number: 0,
            played_ms: 0.0,
            counted_ns: None,
            delay: Delay::default(),
        }
    }

    /// Its feeds went with the sound device: one is added to the next, on what of its map is
    /// still asked for. (An output put off with a change may be another's by now.)
    fn play_anew(&mut self, block: usize) {
        let still = stays(&self.map, &self.want);
        set_part(&mut self.map, block, part(&still, block));
        let pending = self.session.is_some() && plays(part(&self.map, block));
        let play = self.play(block);
        play.lost();
        play.pending = pending;
    }

    /// The blocks it plays on, or did, or is to.
    fn blocks(&self) -> Vec<usize> {
        let most = self.map.len().max(self.want.len());
        let mapped = (0..most.div_ceil(BLOCK_OUTPUTS))
            .filter(|b| plays(part(&self.map, *b)) || plays(part(&self.want, *b)));
        let blocks: BTreeSet<usize> = mapped.chain(self.plays.keys().copied()).collect();
        blocks.into_iter().collect()
    }

    /// Its part on the device of `block`.
    fn play(&mut self, block: usize) -> &mut Play {
        self.plays.entry(block).or_default()
    }

    /// The one sender to take path `p`'s packets from; None: any.
    fn takes(&self, p: usize) -> Option<Ipv4Addr> {
        self.from[p].or_else(|| self.not_its.and_then(|(_, own)| own[p]))
    }

    /// Looks at who sends on two unicast paths ([`Held::not_its`]).
    fn look_at_senders(&mut self, now_ns: i64) {
        let Some(session) = self.session.as_ref().filter(|s| s.leg_count() > 1) else {
            return;
        };
        if [0, 1]
            .iter()
            .any(|l| session.leg_state(*l) == Some(LegState::Active))
        {
            self.not_its = None;
        } else if self.not_its.is_none() && self.from == [None; 2] {
            let on = [0, 1].map(|l| {
                session
                    .net()
                    .and_then(|n| n.leg_senders(l))
                    .unwrap_or_default()
            });
            let known = on[0].playing.or(on[1].playing);
            let mut others = on.iter().filter_map(|l| l.refused);
            let other = others.find(|r| now_ns.saturating_sub(r.since_ns) >= STRANGER_NS);
            let own = on.map(|l| l.playing.or(known));
            self.not_its = other.filter(|_| known.is_some()).map(|r| (r.address, own));
        }
    }

    /// Of its session, and of those that were replaced.
    fn unicast_ports(&self) -> Vec<(Ipv4Addr, u16)> {
        let mut ports = unicast_ports(&self.stream, self.second.as_ref());
        ports.extend(&self.old_ports);
        ports
    }

    /// Whether it is received at one of `ports` ([`unicast_ports`]).
    fn is_at_one_of(&self, ports: &[(Ipv4Addr, u16)]) -> bool {
        self.unicast_ports().iter().any(|p| ports.contains(p))
    }

    /// Whether a session that was replaced is at a port of the one in its place.
    fn shares_a_port(&self) -> bool {
        let own = unicast_ports(&self.stream, self.second.as_ref());
        !self.replaced.is_empty() && own.iter().any(|p| self.old_ports.contains(p))
    }

    /// Whether it receives from the addresses of these.
    fn is_at(&self, stream: &StreamInfo, second: Option<&StreamInfo>) -> bool {
        let at = |s: &StreamInfo| (s.destination, s.port);
        at(&self.stream) == at(stream) && self.second.as_ref().map(at) == second.map(at)
    }

    /// The audio of its session, for a feed.
    fn source(&self) -> Option<play::Source> {
        let session = self.session.as_ref()?;
        let rate = self.stream.sample_rate;
        let ms_to_frames = |ms: f64| (ms * rate as f64 / 1000.0).round() as u32;
        let offset = if let Some(us) = self.delay.us {
            // One delay, on one path or two and whatever times it: longer only where the card needs it.
            LinkOffset::fixed(rate, ms_to_frames(f64::from(us) / 1000.0))
        } else if session.stream_timed() {
            LinkOffset::told(rate, ms_to_frames(STREAM_ALLOWANCE_MS))
        } else if session.leg_count() > 1 {
            // On two paths the network's part is fixed at the start, covering the slower path
            // (ST 2022-7: the delay is set at the start); late audio raising it would be the gap
            // the second path is there to prevent.
            LinkOffset::redundant(
                rate,
                ms_to_frames(RedundancyOptions::default().network_allowance_ms()),
                ms_to_frames(f64::from(MAX_OFFSET_MS)),
            )
        } else {
            LinkOffset::automatic(
                rate,
                ms_to_frames(play_allowance_ms(self.stream.frames_per_packet, rate)),
            )
        };
        let source = play::Source {
            session: self.session_number,
            reader: session.reader(),
            clock: session.clock(),
            media: session.media(),
            offset,
            chosen: self.delay.us,
            channels: usize::from(self.stream.channels),
            has: (!self.idle).then(|| session.used_channels()),
            running_late: session.running_late(),
        };
        #[cfg(test)]
        let source = judge::source(&self.stream.name, source);
        Some(source)
    }

    /// Whether any feed of it is left, or the mixer's answer to one.
    fn is_played(&self) -> bool {
        self.plays.values().any(Play::is_left)
    }

    /// When the session of this number had its last packet.
    #[cfg_attr(not(test), allow(unused_variables))]
    fn last_packet_ns(&self, number: u64, session: &Session) -> Option<i64> {
        #[cfg(test)]
        if let Some(last) = judge::last_packet_ns(&self.stream.name, number) {
            return last;
        }
        session.last_packet_ns()
    }

    /// Its sessions that had no packet for [`GIVEN_QUIET_NS`].
    fn quiet(&self, now_ns: i64) -> BTreeSet<u64> {
        let newest = self.session.iter().map(|s| (self.session_number, s));
        let all = newest.chain(self.replaced.iter().map(|(number, s)| (*number, s)));
        let quiet = all.filter(|(number, session)| {
            let last = self.last_packet_ns(*number, session);
            last.is_none_or(|t| now_ns.saturating_sub(t) >= GIVEN_QUIET_NS)
        });
        quiet.map(|(number, _)| number).collect()
    }

    /// After feeds have gone, if any has: their sessions and channels are not needed any more.
    fn have_gone(&mut self, gone: bool) {
        if gone {
            self.let_sessions_go();
            keep_memory(self);
        }
    }

    /// Ends the replaced sessions that no feed is left of, on any device.
    fn let_sessions_go(&mut self) {
        let plays = &self.plays;
        self.replaced.retain(|(number, _)| {
            let mut feeds = plays.values().flat_map(Play::feeds);
            feeds.any(|f| f.source.session == *number)
        });
        if self.replaced.is_empty() {
            self.old_ports.clear();
        }
    }

    /// After feeds were added, with what was `said`: where no device took one, nor is to, the
    /// session is stopped, as failed.
    fn none_plays(&mut self, said: Result<(), String>) -> Result<(), String> {
        let plays = |p: &Play| p.pending || p.feeds().next().is_some();
        if let (Err(why), false) = (&said, self.plays.values().any(plays)) {
            self.session = None;
            self.failed = Some(why.clone());
        }
        said
    }

    /// Goes on, once it starts, with what `left` played, as far as it is still asked for.
    fn go_on(&mut self, left: Option<Left>) {
        if let Some(left) = left {
            (self.map, self.waits) = (stays(&left.map, &self.want), left.waits);
        }
    }

    /// `reach_frames` for the stream at `device_rate`, kept from the last time it was asked.
    fn reach_frames(&mut self, block: usize, device_rate: Option<u32>) -> u32 {
        let Some(device) = device_rate else {
            return reach_frames(self.stream.sample_rate, None);
        };
        match self.plays.get(&block).and_then(|p| p.reach) {
            Some((rate, frames)) if rate == device => frames,
            _ => {
                let frames = reach_frames(self.stream.sample_rate, Some(device));
                self.play(block).reach = Some((device, frames));
                frames
            }
        }
    }

    /// A join that cannot go ahead: reported as failed, so the resolver joins it again.
    fn failed(stream: &StreamInfo, why: &str) -> Held {
        Held {
            failed: Some(why.to_string()),
            ..Held::new(stream, Vec::new(), None, false)
        }
    }
}

/// The newest window of who sends where a subscription is listened for beside what it plays.
fn window_beside(
    all: &mut BTreeMap<u32, (StreamInfo, Ear)>,
    id: u32,
    interface: Ipv4Addr,
    now_ns: i64,
) -> Option<Window> {
    let (stream, ear) = all.get_mut(&id)?;
    ear.look([Some((interface, stream)), None], true, now_ns);
    Some(Window {
        number: ear.look.number,
        heard: ear.look.paths[0].clone(),
    })
}

impl Runner {
    /// Opens the sink at once; a sink that cannot be opened is tried again by check_device.
    pub fn new(interface: Ipv4Addr, open_sink: SinkOpener) -> Runner {
        let mut runner = Runner {
            interface,
            second_interface: None,
            second_retry_ns: (
                SECOND_RETRY_MS.0 as i64 * 1_000_000,
                SECOND_RETRY_MS.1 as i64 * 1_000_000,
            ),
            cards: Cards::default(),
            open_sink,
            remade_for: None,
            device_error: None,
            held: BTreeMap::new(),
            beside: BTreeMap::new(),
            left: BTreeMap::new(),
            chosen: BTreeSet::new(),
            delays: BTreeMap::new(),
            hears: Vec::new(),
            listen: crate::listen::Listen::new(),
            tone: None,
            leaving: Vec::new(),
            ptp: BTreeMap::new(),
            serve: None,
            pin: ClockPin::Auto,
            may_serve: true,
            domain: 0,
            ptp_policy: PtpPolicy::default(),
            ptp_max_step_ns: None,
            ptp_unicast: UnicastConfig::default(),
            ptp_note: None,
            trusted: None,
            #[cfg(feature = "ptp")]
            ptp_start: Box::new(PtpService::start_with),
            // Without the feature `ptp` no clock runs whose role could be changed.
            set_priority1: if cfg!(feature = "ptp") {
                stream_set_priority1()
            } else {
                None
            },
            notes: Vec::new(),
            waits: BTreeMap::new(),
            samples: Vec::new(),
            level_hub: None,
            outputs: None,
            lines: Default::default(),
        };
        runner.open();
        runner
    }

    fn open(&mut self) {
        match (self.open_sink)() {
            Ok(sink) => {
                self.cards.0.insert(0, sink);
                self.device_error = None;
            }
            Err(e) => self.device_error = Some(e),
        }
    }

    /// The engine is to play on the computer's other sound outputs too. Without them it plays on
    /// its card alone.
    pub fn set_outputs(&mut self, outputs: Outputs) {
        self.outputs = Some(outputs);
    }

    pub(crate) fn take_outputs(&mut self) -> Option<Outputs> {
        self.outputs.take()
    }

    /// Says through `hub`, while somebody watches, where the engine's levels are read.
    pub fn set_level_hub(&mut self, hub: Arc<LevelHub>) {
        self.level_hub = Some(hub);
    }

    pub(crate) fn level_hub(&self) -> Option<&Arc<LevelHub>> {
        self.level_hub.as_ref()
    }

    /// Where the levels of the device's outputs and of each session are read, into `points`.
    pub(crate) fn level_points(&self, points: &mut Points) {
        points.outputs = self.cards.get(0).and_then(|s| s.levels());
        let others = self.cards.0.iter().filter(|(block, _)| **block > 0);
        points.others = others
            .filter_map(|(block, sink)| Some((*block, sink.levels()?)))
            .collect();
        points.receives = self
            .held
            .iter()
            .filter_map(|(id, h)| {
                let session = h.session.as_ref()?;
                let point = ReceivePoint {
                    reader: session.reader(),
                    channels: usize::from(h.stream.channels),
                    rate: h.stream.sample_rate,
                };
                Some((*id, h.session_number, point))
            })
            .collect();
    }

    pub fn device_present(&self) -> bool {
        self.cards.get(0).is_some()
    }

    /// Receives every second path on `interface` (None: on the engine's interface), from the
    /// next join on.
    pub fn set_second_interface(&mut self, interface: Option<Ipv4Addr>) {
        self.second_interface = interface;
    }

    /// How long a session on one path of two waits before both are tried again, at first and
    /// at most (SECOND_RETRY_MS unless changed).
    pub fn set_second_retry_ms(&mut self, first: u64, most: u64) {
        let ns = |ms: u64| i64::try_from(ms.saturating_mul(1_000_000)).unwrap_or(i64::MAX);
        self.second_retry_ns = (ns(first), ns(most));
    }

    fn interfaces(&self) -> Interfaces {
        Interfaces {
            first: self.interface,
            second: self.second_interface.unwrap_or(self.interface),
        }
    }

    /// The sound device's output channels.
    pub fn outputs(&self) -> Option<usize> {
        self.cards.get(0).map(|s| s.channels())
    }

    /// Why there is no sound device: its failure, or why it could not be opened.
    pub fn device_error(&self) -> Option<&str> {
        self.device_error.as_deref()
    }

    /// The PTP clock running in `domain`, if one is (none is started for asking).
    pub fn running_ptp(&self, domain: u8) -> Option<Arc<PtpService>> {
        self.ptp.get(&domain).map(|c| c.service.clone())
    }

    /// The step the step guard holds on each running clock, by domain (F66): every clock
    /// started, for a stream or a send of any domain, carries the guard.
    pub fn steps_held(&self) -> Vec<(u8, i64)> {
        self.ptp
            .iter()
            .filter_map(|(domain, c)| c.service.status().step_held.map(|by| (*domain, by)))
            .collect()
    }

    /// Gives the step held on the clock of `domain` to that clock as accepted (AnywayEngine's
    /// AcceptHeldStep, through the core's `step_accepts`): the clock follows the leader's time
    /// from now on, as a step. Only while it holds a step that is still the one accepted
    /// (`by_ns`, within twice `STEP_SAME_NS`: the figure creeps while it is held); false, and
    /// nothing done, when no clock runs in the domain, it holds none, or it holds another.
    pub fn accept_step(&mut self, domain: u8, by_ns: i64) -> bool {
        let Some(clock) = self.ptp.get(&domain) else {
            return false;
        };
        let same = |held: i64| {
            held.abs_diff(by_ns) <= 2 * anyway_route_core::core::STEP_SAME_NS.unsigned_abs()
        };
        if !clock.service.status().step_held.is_some_and(same) {
            return false;
        }
        clock.service.accept_step();
        true
    }

    /// The trusted-leader list (F61, ER 1009 5.2; the core's `trusted_leaders`): the only
    /// grandmasters any clock of this engine follows, its own always counting as listed; None
    /// turns it off, the default, and the best clock heard leads. Given to every running clock
    /// at once, without starting it again (Anyway Stream's `set_allowed_grandmasters`: a leader
    /// followed that is not listed is left at once), and to every clock started after. Returns
    /// a line to say when a clock did not take it.
    pub fn set_trusted_leaders(&mut self, list: Option<Vec<ClockIdentity>>) -> Option<String> {
        self.trusted = list;
        let mut line = None;
        for (domain, clock) in &self.ptp {
            // Cut to what a list holds (the core keeps at most as many): never more given.
            let list = self
                .trusted
                .as_deref()
                .map(|l| allow_list(l).as_slice().to_vec());
            if let Err(e) = clock.service.set_allowed_grandmasters(list) {
                line = Some(format!(
                    "the clock in domain {domain} did not take the trusted-leader list: {e}"
                ));
            }
        }
        line
    }

    /// The trusted-leader list as last given (see set_trusted_leaders).
    #[cfg(test)]
    pub(crate) fn trusted_leaders(&self) -> Option<&[ClockIdentity]> {
        self.trusted.as_deref()
    }

    /// The grandmasters the trusted-leader list refused in the last minute, on any running
    /// clock (Anyway Stream's `ClockStatus::refused_grandmasters`), each once, as
    /// `00-1D-C1-FF-FE-12-34-56`, in order.
    pub fn leaders_refused(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .ptp
            .values()
            .flat_map(|c| c.service.status().refused_grandmasters)
            .flatten()
            .map(|r| anyway_route_core::guards::identity_text(&r.grandmaster.0))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// The engine's PTP domain (see `set_domain`).
    pub fn domain(&self) -> u8 {
        self.domain
    }

    /// The PTP service of a domain, started if this is the first join or send to name it. The
    /// receive side and the send side share it. The domain `keep_serving` names is started to
    /// serve, on a wired link only; every other domain is started to follow only. Automatic
    /// serves by its true quality (`PtpConfig::serve_by_quality`: priority1 250, behind any
    /// clock at a lower priority1, ahead of clocks of last resort); pinned primary and backup
    /// serve at priority1 1 and 2, ahead of every clock left automatic. Where a running clock's
    /// priority1 can be changed (`stream_set_priority1`; this build), a pinned clock is started
    /// automatic and takes its role in `take_roles`, once locked; where it cannot (no setter),
    /// it is started pinned (`PtpConfig::prefer`). Under [`PtpPolicy::Never`] none is ever
    /// started: Err([`PTP_NEVER`]).
    pub fn ptp_service(&mut self, domain: u8) -> Result<Arc<PtpService>, String> {
        match self.ptp_policy {
            PtpPolicy::Never => {
                let _ = domain;
                Err(PTP_NEVER.to_string())
            }
            #[cfg(feature = "ptp")]
            PtpPolicy::Auto => self.start_ptp(domain),
        }
    }

    /// `ptp_service` where PTP may run.
    #[cfg(feature = "ptp")]
    fn start_ptp(&mut self, domain: u8) -> Result<Arc<PtpService>, String> {
        if let Some(clock) = self.ptp.get(&domain) {
            return Ok(clock.service.clone());
        }
        let by_address = !self.ptp_unicast.leaders.is_empty();
        if by_address && domain != self.domain {
            let own = self.domain;
            return Err(format!(
                "PTP in domain {domain} is not received: with --ptp-unicast-leader the engine has the clock of domain {own} alone"
            ));
        }
        let started = self.start_role(domain);
        let mut config = ptp_config(domain, started);
        config.max_step_ns = self.ptp_max_step_ns;
        // One that only follows has no time to serve, and one that serves by address does not share the PTP
        // ports with a clock of another domain that runs already.
        let alone = self.ptp.is_empty();
        if domain == self.domain && (by_address || started.is_some() && alone) {
            config.unicast = self.ptp_unicast;
        } else if domain == self.domain && self.ptp_unicast.serve && started.is_some() {
            self.ptp_note = Some(format!(
                "the clock of domain {domain} does not serve by address: a stream timed by another PTP domain was received first. Start the engine again without it"
            ));
        }
        config.allowed_grandmasters = self.trusted.as_deref().map(allow_list);
        let service = (self.ptp_start)(self.interface, config)
            .map_err(|e| format!("PTP in domain {domain} could not start: {e}"))?;
        let service = Arc::new(service);
        self.ptp.insert(
            domain,
            Clock {
                service: service.clone(),
                started,
                taken: started,
                said: None,
            },
        );
        Ok(service)
    }

    /// The role a clock of `domain` is started in now: None (following only) unless it is the
    /// serving domain; automatic where the role can be taken later, else the pinned role.
    fn start_role(&self, domain: u8) -> Option<ClockPin> {
        // One that follows a clock by its address follows only.
        let follows = domain == self.domain && !self.ptp_unicast.leaders.is_empty();
        (self.serve == Some(domain) && !follows).then_some(if self.set_priority1.is_some() {
            ClockPin::Auto
        } else {
            self.pin
        })
    }

    /// Which domain's clock may serve (None: none may), told at every pass. A service started
    /// another way (following only, or, where a running clock's role cannot be changed, in
    /// another role) is stopped once nothing uses it (no join of its domain is held and no send
    /// is timed by it), and is started again as asked by the next join or send that needs it.
    /// While something uses it, it runs on as it was started: a send enabled while a stream of
    /// its domain is received serves only once no join of that domain is held at a pass (or the
    /// engine restarts); so, without a setter, does a clock role changed meanwhile, which the
    /// clock's own dataset shows until then.
    pub fn keep_serving(&mut self, domain: Option<u8>) {
        let domain = domain.filter(|_| self.may_serve);
        self.serve = domain;
        let wanted: BTreeMap<u8, Option<ClockPin>> =
            self.ptp.keys().map(|d| (*d, self.start_role(*d))).collect();
        let joined: Vec<u8> = self.domains_joined().collect();
        self.ptp.retain(|d, clock| {
            clock.started == wanted[d]
                || Arc::strong_count(&clock.service) > 1
                || joined.contains(d)
        });
    }

    /// Stops the runner's hold on the clock of `domain` so that the next ask starts it again in
    /// the role keep_serving gives then (the engine's, when that clock cannot hear the network
    /// and must follow only, or may lead again). Each join of the domain is left and kept as
    /// failed with `why`, since its session holds the old clock: the resolver joins it again
    /// (RETRY_MS), on the new one. The old clock stops once nothing else holds it (a send timed
    /// by it closes when the send machine is told it has no lock). Returns whether one ran.
    pub fn restart_clock(&mut self, domain: u8, why: &str) -> bool {
        if self.ptp.remove(&domain).is_none() {
            return false;
        }
        let joins: Vec<(u32, StreamInfo, Vec<Option<u16>>)> = self
            .held
            .iter()
            .filter(|(_, h)| h.domain == Some(domain))
            .map(|(id, h)| (*id, h.stream.clone(), h.want.clone()))
            .collect();
        for (id, stream, want) in joins {
            self.leave_minding(id);
            let left = self.left.remove(&id);
            self.hold_failed(id, &stream, why, want, left);
        }
        // Nor is what was left for another: its clock is gone.
        for (_, held) in &mut self.leaving {
            if held.domain == Some(domain) {
                remove_feeds(&mut self.cards, held, local_now_ns());
            }
        }
        self.leaving.retain(|(_, h)| h.domain != Some(domain));
        self.lines_lose_clock(domain, why);
        true
    }

    /// Whether the holder of `held`, the serving domain's running clock, should let it go so
    /// that it is started again in the role the patch now gives: only where a running clock's
    /// role cannot be changed (no setter; never in this build), only for a clock started to
    /// serve in another role, and only when nothing but the runner and that holder holds it (no
    /// send timed by it, no join of its domain). The next pass then stops it and the next ask
    /// starts it in the new role, which can step the network to the new clock's time.
    pub fn should_restart_for_role(&self, domain: u8, held: &Arc<PtpService>) -> bool {
        let Some(clock) = self.ptp.get(&domain) else {
            return false;
        };
        clock.started.is_some()
            && clock.started != self.start_role(domain)
            && Arc::ptr_eq(&clock.service, held)
            && Arc::strong_count(held) == 2
            && !self.domains_joined().any(|d| d == domain)
    }

    /// The PTP domains of the joins held, the Dante output blocks' sources too.
    fn domains_joined(&self) -> impl Iterator<Item = u8> + '_ {
        let joins = self.held.values().chain(self.lines.joins());
        joins.filter_map(|h| h.domain)
    }

    /// The clock role the serving domain's clock is in, from the patch; told at every pass,
    /// before keep_serving, which (where a running clock's role cannot be changed) restarts a
    /// clock started in another role once nothing uses it.
    pub fn set_clock_pin(&mut self, pin: ClockPin) {
        self.pin = pin;
    }

    /// Gives the serving domain's running clock the patch's role, where a running clock's
    /// priority1 can be changed: at once when it lowers the clock, and once the clock serves or
    /// follows locked when it raises it ([`may_take_role`]). Called at every pass after
    /// keep_serving; does nothing where it cannot be changed (no setter), or with no serving
    /// clock running. Returns a line to say when a change was refused (once per reason).
    pub fn take_roles(&mut self) -> Option<String> {
        let set = self.set_priority1.as_ref()?;
        let domain = self.serve?;
        let pin = self.pin;
        let clock = self.ptp.get_mut(&domain)?;
        if clock.started.is_none() || clock.taken == Some(pin) {
            return None;
        }
        let priority1 = |p: ClockPin| p.priority1().unwrap_or(ENGINE_PRIORITY1);
        let now = priority1(clock.taken.unwrap_or(ClockPin::Auto));
        let target = priority1(pin);
        let status = clock.service.status();
        let locked = locked_to_lead(status.follower.state);
        if !may_take_role(now, target, status.role, locked) {
            return None;
        }
        match set(&clock.service, target) {
            Ok(()) => {
                clock.taken = Some(pin);
                clock.said = None;
                None
            }
            Err(why) => {
                let line = format!(
                    "the clock in domain {domain} could not take the role {} (priority1 {target}): {why}",
                    pin.words()
                );
                (clock.said.as_deref() != Some(line.as_str())).then(|| {
                    clock.said = Some(line.clone());
                    line
                })
            }
        }
    }

    /// The clock role the running service of `domain` is in now: None when it follows only or
    /// none runs.
    pub fn running_role(&self, domain: u8) -> Option<ClockPin> {
        self.ptp.get(&domain).and_then(|c| c.taken)
    }

    /// Whether any clock may serve (false: `--no-serve`, every clock follows only). Set before
    /// the engine starts.
    pub fn set_may_serve(&mut self, may: bool) {
        self.may_serve = may;
    }

    /// The engine's PTP domain (0 unless `--domain` says otherwise), in which a stream that
    /// names traceable time and no domain is timed. Set before the engine starts.
    pub fn set_domain(&mut self, domain: u8) {
        self.domain = domain;
    }

    /// Whether PTP may run at all ([`PtpPolicy`]; `Auto` unless set). Set before the engine
    /// starts: a policy of `Never` set later starts no new clock, but stops none already running.
    pub fn set_ptp_policy(&mut self, policy: PtpPolicy) {
        self.ptp_policy = policy;
    }

    /// PTP by address, for a network that passes no multicast (`--ptp-unicast-leader`,
    /// `--ptp-unicast-serve`): the clock of the engine's domain follows the clocks at these addresses,
    /// and serves nobody, or serves by address too while it leads. Off by default. Set before the engine
    /// starts, after `set_domain`.
    pub fn set_ptp_unicast(&mut self, unicast: UnicastConfig) {
        self.ptp_unicast = unicast;
    }

    /// A line about PTP by address, once.
    pub fn take_ptp_note(&mut self) -> Option<String> {
        self.ptp_note.take()
    }

    /// The opt-in step guard (`--ptp-max-step`, ER 1009 5.12): a step of the time of the
    /// grandmaster followed beyond `max_step_ns`, while its identity stays the same, is held
    /// (Anyway Stream's `PtpConfig::max_step_ns`) until it is accepted. `None`, the default,
    /// follows every step, as a real grandmaster's must be. Given to every clock started after
    /// it is set; set it before the engine starts.
    pub fn set_ptp_max_step(&mut self, max_step_ns: Option<i64>) {
        self.ptp_max_step_ns = max_step_ns;
    }

    /// Whether PTP may run at all (see set_ptp_policy).
    pub fn ptp_policy(&self) -> PtpPolicy {
        self.ptp_policy
    }

    /// Starts PTP clocks with `start` from now on, in place of `PtpService::start_with`.
    #[cfg(all(test, feature = "ptp"))]
    pub(crate) fn set_ptp_start(&mut self, start: PtpStart) {
        self.ptp_start = start;
    }

    /// Changes running clocks' priority1 with `set` from now on (None: never), in place of
    /// `stream_set_priority1`.
    #[cfg(all(test, feature = "ptp"))]
    pub(crate) fn set_priority1_with(&mut self, set: Option<SetPriority1>) {
        self.set_priority1 = set;
    }

    /// [`Runner::leave`], minding what played for a Join that follows.
    fn leave_minding(&mut self, id: u32) {
        if let Some(held) = self.held.get_mut(&id).filter(|h| plays(&h.map)) {
            let left = Left {
                stream: held.stream.name.clone(),
                map: std::mem::take(&mut held.map),
                waits: held.waits,
            };
            self.left.insert(id, left);
        }
        self.leave(id);
    }

    /// Keeps a join that cannot go ahead as failed, with what it played for the next one.
    fn hold_failed(
        &mut self,
        id: u32,
        stream: &StreamInfo,
        why: &str,
        want: Vec<Option<u16>>,
        left: Option<Left>,
    ) {
        let mut held = Held::failed(stream, why);
        held.want = want;
        held.go_on(left);
        self.held.insert(id, held);
    }

    /// Stops a subscription's session, removing its feed, which fades.
    ///
    /// Where a person or a controller has given its outputs to others, or it another stream, what is
    /// heard of it there goes on until its successor is there. Not where it is left for another reason:
    /// its device may be another one now, say.
    fn leave(&mut self, id: u32) {
        let Some(mut held) = self.held.remove(&id) else {
            return;
        };
        let now_ns = local_now_ns();
        let has_outputs = self.cards.3.iter().any(|o| o.wanted == Some(id));
        let goes_on = !has_outputs || self.chosen.remove(&id);
        if !goes_on || self.is_received_at(&held.unicast_ports()) {
            return remove_feeds(&mut self.cards, &mut held, now_ns);
        }
        for (block, play) in &mut held.plays {
            if let Some((sink, table)) = self.cards.both(*block) {
                play.silence(sink, table, now_ns);
            }
        }
        if held.is_played() {
            let left = Held {
                session: held.session,
                session_number: held.session_number,
                replaced: held.replaced,
                old_ports: held.old_ports,
                plays: held.plays,
                idle: held.idle,
                domain: held.domain,
                second: held.second,
                started_ns: now_ns,
                ..Held::new(&held.stream, Vec::new(), None, false)
            };
            self.leaving.push((id, left));
        }
    }

    /// Whether a stream that is wanted is received at one of `ports` ([`unicast_ports`]).
    fn is_received_at(&self, ports: &[(Ipv4Addr, u16)]) -> bool {
        let mut wanted = self.held.values().chain(self.lines.joins());
        !ports.is_empty() && wanted.any(|h| h.is_at_one_of(ports))
    }

    /// Ends what was left and goes on for now at one of `ports` ([`unicast_ports`]), before another stream is
    /// received there: silence for a moment, where that one's packets might go to the old session for good.
    fn free_ports(&mut self, ports: &[(Ipv4Addr, u16)], now_ns: i64) {
        if ports.is_empty() {
            return;
        }
        for (_, held) in self
            .leaving
            .iter_mut()
            .filter(|(_, h)| h.is_at_one_of(ports))
        {
            remove_feeds(&mut self.cards, held, now_ns);
        }
        self.leaving
            .retain(|(_, h)| h.is_played() && !h.is_at_one_of(ports));
        self.lines.free_ports(ports);
    }

    /// Which subscription is to play each of the patch's outputs, whether it can now or not, and which
    /// of them were given another stream since the last call. To be told before the changes that come of
    /// it are applied: from this it is known whether what is heard on an output goes on until its
    /// successor is there, or is silent at once. Without it nothing goes on.
    pub fn set_wanted(&mut self, wanted: Vec<Option<u32>>, chosen: BTreeSet<u32>) {
        self.look();
        let table = &mut self.cards.3;
        if table.len() < wanted.len() {
            let blocks = wanted.len().div_ceil(BLOCK_OUTPUTS);
            table.resize(blocks * BLOCK_OUTPUTS, Output::default());
        }
        let wanted = wanted.into_iter().chain(std::iter::repeat(None));
        for (output, wanted) in table.iter_mut().zip(wanted) {
            output.no_room &= output.wanted == wanted;
            output.wanted = wanted;
        }
        self.chosen = chosen;
    }

    /// The delays that people chose, in microseconds, by subscription; the others' are automatic. What
    /// plays at another goes on until it is heard at its new one, in the same block.
    /// The engine's own sends that may be heard without the network: a subscription to one is played from
    /// what its thread fills, and goes back to the network when that is gone. One that is played from
    /// the other way changes over with no gap, as a new session does for one that plays.
    pub fn set_hears(&mut self, offers: Vec<HearOffer>) {
        self.listen.set_offers(&offers);
        self.hears = offers;
        let mut again = Vec::new();
        for (id, held) in &mut self.held {
            held.hear = pick_hear(&self.hears, &held.stream, held.second.is_some());
            let wanted = held.hear.as_ref().map(|o| o.generation);
            let playing = held.session.as_ref().map(Session::hears);
            let Some(mut action) = held
                .join
                .clone()
                .filter(|_| playing.is_some_and(|p| p != wanted))
            else {
                continue;
            };
            if let Action::Join { over_running, .. } = &mut action {
                *over_running = true;
            }
            again.push((*id, action, held.want.clone()));
        }
        for (id, action, map) in again {
            if let Err(line) = self.apply(&action, Some(map)) {
                self.notes.push((id, line));
            }
        }
    }

    /// Who listens in the browser to the engine's own sends ([`crate::listen`]): the page's
    /// listener's, told of the sends at each [`Runner::set_hears`].
    pub fn set_listen(&mut self, listen: Arc<crate::listen::Listen>) {
        self.listen = listen;
    }

    fn hear_for(&self, stream: &StreamInfo, two: bool) -> Option<HearOffer> {
        pick_hear(&self.hears, stream, two)
    }

    /// Identify's tone: sounds on `outputs` of the engine's card (from 0, those nothing is routed to), or, with
    /// None, not at all. Asked at every pass; the tone is kept up, and ended with the card.
    pub fn set_identify(&mut self, outputs: Option<Vec<usize>>) {
        let now_ns = local_now_ns();
        let Some((sink, _)) = self.cards.both(0) else {
            self.tone = None;
            return;
        };
        let same = |tone: &Tone, outputs: &Vec<usize>| tone.outputs == *outputs;
        match (outputs.filter(|o| !o.is_empty()), self.tone.take()) {
            (Some(outputs), Some(mut tone)) if same(&tone, &outputs) => {
                tone.keep(now_ns);
                self.tone = Some(tone);
            }
            (Some(outputs), old) => {
                if let Some(old) = old {
                    old.end(sink);
                }
                self.tone = Tone::add(sink, &outputs, now_ns);
            }
            (None, Some(old)) => old.end(sink),
            (None, None) => {}
        }
    }

    fn end_tone(&mut self) {
        if let (Some(tone), Some((sink, _))) = (self.tone.take(), self.cards.both(0)) {
            tone.end(sink);
        }
    }

    /// Whether Identify's tone sounds.
    pub fn identifying(&self) -> bool {
        self.tone.is_some()
    }

    pub fn set_delays(&mut self, delays: BTreeMap<u32, u32>) {
        for (id, held) in &mut self.held {
            let us = delays.get(id).copied();
            if held.delay.us != us {
                held.delay = Delay::of(us);
                held.plays.values_mut().for_each(|p| p.asked = true);
            }
        }
        self.delays = delays;
    }

    /// Takes in which feeds the mixers have begun, for all that is played, before anything is decided.
    fn look(&mut self) {
        let left = self.leaving.iter_mut().map(|(_, h)| h);
        for (block, play) in self
            .held
            .values_mut()
            .chain(left)
            .flat_map(|h| &mut h.plays)
        {
            if let Some((_, table)) = self.cards.both(*block) {
                play.look(table);
            }
        }
    }

    /// What was left and is still heard on outputs given to others: each stream, its second path's, and for
    /// how long, in ms.
    pub fn left_heard(&self, now_ns: i64) -> Vec<(StreamInfo, Option<StreamInfo>, u64)> {
        let left = self.leaving.iter().map(|(_, h)| {
            let ms = now_ns.saturating_sub(h.started_ns).max(0) / 1_000_000;
            (h.stream.clone(), h.second.clone(), ms as u64)
        });
        left.collect()
    }

    /// Those of [`Runner::left_heard`] for which `ends` says so are silent now: who sends to their address may
    /// be another device.
    pub fn end_left(&mut self, ends: impl Fn(&StreamInfo) -> bool) {
        let now_ns = local_now_ns();
        for (_, held) in &mut self.leaving {
            if ends(&held.stream) {
                remove_feeds(&mut self.cards, held, now_ns);
            }
        }
        self.leaving.retain(|(_, h)| h.is_played());
    }

    /// Join: stop any session this id has (removing its feed, which fades), start a new one, add
    /// its feed with feed_map. Refeed: replace a running session's feed with one on the current
    /// map; nothing for a join still held for PTP or without a session. An error is something to
    /// say; whether the join went ahead (on the stream's clock, say) shows in the reports. A Join
    /// that cannot go ahead is kept as failed, so the resolver joins it again; an action for a
    /// subscription gone from the patch (no feed_map) leaves nothing of it.
    pub fn apply(
        &mut self,
        action: &Action,
        feed_map: Option<Vec<Option<u16>>>,
    ) -> Result<(), String> {
        let (id, stream, second, wait_for_ptp_ms, stream_clock, take, over) = match action {
            Action::Join {
                id,
                stream,
                second,
                wait_for_ptp_ms,
                stream_clock,
                listen,
                watch,
                from,
                over_running,
            } => (
                *id,
                stream,
                second,
                *wait_for_ptp_ms,
                *stream_clock,
                (*listen, *watch, *from),
                *over_running,
            ),
            Action::Leave { id } => {
                self.beside.remove(id);
                self.leave_minding(*id);
                return Ok(());
            }
            Action::Beside { id, stream } => {
                self.listen_beside(*id, stream.as_ref());
                return Ok(());
            }
            Action::Refeed { id } => return self.refeed(*id, feed_map),
            Action::Watch { id, on } => {
                if let Some(held) = self.held.get_mut(id) {
                    held.watch = *on;
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        let feed_map = feed_map.map(|map| only_sent(map, stream));
        // What plays on until the new session sounds: the session that ran, with its feed (or,
        // while that waits for room in the mixer, those before it). Anything else leaves below,
        // which removes its feeds: a feed whose Held is only dropped plays on for good.
        let ports = unicast_ports(stream, second.as_ref());
        let shares = |h: &Held| h.is_at_one_of(&ports);
        let goes_on = over && feed_map.as_ref().is_some_and(|m| self.fits(m).is_ok());
        let playing = |h: &Held| h.session.is_some() && h.is_played();
        let mut old = match self.held.get(&id) {
            Some(h) if goes_on && playing(h) && !shares(h) => self.held.remove(&id),
            _ => None,
        };
        let known = old.as_ref().or(self.held.get(&id));
        let known = known.filter(|h| h.is_at(stream, second.as_ref()));
        // Unless the device is announced from there now: it has got another address.
        let is_its = |a: Ipv4Addr| {
            let mut paths = std::iter::once(stream).chain(second.as_ref());
            paths.any(|s| s.source.unwrap_or(s.origin) == a)
        };
        let not_its = known.and_then(|h| h.not_its).filter(|(a, _)| !is_its(*a));
        self.leave_minding(id);
        self.free_ports(&ports, local_now_ns());
        // What it played goes on first where there is no room for all it is to play now: only
        // of the same stream, and only as far as it is still asked for (see `decide`).
        let left = match &old {
            Some(old) => Some(Left {
                stream: stream.name.clone(),
                map: old.map.clone(),
                waits: old.waits,
            }),
            None => self.left.remove(&id).filter(|l| l.stream == stream.name),
        };
        let Some(want) = feed_map else {
            return Ok(());
        };
        if let Err(why) = self.fits(&want) {
            self.hold_failed(id, stream, &why, want, left);
            return Err(why);
        }
        // Under PtpPolicy::Never a stream that names PTP is received as one that does not: no
        // domain (so no clock is asked for, now or in the reports) and on its own packets.
        let never = self.ptp_policy == PtpPolicy::Never;
        let domain = ptp_domain(stream, self.domain).filter(|_| !never);
        let stream_clock = stream_clock || never;
        let mut held = Held::new(stream, want, domain, stream_clock);
        held.go_on(left);
        held.second = second.clone();
        held.delay = Delay::of(self.delays.get(&id).copied());
        held.hear = self.hear_for(&held.stream, held.second.is_some());
        held.join = Some(action.clone());
        (held.listening, held.watch, held.from) = take;
        held.not_its = not_its;
        let listen = held.listening;
        let waited = old.as_ref().and_then(|h| h.waiting.as_ref());
        let waited = waited.map(|w| w.wait_ns);
        if let Some(old) = old.as_mut() {
            // What it has played goes on counting: it plays on.
            held.plays = std::mem::take(&mut old.plays);
            held.played_ms = old.played_ms;
            held.counted_ns = old.counted_ns;
            held.old_ports = old.unicast_ports();
            held.replaced = std::mem::take(&mut old.replaced);
            let number = old.session_number;
            held.replaced
                .extend(old.session.take().map(|s| (number, s)));
        }
        let (ptp, ptp_error) = match held.domain.map(|d| self.ptp_service(d)) {
            Some(Ok(service)) => (Some(service), None),
            Some(Err(e)) => (None, Some(format!("{e}; timed by the stream's clock"))),
            None => (None, None),
        };
        let locked = ptp.as_ref().is_some_and(|p| p.clock().is_some());
        // Not over a session that plays, nor to listen: nothing is timed yet.
        let waits = !listen && held.replaced.is_empty();
        let hold = waits && !stream_clock && ptp.is_some() && !locked && wait_for_ptp_ms > 0;
        // One that played nothing leaves the room to those of this pass that did and are still
        // to start; it is tried at the end of the pass.
        let after = waits
            && !plays(&held.map)
            && (!self.left.is_empty()
                || self
                    .held
                    .values()
                    .any(|h| h.session.is_none() && plays(&h.map)));
        let started = if hold {
            let wait_ns =
                i64::try_from(wait_for_ptp_ms.saturating_mul(1_000_000)).unwrap_or(i64::MAX);
            held.wait_until_ns = Some(local_now_ns().saturating_add(wait_ns));
            Ok(())
        } else if after {
            let now_ns = local_now_ns();
            held.no_room = Some(NoRoom {
                since_ns: now_ns,
                again_ns: now_ns,
            });
            Ok(())
        } else {
            let interfaces = self.interfaces();
            let retry = self.second_retry_ns;
            let cards = &mut self.cards;
            start(interfaces, cards, ptp, &mut held, local_now_ns(), retry)
        };
        // Beside one that plays there is memory for it, or it is not opened.
        let failed = match &started {
            Err(why) => why.as_str(),
            Ok(()) => NO_MEMORY_BESIDE,
        };
        if let (Some(mut old), true) = (old, held.session.is_none()) {
            // It could not be opened: what plays goes on, for as long as nobody says otherwise.
            if old.want != held.want {
                (old.want, old.waits) = (held.want, None);
            }
            old.session = held.replaced.pop().map(|(_, session)| session);
            (old.replaced, old.plays) = (held.replaced, held.plays);
            old.plays.values_mut().for_each(|p| p.asked = true);
            old.watch = held.watch;
            let (least, most) = self.second_retry_ns;
            let wait_ns = waited.map_or(least, |w| w.saturating_mul(2).clamp(least, most));
            old.waiting = Some(Waiting {
                action: action.clone(),
                why: failed.to_string(),
                at_ns: local_now_ns().saturating_add(wait_ns),
                wait_ns,
            });
            self.held.insert(id, old);
            let line = format!("{failed}; what plays goes on, and it is tried again");
            return waited.map_or(Err(line), |_| Ok(()));
        }
        self.held.insert(id, held);
        combine([started, ptp_error.map_or(Ok(()), Err)])
    }

    /// A new feed from the same running session on the current map. The feed it replaces plays
    /// on until the new one sounds (see [`Play`]): an output on both keeps its audio.
    /// The change may wait for a later report (see `settle`).
    fn refeed(&mut self, id: u32, feed_map: Option<Vec<Option<u16>>>) -> Result<(), String> {
        let Some(want) = feed_map else {
            self.leave(id);
            return Ok(());
        };
        let others_first = self.silent_waits();
        let Some(held) = self.held.get_mut(&id) else {
            return Ok(());
        };
        let want = only_sent(want, &held.stream);
        let asked = held.want != want;
        if asked {
            (held.want, held.waits) = (want, None);
            if held.session.is_none() {
                held.map = stays(&held.map, &held.want);
            }
        }
        // A join held for PTP or for room, or failed, reads the map when its session starts.
        if let Some(no_room) = held.no_room.as_mut() {
            no_room.again_ns = local_now_ns();
        }
        settle(&mut self.cards, held, &others_first, asked, local_now_ns())
    }

    fn listen_beside(&mut self, id: u32, stream: Option<&StreamInfo>) {
        self.beside.remove(&id);
        if let Some(stream) = stream {
            self.beside.insert(id, (stream.clone(), Ear::default()));
        }
    }

    /// After `apply` panicked on this action: leaves nothing the resolver cannot mend. A Join or
    /// Refeed becomes a failed join (reported, so the resolver joins it again); a Leave leaves.
    pub fn abandon(&mut self, action: &Action, why: String) {
        match action {
            Action::Join { id, stream, .. } => {
                self.leave(*id);
                self.held.insert(*id, Held::failed(stream, &why));
            }
            Action::Leave { id } => self.leave(*id),
            Action::Refeed { id } => {
                if let Some(held) = self.held.get_mut(id) {
                    remove_feeds(&mut self.cards, held, local_now_ns());
                    held.session = None;
                    held.wait_until_ns = None;
                    held.plays.values_mut().for_each(|p| p.pending = false);
                    held.failed = Some(why);
                }
            }
            _ => {}
        }
    }

    /// Tries again each join that could not be opened over a session that plays, once it is due;
    /// not while another waits for the memory it has just given up ([`comes_back`]).
    fn try_waiting(&mut self, now_ns: i64) {
        if self.held.values().any(|h| comes_back(h, now_ns)) {
            return;
        }
        let due: Vec<(u32, Action, Vec<Option<u16>>)> = self
            .held
            .iter()
            .filter_map(|(id, h)| {
                let w = h.waiting.as_ref().filter(|w| now_ns >= w.at_ns)?;
                Some((*id, w.action.clone(), h.want.clone()))
            })
            .collect();
        for (id, action, map) in due {
            if let Err(line) = self.apply(&action, Some(map)) {
                self.notes.push((id, line));
            }
        }
    }

    /// One Report per subscription the runner holds a join for: with a session, held for a PTP
    /// lock, or failed. A held join starts here once its clock locks or its wait is over, and a
    /// feed the sink was too busy for is added again. `now_ns` is Paradiso's local clock
    /// (`net::local_now_ns`), the one the sessions stamp packets with.
    pub fn reports(&mut self, now_ns: i64) -> Vec<(u32, Report)> {
        if !self.cards.0.is_empty() {
            self.left.clear();
        }
        self.try_waiting(now_ns);
        self.look();
        self.mind_off(now_ns);
        self.trim_all(now_ns);
        let mut reports = Vec::with_capacity(self.held.len());
        self.samples.clear();
        let interfaces = self.interfaces();
        let retry = self.second_retry_ns;
        let others_first = self.silent_waits();
        // Whether any waits for memory.
        let needed = self
            .held
            .values()
            .any(|h| h.no_room.is_some() || h.waits.is_some());
        // Those that played and start again come first; while one of them waits for the memory it
        // has just given up, which is back once its feed has faded, no other takes it.
        let mut reserved = false;
        let mut order: Vec<(&u32, &mut Held)> = self.held.iter_mut().collect();
        order.sort_by_key(|(_, h)| !comes_back(h, now_ns));
        for (id, held) in order {
            let back = comes_back(held, now_ns);
            let ptp = held
                .domain
                .and_then(|d| self.ptp.get(&d))
                .map(|c| c.service.clone());
            let cards = &mut self.cards;
            let can_play = cards.can_play(&held.want);
            if let (Some(until), true) = (held.wait_until_ns, can_play) {
                let locked = ptp.as_ref().is_some_and(|p| p.clock().is_some());
                if locked || now_ns >= until {
                    let started = start(interfaces, cards, ptp.clone(), held, now_ns, retry);
                    note(&mut self.notes, *id, held, started);
                }
            }
            if held.listening {
                held.ear.read(now_ns);
            } else {
                held.look(interfaces, now_ns);
            }
            let woken = mind_idle(cards, held, needed, reserved, &others_first, now_ns);
            note(&mut self.notes, *id, held, woken);
            // More of the newest map than what played before goes on first (`replace_session`).
            let rest = held.session.is_some() && held.waits.is_none() && held.map != held.want;
            let due = rest || held.waits.is_some_and(|w| now_ns >= w.again_ns);
            if due && !reserved && can_play {
                let settled = settle(cards, held, &others_first, false, now_ns);
                note(&mut self.notes, *id, held, settled);
            }
            if let (Some(no_room), true) = (held.no_room, can_play) {
                if held.session.is_none() && now_ns >= no_room.again_ns && (back || !reserved) {
                    let started = start(interfaces, cards, ptp.clone(), held, now_ns, retry);
                    note(&mut self.notes, *id, held, started);
                }
            }
            reserved |= comes_back(held, now_ns);
            if can_play && !reserved {
                let retried = retry_both(interfaces, cards, ptp.clone(), held, now_ns, retry);
                note(&mut self.notes, *id, held, retried);
            }
            held.look_at_senders(now_ns);
            // One on both paths in the place of one on a single unicast path (`retry_both`), which may still
            // get what is sent there.
            let long = now_ns.saturating_sub(held.started_ns) >= OUTGOING_NS;
            if held.session.is_some() && long && held.shares_a_port() {
                remove_feeds(cards, held, now_ns);
            }
            if held.session.is_some() {
                let driven = drive_all(cards, held, &others_first, false, now_ns);
                note(&mut self.notes, *id, held, driven);
                held.let_sessions_go();
                keep_memory(held);
            }
            let (mut report, sample) = report(cards, held, ptp.as_deref(), now_ns);
            if let Some(said) = delay::mind(held, &report, &sample, now_ns) {
                self.notes.push((*id, said));
            }
            report.beside = window_beside(&mut self.beside, *id, interfaces.first, now_ns);
            reports.push((*id, report));
            self.samples.push((*id, sample));
        }
        self.mind_room(now_ns);
        reports.sort_by_key(|(id, _)| *id);
        self.samples.sort_by_key(|(id, _)| *id);
        self.say_waits(now_ns);
        reports
    }

    /// An output that is switched off is to be silent soon, however full the mixer is, and none that is to be
    /// played silent for it. Where the feeds that are heard there and on others are more than there is room to
    /// split, one of silence takes the outputs ([`Hush`]), before anything else is added. Its place is that of
    /// a feed that waits for a stream that does not come; without one, an old one gives way before long
    /// ([`Runner::gives_way`]).
    fn mind_off(&mut self, now_ns: i64) {
        let blocks: Vec<usize> = self.cards.0.keys().copied().collect();
        for block in blocks {
            let mut off = self.cards.4.remove(&block).unwrap_or_default();
            let Some((sink, table)) = self.cards.both(block) else {
                continue;
            };
            off.hush = off.hush.take_if(|h| h.waits(sink, table, now_ns));
            if off.hush.is_none() {
                let left = self.leaving.iter().map(|(_, h)| h);
                let all = self.held.values().chain(left);
                let plays: Vec<&Play> = all.filter_map(|h| h.plays.get(&block)).collect();
                let heard: Vec<Vec<usize>> = plays.iter().flat_map(|p| p.off(table)).collect();
                let places: usize = plays.iter().map(|p| p.places()).sum();
                let free = MAX_FEEDS.saturating_sub(sink.feeds());
                off.since_ns = (heard.len() > free).then(|| off.since_ns.unwrap_or(now_ns));
                if off.since_ns.is_some() {
                    let outputs = heard.into_iter().flatten().collect();
                    off.hush = Hush::add(sink, table, &outputs, now_ns);
                    if off.hush.is_some() {
                        off.since_ns = None;
                    } else if places >= MAX_FEEDS {
                        let absent = |h: &&mut Held| {
                            let play = h.plays.get(&block);
                            play.is_some_and(|p| p.waits_for(h.session_number))
                                && h.quiet(now_ns).contains(&h.session_number)
                        };
                        // The one that has not come for longest: another may be about to.
                        let waits = self.held.values_mut().filter(absent);
                        let play = waits.min_by_key(|h| h.started_ns);
                        if let Some(play) = play.and_then(|h| h.plays.get_mut(&block)) {
                            play.gives_back_place(sink);
                        }
                    }
                }
            }
            self.cards.4.insert(block, off);
        }
    }

    /// Where what is to play an output has found no room in this pass, what is heard there gives way: it
    /// would wait for that for ever. For want of memory all of it does; in a full mixer, where any place
    /// will do, as few as are needed ([`Runner::gives_way`]).
    fn mind_room(&mut self, now_ns: i64) {
        self.cards.3.iter_mut().for_each(|o| o.no_room = false);
        for held in self.held.values() {
            if held.no_room.is_none() && held.waits.is_none() {
                continue;
            }
            for (o, _) in held.want.iter().enumerate().filter(|(_, c)| c.is_some()) {
                if let Some(output) = self.cards.3.get_mut(o) {
                    output.no_room = true;
                }
            }
        }
        if self.cards.3.iter().any(|o| o.no_room) {
            self.trim_all(now_ns);
        }
        let blocks: Vec<usize> = self.cards.0.keys().copied().collect();
        for block in blocks {
            while let Some(number) = self.gives_way(block, now_ns) {
                let left = self.leaving.iter_mut().map(|(_, h)| h);
                for held in self.held.values_mut().chain(left) {
                    let both = self.cards.both(block);
                    let Some(((sink, table), play)) = both.zip(held.plays.get_mut(&block)) else {
                        continue;
                    };
                    let gone = play.gives_way(number, sink, table, now_ns);
                    held.have_gone(gone);
                }
            }
        }
        self.leaving.retain(|(_, h)| h.is_played());
    }

    /// The feed that gives its place in the mixer of `block` to one that waits for it, by its number: only
    /// if more wait than places are free or are getting free, and only to those whose stream comes, so that
    /// they can begin. It is one that is heard where something else is chosen, on the fewest outputs that
    /// would stay silent, which are those that are not to be played by one that waits. None: none is to
    /// go, or what is heard is what is chosen everywhere.
    fn gives_way(&self, block: usize, now_ns: i64) -> Option<u64> {
        let held = self.held.iter().map(|(id, h)| (Some(*id), h));
        let left = self.leaving.iter().map(|(_, h)| (None, h));
        let all: Vec<(Option<u32>, &Held, &Play)> = held
            .chain(left)
            .filter_map(|(id, h)| Some((id, h, h.plays.get(&block)?)))
            .collect();
        let comes = |h: &Held| h.session.is_some() && !h.quiet(now_ns).contains(&h.session_number);
        let begins = |h: &Held, p: &Play| p.waits_for_room(now_ns) && comes(h);
        let wait = all.iter().filter(|(_, h, p)| begins(h, p));
        let wait: BTreeSet<u32> = wait.filter_map(|(id, ..)| *id).collect();
        // All that is switched off takes one place, for a moment, and before what waits. So do splits.
        let off = self.cards.4.get(&block).and_then(|off| off.since_ns);
        let off = off.is_some_and(|since| now_ns.saturating_sub(since) >= play::ROOM_NS)
            || all.iter().any(|(_, _, p)| p.split_waits(now_ns));
        let needed = wait.len().max(usize::from(off));
        let places: usize = all.iter().map(|(_, _, p)| p.places()).sum();
        if needed == 0 || places + needed <= MAX_FEEDS {
            return None;
        }
        let from = block * BLOCK_OUTPUTS;
        let table = self.cards.3.get(from..)?;
        let old = all.iter().flat_map(|(id, h, p)| {
            p.old_ones().filter_map(|feed| {
                let heard: Vec<usize> = feed.heard_on(table).collect();
                let chosen = |o: &usize| {
                    let want = h.want.get(from + o).copied().flatten();
                    id.is_some() && table[*o].wanted == *id && feed.map[*o] == want
                };
                let silent = |o: &&usize| table[**o].wanted.is_some_and(|by| !wait.contains(&by));
                let silent = heard.iter().filter(silent).count();
                // What is switched off there is silent with it.
                let other = heard.iter().all(|o| table[*o].wanted.is_some());
                let cost = (silent, other, heard.len(), feed.number);
                (!heard.iter().any(chosen)).then_some(cost)
            })
        });
        old.min().map(|(.., number)| number)
    }

    /// Lets go of what is not heard any more, or is not to be: what is still heard on an output given to
    /// another stays until that one has begun there, but not where nobody is to play it, where its successor
    /// finds no room beside it ([`Runner::mind_room`]), or where its own stream has stopped.
    fn trim_all(&mut self, now_ns: i64) {
        let left = self.leaving.iter_mut().map(|(_, h)| h);
        for held in self.held.values_mut().chain(left) {
            settle_feeds(&mut self.cards, held, now_ns);
            trim_feeds(&mut self.cards, held, now_ns);
        }
        self.leaving.retain(|(_, h)| h.is_played());
    }

    /// What is heard on outputs whose choice is not there yet.
    pub fn still_heard(&self, now_ns: i64) -> Vec<StillHeard> {
        let held = self.held.iter().map(|(id, h)| (Some(*id), h));
        let left = self.leaving.iter().map(|(_, h)| (None, h));
        let mut all = Vec::new();
        for (id, held) in held.chain(left) {
            let quiet = held.quiet(now_ns);
            for (block, play) in &held.plays {
                let from = block * BLOCK_OUTPUTS;
                let table = self.cards.3.get(from..).unwrap_or_default();
                let newest = play.feed.as_ref().map(|f| f.number);
                for feed in play.feeds().filter(|f| !quiet.contains(&f.source.session)) {
                    let chosen = |o: usize| {
                        let want = held.want.get(from + o).copied().flatten();
                        Some(feed.number) == newest && feed.map[o] == want
                    };
                    let told = feed.heard_on(table).filter_map(|o| {
                        let own = id.is_some() && table[o].wanted == id;
                        (table[o].wanted.is_some() && !(own && chosen(o)))
                            .then_some((own, from + o))
                    });
                    let (own, others): (Vec<_>, Vec<_>) = told.partition(|(own, _)| *own);
                    for (own, told) in [(true, own), (false, others)] {
                        if !told.is_empty() {
                            all.push(StillHeard {
                                name: held.stream.name.clone(),
                                from: held.stream.origin,
                                outputs: told.into_iter().map(|(_, o)| o).collect(),
                                own,
                            });
                        }
                    }
                }
            }
        }
        all
    }

    /// Whether a new session's feed waits for the mixer: the room that comes is its before any
    /// change's, or changes that go on would keep it silent (or, in place of another session,
    /// on that one, which may have nothing more to play).
    ///
    /// Not one whose stream does not come: it would hold up every change for as long.
    fn silent_waits(&self) -> BTreeSet<usize> {
        let now_ns = local_now_ns();
        let comes = |h: &&Held| !h.quiet(now_ns).contains(&h.session_number);
        let plays = |h: &Held| {
            let number = h.session_number;
            let waits = move |p: &Play| p.pending && p.feeds().all(|f| f.source.session != number);
            let blocks = h.plays.iter().filter(move |(_, p)| waits(p));
            blocks.map(|(block, _)| *block).collect::<Vec<_>>()
        };
        self.held.values().filter(comes).flat_map(plays).collect()
    }

    /// Says that a subscription waits for room in the mixer: the first time in a line, and how
    /// often after that in one more, once it has not waited for WAITS_OVER_NS.
    fn say_waits(&mut self, now_ns: i64) {
        for (id, held) in self.held.iter_mut() {
            let full = held.plays.values_mut();
            let new = full.map(|p| std::mem::take(&mut p.mixer_full)).sum();
            if new > 0 && !self.waits.contains_key(id) {
                let why = AddError::Full;
                self.notes.push((*id, format!("waits for room: {why}")));
                self.waits.insert(*id, (new - 1, now_ns));
            } else if let Some((more, last_ns)) = self.waits.get_mut(id) {
                *more = more.saturating_add(new);
                let waits = |p: &Play| p.pending;
                if new > 0 || held.plays.values().any(waits) {
                    *last_ns = now_ns;
                }
            }
        }
        let (held, notes) = (&self.held, &mut self.notes);
        self.waits.retain(|id, (more, last_ns)| {
            let goes_on = now_ns.saturating_sub(*last_ns) < WAITS_OVER_NS;
            if !goes_on && *more > 0 && held.contains_key(id) {
                notes.push((
                    *id,
                    format!("waited for room {more} times more; it has room now"),
                ));
            }
            goes_on
        });
    }

    /// What each session and its player have counted now, starting nothing (a join held for a
    /// PTP lock stays held, a feed the sink was busy for is not added): for the last counts on
    /// the way down.
    pub fn samples(&mut self) -> Vec<(u32, Sample)> {
        let now_ns = local_now_ns();
        let ptp = &self.ptp;
        let cards = &self.cards;
        self.held
            .iter_mut()
            .map(|(id, held)| {
                let service = held
                    .domain
                    .and_then(|d| ptp.get(&d))
                    .map(|c| c.service.clone());
                (*id, report(cards, held, service.as_deref(), now_ns).1)
            })
            .collect()
    }

    /// What each session and its player had counted at the last `reports`, one per report:
    /// for the core, before it is given the reports.
    pub fn take_samples(&mut self) -> Vec<(u32, Sample)> {
        std::mem::take(&mut self.samples)
    }

    /// How many errors the sink got over ([`Sink::passing_errors`]); None without one.
    pub fn output_errors(&self) -> Option<u64> {
        self.cards.get(0).map(|s| s.passing_errors())
    }

    /// The sink's notice ([`Sink::notice`]): not fatal, the sink is kept.
    pub fn notice(&self) -> Option<String> {
        self.cards.get(0).and_then(|s| s.notice())
    }

    /// Drops the sink if it has failed (it was unplugged, its stream must be rebuilt): the
    /// failure, once. Cheap enough for every pass. Sessions outlive a sink: their feeds go onto
    /// the next.
    pub fn drop_failed(&mut self) -> Option<String> {
        let failure = self.cards.get(0).and_then(|s| s.failed())?;
        self.lose(0);
        self.device_error = Some(failure.clone());
        Some(failure)
    }

    /// Lets go of the sound device and opens it again at once (a virtual card whose count of
    /// outputs changed is made again with the new count): the sessions go on, and their feeds
    /// are added to the new one. True when it opened.
    /// [`Runner::reopen_device`] for a virtual card that is to have `outputs`, once for each
    /// count asked (a card that fails to be made is not made again at every pass: the device's
    /// own retries go on). None when it was already tried for that count.
    pub fn reopen_device_for(&mut self, outputs: usize) -> Option<bool> {
        if self.remade_for == Some(outputs) && self.outputs() != Some(outputs) {
            return None;
        }
        self.remade_for = Some(outputs);
        Some(self.reopen_device())
    }

    pub fn reopen_device(&mut self) -> bool {
        self.stop_card();
        self.lose(0);
        self.open();
        self.device_present()
    }

    /// Removes every feed from the engine's card, waiting for their fades (at most FADE_WAIT).
    /// Those on other devices play on.
    fn stop_card(&mut self) {
        self.end_tone();
        self.cards.end_hush(0);
        let (now_ns, Some((sink, table))) = (local_now_ns(), self.cards.both(0)) else {
            return;
        };
        let left = self.leaving.iter_mut().map(|(_, h)| h);
        for held in self.held.values_mut().chain(left) {
            held.play(0).end(sink, table, now_ns);
        }
        let began = std::time::Instant::now();
        loop {
            sink.collect();
            if sink.feeds() == 0 || began.elapsed() >= FADE_WAIT {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Opens the sound device if there is none (the engine asks every RETRY_MS): true when it
    /// was opened now.
    pub fn open_if_missing(&mut self) -> bool {
        if self.device_present() {
            return false;
        }
        self.open();
        self.device_present()
    }

    /// drop_failed then open_if_missing: true when the presence changed.
    pub fn check_device(&mut self) -> bool {
        let before = self.device_present();
        let failure = self.drop_failed();
        if !self.device_present() {
            self.open();
            if let (Some(failure), Some(open)) = (&failure, &self.device_error) {
                if failure != open {
                    self.device_error = Some(format!("{failure} (opening again: {open})"));
                }
            }
        }
        before != self.device_present()
    }

    /// Lines a start or a feed made in `reports` had to say (such as outputs the device lacks),
    /// which nothing could return then: (subscription, line), oldest first. Failures are not
    /// here; they are in the reports.
    pub fn take_notes(&mut self) -> Vec<(u32, String)> {
        std::mem::take(&mut self.notes)
    }

    /// Plays from now on the outputs of `block` (1 and on; 0 is the engine's card, opened by the
    /// runner itself) on this sound device; None: it is gone, or let go of. The subscriptions with
    /// outputs there keep their sessions, and sound on it as soon as there is one again.
    /// Answers the device it takes the place of, its feeds fading: close it once they have.
    pub fn set_card(&mut self, block: usize, sink: Option<Box<dyn Sink>>) -> Option<Box<dyn Sink>> {
        if block == 0 {
            return None;
        }
        self.offer_others();
        let now_ns = local_now_ns();
        self.cards.end_hush(block);
        if let Some((old, table)) = self.cards.both(block) {
            let left = self.leaving.iter_mut().map(|(_, h)| h);
            let all = self.held.values_mut().chain(left);
            for play in all.filter_map(|h| h.plays.get_mut(&block)) {
                play.end(old, table, now_ns);
            }
        }
        let old = self.lose(block);
        if let Some(sink) = sink {
            self.cards.0.insert(block, sink);
            self.cards.2.insert(block, local_now_ns());
        }
        old
    }

    /// The engine has other sound devices than its card: from now on one that is away, the card
    /// too, is only silent.
    pub fn offer_others(&mut self) {
        self.cards.1 = true;
    }

    /// The sound devices of [`Runner::set_card`] that have failed since they were last asked for,
    /// why, and the device itself, to be closed. What plays on the others is not touched.
    pub fn cards_failed(&mut self) -> Vec<(usize, String, Box<dyn Sink>)> {
        let others = self.cards.0.iter().filter(|(block, _)| **block > 0);
        let failed: Vec<(usize, String)> = others
            .filter_map(|(block, sink)| Some((*block, sink.failed()?)))
            .collect();
        let lost = failed.into_iter();
        lost.filter_map(|(block, why)| Some((block, why, self.lose(block)?)))
            .collect()
    }

    /// The device of `block` is gone, with the feeds on it.
    fn lose(&mut self, block: usize) -> Option<Box<dyn Sink>> {
        let lost = self.cards.0.remove(&block);
        let table = self.cards.3.iter_mut().skip(block * BLOCK_OUTPUTS);
        table.take(BLOCK_OUTPUTS).for_each(Output::lost);
        self.cards.4.remove(&block);
        let left = self.leaving.iter_mut().map(|(_, h)| h);
        for held in self.held.values_mut().chain(left) {
            if held.plays.contains_key(&block) {
                held.play_anew(block);
                held.let_sessions_go();
                keep_memory(held);
            }
        }
        lost
    }

    /// Whether a map can be played: why not, if it can't.
    fn fits(&self, map: &[Option<u16>]) -> Result<(), String> {
        if plays_elsewhere(map) || (self.cards.1 && !self.device_present()) {
            return Ok(());
        }
        let channels = self.outputs().ok_or("no output device")?;
        fit_map(map, channels).map(|_| ())
    }

    /// Lets go of the feeds the sink is done with.
    pub fn collect(&mut self) {
        self.cards.0.values_mut().for_each(|s| s.collect());
    }

    /// Removes every feed, waits for their fades until the sink has retired them (at most
    /// FADE_WAIT), stops the sessions.
    pub fn stop_all(&mut self) {
        self.end_tone();
        let now_ns = local_now_ns();
        let left = self.leaving.iter_mut().map(|(_, h)| h);
        for held in self.held.values_mut().chain(left) {
            remove_feeds(&mut self.cards, held, now_ns);
        }
        for block in 0..self.cards.3.len().div_ceil(BLOCK_OUTPUTS) {
            self.cards.end_hush(block);
        }
        let began = std::time::Instant::now();
        loop {
            self.collect();
            let done = self.cards.0.values().all(|s| s.feeds() == 0);
            if done || began.elapsed() >= FADE_WAIT {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.held.clear();
        self.leaving.clear();
        self.stop_lines();
        self.collect();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    // Without the feature `ptp` the tests that start PTP clocks are not built, nor is what
    // only they use.
    #![cfg_attr(not(feature = "ptp"), allow(unused_imports, dead_code))]
    mod delay;

    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    #[cfg(target_os = "linux")]
    use anyway_route_core::patch::{MapEntry, PathEntry, Subscription};
    #[cfg(target_os = "linux")]
    use anyway_route_core::resolve::{Resolver, Sighting};
    use anyway_stream::clock::ClockModel;
    use anyway_stream::net;
    use anyway_stream::proto::ptp::ClockIdentity;
    use anyway_stream::ptp_service::Serve;
    use anyway_stream::send_session::{SecondaryLeg, SendConfig, SendSession, Tone};
    use std::sync::atomic::AtomicU32;

    use super::*;
    use crate::sink::TestSink;

    const RATE: u32 = 48_000;
    /// 10 ms.
    const BLOCK: usize = 480;
    const LEVEL_DB: f64 = -20.0;
    const DEADLINE: Duration = Duration::from_secs(10);
    /// A card that came later than this has not judged what it played: the machine stood still.
    const LATE_MS: u64 = 40;

    /// The interface every test here opens sockets on: loopback (127.0.0.1), never a real
    /// interface; None, with a message on stderr, where multicast out of loopback is not heard.
    fn interface() -> Option<Ipv4Addr> {
        crate::discover::loopback()
    }

    /// A tone on both channels of a stream, sent from its own thread until stopped.
    struct Sender {
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
        stream: StreamInfo,
    }

    impl Sender {
        fn start(interface: Ipv4Addr, name: &str, group: Ipv4Addr, port: u16) -> Sender {
            let (tx, rx) = mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let stopping = stop.clone();
            let mut config = SendConfig::new(name, 2);
            config.destination = Some(group);
            config.port = port;
            let thread = std::thread::spawn(move || {
                let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
                let mut session =
                    SendSession::open(interface, config, None, model).expect("the sender opens");
                tx.send(session.stream().clone()).unwrap();
                let mut tone = Tone::new(1000.0, LEVEL_DB, RATE, 2);
                while !stopping.load(Ordering::Relaxed) {
                    session.send_next(&mut tone);
                }
            });
            let stream = rx.recv().expect("the sender started");
            Sender {
                stop,
                thread: Some(thread),
                stream,
            }
        }

        fn stop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    impl Drop for Sender {
        fn drop(&mut self) {
            self.stop();
        }
    }

    /// Renders a sink as a card would: a block for each 10 ms of real time.
    struct Card {
        sink: TestSink,
        began: Instant,
        blocks: u64,
        channels: usize,
        /// Everything rendered, interleaved.
        out: Vec<f32>,
        /// The most blocks that were due at once.
        latest: u64,
        /// How long each block took to render (us).
        took_us: Vec<u64>,
    }

    impl Card {
        fn new(sink: &TestSink, channels: usize) -> Card {
            // The sink plays at the card's time: its clock starts with the card.
            sink.start_clock_at(net::local_now_ns());
            Card {
                sink: sink.clone(),
                began: Instant::now(),
                blocks: 0,
                channels,
                out: Vec::new(),
                latest: 0,
                took_us: Vec::new(),
            }
        }

        /// Renders the blocks now due (waiting a moment if none is); returns how many samples came.
        fn run(&mut self) -> usize {
            let due = self.began.elapsed().as_millis() as u64 / 10;
            if due <= self.blocks {
                std::thread::sleep(Duration::from_millis(2));
                return 0;
            }
            self.latest = self.latest.max(due - self.blocks);
            let before = self.out.len();
            while self.blocks < due {
                let began = Instant::now();
                let block = self.sink.render(BLOCK);
                self.took_us.push(began.elapsed().as_micros() as u64);
                self.out.extend(block);
                self.blocks += 1;
            }
            self.out.len() - before
        }

        /// Renders until `blocks` more blocks have come.
        fn run_blocks(&mut self, blocks: usize) -> &[f32] {
            let start = self.out.len();
            while self.out.len() < start + blocks * BLOCK * self.channels {
                self.run();
            }
            &self.out[start..]
        }

        fn channel(samples: &[f32], channel: usize, channels: usize) -> Vec<f32> {
            samples
                .iter()
                .skip(channel)
                .step_by(channels)
                .copied()
                .collect()
        }
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |p, s| p.max(s.abs()))
    }

    fn opener(sink: &TestSink) -> SinkOpener {
        let sink = sink.clone();
        Box::new(move || Ok(Box::new(sink.clone()) as Box<dyn Sink>))
    }

    /// Each path's packets from this machine's own loopback address, where every test's senders
    /// are: a session starts at the join, with no listening first.
    fn known() -> [Option<Ipv4Addr>; 2] {
        [Some(Ipv4Addr::LOCALHOST); 2]
    }

    fn join(stream: &StreamInfo) -> Action {
        Action::Join {
            id: 1,
            stream: stream.clone(),
            second: None,
            wait_for_ptp_ms: 0,
            stream_clock: true,
            listen: false,
            watch: false,
            from: known(),
            over_running: false,
        }
    }

    fn report(runner: &mut Runner) -> Report {
        let reports = runner.reports(net::local_now_ns());
        assert_eq!(reports.len(), 1, "{reports:?}");
        assert_eq!(reports[0].0, 1);
        reports[0].1.clone()
    }

    /// Renders until the runner says subscription 1 plays.
    fn until_playing(runner: &mut Runner, card: &mut Card) {
        let began = Instant::now();
        while !report(runner).playing {
            assert!(began.elapsed() < DEADLINE, "never played");
            card.run();
        }
    }

    /// The resolver's rule 26 on real sockets: beside what plays it is told who sends at another
    /// address, over a join made again, until that is not asked any more or the stream is left; and
    /// nothing is lost of what plays.
    #[test]
    fn another_address_is_listened_to_beside_what_plays() {
        let Some(interface) = interface() else { return };
        let of = |name: &str, last, port| {
            Sender::start(interface, name, Ipv4Addr::new(239, 69, 251, last), port)
        };
        let plays = of("anyway-route runner plays", 41, 5141);
        let beside = of("anyway-route runner beside", 42, 5142);
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let mut card = Card::new(&sink, 2);
        let map = Some(vec![Some(0), None]);
        runner.apply(&join(&plays.stream), map.clone()).unwrap();
        until_playing(&mut runner, &mut card);
        assert_eq!(report(&mut runner).beside, None);
        let ask = |stream| Action::Beside { id: 1, stream };
        let hears = |r: &Report, n| {
            let w = r.beside.as_ref().filter(|w| w.number >= n);
            w.is_some_and(|w| w.heard.iter().any(|h| h.from == interface && h.is_steady()))
        };
        let there = Some(beside.stream.clone());
        runner.apply(&ask(there), None).unwrap();
        let r = until_report(&mut runner, &mut card, "windows beside", |r| hears(r, 3));
        assert!(r.playing);
        assert_eq!(r.counters[0], 0, "it lost packets: {r:?}");
        // The join made again.
        runner.apply(&join(&plays.stream), map.clone()).unwrap();
        until_report(&mut runner, &mut card, "beside a new join", |r| {
            r.playing && hears(r, 1)
        });
        runner.apply(&ask(None), None).unwrap();
        assert_eq!(report(&mut runner).beside, None);
        runner
            .apply(&ask(Some(beside.stream.clone())), None)
            .unwrap();
        runner.apply(&Action::Leave { id: 1 }, None).unwrap();
        runner.apply(&join(&plays.stream), map).unwrap();
        assert_eq!(report(&mut runner).beside, None);
    }

    /// The resolver's rule 21 on real sockets: listening tells who sends, and so does a look at a
    /// session that is watched, without a packet lost to it; a join for one sender leaves
    /// another's packets out. (127.0.0.2 is an address of loopback on Linux only.)
    #[cfg(target_os = "linux")]
    #[test]
    fn listening_tells_who_sends_and_a_join_for_one_sender_hears_only_that_one() {
        let Some(interface) = interface() else { return };
        let group = Ipv4Addr::new(239, 69, 251, 9);
        let mut sender = Sender::start(interface, "anyway-route runner looked at", group, 5119);
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let map = Some(vec![Some(0), None]);
        let with = |listens, watches, only: Option<Ipv4Addr>| {
            let mut action = join(&sender.stream);
            if let Action::Join {
                listen,
                watch,
                from,
                ..
            } = &mut action
            {
                (*listen, *watch, *from) = (listens, watches, [only, None]);
            }
            action
        };
        let mut card = Card::new(&sink, 2);
        let steady = |r: &Report| -> Vec<Ipv4Addr> {
            let heard = r.look.paths[0].iter().filter(|h| h.is_steady());
            heard.map(|h| h.from).collect()
        };
        runner.apply(&with(true, false, None), map.clone()).unwrap();
        let first = report(&mut runner);
        assert!(first.joined, "listening counts as joined");
        assert_eq!(first.look, Look::default());
        for n in 1..4 {
            let r = until_report(&mut runner, &mut card, "a window", |r| r.look.number >= n);
            assert!(n == 1 || steady(&r) == [interface], "{:?}", r.look);
            assert_eq!((r.packet_age_ms, r.playing), (None, false));
        }

        // Taken, and watched.
        let watched = with(false, true, Some(interface));
        runner.apply(&watched, map.clone()).unwrap();
        until_playing(&mut runner, &mut card);
        let r = until_report(&mut runner, &mut card, "two looks", |r| r.look.number >= 2);
        assert_eq!(steady(&r), [interface]);
        assert_eq!(r.counters[0], 0, "a look lost packets: {r:?}");

        // For another sender alone: this one's packets are left out, and still told of.
        let other = Ipv4Addr::new(127, 0, 0, 2);
        runner
            .apply(&with(false, true, Some(other)), map.clone())
            .unwrap();
        let r = until_report(&mut runner, &mut card, "a look", |r| r.look.number >= 1);
        assert_eq!((r.packet_age_ms, r.playing), (None, false));
        assert_eq!(steady(&r), [interface]);
        // That other sends too: heard, and both are told.
        let socket = std::net::UdpSocket::bind((other, 0)).unwrap();
        let mut packet = [0u8; 12 + 48 * 6];
        (packet[0], packet[1]) = (0x80, sender.stream.payload_type);
        let began = Instant::now();
        let mut n = 0u16;
        loop {
            packet[2..4].copy_from_slice(&n.to_be_bytes());
            packet[4..8].copy_from_slice(&(u32::from(n) * 48).to_be_bytes());
            socket.send_to(&packet, (group, 5119)).unwrap();
            n += 1;
            std::thread::sleep(Duration::from_millis(1));
            let r = report(&mut runner);
            if r.packet_age_ms.is_some() && r.look.paths[0].len() == 2 {
                break;
            }
            assert!(began.elapsed() < DEADLINE, "{r:?}");
        }
        // Not watched, one path: nobody looks.
        runner
            .apply(&with(false, false, Some(interface)), map.clone())
            .unwrap();
        for _ in 0..150 {
            card.run_blocks(1);
            report(&mut runner);
        }
        assert_eq!(report(&mut runner).look, Look::default());
        sender.stop();
        runner.stop_all();
    }

    #[test]
    fn a_full_table_drops_who_sent_the_fewest_packets() {
        let of = |n: u8| Heard {
            from: Ipv4Addr::new(192, 0, 2, n),
            packets: 1,
            ssrc: 0,
            sequence: 0,
            timestamp: 0,
        };
        let mut table = Vec::new();
        // Strays from eight others first, then the stream, with more strays among it.
        for n in 1..=8 {
            count(&mut table, of(n));
        }
        for i in 0..40u8 {
            count(&mut table, of(100));
            count(&mut table, of(100));
            count(&mut table, of(110 + i));
        }
        assert_eq!(table.len(), EAR_SENDERS);
        let stream = table.iter().find(|h| h.from == of(100).from).unwrap();
        assert_eq!(stream.packets, 80);
    }

    #[test]
    fn a_join_plays_the_tone_on_the_mapped_output_only() {
        let Some(interface) = interface() else { return };
        let mut sender = Sender::start(
            interface,
            "anyway-route runner tone",
            Ipv4Addr::new(239, 69, 251, 1),
            5111,
        );
        let sink = TestSink::new(4, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        assert!(runner.device_present());
        assert_eq!(runner.outputs(), Some(4));
        runner
            .apply(&join(&sender.stream), Some(vec![None, None, Some(0), None]))
            .unwrap();
        let first = report(&mut runner);
        assert!(first.joined);
        assert!(!first.playing, "playing before any render");
        assert_eq!(first.ptp, Some(false));
        assert_eq!(first.failed, None);

        let mut card = Card::new(&sink, 4);
        until_playing(&mut runner, &mut card);
        // Playing means its audio is at the output: within a block or two, past the fade in.
        let next = Card::channel(card.run_blocks(2), 2, 4);
        assert!(peak(&next) > 0.05, "playing but silent: {}", peak(&next));
        let heard = report(&mut runner);
        assert!(heard.packet_age_ms.is_some_and(|a| a < 1_000), "{heard:?}");
        assert!(heard.delay_ms.is_some_and(|d| d > 0.0), "{heard:?}");
        let last = card.run_blocks(20)[10 * BLOCK * 4..].to_vec();
        let level = 20.0 * f64::from(peak(&Card::channel(&last, 2, 4))).log10();
        assert!(
            (level - LEVEL_DB).abs() < 1.0,
            "output 3 at {level:.2} dBFS"
        );
        for silent in [0, 1, 3] {
            assert!(
                Card::channel(&card.out, silent, 4)
                    .iter()
                    .all(|s| *s == 0.0),
                "output {} is not silent",
                silent + 1
            );
        }
        runner.stop_all();
        assert!(runner.reports(net::local_now_ns()).is_empty());
        sender.stop();
    }

    /// What an engine's send thread does for those that hear it here: a packet of 1 ms each time one is
    /// due, a sine of 441 Hz at -20 dBFS on every channel, written as the thread would. It ends when
    /// `stop` is set, and gives back how many packets it wrote.
    fn feed_like_a_send(offer: HearOffer, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<u64> {
        std::thread::spawn(move || {
            let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
            let media = anyway_stream::clock::MediaClock {
                sample_rate: offer.rate,
                offset: 0,
            };
            let channels = usize::from(offer.channels);
            let frames = 48usize;
            let mut wrote = 0u64;
            let mut next = net::local_now_ns();
            while !stop.load(Ordering::Relaxed) {
                let now = net::local_now_ns();
                if now < next {
                    std::thread::sleep(Duration::from_micros(200));
                    continue;
                }
                next += 1_000_000;
                // The packet that ended a moment ago.
                let first = media.frame(model.ptp_ns(now)) - frames as i64;
                let mut samples = Vec::with_capacity(frames * channels);
                for f in 0..frames as i64 {
                    let t = (first + f) as f64 / f64::from(offer.rate);
                    let v = (t * 441.0 * std::f64::consts::TAU).sin() as f32 * 0.1;
                    samples.extend(std::iter::repeat_n(v, channels));
                }
                offer.slot.put(first, &model, &samples, now);
                wrote += 1;
            }
            wrote
        })
    }

    fn own_offer(stream: &StreamInfo, generation: u64) -> HearOffer {
        HearOffer {
            origin: stream.origin,
            session_id: stream.session_id,
            name: stream.name.clone(),
            rate: stream.sample_rate,
            channels: stream.channels,
            generation,
            slot: crate::hear::HearSlot::new(),
        }
    }

    /// Own input on own output: a subscription to a send of the engine plays what the send's thread fills,
    /// with no socket opened for it, and gives the ring back when it leaves.
    #[test]
    fn a_subscription_to_an_own_send_plays_what_the_thread_fills_without_the_network() {
        let Some(interface) = interface() else { return };
        // Nobody sends this stream on the network, and nothing listens at its address.
        let stream = unsent(interface, "anyway-route own send", 77, 5199);
        let offer = own_offer(&stream, 1);
        let stop = Arc::new(AtomicBool::new(false));
        let sink = TestSink::new(4, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        runner.set_hears(vec![offer.clone()]);
        let feeder = feed_like_a_send(offer.clone(), stop.clone());
        runner
            .apply(&join(&stream), Some(vec![None, None, Some(1), None]))
            .unwrap();
        assert_eq!(offer.slot.users(), 1, "it is heard from the send");
        let first = report(&mut runner);
        assert!(first.joined && first.failed.is_none(), "{first:?}");
        assert_eq!(
            first.ptp, None,
            "no clock is claimed for what is not received"
        );
        let mut card = Card::new(&sink, 4);
        until_playing(&mut runner, &mut card);
        card.run_blocks(30);
        let last = card.run_blocks(30)[10 * BLOCK * 4..].to_vec();
        let level = 20.0 * f64::from(peak(&Card::channel(&last, 2, 4))).log10();
        assert!(
            (level - LEVEL_DB).abs() < 1.5,
            "output 3 at {level:.2} dBFS"
        );
        for silent in [0, 1, 3] {
            assert!(
                Card::channel(&card.out, silent, 4)
                    .iter()
                    .all(|s| *s == 0.0),
                "output {} is not silent",
                silent + 1
            );
        }
        let heard = report(&mut runner);
        assert!(heard.packet_age_ms.is_some_and(|a| a < 200), "{heard:?}");
        runner.apply(&Action::Leave { id: 1 }, None).unwrap();
        runner.stop_all();
        stop.store(true, Ordering::Relaxed);
        assert!(feeder.join().unwrap() > 100);
        assert_eq!(offer.slot.users(), 0, "the ring is given back");
    }

    /// A send that is opened again is another: what heard the first is made again for it, with no
    /// socket, and one whose send is gone goes back to the network.
    #[test]
    fn a_new_open_of_the_send_is_heard_again_and_a_send_gone_leaves_the_ring() {
        let Some(interface) = interface() else { return };
        let stream = unsent(interface, "anyway-route own send again", 78, 5198);
        let (first, second) = (own_offer(&stream, 1), own_offer(&stream, 2));
        let stop = Arc::new(AtomicBool::new(false));
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        runner.set_hears(vec![first.clone()]);
        let feeders = [
            feed_like_a_send(first.clone(), stop.clone()),
            feed_like_a_send(second.clone(), stop.clone()),
        ];
        runner
            .apply(&join(&stream), Some(vec![Some(0), None]))
            .unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        assert_eq!((first.slot.users(), second.slot.users()), (1, 0));
        runner.set_hears(vec![second.clone()]);
        let began = Instant::now();
        while first.slot.users() > 0 && began.elapsed() < DEADLINE {
            card.run();
            report(&mut runner);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!((first.slot.users(), second.slot.users()), (0, 1));
        let after = card.run_blocks(30)[10 * BLOCK * 2..].to_vec();
        let level = 20.0 * f64::from(peak(&Card::channel(&after, 0, 2))).log10();
        assert!((level - LEVEL_DB).abs() < 1.5, "heard at {level:.2} dBFS");
        // Gone: the subscription is joined on the network again, and the ring is given back.
        runner.set_hears(Vec::new());
        // The network has nothing of it here, so what is heard plays on until it has: by design.
        assert_eq!(
            runner.held[&1].session.as_ref().map(Session::hears),
            Some(None)
        );
        assert_eq!(second.slot.users(), 1);
        runner.stop_all();
        stop.store(true, Ordering::Relaxed);
        for feeder in feeders {
            feeder.join().unwrap();
        }
        assert_eq!(second.slot.users(), 0, "stopped: the ring is given back");
    }

    /// Identify: a quiet tone on the outputs it is given, and nothing on the others, then nothing at all.
    #[test]
    fn identify_sounds_a_quiet_tone_on_the_outputs_given_and_then_stops() {
        let Some(interface) = interface() else { return };
        let sink = TestSink::new(4, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let mut card = Card::new(&sink, 4);
        runner.set_identify(Some(vec![1, 3]));
        assert!(runner.identifying());
        let began = Instant::now();
        let mut heard = Vec::new();
        while heard.len() < 100 * BLOCK * 4 && began.elapsed() < DEADLINE {
            runner.set_identify(Some(vec![1, 3]));
            heard.extend_from_slice(card.run_blocks(1));
            std::thread::sleep(Duration::from_millis(5));
        }
        for sounding in [1, 3] {
            let level = peak(&Card::channel(&heard, sounding, 4));
            assert!(
                (0.02..0.04).contains(&level),
                "output {sounding} at {level}"
            );
        }
        for silent in [0, 2] {
            let all = Card::channel(&heard, silent, 4);
            assert!(
                all.iter().all(|s| *s == 0.0),
                "output {silent} is not silent"
            );
        }
        // Not asked any more: it ends, and what follows its fade is silence.
        runner.set_identify(None);
        assert!(!runner.identifying());
        card.run_blocks(10);
        let after = card.run_blocks(20).to_vec();
        assert_eq!(peak(&after), 0.0);
        runner.stop_all();
    }

    /// The tone is a pulse: half a second on, half a second off, ramped, and at no point louder than -30 dBFS.
    #[test]
    fn the_tone_is_a_ramped_pulse_at_minus_thirty() {
        let frames = 3 * RATE;
        let all: Vec<f32> = (0..frames).map(play::Tone::sample).collect();
        let on = &all[..RATE as usize / 2];
        let off = &all[RATE as usize / 2..RATE as usize];
        assert!(peak(off) == 0.0);
        let top = peak(on);
        assert!((top - 0.03).abs() < 0.001, "{top}");
        // A ramp: the first 10 ms rise, with no step.
        assert!(on[0].abs() < 1e-6 && peak(&on[..48]) < 0.0045);
        assert!(all.windows(2).all(|w| (w[1] - w[0]).abs() < 0.004));
    }

    /// A stream that merely has the name of an own send, or two paths, is received.
    #[test]
    fn only_a_stream_that_is_the_own_send_is_heard_from_it() {
        let Some(interface) = interface() else { return };
        let stream = unsent(interface, "anyway-route own send name", 79, 5197);
        let offer = own_offer(&stream, 1);
        let mut other = stream.clone();
        other.session_id = 2;
        let mut wider = stream.clone();
        wider.channels = 8;
        let elsewhere = StreamInfo {
            origin: Ipv4Addr::new(192, 0, 2, 9),
            ..stream.clone()
        };
        for not in [&other, &wider, &elsewhere] {
            assert!(pick_hear(std::slice::from_ref(&offer), not, false).is_none());
        }
        assert!(pick_hear(std::slice::from_ref(&offer), &stream, false).is_some());
        assert!(pick_hear(std::slice::from_ref(&offer), &stream, true).is_none());
    }

    /// The cable pulled and put back on the stream's way (its packets stop and come back), on
    /// a card that renders as the virtual card does: no step beyond the tone's own and a fade's.
    #[test]
    fn packets_stopping_and_coming_back_play_click_free_on_the_virtual_cards_guard() {
        let Some(interface) = interface() else { return };
        const FREQ: f64 = 441.0;
        let (tx, rx) = mpsc::channel();
        let (cut, stop) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let (cutting, stopping) = (cut.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            let mut config = SendConfig::new("anyway-route runner unplug", 2);
            config.destination = Some(Ipv4Addr::new(239, 69, 251, 30));
            config.port = 5130;
            let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
            let mut session =
                SendSession::open(interface, config, None, model).expect("the sender opens");
            tx.send(session.stream().clone()).unwrap();
            let mut tone = Tone::new(FREQ, LEVEL_DB, RATE, 2);
            while !stopping.load(Ordering::Relaxed) {
                if cutting.load(Ordering::Relaxed) {
                    session.drop_next_packet_for_tests();
                }
                session.send_next(&mut tone);
            }
        });
        let stream = rx.recv().expect("the sender started");
        let sink = TestSink::guarded(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        runner
            .apply(&join(&stream), Some(vec![Some(0), None]))
            .unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        let start = card.run_blocks(30).len();
        let level = 10f32.powf(LEVEL_DB as f32 / 20.0);
        let mut out = Card::channel(&card.out[card.out.len() - start..], 0, 2);
        assert!(peak(&out) > 0.9 * level, "not heard: {}", peak(&out));
        cut.store(true, Ordering::Relaxed);
        out.extend(Card::channel(card.run_blocks(100), 0, 2));
        assert!(
            peak(&out[out.len() - BLOCK..]) == 0.0,
            "sound with no packets"
        );
        cut.store(false, Ordering::Relaxed);
        out.extend(Card::channel(card.run_blocks(100), 0, 2));
        assert!(
            peak(&out[out.len() - BLOCK..]) > 0.9 * level,
            "not back: {}",
            peak(&out[out.len() - BLOCK..])
        );
        let tone_step = level * 2.0 * (std::f32::consts::PI * FREQ as f32 / RATE as f32).sin();
        let hold = (RATE * crate::declick::HOLD_MS / 1000) as f32;
        let allowed = tone_step + level / hold + 1e-4;
        let (step, at) = out
            .windows(2)
            .enumerate()
            .map(|(at, pair)| ((pair[1] - pair[0]).abs(), at))
            .fold(
                (0.0, 0),
                |most, step| if step.0 > most.0 { step } else { most },
            );
        assert!(
            step <= allowed,
            "a step of {step} at {at}, {allowed} allowed"
        );
        runner.stop_all();
        stop.store(true, Ordering::Relaxed);
        thread.join().unwrap();
    }

    #[test]
    fn a_leave_fades_to_silence() {
        let Some(interface) = interface() else { return };
        let mut sender = Sender::start(
            interface,
            "anyway-route runner leave",
            Ipv4Addr::new(239, 69, 251, 2),
            5112,
        );
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        runner
            .apply(&join(&sender.stream), Some(vec![Some(0), None]))
            .unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        let playing = Card::channel(card.run_blocks(20), 0, 2);
        assert!(peak(&playing[playing.len() - BLOCK..]) > 0.05, "not heard");

        runner.apply(&Action::Leave { id: 1 }, None).unwrap();
        assert!(runner.reports(net::local_now_ns()).is_empty());
        let after = Card::channel(card.run_blocks(3), 0, 2);
        // The first block fades (5 ms) rather than stopping dead; then nothing.
        assert!(peak(&after[..48]) > 0.05, "cut rather than faded");
        assert!(peak(&after[BLOCK - 48..BLOCK]) < 0.02, "not fading");
        assert!(
            after[BLOCK..].iter().all(|s| *s == 0.0),
            "sound after the fade"
        );
        runner.stop_all();
        sender.stop();
    }

    #[test]
    fn a_dead_sink_is_reported_and_reopened() {
        let Some(interface) = interface() else { return };
        let first = TestSink::new(2, RATE);
        let second = TestSink::new(8, RATE);
        let calls = Arc::new(AtomicUsize::new(0));
        let opener: SinkOpener = {
            let (first, second, calls) = (first.clone(), second.clone(), calls.clone());
            Box::new(move || match calls.fetch_add(1, Ordering::Relaxed) {
                0 => Ok(Box::new(first.clone()) as Box<dyn Sink>),
                1 => Err("no device yet".to_string()),
                _ => Ok(Box::new(second.clone()) as Box<dyn Sink>),
            })
        };
        let mut runner = Runner::new(interface, opener);
        assert!(runner.device_present());
        assert!(!runner.check_device(), "a healthy sink is kept");
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        first.fail("unplugged");
        assert!(runner.check_device(), "the dead sink was kept");
        assert!(!runner.device_present());
        assert_eq!(runner.outputs(), None);
        let why = runner.device_error().unwrap_or_default().to_string();
        assert!(why.contains("unplugged"), "{why}");
        let stream = StreamInfo {
            name: "anyway-route runner dead".to_string(),
            origin: interface,
            session_id: 1,
            session_version: 1,
            destination: Ipv4Addr::new(239, 69, 251, 3),
            port: 5113,
            ttl: 32,
            payload_type: 97,
            encoding: anyway_stream::proto::pcm::Encoding::L24,
            sample_rate: RATE,
            channels: 2,
            frames_per_packet: 48,
            ref_clock: RefClock::Local,
            media_clock_offset: Some(0),
            source: None,
        };
        let refused = runner.apply(&join(&stream), Some(vec![Some(0)]));
        assert_eq!(refused, Err("no output device".to_string()));
        // Kept as failed, so the resolver joins it again until it hears the device is gone.
        let failed = report(&mut runner);
        assert_eq!(failed.failed.as_deref(), Some("no output device"));
        assert!(!failed.joined && !failed.playing);

        assert!(runner.check_device(), "not reopened");
        assert!(runner.device_present());
        assert_eq!(runner.outputs(), Some(8));
        assert_eq!(runner.device_error(), None);
        assert!(!runner.check_device());
        assert_eq!(calls.load(Ordering::Relaxed), 3);
        runner.stop_all();
    }

    /// A sink that is busy for its first `busy` adds.
    struct BusySink {
        sink: TestSink,
        busy: Arc<AtomicUsize>,
    }

    impl Sink for BusySink {
        fn channels(&self) -> usize {
            self.sink.channels()
        }
        fn rate(&self) -> u32 {
            self.sink.rate()
        }
        fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
            if self.busy.load(Ordering::Relaxed) > 0 {
                self.busy.fetch_sub(1, Ordering::Relaxed);
                return Err(AddError::Busy);
            }
            self.sink.add(config)
        }
        fn remove(&mut self, id: FeedId) {
            self.sink.remove(id)
        }
        fn remove_unheard(&mut self, id: FeedId) -> bool {
            self.sink.remove_unheard(id)
        }
        fn collect(&mut self) {
            self.sink.collect()
        }
        fn failed(&self) -> Option<String> {
            self.sink.failed()
        }
        fn feeds(&self) -> usize {
            self.sink.feeds()
        }
    }

    /// Beside a stream that plays its groups are joined once, for one pass, and what is learned of the cable then
    /// is kept for every later time: all sockets on a group leave it together when the cable is back. One
    /// that takes the cable for never away stays, and the system tells the switch nothing
    /// (`scripts/test-short-break.sh`: up to 30 s of silence).
    #[test]
    fn what_is_known_of_the_cable_is_kept_from_one_look_to_the_next() {
        let Some(interface) = interface() else { return };
        let of = |n| StreamInfo {
            destination: Ipv4Addr::new(239, 69, 250, n),
            ..unsent(interface, "anyway-route cable known", 77, 5177)
        };
        let (s, other) = (of(100), of(101));
        let paths = [Some((interface, &s)), None];
        let mut ear = Ear::default();
        let start = net::local_now_ns();
        let ms = |n: i64| start + n * 1_000_000;
        let (mut opened, mut passes) = (0, 0);
        for pass in 0..300 {
            let was = ear.is_open();
            ear.learn(paths, ms(pass * 10));
            opened += usize::from(ear.is_open() && !was);
            passes += usize::from(ear.is_open());
        }
        assert_eq!((opened, passes), (1, 1), "in 3 s");
        let known = |ear: &Ear| ear.known[0].map(|(_, _, m)| m).unwrap();
        let mut fresh = Membership::joined(s.destination, interface);
        fresh.heard(i64::MIN);
        let kept = known(&ear);
        assert_ne!(kept, fresh, "it has looked at the cable");
        // Silent for a second: listened to, with what was known, and as a member.
        ear.open(paths, ms(3_000));
        let (socket, membership) = ear.sockets[0].as_ref().unwrap();
        assert_ne!(*membership, fresh);
        let again = socket.join_multicast_v4(&s.destination, &interface);
        assert!(again.is_err(), "it is a member already");
        ear.read(ms(3_100));
        ear.close();
        assert_ne!(known(&ear), kept, "the last look counts");
        // Of another group nothing is known.
        ear.open([Some((interface, &other)), None], ms(3_200));
        let mut fresh = Membership::joined(other.destination, interface);
        fresh.heard(i64::MIN);
        assert_eq!(ear.sockets[0].as_ref().unwrap().1, fresh);
    }

    /// Packets that are not as described for a part of each second are one misread stream, not one
    /// that comes and goes; it is over 3 s after the last, or when nothing comes.
    #[test]
    fn a_stream_misread_now_and_then_is_misread_all_the_while() {
        let ms = |n: i64| n * 1_000_000;
        let mut m = Misread::default();
        let mut count = 0;
        for t in 0..100 {
            count += u64::from(t % 10 < 6);
            assert_eq!(
                m.seen(count, false, true, ms(t * 100)),
                Some(t as u64 * 100)
            );
        }
        assert_eq!(m.seen(count, false, true, ms(12_500)), Some(12_500));
        assert_eq!(m.seen(count, false, true, ms(12_501)), None);
        assert_eq!(m.seen(count + 1, false, true, ms(13_000)), Some(0), "anew");
        assert_eq!(
            m.seen(count + 1, false, false, ms(13_100)),
            None,
            "nothing comes"
        );
        // Audio held is no sign for 2 s: a machine that has slept holds it too.
        let mut m = Misread::default();
        assert_eq!(m.seen(0, true, true, 0), None);
        assert_eq!(m.seen(0, true, true, ms(1_999)), None);
        assert_eq!(m.seen(0, true, true, ms(2_000)), Some(0));
    }

    /// So it is of the listener beside a stream that plays, within a second or so of its start.
    #[test]
    fn a_stream_that_plays_knows_the_cable_before_it_is_first_out() {
        let Some(mut g) = Given::new(186) else { return };
        g.run(150);
        let ear = &g.runner.held[&1].ear;
        assert!(ear.known[0].is_some() && !ear.is_open());
        g.runner.stop_all();
    }

    /// The looks at 64 streams that play are spread over the second, one a second each.
    #[test]
    fn the_looks_at_many_streams_do_not_come_at_once() {
        let Some(interface) = interface() else { return };
        let streams: Vec<StreamInfo> = (0..64)
            .map(|n| StreamInfo {
                destination: Ipv4Addr::new(239, 69, 250, n),
                ..unsent(interface, "anyway-route many looks", 76, 5176)
            })
            .collect();
        let mut ears: Vec<Ear> = streams.iter().map(|_| Ear::default()).collect();
        let start = net::local_now_ns();
        let (mut most, mut opened) = (0, 0);
        for pass in 0..310 {
            let now = start + pass * 10_000_000;
            let mut at_once = 0;
            for (ear, s) in ears.iter_mut().zip(&streams) {
                let was = ear.is_open();
                ear.look([Some((interface, s)), None], false, now);
                at_once += usize::from(ear.is_open() && !was);
            }
            most = most.max(at_once);
            opened += at_once;
        }
        assert!(most <= 2, "{most} at once");
        assert!(
            (3 * 64 - 8..=3 * 64 + 8).contains(&opened),
            "{opened} in 3.1 s"
        );
    }

    /// A pair whose second path comes in another format than described from some moment on.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_said_of_a_pair_with_a_path_in_another_format_is_what_is_heard() {
        let Some(interface) = interface() else { return };
        let of = |n: u8| StreamInfo {
            destination: Ipv4Addr::new(239, 69, 251, n),
            ..unsent(interface, "anyway-route pair misread", 77, 5177)
        };
        let (first, second) = (of(77), of(78));
        let wrong = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let sending = {
            let (first, second) = (first.clone(), second.clone());
            let (wrong, stop) = (wrong.clone(), stop.clone());
            std::thread::spawn(move || {
                let tx = net::open_sender(interface, 1, 0).unwrap();
                let began = Instant::now();
                let mut n = 0u32;
                while !stop.load(Ordering::Relaxed) {
                    while u128::from(n) <= began.elapsed().as_millis() {
                        for (p, s) in [&first, &second].into_iter().enumerate() {
                            let wide = wrong.load(Ordering::Relaxed) & (1 << p) != 0;
                            let mut out = vec![0u8; 12 + 48 * if wide { 12 } else { 6 }];
                            anyway_stream::proto::rtp::RtpHeader {
                                marker: false,
                                payload_type: s.payload_type,
                                sequence: n as u16,
                                timestamp: n.wrapping_mul(48),
                                ssrc: 7,
                            }
                            .write(&mut out);
                            for (i, sample) in
                                out[12..].as_chunks_mut::<3>().0.iter_mut().enumerate()
                            {
                                *sample = if i / 2 % 48 < 24 {
                                    [0x20, 0, 0]
                                } else {
                                    [0xe0, 0, 0]
                                };
                            }
                            tx.send_to(&out, (s.destination, s.port)).unwrap();
                        }
                        n += 1;
                    }
                    std::thread::sleep(Duration::from_micros(300));
                }
            })
        };
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let map = Some(vec![Some(0), None]);
        runner.apply(&join_both(&first, &second), map).unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        for which in [0, 2, 0, 1, 0, 3] {
            wrong.store(which, Ordering::Relaxed);
            let (mut silent, mut misread, mut last) = (0, 0, None);
            for n in 0..400 {
                let quiet = peak(&Card::channel(card.run_blocks(1), 0, 2)) < 0.1;
                let r = report(&mut runner);
                silent += usize::from(quiet && n >= 100);
                misread += usize::from(r.misread_ms.is_some_and(|ms| ms >= 500));
                last = Some(r);
            }
            let said = last.unwrap().misread_ms.is_some();
            // One path wrong, whichever: the other plays on. Both wrong: the pair is silent.
            let mute = which == 3;
            assert_eq!(silent, if mute { 300 } else { 0 }, "wrong {which}");
            assert_eq!(said, mute, "wrong {which}");
            // Said within the first second, and until 3 s after the last.
            let right = if mute { 300..=400 } else { 0..=350 };
            assert!(right.contains(&misread), "wrong {which}: {misread}");
        }
        stop.store(true, Ordering::Relaxed);
        sending.join().unwrap();
        runner.stop_all();
    }

    /// Of a map with a channel the stream does not have, the others play, whether it was so at the
    /// join or came with a change of the map.
    #[test]
    fn channels_the_stream_has_not_are_silent_and_the_others_play() {
        let Some(interface) = interface() else { return };
        let mut sender = Sender::start(
            interface,
            "anyway-route runner fewer channels",
            Ipv4Addr::new(239, 69, 251, 74),
            5174,
        );
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let mut card = Card::new(&sink, 2);
        let maps = [[Some(0), Some(5)], [Some(7), Some(1)]];
        for (i, map) in maps.into_iter().enumerate() {
            let action = match i {
                0 => join(&sender.stream),
                _ => Action::Refeed { id: 1 },
            };
            assert_eq!(runner.apply(&action, Some(map.to_vec())), Ok(()));
            until_playing(&mut runner, &mut card);
            // Past the change from the map before.
            for _ in 0..100 {
                card.run_blocks(1);
                assert_eq!(report(&mut runner).failed, None);
            }
            let heard = card.run_blocks(20).to_vec();
            let loud = |channel| peak(&Card::channel(&heard, channel, 2)) > 0.01;
            assert_eq!([loud(0), loud(1)], [i == 0, i == 1]);
        }
        runner.stop_all();
        sender.stop();
    }

    #[test]
    fn a_busy_sink_takes_the_feed_on_a_later_report() {
        let Some(interface) = interface() else { return };
        let mut sender = Sender::start(
            interface,
            "anyway-route runner busy",
            Ipv4Addr::new(239, 69, 251, 4),
            5114,
        );
        let sink = TestSink::new(2, RATE);
        let busy = Arc::new(AtomicUsize::new(2));
        let opener: SinkOpener = {
            let (sink, busy) = (sink.clone(), busy.clone());
            Box::new(move || {
                Ok(Box::new(BusySink {
                    sink: sink.clone(),
                    busy: busy.clone(),
                }) as Box<dyn Sink>)
            })
        };
        let mut runner = Runner::new(interface, opener);
        runner
            .apply(&join(&sender.stream), Some(vec![Some(0), None]))
            .unwrap();
        assert_eq!(
            busy.load(Ordering::Relaxed),
            1,
            "the first add was not tried"
        );
        assert_eq!(report(&mut runner).failed, None, "busy is not a failure");
        assert_eq!(busy.load(Ordering::Relaxed), 0, "not tried again");
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        runner.stop_all();
        sender.stop();
    }

    /// What is missing from, or clicks in, a 1 kHz tone at LEVEL_DB: each millisecond (one
    /// period) reaches near its peak, and no sample is further from the last than the tone goes
    /// at 1.3 times its level: two feeds that start in one block swell to 1.25 for 10 ms (the
    /// mixer fades the first in and out at once), which is no click.
    fn broken(samples: &[f32]) -> Option<String> {
        broken_but(samples, &Apart::default())
    }

    /// How far apart the feeds of subscription 1 played their stream, block by block. Where packets run late
    /// by a changing amount, the time taken from them is corrected in a stream's first seconds: a feed that
    /// plays steers there slowly, and a new one starts there. In the 5 ms in which they cross over a tone is
    /// then added to itself a little later, and no audio is lost.
    #[derive(Default)]
    struct Apart(Vec<(usize, f64)>);

    impl Apart {
        /// After a block is rendered and before the runner is told: both feeds are there yet.
        fn look(&mut self, runner: &Runner, card: &Card) {
            let feeds = runner.held[&1].plays[&0].feeds();
            let off: Vec<f64> = feeds.map(|f| f.stats.read().1).collect();
            let most = off.iter().copied().fold(f64::MIN, f64::max);
            let least = off.iter().copied().fold(f64::MAX, f64::min);
            let ms = card.out.len() / card.channels / 48;
            self.0.push((ms, (most - least).max(0.0)));
        }

        /// What is left of a 1 kHz tone in the middle of a fade at this ms, from how far apart the two were
        /// in that block and the next: |1 + e^(i 2 pi f d)| / 2.
        fn left(&self, ms: usize) -> f32 {
            let near = self.0.iter().filter(|(at, _)| (ms..ms + 20).contains(at));
            let apart = near.map(|(_, d)| *d).fold(0.0, f64::max);
            (std::f64::consts::PI * apart.min(0.5)).cos() as f32
        }
    }

    /// [`broken`], but for the dips that `apart` accounts for.
    fn broken_but(samples: &[f32], apart: &Apart) -> Option<String> {
        let peak_level = 10f32.powf(LEVEL_DB as f32 / 20.0);
        let step = peak_level * std::f32::consts::TAU * 1000.0 / RATE as f32;
        let periods = samples.as_chunks::<48>().0;
        let low = |n: &usize| peak(&periods[*n]) <= 0.9 * peak_level * apart.left(*n);
        if let Some(n) = (0..periods.len()).find(low) {
            let lasts = (n..periods.len()).take_while(low).count();
            let (is, left) = (peak(&periods[n]) / peak_level, apart.left(n));
            return Some(format!(
                "{n} ms in, the tone is low for {lasts} ms: {is:.2} of it, where {left:.2} is left"
            ));
        }
        let moved = |pair: &[f32]| (pair[1] - pair[0]).abs();
        let dip = |n: &usize| peak(&periods[*n]) <= 0.9 * peak_level;
        if let Some(n) = (0..periods.len()).find(dip) {
            let left = apart.left(n);
            println!("measured: {n} ms in two feeds cross over, {left:.2} of the tone is left");
        }
        let click = samples
            .windows(2)
            .position(|pair| moved(pair) >= 1.3 * step);
        click.map(|n| format!("a click at frame {n}"))
    }

    /// Two feeds that cross over a third of a ms apart: accounted for by that, and by nothing less; and a
    /// hole is none of it.
    #[test]
    fn a_dip_is_allowed_for_by_how_far_apart_two_feeds_are() {
        let level = 10f64.powf(LEVEL_DB / 20.0);
        let tone = |n: f64| level * (n * std::f64::consts::TAU / 48.0).sin();
        let crossed = |apart_ms: f64| -> Vec<f32> {
            let of = |n: usize| {
                let new = ((n as f64 - 4_800.0) / 240.0).clamp(0.0, 1.0);
                let old = tone(n as f64 + apart_ms * 48.0);
                (tone(n as f64) * new + old * (1.0 - new)) as f32
            };
            (0..9_600).map(of).collect()
        };
        let apart = |ms: f64| Apart((0..20).map(|b| (b * 10, ms)).collect());
        assert_eq!(broken(&crossed(0.0)), None);
        for ms in [0.2, 0.3, 0.4] {
            let samples = crossed(ms);
            assert!(broken(&samples).is_some());
            assert!(broken_but(&samples, &apart(ms / 2.0)).is_some(), "{ms}");
            assert_eq!(broken_but(&samples, &apart(ms)), None, "{ms}");
        }
        let mut hole = crossed(0.3);
        hole[4_800..4_896].fill(0.0);
        assert!(broken_but(&hole, &apart(0.3)).is_some());
    }

    fn whole(samples: &[f32], what: &str) {
        if let Some(why) = broken(samples) {
            panic!("{what}: {why}");
        }
    }

    /// Changes the map of a playing subscription `changes` times, `every_ms` apart, as the engine
    /// does (a pass each 10 ms). Output 1 is on every map; the change is on output 2, or on
    /// output 1 itself (its other channel, which carries the same tone). Output 1 never misses a
    /// frame, the session stays, and the feeds held stay few. A run in which the machine stood
    /// still says nothing of that, and is made again.
    fn changes_under_a_playing_output(last: u8, port: u16, changes: u64, every_ms: u64, own: bool) {
        for _ in 0..5 {
            match steady_changes(last, port, changes, every_ms, own) {
                Ok(()) => return,
                Err(why) => println!("made again: {why}"),
            }
        }
        panic!("the machine stood still in each of 5 runs");
    }

    /// One run of `changes_under_a_playing_output`. An Err when output 1 broke and the machine
    /// stood still: the card came later than the streams' delay allows for, or output 3 broke too, which another subscription plays
    /// that nobody changes.
    fn steady_changes(
        last: u8,
        port: u16,
        changes: u64,
        every_ms: u64,
        own: bool,
    ) -> Result<(), String> {
        let Some(interface) = interface() else {
            return Ok(());
        };
        let mut sender = Sender::start(
            interface,
            &format!("anyway-route runner changes {last}"),
            Ipv4Addr::new(239, 69, 251, last),
            port,
        );
        let sink = TestSink::new(3, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let map = |n: u64| match (own, n % 2) {
            (false, 0) => vec![Some(0), None, None],
            (false, _) => vec![Some(0), Some(1), None],
            (true, 0) => vec![Some(0), None, None],
            (true, _) => vec![Some(1), None, None],
        };
        runner.apply(&join(&sender.stream), Some(map(0))).unwrap();
        let mut other = join(&sender.stream);
        if let Action::Join { id, .. } = &mut other {
            *id = 2;
        }
        let unchanged = Some(vec![None, None, Some(0)]);
        runner.apply(&other, unchanged).unwrap();
        let both = |runner: &mut Runner| -> Vec<Report> {
            let reports = runner.reports(net::local_now_ns());
            reports.into_iter().map(|(_, report)| report).collect()
        };
        let mut card = Card::new(&sink, 3);
        let began = Instant::now();
        while !both(&mut runner).iter().all(|r| r.playing) {
            assert!(began.elapsed() < DEADLINE, "never played");
            card.run();
        }
        card.run_blocks(20);
        card.latest = 0;
        let before = packets(&runner, 1);

        let from = card.out.len();
        let mut apart = Apart::default();
        let from_block = card.took_us.len();
        let began = Instant::now();
        let (mut made, mut most) = (0, 0);
        // An odd count of changes ends on the other map.
        while made < changes {
            if began.elapsed() >= Duration::from_millis(made * every_ms) {
                made += 1;
                runner
                    .apply(&Action::Refeed { id: 1 }, Some(map(made)))
                    .unwrap_or_else(|e| panic!("change {made}: {e}"));
            }
            card.run_blocks(1);
            apart.look(&runner, &card);
            let now = &both(&mut runner)[0];
            assert_eq!(now.failed, None, "after change {made}");
            assert!(now.joined, "the session was stopped by change {made}");
            runner.collect();
            most = most.max(sink.feeds());
        }
        // For a person to read: a shared machine is no place to assert a time.
        let took = &card.took_us[from_block..];
        for (part, of) in took.chunks(took.len().div_ceil(4)).enumerate() {
            let mut of = of.to_vec();
            of.sort_unstable();
            let (median, worst) = (of[of.len() / 2], of[of.len() - 1]);
            println!("quarter {part}: a block of 10 ms took {median} us, {worst} at most");
        }
        println!("{made} changes, {most} feeds held at most");
        // They piled up to 64, until a session was stopped (B-2026-12-22-zj). Now: the one that
        // is heard, the one that is to be, the other output's, and one that is just going.
        assert!(most <= 4, "{most} feeds held at once");
        // The last map is played once the changes stop, by one feed (and one for output 3).
        let ended = Instant::now();
        while sink.feeds() > 2 {
            assert!(
                ended.elapsed() < DEADLINE,
                "{} feeds are still held",
                sink.feeds()
            );
            card.run_blocks(1);
            apart.look(&runner, &card);
            both(&mut runner);
            runner.collect();
        }
        card.run_blocks(20);
        let out = &card.out[from..];
        apart.0.iter_mut().for_each(|(ms, _)| *ms -= from / 3 / 48);
        if let Some(why) = broken_but(&Card::channel(out, 0, 3), &apart) {
            let late = card.latest * 10;
            let unchanged = broken(&Card::channel(out, 2, 3));
            runner.stop_all();
            let said = format!("output 1: {why}; the card came {late} ms late at most");
            assert!(late > LATE_MS || unchanged.is_some(), "{said}");
            return Err(format!("{said}; output 3: {unchanged:?}"));
        }
        let second = Card::channel(&out[out.len() - 10 * BLOCK * 3..], 1, 3);
        if !own && changes % 2 == 1 {
            whole(&second, "output 2");
        } else {
            assert!(second.iter().all(|s| *s == 0.0), "output 2 sounds");
        }
        // The feed that plays, those that wait, and those fading out.
        assert!(most <= play::MOST_ASKED + 3, "{most} feeds were held");
        assert!(packets(&runner, 1) > before, "the session was restarted");
        runner.stop_all();
        sender.stop();
        Ok(())
    }

    #[test]
    fn ten_changes_a_second_on_another_output_leave_a_playing_one_whole() {
        changes_under_a_playing_output(140, 5240, 201, 100, false);
    }

    #[test]
    fn ten_changes_a_second_on_a_playing_output_leave_it_whole() {
        changes_under_a_playing_output(141, 5241, 201, 100, true);
    }

    #[test]
    fn a_burst_of_changes_on_another_output_leaves_a_playing_one_whole() {
        changes_under_a_playing_output(142, 5242, 71, 10, false);
    }

    #[test]
    fn a_burst_of_changes_on_a_playing_output_leaves_it_whole() {
        changes_under_a_playing_output(143, 5243, 71, 10, true);
    }

    /// A sink that refuses every add while `refuse` holds an error.
    struct RefusingSink {
        sink: TestSink,
        refuse: Arc<std::sync::Mutex<Option<AddError>>>,
    }

    impl Sink for RefusingSink {
        fn channels(&self) -> usize {
            self.sink.channels()
        }
        fn rate(&self) -> u32 {
            self.sink.rate()
        }
        fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
            match self.refuse.lock().unwrap().clone() {
                Some(e) => Err(e),
                None => self.sink.add(config),
            }
        }
        fn remove(&mut self, id: FeedId) {
            self.sink.remove(id)
        }
        fn remove_unheard(&mut self, id: FeedId) -> bool {
            self.sink.remove_unheard(id)
        }
        fn collect(&mut self) {
            self.sink.collect()
        }
        fn failed(&self) -> Option<String> {
            self.sink.failed()
        }
        fn feeds(&self) -> usize {
            self.sink.feeds()
        }
    }

    /// A map change the mixer has no room for (`why`) waits: what plays goes on, on the old map,
    /// longer than a replaced feed is ever kept, and the newest map is taken once there is room.
    fn a_change_the_mixer_refuses_waits(last: u8, port: u16, why: AddError, said: usize) {
        let Some(interface) = interface() else { return };
        let mut sender = Sender::start(
            interface,
            &format!("anyway-route runner refused {last}"),
            Ipv4Addr::new(239, 69, 251, last),
            port,
        );
        let sink = TestSink::new(2, RATE);
        let refuse = Arc::new(std::sync::Mutex::new(None));
        let opener: SinkOpener = {
            let (sink, refuse) = (sink.clone(), refuse.clone());
            Box::new(move || {
                Ok(Box::new(RefusingSink {
                    sink: sink.clone(),
                    refuse: refuse.clone(),
                }) as Box<dyn Sink>)
            })
        };
        let mut runner = Runner::new(interface, opener);
        runner
            .apply(&join(&sender.stream), Some(vec![Some(0), None]))
            .unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        card.run_blocks(20);
        let from = card.out.len();

        *refuse.lock().unwrap() = Some(why);
        let refeed = Action::Refeed { id: 1 };
        let first = runner.apply(&refeed, Some(vec![Some(1), None]));
        assert_eq!(first, Ok(()));
        for _ in 0..250 {
            card.run_blocks(1);
            let now = report(&mut runner);
            assert!(now.joined && now.playing, "{now:?}");
            assert_eq!(now.failed, None);
        }
        let notes = runner.take_notes();
        assert_eq!(notes.len(), said, "{notes:?}");
        // A newer change replaces the one that waits.
        let _ = runner.apply(&refeed, Some(vec![Some(0), Some(0)]));
        card.run_blocks(5);
        assert!(Card::channel(&card.out[from..], 1, 2)
            .iter()
            .all(|s| *s == 0.0));

        *refuse.lock().unwrap() = None;
        let mut apart = Apart::default();
        let began = Instant::now();
        loop {
            assert!(began.elapsed() < DEADLINE, "the change was never made");
            report(&mut runner);
            runner.collect();
            let block = card.run_blocks(1).to_vec();
            apart.look(&runner, &card);
            if sink.feeds() == 1 && peak(&Card::channel(&block, 1, 2)) > 0.05 {
                break;
            }
        }
        apart.0.iter_mut().for_each(|(ms, _)| *ms -= from / 2 / 48);
        if let Some(why) = broken_but(&Card::channel(&card.out[from..], 0, 2), &apart) {
            panic!("output 1: {why}");
        }
        runner.stop_all();
        sender.stop();
    }

    #[test]
    fn a_full_mixer_never_stops_a_session_that_plays() {
        a_change_the_mixer_refuses_waits(144, 5244, AddError::Full, 1);
    }

    /// A sink with room for `most` feeds.
    struct SmallSink {
        sink: TestSink,
        most: usize,
    }

    impl Sink for SmallSink {
        fn channels(&self) -> usize {
            self.sink.channels()
        }
        fn rate(&self) -> u32 {
            self.sink.rate()
        }
        fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
            self.sink.collect();
            if self.sink.feeds() >= self.most {
                return Err(AddError::Full);
            }
            self.sink.add(config)
        }
        fn remove(&mut self, id: FeedId) {
            self.sink.remove(id)
        }
        fn remove_unheard(&mut self, id: FeedId) -> bool {
            self.sink.remove_unheard(id)
        }
        fn collect(&mut self) {
            self.sink.collect()
        }
        fn failed(&self) -> Option<String> {
            self.sink.failed()
        }
        fn feeds(&self) -> usize {
            self.sink.feeds()
        }
    }

    /// Two subscriptions whose maps change at every pass fill the mixer; a third joined then is
    /// not refused, plays while the changes go on, and each says that it waits in one line, and
    /// how often in one more when it is over.
    #[test]
    fn a_new_subscription_waits_for_room_and_plays_under_changes_that_go_on() {
        for _ in 0..5 {
            match steady_new_subscription() {
                Ok(()) => return,
                Err(why) => println!("made again: {why}"),
            }
        }
        panic!("the machine stood still in each of 5 runs");
    }

    /// One run of it. An Err as `steady_changes` gives one.
    fn steady_new_subscription() -> Result<(), String> {
        let Some(interface) = interface() else {
            return Ok(());
        };
        let mut sender = Sender::start(
            interface,
            "anyway-route runner no room",
            Ipv4Addr::new(239, 69, 251, 146),
            5246,
        );
        let sink = TestSink::new(4, RATE);
        let opener: SinkOpener = {
            let sink = sink.clone();
            Box::new(move || {
                let sink = sink.clone();
                Ok(Box::new(SmallSink { sink, most: 4 }) as Box<dyn Sink>)
            })
        };
        let mut runner = Runner::new(interface, opener);
        let joined = |id: u32| {
            let mut action = join(&sender.stream);
            if let Action::Join { id: to, .. } = &mut action {
                *to = id;
            }
            action
        };
        // Subscription n plays on output n; output 4 is what changes.
        let map = |id: u32, n: usize| {
            let mut map = vec![None; 4];
            map[id as usize - 1] = Some(0);
            map[3] = (n % 2 == 1).then_some(0);
            Some(map)
        };
        let mut card = Card::new(&sink, 4);
        for id in 1..=2 {
            runner.apply(&joined(id), map(id, 0)).unwrap();
        }
        let plays = |runner: &mut Runner, id: u32| {
            let reports = runner.reports(net::local_now_ns());
            for (id, report) in &reports {
                assert_eq!(report.failed, None, "subscription {id}");
                assert!(report.joined, "subscription {id} was stopped");
            }
            reports.iter().any(|(of, r)| *of == id && r.playing)
        };
        let began = Instant::now();
        while !(plays(&mut runner, 1) && plays(&mut runner, 2)) {
            assert!(began.elapsed() < DEADLINE, "never played");
            card.run();
        }
        card.run_blocks(20);
        let from = card.out.len();
        card.latest = 0;
        let change = |runner: &mut Runner, card: &mut Card, n: usize| {
            for id in 1..=2 {
                runner.apply(&Action::Refeed { id }, map(id, n)).unwrap();
            }
            let third = plays(runner, 3);
            runner.collect();
            card.run_blocks(1);
            third
        };
        for n in 1..=100 {
            change(&mut runner, &mut card, n);
        }
        let began = Instant::now();
        while sink.feeds() < 4 {
            assert!(began.elapsed() < DEADLINE, "the mixer never filled");
            change(&mut runner, &mut card, 1);
        }
        runner.apply(&joined(3), map(3, 0)).unwrap();
        let began = Instant::now();
        let mut n = 0;
        while !change(&mut runner, &mut card, n) {
            n += 1;
            assert!(began.elapsed() < DEADLINE, "the third never played");
        }
        for n in 1..=200 {
            change(&mut runner, &mut card, n);
        }
        let out = &card.out[from..];
        let last = &out[out.len() - 100 * BLOCK * 4..];
        let late = card.latest * 10;
        for (n, samples) in [out, out, last].into_iter().enumerate() {
            if let Some(why) = broken(&Card::channel(samples, n, 4)) {
                runner.stop_all();
                let said = format!("output {}: {why}; the card came {late} ms late", n + 1);
                assert!(late > LATE_MS, "{said}");
                return Err(said);
            }
        }
        let waits = |notes: &[(u32, String)], id: u32, what: &str| {
            let lines = notes.iter().filter(|(of, l)| *of == id && l.contains(what));
            lines.count()
        };
        let notes = runner.take_notes();
        for id in 1..=3 {
            assert!(waits(&notes, id, "") <= 1, "{notes:?}");
        }
        assert!(!notes.is_empty(), "nobody was said to wait");
        // Over: the changes that waited are made, and later the count is said, once.
        for _ in 0..250 {
            runner.reports(net::local_now_ns());
            runner.collect();
            card.run_blocks(1);
        }
        assert!(runner.take_notes().is_empty());
        runner.reports(net::local_now_ns() + WAITS_OVER_NS);
        runner.reports(net::local_now_ns() + WAITS_OVER_NS);
        let counted = runner.take_notes();
        println!("{notes:?}, then {counted:?}");
        assert!(!counted.is_empty(), "the waits were not counted");
        for id in 1..=3 {
            let lines = waits(&counted, id, "times more");
            assert!(lines <= waits(&notes, id, "waits for room"), "{counted:?}");
        }
        assert!(runner.waits.is_empty());
        runner.stop_all();
        sender.stop();
        Ok(())
    }

    #[test]
    fn a_busy_mixer_never_silences_a_session_that_plays() {
        a_change_the_mixer_refuses_waits(145, 5245, AddError::Busy, 0);
    }

    #[test]
    #[cfg(feature = "ptp")]
    fn a_join_waits_for_a_ptp_lock_then_takes_the_streams_clock() {
        let Some(interface) = interface() else { return };
        let _real = REAL_CLOCKS.read().unwrap_or_else(|e| e.into_inner());
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let stream = StreamInfo {
            name: "anyway-route runner ptp".to_string(),
            origin: interface,
            session_id: 1,
            session_version: 1,
            destination: Ipv4Addr::new(239, 69, 251, 5),
            port: 5115,
            ttl: 32,
            payload_type: 97,
            encoding: anyway_stream::proto::pcm::Encoding::L24,
            sample_rate: RATE,
            channels: 2,
            frames_per_packet: 48,
            // A domain no clock on a test network serves.
            ref_clock: RefClock::Ptp {
                grandmaster: ClockIdentity([0x02, 0, 0, 0xff, 0xfe, 0, 0, 0x01]),
                domain: 123,
            },
            media_clock_offset: Some(0),
            source: None,
        };
        let wait = Action::Join {
            id: 1,
            stream,
            second: None,
            wait_for_ptp_ms: 300,
            stream_clock: false,
            listen: false,
            watch: false,
            from: known(),
            over_running: false,
        };
        if let Err(e) = runner.apply(&wait, Some(vec![Some(0), None])) {
            eprintln!("{e}: skipped");
            runner.stop_all();
            return;
        }
        let began = Instant::now();
        let held = report(&mut runner);
        assert!(!held.joined && held.failed.is_none(), "{held:?}");
        assert!(!held.ptp_locked);
        assert_eq!(held.ptp, None);
        let mut started = held;
        while !started.joined {
            assert!(began.elapsed() < DEADLINE, "never started");
            std::thread::sleep(Duration::from_millis(10));
            started = report(&mut runner);
        }
        assert!(
            began.elapsed() >= Duration::from_millis(250),
            "did not wait"
        );
        assert_eq!(started.ptp, Some(false), "not on the stream's clock");
        assert_eq!(started.failed, None);
        runner.stop_all();
    }

    /// A stream nobody sends.
    fn unsent(interface: Ipv4Addr, name: &str, last: u8, port: u16) -> StreamInfo {
        StreamInfo {
            name: name.to_string(),
            origin: interface,
            session_id: 1,
            session_version: 1,
            destination: Ipv4Addr::new(239, 69, 251, last),
            port,
            ttl: 32,
            payload_type: 97,
            encoding: anyway_stream::proto::pcm::Encoding::L24,
            sample_rate: RATE,
            channels: 2,
            frames_per_packet: 48,
            ref_clock: RefClock::Local,
            media_clock_offset: Some(0),
            source: None,
        }
    }

    /// `count` stereo L24 packets of 48 frames, from sequence `seq` and timestamp `ts`.
    fn rtp(ssrc: u32, seq: u16, ts: u32, count: u16) -> Vec<Vec<u8>> {
        use anyway_stream::proto::rtp::RtpHeader;
        (0..count)
            .map(|n| {
                let mut out = vec![0u8; 12 + 48 * 2 * 3];
                RtpHeader {
                    marker: false,
                    payload_type: 97,
                    sequence: seq.wrapping_add(n),
                    timestamp: ts.wrapping_add(u32::from(n) * 48),
                    ssrc,
                }
                .write(&mut out);
                out
            })
            .collect()
    }

    fn tally_after(packets: &[Vec<u8>]) -> (Tally, u64) {
        use anyway_stream::proto::pcm::Encoding;
        use anyway_stream::receiver::{Receiver, ReceiverConfig};
        let mut r = Receiver::new(ReceiverConfig::new(97, Encoding::L24, 2, 48_000, 1 << 15));
        for p in packets {
            r.push(p, 0, None).unwrap();
        }
        (Tally::of(&r.counts()), r.stats().lost)
    }

    #[test]
    fn a_sender_restart_does_not_raise_the_lost_count_and_a_real_gap_does() {
        // A sender that restarts with a new sequence base and timestamps: Paradiso's older
        // figure reads 20,000 lost, the exact counts none.
        let mut restart = rtp(7, 100, 1_000, 10);
        restart.extend(rtp(7, 20_110, 1_000 + 20 * 48, 10));
        let (tally, old) = tally_after(&restart);
        assert_eq!(old, 20_000, "the figure no longer shown");
        assert_eq!((tally.packets, tally.lost), (20, 0));
        // Told as a restart, exactly.
        assert_eq!(tally.restarts, 1);

        // The same with a new SSRC.
        let mut restart = rtp(7, 100, 1_000, 10);
        restart.extend(rtp(8, 30_000, 900_000, 60));
        let (tally, _) = tally_after(&restart);
        assert_eq!((tally.lost, tally.restarts), (0, 1));

        // Three packets that never came are lost, and no restart.
        let mut gap = rtp(7, 100, 1_000, 10);
        gap.extend(rtp(7, 113, 1_000 + 13 * 48, 10));
        let (tally, _) = tally_after(&gap);
        assert_eq!((tally.lost, tally.restarts), (3, 0));
    }

    fn packets(runner: &Runner, id: u32) -> u64 {
        runner.held[&id]
            .session
            .as_ref()
            .expect("a session")
            .net()
            .expect("a received one")
            .stats()
            .packets
    }

    #[test]
    fn a_refeed_moves_an_output_away_without_restarting_the_session() {
        let Some(interface) = interface() else { return };
        let mut sender = Sender::start(
            interface,
            "anyway-route runner refeed",
            Ipv4Addr::new(239, 69, 251, 6),
            5116,
        );
        let sink = TestSink::new(4, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        runner
            .apply(
                &join(&sender.stream),
                Some(vec![None, Some(0), Some(0), None]),
            )
            .unwrap();
        let mut card = Card::new(&sink, 4);
        until_playing(&mut runner, &mut card);
        let both = card.run_blocks(20).to_vec();
        assert!(peak(&Card::channel(&both, 1, 4)) > 0.05);
        assert!(peak(&Card::channel(&both, 2, 4)) > 0.05);
        let before = packets(&runner, 1);

        // Output 3 goes to another subscription, whose stream never comes.
        let other = Action::Join {
            id: 2,
            stream: unsent(interface, "anyway-route runner nobody", 7, 5117),
            second: None,
            wait_for_ptp_ms: 0,
            stream_clock: true,
            listen: false,
            watch: false,
            from: known(),
            over_running: false,
        };
        runner
            .apply(&other, Some(vec![None, None, Some(0), None]))
            .unwrap();
        runner
            .apply(
                &Action::Refeed { id: 1 },
                Some(vec![None, Some(0), None, None]),
            )
            .unwrap();
        // The old feed plays on until the new one sounds (the reports hand over): output 2,
        // on both, has no gap.
        let began = Instant::now();
        let mut quiet = 0;
        loop {
            assert!(began.elapsed() < DEADLINE, "output 3 never went silent");
            runner.reports(net::local_now_ns());
            let blocks = card.run_blocks(1).to_vec();
            if peak(&Card::channel(&blocks, 1, 4)) < 0.05 {
                quiet += 1;
            }
            if Card::channel(&blocks, 2, 4).iter().all(|s| *s == 0.0) {
                break;
            }
        }
        assert_eq!(quiet, 0, "output 2 had quiet blocks");
        let began = Instant::now();
        let playing = |runner: &mut Runner| {
            runner
                .reports(net::local_now_ns())
                .iter()
                .any(|(id, r)| *id == 1 && r.playing)
        };
        while !playing(&mut runner) {
            assert!(began.elapsed() < DEADLINE, "the new feed never played");
            card.run();
        }
        let after = card.run_blocks(30).to_vec();
        assert!(
            Card::channel(&after, 2, 4).iter().all(|s| *s == 0.0),
            "output 3 still sounds"
        );
        let last = Card::channel(&after[20 * BLOCK * 4..], 1, 4);
        let level = 20.0 * f64::from(peak(&last)).log10();
        assert!(
            (level - LEVEL_DB).abs() < 1.0,
            "output 2 at {level:.2} dBFS"
        );
        // The same session: its count went on from where it was.
        assert!(packets(&runner, 1) > before, "the session was restarted");
        runner.stop_all();
        sender.stop();
    }

    #[test]
    fn a_refeed_without_a_session_does_nothing() {
        let Some(interface) = interface() else { return };
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let refeed = Action::Refeed { id: 1 };
        assert_eq!(runner.apply(&refeed, Some(vec![Some(0), None])), Ok(()));
        assert!(runner.reports(net::local_now_ns()).is_empty());
    }

    #[test]
    fn a_map_partly_beyond_the_device_plays_what_it_has_and_says_so() {
        let Some(interface) = interface() else { return };
        let mut sender = Sender::start(
            interface,
            "anyway-route runner partly",
            Ipv4Addr::new(239, 69, 251, 8),
            5118,
        );
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let said = runner.apply(
            &join(&sender.stream),
            Some(vec![Some(0), None, None, Some(0), Some(0)]),
        );
        assert_eq!(
            said,
            Err("outputs 4 and 5 are not on this device, which has 2".to_string())
        );
        assert_eq!(report(&mut runner).failed, None);
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        let out = card.run_blocks(20).to_vec();
        assert!(peak(&Card::channel(&out[10 * BLOCK * 2..], 0, 2)) > 0.05);
        runner.stop_all();
        sender.stop();
    }

    #[test]
    fn a_map_wholly_beyond_the_device_fails_and_never_plays() {
        let Some(interface) = interface() else { return };
        let mut sender = Sender::start(
            interface,
            "anyway-route runner beyond",
            Ipv4Addr::new(239, 69, 251, 186),
            5286,
        );
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let why = "output 3 is not on this device, which has 2".to_string();
        let said = runner.apply(&join(&sender.stream), Some(vec![None, None, Some(0)]));
        assert_eq!(said, Err(why.clone()));
        let mut card = Card::new(&sink, 2);
        card.run_blocks(50);
        let shown = report(&mut runner);
        assert_eq!(shown.failed, Some(why));
        assert!(!shown.joined && !shown.playing, "{shown:?}");
        assert!(card.out.iter().all(|s| *s == 0.0));
        runner.stop_all();
        sender.stop();
    }

    /// A tone sent twice (SMPTE ST 2022-7), to two groups from one interface, until stopped;
    /// either leg can be made to fail for a number of packets.
    struct TwoLegs {
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
        /// The stream as each leg carries it.
        streams: [StreamInfo; 2],
        /// Packets to fail on each leg from the next one on.
        fail: Arc<[AtomicU32; 2]>,
    }

    impl TwoLegs {
        fn start(interface: Ipv4Addr, name: &str, groups: [Ipv4Addr; 2], port: u16) -> TwoLegs {
            TwoLegs::start_from([interface; 2], name, groups, port, [0, 0])
        }

        /// The same, each leg from an address of its own; its first `failing` packets fail.
        fn start_from(
            interfaces: [Ipv4Addr; 2],
            name: &str,
            groups: [Ipv4Addr; 2],
            port: u16,
            failing: [u32; 2],
        ) -> TwoLegs {
            let [interface, second_interface] = interfaces;
            let (tx, rx) = mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let stopping = stop.clone();
            let fail = Arc::new(failing.map(AtomicU32::new));
            let failing = fail.clone();
            let mut config = SendConfig::new(name, 2);
            config.destination = Some(groups[0]);
            config.port = port;
            let mut second = SecondaryLeg::new(second_interface);
            second.destination = Some(groups[1]);
            config.secondary = Some(second);
            let thread = std::thread::spawn(move || {
                let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
                let mut session =
                    SendSession::open(interface, config, None, model).expect("the sender opens");
                tx.send(session.stream().clone()).unwrap();
                let mut tone = Tone::new(1000.0, LEVEL_DB, RATE, 2);
                while !stopping.load(Ordering::Relaxed) {
                    for (leg, n) in failing.iter().enumerate() {
                        let n = n.swap(0, Ordering::Relaxed);
                        if n > 0 {
                            session.fail_next_sends_on_leg_for_tests(leg, n);
                        }
                    }
                    session.send_next(&mut tone);
                }
            });
            let first = rx.recv().expect("the sender started");
            let second = StreamInfo {
                destination: groups[1],
                source: first.source.map(|_| second_interface),
                ..first.clone()
            };
            TwoLegs {
                stop,
                thread: Some(thread),
                streams: [first, second],
                fail,
            }
        }

        fn fail(&self, leg: usize, packets: u32) {
            self.fail[leg].store(packets, Ordering::Relaxed);
        }
    }

    impl Drop for TwoLegs {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn join_both(first: &StreamInfo, second: &StreamInfo) -> Action {
        Action::Join {
            id: 1,
            stream: first.clone(),
            second: Some(second.clone()),
            wait_for_ptp_ms: 0,
            stream_clock: true,
            listen: false,
            watch: false,
            from: known(),
            over_running: false,
        }
    }

    /// Renders until subscription 1's report holds `what`; the report.
    fn until_report(
        runner: &mut Runner,
        card: &mut Card,
        what: &str,
        done: impl Fn(&Report) -> bool,
    ) -> Report {
        let began = Instant::now();
        loop {
            let now = report(runner);
            if done(&now) {
                return now;
            }
            assert!(began.elapsed() < DEADLINE, "never {what}: {now:?}");
            card.run();
        }
    }

    fn played(active: [bool; 2]) -> impl Fn(&Report) -> bool {
        let state = |on| {
            if on {
                PathState::Active
            } else {
                PathState::Silent
            }
        };
        let paths = active.map(state);
        move |r| r.second_path == SecondPath::Played { paths }
    }

    /// An address no machine has (TEST-NET-1): an interface that cannot be used.
    const NOWHERE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);

    #[test]
    fn a_second_path_refused_at_join_is_tried_again_until_it_is_taken() {
        let Some(interface) = interface() else { return };
        let groups = [
            Ipv4Addr::new(239, 69, 251, 45),
            Ipv4Addr::new(239, 69, 251, 46),
        ];
        let sender = TwoLegs::start(interface, "anyway-route runner later path", groups, 5145);
        let [first, second] = sender.streams.clone();
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        // The second network's interface has no address yet.
        runner.set_second_interface(Some(NOWHERE));
        runner.set_second_retry_ms(200, 400);
        runner
            .apply(&join_both(&first, &second), Some(vec![Some(0), None]))
            .unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        let refused = report(&mut runner);
        assert!(
            matches!(refused.second_path, SecondPath::NotPlayed(_)),
            "{refused:?}"
        );
        // Tried again and refused again: the wait doubles, to its longest.
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(1_000) {
            card.run();
            report(&mut runner);
        }
        assert_eq!(runner.held[&1].retry_wait_ns, 400_000_000);
        assert!(matches!(
            report(&mut runner).second_path,
            SecondPath::NotPlayed(_)
        ));
        // Its address comes: both paths are taken at the next try, with no new join.
        runner.set_second_interface(None);
        until_report(&mut runner, &mut card, "both paths", played([true, true]));
        assert_eq!(runner.held[&1].session.as_ref().unwrap().leg_count(), 2);
        assert_eq!(runner.held[&1].retry_at_ns, None);
        runner.stop_all();
    }

    #[test]
    fn the_second_path_alone_plays_when_the_first_cannot_be_joined() {
        let Some(interface) = interface() else { return };
        let groups = [
            Ipv4Addr::new(239, 69, 251, 47),
            Ipv4Addr::new(239, 69, 251, 48),
        ];
        let sender = TwoLegs::start(interface, "anyway-route runner second alone", groups, 5147);
        let [first, second] = sender.streams.clone();
        let sink = TestSink::new(2, RATE);
        // The first network's interface cannot be used; the second's can.
        let mut runner = Runner::new(NOWHERE, opener(&sink));
        runner.set_second_interface(Some(interface));
        runner
            .apply(&join_both(&first, &second), Some(vec![Some(0), None]))
            .unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        let alone = until_report(
            &mut runner,
            &mut card,
            "the second path bringing it",
            played([false, true]),
        );
        assert_eq!(alone.failed, None);
        let held = &runner.held[&1];
        assert!(held.alone == Some(1) && held.second_refused.is_some());
        assert!(held.retry_at_ns.is_some(), "both are tried again");
        runner.stop_all();
    }

    #[test]
    fn two_paths_are_played_as_one_and_either_failing_loses_nothing() {
        let Some(interface) = interface() else { return };
        let groups = [
            Ipv4Addr::new(239, 69, 251, 41),
            Ipv4Addr::new(239, 69, 251, 42),
        ];
        let sender = TwoLegs::start(interface, "anyway-route runner two paths", groups, 5141);
        let [first, second] = sender.streams.clone();
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        runner
            .apply(&join_both(&first, &second), Some(vec![Some(0), None]))
            .unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        until_report(&mut runner, &mut card, "both paths", played([true, true]));
        let begun = report(&mut runner);
        let packets = |r: &Report| r.packet_age_ms.is_some();
        assert!(packets(&begun));

        // The second path fails for 300 packets (300 ms), then the first does: each time the
        // other brings every packet, so nothing is lost and nothing is heard.
        for leg in [1, 0] {
            sender.fail(leg, 300);
            let mut down = [true, true];
            down[leg] = false;
            until_report(&mut runner, &mut card, "one path down", played(down));
            until_report(
                &mut runner,
                &mut card,
                "both paths again",
                played([true, true]),
            );
        }
        card.run_blocks(10);
        let end = report(&mut runner);
        assert_eq!(end.failed, None);
        // Lost, late, gaps played, resyncs: the stream played whole.
        assert_eq!(end.counters, [0, 0, 0, 0], "{end:?}");
        let held = runner.held.get(&1).unwrap();
        let session = held.session.as_ref().unwrap();
        assert_eq!(session.leg_count(), 2);
        for leg in 0..2 {
            let c = session.net().unwrap().leg_counts(leg).unwrap();
            assert!(c.packets > 0 && c.first > 0, "leg {leg}: {c:?}");
        }
        // The output never fell silent once playing: no block of 10 ms without the tone.
        let out = Card::channel(&card.out, 0, 2);
        let from = out.iter().position(|s| s.abs() > 0.05).unwrap() + BLOCK;
        for (n, block) in out[from..].chunks(BLOCK).enumerate() {
            assert!(peak(block) > 0.05, "block {n} after the start is silent");
        }
        runner.stop_all();
    }

    /// The runner under a resolver that knows a stream of two paths, announced from its first
    /// leg's address.
    #[cfg(target_os = "linux")]
    struct Ruled {
        runner: Runner,
        resolver: Resolver,
        began: Instant,
        /// Joins so far.
        joins: usize,
    }

    #[cfg(target_os = "linux")]
    impl Ruled {
        fn new([first, second]: &[StreamInfo; 2], runner: Runner) -> Ruled {
            let sdp = |s: &StreamInfo| Some(s.to_sdp());
            let path = |n, s| PathEntry {
                endpoint: n,
                sdp: sdp(s),
            };
            let subscription = Subscription {
                id: 1,
                label: String::new(),
                name: first.name.clone(),
                identity: None,
                follow: None,
                enabled: true,
                last_ptp: false,
                redundant_set: 7,
                delay_us: None,
                map: vec![MapEntry {
                    output: 1,
                    channel: 1,
                }],
                paths: vec![path(1, first), path(2, second)],
            };
            let (resolver, acts) = Resolver::new(&[subscription], true, 0);
            let mut it = Ruled {
                runner,
                resolver,
                began: Instant::now(),
                joins: 0,
            };
            it.apply(acts);
            it.announce(first, Some(second.clone()), "sap its own");
            it
        }

        fn announce(&mut self, s: &StreamInfo, second: Option<StreamInfo>, key: &str) {
            let sighting = Sighting {
                keywords: None,
                stream: s.clone(),
                key: key.into(),
                heard_from: None,
                second,
                addresses: Vec::new(),
            };
            let acts = self.resolver.found(self.now(), sighting);
            self.apply(acts);
        }

        fn now(&self) -> u64 {
            self.began.elapsed().as_millis() as u64
        }

        fn apply(&mut self, acts: Vec<Action>) {
            for a in acts {
                self.joins += usize::from(matches!(a, Action::Join { .. }));
                self.runner.apply(&a, Some(vec![Some(0), None])).unwrap();
            }
        }

        fn report(&mut self) -> Report {
            let r = report(&mut self.runner);
            let acts = self.resolver.report(self.now(), 1, r.clone());
            self.apply(acts);
            r
        }

        fn until(&mut self, card: &mut Card, what: &str, done: impl Fn(&Report) -> bool) -> Report {
            let began = Instant::now();
            loop {
                let r = self.report();
                if done(&r) {
                    return r;
                }
                assert!(began.elapsed() < DEADLINE, "never {what}: {r:?}");
                card.run();
            }
        }

        fn from(&self) -> [Option<Ipv4Addr>; 2] {
            self.runner.held[&1].from
        }
    }

    /// The output never fell silent once playing: no block of 10 ms without the tone.
    fn assert_never_silent(card: &Card) {
        let out = Card::channel(&card.out, 0, 2);
        let from = out.iter().position(|s| s.abs() > 0.05).unwrap() + BLOCK;
        for (n, block) in out[from..].as_chunks::<BLOCK>().0.iter().enumerate() {
            assert!(peak(block) > 0.05, "block {n} after the start is silent");
        }
    }

    /// The resolver's rule 21: a path whose sender is not heard is closed, however long that
    /// lasts, and taken from its own sender once that sends, with no break of the other. Either
    /// path, late by half a second (a slow join on its network) or by many looks.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_path_that_starts_late_from_another_address_is_found_and_joined_without_a_break() {
        if interface().is_none() {
            return;
        }
        let addresses = [Ipv4Addr::LOCALHOST, Ipv4Addr::new(127, 0, 0, 3)];
        for (n, (late, by)) in [(1, 500), (1, 6_000), (0, 1_500)].into_iter().enumerate() {
            let group = |leg: u8| Ipv4Addr::new(239, 69, 251, 60 + 2 * n as u8 + leg);
            let mut failing = [0; 2];
            failing[late] = by;
            let port = 5161 + 2 * n as u16;
            let name = format!("anyway-route runner late leg {n}");
            let sender = TwoLegs::start_from(addresses, &name, [group(0), group(1)], port, failing);
            let sink = TestSink::new(2, RATE);
            let runner = Runner::new(addresses[0], opener(&sink));
            let mut it = Ruled::new(&sender.streams, runner);
            let mut card = Card::new(&sink, 2);
            let mut down = [true, true];
            down[late] = false;
            // Half a second late, it may be there before the first sounds.
            if by > 1_000 {
                it.until(&mut card, "one path", |r| r.playing && played(down)(r));
                assert_eq!(it.from()[late], None, "closed");
                assert_eq!(it.from()[1 - late], Some(addresses[1 - late]));
            }
            it.until(&mut card, "both paths", played([true, true]));
            assert_eq!(it.from(), addresses.map(Some));
            for _ in 0..40 {
                card.run_blocks(1);
                it.report();
            }
            let held = it.runner.held.get(&1).unwrap();
            assert!(held.replaced.is_empty() && held.plays[&0].earlier.is_empty());
            assert_eq!(it.report().counters[2..], [0, 0]);
            assert_never_silent(&card);
            // The path that was there alone can go now, with no join.
            let joins = it.joins;
            sender.fail(1 - late, 300);
            let mut other = [false, false];
            other[late] = true;
            it.until(&mut card, "the late one alone", played(other));
            it.until(&mut card, "both again", played([true, true]));
            assert_eq!(it.joins, joins);
            assert_never_silent(&card);
            it.runner.stop_all();
        }
    }

    /// A stranger that alone sends to a path another name announces is never taken on it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_path_another_name_sends_to_stays_closed() {
        if interface().is_none() {
            return;
        }
        let addresses = [Ipv4Addr::LOCALHOST, Ipv4Addr::new(127, 0, 0, 3)];
        let groups = [
            Ipv4Addr::new(239, 69, 251, 70),
            Ipv4Addr::new(239, 69, 251, 71),
        ];
        let sender = TwoLegs::start_from(
            addresses,
            "anyway-route runner not its own",
            groups,
            5171,
            [0, 0],
        );
        let sink = TestSink::new(2, RATE);
        let runner = Runner::new(addresses[0], opener(&sink));
        let mut it = Ruled::new(&sender.streams, runner);
        let vox = StreamInfo {
            name: "Vox".into(),
            origin: addresses[1],
            session_id: 9,
            ..sender.streams[1].clone()
        };
        // It is the second path's address alone that the other has.
        let first = sender.streams[0].clone();
        it.announce(&first, None, "sap its own");
        it.announce(&vox, None, "sap vox");
        let mut card = Card::new(&sink, 2);
        it.until(&mut card, "one path", |r| r.playing);
        let r = it.until(&mut card, "three looks", |r| r.look.number >= 3);
        assert_eq!(r.look.paths[1].len(), 1, "it is heard");
        assert_eq!(it.from(), [Some(addresses[0]), None], "and not taken");
        it.runner.stop_all();
    }

    /// Joined again over itself while the mixer is full, twice: what plays goes on until there
    /// is room, whatever else is asked meanwhile, and then one feed is left.
    #[test]
    fn a_join_over_a_running_session_waits_for_room_and_leaves_no_feed_behind() {
        let Some(interface) = interface() else { return };
        let group = Ipv4Addr::new(239, 69, 251, 149);
        let sender = Sender::start(interface, "anyway-route runner over full", group, 5249);
        for back in [false, true] {
            let sink = TestSink::new(2, RATE);
            let refuse = Arc::new(std::sync::Mutex::new(None));
            let opener: SinkOpener = {
                let (sink, refuse) = (sink.clone(), refuse.clone());
                Box::new(move || {
                    let (sink, refuse) = (sink.clone(), refuse.clone());
                    Ok(Box::new(RefusingSink { sink, refuse }) as Box<dyn Sink>)
                })
            };
            let mut runner = Runner::new(interface, opener);
            let map = Some(vec![Some(0), None]);
            let mut again = join(&sender.stream);
            runner.apply(&again, map.clone()).unwrap();
            let mut card = Card::new(&sink, 2);
            until_playing(&mut runner, &mut card);
            card.run_blocks(20);
            let from = card.out.len();
            if let Action::Join { over_running, .. } = &mut again {
                *over_running = true;
            }
            *refuse.lock().unwrap() = Some(AddError::Full);
            // What plays meanwhile is counted as played, or it would be said to be silent.
            let played = |r: &mut Runner| r.samples().first().map(|(_, s)| s.played_ms);
            let before = played(&mut runner).unwrap();
            let began = Instant::now();
            for _ in 0..2 {
                assert_eq!(runner.apply(&again, map.clone()), Ok(()));
                for _ in 0..250 {
                    card.run_blocks(1);
                    assert_eq!(report(&mut runner).failed, None);
                    runner.collect();
                }
            }
            let counted = played(&mut runner).unwrap() - before;
            // 5 s of blocks, on a slow computer a little more.
            let took = began.elapsed().as_secs_f64() * 1_000.0;
            let right = 4_900.0..took + 100.0;
            assert!(right.contains(&counted), "{counted} ms of {took}");
            whole(&Card::channel(&card.out[from..], 0, 2), "while it is full");
            // A map change while the new session's feed waits.
            let refeed = Action::Refeed { id: 1 };
            runner.apply(&refeed, Some(vec![Some(1), None])).unwrap();
            for _ in 0..50 {
                card.run_blocks(1);
                assert_eq!(report(&mut runner).failed, None);
                runner.collect();
            }
            // And back: what plays is the old session's still, and the new one takes its place.
            if back {
                runner.apply(&refeed, map.clone()).unwrap();
                report(&mut runner);
            }
            *refuse.lock().unwrap() = None;
            for _ in 0..100 {
                card.run_blocks(1);
                report(&mut runner);
                runner.collect();
            }
            assert_eq!(sink.feeds(), 1, "a feed was left behind");
            assert!(
                runner.held[&1].replaced.is_empty() && runner.held[&1].plays[&0].earlier.is_empty()
            );
            let out = Card::channel(&card.out[from..], 0, 2);
            for (n, block) in out.as_chunks::<BLOCK>().0.iter().enumerate() {
                assert!(peak(block) > 0.05, "block {n} is silent");
            }
            runner.stop_all();
        }
    }

    /// A session that cannot be opened in the place of one that plays: that one plays on, the
    /// state says that a change waits, and it is made once it can be; unless the resolver says
    /// meanwhile that what plays is not its own.
    #[test]
    fn a_join_that_cannot_be_opened_over_a_running_session_waits_while_that_plays_on() {
        let Some(interface) = interface() else { return };
        let groups = [
            Ipv4Addr::new(239, 69, 251, 74),
            Ipv4Addr::new(239, 69, 251, 75),
        ];
        let sender = TwoLegs::start(interface, "anyway-route runner waits", groups, 5175);
        let [first, second] = sender.streams.clone();
        let map = Some(vec![Some(0), None]);
        for wrong in [false, true] {
            let sink = TestSink::new(2, RATE);
            let mut runner = Runner::new(interface, opener(&sink));
            runner.second_retry_ns = (100_000_000, 400_000_000);
            // The second network's interface cannot be used.
            runner.set_second_interface(Some(NOWHERE));
            let with = |to: [Option<Ipv4Addr>; 2], over| {
                let mut action = join_both(&first, &second);
                if let Action::Join {
                    from, over_running, ..
                } = &mut action
                {
                    (*from, *over_running) = (to, over);
                }
                action
            };
            let lo = Some(interface);
            runner.apply(&with([lo, None], false), map.clone()).unwrap();
            let mut card = Card::new(&sink, 2);
            until_playing(&mut runner, &mut card);
            card.run_blocks(20);
            // The second path alone from now on, which cannot be opened.
            let said = runner.apply(&with([None, lo], true), map.clone());
            assert!(said.unwrap_err().contains("what plays goes on"));
            let waits = |r: &Report| match &r.second_path {
                SecondPath::NotPlayed(why) => why.contains("waits"),
                _ => false,
            };
            let before = runner.samples()[0].1.played_ms;
            let began = Instant::now();
            for _ in 0..100 {
                card.run_blocks(1);
                let r = report(&mut runner);
                assert!(waits(&r) && r.playing && r.failed.is_none(), "{r:?}");
                assert_eq!(runner.held[&1].alone, Some(0));
            }
            let counted = runner.samples()[0].1.played_ms - before;
            // 1 s of blocks, on a slow computer more.
            let took = began.elapsed().as_secs_f64() * 1_000.0;
            let right = 900.0..took + 100.0;
            assert!(right.contains(&counted), "{counted} ms of {took}");
            assert_never_silent(&card);
            if wrong {
                // What plays is another's: it stops, and nothing waits any more.
                let mut listen = with([None; 2], false);
                if let Action::Join { listen, .. } = &mut listen {
                    *listen = true;
                }
                runner.apply(&listen, map.clone()).unwrap();
                let r = report(&mut runner);
                assert!(!r.playing && !waits(&r), "{r:?}");
                assert!(runner.held[&1].session.is_none());
            } else {
                runner.set_second_interface(None);
                let r = until_report(&mut runner, &mut card, "the change", |r| !waits(r));
                assert_eq!(runner.held[&1].alone, Some(1));
                assert_eq!(r.failed, None);
                for _ in 0..60 {
                    card.run_blocks(1);
                    report(&mut runner);
                }
                assert!(runner.held[&1].replaced.is_empty());
                assert_never_silent(&card);
            }
            runner.stop_all();
        }
    }

    /// `over_running`: a session joined again plays on until the new one sounds.
    #[test]
    fn a_join_over_a_running_session_is_heard_as_no_break() {
        let Some(interface) = interface() else { return };
        let group = Ipv4Addr::new(239, 69, 251, 72);
        let sender = Sender::start(interface, "anyway-route runner joined over", group, 5173);
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let map = Some(vec![Some(0), None]);
        let mut again = join(&sender.stream);
        runner.apply(&again, map.clone()).unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        card.run_blocks(20);
        if let Action::Join { over_running, .. } = &mut again {
            *over_running = true;
        }
        runner.apply(&again, map).unwrap();
        assert!(!runner.held[&1].replaced.is_empty(), "the old one plays on");
        for _ in 0..60 {
            card.run_blocks(1);
            let r = report(&mut runner);
            assert!(r.packet_age_ms.is_some_and(|a| a < 500), "{r:?}");
        }
        assert!(runner.held[&1].replaced.is_empty(), "and went");
        let out = Card::channel(&card.out, 0, 2);
        let from = out.iter().position(|s| s.abs() > 0.05).unwrap() + BLOCK;
        for (n, block) in out[from..].as_chunks::<BLOCK>().0.iter().enumerate() {
            assert!(peak(block) > 0.05, "block {n} after the start is silent");
        }
        runner.stop_all();
    }

    /// A session in the place of one that plays, which brings nothing: what plays is heard, counted and
    /// told of as before, for however long; and once another is chosen that does, nothing of either is
    /// left.
    #[test]
    fn a_session_that_brings_nothing_never_takes_the_place_of_one_that_plays() {
        let Some(interface) = interface() else { return };
        let group = Ipv4Addr::new(239, 69, 251, 79);
        let sender = Sender::start(interface, "anyway-route runner goes on", group, 5179);
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let map = Some(vec![Some(0), None]);
        runner.apply(&join(&sender.stream), map.clone()).unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        card.run_blocks(40);
        let over = |stream: &StreamInfo| {
            let mut action = join(stream);
            if let Action::Join { over_running, .. } = &mut action {
                *over_running = true;
            }
            action
        };
        let from = card.out.len();
        let before = report(&mut runner);
        let sample = runner.samples()[0].1.clone();
        let began = Instant::now();
        // Twice: one that waits gives way to the next.
        for n in [80, 81] {
            let nobody = unsent(interface, "anyway-route runner nobody", n, 5180);
            runner.apply(&over(&nobody), map.clone()).unwrap();
            for _ in 0..150 {
                card.run_blocks(1);
                let now = report(&mut runner);
                assert!(now.playing);
                assert_eq!((now.delay_ms, now.player), (before.delay_ms, before.player));
                runner.collect();
            }
            assert_eq!(
                runner.held[&1].replaced.len(),
                1,
                "what plays, and nothing else"
            );
            assert_eq!(sink.feeds(), 2);
        }
        let played = runner.samples()[0].1.played_ms - sample.played_ms;
        let took = began.elapsed().as_secs_f64() * 1_000.0;
        assert!(
            (2_900.0..took + 100.0).contains(&played),
            "{played} ms of {took}"
        );
        runner.apply(&over(&sender.stream), map).unwrap();
        for _ in 0..30 {
            card.run_blocks(1);
            report(&mut runner);
            runner.collect();
        }
        assert!(runner.held[&1].replaced.is_empty());
        assert_eq!(sink.feeds(), 1);
        assert_ne!(report(&mut runner).player, before.player);
        whole(&Card::channel(&card.out[from..], 0, 2), "all the while");
        runner.stop_all();
    }

    /// A stream on two sound devices, one of which stands still: a new session is heard on the other at
    /// once, and the old one stays for as long as the first may still play it. Pulled out, it holds
    /// nothing back.
    #[test]
    fn each_sound_device_changes_over_by_itself() {
        let Some(interface) = interface() else { return };
        let group = Ipv4Addr::new(239, 69, 251, 82);
        let sender = Sender::start(interface, "anyway-route runner two devices", group, 5182);
        for pulled_out in [false, true] {
            let (first, second) = (TestSink::new(2, RATE), TestSink::new(2, RATE));
            let mut runner = Runner::new(interface, opener(&first));
            runner.set_card(1, Some(Box::new(second.clone())));
            let mut map = vec![None; BLOCK_OUTPUTS + 1];
            (map[0], map[BLOCK_OUTPUTS]) = (Some(0), Some(1));
            let mut again = join(&sender.stream);
            runner.apply(&again, Some(map.clone())).unwrap();
            let (mut card, mut other) = (Card::new(&first, 2), Card::new(&second, 2));
            let began = Instant::now();
            while !(report(&mut runner).playing
                && second.feeds() == 1
                && began.elapsed().as_millis() > 500)
            {
                card.run();
                other.run();
            }
            if let Action::Join { over_running, .. } = &mut again {
                *over_running = true;
            }
            runner.apply(&again, Some(map.clone())).unwrap();
            for _ in 0..60 {
                card.run_blocks(1);
                report(&mut runner);
                runner.collect();
            }
            let number = |runner: &Runner, block| {
                let play = &runner.held[&1].plays[&block];
                play.heard().map(|f| f.source.session)
            };
            let new = runner.held[&1].session_number;
            assert_eq!(first.feeds(), 1);
            assert_eq!(number(&runner, 0), Some(new));
            assert_ne!(number(&runner, 1), Some(new));
            assert_eq!(runner.held[&1].replaced.len(), 1);
            if pulled_out {
                drop(runner.set_card(1, None));
                report(&mut runner);
            } else {
                // It goes on, and changes over.
                for _ in 0..30 {
                    other.run_blocks(1);
                    report(&mut runner);
                    runner.collect();
                }
                assert_eq!(number(&runner, 1), Some(new));
                assert_eq!(second.feeds(), 1);
            }
            assert!(runner.held[&1].replaced.is_empty());
            runner.stop_all();
        }
    }

    /// The same, but it is the device itself, which has got another address.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_device_of_two_unicast_paths_plays_from_another_address_once_it_is_announced_there() {
        let Some(interface) = interface() else { return };
        let of = |port| StreamInfo {
            destination: Ipv4Addr::LOCALHOST,
            ..unsent(interface, "anyway-route pair stranger", 90, port)
        };
        let (first, second) = (of(5291), of(5293));
        // Per path: 0 nobody, else the last number of the address that sends.
        let sends = Arc::new([AtomicUsize::new(1), AtomicUsize::new(1)]);
        let stop = Arc::new(AtomicBool::new(false));
        let sending = {
            let (sends, stop) = (sends.clone(), stop.clone());
            std::thread::spawn(move || {
                let from =
                    [1, 2].map(|n| UdpSocket::bind((Ipv4Addr::new(127, 0, 0, n), 0)).unwrap());
                let (began, mut n) = (Instant::now(), 0u32);
                while !stop.load(Ordering::Relaxed) {
                    while u128::from(n) <= began.elapsed().as_millis() {
                        for (who, port) in sends.iter().zip([5291, 5293]) {
                            let who = who.load(Ordering::Relaxed);
                            if who == 0 {
                                continue;
                            }
                            let mut out = vec![0u8; 12 + 48 * 6];
                            anyway_stream::proto::rtp::RtpHeader {
                                marker: false,
                                payload_type: 97,
                                sequence: (n as u16).wrapping_add(1_000 * who as u16),
                                timestamp: n.wrapping_mul(48),
                                ssrc: 70 + who as u32,
                            }
                            .write(&mut out);
                            // The first is at an eighth of full scale, the second at a quarter.
                            for sample in out[12..].as_chunks_mut::<3>().0 {
                                *sample = [0x10 * who as u8, 0, 0];
                            }
                            let _ = from[who - 1].send_to(&out, (Ipv4Addr::LOCALHOST, port));
                        }
                        n += 1;
                    }
                    std::thread::sleep(Duration::from_micros(300));
                }
            })
        };
        let set = |a: usize, b: usize| {
            sends[0].store(a, Ordering::Relaxed);
            sends[1].store(b, Ordering::Relaxed);
        };
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let mut card = Card::new(&sink, 2);
        let map = Some(vec![Some(0), None]);
        let mut any = join_both(&first, &second);
        if let Action::Join { from, .. } = &mut any {
            *from = [None; 2];
        }
        runner.apply(&any, map.clone()).unwrap();
        until_playing(&mut runner, &mut card);
        let run = |runner: &mut Runner, card: &mut Card, blocks: usize| {
            let mut last = None;
            for _ in 0..blocks {
                card.run_blocks(1);
                last = Some(report(runner));
            }
            last.unwrap()
        };
        let is = |card: &Card, level: f32| {
            let last = Card::channel(&card.out[card.out.len() - 20 * BLOCK * 2..], 0, 2);
            last.iter().all(|s| (s - level).abs() < 0.01)
        };
        let other = Ipv4Addr::new(127, 0, 0, 2);
        run(&mut runner, &mut card, 60);
        assert!(is(&card, 0.125));

        // The same device gets another address: until it is announced from there it may be anybody.
        set(2, 2);
        let r = run(&mut runner, &mut card, 300);
        assert_eq!(r.not_its_sender, Some(other), "{r:?}");
        runner.apply(&any, map.clone()).unwrap();
        run(&mut runner, &mut card, 100);
        assert!(is(&card, 0.0), "joined again by the old description");
        let moved = |s: &StreamInfo| StreamInfo {
            origin: other,
            session_version: s.session_version + 1,
            ..s.clone()
        };
        let mut again = join_both(&moved(&first), &moved(&second));
        if let Action::Join { from, .. } = &mut again {
            *from = [None; 2];
        }
        runner.apply(&again, map).unwrap();
        let r = run(&mut runner, &mut card, 200);
        assert_eq!(r.not_its_sender, None, "{r:?}");
        assert!(is(&card, 0.25));
        runner.stop_all();
        stop.store(true, Ordering::Relaxed);
        let _ = sending.join();
    }

    const NOBODY: usize = 9;

    /// Two senders on loopback, each with a socket and a stream of its own, of which the one that the number
    /// says sends stereo packets of 1 ms to `port`, until it is [`NOBODY`]. The channels of the first have
    /// 0.125 and 0.375, those of the second 0.25 and 0.5.
    fn unicast_senders(port: u16, sends: Arc<AtomicUsize>) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let from = [0, 1].map(|_| UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
            let (began, mut n) = (Instant::now(), 0u32);
            loop {
                while u128::from(n) <= began.elapsed().as_millis() {
                    let who = sends.load(Ordering::Relaxed);
                    if who == NOBODY {
                        return;
                    }
                    let mut out = vec![0u8; 12 + 48 * 6];
                    anyway_stream::proto::rtp::RtpHeader {
                        marker: false,
                        payload_type: 97,
                        sequence: n as u16,
                        timestamp: n.wrapping_mul(48),
                        ssrc: 70 + who as u32,
                    }
                    .write(&mut out);
                    let samples = out[12..].as_chunks_mut::<3>().0;
                    for (c, sample) in samples.iter_mut().enumerate() {
                        *sample = [0x10 * (who as u8 + 1) + 0x20 * (c % 2) as u8, 0, 0];
                    }
                    let _ = from[who].send_to(&out, (Ipv4Addr::LOCALHOST, port));
                    n += 1;
                }
                std::thread::sleep(Duration::from_micros(300));
            }
        })
    }

    /// Two unicast streams to one address and port of this computer share a socket's place, and the system
    /// hands the packets of both to either: what is heard there ends before another is received there,
    /// whichever of the two is told first, and also where it is the same stream, described anew.
    #[test]
    fn a_unicast_stream_ends_before_another_is_received_at_its_port() {
        let of = |name: &str| StreamInfo {
            destination: Ipv4Addr::LOCALHOST,
            channels: 2,
            ..unsent(Ipv4Addr::LOCALHOST, name, 90, 5195)
        };
        let (a, b) = (
            of("anyway-route port first"),
            of("anyway-route port second"),
        );
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Way {
            LeaveFirst,
            JoinFirst,
            Anew,
        }
        for way in [Way::LeaveFirst, Way::JoinFirst, Way::Anew] {
            // Who sends: the first stream, or the second.
            let sends = Arc::new(AtomicUsize::new(0));
            let sending = unicast_senders(5195, sends.clone());
            let sink = TestSink::new(2, RATE);
            let mut runner = Runner::new(Ipv4Addr::LOCALHOST, opener(&sink));
            let mut card = Card::new(&sink, 2);
            let action = |s: &StreamInfo, id: u32, over: bool| {
                let mut j = join(s);
                if let Action::Join {
                    id: its,
                    from,
                    over_running,
                    ..
                } = &mut j
                {
                    (*its, *from, *over_running) = (id, [None; 2], over);
                }
                j
            };
            let (first, second) = (Some(vec![Some(0), None]), Some(vec![Some(1), None]));
            runner.set_wanted(vec![Some(1), None], BTreeSet::new());
            runner.apply(&action(&a, 1, false), first.clone()).unwrap();
            until_playing(&mut runner, &mut card);
            card.run_blocks(40);
            report(&mut runner);
            let mut level = 0.5;
            match way {
                Way::Anew => {
                    let mut again = a.clone();
                    again.session_version = 2;
                    runner.apply(&action(&again, 1, true), first).unwrap();
                    level = 0.125;
                }
                Way::LeaveFirst => {
                    sends.store(1, Ordering::Relaxed);
                    runner.set_wanted(vec![Some(1), None], BTreeSet::from([1]));
                    runner.apply(&Action::Leave { id: 1 }, None).unwrap();
                    runner.apply(&action(&b, 1, false), second).unwrap();
                }
                Way::JoinFirst => {
                    sends.store(1, Ordering::Relaxed);
                    runner.set_wanted(vec![Some(2), None], BTreeSet::from([1, 2]));
                    runner.apply(&action(&b, 2, false), second).unwrap();
                    runner.apply(&Action::Leave { id: 1 }, None).unwrap();
                }
            }
            let left = |r: &Runner| {
                r.leaving.len() + r.held.values().map(|h| h.replaced.len()).sum::<usize>()
            };
            assert_eq!(left(&runner), 0, "{way:?}: a session is left at the port");
            let from = card.out.len();
            for _ in 0..100 {
                card.run_blocks(1);
                runner.reports(net::local_now_ns());
            }
            let last = Card::channel(&card.out[card.out.len() - 20 * BLOCK * 2..], 0, 2);
            let heard = last[last.len() / 2];
            assert!(
                (heard - level).abs() < 0.01,
                "{way:?}: {heard}, not {level}"
            );
            let after = Card::channel(&card.out[from..], 0, 2);
            let blocks = after.as_chunks::<BLOCK>().0.iter();
            let silent = blocks.filter(|b| peak(*b) < 0.01).count() * BLOCK * 1_000 / RATE as usize;
            println!("measured, {way:?}: {silent} ms silent");
            assert!(silent < 400, "{way:?}: {silent} ms silent");
            runner.stop_all();
            sends.store(NOBODY, Ordering::Relaxed);
            let _ = sending.join();
        }
    }

    /// A unicast stream chosen in place of another at its address and port. Not announced yet, so not joined:
    /// the first plays on. Joined, and nothing comes: silence, which is said to be that, with nothing said to
    /// be still heard; and the first is heard again at once when it is chosen again.
    #[test]
    fn a_unicast_stream_that_never_comes_is_silence_and_the_one_before_can_be_had_again() {
        let of = |name: &str| StreamInfo {
            destination: Ipv4Addr::LOCALHOST,
            channels: 2,
            ..unsent(Ipv4Addr::LOCALHOST, name, 90, 5203)
        };
        let (a, b) = (of("anyway-route port held"), of("anyway-route port empty"));
        let action = |s: &StreamInfo, to: u32| {
            let mut j = join(s);
            if let Action::Join { id, from, .. } = &mut j {
                (*id, *from) = (to, [None; 2]);
            }
            j
        };
        let map = Some(vec![Some(0), None]);
        let sends = Arc::new(AtomicUsize::new(0));
        let sending = unicast_senders(5203, sends.clone());
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::LOCALHOST, opener(&sink));
        let mut card = Card::new(&sink, 2);
        runner.set_wanted(vec![Some(1), None], BTreeSet::new());
        runner.apply(&action(&a, 1), map.clone()).unwrap();
        until_playing(&mut runner, &mut card);
        let mut run = |runner: &mut Runner, blocks: usize| {
            let from = card.out.len();
            let mut last = None;
            for _ in 0..blocks {
                card.run_blocks(1);
                last = runner.reports(net::local_now_ns()).pop();
                runner.collect();
            }
            (Card::channel(&card.out[from..], 0, 2), last)
        };
        run(&mut runner, 40);
        // Another subscription is to play there, whose stream nobody announces.
        runner.set_wanted(vec![Some(2), None], BTreeSet::from([1]));
        runner.apply(&Action::Leave { id: 1 }, None).unwrap();
        let (heard, _) = run(&mut runner, 250);
        whole(&heard, "until the other is announced");
        assert_eq!(runner.still_heard(net::local_now_ns()).len(), 1);
        // It is announced, and the first one's device stops: nothing comes.
        sends.store(NOBODY, Ordering::Relaxed);
        let _ = sending.join();
        runner.apply(&action(&b, 2), map.clone()).unwrap();
        run(&mut runner, 20);
        let (heard, report) = run(&mut runner, 250);
        assert_eq!(peak(&heard), 0.0);
        let (id, report) = report.unwrap();
        assert!(id == 2 && report.joined && !report.playing, "{report:?}");
        assert_eq!(report.packet_age_ms, None);
        assert!(runner.still_heard(net::local_now_ns()).is_empty());
        // The first one is chosen again, and sends.
        let sends = Arc::new(AtomicUsize::new(0));
        let sending = unicast_senders(5203, sends.clone());
        runner.set_wanted(vec![Some(1), None], BTreeSet::from([2]));
        runner.apply(&Action::Leave { id: 2 }, None).unwrap();
        runner.apply(&action(&a, 1), map).unwrap();
        let (heard, _) = run(&mut runner, 100);
        let silent = heard.iter().take_while(|s| s.abs() < 0.01).count() / 48;
        println!("measured, chosen again: {silent} ms silent");
        assert!(silent < 400, "{silent} ms silent");
        assert!((heard[heard.len() - 1] - 0.125).abs() < 0.01);
        runner.stop_all();
        sends.store(NOBODY, Ordering::Relaxed);
        let _ = sending.join();
    }

    /// A pair of unicast paths, whose second could not be joined at first: the session on both finds the old
    /// one's socket on the first path. The old one plays on until the new one is there, but for 2 s at most.
    #[test]
    fn a_session_on_both_unicast_paths_gets_the_first_ones_port_after_a_while() {
        let of = |port| StreamInfo {
            destination: Ipv4Addr::LOCALHOST,
            ..unsent(Ipv4Addr::LOCALHOST, "anyway-route port of a pair", 90, port)
        };
        let (first, second) = (of(5197), of(5199));
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::LOCALHOST, opener(&sink));
        runner.second_retry_ns = (100_000_000, 400_000_000);
        let mut card = Card::new(&sink, 2);
        let mut action = join_both(&first, &second);
        if let Action::Join { from, .. } = &mut action {
            *from = [None; 2];
        }
        runner.set_wanted(vec![Some(1), None], BTreeSet::new());
        runner.apply(&action, Some(vec![Some(0), None])).unwrap();
        let sends = Arc::new(AtomicUsize::new(0));
        let sending = unicast_senders(5197, sends.clone());
        until_playing(&mut runner, &mut card);
        card.run_blocks(40);
        report(&mut runner);
        // It falls silent, as for a session whose packets another socket gets.
        sends.store(NOBODY, Ordering::Relaxed);
        let _ = sending.join();
        std::thread::sleep(Duration::from_millis(50));
        // As if the second had been refused until now.
        let held = runner.held.get_mut(&1).unwrap();
        let one = open_one(
            Ipv4Addr::LOCALHOST,
            &first,
            None,
            None,
            ReceiveOptions::default(),
        )
        .unwrap();
        held.replaced
            .push((held.session_number, held.session.replace(one).unwrap()));
        held.old_ports = vec![(first.destination, first.port)];
        held.session_number = next_number();
        held.started_ns = net::local_now_ns();
        let began = Instant::now();
        let mut lasted = Duration::ZERO;
        while began.elapsed() < Duration::from_millis(3_000) {
            card.run_blocks(1);
            report(&mut runner);
            if !runner.held[&1].replaced.is_empty() {
                lasted = began.elapsed();
            }
        }
        let right = Duration::from_millis(1_500)..Duration::from_millis(2_500);
        assert!(right.contains(&lasted), "{lasted:?}");
        runner.stop_all();
    }

    /// The resolver's rule 28 on real sockets: a sender on the two unicast paths of a stream falls silent,
    /// and another, from its own address and with a stream of its own, sends there: not played, neither
    /// by a session made anew, and it is told who that is. The first plays at once when it is back; once a
    /// person has said yes (the subscription is left, and joined), the other does.
    #[cfg(target_os = "linux")]
    #[test]
    fn another_sender_on_two_unicast_paths_is_told_and_not_played() {
        let Some(interface) = interface() else { return };
        let of = |port| StreamInfo {
            destination: Ipv4Addr::LOCALHOST,
            ..unsent(interface, "anyway-route pair stranger", 90, port)
        };
        let (first, second) = (of(5191), of(5193));
        // Per path: 0 nobody, else the last number of the address that sends.
        let sends = Arc::new([AtomicUsize::new(1), AtomicUsize::new(1)]);
        let stop = Arc::new(AtomicBool::new(false));
        let sending = {
            let (sends, stop) = (sends.clone(), stop.clone());
            std::thread::spawn(move || {
                let from =
                    [1, 2].map(|n| UdpSocket::bind((Ipv4Addr::new(127, 0, 0, n), 0)).unwrap());
                let (began, mut n) = (Instant::now(), 0u32);
                while !stop.load(Ordering::Relaxed) {
                    while u128::from(n) <= began.elapsed().as_millis() {
                        for (who, port) in sends.iter().zip([5191, 5193]) {
                            let who = who.load(Ordering::Relaxed);
                            if who == 0 {
                                continue;
                            }
                            let mut out = vec![0u8; 12 + 48 * 6];
                            anyway_stream::proto::rtp::RtpHeader {
                                marker: false,
                                payload_type: 97,
                                sequence: (n as u16).wrapping_add(1_000 * who as u16),
                                timestamp: n.wrapping_mul(48),
                                ssrc: 70 + who as u32,
                            }
                            .write(&mut out);
                            // The first is at an eighth of full scale, the second at a quarter.
                            for sample in out[12..].as_chunks_mut::<3>().0 {
                                *sample = [0x10 * who as u8, 0, 0];
                            }
                            let _ = from[who - 1].send_to(&out, (Ipv4Addr::LOCALHOST, port));
                        }
                        n += 1;
                    }
                    std::thread::sleep(Duration::from_micros(300));
                }
            })
        };
        let set = |a: usize, b: usize| {
            sends[0].store(a, Ordering::Relaxed);
            sends[1].store(b, Ordering::Relaxed);
        };
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let mut card = Card::new(&sink, 2);
        let map = Some(vec![Some(0), None]);
        let mut any = join_both(&first, &second);
        if let Action::Join { from, .. } = &mut any {
            *from = [None; 2];
        }
        runner.apply(&any, map.clone()).unwrap();
        until_playing(&mut runner, &mut card);
        let run = |runner: &mut Runner, card: &mut Card, blocks: usize| {
            let mut last = None;
            for _ in 0..blocks {
                card.run_blocks(1);
                last = Some(report(runner));
            }
            last.unwrap()
        };
        let is = |card: &Card, level: f32| {
            let last = Card::channel(&card.out[card.out.len() - 20 * BLOCK * 2..], 0, 2);
            last.iter().all(|s| (s - level).abs() < 0.01)
        };
        let other = Ipv4Addr::new(127, 0, 0, 2);
        run(&mut runner, &mut card, 60);
        assert!(is(&card, 0.125));
        // On one path: the stream plays on by the other, and it is told who is there.
        set(1, 2);
        let r = run(&mut runner, &mut card, 200);
        let paths = [PathState::Active, PathState::Another(other)];
        assert_eq!(r.second_path, SecondPath::Played { paths });
        assert_eq!(r.not_its_sender, None);
        assert!(is(&card, 0.125));
        // On both: silence, also after the subscription was joined again, twice.
        set(2, 2);
        for _ in 0..3 {
            let r = run(&mut runner, &mut card, 250);
            assert_eq!(r.not_its_sender, Some(other), "{r:?}");
            assert!(is(&card, 0.0));
            runner.apply(&any, map.clone()).unwrap();
        }
        set(1, 1);
        run(&mut runner, &mut card, 60);
        assert_eq!(run(&mut runner, &mut card, 20).not_its_sender, None);
        assert!(is(&card, 0.125));
        // A person says that the other is the right one.
        set(2, 2);
        run(&mut runner, &mut card, 250);
        runner.apply(&Action::Leave { id: 1 }, None).unwrap();
        runner.apply(&any, map).unwrap();
        let r = run(&mut runner, &mut card, 80);
        assert!(is(&card, 0.25), "{r:?}");
        assert_eq!(r.not_its_sender, None);
        stop.store(true, Ordering::Relaxed);
        sending.join().unwrap();
        runner.stop_all();
    }

    /// Two senders, a card with four outputs, and subscription 1 heard on the first three.
    struct Given {
        runner: Runner,
        card: Card,
        streams: [StreamInfo; 3],
        _senders: [Sender; 2],
    }

    impl Given {
        /// `at`: the last number of a group, and the two after it. The third is sent by nobody.
        fn new(at: u8) -> Option<Given> {
            let interface = interface()?;
            let port = 5000 + u16::from(at);
            let of = |n: u8| {
                let group = Ipv4Addr::new(239, 69, 251, at + n);
                Sender::start(interface, "anyway-route runner given", group, port)
            };
            let senders = [of(0), of(1)];
            let nobody = unsent(interface, "anyway-route runner nobody", at + 2, port);
            let streams = [senders[0].stream.clone(), senders[1].stream.clone(), nobody];
            let sink = TestSink::new(4, RATE);
            let mut given = Given {
                runner: Runner::new(interface, opener(&sink)),
                card: Card::new(&sink, 4),
                streams,
                _senders: senders,
            };
            given.wants([Some(1), Some(1), Some(1), None]);
            given.join(1, 0, [Some(0), Some(0), Some(0), None]);
            given.run(80);
            given.silent([false, false, false, true]);
            Some(given)
        }

        fn wants(&mut self, of: [Option<u32>; 4]) {
            self.runner.set_wanted(of.to_vec(), BTreeSet::new());
        }

        fn told(&self) -> Vec<StillHeard> {
            self.runner.still_heard(net::local_now_ns())
        }

        fn join(&mut self, id: u32, stream: usize, map: [Option<u16>; 4]) {
            let mut action = join(&self.streams[stream]);
            if let Action::Join { id: to, .. } = &mut action {
                *to = id;
            }
            self.runner.apply(&action, Some(map.to_vec())).unwrap();
        }

        fn refeed(&mut self, id: u32, map: [Option<u16>; 4]) {
            let action = Action::Refeed { id };
            self.runner.apply(&action, Some(map.to_vec())).unwrap();
        }

        fn leave(&mut self, id: u32) {
            self.runner.apply(&Action::Leave { id }, None).unwrap();
        }

        fn run(&mut self, blocks: usize) {
            for _ in 0..blocks {
                self.card.run_blocks(1);
                self.runner.reports(net::local_now_ns());
                self.runner.collect();
            }
        }

        /// Which outputs are silent in the next 100 ms; the others are whole.
        fn silent(&mut self, want: [bool; 4]) {
            let from = self.card.out.len();
            self.run(10);
            for (n, silent) in want.into_iter().enumerate() {
                let heard = Card::channel(&self.card.out[from..], n, 4);
                match silent {
                    true => assert_eq!(peak(&heard), 0.0, "output {}", n + 1),
                    false => whole(&heard, &format!("output {}", n + 1)),
                }
            }
        }

        fn never_silent(&self, output: usize, from: usize) {
            let heard = Card::channel(&self.card.out[from..], output, 4);
            let low = heard
                .as_chunks::<48>()
                .0
                .iter()
                .filter(|ms| peak(*ms) < 0.05);
            assert_eq!(low.count(), 0, "output {}", output + 1);
        }
    }

    /// An output given to a stream that never comes: what was heard there goes on, however long, also
    /// when its subscription plays nothing any more; switched off, it is silent at once.
    #[test]
    fn an_output_given_away_plays_on_until_its_successor_is_there() {
        let Some(mut g) = Given::new(150) else { return };
        let from = g.card.out.len();
        // Outputs 2 and 3 to a subscription that nobody sends to: joined, and not even that.
        g.wants([Some(1), Some(2), Some(2), None]);
        g.refeed(1, [Some(0), None, None, None]);
        g.run(100);
        g.join(2, 2, [None, Some(0), Some(0), None]);
        g.run(150);
        let told = g.told();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0].outputs, [1, 2]);
        assert_eq!(told[0].name, g.streams[0].name);
        // The first subscription goes as a whole, and its last output to the other.
        g.wants([Some(2), Some(2), Some(2), None]);
        g.leave(1);
        g.refeed(2, [Some(0), Some(0), Some(0), None]);
        g.run(150);
        (0..3).for_each(|n| g.never_silent(n, from));
        assert_eq!(g.runner.reports(net::local_now_ns()).len(), 1);
        // One switched off: silent at once, and the others go on.
        g.wants([Some(2), None, Some(2), None]);
        g.refeed(2, [Some(0), None, Some(0), None]);
        g.run(4);
        g.silent([false, true, false, true]);
        g.run(100);
        // The successor comes for one of them, in another subscription.
        g.wants([Some(2), None, Some(3), None]);
        g.refeed(2, [Some(0), None, None, None]);
        g.join(3, 1, [None, None, Some(1), None]);
        g.run(60);
        g.silent([false, true, false, true]);
        let told = g.told();
        assert_eq!(
            told.iter().map(|t| t.outputs.clone()).collect::<Vec<_>>(),
            [vec![0]]
        );
        // Nobody is to play the last.
        g.wants([None, None, Some(3), None]);
        g.leave(2);
        g.run(4);
        g.silent([true, true, false, true]);
        assert!(g.runner.leaving.is_empty() && g.told().is_empty());
        (0..1).for_each(|_| assert_eq!(g.card.sink.feeds(), 1));
        g.never_silent(2, from);
        g.runner.stop_all();
    }

    /// Given away and back, at any moment, whether the successor was there or not: never silent, and what
    /// was chosen last plays.
    #[test]
    fn an_output_given_away_and_back_is_never_silent() {
        let Some(mut g) = Given::new(153) else { return };
        let from = g.card.out.len();
        for (n, stream) in [(0, 2), (1, 1), (2, 1), (5, 1), (20, 1), (40, 1), (40, 2)] {
            g.wants([Some(1), Some(1), Some(2), None]);
            g.refeed(1, [Some(0), Some(0), None, None]);
            g.join(2, stream, [None, None, Some(0), None]);
            g.run(n);
            g.wants([Some(1), Some(1), Some(1), None]);
            g.leave(2);
            g.refeed(1, [Some(0), Some(0), Some(0), None]);
            g.run(40);
            assert_eq!(g.card.sink.feeds(), 1, "{n} {stream}");
            assert!(g.runner.leaving.is_empty() && g.told().is_empty());
        }
        (0..3).for_each(|n| g.never_silent(n, from));
        g.runner.stop_all();
    }

    /// Left while its outputs are still its own (another device has its address, say): silent at once,
    /// also where it was still heard on an output given away.
    #[test]
    fn a_stream_left_for_who_sends_it_is_silent_at_once() {
        let Some(mut g) = Given::new(156) else { return };
        g.wants([Some(1), Some(2), Some(1), None]);
        g.refeed(1, [Some(0), None, Some(0), None]);
        g.run(30);
        g.silent([false, false, false, true]);
        g.leave(1);
        g.run(4);
        g.silent([true; 4]);
        assert!(g.runner.leaving.is_empty());
        // Given another stream by a person, it goes on until that is there.
        g.wants([Some(1), None, None, None]);
        g.join(1, 0, [Some(0), None, None, None]);
        g.run(60);
        let from = g.card.out.len();
        let wanted = vec![Some(1), None, None, None];
        g.runner.set_wanted(wanted, BTreeSet::from([1]));
        g.leave(1);
        g.run(30);
        g.join(1, 1, [Some(1), None, None, None]);
        g.run(60);
        g.never_silent(0, from);
        assert_eq!(g.card.sink.feeds(), 1);
        g.runner.stop_all();
    }

    #[test]
    fn a_second_path_that_cannot_be_taken_plays_the_first_alone_and_says_why() {
        let Some(interface) = interface() else { return };
        let mut sender = Sender::start(
            interface,
            "anyway-route runner unlike paths",
            Ipv4Addr::new(239, 69, 251, 43),
            5143,
        );
        // A second path of another channel count cannot be one stream with the first.
        let second = StreamInfo {
            destination: Ipv4Addr::new(239, 69, 251, 44),
            channels: 4,
            ..sender.stream.clone()
        };
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        runner
            .apply(
                &join_both(&sender.stream, &second),
                Some(vec![Some(0), None]),
            )
            .unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        let now = report(&mut runner);
        match &now.second_path {
            SecondPath::NotPlayed(why) => assert!(why.contains("channels"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(now.failed, None);
        assert_eq!(runner.held[&1].session.as_ref().unwrap().leg_count(), 1);
        // A join with no second path reports none.
        runner
            .apply(&join(&sender.stream), Some(vec![Some(0), None]))
            .unwrap();
        assert_eq!(report(&mut runner).second_path, SecondPath::None);
        runner.stop_all();
        sender.stop();
    }

    #[test]
    fn a_join_for_a_subscription_gone_from_the_patch_leaves_nothing() {
        let Some(interface) = interface() else { return };
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let stream = unsent(interface, "anyway-route runner gone", 10, 5120);
        runner
            .apply(&join(&stream), Some(vec![Some(0), None]))
            .unwrap();
        assert_eq!(runner.apply(&join(&stream), None), Ok(()));
        assert!(runner.reports(net::local_now_ns()).is_empty());
    }

    #[test]
    fn an_abandoned_action_leaves_a_state_the_resolver_can_mend() {
        let Some(interface) = interface() else { return };
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let stream = unsent(interface, "anyway-route runner abandoned", 11, 5121);
        // A Join that faulted is a failed join: reported, so rule 11 joins it again.
        runner.abandon(&join(&stream), "a fault".to_string());
        let shown = report(&mut runner);
        assert_eq!(shown.failed.as_deref(), Some("a fault"));
        // A Leave that faulted still leaves.
        runner
            .apply(&join(&stream), Some(vec![Some(0), None]))
            .unwrap();
        runner.abandon(&Action::Leave { id: 1 }, "a fault".to_string());
        assert!(runner.reports(net::local_now_ns()).is_empty());
        // A Refeed that faulted ends the session as failed.
        runner
            .apply(&join(&stream), Some(vec![Some(0), None]))
            .unwrap();
        runner.abandon(&Action::Refeed { id: 1 }, "a fault".to_string());
        let shown = report(&mut runner);
        assert_eq!(shown.failed.as_deref(), Some("a fault"));
        assert!(!shown.joined);
    }

    /// A stream that names PTP in a domain no clock on a test network serves.
    fn ptp_named(interface: Ipv4Addr) -> StreamInfo {
        StreamInfo {
            ref_clock: RefClock::Ptp {
                grandmaster: ClockIdentity([0x02, 0, 0, 0xff, 0xfe, 0, 0, 0x01]),
                domain: 123,
            },
            ..unsent(interface, "anyway-route runner ptp note", 12, 5122)
        }
    }

    #[test]
    fn a_held_join_says_the_outputs_the_device_lacks_when_it_starts() {
        let Some(interface) = interface() else { return };
        let _real = REAL_CLOCKS.read().unwrap_or_else(|e| e.into_inner());
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let wait = Action::Join {
            id: 1,
            stream: ptp_named(interface),
            second: None,
            wait_for_ptp_ms: 300,
            stream_clock: false,
            listen: false,
            watch: false,
            from: known(),
            over_running: false,
        };
        if let Err(e) = runner.apply(&wait, Some(vec![Some(0), None, Some(0)])) {
            eprintln!("{e}: skipped");
            runner.stop_all();
            return;
        }
        assert!(!report(&mut runner).joined, "not held");
        assert!(runner.take_notes().is_empty(), "said before it started");
        let began = Instant::now();
        while !report(&mut runner).joined {
            assert!(began.elapsed() < DEADLINE, "never started");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            runner.take_notes(),
            vec![(1, "output 3 is not on this device, which has 2".to_string())]
        );
        assert!(runner.take_notes().is_empty(), "said twice");
        runner.stop_all();
    }

    #[test]
    fn a_feed_on_a_smaller_new_sink_says_the_outputs_it_lacks() {
        let Some(interface) = interface() else { return };
        let first = TestSink::new(4, RATE);
        let second = TestSink::new(2, RATE);
        let calls = Arc::new(AtomicUsize::new(0));
        let opener: SinkOpener = {
            let (first, second, calls) = (first.clone(), second.clone(), calls.clone());
            Box::new(move || match calls.fetch_add(1, Ordering::Relaxed) {
                0 => Ok(Box::new(first.clone()) as Box<dyn Sink>),
                _ => Ok(Box::new(second.clone()) as Box<dyn Sink>),
            })
        };
        let mut runner = Runner::new(interface, opener);
        let stream = unsent(interface, "anyway-route runner smaller", 13, 5123);
        runner
            .apply(&join(&stream), Some(vec![Some(0), None, None, Some(0)]))
            .unwrap();
        assert!(runner.take_notes().is_empty());
        first.fail("unplugged");
        // Replaced in the same check: the feed goes onto the new sink at the next report.
        assert!(!runner.check_device());
        assert_eq!(runner.outputs(), Some(2));
        let shown = report(&mut runner);
        assert!(shown.joined && shown.failed.is_none(), "{shown:?}");
        assert_eq!(
            runner.take_notes(),
            vec![(1, "output 4 is not on this device, which has 2".to_string())]
        );
        runner.stop_all();
    }

    #[test]
    fn a_failed_device_is_dropped_at_once_and_opened_again_when_asked() {
        let Some(interface) = interface() else { return };
        let first = TestSink::new(2, RATE);
        let second = TestSink::new(2, RATE);
        let calls = Arc::new(AtomicUsize::new(0));
        let opener: SinkOpener = {
            let (first, second, calls) = (first.clone(), second.clone(), calls.clone());
            Box::new(move || match calls.fetch_add(1, Ordering::Relaxed) {
                0 => Ok(Box::new(first.clone()) as Box<dyn Sink>),
                _ => Ok(Box::new(second.clone()) as Box<dyn Sink>),
            })
        };
        let mut runner = Runner::new(interface, opener);
        assert_eq!(runner.drop_failed(), None, "healthy");
        first.fail("unplugged");
        assert_eq!(runner.drop_failed().as_deref(), Some("unplugged"));
        assert!(!runner.device_present());
        assert_eq!(runner.drop_failed(), None, "said once");
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "not opened again by itself"
        );
        assert!(runner.open_if_missing());
        assert!(runner.device_present());
        assert!(!runner.open_if_missing(), "already open");
    }

    #[test]
    fn stopping_waits_for_the_fades_until_the_feeds_are_retired_and_no_longer() {
        let Some(interface) = interface() else { return };
        let mut sender = Sender::start(
            interface,
            "anyway-route runner fade",
            Ipv4Addr::new(239, 69, 251, 14),
            5124,
        );
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        runner
            .apply(&join(&sender.stream), Some(vec![Some(0), Some(1)]))
            .unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        // A card renders on: the fade ends and the feed is retired well within the cap.
        let rendering = Arc::new(AtomicBool::new(true));
        let thread = {
            let (rendering, mut card) = (rendering.clone(), Card::new(&sink, 2));
            std::thread::spawn(move || {
                while rendering.load(Ordering::Relaxed) {
                    card.run();
                }
            })
        };
        let began = Instant::now();
        runner.stop_all();
        let took = began.elapsed();
        rendering.store(false, Ordering::Relaxed);
        thread.join().unwrap();
        assert_eq!(sink.feeds(), 0, "stopped before the feed was retired");
        assert!(took < Duration::from_millis(250), "{took:?}");

        // Nothing renders: it gives up at the cap.
        let quiet = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&quiet));
        runner
            .apply(&join(&sender.stream), Some(vec![Some(0), Some(1)]))
            .unwrap();
        let began = Instant::now();
        while runner.reports(net::local_now_ns()).is_empty() || quiet.feeds() == 0 {
            assert!(began.elapsed() < DEADLINE, "no feed");
            std::thread::sleep(Duration::from_millis(5));
        }
        let began = Instant::now();
        runner.stop_all();
        let took = began.elapsed();
        assert!(
            took >= Duration::from_millis(250) && took < Duration::from_millis(400),
            "{took:?}"
        );
        sender.stop();
    }

    #[test]
    fn the_reach_is_the_resamplers_and_longer_for_a_stream_that_is_halved() {
        // At the device's rate nothing is halved: half the kernel's taps.
        assert_eq!(reach_frames(48_000, Some(48_000)), (TAPS / 2) as u32);
        // 96 kHz to 48 kHz is halved once and 192 kHz twice: each reads further ahead, in
        // stream frames, than the kernel alone does.
        let once = reach_frames(96_000, Some(48_000));
        let twice = reach_frames(192_000, Some(48_000));
        assert!(once >= 2 * (TAPS / 2) as u32, "{once}");
        assert!(twice > once, "{twice} {once}");
        assert_eq!(
            once,
            Playout::new(2, 96_000, 48_000).reach_ahead(),
            "the same as the player's own"
        );
        // No sink, no device rate: the kernel's half.
        assert_eq!(reach_frames(96_000, None), (TAPS / 2) as u32);
    }

    #[test]
    fn the_reach_is_made_once_per_device_rate_and_kept() {
        let mut stream = unsent(Ipv4Addr::LOCALHOST, "anyway-route reach", 17, 5127);
        stream.sample_rate = 96_000;
        let mut held = Held::new(&stream, Vec::new(), None, false);
        assert_eq!(held.plays[&0].reach, None);
        let first = held.reach_frames(0, Some(48_000));
        let own = Playout::new(2, 96_000, 48_000).reach_ahead();
        assert_eq!(first, own);
        assert_eq!(held.plays[&0].reach, Some((48_000, own)), "kept");
        // Asked again: the kept value, even if the field is made to say another (not made anew).
        held.play(0).reach = Some((48_000, 7));
        assert_eq!(held.reach_frames(0, Some(48_000)), 7);
        // A new device rate is made anew and kept.
        assert_eq!(
            held.reach_frames(0, Some(96_000)),
            Playout::new(2, 96_000, 96_000).reach_ahead()
        );
        assert_eq!(held.plays[&0].reach.map(|r| r.0), Some(96_000));
    }

    #[test]
    fn each_report_comes_with_the_counts_of_its_session_and_feed() {
        let Some(interface) = interface() else { return };
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let stream = unsent(interface, "anyway-route runner counts", 16, 5126);
        runner
            .apply(&join(&stream), Some(vec![Some(0), None]))
            .unwrap();
        assert!(runner.take_samples().is_empty(), "before any report");
        report(&mut runner);
        let first = runner.take_samples();
        assert_eq!(first.len(), 1);
        let (id, sample) = &first[0];
        assert_eq!(*id, 1);
        assert!(sample.session > 0 && sample.feed > 0, "{sample:?}");
        assert_eq!((sample.packets, sample.lost), (0, 0));
        assert_eq!((sample.rate, sample.packet_frames), (RATE, 48));
        // The resampler's reach: half of anyway-stream's taps (a stream at the device's rate is
        // not halved).
        assert_eq!(sample.reach_frames, (TAPS / 2) as u32);
        assert!(runner.take_samples().is_empty(), "taken twice");
        // Joined again: a new session and feed, which count from zero.
        runner
            .apply(&join(&stream), Some(vec![Some(0), None]))
            .unwrap();
        report(&mut runner);
        let again = runner.take_samples();
        assert_ne!(again[0].1.session, sample.session);
        assert_ne!(again[0].1.feed, sample.feed);
        runner.stop_all();
    }

    #[test]
    fn the_last_counts_on_the_way_down_add_no_feed() {
        let Some(interface) = interface() else { return };
        let sink = TestSink::new(2, RATE);
        let busy = Arc::new(AtomicUsize::new(1));
        let opener: SinkOpener = {
            let (sink, busy) = (sink.clone(), busy.clone());
            Box::new(move || {
                Ok(Box::new(BusySink {
                    sink: sink.clone(),
                    busy: busy.clone(),
                }) as Box<dyn Sink>)
            })
        };
        let mut runner = Runner::new(interface, opener);
        let stream = unsent(interface, "anyway-route runner way down", 17, 5127);
        runner
            .apply(&join(&stream), Some(vec![Some(0), None]))
            .unwrap();
        // The sink was busy: a report would add the feed now; the last counts must not.
        let counted = runner.samples();
        assert_eq!(counted.len(), 1);
        assert_eq!(counted[0].1.feed, 0);
        assert_eq!(sink.feeds(), 0, "a feed was added on the way down");
        report(&mut runner);
        assert_eq!(sink.feeds(), 1);
        runner.stop_all();
    }

    #[test]
    #[cfg(feature = "ptp")]
    fn the_last_counts_on_the_way_down_start_no_held_join() {
        let Some(interface) = interface() else { return };
        let _real = REAL_CLOCKS.read().unwrap_or_else(|e| e.into_inner());
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let wait = Action::Join {
            id: 1,
            stream: ptp_named(interface),
            second: None,
            wait_for_ptp_ms: 50,
            stream_clock: false,
            listen: false,
            watch: false,
            from: known(),
            over_running: false,
        };
        if let Err(e) = runner.apply(&wait, Some(vec![Some(0), None])) {
            eprintln!("{e}: skipped");
            runner.stop_all();
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
        // Its wait is over, but only reports start it: these counts are read only.
        let counted = runner.samples();
        assert_eq!(counted.len(), 1);
        assert_eq!(counted[0].1.session, 0, "a session was started");
        assert!(runner.held[&1].session.is_none());
        runner.stop_all();
    }

    #[test]
    #[cfg(feature = "ptp")]
    fn a_report_says_why_a_session_is_on_the_streams_clock() {
        let Some(interface) = interface() else { return };
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        // Asked for: not for want of a lock.
        let stream = unsent(interface, "anyway-route runner why", 15, 5125);
        runner
            .apply(&join(&stream), Some(vec![Some(0), None]))
            .unwrap();
        let shown = report(&mut runner);
        assert_eq!(shown.ptp, Some(false));
        assert_eq!(shown.stream_clock_why, Some(StreamClockWhy::Other));
        assert!(!shown.ptp_usable);
        runner.stop_all();
    }

    /// The PTP clocks asked for: domain, and whether it may serve.
    pub(crate) type Asked = Arc<std::sync::Mutex<Vec<(u8, Serve)>>>;

    /// A PtpStart that starts nothing: it records what it was asked for and fails, so that no
    /// clock is started at all, on any port.
    #[cfg(feature = "ptp")]
    pub(crate) fn recording_ptp(asked: Asked) -> PtpStart {
        Box::new(move |_, config| {
            asked.lock().unwrap().push((config.domain, config.serve));
            Err(std::io::Error::other("no clock in this test"))
        })
    }

    /// A PtpStart that starts nothing and keeps the whole config it was asked for.
    #[cfg(feature = "ptp")]
    fn keeping_ptp(asked: Arc<std::sync::Mutex<Vec<PtpConfig>>>) -> PtpStart {
        Box::new(move |_, config| {
            asked.lock().unwrap().push(config);
            Err(std::io::Error::other("no clock in this test"))
        })
    }

    // F66: the opt-in step guard reaches every clock started; off by default.
    #[test]
    #[cfg(feature = "ptp")]
    fn the_step_guard_is_off_by_default_and_given_to_every_clock_started() {
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(keeping_ptp(asked.clone()));
        assert!(runner.ptp_service(110).is_err());
        runner.set_ptp_max_step(Some(50_000_000));
        runner.keep_serving(Some(111));
        assert!(runner.ptp_service(111).is_err());
        assert!(runner.ptp_service(112).is_err());
        let asked = asked.lock().unwrap();
        assert_eq!(asked[0].max_step_ns, None, "off by default");
        assert_eq!(asked[1].max_step_ns, Some(50_000_000), "a serving clock");
        assert_eq!(asked[2].max_step_ns, Some(50_000_000), "a following one");
    }

    #[test]
    #[cfg(feature = "ptp")]
    fn the_clock_that_serves_by_default_serves_by_its_true_quality() {
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(keeping_ptp(asked.clone()));
        runner.keep_serving(Some(0));
        assert!(runner.ptp_service(0).is_err());
        let config = asked.lock().unwrap()[0];
        // Automatic: by its true quality at a computer's priority1 (F19), on a wired link.
        assert_eq!(config.serve, Serve::ByQuality);
        assert_eq!(config.domain, 0);
        // No identity of its own (one unique to the run), and no time of its own.
        assert!(config.identity.is_none() && config.own_time.is_none());
        // What Anyway Stream runs for ByQuality is ClockConfig::by_quality: priority1 250,
        // behind a Dante unit's 249 and the default 128, ahead of a clock of last resort.
        let by_quality = anyway_stream::ordinary_clock::ClockConfig::by_quality(
            0,
            anyway_stream::proto::ptp::PortIdentity {
                clock: ClockIdentity([0; 8]),
                port: 1,
            },
            false,
        );
        assert_eq!((by_quality.priority1, by_quality.priority2), (250, 128));
        assert_eq!(
            anyway_stream::ordinary_clock::COMPUTER_PRIORITY1,
            anyway_route_core::control::host::ENGINE_PRIORITY1
        );
    }

    #[test]
    fn a_pinned_clock_serves_by_preference_at_its_roles_priority1() {
        assert_eq!(ptp_config(4, None).serve, Serve::Never);
        assert_eq!(ptp_config(4, Some(ClockPin::Auto)).serve, Serve::ByQuality);
        assert_eq!(
            ptp_config(4, Some(ClockPin::Primary)).serve,
            Serve::Prefer { priority1: 1 }
        );
        assert_eq!(
            ptp_config(4, Some(ClockPin::Backup)).serve,
            Serve::Prefer { priority1: 2 }
        );
        assert_eq!(ptp_config(4, Some(ClockPin::Backup)).domain, 4);
    }

    /// Where a running clock's role cannot be changed (no setter), each role is started as its
    /// config; with this build's setter every pinned clock starts automatic.
    #[test]
    #[cfg(feature = "ptp")]
    fn each_clock_role_is_asked_for_as_its_config() {
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(recording_ptp(asked.clone()));
        runner.set_clock_pin(ClockPin::Primary);
        runner.keep_serving(Some(0));
        assert!(runner.ptp_service(0).is_err());
        assert_eq!(*asked.lock().unwrap(), [(0, Serve::ByQuality)]);
        asked.lock().unwrap().clear();
        runner.set_priority1_with(None);
        runner.set_clock_pin(ClockPin::Primary);
        runner.keep_serving(Some(0));
        assert!(runner.ptp_service(0).is_err());
        runner.set_clock_pin(ClockPin::Backup);
        runner.keep_serving(Some(0));
        assert!(runner.ptp_service(0).is_err());
        assert_eq!(
            *asked.lock().unwrap(),
            [
                (0, Serve::Prefer { priority1: 1 }),
                (0, Serve::Prefer { priority1: 2 })
            ]
        );
        // With serving off, a pin changes nothing: it follows.
        runner.set_may_serve(false);
        runner.keep_serving(Some(0));
        assert!(runner.ptp_service(0).is_err());
        assert_eq!(asked.lock().unwrap()[2], (0, Serve::Never));
        assert_eq!(runner.running_role(0), None);
    }

    /// Sends `stream` on PTP time `clock`, with its media clock offset, as a device does: a loud
    /// square wave, a packet each millisecond.
    #[cfg(all(feature = "ptp", target_os = "linux"))]
    fn send_on_ptp(
        stream: StreamInfo,
        clock: Arc<PtpService>,
        stop: Arc<AtomicBool>,
    ) -> JoinHandle<()> {
        std::thread::spawn(move || {
            let tx = net::open_sender(Ipv4Addr::LOCALHOST, 1, 0).unwrap();
            let media = anyway_stream::clock::MediaClock {
                sample_rate: RATE,
                offset: stream.media_clock_offset.unwrap(),
            };
            let now = || clock.clock().unwrap().ptp_ns(net::local_now_ns());
            let mut packet = media.frame(now()) / 48;
            let mut sequence = stream.session_version as u16;
            while !stop.load(Ordering::Relaxed) {
                while media.frame(now()) / 48 > packet {
                    let mut out = [0u8; 12 + 48 * 6];
                    anyway_stream::proto::rtp::RtpHeader {
                        marker: false,
                        payload_type: stream.payload_type,
                        sequence,
                        timestamp: media.timestamp(packet * 48),
                        ssrc: stream.session_version as u32,
                    }
                    .write(&mut out);
                    for (i, sample) in out[12..].as_chunks_mut::<3>().0.iter_mut().enumerate() {
                        let up = i / 2 % 48 < 24;
                        *sample = if up { [0x20, 0, 0] } else { [0xe0, 0, 0] };
                    }
                    tx.send_to(&out, (stream.destination, stream.port)).unwrap();
                    (packet, sequence) = (packet + 1, sequence.wrapping_add(1));
                }
                std::thread::sleep(Duration::from_micros(300));
            }
        })
    }

    /// A sender goes and is back within 2 s with another media clock offset, at the same address
    /// in the same format: its new description is played, not the old one's silence.
    #[test]
    #[cfg(all(feature = "ptp", target_os = "linux"))]
    fn a_sender_back_on_another_media_clock_offset_is_heard_again() {
        const AT: u16 = 42_210;
        let Some(interface) = interface() else { return };
        let network = anyway_stream::ptp_service::TestNetwork {
            group: Ipv4Addr::new(239, 255, 80, 77),
            event_port: AT,
            general_port: AT + 1,
            link: Some(anyway_stream::net::LinkKind::Wired),
        };
        let gm = PtpService::start_for_test(interface, PtpConfig::prefer(115, 1), network);
        let gm = Arc::new(gm.expect("the grandmaster starts"));
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(loopback_ptp_on(asked, AT));
        runner.set_domain(115);
        runner.set_may_serve(false);
        let follower = runner.ptp_service(115).expect("a loopback clock starts");
        let began = Instant::now();
        while gm.clock().is_none() || !follower.status().locked() {
            assert!(began.elapsed() < Duration::from_secs(90), "never locked");
            std::thread::sleep(Duration::from_millis(50));
        }
        let group = Ipv4Addr::new(239, 69, 251, 185);
        let of = |version: u64, offset: u32| StreamInfo {
            session_version: version,
            media_clock_offset: Some(offset),
            destination: group,
            ref_clock: RefClock::Ptp {
                grandmaster: gm.status().identity,
                domain: 115,
            },
            ..unsent(interface, "anyway-route runner offset", 185, 5285)
        };
        let first = of(1, 0);
        let subscription = Subscription {
            id: 1,
            label: String::new(),
            name: first.name.clone(),
            identity: None,
            follow: None,
            enabled: true,
            last_ptp: true,
            redundant_set: 0,
            delay_us: None,
            map: vec![MapEntry {
                output: 1,
                channel: 1,
            }],
            paths: vec![PathEntry {
                endpoint: 1,
                sdp: Some(first.to_sdp()),
            }],
        };
        let (resolver, acts) = Resolver::new(&[subscription], true, 0);
        let mut it = Ruled {
            runner,
            resolver,
            began: Instant::now(),
            joins: 0,
        };
        it.apply(acts);
        let mut card = Card::new(&sink, 2);
        for (version, offset) in [(1, 0), (2, 900_000_000), (3, 1_000)] {
            let stream = of(version, offset);
            let stop = Arc::new(AtomicBool::new(false));
            let sending = send_on_ptp(stream.clone(), gm.clone(), stop.clone());
            // Until its new description comes, it is not said to be received.
            let began = Instant::now();
            while version > 1 && began.elapsed() < Duration::from_secs(5) {
                it.report();
                assert!(peak(card.run_blocks(1)) < 0.1);
                let state = it.resolver.state(1).unwrap();
                let long = began.elapsed() > Duration::from_secs(4);
                assert!(
                    !long || state.fine == anyway_route_core::resolve::Fine::FormatMismatch,
                    "{state:?}"
                );
            }
            it.announce(&stream, None, "sap 127.0.0.1 75");
            let (began, mut loud) = (Instant::now(), 0);
            while loud < 50 {
                assert!(
                    began.elapsed() < Duration::from_secs(8),
                    "offset {offset}: silent, {:?}",
                    it.resolver.state(1)
                );
                it.report();
                loud = match peak(card.run_blocks(1)) > 0.1 {
                    true => loud + 1,
                    false => 0,
                };
            }
            assert_eq!(it.report().ptp, Some(true), "timed by PTP");
            stop.store(true, Ordering::Relaxed);
            sending.join().unwrap();
            // Away for less than it takes to be missing.
            for _ in 0..150 {
                it.report();
                card.run_blocks(1);
            }
        }
        it.runner.stop_all();
    }

    /// A PtpStart that starts real clocks on loopback only (own group and high ports, time to
    /// live 0: nothing leaves this machine), recording the priority1 each serves at.
    #[cfg(feature = "ptp")]
    fn loopback_ptp(asked: Arc<std::sync::Mutex<Vec<Serve>>>) -> PtpStart {
        loopback_ptp_on(asked, 42_170)
    }

    /// As loopback_ptp, on `port` and the next (each test its own, as tests run at once).
    #[cfg(feature = "ptp")]
    pub(crate) fn loopback_ptp_on(asked: Arc<std::sync::Mutex<Vec<Serve>>>, port: u16) -> PtpStart {
        Box::new(move |_, config| {
            asked.lock().unwrap().push(config.serve);
            let network = anyway_stream::ptp_service::TestNetwork {
                group: Ipv4Addr::new(239, 255, 80, 77),
                event_port: port,
                general_port: port + 1,
                link: Some(anyway_stream::net::LinkKind::Wired),
            };
            PtpService::start_for_test(Ipv4Addr::LOCALHOST, config, network)
        })
    }

    #[test]
    fn a_role_that_raises_a_clock_waits_for_it_to_serve_or_lock_and_one_that_lowers_it_does_not() {
        use anyway_stream::ordinary_clock::Role::{Follower, Leader, Listening};
        // Raised (automatic to pinned, backup to primary): only serving, or following locked.
        for (now, target) in [(250, 1), (250, 2), (2, 1)] {
            assert!(!may_take_role(now, target, Listening, false));
            assert!(!may_take_role(now, target, Follower, false));
            assert!(may_take_role(now, target, Follower, true));
            assert!(may_take_role(now, target, Leader, false));
        }
        // Lowered (unpinned, primary to backup) or the same: at once, whatever it does.
        for (now, target) in [(1, 250), (2, 250), (1, 2), (250, 250)] {
            for role in [Listening, Follower, Leader] {
                assert!(may_take_role(now, target, role, false));
            }
        }
    }

    /// A clock unsure of the time it follows has a time to give, but does not take the lead with it.
    #[test]
    fn only_a_locked_clock_takes_the_lead() {
        assert!(locked_to_lead(LockState::Locked));
        for state in [LockState::NoLeader, LockState::Locking, LockState::Unsure] {
            assert!(!locked_to_lead(state), "{state:?}");
        }
        assert!(
            LockState::Unsure.has_time(),
            "Unsure has a time, and still waits"
        );
    }

    /// A setter that records each priority1 asked for, answering `answer`.
    fn recording_setter(
        set: Arc<std::sync::Mutex<Vec<u8>>>,
        answer: Arc<std::sync::Mutex<Result<(), String>>>,
    ) -> SetPriority1 {
        Box::new(move |_, p| {
            set.lock().unwrap().push(p);
            answer.lock().unwrap().clone()
        })
    }

    #[test]
    #[cfg(feature = "ptp")]
    fn this_build_changes_a_running_clocks_role_and_starts_it_automatic() {
        // The seam (F45): Anyway Stream 0.1.0-beta.5 changes a running clock's priority1.
        assert!(stream_set_priority1().is_some());
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        runner.set_clock_pin(ClockPin::Primary);
        runner.keep_serving(Some(0));
        assert_eq!(runner.start_role(0), Some(ClockPin::Auto));
        assert_eq!(runner.take_roles(), None);
    }

    /// The seam as this build has it, on two real clocks on the loopback: the backup serving at
    /// priority1 2, and the engine's, pinned primary. The engine's starts automatic (250), follows
    /// the backup until locked, then announces 1 and takes the lead carrying the backup's time,
    /// with the same identity throughout (Stream #111: it is never started again). Unpinned, it
    /// announces 250 again at once and the backup leads again.
    #[test]
    #[cfg(feature = "ptp")]
    fn a_pinned_clock_takes_the_lead_once_locked_with_streams_own_setter() {
        let network = anyway_stream::ptp_service::TestNetwork {
            group: Ipv4Addr::new(239, 255, 80, 77),
            event_port: 42_186,
            general_port: 42_187,
            link: Some(anyway_stream::net::LinkKind::Wired),
        };
        let backup =
            PtpService::start_for_test(Ipv4Addr::LOCALHOST, PtpConfig::prefer(0, 2), network)
                .expect("the backup starts");
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(60);
            while !done() {
                assert!(std::time::Instant::now() < deadline, "{what}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        wait("the backup never served", &|| {
            backup.status().role == Role::Leader
        });
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(loopback_ptp_on(asked.clone(), 42_186));
        runner.set_clock_pin(ClockPin::Primary);
        runner.keep_serving(Some(0));
        let primary = runner.ptp_service(0).expect("a loopback clock starts");
        assert_eq!(*asked.lock().unwrap(), [Serve::ByQuality]);
        assert_eq!(primary.advertised().map(|a| a.priority1), Some(250));
        let identity = primary.status().identity;
        // Polled as the engine does: pinned only once locked to the backup. The status is read
        // after each pass, so a clock that locks during a pass is seen pinned and locked.
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            assert_eq!(runner.take_roles(), None, "Stream took the role");
            let status = primary.status();
            if runner.running_role(0) == Some(ClockPin::Primary) {
                assert!(status.follower.state.has_time(), "pinned unlocked");
                break;
            }
            assert_ne!(status.role, Role::Leader, "it served before it was pinned");
            assert_eq!(primary.advertised().map(|a| a.priority1), Some(250));
            assert!(std::time::Instant::now() < deadline, "it never locked");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(runner.running_role(0), Some(ClockPin::Primary));
        assert_eq!(primary.advertised().map(|a| a.priority1), Some(1));
        wait("the pinned primary never took the lead", &|| {
            primary.status().role == Role::Leader && backup.status().role == Role::Follower
        });
        assert_eq!(
            primary.status().identity,
            identity,
            "the same clock throughout"
        );
        // Unpinned: at once, and the backup leads again.
        runner.set_clock_pin(ClockPin::Auto);
        runner.keep_serving(Some(0));
        assert_eq!(runner.take_roles(), None);
        assert_eq!(primary.advertised().map(|a| a.priority1), Some(250));
        wait("the backup never led again", &|| {
            backup.status().role == Role::Leader
        });
        assert_eq!(asked.lock().unwrap().len(), 1, "never started again");
    }

    /// F66 on every clock (Route #122 review): the step guard is on each clock the runner
    /// starts, not only the engine's own domain's, and each running clock's held step is read.
    /// A stream on domain 111 follows a grandmaster that then steps its time by 200 ms (started
    /// again with the same identity, 200 ms on): held on domain 111, read there. Real clocks on
    /// the loopback only, domain 111 (never 0).
    #[test]
    #[cfg(feature = "ptp")]
    fn a_step_held_on_a_clock_of_another_domain_is_read() {
        use anyway_stream::clock::ClockModel;
        use anyway_stream::net::{local_now_ns, system_tai_ns};
        const PORT: u16 = 42_196;
        let network = anyway_stream::ptp_service::TestNetwork {
            group: Ipv4Addr::new(239, 255, 80, 77),
            event_port: PORT,
            general_port: PORT + 1,
            link: Some(anyway_stream::net::LinkKind::Wired),
        };
        let gm_id = ClockIdentity([0x02, 0, 0, 0xFF, 0xFE, 0, 0x01, 0x11]);
        // Read once for both: a system clock being corrected between two readings (seen on a
        // hosted Windows machine, by 7 and 16 ms) would add to the step or take from it.
        let (local, tai) = (local_now_ns(), system_tai_ns());
        let gm = |offset_ns: i64| {
            let mut config = PtpConfig::prefer(111, 1);
            config.identity = Some(gm_id);
            config.own_time = Some(ClockModel::fixed(local, tai + offset_ns));
            PtpService::start_for_test(Ipv4Addr::LOCALHOST, config, network)
                .expect("the grandmaster starts")
        };
        let wait = |what: &str, secs: u64, done: &mut dyn FnMut() -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(secs);
            while !done() {
                assert!(std::time::Instant::now() < deadline, "{what}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        let first = gm(0);
        wait("the grandmaster never served", 30, &mut || {
            first.status().role == Role::Leader
        });
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(loopback_ptp_on(asked.clone(), PORT));
        runner.set_domain(110);
        runner.set_may_serve(false);
        runner.set_ptp_max_step(Some(10_000_000));
        // A stream timed by domain 111, not the engine's 110.
        let follower = runner.ptp_service(111).expect("a loopback clock starts");
        wait("it never locked", 60, &mut || follower.status().locked());
        assert!(runner.steps_held().is_empty());
        // The grandmaster's time moves 200 ms on, its identity the same.
        drop(first);
        let _second = gm(200_000_000);
        wait("no step held on domain 111", 60, &mut || {
            !runner.steps_held().is_empty()
        });
        let held = runner.steps_held();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].0, 111);
        assert!((held[0].1 - 200_000_000).abs() < 5_000_000, "{held:?}");
        // An accept for another domain, or for a step far from the one held, is not given.
        assert!(!runner.accept_step(110, held[0].1));
        assert!(!runner.accept_step(111, held[0].1 + 50_000_000));
        assert!(!runner.steps_held().is_empty());
        // What the engine makes of it: alert 21 naming domain 111.
        let dir = std::env::temp_dir().join(format!("route-held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut core = anyway_route_core::core::Core::open(
            anyway_route_core::store::Store::at(dir.join("patch.toml")),
            None,
            "Anyway Route test",
            None,
            (1..=2).map(|n| format!("Out {n}")).collect(),
            true,
            0,
            1_000,
        );
        core.set_steps_held(1_700_000_000_000, &held);
        let alert = core
            .health()
            .alerts()
            .iter()
            .find(|a| a.kind == anyway_route_core::health::AlertKind::StepHeld)
            .expect("alert 21")
            .clone();
        assert!(alert.text.contains("domain 111"), "{}", alert.text);
        // Accepted over AES70 (the core keeps the accept for the engine), given to the clock:
        // it follows the leader's time again, and holds nothing.
        assert_eq!(core.accept_step(1_700_000_001_000, held[0].1), Ok(true));
        let accepts = core.step_accepts().to_vec();
        assert_eq!(accepts, [(111, held[0].1)]);
        assert!(runner.accept_step(accepts[0].0, accepts[0].1));
        wait(
            "the step stayed held after it was accepted",
            30,
            &mut || runner.steps_held().is_empty(),
        );
        wait("it never locked again", 60, &mut || {
            follower.status().locked()
        });
        core.set_steps_held(1_700_000_002_000, &runner.steps_held());
        assert!(core.step_accepts().is_empty());
        assert!(core
            .health()
            .alerts()
            .iter()
            .all(|a| a.kind != anyway_route_core::health::AlertKind::StepHeld));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // F61: the trusted-leader list reaches every clock started, and every clock running.
    #[test]
    #[cfg(feature = "ptp")]
    fn ptp_by_address_is_for_the_engines_domain_alone_and_a_follower_by_address_never_serves() {
        use anyway_stream::ptp_unicast::UnicastTable;
        let Some(interface) = interface() else { return };
        let sink = TestSink::new(2, RATE);
        for follows in [false, true] {
            let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
            let mut runner = Runner::new(interface, opener(&sink));
            runner.set_ptp_start(keeping_ptp(asked.clone()));
            runner.set_domain(7);
            let mut by_address = UnicastConfig::default();
            if follows {
                let at = [Ipv4Addr::new(192, 0, 2, 7).into()];
                by_address.leaders = UnicastTable::new(&at).unwrap();
            } else {
                by_address.serve = true;
            }
            runner.set_ptp_unicast(by_address);
            runner.set_clock_pin(ClockPin::Primary);
            runner.keep_serving(Some(7));
            let (_, other) = (runner.ptp_service(7), runner.ptp_service(8));
            let asked = asked.lock().unwrap();
            assert_eq!(asked[0].unicast, by_address);
            assert_eq!(asked[0].serve == Serve::Never, follows);
            if follows {
                // The other domain's clock could not have the ports beside it.
                assert_eq!(asked.len(), 1);
                let why = other.err().unwrap();
                assert!(why.contains("the clock of domain 7 alone"), "{why}");
            } else {
                assert_eq!(asked.len(), 2);
                assert_eq!(asked[1].unicast, UnicastConfig::default());
            }
        }
    }

    /// With the real clocks, on UDP 319 and 320 of loopback, so only where the process may bind those
    /// (as root in a network namespace). Serving by address starts whatever else runs: a clock that only
    /// follows, one that leads, that one told to follow only and back, and beside another domain's.
    #[test]
    #[cfg(all(feature = "ptp", target_os = "linux"))]
    fn a_clock_that_serves_by_address_starts_in_every_role_and_beside_another_domain() {
        let Some(interface) = interface() else { return };
        let _alone = REAL_CLOCKS.write().unwrap_or_else(|e| e.into_inner());
        let mut by_address = UnicastConfig::default();
        by_address.serve = true;
        let asked = Arc::new(AtomicBool::new(false));
        let new = || {
            let began = Instant::now();
            while !ptp_ports_held().is_empty() {
                assert!(began.elapsed() < DEADLINE, "another test's clock is open");
                std::thread::sleep(Duration::from_millis(10));
            }
            let sink = TestSink::new(2, RATE);
            let mut runner = Runner::new(interface, opener(&sink));
            runner.set_domain(7);
            runner.set_ptp_unicast(by_address);
            let asked = asked.clone();
            runner.set_ptp_start(Box::new(move |interface, config| {
                asked.store(config.unicast.serve, Ordering::Relaxed);
                PtpService::start_with(interface, config)
            }));
            runner
        };
        if UdpSocket::bind((Ipv4Addr::LOCALHOST, 319)).is_err() {
            eprintln!("no right to UDP 319: skipped");
            return;
        }
        // Whether the clock of domain 7 starts, and to serve by address. The sockets of one that was just
        // let go of close a moment later.
        let serves = |r: &mut Runner| {
            let began = Instant::now();
            loop {
                match r.ptp_service(7) {
                    Ok(_) => return asked.load(Ordering::Relaxed),
                    Err(why) => assert!(began.elapsed() < DEADLINE, "{why}"),
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        let mut runner = new();
        runner.keep_serving(None);
        assert!(!serves(&mut runner), "it only follows");
        runner.keep_serving(Some(7));
        assert!(serves(&mut runner));
        runner.keep_serving(None);
        runner.restart_clock(7, "it is not to lead");
        assert!(!serves(&mut runner));
        assert_eq!(runner.take_ptp_note(), None);
        drop(runner);
        // Another domain's first: by multicast alone, and that is said.
        let mut runner = new();
        runner.keep_serving(Some(7));
        runner.ptp_service(8).unwrap();
        assert!(!serves(&mut runner));
        let said = runner.take_ptp_note().unwrap();
        assert!(said.contains("does not serve by address"), "{said}");
        drop(runner);
        // The other's second, and this one started again beside it.
        let mut runner = new();
        runner.keep_serving(Some(7));
        assert!(serves(&mut runner));
        runner.ptp_service(8).unwrap();
        runner.restart_clock(7, "a role change");
        assert!(!serves(&mut runner));
    }

    #[test]
    #[cfg(feature = "ptp")]
    fn the_trusted_leaders_are_off_by_default_and_given_to_every_clock_started() {
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(keeping_ptp(asked.clone()));
        assert!(runner.ptp_service(110).is_err());
        let a = ClockIdentity([0x00, 0x1D, 0xC1, 0xFF, 0xFE, 0x12, 0x34, 0x56]);
        assert_eq!(runner.set_trusted_leaders(Some(vec![a])), None);
        runner.keep_serving(Some(111));
        assert!(runner.ptp_service(111).is_err());
        assert!(runner.ptp_service(112).is_err());
        assert_eq!(runner.set_trusted_leaders(Some(Vec::new())), None);
        assert!(runner.ptp_service(113).is_err());
        assert_eq!(runner.set_trusted_leaders(None), None);
        assert!(runner.ptp_service(114).is_err());
        let asked = asked.lock().unwrap();
        assert!(asked[0].allowed_grandmasters.is_none(), "off by default");
        for i in [1, 2] {
            let list = asked[i].allowed_grandmasters.expect("on");
            assert_eq!(list.as_slice(), [a], "a serving clock and a following one");
        }
        let none = asked[3]
            .allowed_grandmasters
            .expect("on with no clock listed");
        assert!(none.as_slice().is_empty());
        assert!(asked[4].allowed_grandmasters.is_none(), "off again");
    }

    /// A running clock takes the list without starting again: a grandmaster the list does not
    /// name is refused and read as refused; named, it is followed, and nothing reads refused.
    #[test]
    #[cfg(feature = "ptp")]
    fn a_running_clock_refuses_a_leader_not_listed_and_follows_it_once_listed() {
        const AT: u16 = 42_194;
        let network = anyway_stream::ptp_service::TestNetwork {
            group: Ipv4Addr::new(239, 255, 80, 77),
            event_port: AT,
            general_port: AT + 1,
            link: Some(anyway_stream::net::LinkKind::Wired),
        };
        let gm_id = ClockIdentity([0x02, 0, 0, 0xFF, 0xFE, 0, 0x01, 0x13]);
        let other = ClockIdentity([0x02, 0, 0, 0xFF, 0xFE, 0, 0x01, 0x14]);
        let mut config = PtpConfig::prefer(113, 1);
        config.identity = Some(gm_id);
        let gm = PtpService::start_for_test(Ipv4Addr::LOCALHOST, config, network)
            .expect("the grandmaster starts");
        let wait = |what: &str, secs: u64, done: &mut dyn FnMut() -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(secs);
            while !done() {
                assert!(std::time::Instant::now() < deadline, "{what}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        wait("the grandmaster never served", 30, &mut || {
            gm.status().role == Role::Leader
        });
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(loopback_ptp_on(asked.clone(), AT));
        runner.set_domain(113);
        runner.set_may_serve(false);
        // On, naming another clock: the grandmaster heard is refused, and read as refused.
        assert_eq!(runner.set_trusted_leaders(Some(vec![other])), None);
        let follower = runner.ptp_service(113).expect("a loopback clock starts");
        assert!(runner.leaders_refused().is_empty());
        wait("the grandmaster was never read as refused", 60, &mut || {
            !runner.leaders_refused().is_empty()
        });
        // Named as the trusted-leader list writes a clock: upper-case hex bytes joined by "-".
        let named = anyway_route_core::guards::identity_text(&gm_id.0);
        assert_eq!(named.len(), 23);
        assert_eq!(runner.leaders_refused(), [named]);
        assert!(!follower.status().locked());
        // Listed, on the running clock: followed, and no longer refused.
        assert_eq!(runner.set_trusted_leaders(Some(vec![other, gm_id])), None);
        assert!(runner.leaders_refused().is_empty());
        wait("it never locked to the listed grandmaster", 60, &mut || {
            follower.status().locked()
        });
        assert_eq!(follower.status().grandmaster(), Some(gm_id));
        // Unlisted again: left at once.
        assert_eq!(runner.set_trusted_leaders(Some(Vec::new())), None);
        wait(
            "it kept following a clock no longer listed",
            30,
            &mut || !follower.status().locked() || follower.status().grandmaster() != Some(gm_id),
        );
    }

    /// A captured input sent by a Route engine and received by another, both timed by PTP: the
    /// receiver plays it at the offset it starts with. Stamped with its capture time it came
    /// 26 ms after its timestamp, past the 10 ms allowed for the network, and every receiver
    /// raised its offset with a gap.
    #[test]
    #[cfg(feature = "ptp")]
    fn a_captured_send_is_received_on_ptp_without_raising_the_offset() {
        const AT: u16 = 42_204;
        let Some(interface) = interface() else { return };
        let network = anyway_stream::ptp_service::TestNetwork {
            group: Ipv4Addr::new(239, 255, 80, 77),
            event_port: AT,
            general_port: AT + 1,
            link: Some(anyway_stream::net::LinkKind::Wired),
        };
        let gm = Arc::new(
            PtpService::start_for_test(interface, PtpConfig::prefer(115, 1), network)
                .expect("the grandmaster starts"),
        );
        let serving = Instant::now();
        while gm.clock().is_none() || gm.status().role != Role::Leader {
            assert!(
                serving.elapsed() < Duration::from_secs(30),
                "it never served"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let mic = crate::source::tests::Mic::start();
        let mut feed = crate::source::captured(mic.reader.clone(), 2, RATE, &[0, 1]).unwrap();
        let mut config = SendConfig::new("anyway-route captured on ptp", 2);
        config.destination = Some(Ipv4Addr::new(239, 69, 251, 253));
        config.port = 5253;
        config.domain = 115;
        let model = gm.clock().unwrap();
        let mut session = SendSession::open(interface, config, Some(gm.clone()), model).unwrap();
        let stream = session.stream().clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let sending = std::thread::spawn(move || {
            while !stopping.load(Ordering::Relaxed) {
                session.send_next(&mut *feed);
            }
        });
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(loopback_ptp_on(asked, AT));
        runner.set_domain(115);
        runner.set_may_serve(false);
        let follower = runner.ptp_service(115).expect("a loopback clock starts");
        let locking = Instant::now();
        while !follower.status().locked() {
            assert!(
                locking.elapsed() < Duration::from_secs(60),
                "it never locked"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let join = Action::Join {
            id: 1,
            stream,
            second: None,
            wait_for_ptp_ms: 5_000,
            stream_clock: false,
            listen: false,
            watch: false,
            from: known(),
            over_running: false,
        };
        runner.apply(&join, Some(vec![Some(0), Some(1)])).unwrap();
        let mut card = Card::new(&sink, 2);
        until_playing(&mut runner, &mut card);
        // Raises are asked for within the first second (the late window) when packets are late.
        let last = card.run_blocks(300)[290 * BLOCK * 2..].to_vec();
        assert_eq!(report(&mut runner).ptp, Some(true), "timed by PTP");
        let offset = {
            let held = runner.held.get(&1).unwrap();
            held.plays[&0]
                .feed
                .as_ref()
                .unwrap()
                .stats
                .offset()
                .unwrap()
        };
        let level = 20.0 * f64::from(peak(&last)).log10();
        stop.store(true, Ordering::Relaxed);
        sending.join().unwrap();
        eprintln!("offset {:.1} ms, raised {} times", offset.0, offset.1);
        assert!((level - LEVEL_DB).abs() < 1.0, "{level:.2} dBFS");
        assert_eq!(offset.1, 0, "raised to {} ms", offset.0);
        runner.stop_all();
    }

    /// Where a running clock's role can be changed: a pinned clock starts automatic, alone on
    /// the loopback it listens and then serves, and only then is it pinned; unpinned, or moved
    /// down to backup, it is changed at once; it is never started again for a role.
    #[test]
    #[cfg(feature = "ptp")]
    fn a_pinned_clock_starts_automatic_and_takes_its_role_once_it_serves() {
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(loopback_ptp_on(asked.clone(), 42_174));
        let set = Arc::new(std::sync::Mutex::new(Vec::new()));
        let answer = Arc::new(std::sync::Mutex::new(Ok(())));
        runner.set_priority1_with(Some(recording_setter(set.clone(), answer.clone())));
        runner.set_clock_pin(ClockPin::Primary);
        runner.keep_serving(Some(0));
        let held = runner.ptp_service(0).expect("a loopback clock starts");
        assert_eq!(*asked.lock().unwrap(), [Serve::ByQuality]);
        assert_eq!(runner.running_role(0), Some(ClockPin::Auto));
        // Not before it serves: polled as the engine does, every 50 ms.
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let serving = held.status().role == Role::Leader;
            assert_eq!(runner.take_roles(), None);
            if serving {
                break;
            }
            assert!(set.lock().unwrap().is_empty(), "pinned before it served");
            assert!(std::time::Instant::now() < deadline, "it never served");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(*set.lock().unwrap(), [1]);
        assert_eq!(runner.running_role(0), Some(ClockPin::Primary));
        // Taken once.
        assert_eq!(runner.take_roles(), None);
        assert_eq!(*set.lock().unwrap(), [1]);
        // Moved down and unpinned: at once, and the clock runs on.
        runner.set_clock_pin(ClockPin::Backup);
        runner.keep_serving(Some(0));
        assert_eq!(runner.take_roles(), None);
        runner.set_clock_pin(ClockPin::Auto);
        runner.keep_serving(Some(0));
        assert_eq!(runner.take_roles(), None);
        assert_eq!(*set.lock().unwrap(), [1, 2, 250]);
        assert_eq!(runner.running_role(0), Some(ClockPin::Auto));
        assert!(
            !runner.should_restart_for_role(0, &held),
            "never let go for a role"
        );
        drop(held);
        runner.keep_serving(Some(0));
        assert!(runner.running_ptp(0).is_some(), "not stopped for a role");
        assert_eq!(asked.lock().unwrap().len(), 1, "never started again");
        // A change the clock refuses is said once, and tried again at each pass.
        *answer.lock().unwrap() = Err("refused for a test".into());
        runner.set_clock_pin(ClockPin::Backup);
        let said = runner.take_roles().expect("said");
        assert!(
            said.contains("backup") && said.contains("refused for a test"),
            "{said}"
        );
        assert_eq!(runner.take_roles(), None);
        assert_eq!(runner.running_role(0), Some(ClockPin::Auto));
        *answer.lock().unwrap() = Ok(());
        assert_eq!(runner.take_roles(), None);
        assert_eq!(runner.running_role(0), Some(ClockPin::Backup));
        assert_eq!(*set.lock().unwrap(), [1, 2, 250, 2, 2, 2]);
    }

    /// The owner's ruling (F45): a primary that comes back while the backup serves follows
    /// it until locked, and only then takes the lead. Two clocks on the loopback: the backup,
    /// serving at priority1 2, and the engine's, pinned primary.
    #[test]
    #[cfg(feature = "ptp")]
    fn a_returning_primary_follows_the_backup_until_locked_and_then_takes_its_role() {
        let network = anyway_stream::ptp_service::TestNetwork {
            group: Ipv4Addr::new(239, 255, 80, 77),
            event_port: 42_178,
            general_port: 42_179,
            link: Some(anyway_stream::net::LinkKind::Wired),
        };
        let backup =
            PtpService::start_for_test(Ipv4Addr::LOCALHOST, PtpConfig::prefer(0, 2), network)
                .expect("the backup starts");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while backup.status().role != Role::Leader {
            assert!(
                std::time::Instant::now() < deadline,
                "the backup never served"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(loopback_ptp_on(asked.clone(), 42_178));
        let set = Arc::new(std::sync::Mutex::new(Vec::new()));
        let answer = Arc::new(std::sync::Mutex::new(Ok(())));
        runner.set_priority1_with(Some(recording_setter(set.clone(), answer)));
        runner.set_clock_pin(ClockPin::Primary);
        runner.keep_serving(Some(0));
        let primary = runner.ptp_service(0).expect("a loopback clock starts");
        assert_eq!(*asked.lock().unwrap(), [Serve::ByQuality]);
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        let mut followed = false;
        loop {
            let status = primary.status();
            let locked = locked_to_lead(status.follower.state);
            followed |= status.role == Role::Follower;
            // Never served on its own: the backup is better than automatic.
            assert_ne!(status.role, Role::Leader, "it served before it was pinned");
            assert_eq!(runner.take_roles(), None);
            if locked {
                break;
            }
            assert!(set.lock().unwrap().is_empty(), "pinned before it locked");
            assert!(std::time::Instant::now() < deadline, "it never locked");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(followed);
        assert_eq!(*set.lock().unwrap(), [1]);
        assert_eq!(runner.running_role(0), Some(ClockPin::Primary));
    }

    /// Where a running clock's role cannot be changed (no setter; never in this build).
    #[test]
    #[cfg(feature = "ptp")]
    fn the_engines_hold_alone_is_let_go_for_a_new_role_and_no_other_hold_is() {
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        runner.set_priority1_with(None);
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(loopback_ptp_on(asked.clone(), 42_182));
        runner.set_clock_pin(ClockPin::Primary);
        runner.keep_serving(Some(0));
        let engine_hold = runner.ptp_service(0).unwrap();
        // Same role: kept.
        assert!(!runner.should_restart_for_role(0, &engine_hold));
        runner.set_clock_pin(ClockPin::Backup);
        runner.keep_serving(Some(0));
        // A send timed by it holds it too: not let go.
        let send_hold = engine_hold.clone();
        assert!(!runner.should_restart_for_role(0, &engine_hold));
        drop(send_hold);
        assert!(runner.should_restart_for_role(0, &engine_hold));
        // Let go: stopped at the next pass, and started again as backup.
        drop(engine_hold);
        runner.keep_serving(Some(0));
        let again = runner.ptp_service(0).unwrap();
        assert_eq!(again.advertised().map(|a| a.priority1), Some(2));
        assert_eq!(runner.running_role(0), Some(ClockPin::Backup));
    }

    /// A clock that cannot hear the network (deaf.rs) is started again to follow only, though
    /// something still holds it, and to serve again once it may lead.
    #[test]
    #[cfg(feature = "ptp")]
    fn a_clock_restarted_follows_only_while_it_may_not_serve_and_serves_again_after() {
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(loopback_ptp(asked.clone()));
        runner.keep_serving(Some(0));
        let serving = runner.ptp_service(0).expect("a loopback clock starts");
        // Kept from leading while a send holds the clock: keep_serving alone keeps it as it is.
        runner.keep_serving(None);
        assert!(Arc::ptr_eq(&serving, &runner.running_ptp(0).unwrap()));
        assert!(runner.restart_clock(0, "the clock is started again, to follow only"));
        assert!(runner.running_ptp(0).is_none());
        assert!(!runner.restart_clock(0, "none runs"), "nothing to restart");
        let following = runner.ptp_service(0).unwrap();
        assert!(!Arc::ptr_eq(&serving, &following));
        assert_eq!(following.advertised(), None, "it follows only");
        // It may lead again.
        runner.keep_serving(Some(0));
        assert!(runner.restart_clock(0, "the clock is started again, to lead if it is the best"));
        let again = runner.ptp_service(0).unwrap();
        assert_eq!(again.advertised().map(|a| a.priority1), Some(250));
        assert_eq!(
            *asked.lock().unwrap(),
            [Serve::ByQuality, Serve::Never, Serve::ByQuality]
        );
    }

    /// Where a running clock's role cannot be changed (no setter; never in this build).
    #[test]
    #[cfg(feature = "ptp")]
    fn a_role_changed_while_the_clock_is_held_waits_and_is_taken_once_let_go() {
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        runner.set_priority1_with(None);
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(loopback_ptp(asked.clone()));
        runner.keep_serving(Some(0));
        let held = runner.ptp_service(0).expect("a loopback clock starts");
        assert_eq!(runner.running_role(0), Some(ClockPin::Auto));
        assert_eq!(held.advertised().map(|a| a.priority1), Some(250));
        // Pinned while something holds it: it runs on as started, and is not started again.
        runner.set_clock_pin(ClockPin::Primary);
        runner.keep_serving(Some(0));
        let again = runner.ptp_service(0).unwrap();
        assert!(Arc::ptr_eq(&held, &again));
        assert_eq!(runner.running_role(0), Some(ClockPin::Auto));
        drop(again);
        // Let go: the next pass stops it, and the next ask starts it pinned.
        drop(held);
        runner.keep_serving(Some(0));
        assert_eq!(runner.running_role(0), None);
        let pinned = runner.ptp_service(0).unwrap();
        assert_eq!(runner.running_role(0), Some(ClockPin::Primary));
        assert_eq!(pinned.advertised().map(|a| a.priority1), Some(1));
        assert_eq!(
            *asked.lock().unwrap(),
            [Serve::ByQuality, Serve::Prefer { priority1: 1 }]
        );
    }

    #[test]
    #[cfg(feature = "ptp")]
    fn with_serving_turned_off_every_domain_follows() {
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(recording_ptp(asked.clone()));
        runner.set_may_serve(false);
        runner.keep_serving(Some(0));
        assert!(runner.ptp_service(0).is_err());
        assert_eq!(*asked.lock().unwrap(), [(0, Serve::Never)]);
    }

    #[test]
    #[cfg(feature = "ptp")]
    fn a_ptp_traceable_stream_is_timed_in_the_engines_domain() {
        let interface = Ipv4Addr::new(192, 0, 2, 20);
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(recording_ptp(asked.clone()));
        runner.set_domain(7);
        let traceable = StreamInfo {
            ref_clock: RefClock::PtpTraceable,
            ..unsent(interface, "anyway-route runner traceable", 13, 5123)
        };
        // The join fails here (no clock, and nothing to receive on this address).
        let _ = runner.apply(&join(&traceable), Some(vec![Some(0)]));
        assert_eq!(*asked.lock().unwrap(), [(7, Serve::Never)]);
    }

    #[test]
    #[cfg(feature = "ptp")]
    fn the_send_domain_may_serve_and_every_other_domain_follows() {
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(Ipv4Addr::new(192, 0, 2, 20), opener(&sink));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        runner.set_ptp_start(recording_ptp(asked.clone()));
        // A receive-only engine: every domain follows.
        assert!(runner.ptp_service(0).is_err());
        runner.keep_serving(Some(0));
        assert!(runner.ptp_service(0).is_err());
        assert!(runner.ptp_service(5).is_err());
        runner.keep_serving(None);
        assert!(runner.ptp_service(0).is_err());
        assert_eq!(
            *asked.lock().unwrap(),
            [
                (0, Serve::Never),
                (0, Serve::ByQuality),
                (5, Serve::Never),
                (0, Serve::Never)
            ]
        );
        assert_eq!(
            runner.ptp_service(7).err().as_deref(),
            Some("PTP in domain 7 could not start: no clock in this test")
        );
    }

    /// The local UDP ports of this process's sockets, from `/proc/self/fd` and `/proc/net/udp`
    /// (and `udp6`): readable by any process, so reading them needs no privilege. (Holding a
    /// socket on UDP 319 or 320 does need it, or root; see `ptp_ports_held`.)
    #[cfg(target_os = "linux")]
    fn udp_ports_of_this_process() -> Vec<u16> {
        let inodes: std::collections::BTreeSet<String> = std::fs::read_dir("/proc/self/fd")
            .expect("/proc/self/fd")
            .filter_map(|entry| std::fs::read_link(entry.ok()?.path()).ok())
            .filter_map(|link| {
                let link = link.to_string_lossy().into_owned();
                Some(
                    link.strip_prefix("socket:[")?
                        .strip_suffix(']')?
                        .to_string(),
                )
            })
            .collect();
        let mut ports = Vec::new();
        for table in ["/proc/net/udp", "/proc/net/udp6"] {
            let Ok(text) = std::fs::read_to_string(table) else {
                continue;
            };
            for line in text.lines().skip(1) {
                let fields: Vec<&str> = line.split_whitespace().collect();
                // sl local_address rem_address st tx_queue:rx_queue tr:tm->when retrnsmt uid
                // timeout inode ...
                let (Some(local), Some(inode)) = (fields.get(1), fields.get(9)) else {
                    continue;
                };
                if !inodes.contains(*inode) {
                    continue;
                }
                if let Some(port) = local
                    .rsplit(':')
                    .next()
                    .and_then(|hex| u16::from_str_radix(hex, 16).ok())
                {
                    ports.push(port);
                }
            }
        }
        ports
    }

    /// Held for reading by each test whose runner starts a real clock (`PtpService::start_with`,
    /// on UDP 319 and 320 where the process may bind them, as root of a network namespace), and
    /// for writing by the one that finds no such socket in the whole process.
    static REAL_CLOCKS: std::sync::RwLock<()> = std::sync::RwLock::new(());

    /// The PTP ports (IEEE 1588 annex C: event 319, general 320) among this process's UDP
    /// sockets; where the system does not list them, none. A second guard only: it can see a
    /// clock started by mistake only where the process may bind 319 (root, as in the Linux CI
    /// container, or a binary given the capability). As an ordinary user such a clock fails to
    /// bind and holds nothing, so an empty list proves nothing there; what proves no clock was
    /// started is the runner's starter, which records every ask.
    fn ptp_ports_held() -> Vec<u16> {
        #[cfg(target_os = "linux")]
        {
            udp_ports_of_this_process()
                .into_iter()
                .filter(|p| *p == 319 || *p == 320)
                .collect()
        }
        #[cfg(not(target_os = "linux"))]
        {
            Vec::new()
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_udp_port_list_sees_a_socket_of_this_process() {
        let socket = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = socket.local_addr().unwrap().port();
        assert!(udp_ports_of_this_process().contains(&port));
        drop(socket);
        assert!(!udp_ports_of_this_process().contains(&port));
    }

    /// The phone's case: under PtpPolicy::Never a stream whose description names a PTP clock
    /// (domain 0, the Dante network's) and one that names traceable time are joined at once,
    /// with no wait for a lock and no line about PTP, timed by their own packets, and play.
    ///
    /// The proof that no PTP clock is asked for is the runner's starter: in a build with the
    /// feature `ptp` it is replaced by one that records every ask and starts nothing, and it
    /// must record none (without the feature there is no starter to ask). Beside that, no
    /// socket of this process may be on UDP 319 or 320 (Linux), which catches a clock started
    /// some other way only where binding 319 is allowed (as root in the Linux CI container;
    /// see `ptp_ports_held`). Loopback only.
    #[test]
    fn under_never_streams_that_name_ptp_play_on_their_own_packets_and_no_ptp_socket_opens() {
        // In a process of its own: other tests here start real PTP clocks (on 319 and 320 where
        // the process may), and their sockets are this process's too.
        const ALONE: &str = "ANYWAY_ROUTE_TEST_ALONE";
        if std::env::var_os(ALONE).is_none() {
            let name = std::thread::current()
                .name()
                .expect("a test's thread")
                .to_string();
            let turn = std::env::temp_dir().join(format!("anyway-alone-{}", std::process::id()));
            std::fs::create_dir_all(&turn).unwrap();
            let mut program = std::process::Command::new(std::env::current_exe().unwrap());
            program
                .args(["--exact", &name, "--nocapture", "--test-threads=1"])
                .env(ALONE, "1")
                // This process holds the turn on this machine's loopback for its tests, this one
                // among them: the other asks for one of its own.
                .env("TMPDIR", &turn)
                .env("TMP", &turn)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            let ran = crate::log::tests::started(&mut program);
            let ran = ran.wait_with_output().unwrap();
            let _ = std::fs::remove_dir_all(&turn);
            let said = String::from_utf8_lossy(&ran.stdout);
            assert!(
                ran.status.success() && said.contains("1 passed"),
                "{said}{}",
                String::from_utf8_lossy(&ran.stderr)
            );
            return;
        }
        let Some(interface) = interface() else { return };
        let _alone = REAL_CLOCKS.write().unwrap_or_else(|e| e.into_inner());
        // A clock another test stopped closes its sockets a moment later.
        let began = Instant::now();
        while !ptp_ports_held().is_empty() {
            assert!(began.elapsed() < DEADLINE, "another test's clock is open");
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut named = Sender::start(
            interface,
            "anyway-route runner never named",
            Ipv4Addr::new(239, 69, 251, 200),
            5190,
        );
        let mut traceable = Sender::start(
            interface,
            "anyway-route runner never traceable",
            Ipv4Addr::new(239, 69, 251, 201),
            5191,
        );
        // What the descriptions say, whatever the senders' own clocks are.
        named.stream.ref_clock = RefClock::Ptp {
            grandmaster: ClockIdentity([0x02, 0, 0, 0xff, 0xfe, 0, 0, 0x01]),
            domain: 0,
        };
        traceable.stream.ref_clock = RefClock::PtpTraceable;
        let sink = TestSink::new(2, RATE);
        let mut runner = Runner::new(interface, opener(&sink));
        runner.set_ptp_policy(PtpPolicy::Never);
        assert_eq!(runner.ptp_policy(), PtpPolicy::Never);
        #[cfg(feature = "ptp")]
        let asked = {
            let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
            runner.set_ptp_start(recording_ptp(asked.clone()));
            asked
        };
        let joins = [(1, &named.stream, 0), (2, &traceable.stream, 1)];
        for (id, stream, output) in joins {
            let action = Action::Join {
                id,
                stream: stream.clone(),
                second: None,
                // As the resolver asks for a stream that names PTP: wait for a lock.
                wait_for_ptp_ms: 300,
                stream_clock: false,
                listen: false,
                watch: false,
                from: known(),
                over_running: false,
            };
            let mut map = vec![None, None];
            map[output] = Some(0);
            assert_eq!(runner.apply(&action, Some(map)), Ok(()), "no PTP line");
        }
        let both = |runner: &mut Runner| -> Vec<Report> {
            runner
                .reports(net::local_now_ns())
                .into_iter()
                .map(|(_, r)| r)
                .collect()
        };
        for first in both(&mut runner) {
            assert!(first.joined, "joined at once, not held: {first:?}");
            assert_eq!(first.ptp, Some(false), "on the stream's own packets");
            assert!(!first.ptp_locked && !first.ptp_usable);
            assert_eq!(first.failed, None);
        }
        // Asked as the engine asks at each pass: still none.
        runner.keep_serving(Some(0));
        assert!(runner.take_roles().is_none());
        for domain in [0, 123] {
            assert_eq!(runner.ptp_service(domain).err().as_deref(), Some(PTP_NEVER));
            assert!(runner.running_ptp(domain).is_none());
        }
        let mut card = Card::new(&sink, 2);
        let began = Instant::now();
        loop {
            assert_eq!(ptp_ports_held(), Vec::<u16>::new(), "a PTP socket is open");
            let reports = both(&mut runner);
            if reports.iter().all(|r| r.playing) {
                break;
            }
            assert!(began.elapsed() < DEADLINE, "never played: {reports:?}");
            card.run();
        }
        let out = card.run_blocks(20).to_vec();
        for channel in 0..2 {
            let level = peak(&Card::channel(&out[10 * BLOCK * 2..], channel, 2));
            assert!(level > 0.05, "output {} silent: {level}", channel + 1);
        }
        assert!(runner.take_notes().iter().all(|(_, n)| !n.contains("PTP")));
        assert_eq!(ptp_ports_held(), Vec::<u16>::new(), "a PTP socket is open");
        #[cfg(feature = "ptp")]
        assert!(
            asked.lock().unwrap().is_empty(),
            "{:?}",
            asked.lock().unwrap()
        );
        runner.stop_all();
        named.stop();
        traceable.stop();
    }
}
