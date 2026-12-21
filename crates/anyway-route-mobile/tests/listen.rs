// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Listening, end to end on loopback: a stream sent here and announced by SAP is listed, played
//! into a test sound output (rendered as a card would, "fill this buffer"), counted, exported,
//! interrupted, and stopped; and while it plays no PTP socket is ever opened.
//!
//! Loopback only. Skipped where multicast on loopback is not heard (failing instead when
//! `ANYWAY_ROUTE_REQUIRE_MULTICAST=1`, as in CI).

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyway_route::core::view::streams::key_of;
use anyway_route::discover;
use anyway_route::sink::TestSink;
use anyway_route_mobile::listen::{
    Listener, HISTORY_FILE, NOT_HEARD_AFTER, STATS_FILE, STATS_HEADER,
};
use anyway_route_mobile::ListenStats;
use anyway_route_mobile::{CoreConfig, CoreError, MobileCore, Options};
use anyway_stream::clock::ClockModel;
use anyway_stream::net;
use anyway_stream::proto::ptp::ClockIdentity;
use anyway_stream::proto::sdp::{RefClock, StreamInfo};
use anyway_stream::send_session::{SendConfig, SendSession, Tone};

const RATE: u32 = 48_000;
const BLOCK: usize = 480;
const LEVEL_DB: f64 = -20.0;
const PATIENCE: Duration = Duration::from_secs(10);

struct Folder(PathBuf);

