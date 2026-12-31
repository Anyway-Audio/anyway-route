// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! How the engine finds streams, and the loopback-only finding the tests use.
//!
//! The engine asks Paradiso's `Browser` by default, which listens for SAP announcements and, for
//! RAVENNA sessions, shares port 5353 with the system's own multicast DNS. A test must touch
//! neither the machine's real interfaces nor that port, so [`SapOnly`] listens for SAP alone, on
//! the interface it is given, and [`loopback`] gives the tests that interface (or says why they
//! are skipped).

use std::io;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::OnceLock;
use std::time::Duration;

use anyway_stream::browse::{Browser, SessionKey, StreamEvent};
use anyway_stream::discovery::Directory;
use anyway_stream::link::Membership;
use anyway_stream::net::{self, local_now_ns};
use anyway_stream::proto::sap;
use anyway_stream::redescribe::DescriptionSource;

/// What the engine polls for streams found and lost.
pub trait Discover: Send {
    /// Waits a short while (at most about 50 ms) and appends what is new.
    fn poll(&mut self, events: &mut Vec<StreamEvent>) -> io::Result<()>;

    /// Why RAVENNA sessions are not being looked for, when SAP still is.
    fn ravenna_unavailable(&self) -> Option<String> {
        None
    }

    /// Where the announcement under `key` (as [`StreamEvent::key`] writes it) can be read again when
    /// asked: a session a RAVENNA device lists. A SAP one comes again by itself.
    fn read_again_at(&self, _key: &str) -> Option<String> {
        None
    }

    /// The description of the announcement under `key`, as it was sent.
    fn description_of(&self, _key: &SessionKey) -> Option<&str> {
        None
    }

    /// How many new SAP sessions were dropped because the directory was full (it counts each
    /// repeat of one it cannot hold again).
    fn sap_dropped(&self) -> u64 {
        0
    }

    /// How many SAP sessions the directory holds.
    fn sap_sessions(&self) -> usize {
        0
    }

    /// How many RAVENNA sessions are held.
    fn ravenna_sessions(&self) -> usize {
        0
    }
}

impl Discover for Browser {
    fn poll(&mut self, events: &mut Vec<StreamEvent>) -> io::Result<()> {
        Browser::poll(self, events)
    }

    fn ravenna_unavailable(&self) -> Option<String> {
        Browser::ravenna_unavailable(self).map(str::to_string)
    }

    fn read_again_at(&self, key: &str) -> Option<String> {
        let (address, name) = key.strip_prefix("ravenna ")?.split_once(' ')?;
        let found = self.choose_described(&format!("{name}@{address}"));
        match found.ok()??.1.source {
            DescriptionSource::Rtsp { url } => Some(url),
            _ => None,
        }
    }

    fn description_of(&self, key: &SessionKey) -> Option<&str> {
        Browser::description_of(self, key)
    }

    fn sap_dropped(&self) -> u64 {
        Browser::sap_dropped(self)
    }

    fn sap_sessions(&self) -> usize {
        Browser::sap_sessions(self)
    }

    fn ravenna_sessions(&self) -> usize {
        self.heard()
            .len()
            .saturating_sub(Browser::sap_sessions(self))
    }
}

/// Starts discovery on an interface, in place of Paradiso's `Browser` (see
/// `EngineOptions::discovery`).
pub type DiscoveryStart = Box<dyn Fn(Ipv4Addr) -> io::Result<Box<dyn Discover>> + Send>;

/// SAP announcements only: for the tests, and for an engine asked to keep off multicast DNS
/// (`--no-announce`). No multicast DNS, so no RAVENNA sessions, and port 5353 is not opened
/// (`ravenna_unavailable` says so). Streams are found and lost as Paradiso's `Browser` finds and loses them (the same directory
/// and events).
pub struct SapOnly {
    socket: UdpSocket,
    membership: Membership,
    directory: Directory,
}

impl SapOnly {
    /// Joins the SAP group on `interface`.
    pub fn start(interface: Ipv4Addr) -> io::Result<SapOnly> {
        let socket = net::open_receiver(sap::MULTICAST, sap::PORT, interface, true)?;
        Ok(SapOnly {
            socket,
            membership: Membership::joined(sap::MULTICAST, interface),
            directory: Directory::new(),
        })
    }

