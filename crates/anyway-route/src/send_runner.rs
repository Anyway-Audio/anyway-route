// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The send side of the engine: one sending session per open send, each on its own thread, fed
//! from the input device. It does what the send machine says (Open, Close) and says what it
//! sees (reports); it never opens a send again by itself.
//!
//! An announcement outlives the path it was made by. A send closed with `LeaveAnnounced` keeps
//! its session, not sending (parked), so that a later `Withdraw` can still take its
//! announcement back. The next open of the send keeps the parked session until the new one has
//! announced itself (its first announcement goes with its first packet), and only then lets
//! it go without a withdrawal. Until then the parked session's announcement is the one up: a
//! `Withdraw`, a stop, or a new path that dies before announcing leaves it the one to withdraw.
//! The old session is never withdrawn after the new one, of the same origin and session id,
//! has announced. A `Withdraw` for a send with neither is nothing.
//!
//! A send thread that does not end when it is told to (its input, or the system, holds it) holds
//! up nothing else: after [`STOP_WAIT`] it is left behind, and the send can be opened again on a
//! new one. When it wakes it sends the packet it was held in at most, and ends; one held in its
//! input not even that. Its session, which only it has until then, is dealt with once it has
//! ended, as if it had ended at once: withdrawn if the send was withdrawn, let go if a newer one
//! has announced itself, else parked. No more than [`LEFT_MAX`] are left behind: the next is
//! waited for, for as long as it takes, which the program's watchdog sees.
//!
//! On a send thread, Anyway Route's own code allocates nothing, takes no lock and prints nothing,
//! except at a caught panic, and a try-lock (it never waits) when the session announces a new
//! version, to copy the announced text for the RAVENNA listing into room made at the open, and
//! another when a Dante output block is described anew, to take its new name and channel names,
//! which Anyway Stream's `SendSession::describe` then makes a new description of (it allocates,
//! once per rename or label). Paradiso 0.1.0-alpha.4's `SendSession::send_next`, which it calls,
//! does: it builds each SAP announcement in a new buffer (at 1, 2, 4, 8 and 16 s, then every 30 s),
//! locks the PTP service once a second on a send timed by PTP (`status()`, for the grandmaster) and
//! builds a new description when the grandmaster changes, reads the system's sleep states once per
//! process at its first wait, and grows its packet buffer at the first packet. Those are Paradiso's
//! to remove.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyway_route_core::dante::document::BLOCK_KEYWORDS;
use anyway_route_core::entry;
use anyway_route_core::line::{self, Area, Line};
use anyway_route_core::send_state::{Close, Feed, SendClock, SendReport, SendSpec, LEFT_LATE_NS};
use anyway_stream::clock::{ClockModel, MediaClock};
use anyway_stream::net::{local_now_ns, system_tai_ns};
use anyway_stream::passed_on::PassedOn;
use anyway_stream::proto::sdp::StreamInfo;
use anyway_stream::ptp_service::PtpService;
use anyway_stream::realtime::promote_current_thread;
use anyway_stream::relay::{relay, RelayControl, RelayCounts, RelaySource, Tap};
use anyway_stream::send_session::{check_channel_names, PacketSource, SendConfig, SendSession};

use crate::hear::{HearOffer, HearSlot};
use crate::input_gaps::InputGaps;
use crate::levels::{Levels, MeteredFeed, Points};
use crate::listing::Listing;
use crate::source::{SendFeed, SoundSource, SourceOpener};

/// A send thread told to stop is waited for this long, then left behind. It takes a packet's time;
/// one that only got no processor time ends by itself a little later.
pub const STOP_WAIT: Duration = Duration::from_millis(500);
/// The most threads left behind at a time.
pub const LEFT_MAX: usize = 2;

/// What became of the input device in one look at it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceCheck {
    /// It had failed and was let go, and why.
    pub lost: Option<String>,
    /// One was opened now.
    pub opened: bool,
    /// Its inputs; `None` = there is none.
    pub channels: Option<usize>,
    /// How long after its capture its audio is sent, in microseconds.
    pub delay_us: Option<u32>,
    /// Why there is none.
    pub error: Option<String>,
}

/// Where the sends go: sessions on the network fed from the input device (`SessionSends`), or
/// the Mac sound card later. The engine thread calls it, never two calls at once.
pub trait SendPath: Send {
    /// Opens the send `spec` describes, timed by `ptp` (None: on its own clock). An Err is a
    /// path that never opened; the engine reports it as one that died.
    fn open(&mut self, spec: &SendSpec, ptp: Option<Arc<PtpService>>) -> Result<(), String>;
    /// Closes the send's path, if it has one. `Withdraw` also takes down an announcement left up
    /// by an earlier `LeaveAnnounced`; with neither path nor announcement it does nothing.
    fn close(&mut self, id: u32, how: Close);
    /// Gives the open Dante output block `id` a new name and channel names, as a new version of its
    /// session, while it goes on sending (`SendAction::Describe`). A path that cannot reports the
    /// send as one that died, so that it is opened again; one with no such open send does
    /// nothing (its next open is made with the new ones). A path that sends no Dante output blocks
    /// is never asked.
    fn describe(&mut self, _id: u32, _name: &str, _channel_names: &[String]) {}
    /// One report per open path.
    fn reports(&mut self) -> Vec<(u32, SendReport)>;
    /// The source: a failed one is let go at once; a missing one is opened when `open`.
    fn check_source(&mut self, open: bool) -> SourceCheck;
    /// Withdraws every send; at the engine's stop.
    fn stop_all(&mut self);
    /// Lets go of the source while no enabled send takes it, so that its IO stops (on a Mac,
    /// the microphone indicator goes off); the next `check_source` that may open opens it.
    fn release_source(&mut self) {}
    /// Lets go of the source, so that the next `check_source` opens it again (a virtual card
    /// whose count of inputs changed is made again with the new count).
    fn reopen_source(&mut self) {}
    /// The source's inputs as read without opening it (an input device's probe at start), so
    /// that the engine knows them without opening the device while no send takes it. None when
    /// not known: the engine opens the source to learn them.
    fn known_inputs(&self) -> Option<usize> {
        None
    }
    /// Where the levels of the inputs and of each open send are read, into `points`.
    fn level_points(&self, _points: &mut Points) {}
    /// How often the input device stopped for a moment, and for how long in all (ms).
    fn input_gaps(&self) -> (u64, u64) {
        (0, 0)
    }
    /// The open sends that may be heard here, without the network (see [`crate::hear`]).
    fn hears(&self) -> Vec<HearOffer> {
        Vec::new()
    }
    /// What each channel of an open Dante output block carries from now on (None: silence).
    fn set_taps(&mut self, _line: u32, _taps: Vec<Option<Tap>>) -> Result<(), String> {
        Err("this path sends no Dante output blocks".to_string())
    }
    /// What the relay of each open Dante output block has counted, with the generation of its open;
    /// and frees the taps that were replaced.
    fn relayed(&mut self) -> Vec<(u32, u64, Vec<RelayCounts>)> {
        Vec::new()
    }
    /// Lines for the engine's history since the last call (the RAVENNA listing's).
    fn take_lines(&mut self) -> Vec<Line> {
        Vec::new()
    }
}

/// What a send thread and the engine share. The thread writes the counters after each packet;
/// Anyway Route's side of it locks nothing but at a panic, and the announced description when
/// it changes (`announced_text`, a try-lock that never waits).
#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    /// It did not stop in time and was left behind: another may send in its place.
    left: AtomicBool,
    /// It was left behind and nobody asks for its session any more: it ends without a
    /// withdrawal, which might be of a send opened since.
    forgotten: AtomicBool,
    /// A packet went out with its announcement due: the session has announced itself.
    announced: AtomicBool,
    sent: AtomicU64,
    failed: AtomicU64,
    resyncs: AtomicU64,
    gaps: AtomicU64,
    /// Packets that left later than `LEFT_LATE_NS` after they were due.
    late: AtomicU64,
    grandmaster_changes: AtomicU64,
    died: Mutex<Option<String>>,
    /// The description as the session announces it over SAP (`SendSession::description`),
    /// copied by the send thread when it changes into room made at the open: what the RAVENNA
    /// listing serves. Bumped in `announced_texts` after each copy.
    announced_text: Mutex<String>,
    announced_texts: AtomicU64,
    /// A new name and channel names for the session, for the send thread to take
    /// (`SendSession::describe`) between two packets; it only tries the lock, never waits.
    description: Mutex<Option<(String, Vec<String>)>>,
    /// `description` holds one not taken yet.
    description_owed: AtomicBool,
    /// The session version the send thread last described the session at, and how many times
    /// it has (bumped after the version is stored).
    described_version: AtomicU64,
    descriptions: AtomicU64,
}

impl Shared {
    /// Room for the announced text and later versions of it: twice its length, at least 4 KiB
    /// (as Anyway Stream's describe server makes).
    fn with_announced(text: &str) -> Shared {
        let mut room = String::with_capacity((text.len() * 2).max(4096));
        room.push_str(text);
        Shared {
            announced_text: Mutex::new(room),
            ..Shared::default()
        }
    }

    /// On the send thread: copies the session's announced text, without allocating (a text
    /// longer than the room is not taken) and without waiting. False if the engine thread held
    /// it this moment: try again.
    fn offer_announced(&self, text: &str) -> bool {
        let mut room = match self.announced_text.try_lock() {
            Ok(room) => room,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return false,
        };
        if text.len() <= room.capacity() {
            room.clear();
            room.push_str(text);
            self.announced_texts.fetch_add(1, Ordering::Release);
        }
        true
    }

    /// On the send thread: describes the session anew if a description is owed and the engine
    /// thread does not hold it this moment. True if the description changed; an Err is said
    /// in `died`.
    fn take_description(&self, session: &mut SendSession) -> Result<bool, String> {
        if !self.description_owed.load(Ordering::Acquire) {
            return Ok(false);
        }
        let mut slot = match self.description.try_lock() {
            Ok(slot) => slot,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Ok(false),
        };
        self.description_owed.store(false, Ordering::Release);
        let Some((name, channel_names)) = slot.take() else {
            return Ok(false);
        };
        drop(slot);
        let changed = session
            .describe(name, channel_names)
            .map_err(|e| format!("its new description was refused: {e}"))?;
        self.described_version
            .store(session.stream().session_version, Ordering::Relaxed);
        self.descriptions.fetch_add(1, Ordering::Release);
        Ok(changed)
    }
}

/// What a send thread hands back when it ends: its session, to be withdrawn or parked.
type Ended = SendSession;

/// An open send.
struct Running {
    generation: u64,
    shared: Arc<Shared>,
    thread: JoinHandle<Ended>,
    /// The stream as it is announced, kept here so that the description Anyway Route reports is
    /// built on the engine thread, not the send thread.
    stream: StreamInfo,
    sdp: String,
    grandmaster_changes: u64,
    /// The `Shared::announced_texts` the listing last served.
    announced_texts: u64,
    levels: Arc<Levels>,
    ptp: Option<Arc<PtpService>>,
    /// The session this one replaces, parked with its announcement up, until this one has
    /// announced itself.
    predecessor: Option<SendSession>,
    /// The other end of its feed, where it is a Dante output block.
    relay: Option<RelayControl>,
    /// The name it was last described with, for `stream` once the send thread has taken it.
    described_name: Option<String>,
    /// The `Shared::descriptions` last followed in `stream`.
    descriptions: u64,
    /// What this engine's own subscriptions hear of it, without the network (None: a Dante line).
    hear: Option<HearOffer>,
}