impl Folder {
    fn new(tag: &str) -> Folder {
        let d = std::env::temp_dir().join(format!(
            "anyway-route-mobile-listen-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Folder(d)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A stream sent on loopback, on its own clock, announced by SAP.
struct Sender {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    stream: StreamInfo,
}

impl Sender {
    fn start(interface: Ipv4Addr, name: &str, group: Ipv4Addr, port: u16) -> Sender {
        let (tx, rx) = std::sync::mpsc::channel();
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
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Renders the sink as the app's audio callback would: a block for each 10 ms.
struct Card {
    sink: TestSink,
    began: Instant,
    blocks: u64,
    out: Vec<f32>,
}

impl Card {
    fn new(sink: &TestSink) -> Card {
        // The sink plays at the card's time: its clock starts with the card.
        sink.start_clock_at(net::local_now_ns());
        Card {
            sink: sink.clone(),
            began: Instant::now(),
            blocks: 0,
            out: Vec::new(),
        }
    }

    fn run(&mut self) {
        let due = self.began.elapsed().as_millis() as u64 / 10;
        if due <= self.blocks {
            std::thread::sleep(Duration::from_millis(2));
        }
        while self.blocks < due {
            self.out.extend(self.sink.render(BLOCK));
            self.blocks += 1;
        }
    }

    fn until(&mut self, what: &str, mut done: impl FnMut() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < PATIENCE, "{what}: not in time");
            self.run();
        }
    }

    /// Renders 200 ms more and gives each output's peak level over its last 100 ms, in dBFS.
    fn levels(&mut self) -> [f64; 2] {
        let start = self.out.len();
        while self.out.len() < start + 20 * BLOCK * 2 {
            self.run();
        }
        let last = &self.out[start + 10 * BLOCK * 2..];
        let peak = |c: usize| {
            let p = last
                .iter()
                .skip(c)
                .step_by(2)
                .fold(0.0f32, |p, s| p.max(s.abs()));
            20.0 * f64::from(p).log10()
        };
        [peak(0), peak(1)]
    }
}

/// The tone heard on both outputs, at its level, within [`PATIENCE`]: each 200 ms rendered is
/// looked at in turn (a slow machine may render its first blocks at once, before the stream's
/// packets are in, which is silence and not what the test is about).
fn heard(card: &mut Card) {
    let near = |l: &f64| (l - LEVEL_DB).abs() < 1.0;
    let began = Instant::now();
    let mut levels = card.levels();
    while !levels.iter().all(near) && began.elapsed() < PATIENCE {
        levels = card.levels();
    }
    for (i, l) in levels.iter().enumerate() {
        assert!(near(l), "output {} at {l:.2} dBFS", i + 1);
    }
}

/// The local UDP ports this process holds sockets on (Linux: from /proc).
#[cfg(target_os = "linux")]
fn udp_ports() -> Vec<u16> {
    let inodes: Vec<String> = std::fs::read_dir("/proc/self/fd")
        .map(|fds| {
            fds.filter_map(|e| std::fs::read_link(e.ok()?.path()).ok())
                .filter_map(|l| {
                    let l = l.to_string_lossy().into_owned();
                    Some(l.strip_prefix("socket:[")?.strip_suffix(']')?.to_string())
                })
                .collect()
        })
        .unwrap_or_default();
    let mut ports = Vec::new();
    for table in ["/proc/self/net/udp", "/proc/self/net/udp6"] {
        let Ok(text) = std::fs::read_to_string(table) else {
            continue;
        };
        for line in text.lines().skip(1) {
            let f: Vec<&str> = line.split_whitespace().collect();
            let (Some(local), Some(inode)) = (f.get(1), f.get(9)) else {
                continue;
            };
            if inodes.iter().any(|i| i == inode) {
                if let Some(p) = local
                    .rsplit(':')
                    .next()
                    .and_then(|h| u16::from_str_radix(h, 16).ok())
                {
                    ports.push(p);
                }
            }
        }
    }
    ports
}

#[cfg(not(target_os = "linux"))]
fn udp_ports() -> Vec<u16> {
    Vec::new()
}

#[test]
fn a_stream_announced_is_listed_played_counted_exported_and_stopped() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("whole");
    let sink = TestSink::new(2, RATE);
    let core = {
        let sink = sink.clone();
        MobileCore::with_options(
            CoreConfig {
                state_dir: dir.0.to_string_lossy().into_owned(),
                interface: None,
            },
            Options {
                interface: Some(interface),
                audio: Arc::new(move || Ok(Box::new(sink.clone()) as _)),
                sap: true,
                pair_loopback: false,
            },
        )
    };
    assert_eq!(core.stats(), None);
    core.stop(); // idle: nothing
    let name = "Phone listen test";
    let sender = Sender::start(interface, name, Ipv4Addr::new(239, 69, 252, 41), 5141);
    let id = key_of(&sender.stream);
    let mut card = Card::new(&sink);
    card.until("the stream is listed from SAP", || {
        core.streams().iter().any(|s| s.id == id)
    });
    let row = core.streams().into_iter().find(|s| s.id == id).unwrap();
    assert_eq!((row.name.as_str(), row.channels), (name, 2));
    assert_eq!(row.format, "L24 48 kHz");

    // One channel: both ears.
    core.listen(id.clone(), vec![1]).unwrap();
    card.until("receiving", || {
        core.stats().is_some_and(|s| s.state == "playing")
    });
    heard(&mut card);
    let s = core.stats().unwrap();
    assert!(s.received > 0);
    assert!(s.delay_ms.is_finite(), "{s:?}");
    assert!(s.rate_correction_ppm.is_finite(), "{s:?}");
    assert!(s.jitter_ms.is_nan(), "not given by Route yet");

    // A count the phone cannot play is refused, and what plays plays on.
    assert_eq!(
        core.listen(id.clone(), vec![1, 2, 1]),
        Err(CoreError::Refused {
            reason: "1 or 2 channels".into()
        })
    );
    assert!(core.stats().is_some());
    assert_eq!(
        core.listen("239.69.252.99:5004|Nothing".into(), vec![1]),
        Err(CoreError::NotFound)
    );

    // Two: left and right. The first listen is stopped inside the core first (the engine's
    // store is one engine's at a time: it would not start otherwise).
    core.listen(id.clone(), vec![1, 2]).unwrap();
    card.until("receiving again", || {
        core.stats().is_some_and(|s| s.state == "playing")
    });
    heard(&mut card);

    // The audio session goes down and comes back.
    core.set_audio_active(false);
    card.until("waiting for the output", || {
        core.stats()
            .is_some_and(|s| s.state == "this computer has no sound device")
    });
    core.set_audio_active(true);
    card.until("receiving after the interruption", || {
        core.stats().is_some_and(|s| s.state == "playing")
    });
    heard(&mut card);

    // The counts once a second, and the history.
    let began = Instant::now();
    while began.elapsed() < Duration::from_millis(2200) {
        card.run();
    }
    let files = core.export_files();
    assert_eq!(files.len(), 2, "{files:?}");
    for f in &files {
        assert!(PathBuf::from(f).is_absolute(), "{f}");
    }
    let csv = std::fs::read_to_string(dir.0.join(STATS_FILE)).unwrap();
    let mut lines = csv.lines();
    assert_eq!(lines.next(), Some(STATS_HEADER));
    let rows: Vec<&str> = lines.collect();
    assert!(rows.len() >= 2, "{csv}");
    assert!(rows.iter().any(|r| r.contains("\"playing\"")), "{csv}");
    let history = std::fs::read_to_string(dir.0.join(HISTORY_FILE)).unwrap();
    assert!(!history.is_empty());

    core.stop();
    assert_eq!(core.stats(), None);
    core.stop();
    drop(sender);
}

#[test]
fn listening_to_a_stream_that_names_ptp_opens_no_ptp_socket() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("no-ptp");
    let sink = TestSink::new(2, RATE);
    let opened = sink.clone();
    let listener = Listener::new(
        dir.0.clone(),
        Arc::new(move || interface),
        Arc::new(move || Ok(Box::new(opened.clone()) as _)),
        Arc::new(|| {}),
    );
    let sender = Sender::start(
        interface,
        "Phone no PTP test",
        Ipv4Addr::new(239, 69, 252, 42),
        5143,
    );
    // As an AES67 stream would describe itself: timed by PTP (in a domain no clock on a test
    // network serves, should the listen engine ever start one).
    let mut stream = sender.stream.clone();
    stream.ref_clock = RefClock::Ptp {
        grandmaster: ClockIdentity([0x02, 0, 0, 0xff, 0xfe, 0, 0, 1]),
        domain: 123,
    };
    listener.listen(&key_of(&stream), &stream, &[1]).unwrap();
    let mut card = Card::new(&sink);
    let mut held = Vec::new();
    card.until("receiving", || {
        held.extend(udp_ports().into_iter().filter(|p| *p == 319 || *p == 320));
        listener.stats().is_some_and(|s| s.state == "playing")
    });
    heard(&mut card);
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(1) {
        held.extend(udp_ports().into_iter().filter(|p| *p == 319 || *p == 320));
        card.run();
    }
    assert!(
        held.is_empty(),
        "PTP sockets held while listening: {held:?}"
    );
    if cfg!(target_os = "linux") {
        // The listen did open its socket (the stream's port), so the look sees it.
        assert!(
            udp_ports().contains(&stream.port),
            "the stream's port {} is not among {:?}",
            stream.port,
            udp_ports()
        );
    }
    let history = std::fs::read_to_string(dir.0.join(HISTORY_FILE)).unwrap_or_default();
    assert!(
        !history.contains("PTP"),
        "the engine said something of PTP: {history}"
    );
    listener.stop();
    drop(sender);
}

/// A stream sent to the phone's own address (as an engine's unicast relay will send it: the
/// description's c= is the phone's address, not a group) is received on the port it names and
/// played, with no group joined.
#[test]
fn a_stream_sent_to_the_phones_own_address_is_played() {
    let interface = Ipv4Addr::LOCALHOST;
    let dir = Folder::new("unicast");
    let sink = TestSink::new(2, RATE);
    let opened = sink.clone();
    let listener = Listener::new(
        dir.0.clone(),
        Arc::new(move || interface),
        Arc::new(move || Ok(Box::new(opened.clone()) as _)),
        Arc::new(|| {}),
    );
    let sender = Sender::start(interface, "Phone unicast test", interface, 5147);
    assert!(!sender.stream.destination.is_multicast());
    listener
        .listen(&key_of(&sender.stream), &sender.stream, &[1])
        .unwrap();
    let mut card = Card::new(&sink);
    card.until("receiving", || {
        listener.stats().is_some_and(|s| s.state == "playing")
    });
    heard(&mut card);
    // A phone is on Wi-Fi, whose stalls the first 60 ms of the receiver's own allowance did
    // not cover: it starts 250 ms behind, beyond the sound output's own delay.
    let delay = listener.stats().unwrap().delay_ms;
    assert!(delay >= 250.0, "started {delay} ms behind");
    std::thread::sleep(NOT_HEARD_AFTER);
    assert!(
        !listener.stats().unwrap().unheard,
        "a stream playing is heard"
    );
    listener.stop();
    drop(sender);
}

/// A stream nothing arrives from, listened to on `group`: what the listener says once
/// [`NOT_HEARD_AFTER`] has passed (and that it says nothing of the kind before).
fn unheard_on(name: &str, group: Ipv4Addr, port: u16) -> ListenStats {
    let interface = Ipv4Addr::LOCALHOST;
    let dir = Folder::new(name);
    let sink = TestSink::new(2, RATE);
    let opened = sink.clone();
    let listener = Listener::new(
        dir.0.clone(),
        Arc::new(move || interface),
        Arc::new(move || Ok(Box::new(opened.clone()) as _)),
        Arc::new(|| {}),
    );
    // Its description, with nothing sent: the sender is gone before the listening starts.
    let stream = Sender::start(interface, name, group, port).stream.clone();
    listener.listen(&key_of(&stream), &stream, &[1]).unwrap();
    assert!(!listener.stats().unwrap().unheard, "not said at once");
    std::thread::sleep(NOT_HEARD_AFTER + Duration::from_millis(1_500));
    let s = listener.stats().unwrap();
    listener.stop();
    s
}

/// On a Wi-Fi that keeps multicast from the phone (or before the multicast entitlement), a
/// multicast stream is said plainly not to be heard here, rather than playing silence.
#[test]
fn a_multicast_stream_nothing_arrives_from_is_said_not_to_be_heard_on_this_network() {
    let s = unheard_on("Unheard multicast", Ipv4Addr::new(239, 69, 77, 1), 5151);
    assert!(s.unheard);
    assert_eq!(s.received, 0);
    assert_eq!(
        s.state,
        "not heard: this Wi-Fi does not pass multicast to the phone"
    );
}

#[test]
fn a_unicast_stream_nothing_arrives_from_is_said_not_to_be_heard() {
    let s = unheard_on("Unheard unicast", Ipv4Addr::LOCALHOST, 5153);
    assert!(s.unheard);
    assert_eq!(s.state, "not heard: nothing has arrived from the stream");
}
