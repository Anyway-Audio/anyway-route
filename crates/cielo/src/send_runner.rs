// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The send side of the engine: one sending session per open send, each on its own thread, fed
//! from the input device. It does what the send machine says (Open, Close) and says what it
//! sees (reports); it never opens a send again by itself.
//!
//! An announcement outlives the path it was made by. A send closed with `LeaveAnnounced` keeps
//! its session, not sending (parked), so that a later `Withdraw` can still take its
//! announcement back, and the next open of the send lets it go without a withdrawal once the
//! new session is announced in its place. A `Withdraw` for a send with neither is nothing.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use cielo_core::send_state::{Close, SendClock, SendReport, SendSpec};
use paradiso::clock::ClockModel;
use paradiso::net::{local_now_ns, system_tai_ns};
use paradiso::proto::sdp::StreamInfo;
use paradiso::ptp_service::PtpService;
use paradiso::realtime::promote_current_thread;
use paradiso::send_session::{SendConfig, SendSession};

use crate::source::{SendFeed, SoundSource, SourceOpener};

/// The PTP domain sends are timed in.
pub const SEND_DOMAIN: u8 = 0;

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
}

/// What a send thread and the engine share. The thread writes the counters after each packet;
/// nothing on it locks but at a panic.
#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    sent: AtomicU64,
    failed: AtomicU64,
    resyncs: AtomicU64,
    gaps: AtomicU64,
    grandmaster_changes: AtomicU64,
    died: Mutex<Option<String>>,
}

/// What a send thread hands back when it ends: its session, to be withdrawn or parked.
type Ended = SendSession;

/// An open send.
struct Running {
    generation: u64,
    shared: Arc<Shared>,
    thread: JoinHandle<Ended>,
    /// The stream as it is announced, kept here so the thread never builds a description.
    stream: StreamInfo,
    sdp: String,
    grandmaster_changes: u64,
    ptp: Option<Arc<PtpService>>,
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
    running: BTreeMap<u32, Running>,
    /// Closed with LeaveAnnounced: their announcement is up, nothing is sent.
    parked: BTreeMap<u32, SendSession>,
}

impl SessionSends {
    /// The source is opened at the first `check_source`.
    pub fn new(interface: Ipv4Addr, open_source: SourceOpener) -> SessionSends {
        SessionSends {
            interface,
            open_source,
            source: None,
            source_error: None,
            running: BTreeMap::new(),
            parked: BTreeMap::new(),
        }
    }

    /// Stops a send's thread and takes its session back; None if it ended at a fault outside the
    /// packet loop (its session was dropped then, which withdrew it).
    fn stop(running: Running) -> Option<SendSession> {
        running.shared.stop.store(true, Ordering::Relaxed);
        running.thread.join().ok()
    }

    /// Puts a session aside with its announcement up; one already there is let go without a
    /// withdrawal, the newer standing for it.
    fn park(&mut self, id: u32, session: SendSession) {
        if let Some(mut older) = self.parked.insert(id, session) {
            older.leave_announced();
        }
    }

    /// Whether a send is open (for tests).
    pub fn is_open(&self, id: u32) -> bool {
        self.running.contains_key(&id)
    }

    /// Whether a send's announcement is left up with no path (for tests).
    pub fn is_parked(&self, id: u32) -> bool {
        self.parked.contains_key(&id)
    }
}