/// A Dante output block's feed: what other streams bring. (Its missing audio is counted by the
/// relay.)
impl SendFeed for RelaySource {}

impl Running {
    fn has_announced(&self) -> bool {
        self.shared.announced.load(Ordering::Acquire)
    }

    /// Lets the predecessor go, without a withdrawal, once this one has announced.
    fn settle(&mut self) {
        if self.has_announced() {
            if let Some(mut old) = self.predecessor.take() {
                old.leave_announced();
            }
        }
    }
}

/// A send thread left behind.
struct Left {
    id: u32,
    name: String,
    shared: Arc<Shared>,
    thread: JoinHandle<Ended>,
    since: Instant,
    /// What becomes of its announcement once it has ended.
    then: Then,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Then {
    /// It is the one up, until a newer session announces itself.
    Stands,
    /// The send was withdrawn, and not opened since.
    Withdraw,
    /// A newer session has announced itself in its place.
    LetGo,
}

/// The feed of a send thread. One that was left behind while it waited for its audio sends
/// nothing of it: it ends here, by an unwinding that is no fault.
struct Guarded {
    feed: Box<dyn SendFeed>,
    shared: Arc<Shared>,
}

impl PacketSource for Guarded {
    fn fill(
        &mut self,
        frame: i64,
        model: &ClockModel,
        media: &MediaClock,
        samples: &mut [f32],
    ) -> i64 {
        let first = self.feed.fill(frame, model, media, samples);
        if self.shared.left.load(Ordering::Acquire) {
            resume_unwind(Box::new("left behind"));
        }
        first
    }

    fn format(&self) -> Option<(u32, u16)> {
        self.feed.format()
    }

    fn left_out(&self) -> bool {
        self.feed.left_out()
    }
}

impl SendFeed for Guarded {
    fn source_gaps(&self) -> u64 {
        self.feed.source_gaps()
    }
}

/// What a caught panic said.
pub(crate) fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no message".to_string())
}

/// The send thread: paces packets until told to stop, or until a packet panics (said in
/// `died`); then hands the session back.
fn run(mut session: SendSession, mut feed: Box<dyn SendFeed>, shared: Arc<Shared>) -> Ended {
    crate::log::granted::SEND.is(promote_current_thread(1_000_000, 100_000));
    // The announced text changed and is not copied yet.
    let mut text_owed = false;
    while !shared.stop.load(Ordering::Relaxed) {
        let sent = catch_unwind(AssertUnwindSafe(|| session.send_next(&mut *feed)));
        match sent {
            Ok(sent) => {
                if sent.failed {
                    shared.failed.fetch_add(1, Ordering::Relaxed);
                }
                if sent.late_ns > LEFT_LATE_NS {
                    shared.late.fetch_add(1, Ordering::Relaxed);
                }
                if sent.resynced {
                    shared.resyncs.fetch_add(1, Ordering::Relaxed);
                }
                if sent.grandmaster_changed {
                    shared.grandmaster_changes.fetch_add(1, Ordering::Relaxed);
                    // A new version announced (a new grandmaster, or its time traceable or no
                    // longer): what the listing serves follows it.
                    text_owed = true;
                }
                match shared.take_description(&mut session) {
                    // A new version, announced with the next packet.
                    Ok(changed) => text_owed |= changed,
                    Err(why) => {
                        *shared.died.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
                        break;
                    }
                }
                if text_owed {
                    text_owed = !shared.offer_announced(session.description());
                }
                // A packet that was not a resync is followed in send_next by its first
                // announcement, when one is due.
                if !sent.resynced {
                    shared.announced.store(true, Ordering::Release);
                }
                shared.sent.store(session.sent(), Ordering::Relaxed);
                shared.gaps.store(feed.source_gaps(), Ordering::Relaxed);
            }
            Err(_) if shared.left.load(Ordering::Acquire) => break,
            Err(panic) => {
                let why = format!(
                    "the send thread stopped at a fault: {}",
                    panic_text(&*panic)
                );
                *shared.died.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
                break;
            }
        }
    }
    if shared.forgotten.load(Ordering::Acquire) {
        session.leave_announced();
    }
    session
}

/// Sends on the network from one sound source: a thread and a `SendSession` per open send.
pub struct SessionSends {
    interface: Ipv4Addr,
    open_source: SourceOpener,
    source: Option<Box<dyn SoundSource>>,
    source_error: Option<String>,
    /// Counts the sources opened, to tell one's inputs from the next's.
    source_number: u64,
    /// Whether it stopped for a moment, and what is to be said of that.
    gaps: InputGaps,
    gap_line: Option<String>,
    /// The source was let go of (release_source) and not opened since: an open opens it.
    released: bool,
    /// The source's inputs as probed at start (`set_known_inputs`).
    known_inputs: Option<usize>,
    running: BTreeMap<u32, Running>,
    /// Closed with LeaveAnnounced: their announcement is up, nothing is sent.
    parked: BTreeMap<u32, SendSession>,
    /// Those that are Dante output blocks, parked or not.
    lines_parked: BTreeSet<u32>,
    /// Threads that did not end when told to.
    left: Vec<Left>,
    /// Lines for the history.
    lines: Vec<Line>,
    /// The engine's PTP domain, which a send on the engine's own clock names (0 unless set).
    domain: u8,
    /// The sends listed the RAVENNA way too (see `listing`), when one was given.
    listing: Option<Listing>,
}

impl SessionSends {
    /// The source is opened at the first `check_source`.
    pub fn new(interface: Ipv4Addr, open_source: SourceOpener) -> SessionSends {
        SessionSends {
            interface,
            open_source,
            source: None,
            source_error: None,
            source_number: 0,
            gaps: InputGaps::default(),
            gap_line: None,
            released: false,
            known_inputs: None,
            running: BTreeMap::new(),
            parked: BTreeMap::new(),
            lines_parked: BTreeSet::new(),
            left: Vec::new(),
            lines: Vec::new(),
            domain: 0,
            listing: None,
        }
    }

    /// The source's inputs as read at start without opening it (an input device's probe):
    /// the engine then does not open it until a send takes it.
    pub fn set_known_inputs(&mut self, inputs: Option<usize>) {
        self.known_inputs = inputs;
    }

    /// Lists each send the RAVENNA way as well as announcing it over SAP, so that a browser
    /// that asks finds it at once rather than at its next SAP announcement (see `listing`).
    pub fn set_listing(&mut self, listing: Listing) {
        self.listing = Some(listing);
    }

    /// Whether send `id` is listed the RAVENNA way (for tests).
    pub fn is_listed(&self, id: u32) -> bool {
        self.listing.as_ref().is_some_and(|l| l.is_listed(id))
    }

    /// The engine's PTP domain (`--domain`), named by sends on the engine's own clock; a send
    /// timed by PTP names the domain of its clock.
    pub fn set_domain(&mut self, domain: u8) {
        self.domain = domain;
    }

    /// Stops a send's thread, waiting for it until `by`; returns what is announced of it: its
    /// session once it has announced itself (the predecessor let go without a withdrawal), else
    /// the predecessor whose announcement is still the one up. None if neither: a session that
    /// ended at a fault outside the packet loop was dropped then, which withdrew it; one whose
    /// thread was left behind comes later (`settle_left`).
    ///
    /// With `most` threads left behind already it is waited for beyond `by`.
    fn stop(&mut self, id: u32, running: Running, by: Instant, most: usize) -> Option<SendSession> {
        let Running {
            shared,
            thread,
            predecessor,
            stream,
            ..
        } = running;
        shared.stop.store(true, Ordering::Relaxed);
        self.settle_left();
        while !thread.is_finished() && (Instant::now() < by || self.left.len() >= most) {
            // One that ends makes room for this one.
            self.settle_left();
            std::thread::sleep(Duration::from_millis(1));
        }
        let ended = match thread.is_finished() {
            true => Some(thread.join().ok()),
            false => {
                shared.left.store(true, Ordering::Release);
                if shared.announced.load(Ordering::Acquire) {
                    self.let_go_left(id);
                }
                self.lines.push(entry!(
                    Error, Stream,
                    "{}: its thread did not end within {} ms and was left behind; the send can go on without it",
                    line::name(&stream.name),
                    STOP_WAIT.as_millis() as u64
                ));
                self.left.push(Left {
                    id,
                    name: stream.name,
                    shared: shared.clone(),
                    thread,
                    since: Instant::now(),
                    then: Then::Stands,
                });
                None
            }
        };
        // Ended: whether it announced is final. Left behind, it announces nothing more, but for
        // one held in the very packet; `settle_left` looks again.
        if shared.announced.load(Ordering::Acquire) {
            if let Some(mut old) = predecessor {
                old.leave_announced();
            }
            let session = ended.flatten();
            if session.is_some() {
                self.let_go_left(id);
            }
            session
        } else {
            // Never announced: dropping it withdraws nothing.
            drop(ended);
            predecessor
        }
    }

    /// A newer session of the send has announced itself: those left behind are let go.
    fn let_go_left(&mut self, id: u32) {
        for l in self.left.iter_mut().filter(|l| l.id == id) {
            l.then = Then::LetGo;
        }
    }

    /// Deals with the sessions of the threads left behind that have ended since.
    fn settle_left(&mut self) {
        while let Some(at) = self.left.iter().position(|l| l.thread.is_finished()) {
            // The oldest first: a later one of the same send stands for it.
            let l = self.left.remove(at);
            self.lines.push(entry!(
                Info,
                Stream,
                "{}: the thread left behind has ended, after {:.1} s",
                line::name(&l.name),
                l.since.elapsed().as_secs_f64()
            ));
            let Ok(mut session) = l.thread.join() else {
                continue;
            };
            if !l.shared.announced.load(Ordering::Acquire) {
                continue; // Never announced: dropping it withdraws nothing.
            }
            match l.then {
                Then::Withdraw => session.withdraw(),
                Then::LetGo => session.leave_announced(),
                Then::Stands => match self.running.get_mut(&l.id) {
                    Some(r) if r.has_announced() => session.leave_announced(),
                    Some(r) => {
                        if let Some(mut older) = r.predecessor.replace(session) {
                            older.leave_announced();
                        }
                    }
                    None => self.park(l.id, session),
                },
            }
        }
    }

    /// How many threads are left behind (for tests).
    pub fn left_behind(&self) -> usize {
        self.left.len()
    }

    /// Puts a session aside with its announcement up; one already there is let go without a
    /// withdrawal, the newer standing for it.
    fn park(&mut self, id: u32, session: SendSession) {
        if let Some(mut older) = self.parked.insert(id, session) {
            older.leave_announced();
        }
    }

    /// Looks whether the input device stopped for a moment.
    fn look_for_gaps(&mut self) {
        let device = self.source.as_ref().filter(|s| s.never_rests());
        let at_ns = local_now_ns();
        let point = device.and_then(|s| s.input_point());
        let Some((p, at)) = point.and_then(|p| p.reader.position_at(at_ns).map(|at| (p, at)))
        else {
            self.gaps.none();
            return;
        };
        let now_ms = (at_ns / 1_000_000).max(0) as u64;
        let line = self
            .gaps
            .look(now_ms, self.source_number, at_ns, at, p.rate);
        self.gap_line = self.gap_line.take().or(line);
    }