    /// The way to give it to the engine, in `EngineOptions::discovery`.
    pub fn starter() -> DiscoveryStart {
        Box::new(|interface| Ok(Box::new(SapOnly::start(interface)?) as Box<dyn Discover>))
    }

    /// Takes a packet and the address it came from, if one came, and the sessions that have stopped
    /// announcing, by `now_ns`.
    fn take(
        &mut self,
        packet: Option<(&[u8], IpAddr)>,
        now_ns: i64,
        events: &mut Vec<StreamEvent>,
    ) {
        let directory = &mut self.directory;
        let event = packet.and_then(|(p, from)| directory.handle_packet_from(p, from, now_ns));
        events.extend(event.into_iter().flat_map(StreamEvent::from_sap));
        for session in self.directory.expire(now_ns) {
            events.push(StreamEvent::sap_lost(&session));
        }
    }
}

impl Discover for SapOnly {
    fn poll(&mut self, events: &mut Vec<StreamEvent>) -> io::Result<()> {
        self.membership.poll(&self.socket, local_now_ns());
        let mut buf = [0u8; 4096];
        let packet = match self.socket.recv_from(&mut buf) {
            Ok((length, from)) => Some((length, from.ip())),
            Err(e) if net::is_timeout(&e) || net::is_interrupted(&e) => None,
            Err(e) => {
                std::thread::sleep(Duration::from_millis(50));
                return Err(e);
            }
        };
        let packet = packet.map(|(length, from)| (&buf[..length], from));
        self.take(packet, local_now_ns(), events);
        Ok(())
    }

    fn ravenna_unavailable(&self) -> Option<String> {
        Some("SAP only".to_string())
    }

    fn description_of(&self, key: &SessionKey) -> Option<&str> {
        let sessions = self.directory.sessions();
        let its = sessions.iter().find(|s| SessionKey::of_sap(s) == *key);
        its.map(|s| s.sdp.as_str())
    }

    fn sap_dropped(&self) -> u64 {
        self.directory.dropped()
    }

    fn sap_sessions(&self) -> usize {
        self.directory.sessions().len()
    }
}

/// The environment variable that makes a loopback without multicast a failure, not a skip: set it
/// (to 1) where the tests must not pass without having run, as in CI.
pub const REQUIRE_MULTICAST: &str = "ANYWAY_ROUTE_REQUIRE_MULTICAST";

/// The same variable under the name this program had before it was Anyway Route (Cielo). Read
/// when `REQUIRE_MULTICAST` is not set, with a warning on stderr, for one release.
pub const REQUIRE_MULTICAST_LEGACY: &str = "CIELO_REQUIRE_MULTICAST";

/// Whether multicast is required, from the environment `get` reads: the new variable first, the old
/// one when the new is not set (the second tells whether the old one was the one read).
fn require_multicast(get: &dyn Fn(&str) -> Option<String>) -> (bool, bool) {
    match get(REQUIRE_MULTICAST) {
        Some(v) => (v == "1", false),
        None => match get(REQUIRE_MULTICAST_LEGACY) {
            Some(v) => (v == "1", true),
            None => (false, false),
        },
    }
}

/// The loopback address, for a test that opens sockets: Some when multicast sent out of the
/// loopback interface is heard on it. When it is not, None (said on stderr, so the test is
/// skipped), or a panic, failing the test, when `ANYWAY_ROUTE_REQUIRE_MULTICAST` (or the old
/// `CIELO_REQUIRE_MULTICAST`) is set to 1. Nothing here touches another interface.
#[allow(clippy::print_stderr)] // For tests alone.
pub fn loopback() -> Option<Ipv4Addr> {
    static WORKS: OnceLock<Result<(), String>> = OnceLock::new();
    let (required, legacy) = require_multicast(&|k| std::env::var(k).ok());
    static SAID: OnceLock<()> = OnceLock::new();
    if legacy && SAID.set(()).is_ok() {
        eprintln!(
            "warning: {REQUIRE_MULTICAST_LEGACY} is the old name of {REQUIRE_MULTICAST}; \
             set the new one (the old is read for one release)"
        );
    }
    // The first test of a process to ask takes the turn, for all of the process's tests.
    static TURN: OnceLock<Option<std::fs::File>> = OnceLock::new();
    TURN.get_or_init(|| take_turn(&turn_path()));
    decide(WORKS.get_or_init(probe), required)
}

