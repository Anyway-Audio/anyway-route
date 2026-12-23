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
//! On a send thread, Anyway Route's own code allocates nothing, takes no lock and prints nothing,
//! except at a caught panic, and a try-lock (it never waits) when the session announces a new
//! version, to copy the announced text for the RAVENNA listing into room made at the open. Paradiso 0.1.0-alpha.4's `SendSession::send_next`, which it calls,
//! does: it builds each SAP announcement in a new buffer (at 1, 2, 4, 8 and 16 s, then every
//! 30 s), locks the PTP service once a second on a send timed by PTP (`status()`, for the
//! grandmaster) and builds a new description when the grandmaster changes, reads the system's
//! sleep states once per process at its first wait, and grows its packet buffer at the first
//! packet. Those are Paradiso's to remove.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use anyway_route_core::send_state::{Close, SendClock, SendReport, SendSpec};
use anyway_stream::clock::ClockModel;
use anyway_stream::net::{local_now_ns, system_tai_ns};
use anyway_stream::proto::sdp::StreamInfo;
use anyway_stream::ptp_service::PtpService;
use anyway_stream::realtime::promote_current_thread;
use anyway_stream::send_session::{SendConfig, SendSession};

use crate::input_gaps::InputGaps;
use crate::levels::{Levels, MeteredFeed, Points};
use crate::listing::Listing;
use crate::source::{SendFeed, SoundSource, SourceOpener};

/// What became of the input device in one look at it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceCheck {
    /// It had failed and was let go, and why.
    pub lost: Option<String>,
    /// One was opened now.
    pub opened: bool,
    /// Its inputs; `None` = there is none.
    pub channels: Option<usize>,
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
    /// Lines for the engine's history since the last call (the RAVENNA listing's).
    fn take_lines(&mut self) -> Vec<String> {
        Vec::new()
    }
}

