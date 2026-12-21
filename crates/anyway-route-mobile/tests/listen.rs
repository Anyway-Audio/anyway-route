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
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyway_route::core::view::streams::key_of;
use anyway_route::discover;
use anyway_route::sink::TestSink;
use anyway_route_mobile::listen::{Listener, HISTORY_FILE, STATS_FILE, STATS_HEADER};
use anyway_route_mobile::relay;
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

fn heard(levels: [f64; 2]) {
    for (i, l) in levels.iter().enumerate() {
        assert!(
            (l - LEVEL_DB).abs() < 1.0,
            "output {} at {l:.2} dBFS",
            i + 1
        );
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
    heard(card.levels());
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
    heard(card.levels());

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
    heard(card.levels());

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
        interface,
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
    let before = udp_ports();
    listener.listen(&key_of(&stream), &stream, &[1]).unwrap();
    let mut card = Card::new(&sink);
    let mut held = Vec::new();
    card.until("receiving", || {
        held.extend(udp_ports().into_iter().filter(|p| *p == 319 || *p == 320));
        listener.stats().is_some_and(|s| s.state == "playing")
    });
    heard(card.levels());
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
        // The listen did open sockets (the stream's), so the look sees them.
        assert!(udp_ports().len() > before.len());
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
        interface,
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
    heard(card.levels());
    listener.stop();
    drop(sender);
}

/// An engine's relay, as the phone sees it: StartRelay starts a sender aimed at the port the
/// phone asked for (as an engine forwards a stream there) and answers with that stream's
/// description; the renewals and the stop are counted.
#[derive(Default)]
struct Relaying {
    sender: Mutex<Option<Sender>>,
    asked: Mutex<Vec<relay::Ask>>,
    stopped: Mutex<Vec<u32>>,
}

/// The engine's side of the link (a type of this test's own, for the trait).
struct EngineSide(Arc<Relaying>);

impl relay::Link for EngineSide {
    fn start(&self, ask: relay::Ask) -> relay::Answer<relay::Started> {
        let me = self.0.clone();
        Box::pin(async move {
            let sender = Sender::start(
                Ipv4Addr::LOCALHOST,
                "Relayed test",
                Ipv4Addr::LOCALHOST,
                ask.port,
            );
            let sdp = sender.stream.to_sdp();
            *me.sender.lock().unwrap() = Some(sender);
            me.asked.lock().unwrap().push(ask);
            Ok(relay::Started {
                id: 41,
                lease_s: 20,
                sdp,
            })
        })
    }
    fn renew(&self, _id: u32) -> relay::Answer<u16> {
        Box::pin(async { Ok(20) })
    }
    fn stop(&self, id: u32) -> relay::Answer<()> {
        let me = self.0.clone();
        Box::pin(async move {
            me.stopped.lock().unwrap().push(id);
            me.sender.lock().unwrap().take();
            Ok(())
        })
    }
}

/// A stream an engine relays to the phone is asked for on a port the phone opened, played,
/// and the relay stopped with the listening.
#[test]
fn a_stream_relayed_to_the_phone_is_played_and_the_relay_stopped() {
    let dir = Folder::new("relayed");
    let sink = TestSink::new(2, RATE);
    let core = {
        let sink = sink.clone();
        MobileCore::with_options(
            CoreConfig {
                state_dir: dir.0.to_string_lossy().into_owned(),
                interface: None,
            },
            Options {
                interface: Some(Ipv4Addr::LOCALHOST),
                audio: Arc::new(move || Ok(Box::new(sink.clone()) as _)),
                sap: false,
            },
        )
    };
    let engine = Arc::new(Relaying::default());
    let ask = relay::Ask {
        origin: "192.0.2.20".into(),
        session_id: 7,
        stream: "239.69.1.2:5004".into(),
        port: 0,
    };
    core.listen_through(
        "239.69.1.2:5004|AVIO".into(),
        vec![1],
        Arc::new(EngineSide(engine.clone())),
        ask,
    )
    .unwrap();
    let asked = engine.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert!(
        asked[0].port >= 1024,
        "a port the phone opened: {}",
        asked[0].port
    );
    assert_eq!(
        (asked[0].origin.as_str(), asked[0].session_id),
        ("192.0.2.20", 7)
    );
    let mut card = Card::new(&sink);
    card.until("receiving the relay", || {
        core.stats().is_some_and(|s| s.state == "playing")
    });
    heard(card.levels());
    core.stop();
    let began = Instant::now();
    while engine.stopped.lock().unwrap().is_empty() {
        assert!(began.elapsed() < PATIENCE, "the relay is stopped");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(*engine.stopped.lock().unwrap(), [41]);
}