    /// Whether a send is open (for tests).
    pub fn is_open(&self, id: u32) -> bool {
        self.running.contains_key(&id)
    }

    /// Whether a send's announcement is left up by a session that sends nothing: parked, or
    /// held until the session replacing it announces (for tests).
    pub fn is_parked(&self, id: u32) -> bool {
        self.parked.contains_key(&id)
            || self
                .running
                .get(&id)
                .is_some_and(|r| r.predecessor.is_some())
    }
}

/// The description Anyway Route reports of a send (an endpoint's adaptation data, `GET
/// /sdp/<endpoint>`): `StreamInfo::to_sdp`, with no time to live on the `c=` lines of a stream
/// to a unicast address, as the session's own description has none (a TTL is for a group).
fn described(stream: &StreamInfo) -> String {
    let sdp = stream.to_sdp();
    if stream.destination.is_multicast() {
        return sdp;
    }
    let with_ttl = format!("c=IN IP4 {}/{}\r\n", stream.destination, stream.ttl);
    sdp.replace(&with_ttl, &format!("c=IN IP4 {}\r\n", stream.destination))
}

/// A feed that also gives what it fills to those that hear it here ([`HearSlot`]).
struct Tee {
    feed: Box<dyn SendFeed>,
    slot: Arc<HearSlot>,
}

impl PacketSource for Tee {
    fn fill(
        &mut self,
        frame: i64,
        model: &ClockModel,
        media: &MediaClock,
        samples: &mut [f32],
    ) -> i64 {
        let first = self.feed.fill(frame, model, media, samples);
        self.slot.put(first, model, samples, local_now_ns());
        first
    }

    fn format(&self) -> Option<(u32, u16)> {
        self.feed.format()
    }

    fn left_out(&self) -> bool {
        self.feed.left_out()
    }
}

impl SendFeed for Tee {
    fn source_gaps(&self) -> u64 {
        self.feed.source_gaps()
    }
}

/// A feed of the inputs picked, on the channels that have one: the others are silent.
struct Gapped {
    feed: Box<dyn SendFeed>,
    /// Whether each channel has an input.
    has: Vec<bool>,
    /// The inputs' samples of a packet.
    picked: Vec<f32>,
}

impl Gapped {
    fn new(feed: Box<dyn SendFeed>, picked: &[u16]) -> Gapped {
        let has: Vec<bool> = picked.iter().map(|s| *s != 0).collect();
        // A packet of the longest that is sent (Anyway Stream's 4 ms at 192 kHz is under 1,000 frames).
        let picked = Vec::with_capacity(1_024 * has.iter().filter(|h| **h).count());
        Gapped { feed, has, picked }
    }
}

impl anyway_stream::send_session::PacketSource for Gapped {
    fn fill(
        &mut self,
        frame: i64,
        model: &anyway_stream::clock::ClockModel,
        media: &anyway_stream::clock::MediaClock,
        samples: &mut [f32],
    ) -> i64 {
        let (all, some) = (self.has.len(), self.has.iter().filter(|h| **h).count());
        let frames = samples.len() / all.max(1);
        self.picked.resize(frames * some, 0.0);
        let taken = self.feed.fill(frame, model, media, &mut self.picked);
        let from = self.picked.chunks_exact(some.max(1));
        for (out, from) in samples.chunks_exact_mut(all).zip(from) {
            let mut from = from.iter();
            for (o, has) in out.iter_mut().zip(&self.has) {
                *o = if *has {
                    *from.next().unwrap_or(&0.0)
                } else {
                    0.0
                };
            }
        }
        taken
    }

    fn format(&self) -> Option<(u32, u16)> {
        let (rate, _) = self.feed.format()?;
        Some((rate, u16::try_from(self.has.len()).ok()?))
    }

    fn left_out(&self) -> bool {
        self.feed.left_out()
    }
}

impl SendFeed for Gapped {
    fn source_gaps(&self) -> u64 {
        self.feed.source_gaps()
    }
}

impl SessionSends {
    /// The feed of a send from the inputs picked, and its channels.
    fn input_feed(&mut self, picked: &[u16]) -> Result<(Box<dyn SendFeed>, usize), String> {
        // Released (no send took it) and a send enabled since the engine last looked: opened
        // here, rather than the send failing until the next pass.
        // Only one let go of: a missing device is asked for by the engine, after its waits.
        if self.source.is_none() && self.released {
            let _ = self.check_source(true);
        }
        let source = self.source.as_mut().ok_or("no input device")?;
        // A channel with no input (0) is silence, and the others keep their numbers.
        let pick: Vec<u16> = picked.iter().filter_map(|s| s.checked_sub(1)).collect();
        let feed = source.packet_source(&pick)?;
        match pick.len() == picked.len() {
            true => Ok((feed, pick.len())),
            false => Ok((Box::new(Gapped::new(feed, picked)), picked.len())),
        }
    }
}

impl SendPath for SessionSends {
    fn hears(&self) -> Vec<HearOffer> {
        self.running
            .values()
            .filter_map(|r| r.hear.clone())
            .collect()
    }

    fn open(&mut self, spec: &SendSpec, ptp: Option<Arc<PtpService>>) -> Result<(), String> {
        if let Some(running) = self.running.remove(&spec.id) {
            if let Some(session) = self.stop(spec.id, running, Instant::now() + STOP_WAIT, LEFT_MAX)
            {
                self.park(spec.id, session);
            }
        }
        // One withdrawn while its thread was held: the send's announcement is wanted again.
        self.settle_left();
        for l in self.left.iter_mut().filter(|l| l.id == spec.id) {
            if l.then == Then::Withdraw {
                l.then = Then::Stands;
            }
        }
        let mut control = None;
        let (feed, channels): (Box<dyn SendFeed>, usize) = match &spec.feed {
            Feed::Line {
                channels,
                shift_frames,
                ..
            } => {
                let channels = usize::from(*channels);
                let (feed, end) = relay(channels, *shift_frames).map_err(|e| e.to_string())?;
                control = Some(end);
                (Box::new(feed), channels)
            }
            Feed::Inputs(picked) => self.input_feed(picked)?,
        };
        let (feed, levels) = MeteredFeed::new(feed, channels);
        let channels = u16::try_from(channels).map_err(|_| "too many inputs picked")?;
        let mut config = SendConfig::new(spec.name.clone(), channels);
        config.destination = Some(spec.group);
        config.port = spec.port;
        config.session_id = Some(spec.session_id);
        if let Feed::Line {
            ssrc,
            origin,
            channel_names,
            passed_on,
            ..
        } = &spec.feed
        {
            // The same packets, whichever computer sends the line, and after every start.
            (config.numbered, config.origin) = (Some(*ssrc), Some(*origin));
            config.passed_on = PassedOn::from_network(passed_on);
            if passed_on.is_empty() {
                // A block is told by its description, whatever its name.
                config.keywords = Some(BLOCK_KEYWORDS.to_string());
            }
            config.channel_names = channel_names.clone();
            // What is late after a standstill is of no use to a Dante receiver, which plays 2 ms after:
            // a hundred packets of every line at once would only fill its port.
            config.late_burst = false;
        }
        config.domain = match spec.clock {
            SendClock::Ptp { domain } => domain,
            SendClock::Own => self.domain,
        };
        let ptp = match spec.clock {
            SendClock::Ptp { .. } => Some(ptp.ok_or("no PTP clock service")?),
            SendClock::Own => None,
        };
        let model = ptp
            .as_ref()
            .and_then(|p| p.clock())
            .unwrap_or_else(|| ClockModel::fixed(local_now_ns(), system_tai_ns()));
        let session = SendSession::open(self.interface, config, ptp.clone(), model)
            .map_err(|e| e.to_string())?;
        session.accepts(&feed).map_err(|e| e.to_string())?;
        let stream = session.stream().clone();
        let sdp = described(&stream);
        // The text SAP announces, which the listing serves: the session's own rendering (with
        // `ts-refclk`, `ptp=...:traceable` when it is, and the version it announces).
        let announced = session.description().to_string();
        let shared = Arc::new(Shared::with_announced(&announced));
        // What this engine's own subscriptions hear of it, without the network: not a Dante line's.
        let hear = control.is_none().then(|| HearOffer {
            origin: stream.origin,
            session_id: stream.session_id,
            name: stream.name.clone(),
            rate: stream.sample_rate,
            channels: stream.channels,
            generation: spec.generation,
            slot: HearSlot::new(),
        });
        let thread = {
            let shared = shared.clone();
            let feed: Box<dyn SendFeed> = match &hear {
                Some(offer) => Box::new(Tee {
                    feed: Box::new(feed),
                    slot: offer.slot.clone(),
                }),
                None => Box::new(feed),
            };
            let feed = Guarded {
                feed,
                shared: shared.clone(),
            };
            std::thread::Builder::new()
                .name(format!("route-send-{}", spec.id))
                .spawn(move || run(session, Box::new(feed), shared))
                .map_err(|e| format!("the send thread could not start: {e}"))?
        };
        // A send to a unicast address is a controller session's, which has its description
        // over AES70: not listed (nor announced over SAP, which Anyway Stream does only for a
        // group).
        if control.is_some() {
            self.lines_parked.insert(spec.id);
        }
        // Nor a Dante output block: a Dante device takes what SAP announces.
        let listed = spec.group.is_multicast() && control.is_none();
        if let Some(listing) = self.listing.as_mut().filter(|_| listed) {
            listing.list(spec.id, stream.session_id, &stream.name, &announced);
        }
        // The parked one is held until the new session has announced itself (see settle).
        let predecessor = self.parked.remove(&spec.id);
        self.running.insert(
            spec.id,
            Running {
                generation: spec.generation,
                shared,
                thread,
                stream,
                sdp,
                grandmaster_changes: 0,
                announced_texts: 0,
                levels,
                ptp,
                predecessor,
                relay: control,
                described_name: None,
                descriptions: 0,
                hear,
            },
        );
        Ok(())
    }

    fn describe(&mut self, id: u32, name: &str, channel_names: &[String]) {
        let Some(r) = self.running.get_mut(&id) else {
            return;
        };
        let checked = check_channel_names(channel_names, r.stream.channels);
        let mut slot = r
            .shared
            .description
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Err(e) = checked {
            // Never, as the core writes only names a description holds: opened again, with them.
            let why = format!("its new description was refused: {e}");
            *r.shared.died.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
            r.shared.stop.store(true, Ordering::Relaxed);
            return;
        }
        *slot = Some((name.to_string(), channel_names.to_vec()));
        r.shared.description_owed.store(true, Ordering::Release);
        r.described_name = Some(name.to_string());
    }

    fn close(&mut self, id: u32, how: Close) {
        let running = self.running.remove(&id);
        let session = running.and_then(|r| self.stop(id, r, Instant::now() + STOP_WAIT, LEFT_MAX));
        self.settle_left();
        match how {
            Close::Withdraw => {
                // Also one that was to be let go for a newer: that is withdrawn now, and it may
                // announce once more when it wakes.
                for l in self.left.iter_mut().filter(|l| l.id == id) {
                    l.then = Then::Withdraw;
                }
                for mut s in session.into_iter().chain(self.parked.remove(&id)) {
                    s.withdraw();
                }
                self.lines_parked.remove(&id);
                if let Some(listing) = self.listing.as_mut() {
                    listing.unlist(id);
                }
            }
            Close::LeaveAnnounced => {
                if let Some(session) = session {
                    self.park(id, session);
                }
            }
        }
    }