/// What a send thread and the engine share. The thread writes the counters after each packet;
/// Anyway Route's side of it locks nothing but at a panic, and the announced description when
/// it changes (`announced_text`, a try-lock that never waits).
#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    /// A packet went out with its announcement due: the session has announced itself.
    announced: AtomicBool,
    sent: AtomicU64,
    failed: AtomicU64,
    resyncs: AtomicU64,
    gaps: AtomicU64,
    grandmaster_changes: AtomicU64,
    died: Mutex<Option<String>>,
    /// The description as the session announces it over SAP (`SendSession::description`),
    /// copied by the send thread when it changes into room made at the open: what the RAVENNA
    /// listing serves. Bumped in `announced_texts` after each copy.
    announced_text: Mutex<String>,
    announced_texts: AtomicU64,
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
}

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
    promote_current_thread(1_000_000, 100_000);
    // The announced text changed and is not copied yet.
    let mut text_owed = false;
    while !shared.stop.load(Ordering::Relaxed) {
        let sent = catch_unwind(AssertUnwindSafe(|| session.send_next(&mut *feed)));
        match sent {
            Ok(sent) => {
                if sent.failed {
                    shared.failed.fetch_add(1, Ordering::Relaxed);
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

    /// Stops a send's thread; returns what is announced of it: its session once it has
    /// announced itself (the predecessor let go without a withdrawal), else the predecessor
    /// whose announcement is still the one up. None if neither: a session that ended at a fault
    /// outside the packet loop was dropped then, which withdrew it.
    fn stop(running: Running) -> Option<SendSession> {
        let Running {
            shared,
            thread,
            predecessor,
            ..
        } = running;
        shared.stop.store(true, Ordering::Relaxed);
        let session = thread.join().ok();
        // Joined: whether it announced is final.
        if shared.announced.load(Ordering::Acquire) {
            if let Some(mut old) = predecessor {
                old.leave_announced();
            }
            session
        } else {
            // Never announced: dropping it withdraws nothing.
            drop(session);
            predecessor
        }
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

impl SendPath for SessionSends {
    fn open(&mut self, spec: &SendSpec, ptp: Option<Arc<PtpService>>) -> Result<(), String> {
        if let Some(running) = self.running.remove(&spec.id) {
            if let Some(session) = SessionSends::stop(running) {
                self.park(spec.id, session);
            }
        }
        // Released (no send took it) and a send enabled since the engine last looked: opened
        // here, rather than the send failing until the next pass.
        // Only one let go of: a missing device is asked for by the engine, after its waits.
        if self.source.is_none() && self.released {
            let _ = self.check_source(true);
        }
        let source = self.source.as_mut().ok_or("no input device")?;
        let pick: Vec<u16> = spec.sources.iter().map(|s| s.saturating_sub(1)).collect();
        let (feed, levels) = MeteredFeed::new(source.packet_source(&pick)?, pick.len());
        let channels = u16::try_from(pick.len()).map_err(|_| "too many inputs picked")?;
        let mut config = SendConfig::new(spec.name.clone(), channels);
        config.destination = Some(spec.group);
        config.port = spec.port;
        config.session_id = Some(spec.session_id);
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
        let stream = session.stream().clone();
        let sdp = described(&stream);
        // The text SAP announces, which the listing serves: the session's own rendering (with
        // `ts-refclk`, `ptp=...:traceable` when it is, and the version it announces).
        let announced = session.description().to_string();
        let shared = Arc::new(Shared::with_announced(&announced));
        let thread = {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name(format!("route-send-{}", spec.id))
                .spawn(move || run(session, Box::new(feed), shared))
                .map_err(|e| format!("the send thread could not start: {e}"))?
        };
        // A send to a unicast address is a controller session's, which has its description
        // over AES70: not listed (nor announced over SAP, which Anyway Stream does only for a
        // group).
        if let Some(listing) = self.listing.as_mut().filter(|_| spec.group.is_multicast()) {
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
            },
        );
        Ok(())
    }

    fn close(&mut self, id: u32, how: Close) {
        let session = self.running.remove(&id).and_then(SessionSends::stop);
        match how {
            Close::Withdraw => {
                for mut s in session.into_iter().chain(self.parked.remove(&id)) {
                    s.withdraw();
                }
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
                    sdp: Some(r.sdp.clone()),
                    died: None,
                    generation: r.generation,
                },
            ));
        }
        reports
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
        points.sends = self
            .running
            .iter()
            .map(|(id, r)| (*id, r.levels.clone()))
            .collect();
    }

    fn take_lines(&mut self) -> Vec<String> {
        let listing = self.listing.iter_mut().flat_map(Listing::take_lines);
        self.gap_line.take().into_iter().chain(listing).collect()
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
        check.error = self.source_error.clone().filter(|_| self.source.is_none());
        check
    }

    fn stop_all(&mut self) {
        // Every thread is told first, so that the sends stop together.
        for r in self.running.values() {
            r.shared.stop.store(true, Ordering::Relaxed);
        }
        let running = std::mem::take(&mut self.running);
        for (_, r) in running {
            if let Some(mut session) = SessionSends::stop(r) {
                session.withdraw();
            }
        }
        if let Some(listing) = self.listing.as_mut() {
            listing.unlist_all();
        }
        for (_, mut session) in std::mem::take(&mut self.parked) {
            session.withdraw();
        }
    }
}

impl Drop for SessionSends {
    fn drop(&mut self) {
        self.stop_all();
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
            sources: vec![2, 1],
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
        faulty.sources = vec![1, 2];
        sends.open(&faulty, None).unwrap();
        // A second send, on a sound feed, is not touched by the first's fault.
        let mut sound = spec(2, 4_000_014, 14, 1);
        sound.sources = vec![2, 2];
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
        timed.sources = vec![1];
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
        s.sources = vec![1];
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
        s.sources = vec![1];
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
        first.sources = vec![1];
        sends.open(&first, None).unwrap();
        until_sent(&mut sends, 1);
        sends.close(1, Close::LeaveAnnounced);
        let mut repicked = spec(1, 4_000_007, 7, 2);
        repicked.sources = vec![2];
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