/// The file whose lock says whose turn it is to test on this machine's loopback; one for each
/// network namespace on Linux, whose loopbacks do not hear each other.
fn turn_path() -> std::path::PathBuf {
    let namespace = std::fs::read_link("/proc/self/ns/net")
        .map(|l| {
            l.to_string_lossy()
                .replace(|c: char| !c.is_ascii_digit(), "")
        })
        .unwrap_or_default();
    std::env::temp_dir().join(format!("anyway-route-loopback-tests{namespace}.lock"))
}

/// Waits until no other process holds the turn, and holds it until the file is dropped (the
/// system lets it go when the process ends, however it ends). The tests' streams have fixed
/// names, groups and ports, so two copies of them running at once on one loopback hear each
/// other's senders, and fail. None where the file cannot be made or locked: the tests run
/// without a turn, as they did.
#[allow(clippy::print_stderr)] // For tests alone.
fn take_turn(path: &std::path::Path) -> Option<std::fs::File> {
    let file = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()?;
    if file.try_lock().is_err() {
        eprintln!("waiting: another process tests on this machine's loopback");
        file.lock().ok()?;
    }
    Some(file)
}

#[allow(clippy::print_stderr)] // For tests alone.
fn decide(probed: &Result<(), String>, required: bool) -> Option<Ipv4Addr> {
    match probed {
        Ok(()) => Some(Ipv4Addr::LOCALHOST),
        Err(why) if required => panic!(
            "multicast on the loopback interface is not available ({why}), and \
             {REQUIRE_MULTICAST}=1 says the tests may not be skipped"
        ),
        Err(why) => {
            eprintln!("skipped: multicast on the loopback interface is not available ({why})");
            None
        }
    }
}