impl SendPath for SessionSends {
    fn open(&mut self, spec: &SendSpec, ptp: Option<Arc<PtpService>>) -> Result<(), String> {
        if let Some(running) = self.running.remove(&spec.id) {
            if let Some(session) = SessionSends::stop(running) {
                self.park(spec.id, session);
            }
        }
        let source = self.source.as_mut().ok_or("no input device")?;
        let pick: Vec<u16> = spec.sources.iter().map(|s| s.saturating_sub(1)).collect();
        let feed = source.packet_source(&pick)?;
        let channels = u16::try_from(pick.len()).map_err(|_| "too many inputs picked")?;
        let mut config = SendConfig::new(spec.name.clone(), channels);
        config.destination = Some(spec.group);
        config.port = spec.port;
        config.session_id = Some(spec.session_id);
        config.domain = match spec.clock {
            SendClock::Ptp { domain } => domain,
            SendClock::Own => SEND_DOMAIN,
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
        let sdp = stream.to_sdp();
        let shared = Arc::new(Shared::default());
        let thread = {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name(format!("cielo-send-{}", spec.id))
                .spawn(move || run(session, feed, shared))
                .map_err(|e| format!("the send thread could not start: {e}"))?
        };
        // The new session announces itself; the parked one is let go without a withdrawal.
        if let Some(mut older) = self.parked.remove(&spec.id) {
            older.leave_announced();
        }
        self.running.insert(
            spec.id,
            Running {
                generation: spec.generation,
                shared,
                thread,
                stream,
                sdp,
                grandmaster_changes: 0,
                ptp,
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
            }
            Close::LeaveAnnounced => {
                if let Some(session) = session {
                    self.park(id, session);
                }
            }
        }
    }

    fn reports(&mut self) -> Vec<(u32, SendReport)> {
        let mut reports = Vec::with_capacity(self.running.len());
        for (id, r) in self.running.iter_mut() {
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
            // description kept here follows it, so the thread never builds one.
            let changes = s.grandmaster_changes.load(Ordering::Relaxed);
            if changes != r.grandmaster_changes {
                r.grandmaster_changes = changes;
                let grandmaster = r.ptp.as_ref().and_then(|p| p.status().grandmaster());
                if grandmaster.is_some_and(|g| r.stream.follow_grandmaster(g)) {
                    r.sdp = r.stream.to_sdp();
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
            if let Ok(mut session) = r.thread.join() {
                session.withdraw();
            }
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

    use paradiso::browse::{Browser, Lookup, SessionKey, StreamEvent};
    use paradiso::clock::MediaClock;
    use paradiso::net;
    use paradiso::send_session::PacketSource;

    use super::*;
    use crate::source::ToneSource;

    const DEADLINE: Duration = Duration::from_secs(10);

    /// The first interface with an address, or none on a machine without one.
    fn interface() -> Option<Ipv4Addr> {
        let found = net::interfaces()
            .into_iter()
            .next()
            .map(|(_, address)| address);
        if found.is_none() {
            eprintln!("no network interface: skipped");
        }
        found
    }

    fn tone(channels: usize) -> SourceOpener {
        let tone = ToneSource::new(channels);
        Box::new(move || Ok(Box::new(tone.clone()) as Box<dyn SoundSource>))
    }

    fn spec(id: u32, session_id: u64, last: u8, generation: u64) -> SendSpec {
        SendSpec {
            id,
            name: format!("cielo send runner {session_id}"),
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

    /// What a browser on `interface` sees of one session in `wait`.
    fn watch(browser: &mut Browser, key: &SessionKey, wait: Duration) -> (usize, usize) {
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
        assert!(sdp.contains("s=cielo send runner 4000001"), "{sdp}");
        assert!(sdp.contains("L24/48000/2"), "{sdp}");
        sends.close(1, Close::Withdraw);
        assert!(sends.reports().is_empty());
        assert!(!sends.is_parked(1));
    }

    #[test]
    fn close_withdraws_and_reopen_leaves_announced() {
        let Some(interface) = interface() else { return };
        let mut browser = match Browser::start(interface, &Lookup::Multicast) {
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
        renamed.name = "cielo send runner renamed".to_string();
        sends.open(&renamed, None).unwrap();
        assert!(sends.is_open(1) && !sends.is_parked(1));
        let r = until_sent(&mut sends, 1);
        assert_eq!(r.generation, 2);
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
        let mut browser = match Browser::start(interface, &Lookup::Multicast) {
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
}