    fn input_gaps(&self) -> (u64, u64) {
        self.gaps.totals()
    }

    fn reports(&mut self) -> Vec<(u32, SendReport)> {
        self.look_for_gaps();
        self.settle_left();
        let announced = self.running.iter().filter(|(_, r)| r.has_announced());
        for id in announced.map(|(id, _)| *id).collect::<Vec<u32>>() {
            self.let_go_left(id);
        }
        let mut reports = Vec::with_capacity(self.running.len());
        for (id, r) in self.running.iter_mut() {
            r.settle();
            let s = &r.shared;
            if r.thread.is_finished() {
                let died = s
                    .died
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                reports.push((
                    *id,
                    SendReport {
                        open: false,
                        sent: s.sent.load(Ordering::Relaxed),
                        failed: s.failed.load(Ordering::Relaxed),
                        resyncs: s.resyncs.load(Ordering::Relaxed),
                        source_gaps: s.gaps.load(Ordering::Relaxed),
                        late: s.late.load(Ordering::Relaxed),
                        sdp: None,
                        died: Some(died.unwrap_or_else(|| "the send thread ended".to_string())),
                        generation: r.generation,
                    },
                ));
                continue;
            }
            // The session announces a new version when the grandmaster changes; the
            // description reported follows it here, on the engine thread (Paradiso builds its
            // own on the send thread).
            let changes = s.grandmaster_changes.load(Ordering::Relaxed);
            if changes != r.grandmaster_changes {
                r.grandmaster_changes = changes;
                let grandmaster = r.ptp.as_ref().and_then(|p| p.status().grandmaster());
                if grandmaster.is_some_and(|g| r.stream.follow_grandmaster(g)) {
                    r.sdp = described(&r.stream);
                }
            }
            // A new description, once the send thread has taken it: what is reported follows.
            let descriptions = s.descriptions.load(Ordering::Acquire);
            if descriptions != r.descriptions {
                r.descriptions = descriptions;
                let version = s.described_version.load(Ordering::Relaxed);
                r.stream.session_version = r.stream.session_version.max(version);
                if let Some(name) = r.described_name.take() {
                    r.stream.name = name;
                }
                r.sdp = described(&r.stream);
            }
            // The listing serves what SAP announces, re-served at each new version.
            let texts = s.announced_texts.load(Ordering::Acquire);
            if texts != r.announced_texts {
                r.announced_texts = texts;
                if let Some(listing) = self.listing.as_mut() {
                    let text = s
                        .announced_text
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .clone();
                    listing.update(*id, &text);
                }
            }
            reports.push((
                *id,
                SendReport {
                    open: true,
                    sent: s.sent.load(Ordering::Relaxed),
                    failed: s.failed.load(Ordering::Relaxed),
                    resyncs: s.resyncs.load(Ordering::Relaxed),
                    source_gaps: s.gaps.load(Ordering::Relaxed),
                    late: s.late.load(Ordering::Relaxed),
                    sdp: Some(r.sdp.clone()),
                    died: None,
                    generation: r.generation,
                },
            ));
        }
        reports
    }

    fn set_taps(&mut self, line: u32, taps: Vec<Option<Tap>>) -> Result<(), String> {
        let relay = self.running.get(&line).and_then(|r| r.relay.as_ref());
        let relay = relay.ok_or("the line has no path")?;
        relay.set(taps).map_err(|e| e.to_string())
    }

    fn relayed(&mut self) -> Vec<(u32, u64, Vec<RelayCounts>)> {
        let lines = self.running.iter().filter(|(_, r)| !r.thread.is_finished());
        let lines = lines.filter_map(|(id, r)| Some((*id, r.generation, r.relay.as_ref()?)));
        lines
            .map(|(id, generation, relay)| {
                relay.collect();
                (id, generation, relay.counts())
            })
            .collect()
    }

    fn reopen_source(&mut self) {
        self.source = None;
        self.source_error = None;
    }

    fn release_source(&mut self) {
        // Dropping the input stops its IO; a send still closing reads its last captured audio.
        self.source = None;
        self.source_error = None;
        self.released = true;
    }

    fn known_inputs(&self) -> Option<usize> {
        self.known_inputs
    }

    fn level_points(&self, points: &mut Points) {
        let input = self.source.as_ref().and_then(|s| s.input_point());
        points.inputs = input.map(|p| (self.source_number, p));
        // (A Dante output block is no endpoint: its ID says nothing to a controller.)
        points.sends = self
            .running
            .iter()
            .filter(|(_, r)| r.relay.is_none())
            .map(|(id, r)| (*id, r.levels.clone()))
            .collect();
    }

    fn take_lines(&mut self) -> Vec<Line> {
        let mut lines = std::mem::take(&mut self.lines);
        let gap = self.gap_line.take();
        lines.extend(gap.map(|l| entry!(Warn, Sound, "{}", line::Built(l))));
        let listed = self.listing.iter_mut().flat_map(Listing::take_lines);
        lines.extend(listed.map(|l| Line::from(l).of(Area::Discovery)));
        lines
    }

    fn check_source(&mut self, open: bool) -> SourceCheck {
        let mut check = SourceCheck::default();
        if let Some(why) = self.source.as_ref().and_then(|s| s.failed()) {
            self.source = None;
            self.source_error = Some(why.clone());
            check.lost = Some(why);
        }
        if self.source.is_none() && open {
            match (self.open_source)() {
                Ok(source) => {
                    self.source = Some(source);
                    self.source_number += 1;
                    self.source_error = None;
                    check.opened = true;
                }
                Err(e) => self.source_error = Some(e),
            }
        }
        check.channels = self.source.as_ref().map(|s| s.channels());
        let delay = self.source.as_ref().and_then(|s| s.delay_ms());
        check.delay_us = delay.map(|ms| (ms * 1000.0).round() as u32);
        check.error = self.source_error.clone().filter(|_| self.source.is_none());
        check
    }

    fn stop_all(&mut self) {
        // Every thread is told first, so that the sends stop together.
        for r in self.running.values() {
            r.shared.stop.store(true, Ordering::Relaxed);
        }
        let running = std::mem::take(&mut self.running);
        // At the engine's stop none is waited for beyond that: the program may end.
        let by = Instant::now() + STOP_WAIT;
        for (id, r) in running {
            let line = r.relay.is_some();
            if let Some(mut session) = self.stop(id, r, by, usize::MAX) {
                // A line stays announced: a receiver may drop its subscription to one withdrawn,
                // and this computer, or another of its system, sends it again.
                match line {
                    true => session.leave_announced(),
                    false => session.withdraw(),
                }
            }
        }
        if let Some(listing) = self.listing.as_mut() {
            listing.unlist_all();
        }
        for (id, mut session) in std::mem::take(&mut self.parked) {
            match self.lines_parked.contains(&id) {
                true => session.leave_announced(),
                false => session.withdraw(),
            }
        }
        for l in &mut self.left {
            l.then = match self.lines_parked.contains(&l.id) {
                true => Then::LetGo,
                false => Then::Withdraw,
            };
        }
        self.settle_left();
    }
}