/// Sends one datagram to a multicast group out of loopback and waits for it.
fn probe() -> Result<(), String> {
    let lo = Ipv4Addr::LOCALHOST;
    let group = Ipv4Addr::new(239, 69, 250, 250);
    let err = |what: &'static str| move |e: io::Error| format!("{what}: {e}");
    // Bound to the group, as the engine's own receivers are, so that only what is sent to it is
    // read.
    let rx = net::open_receiver(group, 0, lo, true).map_err(err("join"))?;
    let port = rx.local_addr().map_err(err("address"))?.port();
    let tx = net::open_sender(lo, 1, 0).map_err(err("sender"))?;
    tx.send_to(b"probe", (group, port)).map_err(err("send"))?;
    let mut buf = [0u8; 16];
    rx.set_read_timeout(Some(Duration::from_secs(1)))
        .map_err(err("timeout"))?;
    match rx.recv_from(&mut buf) {
        Ok((5, _)) => Ok(()),
        Ok(_) => Err("a different datagram".to_string()),
        Err(e) => Err(format!("nothing heard: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::{require_multicast, REQUIRE_MULTICAST, REQUIRE_MULTICAST_LEGACY};

    #[test]
    fn one_process_at_a_time_tests_on_the_loopback() {
        let path = std::env::temp_dir().join(format!("anyway-route-turn-{}", std::process::id()));
        let first = take_turn(&path).expect("nobody holds it");
        let (tx, rx) = std::sync::mpsc::channel();
        let p = path.clone();
        // Another opening of the file is as another process: its lock is its own.
        let second = std::thread::spawn(move || {
            let turn = take_turn(&p);
            tx.send(()).unwrap();
            turn
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(300)).is_err(),
            "both have the turn"
        );
        drop(first);
        rx.recv_timeout(Duration::from_secs(60))
            .expect("the turn was not passed on");
        assert!(second.join().unwrap().is_some());
        let _ = std::fs::remove_file(&path);
    }

    /// Whether this machine's loopback carries multicast, asked by itself: CI's macOS job
    /// runs it (`-- --ignored`) after giving the runner a route for multicast out of
    /// loopback, and runs the tests that need multicast only if it passes
    /// (scripts/ci-skips.sh).
    #[test]
    #[ignore = "a question for CI, not a test of the program"]
    fn multicast_sent_out_of_loopback_is_heard_there() {
        super::probe().unwrap();
    }

    #[test]
    fn the_cores_sap_directory_bounds_are_anyway_streams() {
        use anyway_route_core::core::{SAP_DROPS_OUTSTANDING_MS, SAP_MAX_SESSIONS};
        use anyway_stream::discovery::{EXPIRY_NS, MAX_SESSIONS};
        assert_eq!(SAP_MAX_SESSIONS, MAX_SESSIONS);
        assert_eq!(SAP_DROPS_OUTSTANDING_MS as i64 * 1_000_000, EXPIRY_NS);
        // What the core has room for is all that can be held here, by either profile.
        use anyway_route_core::profile::{Profile, RAVENNA_SESSIONS};
        for profile in [Profile::Ordinary, Profile::Small] {
            let mut limits = anyway_stream::discovery::DirectoryLimits::default();
            limits.max_sessions = profile.announced();
            let most = limits.most_sessions() + RAVENNA_SESSIONS;
            assert_eq!(profile.heard(), most);
        }
        assert_eq!(RAVENNA_SESSIONS, anyway_stream::ravenna::MAX_ENTRIES);
    }

    fn env(pairs: &[(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        let pairs = pairs.to_vec();
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn the_new_variable_wins_and_the_old_one_is_the_fallback() {
        assert_eq!(require_multicast(&env(&[])), (false, false));
        assert_eq!(
            require_multicast(&env(&[(REQUIRE_MULTICAST, "1")])),
            (true, false)
        );
        assert_eq!(
            require_multicast(&env(&[(REQUIRE_MULTICAST_LEGACY, "1")])),
            (true, true)
        );
        // Set under both names, the new one decides, and nothing is warned about.
        let both = [(REQUIRE_MULTICAST, "0"), (REQUIRE_MULTICAST_LEGACY, "1")];
        assert_eq!(require_multicast(&env(&both)), (false, false));
        assert_eq!(
            require_multicast(&env(&[(REQUIRE_MULTICAST_LEGACY, "0")])),
            (false, true)
        );
    }
    use super::*;
    use anyway_stream::browse::SessionKey;

    #[test]
    fn the_probe_answers_with_the_loopback_address_or_a_reason() {
        match loopback() {
            Some(address) => assert_eq!(address, Ipv4Addr::LOCALHOST),
            None => assert!(probe().is_err()),
        }
    }

    #[test]
    fn a_missing_loopback_multicast_skips_unless_it_is_required() {
        let missing = Err("nothing heard".to_string());
        assert_eq!(decide(&missing, false), None);
        assert_eq!(decide(&Ok(()), true), Some(Ipv4Addr::LOCALHOST));
        let required = std::panic::catch_unwind(|| decide(&Err("nothing heard".to_string()), true));
        assert!(
            required.is_err(),
            "a required multicast that is missing fails"
        );
    }

    #[test]
    fn sap_only_says_it_looks_for_no_ravenna_sessions() {
        let Some(lo) = loopback() else { return };
        let found = SapOnly::start(lo).unwrap();
        assert_eq!(found.ravenna_unavailable().as_deref(), Some("SAP only"));
    }

    #[test]
    fn sap_only_finds_an_announcement_and_loses_it_when_it_expires() {
        let Some(lo) = loopback() else { return };
        let mut found = SapOnly::start(lo).expect("joins on loopback");
        let text = "v=0\r\no=- 91 1 IN IP4 127.0.0.1\r\ns=Loopback Tone\r\nt=0 0\r\n\
                    m=audio 5004 RTP/AVP 97\r\nc=IN IP4 239.69.250.1/32\r\n\
                    a=rtpmap:97 L24/48000/2\r\na=ptime:1\r\n";
        let packet = sap::write(false, sap::id_hash(text), lo, text);
        let tx = net::open_sender(lo, 1, 0).expect("a sender on loopback");
        let mut events = Vec::new();
        for _ in 0..40 {
            tx.send_to(&packet, (sap::MULTICAST, sap::PORT)).unwrap();
            found.poll(&mut events).unwrap();
            if !events.is_empty() {
                break;
            }
        }
        assert!(
            matches!(events.as_slice(), [StreamEvent::Found { stream, .. }] if stream.name == "Loopback Tone"),
            "{events:?}"
        );
        // Much later, with nothing announced since, the session is lost under the same key.
        let later = local_now_ns() + anyway_stream::discovery::EXPIRY_NS + 1;
        let mut events = Vec::new();
        found.take(None, later, &mut events);
        match events.as_slice() {
            [StreamEvent::Lost { key, name, .. }] => {
                assert_eq!(name, "Loopback Tone");
                assert_eq!(
                    key,
                    &SessionKey::Sap {
                        origin: lo.into(),
                        session_id: 91
                    }
                );
            }
            other => panic!("{other:?}"),
        }
    }
}