impl Drop for SessionSends {
    fn drop(&mut self) {
        self.stop_all();
        for l in &self.left {
            l.shared.forgotten.store(true, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use crate::discover::{Discover, SapOnly};
    use anyway_stream::browse::{SessionKey, StreamEvent};
    use anyway_stream::clock::MediaClock;
    use anyway_stream::net;
    use anyway_stream::send_session::PacketSource;

    use super::*;
    use crate::source::ToneSource;

    const DEADLINE: Duration = Duration::from_secs(10);

    /// The interface every test here opens sockets on: loopback (127.0.0.1), never a real
    /// interface; None, with a message on stderr, where multicast out of loopback is not heard.
    fn interface() -> Option<Ipv4Addr> {
        crate::discover::loopback()
    }

    fn tone(channels: usize) -> SourceOpener {
        let tone = ToneSource::new(channels);
        Box::new(move || Ok(Box::new(tone.clone()) as Box<dyn SoundSource>))
    }

    fn spec(id: u32, session_id: u64, last: u8, generation: u64) -> SendSpec {
        SendSpec {
            id,
            name: format!("anyway-route send runner {session_id}"),
            uid: "0123456789abcdef0123456789abcdef".to_string(),
            session_id,
            group: Ipv4Addr::new(239, 69, 250, last),
            port: 5004,
            feed: Feed::Inputs(vec![2, 1]),
            clock: SendClock::Own,
            generation,
        }
    }

    fn report(sends: &mut SessionSends, id: u32) -> SendReport {
        let reports = sends.reports();
        reports
            .into_iter()
            .find(|(i, _)| *i == id)
            .map(|(_, r)| r)
            .unwrap_or_else(|| panic!("no report for {id}"))
    }

    /// Waits until packets leave.
    fn until_sent(sends: &mut SessionSends, id: u32) -> SendReport {
        let began = Instant::now();
        loop {
            let r = report(sends, id);
            if r.sent > 0 {
                return r;
            }
            assert!(began.elapsed() < DEADLINE, "nothing sent: {r:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Waits until the send has announced itself and its parked predecessor is let go.
    fn until_announced(sends: &mut SessionSends, id: u32) {
        let began = Instant::now();
        while sends.is_parked(id) {
            let r = report(sends, id);
            assert!(began.elapsed() < DEADLINE, "never announced: {r:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// What a browser on `interface` sees of one session in `wait`.
    fn watch(browser: &mut SapOnly, key: &SessionKey, wait: Duration) -> (usize, usize) {
        let (mut found, mut lost) = (0, 0);
        let began = Instant::now();
        let mut events = Vec::new();
        while began.elapsed() < wait {
            events.clear();
            browser.poll(&mut events).unwrap();
            for e in &events {
                match e {
                    StreamEvent::Found { key: k, .. } if k == key => found += 1,
                    StreamEvent::Lost { key: k, .. } if k == key => lost += 1,
                    _ => {}
                }
            }
        }
        (found, lost)
    }

    #[test]
    fn a_send_carries_its_spec_and_reports_its_packets() {
        let Some(interface) = interface() else { return };
        let mut sends = SessionSends::new(interface, tone(2));
        let check = sends.check_source(true);
        assert!(check.opened && check.channels == Some(2), "{check:?}");
        assert_eq!(check.delay_us, None, "a tone captures nothing");
        let s = spec(1, 4_000_001, 1, 1);
        sends.open(&s, None).unwrap();
        let r = until_sent(&mut sends, 1);
        assert!(r.open && r.died.is_none() && r.generation == 1, "{r:?}");
        let sdp = r.sdp.expect("a description");
        assert!(sdp.contains("o=- 4000001 "), "{sdp}");
        assert!(sdp.contains("c=IN IP4 239.69.250.1/"), "{sdp}");
        assert!(sdp.contains("s=anyway-route send runner 4000001"), "{sdp}");
        assert!(sdp.contains("L24/48000/2"), "{sdp}");
        sends.close(1, Close::Withdraw);
        assert!(sends.reports().is_empty());
        assert!(!sends.is_parked(1));
    }

    #[test]
    fn a_send_to_a_unicast_address_reaches_it_described_with_no_ttl() {
        let Some(interface) = interface() else { return };
        let phone = std::net::UdpSocket::bind((interface, 0)).unwrap();
        phone
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let port = phone.local_addr().unwrap().port();
        let mut sends = SessionSends::new(interface, tone(2));
        sends.check_source(true);
        let s = SendSpec {
            group: interface,
            port,
            ..spec(1, 4_000_009, 1, 1)
        };
        sends.open(&s, None).unwrap();
        let r = until_sent(&mut sends, 1);
        let sdp = r.sdp.expect("a description");
        let c = format!("c=IN IP4 {interface}\r\n");
        assert_eq!(sdp.matches(&c).count(), 2, "{sdp}");
        assert!(sdp.contains(&format!("m=audio {port} ")), "{sdp}");
        // The RTP itself, at the address and port: version 2.
        let mut packet = [0u8; 1500];
        let (n, _) = phone
            .recv_from(&mut packet)
            .expect("a packet to the address");
        assert!(
            n > 12 && packet[0] >> 6 == 2,
            "{n} bytes: {:?}",
            &packet[..n.min(16)]
        );
        sends.close(1, Close::Withdraw);
    }

    #[test]
    fn close_withdraws_and_reopen_leaves_announced() {
        let Some(interface) = interface() else { return };
        let mut browser = match SapOnly::start(interface) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("no SAP: {e}: skipped");
                return;
            }
        };
        let mut sends = SessionSends::new(interface, tone(2));
        sends.check_source(true);
        let key = SessionKey::Sap {
            origin: interface.into(),
            session_id: 4_000_002,
        };
        sends.open(&spec(1, 4_000_002, 2, 1), None).unwrap();
        until_sent(&mut sends, 1);
        let (found, lost) = watch(&mut browser, &key, Duration::from_millis(1_500));
        assert!(found >= 1 && lost == 0, "found {found}, lost {lost}");

        // LeaveAnnounced: parked, still listed; the reopen replaces it with no Lost.
        sends.close(1, Close::LeaveAnnounced);
        assert!(!sends.is_open(1) && sends.is_parked(1));
        assert!(sends.reports().is_empty(), "a parked send is not open");
        let mut renamed = spec(1, 4_000_002, 2, 2);
        renamed.name = "anyway-route send runner renamed".to_string();
        sends.open(&renamed, None).unwrap();
        assert!(sends.is_open(1));
        let r = until_sent(&mut sends, 1);
        assert_eq!(r.generation, 2);
        // Announced: the old session is let go at the next report. Not at the first packet: a
        // first packet that is a resync (a send thread started late, under load) announces
        // nothing, and the thread can send between a report's look at its announcement and
        // its count of packets.
        until_announced(&mut sends, 1);
        let (_, lost) = watch(&mut browser, &key, Duration::from_millis(1_500));
        assert_eq!(lost, 0, "the reopen withdrew the session");

        // Withdraw: the browser sees it go at once, not at a time-out.
        sends.close(1, Close::Withdraw);
        let (_, lost) = watch(&mut browser, &key, Duration::from_millis(1_000));
        assert_eq!(lost, 1, "not withdrawn");

        // Withdrawing again, or a send never opened, is nothing.
        sends.close(1, Close::Withdraw);
        sends.close(9, Close::Withdraw);
        sends.close(9, Close::LeaveAnnounced);
        assert!(sends.reports().is_empty());
    }

    #[test]
    fn a_withdraw_after_a_leave_announced_takes_the_parked_announcement_down() {
        let Some(interface) = interface() else { return };
        let mut browser = match SapOnly::start(interface) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("no SAP: {e}: skipped");
                return;
            }
        };
        let mut sends = SessionSends::new(interface, tone(2));
        sends.check_source(true);
        let key = SessionKey::Sap {
            origin: interface.into(),
            session_id: 4_000_003,
        };
        sends.open(&spec(1, 4_000_003, 3, 1), None).unwrap();
        until_sent(&mut sends, 1);
        sends.close(1, Close::LeaveAnnounced);
        let (found, lost) = watch(&mut browser, &key, Duration::from_millis(1_500));
        assert!(found >= 1 && lost == 0, "found {found}, lost {lost}");
        // A failed send waits to retry with its announcement up; a disable then withdraws it.
        sends.close(1, Close::Withdraw);
        assert!(!sends.is_parked(1));
        let (_, lost) = watch(&mut browser, &key, Duration::from_millis(1_000));
        assert_eq!(lost, 1, "the parked announcement was not withdrawn");
    }

    /// Each input picked is a level that says which input and which frame it is.
    struct Stamps(Vec<u16>);

    impl PacketSource for Stamps {
        fn fill(&mut self, frame: i64, _: &ClockModel, _: &MediaClock, s: &mut [f32]) -> i64 {
            let n = self.0.len();
            for (f, at) in s.chunks_exact_mut(n).enumerate() {
                for (c, input) in at.iter_mut().zip(&self.0) {
                    *c = f32::from(*input + 1) + (frame + f as i64) as f32 * 1e-4;
                }
            }
            frame
        }
    }

    impl SendFeed for Stamps {}

    /// A channel taken out is silence, and every other is what it was, sample for sample.
    #[test]
    fn a_channel_with_no_input_is_silent_and_the_others_keep_their_numbers() {
        let model = ClockModel::fixed(0, 0);
        let media = MediaClock {
            sample_rate: 48_000,
            offset: 0,
        };
        for picked in [
            vec![3, 0, 5, 6],
            vec![0, 2],
            vec![1, 0, 0, 9],
            vec![4, 2, 0],
        ] {
            let whole: Vec<u16> = picked.iter().map(|s| s.max(&1) - 1).collect();
            let mut all = Stamps(whole);
            let inputs = picked.iter().filter_map(|s| s.checked_sub(1)).collect();
            let mut gapped = Gapped::new(Box::new(Stamps(inputs)), &picked);
            let n = picked.len();
            for (frame, frames) in [(0, 48), (48, 48), (96, 192), (288, 1)] {
                let (mut want, mut got) = (vec![0.0; frames * n], vec![9.0; frames * n]);
                all.fill(frame, &model, &media, &mut want);
                assert_eq!(gapped.fill(frame, &model, &media, &mut got), frame);
                for (k, (w, g)) in want.iter().zip(&got).enumerate() {
                    let w = if picked[k % n] == 0 { 0.0 } else { *w };
                    assert_eq!(*g, w, "{picked:?}: sample {k} of frame {frame}");
                }
            }
        }
    }

    /// What those that hear a send here read is what the send went out with, gap and all, at the
    /// frame it was taken; and with nobody to hear it nothing is kept.
    #[test]
    fn what_a_send_fills_is_what_is_heard_of_it_here() {
        let model = ClockModel::fixed(0, 0);
        let media = MediaClock {
            sample_rate: 48_000,
            offset: 0,
        };
        let slot = HearSlot::new();
        let picked = vec![3, 0, 5];
        let inner = Gapped::new(Box::new(Stamps(vec![2, 4])), &picked);
        let mut tee = Tee {
            feed: Box::new(inner),
            slot: slot.clone(),
        };
        let mut sent = vec![0.0; 48 * 3];
        // Nobody hears: it goes out as it did.
        tee.fill(0, &model, &media, &mut sent);
        assert_eq!(slot.last_ns(), None);
        let mut reader = slot.join(48_000, 3).unwrap();
        let first = tee.fill(48, &model, &media, &mut sent);
        let mut heard = vec![9.0; 48 * 3];
        reader.read(first as u32, &mut heard);
        assert_eq!(heard, sent);
        assert!(heard.chunks(3).all(|f| f[1] == 0.0 && f[0] != 0.0));
        assert!(slot.last_ns().is_some());
    }

    /// A source whose feeds of input 1 panic at their tenth packet.
    struct Panicky;

    struct PanickyFeed(Option<u32>);

    impl PacketSource for PanickyFeed {
        fn fill(&mut self, frame: i64, _: &ClockModel, _: &MediaClock, s: &mut [f32]) -> i64 {
            if let Some(n) = self.0.as_mut() {
                *n += 1;
                if *n == 10 {
                    panic!("a test fault in a feed");
                }
            }
            s.fill(0.0);
            frame
        }
    }

    impl SendFeed for PanickyFeed {}

    impl SoundSource for Panicky {
        fn channels(&self) -> usize {
            2
        }
        fn failed(&self) -> Option<String> {
            None
        }
        fn packet_source(&mut self, pick: &[u16]) -> Result<Box<dyn SendFeed>, String> {
            Ok(Box::new(PanickyFeed((pick[0] == 0).then_some(0))))
        }
    }

    #[test]
    fn a_panicking_send_thread_is_reported_died() {
        let Some(interface) = interface() else { return };
        let mut sends = SessionSends::new(
            interface,
            Box::new(|| Ok(Box::new(Panicky) as Box<dyn SoundSource>)),
        );
        sends.check_source(true);
        let mut faulty = spec(1, 4_000_004, 4, 1);
        faulty.feed = Feed::Inputs(vec![1, 2]);
        sends.open(&faulty, None).unwrap();
        // A second send, on a sound feed, is not touched by the first's fault.
        let mut sound = spec(2, 4_000_014, 14, 1);
        sound.feed = Feed::Inputs(vec![2, 2]);
        sends.open(&sound, None).unwrap();
        let began = Instant::now();
        let died = loop {
            let r = report(&mut sends, 1);
            if !r.open {
                break r;
            }
            assert!(began.elapsed() < DEADLINE, "never died");
            std::thread::sleep(Duration::from_millis(10));
        };
        let why = died.died.clone().expect("a reason");
        assert!(why.contains("a test fault in a feed"), "{why}");
        assert_eq!(died.generation, 1);
        assert!(died.sent >= 9, "{died:?}");
        // The machine closes it LeaveAnnounced: the session came back and is parked.
        sends.close(1, Close::LeaveAnnounced);
        assert!(sends.is_parked(1));
        sends.close(1, Close::Withdraw);
        assert!(!sends.is_parked(1));
        let before = report(&mut sends, 2).sent;
        std::thread::sleep(Duration::from_millis(50));
        let after = report(&mut sends, 2);
        assert!(after.open && after.died.is_none(), "{after:?}");
        assert!(after.sent > before, "the other send stopped too");
        sends.stop_all();
        assert!(sends.reports().is_empty());
    }

    /// A source whose feeds of input 1 wait at a gate while it is shut; how many wait there.
    #[derive(Clone, Default)]
    struct Gate(Arc<(AtomicBool, AtomicU64)>);

    impl Gate {
        fn shut(&self, shut: bool) {
            self.0 .0.store(shut, Ordering::Release);
        }

        fn until_waiting(&self, n: u64) {
            let began = Instant::now();
            while self.0 .1.load(Ordering::Acquire) != n {
                assert!(began.elapsed() < DEADLINE, "never {n} at the gate");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        fn sends(&self, interface: Ipv4Addr) -> SessionSends {
            let gate = self.clone();
            let open = move || Ok(Box::new(gate.clone()) as Box<dyn SoundSource>);
            let mut sends = SessionSends::new(interface, Box::new(open));
            sends.check_source(true);
            sends
        }
    }

    struct GateFeed(Option<Gate>);

    impl PacketSource for GateFeed {
        fn fill(&mut self, frame: i64, _: &ClockModel, _: &MediaClock, s: &mut [f32]) -> i64 {
            if let Some(Gate(g)) = self.0.as_ref().filter(|g| g.0 .0.load(Ordering::Acquire)) {
                g.1.fetch_add(1, Ordering::AcqRel);
                while g.0.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                g.1.fetch_sub(1, Ordering::AcqRel);
            }
            s.fill(0.0);
            frame
        }
    }

    impl SendFeed for GateFeed {}

    impl SoundSource for Gate {
        fn channels(&self) -> usize {
            2
        }
        fn failed(&self) -> Option<String> {
            None
        }
        fn packet_source(&mut self, pick: &[u16]) -> Result<Box<dyn SendFeed>, String> {
            Ok(Box::new(GateFeed((pick[0] == 0).then(|| self.clone()))))
        }
    }

    /// Of input 1, which goes through the gate.
    fn gated(id: u32, session_id: u64, last: u8, generation: u64) -> SendSpec {
        SendSpec {
            feed: Feed::Inputs(vec![1, 2]),
            ..spec(id, session_id, last, generation)
        }
    }

    fn until_none_left(sends: &mut SessionSends) {
        let began = Instant::now();
        while sends.left_behind() > 0 {
            sends.reports();
            assert!(began.elapsed() < DEADLINE, "never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn sap(interface: Ipv4Addr, session_id: u64) -> Option<(SapOnly, SessionKey)> {
        let key = SessionKey::Sap {
            origin: interface.into(),
            session_id,
        };
        match SapOnly::start(interface) {
            Ok(b) => Some((b, key)),
            Err(e) => {
                eprintln!("no SAP: {e}: skipped");
                None
            }
        }
    }

    #[test]
    fn a_send_whose_thread_is_held_is_opened_again_without_it() {
        let Some(interface) = interface() else { return };
        let Some((mut browser, key)) = sap(interface, 4_000_020) else {
            return;
        };
        let gate = Gate::default();
        let mut sends = gate.sends(interface);
        sends.open(&gated(1, 4_000_020, 20, 1), None).unwrap();
        sends.open(&spec(2, 4_000_021, 21, 1), None).unwrap();
        until_sent(&mut sends, 1);
        until_sent(&mut sends, 2);
        let (found, _) = watch(&mut browser, &key, Duration::from_millis(500));
        assert!(found >= 1);
        gate.shut(true);
        gate.until_waiting(1);

        // Closed as the engine closes one that sends nothing: it waits no longer than that.
        let began = Instant::now();
        sends.close(1, Close::LeaveAnnounced);
        let took = began.elapsed();
        assert!(took >= STOP_WAIT && took < 4 * STOP_WAIT, "{took:?}");
        assert_eq!(sends.left_behind(), 1);
        let lines = sends.take_lines();
        assert!(lines[0].contains("was left behind"), "{lines:?}");

        // Opened again, on an input that is not held, it sends, while the old one still stands.
        sends.open(&spec(1, 4_000_020, 20, 2), None).unwrap();
        assert_eq!(until_sent(&mut sends, 1).generation, 2);
        assert_eq!(sends.left_behind(), 1);

        // The old one wakes: it is let go, and takes no announcement down.
        gate.shut(false);
        until_none_left(&mut sends);
        let lines = sends.take_lines();
        assert!(lines[0].contains("has ended, after"), "{lines:?}");
        let (_, lost) = watch(&mut browser, &key, Duration::from_millis(500));
        assert_eq!(lost, 0, "the old thread withdrew the new session");
        assert!(report(&mut sends, 1).open && report(&mut sends, 2).open);
        sends.close(1, Close::Withdraw);
        let (_, lost) = watch(&mut browser, &key, Duration::from_millis(500));
        assert_eq!(lost, 1);
    }

    #[test]
    fn a_send_withdrawn_while_its_thread_is_held_is_withdrawn_when_that_ends() {
        let Some(interface) = interface() else { return };
        let Some((mut browser, key)) = sap(interface, 4_000_022) else {
            return;
        };
        let gate = Gate::default();
        let mut sends = gate.sends(interface);
        sends.open(&gated(1, 4_000_022, 22, 1), None).unwrap();
        until_sent(&mut sends, 1);
        gate.shut(true);
        gate.until_waiting(1);
        // Closed as failed first, then switched off.
        sends.close(1, Close::LeaveAnnounced);
        sends.close(1, Close::Withdraw);
        let (found, lost) = watch(&mut browser, &key, Duration::from_millis(300));
        assert!(found >= 1 && lost == 0, "found {found}, lost {lost}");
        gate.shut(false);
        until_none_left(&mut sends);
        assert!(!sends.is_parked(1));
        let (_, lost) = watch(&mut browser, &key, Duration::from_millis(500));
        assert_eq!(lost, 1, "not withdrawn");
    }

    #[test]
    fn one_that_ends_before_the_new_one_opens_is_parked_as_if_it_had_ended_at_once() {
        let Some(interface) = interface() else { return };
        let gate = Gate::default();
        let mut sends = gate.sends(interface);
        sends.open(&gated(1, 4_000_023, 23, 1), None).unwrap();
        until_sent(&mut sends, 1);
        gate.shut(true);
        gate.until_waiting(1);
        sends.close(1, Close::LeaveAnnounced);
        assert!(!sends.is_parked(1));
        gate.shut(false);
        until_none_left(&mut sends);
        assert!(sends.is_parked(1));
        sends.open(&spec(1, 4_000_023, 23, 2), None).unwrap();
        until_sent(&mut sends, 1);
        until_announced(&mut sends, 1);
    }

    #[test]
    fn a_third_waits_no_longer_than_until_there_is_room() {
        let Some(interface) = interface() else { return };
        let (first, third) = (Gate::default(), Gate::default());
        // The sends of input 1 go through the first gate, those of input 2 through the other.
        let mut sends = first.sends(interface);
        for id in 1..=2 {
            let s = gated(id, 4_000_050 + u64::from(id), 50 + id as u8, 1);
            sends.open(&s, None).unwrap();
        }
        let other = third.clone();
        sends.open_source = Box::new(move || Ok(Box::new(other.clone()) as Box<dyn SoundSource>));
        sends.reopen_source();
        sends.check_source(true);
        sends.open(&gated(3, 4_000_053, 53, 1), None).unwrap();
        for id in 1..=3 {
            until_sent(&mut sends, id);
        }
        first.shut(true);
        third.shut(true);
        first.until_waiting(2);
        third.until_waiting(1);
        sends.close(1, Close::LeaveAnnounced);
        sends.close(2, Close::LeaveAnnounced);
        assert_eq!(sends.left_behind(), LEFT_MAX);
        let opener = first.clone();
        let opens = std::thread::spawn(move || {
            std::thread::sleep(2 * STOP_WAIT);
            opener.shut(false);
        });
        let began = Instant::now();
        // The third stays held until the close has returned (or, were the close to wait for it,
        // until the deadline): with the two gone there is room to leave it behind. How long the
        // close takes on a busy machine is no part of the claim; that it does not wait for the
        // third's gate is.
        let third_opens = third.clone();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let late = std::thread::spawn(move || {
            let _ = released.recv_timeout(DEADLINE);
            third_opens.shut(false);
        });
        sends.close(3, Close::LeaveAnnounced);
        let took = began.elapsed();
        assert_eq!(sends.left_behind(), 1, "the third was waited for: {took:?}");
        assert!(took < DEADLINE, "{took:?}");
        release.send(()).unwrap();
        opens.join().unwrap();
        late.join().unwrap();
        until_none_left(&mut sends);
    }

    #[test]
    fn a_send_switched_off_takes_down_what_an_older_thread_may_announce_yet() {
        let Some(interface) = interface() else { return };
        let gate = Gate::default();
        let mut sends = gate.sends(interface);
        sends.open(&gated(1, 4_000_054, 54, 1), None).unwrap();
        until_sent(&mut sends, 1);
        gate.shut(true);
        gate.until_waiting(1);
        sends.close(1, Close::LeaveAnnounced);
        // A new one has announced itself, so the old one is to be let go.
        sends.open(&spec(1, 4_000_054, 54, 2), None).unwrap();
        until_sent(&mut sends, 1);
        let began = Instant::now();
        while sends.left[0].then != Then::LetGo {
            sends.reports();
            assert!(began.elapsed() < DEADLINE);
        }
        // Switched off: nobody stands for it any more. Opened again: somebody will.
        sends.close(1, Close::Withdraw);
        assert!(sends.left[0].then == Then::Withdraw);
        sends.open(&spec(1, 4_000_054, 54, 3), None).unwrap();
        assert!(sends.left[0].then == Then::Stands);
        sends.stop_all();
        assert!(sends.left[0].then == Then::Withdraw);
        gate.shut(false);
        until_none_left(&mut sends);
    }

    #[test]
    fn two_are_left_behind_and_a_third_is_waited_for_but_not_at_the_stop() {
        let Some(interface) = interface() else { return };
        let gate = Gate::default();
        let mut sends = gate.sends(interface);
        for id in 1..=4 {
            let last = 23 + id as u8;
            let s = gated(id, 4_000_023 + u64::from(id), last, 1);
            sends.open(&s, None).unwrap();
            until_sent(&mut sends, id);
        }
        gate.shut(true);
        gate.until_waiting(4);
        sends.close(1, Close::LeaveAnnounced);
        sends.close(2, Close::LeaveAnnounced);
        assert_eq!(sends.left_behind(), LEFT_MAX);
        // The third holds its caller, as every one did before, until the gate opens.
        let opener = gate.clone();
        let opens = std::thread::spawn(move || {
            std::thread::sleep(3 * STOP_WAIT);
            opener.shut(false);
        });
        let began = Instant::now();
        sends.close(3, Close::LeaveAnnounced);
        assert!(began.elapsed() > 2 * STOP_WAIT, "{:?}", began.elapsed());
        opens.join().unwrap();
        until_none_left(&mut sends);

        // At the engine's stop, all held: one wait for all, and it ends.
        for id in 1..=3 {
            let last = 23 + id as u8;
            let s = gated(id, 4_000_023 + u64::from(id), last, 2);
            sends.open(&s, None).unwrap();
            until_sent(&mut sends, id);
        }
        gate.shut(true);
        gate.until_waiting(4);
        let began = Instant::now();
        sends.stop_all();
        assert!(began.elapsed() < 4 * STOP_WAIT, "{:?}", began.elapsed());
        assert_eq!(sends.left_behind(), 4);
        drop(sends);
        gate.shut(false);
        gate.until_waiting(0);
    }

    #[test]
    fn an_open_without_a_source_or_beyond_it_is_refused() {
        let Some(interface) = interface() else { return };
        let mut sends = SessionSends::new(interface, Box::new(|| Err("no such device".into())));
        let check = sends.check_source(false);
        assert_eq!(check, SourceCheck::default(), "opened when not asked");
        let check = sends.check_source(true);
        assert_eq!(check.channels, None);
        assert_eq!(check.error.as_deref(), Some("no such device"));
        assert_eq!(
            sends.open(&spec(1, 4_000_005, 5, 1), None),
            Err("no input device".to_string())
        );
        let mut sends = SessionSends::new(interface, tone(1));
        sends.check_source(true);
        let refused = sends.open(&spec(1, 4_000_005, 5, 1), None).unwrap_err();
        assert!(refused.contains("input 2"), "{refused}");
        // A PTP-timed send with no service is refused, not sent on a clock it was not given.
        let mut timed = spec(1, 4_000_005, 5, 1);
        timed.feed = Feed::Inputs(vec![1]);
        timed.clock = SendClock::Ptp { domain: 0 };
        assert_eq!(
            sends.open(&timed, None),
            Err("no PTP clock service".to_string())
        );
        assert!(sends.reports().is_empty());
    }

    #[test]
    fn a_failed_source_is_let_go_and_opened_again() {
        let Some(interface) = interface() else { return };
        let first = ToneSource::new(2);
        let calls = Arc::new(AtomicU64::new(0));
        let opener: SourceOpener = {
            let (first, calls) = (first.clone(), calls.clone());
            Box::new(move || match calls.fetch_add(1, Ordering::Relaxed) {
                0 => Ok(Box::new(first.clone()) as Box<dyn SoundSource>),
                1 => Err("not there yet".to_string()),
                _ => Ok(Box::new(ToneSource::new(6)) as Box<dyn SoundSource>),
            })
        };
        let mut sends = SessionSends::new(interface, opener);
        assert_eq!(sends.check_source(true).channels, Some(2));
        assert_eq!(
            sends.check_source(true),
            SourceCheck {
                channels: Some(2),
                ..SourceCheck::default()
            },
            "a healthy source is kept"
        );
        first.fail("unplugged");
        let lost = sends.check_source(false);
        assert_eq!(lost.lost.as_deref(), Some("unplugged"));
        assert_eq!(lost.channels, None);
        let missing = sends.check_source(true);
        assert_eq!(missing.error.as_deref(), Some("not there yet"));
        let back = sends.check_source(true);
        assert!(back.opened && back.channels == Some(6) && back.error.is_none());
        assert_eq!(calls.load(Ordering::Relaxed), 3);
    }

    /// A source that says when it is dropped: a device's input whose IO has stopped.
    struct Dropping(Arc<AtomicU64>);

    impl SoundSource for Dropping {
        fn channels(&self) -> usize {
            2
        }
        fn failed(&self) -> Option<String> {
            None
        }
        fn packet_source(&mut self, _: &[u16]) -> Result<Box<dyn SendFeed>, String> {
            Err("not in this test".to_string())
        }
    }

    impl Drop for Dropping {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Released, the input device is dropped (its IO stops) and nothing opens it until a look
    /// that may open; that look opens it again.
    #[test]
    fn a_released_source_is_dropped_and_opened_again_only_when_asked() {
        let Some(interface) = interface() else { return };
        let (opens, drops) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let opener: SourceOpener = {
            let (opens, drops) = (opens.clone(), drops.clone());
            Box::new(move || {
                opens.fetch_add(1, Ordering::Relaxed);
                Ok(Box::new(Dropping(drops.clone())) as Box<dyn SoundSource>)
            })
        };
        let mut sends = SessionSends::new(interface, opener);
        assert_eq!(sends.check_source(true).channels, Some(2));
        sends.release_source();
        assert_eq!(drops.load(Ordering::Relaxed), 1, "dropped at the release");
        assert_eq!(sends.check_source(false).channels, None);
        assert_eq!(opens.load(Ordering::Relaxed), 1, "not opened unasked");
        let back = sends.check_source(true);
        assert!(back.opened && back.channels == Some(2));
        assert_eq!(opens.load(Ordering::Relaxed), 2);
    }

    /// A send opened while the source is released (enabled between the engine's look at the
    /// source and its opens) opens the source itself rather than failing.
    #[test]
    fn a_send_opened_while_the_source_is_released_opens_it_again() {
        let Some(interface) = interface() else { return };
        let opens = Arc::new(AtomicU64::new(0));
        let opener: SourceOpener = {
            let opens = opens.clone();
            Box::new(move || {
                opens.fetch_add(1, Ordering::Relaxed);
                Ok(Box::new(ToneSource::new(2)) as Box<dyn SoundSource>)
            })
        };
        let mut sends = SessionSends::new(interface, opener);
        assert_eq!(sends.check_source(true).channels, Some(2));
        sends.release_source();
        let mut s = spec(1, 4_000_011, 5, 1);
        s.feed = Feed::Inputs(vec![1]);
        assert_eq!(sends.open(&s, None), Ok(()));
        assert_eq!(opens.load(Ordering::Relaxed), 2);
        assert_eq!(sends.check_source(false).channels, Some(2), "held again");
        sends.stop_all();
    }

    /// A missing input device (not one let go of) is not asked for by an open: the engine asks
    /// for it after its own waits, so a failing open does not try the device on every pass.
    #[test]
    fn an_open_does_not_ask_for_a_missing_device() {
        let Some(interface) = interface() else { return };
        let opens = Arc::new(AtomicU64::new(0));
        let opener: SourceOpener = {
            let opens = opens.clone();
            Box::new(move || {
                opens.fetch_add(1, Ordering::Relaxed);
                Err("no such device".to_string())
            })
        };
        let mut sends = SessionSends::new(interface, opener);
        assert_eq!(sends.check_source(true).channels, None);
        let mut s = spec(1, 4_000_012, 5, 1);
        s.feed = Feed::Inputs(vec![1]);
        assert!(sends.open(&s, None).is_err());
        assert!(sends.open(&s, None).is_err());
        assert_eq!(
            opens.load(Ordering::Relaxed),
            1,
            "asked once, by the engine"
        );
        sends.stop_all();
    }

    /// Every SAP packet of one session on the interface: (deletion, hash), in arrival order.
    struct SapLog {
        socket: std::net::UdpSocket,
        session_id: u64,
        seen: Vec<(bool, u16)>,
    }

    impl SapLog {
        fn listen(interface: Ipv4Addr, session_id: u64) -> SapLog {
            use anyway_stream::proto::sap;
            SapLog {
                socket: net::open_receiver(sap::MULTICAST, sap::PORT, interface, true).unwrap(),
                session_id,
                seen: Vec::new(),
            }
        }

        fn during(&mut self, wait: Duration) {
            use anyway_stream::proto::sap::SapPacket;
            let began = Instant::now();
            let mut buf = [0u8; 4096];
            while began.elapsed() < wait {
                let Ok(n) = self.socket.recv(&mut buf) else {
                    continue;
                };
                let Ok(p) = SapPacket::parse(&buf[..n]) else {
                    continue;
                };
                let id = p
                    .payload
                    .lines()
                    .find_map(|l| l.strip_prefix("o=- "))
                    .and_then(|l| l.split_whitespace().next())
                    .and_then(|id| id.parse::<u64>().ok());
                if id == Some(self.session_id) {
                    self.seen.push((p.deletion, p.id_hash));
                }
            }
        }

        /// The hashes announced, in the order first seen.
        fn announced(&self) -> Vec<u16> {
            let mut hashes = Vec::new();
            for &(deletion, hash) in &self.seen {
                if !deletion && !hashes.contains(&hash) {
                    hashes.push(hash);
                }
            }
            hashes
        }

        /// Whether a deletion of `hash` arrived after the first announcement of `after`.
        fn deleted_after(&self, hash: u16, after: u16) -> bool {
            let Some(first) = self.seen.iter().position(|&(d, h)| !d && h == after) else {
                return false;
            };
            self.seen[first..].iter().any(|&(d, h)| d && h == hash)
        }

        fn deleted(&self, hash: u16) -> bool {
            self.seen.iter().any(|&(d, h)| d && h == hash)
        }
    }

    fn sap_or_skip(interface: Ipv4Addr) -> Option<SapOnly> {
        match SapOnly::start(interface) {
            Ok(b) => Some(b),
            Err(e) => {
                eprintln!("no SAP: {e}: skipped");
                None
            }
        }
    }

    #[test]
    fn a_withdraw_right_after_a_reopen_takes_down_the_announcement_that_is_up() {
        let Some(interface) = interface() else { return };
        let Some(mut browser) = sap_or_skip(interface) else {
            return;
        };
        let mut sends = SessionSends::new(interface, tone(2));
        sends.check_source(true);
        let key = SessionKey::Sap {
            origin: interface.into(),
            session_id: 4_000_006,
        };
        sends.open(&spec(1, 4_000_006, 6, 1), None).unwrap();
        until_sent(&mut sends, 1);
        let (found, _) = watch(&mut browser, &key, Duration::from_millis(1_000));
        assert!(found >= 1);
        // A rename and a disable in one pass: the reopen has not announced yet.
        sends.close(1, Close::LeaveAnnounced);
        let mut renamed = spec(1, 4_000_006, 6, 2);
        renamed.name = "anyway-route send runner renamed at once".to_string();
        sends.open(&renamed, None).unwrap();
        sends.close(1, Close::Withdraw);
        assert!(!sends.is_open(1) && !sends.is_parked(1));
        let (_, lost) = watch(&mut browser, &key, Duration::from_millis(1_000));
        assert_eq!(lost, 1, "the announcement that was up was left up");
    }

    /// A source whose feeds of input 2 panic at their first packet.
    struct PanicFirst;

    struct PanicFirstFeed(bool);

    impl PacketSource for PanicFirstFeed {
        fn fill(&mut self, frame: i64, _: &ClockModel, _: &MediaClock, s: &mut [f32]) -> i64 {
            if self.0 {
                panic!("a test fault at the first packet");
            }
            s.fill(0.0);
            frame
        }
    }

    impl SendFeed for PanicFirstFeed {}

    impl SoundSource for PanicFirst {
        fn channels(&self) -> usize {
            2
        }
        fn failed(&self) -> Option<String> {
            None
        }
        fn packet_source(&mut self, pick: &[u16]) -> Result<Box<dyn SendFeed>, String> {
            Ok(Box::new(PanicFirstFeed(pick[0] == 1)))
        }
    }

    #[test]
    fn a_reopen_that_dies_before_announcing_leaves_the_old_announcement_to_withdraw() {
        let Some(interface) = interface() else { return };
        let Some(mut browser) = sap_or_skip(interface) else {
            return;
        };
        let mut sends = SessionSends::new(
            interface,
            Box::new(|| Ok(Box::new(PanicFirst) as Box<dyn SoundSource>)),
        );
        sends.check_source(true);
        let key = SessionKey::Sap {
            origin: interface.into(),
            session_id: 4_000_007,
        };
        let mut first = spec(1, 4_000_007, 7, 1);
        first.feed = Feed::Inputs(vec![1]);
        sends.open(&first, None).unwrap();
        until_sent(&mut sends, 1);
        sends.close(1, Close::LeaveAnnounced);
        let mut repicked = spec(1, 4_000_007, 7, 2);
        repicked.feed = Feed::Inputs(vec![2]);
        sends.open(&repicked, None).unwrap();
        let began = Instant::now();
        while report(&mut sends, 1).open {
            assert!(began.elapsed() < DEADLINE, "never died");
            std::thread::sleep(Duration::from_millis(10));
        }
        // The machine closes the dead path leaving it announced: the old announcement is the
        // one up, and is kept to be withdrawn.
        sends.close(1, Close::LeaveAnnounced);
        assert!(sends.is_parked(1));
        let (found, lost) = watch(&mut browser, &key, Duration::from_millis(1_000));
        assert!(found >= 1 && lost == 0, "found {found}, lost {lost}");
        sends.close(1, Close::Withdraw);
        let (_, lost) = watch(&mut browser, &key, Duration::from_millis(1_000));
        assert_eq!(lost, 1, "the old announcement was left up");
    }

    #[test]
    fn a_rename_lets_the_old_announcement_go_only_once_the_new_one_is_up() {
        let Some(interface) = interface() else { return };
        let mut log = SapLog::listen(interface, 4_000_008);
        let mut sends = SessionSends::new(interface, tone(2));
        sends.check_source(true);
        sends.open(&spec(1, 4_000_008, 8, 1), None).unwrap();
        until_sent(&mut sends, 1);
        log.during(Duration::from_millis(300));
        sends.close(1, Close::LeaveAnnounced);
        let mut renamed = spec(1, 4_000_008, 8, 2);
        renamed.name = "anyway-route send runner renamed later".to_string();
        sends.open(&renamed, None).unwrap();
        // Held while the new session has not announced.
        assert!(sends.is_parked(1), "let go before the new one announced");
        until_sent(&mut sends, 1);
        log.during(Duration::from_millis(500));
        sends.reports();
        assert!(!sends.is_parked(1), "kept after the new one announced");
        sends.close(1, Close::Withdraw);
        log.during(Duration::from_millis(500));
        let hashes = log.announced();
        assert_eq!(hashes.len(), 2, "{:?}", log.seen);
        let (old, new) = (hashes[0], hashes[1]);
        assert!(
            !log.deleted_after(old, new),
            "the old one was withdrawn after the new one announced: {:?}",
            log.seen
        );
        assert!(!log.deleted(old), "{:?}", log.seen);
        assert!(
            log.deleted(new),
            "the new one was not withdrawn: {:?}",
            log.seen
        );
    }

    /// A send is listed the RAVENNA way as it opens, so that a browser that asks finds it with
    /// the description the send reports, without waiting for a SAP announcement; a rename lists
    /// it under the new name; a withdrawal takes the listing down (a goodbye). On loopback, on a
    /// multicast DNS network of the test's own (never port 5353).
    #[test]
    fn a_send_is_listed_the_ravenna_way_found_by_asking_and_unlisted_when_withdrawn() {
        use anyway_dns::driver::{Mdns, MdnsConfig, TestNetwork};
        use anyway_stream::ravenna::{RavennaBrowser, RavennaEvent};

        let Some(interface) = interface() else { return };
        let network = TestNetwork {
            group: Ipv4Addr::new(239, 255, 83, 47),
            port: 40_000 + (std::process::id() % 20_000) as u16,
        };
        // The driver's own host name, as in listing.rs's test.
        let mdns = Mdns::start_for_test(MdnsConfig::default(), network)
            .expect("multicast DNS on loopback");
        let mut sends = SessionSends::new(interface, tone(2));
        sends.set_listing(Listing::start_with(interface, mdns).expect("the describe server"));
        assert!(sends.check_source(true).opened);
        let browser = RavennaBrowser::start_for_test(network).expect("a RAVENNA browser");
        // What SAP announces, to compare the listing's description with.
        let sap_socket = net::open_receiver(
            anyway_stream::proto::sap::MULTICAST,
            anyway_stream::proto::sap::PORT,
            interface,
            true,
        )
        .expect("a member of SAP's group on loopback");
        sap_socket
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let announced = |name: &str| -> String {
            let began = Instant::now();
            let mut buf = [0u8; 4096];
            loop {
                assert!(
                    began.elapsed() < DEADLINE,
                    "the send was not announced over SAP within {DEADLINE:?}"
                );
                let Ok(n) = sap_socket.recv(&mut buf) else {
                    continue;
                };
                let Ok(p) = anyway_stream::proto::sap::SapPacket::parse(&buf[..n]) else {
                    continue;
                };
                if !p.deletion && p.payload.contains(&format!("s={name}\r\n")) {
                    return p.payload.to_string();
                }
            }
        };

        let next = |what: &str| -> RavennaEvent {
            let began = Instant::now();
            loop {
                if let Some(e) = browser.next_event() {
                    return e;
                }
                assert!(
                    began.elapsed() < DEADLINE,
                    "{what}: nothing within {DEADLINE:?}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        };

        let s = spec(1, 4_000_031, 31, 1);
        // A member of the stream's group before the send opens: Windows sends nothing out of
        // loopback to a group no socket on the machine has joined (WSAENETUNREACH), so every
        // packet would fail. The SAP group's member is `sap_socket`, above.
        let _member = net::open_receiver(s.group, s.port, interface, true)
            .expect("a member of the stream's group on loopback");
        sends.open(&s, None).unwrap();
        assert!(sends.is_listed(1));
        until_sent(&mut sends, 1);
        let sap_text = announced(&s.name);
        let RavennaEvent::Added(found) = next("listed") else {
            panic!("not listed first");
        };
        assert_eq!(found.name, s.name);
        // Served as SAP announces it, byte for byte.
        assert_eq!(found.sdp, sap_text);
        assert_eq!(found.streams.len(), 1);
        assert_eq!(found.streams[0].session_id, s.session_id);
        assert!(sends.take_lines().is_empty());

        // Renamed: the old name goes, the new one is listed.
        let mut renamed = s.clone();
        renamed.name = "anyway-route send runner renamed".to_string();
        renamed.generation = 2;
        sends.open(&renamed, None).unwrap();
        let mut seen = Vec::new();
        while seen.len() < 2 {
            seen.push(next("relisted under the new name"));
        }
        assert!(
            seen.iter()
                .any(|e| matches!(e, RavennaEvent::Removed { name, .. } if *name == s.name)),
            "{seen:?}"
        );
        let relisted = seen.iter().find_map(|e| match e {
            RavennaEvent::Added(x) if x.name == renamed.name => Some(x.sdp.clone()),
            _ => None,
        });
        assert_eq!(relisted, Some(announced(&renamed.name)), "{seen:?}");

        sends.close(1, Close::Withdraw);
        assert!(!sends.is_listed(1));
        match next("unlisted") {
            RavennaEvent::Removed { name, .. } => assert_eq!(name, renamed.name),
            other => panic!("not unlisted: {other:?}"),
        }

        // A send to a unicast address (a phone's): opened and sending, never listed.
        let phone = std::net::UdpSocket::bind((interface, 0)).unwrap();
        let to_phone = SendSpec {
            group: interface,
            port: phone.local_addr().unwrap().port(),
            ..spec(2, 4_000_032, 32, 1)
        };
        sends.open(&to_phone, None).unwrap();
        until_sent(&mut sends, 2);
        assert!(sends.is_open(2) && !sends.is_listed(2));
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            browser.next_event().is_none(),
            "the phone's send is not listed"
        );
        sends.close(2, Close::Withdraw);
    }

    /// A block of 8 channels named "Stage amps", labelled "Amp L" and the rest empty, as the core
    /// makes it, and the SAP announcement of its send as it opens.
    fn a_blocks_announcement(last: u8) -> Option<String> {
        use anyway_route_core::dante::document::{Avoid, Document, Id, Most};
        let interface = interface()?;
        let mut n = 0x5eed_u64;
        let mut random = move || {
            n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            n
        };
        let own = Id([1; 16]);
        let mut doc = Document::new(own, "Booth", &mut random);
        let avoid = Avoid {
            groups: Default::default(),
            sessions: Vec::new(),
            name: &|_| None,
        };
        let most = Most {
            audio: 0,
            sources: 0,
            lines: 16,
            bytes: 0,
            blocks: 16,
            channels: 128,
        };
        let home = doc.chain.computers[0].clone();
        let uid = doc.add_block(
            own,
            interface,
            "Stage amps",
            8,
            &home,
            most,
            &avoid,
            &mut random,
        );
        let uid = uid.unwrap();
        doc.set_label(own, uid, 1, "Amp L").unwrap();
        let line = &doc.lines[0];
        let s = SendSpec {
            name: line.name.clone(),
            feed: Feed::Line {
                channels: 8,
                shift_frames: 96,
                ssrc: line.ssrc(),
                origin: interface,
                channel_names: anyway_route_core::send_state::channel_names(line),
                passed_on: String::new(),
            },
            ..spec(1, 4_000_040 + u64::from(last), last, 1)
        };
        let sap = net::open_receiver(
            anyway_stream::proto::sap::MULTICAST,
            anyway_stream::proto::sap::PORT,
            interface,
            true,
        )
        .expect("a member of SAP's group on loopback");
        sap.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let _member = net::open_receiver(s.group, s.port, interface, true).unwrap();
        let mut sends = SessionSends::new(interface, tone(2));
        sends.open(&s, None).unwrap();
        let began = Instant::now();
        let mut buf = [0u8; 4096];
        let text = loop {
            assert!(began.elapsed() < DEADLINE, "the block was not announced");
            let Ok(n) = sap.recv(&mut buf) else { continue };
            let Ok(p) = anyway_stream::proto::sap::SapPacket::parse(&buf[..n]) else {
                continue;
            };
            if !p.deletion && p.payload.contains("s=Stage amps\r\n") {
                break p.payload.to_string();
            }
        };
        sends.close(1, Close::Withdraw);
        Some(text)
    }

    /// A block's session is its name, and its description says what it is, which is how
    /// another system tells it (whole engine: the core's spec, the send, SAP, the reading).
    #[test]
    fn a_blocks_description_has_its_name_and_keywords() {
        use anyway_route_core::dante::document::{is_block, keywords_of, BLOCK_KEYWORDS};
        let Some(text) = a_blocks_announcement(41) else {
            return;
        };
        assert!(text.contains("\r\ns=Stage amps\r\n"), "{text}");
        assert!(text.contains("\r\na=keywds:Anyway out\r\n"), "{text}");
        // Dante Controller does not list a session whose keywords have that word.
        assert!(!BLOCK_KEYWORDS.to_lowercase().contains("dante"));
        let keywords = keywords_of(&text);
        assert_eq!(keywords.as_deref(), Some(BLOCK_KEYWORDS));
        assert!(is_block("Stage amps", keywords.as_deref()));
    }

    /// Where its labels are written ([`LABELS_IN_SDP`]): as a Dante device writes its own, a
    /// channel with no label by its number.
    #[test]
    fn a_blocks_description_has_its_labels() {
        use anyway_route_core::dante::document::LABELS_IN_SDP;
        if !LABELS_IN_SDP {
            return;
        }
        let Some(text) = a_blocks_announcement(42) else {
            return;
        };
        let labels = "\r\ni=8 channels: Amp L, 2, 3, 4, 5, 6, 7, 8\r\n";
        assert!(text.contains(labels), "{text}");
    }

    /// The send thread's copy of the announced text: taken when the engine thread does not hold
    /// it (and counted), refused without waiting when it does, and never grown past its room.
    #[test]
    fn the_announced_text_is_copied_without_waiting_or_growing() {
        let shared = Shared::with_announced("v=0\r\n");
        let room = shared.announced_text.lock().unwrap().capacity();
        assert!(shared.offer_announced("v=0\r\ns=new\r\n"));
        assert_eq!(shared.announced_texts.load(Ordering::Acquire), 1);
        assert_eq!(*shared.announced_text.lock().unwrap(), "v=0\r\ns=new\r\n");
        {
            let _held = shared.announced_text.lock().unwrap();
            assert!(
                !shared.offer_announced("v=0\r\ns=later\r\n"),
                "it waits for nothing"
            );
        }
        assert!(shared.offer_announced(&"x".repeat(room + 1)));
        assert_eq!(
            shared.announced_texts.load(Ordering::Acquire),
            1,
            "too long: not taken"
        );
        assert_eq!(shared.announced_text.lock().unwrap().capacity(), room);
    }
}
