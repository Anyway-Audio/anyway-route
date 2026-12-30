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
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyway_route::discover;
use anyway_route::sink::{Sink, TestSink};
use anyway_route_app::listen::{
    Ear, Listener, LOG_FILE, NOT_HEARD_AFTER, STATS_FILE, STATS_HEADER,
};
use anyway_route_app::listen_timing::{self, ListenTiming};
use anyway_route_app::ListenStats;
use anyway_route_app::{CoreConfig, CoreError, ListenPatch, ListenSource, MobileCore, Options};
use anyway_route_core::patch::MapEntry;
use anyway_route_core::view::matrix::{col_key, row_key, LISTEN_DEVICE};
use anyway_route_core::view::streams::key_of;
use anyway_stream::clock::{ClockModel, MediaClock};
use anyway_stream::net;
use anyway_stream::proto::ptp::ClockIdentity;
use anyway_stream::proto::sdp::{RefClock, StreamInfo};
use anyway_stream::send_session::{PacketSource, SendConfig, SendSession, Tone};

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

/// A stream sent on loopback, announced by SAP.
struct Sender {
    stop: Arc<AtomicBool>,
    /// A stall to make, in ms: the next packet is held this long (as a Wi-Fi stall holds it),
    /// and the sender then rejoins the present.
    stall: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
    stream: StreamInfo,
}

/// A source whose next packet can be held back.
struct Stalling {
    inner: Box<dyn PacketSource + Send>,
    stall: Arc<AtomicU64>,
}

impl PacketSource for Stalling {
    fn fill(
        &mut self,
        frame: i64,
        model: &ClockModel,
        media: &MediaClock,
        samples: &mut [f32],
    ) -> i64 {
        let ms = self.stall.swap(0, Ordering::Relaxed);
        if ms > 0 {
            std::thread::sleep(Duration::from_millis(ms));
        }
        self.inner.fill(frame, model, media, samples)
    }
}

impl Sender {
    /// A tone at [`LEVEL_DB`], on its own clock.
    fn start(interface: Ipv4Addr, name: &str, group: Ipv4Addr, port: u16) -> Sender {
        let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
        Sender::start_with(interface, name, group, port, model, tone(LEVEL_DB))
    }

    fn start_with(
        interface: Ipv4Addr,
        name: &str,
        group: Ipv4Addr,
        port: u16,
        model: ClockModel,
        source: Box<dyn PacketSource + Send>,
    ) -> Sender {
        Sender::start_of(interface, name, group, port, model, source, 2)
    }

    /// [`Sender::start_with`], of `channels` channels.
    fn start_of(
        interface: Ipv4Addr,
        name: &str,
        group: Ipv4Addr,
        port: u16,
        model: ClockModel,
        source: Box<dyn PacketSource + Send>,
        channels: u16,
    ) -> Sender {
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stall = Arc::new(AtomicU64::new(0));
        let stopping = stop.clone();
        let mut source = Stalling {
            inner: source,
            stall: stall.clone(),
        };
        let mut config = SendConfig::new(name, channels);
        config.destination = Some(group);
        config.port = port;
        let thread = std::thread::spawn(move || {
            let mut session =
                SendSession::open(interface, config, None, model).expect("the sender opens");
            tx.send(session.stream().clone()).unwrap();
            while !stopping.load(Ordering::Relaxed) {
                session.send_next(&mut source);
            }
        });
        let stream = rx.recv().expect("the sender started");
        Sender {
            stop,
            stall,
            thread: Some(thread),
            stream,
        }
    }

    /// Holds the next packet for `d`.
    fn pause(&self, d: Duration) {
        self.stall.store(d.as_millis() as u64, Ordering::Relaxed);
    }
}

fn tone(level_db: f64) -> Box<dyn PacketSource + Send> {
    Box::new(Tone::new(1000.0, level_db, RATE, 2))
}

/// A ramp on every channel, from the media frame alone: equal samples mean equal sender
/// instants (it repeats every 100 ms).
struct Ramp;

const RAMP_FRAMES: i64 = 4800;

impl PacketSource for Ramp {
    fn fill(&mut self, frame: i64, _: &ClockModel, _: &MediaClock, samples: &mut [f32]) -> i64 {
        for (i, f) in samples.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let v = ((frame + i as i64).rem_euclid(RAMP_FRAMES)) as f32 / RAMP_FRAMES as f32 - 0.5;
            f.fill(v);
        }
        frame
    }
}

/// [`lag`], once both ears play the ramp (within [`PATIENCE`]): over a silent ear every k
/// sums alike and the answer, -480, says nothing of the timing. Each 200 ms rendered is
/// looked at in turn, as [`heard`] does.
fn ramp_lag(card: &mut Card) -> i64 {
    let from = card.out.len();
    // Every 10 ms block of the last 100 ms, in each ear, sounding: the ramp's quietest block,
    // across its zero, peaks at -26 dBFS.
    let quietest = |card: &Card| {
        let last = &card.out[card.out.len() - RAMP_FRAMES as usize * 2..];
        let blocks = last.as_chunks::<{ BLOCK * 2 }>().0;
        [0, 1].map(|c| {
            blocks
                .iter()
                .map(|b| peak_db(b, c))
                .fold(f64::INFINITY, f64::min)
        })
    };
    let sounding = |q: &[f64; 2]| q.iter().all(|q| *q > -40.0);
    let began = Instant::now();
    card.levels();
    while !sounding(&quietest(card)) && began.elapsed() < PATIENCE {
        card.levels();
    }
    let q = quietest(card);
    assert!(
        sounding(&q),
        "the ramp not heard in both ears: quietest blocks {q:?} dBFS{}",
        card.skipped_since(from)
    );
    lag(card)
}

/// How many frames the right ear plays behind the left over the last 100 ms rendered (the k,
/// in -480..=480, with the least sum of |L[n] - R[n + k]|).
fn lag(card: &Card) -> i64 {
    let frames = card.out.len() / 2;
    let n = RAMP_FRAMES as usize;
    let from = frames - n;
    let l = |i: usize| card.out[2 * i];
    let r = |i: usize| card.out[2 * i + 1];
    (-480i64..=480)
        .map(|k| {
            let sum: f64 = (from..frames)
                .filter_map(|i| {
                    let j = i as i64 + k;
                    (j >= 0 && (j as usize) < frames)
                        .then(|| f64::from((l(i) - r(j as usize)).abs()))
                })
                .sum();
            (k, sum)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(k, _)| k)
        .unwrap()
}

/// As an AES67 stream describes itself: timed by PTP (in a domain no clock on a test network
/// serves, should the listen engine ever start one), with its media clock offset.
fn named_ptp(stream: &StreamInfo) -> StreamInfo {
    let mut s = stream.clone();
    s.ref_clock = RefClock::Ptp {
        grandmaster: ClockIdentity([0x02, 0, 0, 0xff, 0xfe, 0, 0, 1]),
        domain: 123,
    };
    assert!(s.media_clock_offset.is_some());
    s
}

/// Two senders on one clock, A on Listen L and B on Listen R, both playing.
struct Pair {
    a: Sender,
    b: Sender,
    ka: String,
    kb: String,
}

fn pair_on(
    listener: &Listener,
    interface: Ipv4Addr,
    groups: [u8; 2],
    ports: [u16; 2],
    sources: [Box<dyn PacketSource + Send>; 2],
    describe: impl Fn(&StreamInfo) -> StreamInfo,
) -> Pair {
    pair_ahead(listener, interface, groups, ports, sources, describe, 0)
}

/// [`pair_on`], with B's sender clock `b_ahead_ns` ahead of A's: B stamps an instant as A
/// stamps one that much later, and sends it that much sooner.
fn pair_ahead(
    listener: &Listener,
    interface: Ipv4Addr,
    groups: [u8; 2],
    ports: [u16; 2],
    sources: [Box<dyn PacketSource + Send>; 2],
    describe: impl Fn(&StreamInfo) -> StreamInfo,
    b_ahead_ns: i64,
) -> Pair {
    let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
    let model_b = ClockModel {
        ptp_ref: model.ptp_ref + b_ahead_ns,
        ..model
    };
    let [sa, sb] = sources;
    let a = Sender::start_with(
        interface,
        "Stage out",
        Ipv4Addr::new(239, 69, 252, groups[0]),
        ports[0],
        model,
        sa,
    );
    let b = Sender::start_with(
        interface,
        "Booth mix",
        Ipv4Addr::new(239, 69, 252, groups[1]),
        ports[1],
        model_b,
        sb,
    );
    let (ka, kb) = (key_of(&a.stream), key_of(&b.stream));
    listener
        .set(&ka, &describe(&a.stream), vec![on(Ear::Left, 1)])
        .unwrap();
    listener
        .set(&kb, &describe(&b.stream), vec![on(Ear::Right, 1)])
        .unwrap();
    Pair { a, b, ka, kb }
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
///
/// A slow or shared machine can hold the test's thread off for a while. The blocks due since
/// are rendered a few at a time, so a wait on a condition is looked at between them; and a
/// card more than [`MOST_BEHIND`] behind skips the rest, as a real card's next callback is for
/// the time it is then. Played late instead, the blocks would ask the feeds for audio their
/// rings no longer hold (silence, though the receives play) at a cost that, in a debug build,
/// renders a block slower than its 10 ms: the card would then never catch up, and every test
/// on it would hear silence to its end.
struct Card {
    sink: TestSink,
    began: Instant,
    blocks: u64,
    out: Vec<f32>,
    /// Where in `out` the card skipped, and how many blocks.
    skips: Vec<(usize, u64)>,
    /// The most blocks it renders late ([`MOST_BEHIND`], unless a test needs a card on time).
    most_behind: u64,
}

/// The most blocks a card renders late: 500 ms, well within a feed's ring (a Windows runner holds
/// a test off 100 to 160 ms often, and those are played, late, as they were).
const MOST_BEHIND: u64 = 50;
/// The same for a test of one feed taking over from another. The engine lets the old feed go
/// once the new one has played its delay and 40 ms more, by when it sounds on a card that is on
/// time; on one that renders L ms late it sounds L ms later, and the ear is silent until then. A
/// real card's block is never for a time already past.
const ON_TIME: u64 = 2;
/// The most blocks a card renders in one go.
const AT_ONCE: u64 = 4;

impl Card {
    fn new(sink: &TestSink) -> Card {
        // The sink plays at the card's time: its clock starts with the card.
        sink.start_clock_at(net::local_now_ns());
        Card {
            sink: sink.clone(),
            began: Instant::now(),
            blocks: 0,
            out: Vec::new(),
            skips: Vec::new(),
            most_behind: MOST_BEHIND,
        }
    }

    fn run(&mut self) {
        let due = self.began.elapsed().as_millis() as u64 / 10;
        if due <= self.blocks {
            std::thread::sleep(Duration::from_millis(2));
            return;
        }
        if due - self.blocks > self.most_behind {
            let missed = due - self.blocks - 1;
            eprintln!(
                "the card was held off {} ms: it skips {missed} blocks",
                missed * 10
            );
            self.sink.skip(missed as usize * BLOCK);
            self.blocks += missed;
            self.skips.push((self.out.len(), missed));
        }
        for _ in 0..(due - self.blocks).min(AT_ONCE) {
            self.out.extend(self.sink.render(BLOCK));
            self.blocks += 1;
        }
    }

    /// How many skips were made since `from` (an index into `out`): each is a jump in the
    /// callback's time, which a feed resyncs over once.
    fn skips_since(&self, from: usize) -> u64 {
        self.skips.iter().filter(|(at, _)| *at >= from).count() as u64
    }

    /// The skips made since `from` (an index into `out`), said for a failure.
    fn skipped_since(&self, from: usize) -> String {
        let skips: Vec<_> = self.skips.iter().filter(|(at, _)| *at >= from).collect();
        if skips.is_empty() {
            String::new()
        } else {
            format!(" (the card skipped, at (sample, blocks): {skips:?})")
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

/// Patch `channel` to `ear`.
fn on(ear: Ear, channel: u16) -> MapEntry {
    MapEntry {
        output: ear.output(),
        channel,
    }
}

/// `channel` in both ears: an explicit both-ears patch.
fn both(channel: u16) -> Vec<MapEntry> {
    vec![on(Ear::Left, channel), on(Ear::Right, channel)]
}

/// The first receive's counts.
fn first(listener: &Listener) -> Option<ListenStats> {
    listener.report().into_iter().next().map(|(_, s)| s)
}

/// The counts of `stream`'s receive.
fn of(listener: &Listener, stream: &str) -> Option<ListenStats> {
    listener
        .report()
        .into_iter()
        .find(|(id, _)| id == stream)
        .map(|(_, s)| s)
}

/// Every receive held is playing (and there are `n`).
fn all_playing(listener: &Listener, n: usize) -> bool {
    let r = listener.report();
    r.len() == n && r.iter().all(|(_, s)| s.state == "playing")
}

/// A listener on a test sound output, on `interface`.
fn listener_on(dir: &Folder, interface: Ipv4Addr, sink: &TestSink) -> Listener {
    let opened = sink.clone();
    Listener::new(
        dir.0.clone(),
        Arc::new(move || interface),
        Arc::new(move || Ok(Box::new(opened.clone()) as _)),
        Arc::new(|| {}),
    )
}

/// The peak level of `channel` (0 left, 1 right) over `samples` (interleaved), in dBFS.
fn peak_db(samples: &[f32], channel: usize) -> f64 {
    let p = samples
        .iter()
        .skip(channel)
        .step_by(2)
        .fold(0.0f32, |p, s| p.max(s.abs()));
    20.0 * f64::from(p).log10()
}

/// The levels heard, within [`PATIENCE`], near `want` (each output within 1 dB; a NaN wants
/// silence, under -90 dBFS).
fn heard_at(card: &mut Card, want: [f64; 2]) -> [f64; 2] {
    let ok = |l: &[f64; 2]| {
        l.iter().zip(want).all(|(l, w)| {
            if w.is_nan() {
                *l < -90.0
            } else {
                (l - w).abs() < 1.0
            }
        })
    };
    let (began, from) = (Instant::now(), card.out.len());
    let mut levels = card.levels();
    while !ok(&levels) && began.elapsed() < PATIENCE {
        levels = card.levels();
    }
    assert!(
        ok(&levels),
        "levels {levels:?}, wanted {want:?}{}",
        card.skipped_since(from)
    );
    levels
}

/// Renders for `d`.
fn render_for(card: &mut Card, d: Duration) {
    let began = Instant::now();
    while began.elapsed() < d {
        card.run();
    }
}

/// The tone heard on both outputs, at its level, within [`PATIENCE`]: each 200 ms rendered is
/// looked at in turn (a slow machine may render its first blocks at once, before the stream's
/// packets are in, which is silence and not what the test is about).
fn heard(card: &mut Card) {
    let near = |l: &f64| (l - LEVEL_DB).abs() < 1.0;
    let (began, from) = (Instant::now(), card.out.len());
    let mut levels = card.levels();
    while !levels.iter().all(near) && began.elapsed() < PATIENCE {
        levels = card.levels();
    }
    for (i, l) in levels.iter().enumerate() {
        assert!(
            near(l),
            "output {} at {l:.2} dBFS{}",
            i + 1,
            card.skipped_since(from)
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

fn source(stream: &str, channel: u16) -> Option<ListenSource> {
    Some(ListenSource {
        stream: stream.to_string(),
        channel,
    })
}

fn patch(left: Option<ListenSource>, right: Option<ListenSource>) -> ListenPatch {
    ListenPatch { left, right }
}

/// The phone's core on loopback, playing into `sink`, hearing SAP.
fn phone(dir: &Folder, interface: Ipv4Addr, sink: &TestSink) -> Arc<MobileCore> {
    let sink = sink.clone();
    MobileCore::with_options(
        CoreConfig {
            state_dir: dir.0.to_string_lossy().into_owned(),
            interface: None,
            multicast: true,
            sap: true,
            loopback_only: false,
        },
        Options {
            interface: Some(interface),
            audio: Arc::new(move || Ok(Box::new(sink.clone()) as _)),
            sap: true,
            pair_loopback: false,
        },
    )
}

/// Both ears' counts, once both say `state`.
fn both_say(core: &MobileCore, state: &str) -> bool {
    core.listen_report().is_some_and(|r| {
        [&r.left, &r.right]
            .iter()
            .all(|e| e.as_ref().is_some_and(|e| e.stats.state == state))
    })
}

#[test]
fn a_stream_announced_is_listed_played_counted_exported_and_stopped() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("whole");
    let sink = TestSink::new(2, RATE);
    let core = phone(&dir, interface, &sink);
    assert_eq!(core.listen_report(), None);
    assert_eq!(core.listen_patch(), ListenPatch::default());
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

    // L and R: channels 1 and 2 of the one stream, one receive.
    let lr = patch(source(&id, 1), source(&id, 2));
    core.set_listen(lr.clone()).unwrap();
    assert_eq!(core.listen_patch(), lr);
    card.until("receiving", || both_say(&core, "playing"));
    heard(&mut card);
    let r = core.listen_report().unwrap();
    assert_eq!(r.timing, ListenTiming::OneStream);
    let (l, rr) = (r.left.unwrap(), r.right.unwrap());
    assert_eq!((l.ear, l.source.channel), (Ear::Left, 1));
    assert_eq!((rr.ear, rr.source.channel), (Ear::Right, 2));
    // (Debug: NaN is not equal to itself.)
    assert_eq!(
        format!("{:?}", l.stats),
        format!("{:?}", rr.stats),
        "one receive: the same counts"
    );
    let s = l.stats;
    assert!(s.received > 0);
    assert!(s.delay_ms.is_finite(), "{s:?}");
    assert!(s.rate_correction_ppm.is_finite(), "{s:?}");
    assert!(s.jitter_ms.is_nan(), "not given by Route yet");
    let columns = core.listen_columns();
    assert_eq!(
        columns
            .iter()
            .map(|c| c.current.as_ref().map(|o| o.label.clone()))
            .collect::<Vec<_>>(),
        [Some(format!("{name} 1")), Some(format!("{name} 2"))]
    );

    // A channel the stream has not is refused by ear, and what plays plays on.
    assert_eq!(
        core.set_listen(patch(source(&id, 1), source(&id, 9))),
        Err(CoreError::Refused {
            reason: "Listen R: no such channel: the stream has 2".into()
        })
    );
    assert_eq!(core.listen_patch(), lr);
    assert_eq!(
        core.set_listen(patch(source("239.69.252.99:5004|Nothing", 1), None)),
        Err(CoreError::Refused {
            reason: "Listen L: the stream is not on the network".into()
        })
    );
    assert_eq!(core.listen_patch(), lr);

    // The audio session goes down and comes back.
    core.set_audio_active(false);
    card.until("waiting for the output", || {
        both_say(&core, "this computer has no sound device")
    });
    core.set_audio_active(true);
    card.until("receiving after the interruption", || {
        both_say(&core, "playing")
    });
    heard(&mut card);

    // L only: the right ear is silent.
    core.set_listen(patch(source(&id, 1), None)).unwrap();
    let r = core.listen_report().unwrap();
    assert!(r.right.is_none());
    assert_eq!(r.timing, ListenTiming::OneEar);
    heard_at(&mut card, [LEVEL_DB, f64::NAN]);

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
    let history = std::fs::read_to_string(dir.0.join(LOG_FILE)).unwrap();
    assert!(!history.is_empty());

    // Nothing patched: nothing plays.
    core.set_listen(ListenPatch::default()).unwrap();
    assert_eq!(core.listen_report(), None);
    core.set_listen(lr).unwrap();
    core.stop();
    assert_eq!(core.listen_report(), None);
    assert_eq!(core.listen_patch(), ListenPatch::default());
    core.stop();
    drop(sender);
}

#[test]
fn a_bad_ear_is_refused_by_name_and_the_other_plays_on() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("bad-ear");
    let sink = TestSink::new(2, RATE);
    let core = phone(&dir, interface, &sink);
    // A name of its own: SAP from this process's other senders (a deletion as one stops) is
    // heard by this core too.
    let sender = Sender::start(
        interface,
        "Phone bad ear test",
        Ipv4Addr::new(239, 69, 252, 72),
        5205,
    );
    let id = key_of(&sender.stream);
    let mut card = Card::new(&sink);
    card.until("the stream is listed from SAP", || {
        core.streams().iter().any(|s| s.id == id)
    });
    let left = patch(source(&id, 1), None);
    core.set_listen(left.clone()).unwrap();
    card.until("playing", || {
        core.listen_report()
            .and_then(|r| r.left)
            .is_some_and(|l| l.stats.state == "playing")
    });
    assert_eq!(
        core.set_listen(patch(source(&id, 1), source(&id, 9))),
        Err(CoreError::Refused {
            reason: "Listen R: no such channel: the stream has 2".into()
        })
    );
    assert_eq!(core.listen_patch(), left);
    assert_eq!(
        core.set_listen(patch(
            source(&id, 1),
            source("239.69.252.99:5004|Nothing", 1)
        )),
        Err(CoreError::Refused {
            reason: "Listen R: the stream is not on the network".into()
        })
    );
    assert_eq!(core.listen_patch(), left);
    heard_at(&mut card, [LEVEL_DB, f64::NAN]);
    assert_eq!(
        core.listen_report()
            .and_then(|r| r.left)
            .map(|l| l.stats.state),
        Some("playing".to_string())
    );
    core.stop();
    drop(sender);
}

/// Review finding 6: a stream held whose description is gone (its sender stopped announcing)
/// keeps its ears settable: R moved within it is not refused while L plays it.
#[test]
fn a_held_stream_whose_description_is_gone_can_still_be_repatched() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("gone-description");
    let sink = TestSink::new(2, RATE);
    let core = phone(&dir, interface, &sink);
    let sender = Sender::start(
        interface,
        "Phone gone description test",
        Ipv4Addr::new(239, 69, 252, 80),
        5219,
    );
    let id = key_of(&sender.stream);
    let mut card = Card::new(&sink);
    card.until("the stream is listed from SAP", || {
        core.streams().iter().any(|s| s.id == id)
    });
    core.set_listen(patch(source(&id, 1), None)).unwrap();
    card.until("playing", || {
        core.listen_report()
            .and_then(|r| r.left)
            .is_some_and(|l| l.stats.state == "playing")
    });
    drop(sender);
    // Gone from what is heard: listed no more, or listed stale (from the list kept for the
    // next start, which is what the phone shows while it hears no stream at all).
    card.until("the description is gone", || {
        !core.streams().iter().any(|s| s.id == id && !s.stale)
    });
    let both = patch(source(&id, 1), source(&id, 2));
    assert_eq!(core.set_listen(both.clone()), Ok(()));
    assert_eq!(core.listen_patch(), both);
    core.stop();
}

/// Review finding 7: a map change that fails leaves the patch and the audio agreeing. The
/// stream is announced again with 8 channels while the phone plays it as it was (2): its ears
/// moved to channel 5 pass the check but the receive refuses them. The stream's ears are
/// cleared from the patch, and its audio stops with them.
#[test]
fn a_map_change_that_fails_stops_the_ears_it_clears() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("failed-map");
    let sink = TestSink::new(2, RATE);
    let core = phone(&dir, interface, &sink);
    let (name, group, port) = (
        "Phone failed map test",
        Ipv4Addr::new(239, 69, 252, 81),
        5221,
    );
    let sender = Sender::start(interface, name, group, port);
    let id = key_of(&sender.stream);
    let mut card = Card::new(&sink);
    card.until("the stream is listed from SAP", || {
        core.streams().iter().any(|s| s.id == id)
    });
    core.set_listen(patch(source(&id, 1), None)).unwrap();
    card.until("playing", || sink.feeds() == 1);
    drop(sender);
    let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
    let wider = Sender::start_of(
        interface,
        name,
        group,
        port,
        model,
        Box::new(Tone::new(1000.0, LEVEL_DB, RATE, 8)),
        8,
    );
    assert_eq!(key_of(&wider.stream), id);
    card.until("announced with 8 channels", || {
        core.streams().iter().any(|s| s.id == id && s.channels == 8)
    });
    let said = core.set_listen(patch(source(&id, 1), source(&id, 5)));
    assert!(matches!(said, Err(CoreError::Refused { .. })), "{said:?}");
    assert_eq!(core.listen_patch(), patch(None, None));
    // The engine stopped with its last receive: nothing collects the sink's feeds but this.
    let mut collecting = sink.clone();
    card.until("its audio stopped", || {
        collecting.collect();
        collecting.feeds() == 0
    });
    assert!(core
        .listen_report()
        .is_none_or(|r| r.left.is_none() && r.right.is_none()));
    core.stop();
    drop(wider);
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
    listener.set(&key_of(&stream), &stream, both(1)).unwrap();
    let mut card = Card::new(&sink);
    let mut held = Vec::new();
    card.until("receiving", || {
        held.extend(udp_ports().into_iter().filter(|p| *p == 319 || *p == 320));
        first(&listener).is_some_and(|s| s.state == "playing")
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
    let history = std::fs::read_to_string(dir.0.join(LOG_FILE)).unwrap_or_default();
    // The stream's own name is in it.
    assert!(
        !history.replace("no PTP test", "").contains("PTP"),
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
        .set(&key_of(&sender.stream), &sender.stream, both(1))
        .unwrap();
    let mut card = Card::new(&sink);
    card.until("receiving", || {
        first(&listener).is_some_and(|s| s.state == "playing")
    });
    heard(&mut card);
    // A phone is on Wi-Fi, whose stalls the first 60 ms of the receiver's own allowance did
    // not cover: it starts 250 ms behind, beyond the sound output's own delay.
    let delay = first(&listener).unwrap().delay_ms;
    assert!(delay >= 250.0, "started {delay} ms behind");
    std::thread::sleep(NOT_HEARD_AFTER);
    assert!(
        !first(&listener).unwrap().unheard,
        "a stream playing is heard"
    );
    listener.stop();
    drop(sender);
}

/// The app came back to the foreground, or the phone's network changed: SAP is joined again
/// on the interface the phone has now, and what was heard before stays listed at once (it is
/// not dropped until its sender is announced again); what is announced after is listed too.
#[test]
fn sap_is_joined_again_once_the_network_changed_and_keeps_what_it_heard() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("network-changed");
    let sink = TestSink::new(2, RATE);
    let core = phone(&dir, interface, &sink);
    let before = Sender::start(
        interface,
        "Phone network before",
        Ipv4Addr::new(239, 69, 252, 47),
        5157,
    );
    let id = key_of(&before.stream);
    let mut card = Card::new(&sink);
    card.until("the stream is listed from SAP", || {
        core.streams().iter().any(|s| s.id == id && !s.stale)
    });
    let joins = core.sap_joins();
    core.network_changed();
    assert_eq!(core.sap_joins(), joins + 1, "SAP was joined again");
    assert!(
        core.streams().iter().any(|s| s.id == id && !s.stale),
        "a stream heard before is still listed straight after"
    );
    let after = Sender::start(
        interface,
        "Phone network after",
        Ipv4Addr::new(239, 69, 252, 49),
        5159,
    );
    let id_after = key_of(&after.stream);
    card.until(
        "a stream announced after is listed from SAP joined again",
        || core.streams().iter().any(|s| s.id == id_after && !s.stale),
    );
    drop((before, after));
}

/// A stream nothing arrives from, listened to on `group`: what the listener says once
/// [`NOT_HEARD_AFTER`] has passed (and that it says nothing of the kind before).
fn unheard_on(name: &str, group: Ipv4Addr, port: u16) -> ListenStats {
    unheard_with(name, group, port, true)
}

/// [`unheard_on`] by a listener told whether the app can receive multicast.
fn unheard_with(name: &str, group: Ipv4Addr, port: u16, multicast: bool) -> ListenStats {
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
    listener.set_can_multicast(multicast);
    // Its description, with nothing sent: the sender is gone before the listening starts.
    let stream = Sender::start(interface, name, group, port).stream.clone();
    listener.set(&key_of(&stream), &stream, both(1)).unwrap();
    assert!(!first(&listener).unwrap().unheard, "not said at once");
    std::thread::sleep(NOT_HEARD_AFTER + Duration::from_millis(1_500));
    let s = first(&listener).unwrap();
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

/// An app without multicast access yet (the entitlement switched off in its build): the stream
/// is said not to be heard for that, and the Wi-Fi is not blamed.
#[test]
fn a_multicast_stream_not_heard_by_an_app_without_multicast_access_says_so() {
    let s = unheard_with(
        "Unheard without access",
        Ipv4Addr::new(239, 69, 77, 2),
        5155,
        false,
    );
    assert!(s.unheard);
    assert_eq!(
        s.state,
        "not heard: this version of the app can't receive multicast streams yet"
    );
}

#[test]
fn a_unicast_stream_nothing_arrives_from_is_said_not_to_be_heard() {
    let s = unheard_on("Unheard unicast", Ipv4Addr::LOCALHOST, 5153);
    assert!(s.unheard, "{s:?}");
    assert_eq!(s.state, "not heard: nothing has arrived from the stream");
}

#[test]
fn a_channel_patched_only_to_left_plays_only_in_the_left_ear() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("left-only");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let sender = Sender::start(
        interface,
        "Stage out",
        Ipv4Addr::new(239, 69, 252, 50),
        5161,
    );
    let id = key_of(&sender.stream);
    listener
        .set(&id, &sender.stream, vec![on(Ear::Left, 1)])
        .unwrap();
    let mut card = Card::new(&sink);
    card.until("playing", || all_playing(&listener, 1));
    heard_at(&mut card, [LEVEL_DB, f64::NAN]);
    listener.stop();
}

/// The marks at This phone's Left and Right are of what it plays itself: an ear with nothing is
/// not measured, and neither is any once the listening is stopped or its session is away.
#[test]
fn the_ears_levels_are_of_what_the_phone_plays() {
    use anyway_route_app::levels::LevelState;
    use anyway_route_core::view::matrix::{col_key, LISTEN_DEVICE};
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("ears");
    let sink = TestSink::new(2, RATE);
    let core = phone(&dir, interface, &sink);
    let group = Ipv4Addr::new(239, 69, 252, 53);
    let sender = Sender::start(interface, "Ears", group, 5169);
    let id = key_of(&sender.stream);
    let mut card = Card::new(&sink);
    card.until("the stream is listed from SAP", || {
        core.streams().iter().any(|s| s.id == id)
    });
    let ears = [1, 2].map(|output| col_key(LISTEN_DEVICE, output));
    let are = || {
        let now = core.levels().now();
        let of = |key: &String| now.iter().find(|m| m.key == *key).unwrap().state;
        [of(&ears[0]), of(&ears[1])]
    };
    core.levels().show(ears.clone());
    assert_eq!(are(), [LevelState::NotMeasured; 2]);
    core.set_listen(patch(source(&id, 1), None)).unwrap();
    card.until("the left ear's level", || {
        are() == [LevelState::Signal, LevelState::NotMeasured]
    });
    // What was sent, to the step of the bar.
    let bar = core.levels().now().iter().map(|m| m.bar).max().unwrap();
    let sent = anyway_route_core::levels::Presence::of(LEVEL_DB);
    assert_eq!(anyway_route_core::levels::Presence::Signal(bar), sent);
    // An interruption: a call comes in.
    core.set_audio_active(false);
    card.until("nothing plays", || are() == [LevelState::NotMeasured; 2]);
    core.set_audio_active(true);
    core.set_listen(patch(source(&id, 1), source(&id, 2)))
        .unwrap();
    card.until("both ears", || are() == [LevelState::Signal; 2]);
    core.stop();
    card.until("stopped", || are() == [LevelState::NotMeasured; 2]);
}

#[test]
fn two_streams_play_one_in_each_ear() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("two");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
    let a = Sender::start_with(
        interface,
        "Stage out",
        Ipv4Addr::new(239, 69, 252, 51),
        5163,
        model,
        tone(LEVEL_DB),
    );
    let b = Sender::start_with(
        interface,
        "Booth mix",
        Ipv4Addr::new(239, 69, 252, 52),
        5165,
        model,
        tone(LEVEL_DB - 10.0),
    );
    let (ka, kb) = (key_of(&a.stream), key_of(&b.stream));
    listener
        .set(&ka, &a.stream, vec![on(Ear::Left, 1)])
        .unwrap();
    listener
        .set(&kb, &b.stream, vec![on(Ear::Right, 1)])
        .unwrap();
    let mut card = Card::new(&sink);
    card.until("both playing", || all_playing(&listener, 2));
    heard_at(&mut card, [LEVEL_DB, LEVEL_DB - 10.0]);
    let report = listener.report();
    assert_eq!(
        report.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
        [ka, kb]
    );
    listener.stop();
}

#[test]
fn repatching_right_leaves_left_playing() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("repatch");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
    let start = |name: &str, last: u8, port: u16, level: f64| {
        Sender::start_with(
            interface,
            name,
            Ipv4Addr::new(239, 69, 252, last),
            port,
            model,
            tone(level),
        )
    };
    let a = start("Stage out", 53, 5167, LEVEL_DB);
    let b = start("Booth mix", 54, 5169, LEVEL_DB - 10.0);
    let c = start("Third mix", 55, 5171, LEVEL_DB - 20.0);
    let (ka, kb, kc) = (key_of(&a.stream), key_of(&b.stream), key_of(&c.stream));
    listener
        .set(&ka, &a.stream, vec![on(Ear::Left, 1)])
        .unwrap();
    listener
        .set(&kb, &b.stream, vec![on(Ear::Right, 1)])
        .unwrap();
    let mut card = Card::new(&sink);
    card.until("both playing", || all_playing(&listener, 2));
    heard_at(&mut card, [LEVEL_DB, LEVEL_DB - 10.0]);
    let before = of(&listener, &ka).unwrap();
    let from = card.out.len();
    listener.remove(&kb);
    listener
        .set(&kc, &c.stream, vec![on(Ear::Right, 1)])
        .unwrap();
    card.until("the new right playing", || all_playing(&listener, 2));
    heard_at(&mut card, [LEVEL_DB, LEVEL_DB - 20.0]);
    render_for(&mut card, Duration::from_millis(500));
    // Every 10 ms block on the left, through the change and after it, at the tone's level.
    for (i, block) in card.out[from..]
        .as_chunks::<{ BLOCK * 2 }>()
        .0
        .iter()
        .enumerate()
    {
        let l = peak_db(block, 0);
        assert!(
            (l - LEVEL_DB).abs() < 1.0,
            "block {i} after the change: left at {l:.2} dBFS{}",
            card.skipped_since(from)
        );
    }
    let after = of(&listener, &ka).unwrap();
    // None of the change's own; a skip of the card's (the machine held the test off) is the
    // card's.
    let skips = card.skips_since(from);
    assert!(
        after.resyncs <= before.resyncs + skips,
        "{after:?}{}",
        card.skipped_since(from)
    );
    assert!(after.received > before.received);
    assert_eq!(listener.streams(), [ka, kc]);
    listener.stop();
}

#[test]
fn one_stream_on_both_ears_is_one_receive() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("one-both");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let a = Sender::start(
        interface,
        "Stage out",
        Ipv4Addr::new(239, 69, 252, 56),
        5173,
    );
    let ka = key_of(&a.stream);
    listener
        .set(&ka, &a.stream, vec![on(Ear::Left, 1), on(Ear::Right, 2)])
        .unwrap();
    let mut card = Card::new(&sink);
    card.until("playing", || all_playing(&listener, 1));
    heard_at(&mut card, [LEVEL_DB, LEVEL_DB]);
    assert_eq!(sink.feeds(), 1);
    assert_eq!(listener.report().len(), 1);
    // R moved within the stream: still one receive.
    listener
        .set(&ka, &a.stream, vec![on(Ear::Left, 1), on(Ear::Right, 1)])
        .unwrap();
    assert_eq!(listener.streams(), std::slice::from_ref(&ka));
    assert_eq!(
        listener.map_of(&ka),
        Some(vec![on(Ear::Left, 1), on(Ear::Right, 1)])
    );
    heard_at(&mut card, [LEVEL_DB, LEVEL_DB]);
    // The feed the change replaced plays on only until its successor sounds.
    render_for(&mut card, Duration::from_millis(600));
    card.until("one feed", || sink.feeds() == 1);
    assert_eq!(listener.report().len(), 1);
    listener.stop();
}

#[test]
fn an_empty_patch_is_silence_and_no_engine() {
    let interface = Ipv4Addr::LOCALHOST;
    let dir = Folder::new("empty");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let a = Sender::start(interface, "Stage out", interface, 5175);
    let ka = key_of(&a.stream);
    listener.set(&ka, &a.stream, both(1)).unwrap();
    let mut card = Card::new(&sink);
    card.until("playing", || all_playing(&listener, 1));
    if cfg!(target_os = "linux") {
        assert!(udp_ports().contains(&a.stream.port));
    }
    listener.remove(&ka);
    assert!(listener.report().is_empty());
    assert!(listener.streams().is_empty());
    heard_at(&mut card, [f64::NAN, f64::NAN]);
    if cfg!(target_os = "linux") {
        // The sender's own socket is not on that port: only the listen's was.
        assert!(
            !udp_ports().contains(&a.stream.port),
            "the stream's port {} still held",
            a.stream.port
        );
    }
}

#[test]
fn streams_of_one_media_clock_play_in_step_by_timestamp() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("in-step");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let p = pair_on(
        &listener,
        interface,
        [60, 61],
        [5181, 5183],
        [Box::new(Ramp), Box::new(Ramp)],
        named_ptp,
    );
    let mut card = Card::new(&sink);
    card.until("both playing", || all_playing(&listener, 2));
    render_for(&mut card, Duration::from_millis(1500));
    let lag = ramp_lag(&mut card);
    eprintln!("shared-clock lag on loopback: {lag} frames");
    assert!(lag.abs() <= 1, "the ears are {lag} frames apart");
    assert_eq!(listener.timing(), ListenTiming::SharedClock);
    listener.stop();
    drop(p);
}

#[test]
fn streams_of_two_clocks_play_by_arrival_and_say_so() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("by-arrival");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let p = pair_on(
        &listener,
        interface,
        [62, 63],
        [5185, 5187],
        [Box::new(Ramp), Box::new(Ramp)],
        |s| {
            let mut s = s.clone();
            s.ref_clock = RefClock::Local;
            s
        },
    );
    let mut card = Card::new(&sink);
    card.until("both playing", || all_playing(&listener, 2));
    render_for(&mut card, Duration::from_millis(1500));
    assert_eq!(
        listener.timing(),
        ListenTiming::ByArrival {
            why: "the streams are not timed by one clock".into()
        }
    );
    // Recorded, not asserted: nothing on the phone can know it.
    eprintln!("by-arrival lag on loopback: {} frames", lag(&card));
    listener.stop();
    drop(p);
}

#[test]
fn a_stall_on_one_stream_raises_both_ears() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("stall");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let p = pair_on(
        &listener,
        interface,
        [64, 65],
        [5189, 5191],
        [tone(LEVEL_DB), tone(LEVEL_DB - 10.0)],
        |s| s.clone(),
    );
    let mut card = Card::new(&sink);
    card.until("both playing", || all_playing(&listener, 2));
    heard_at(&mut card, [LEVEL_DB, LEVEL_DB - 10.0]);
    let start = |k: &str| of(&listener, k).unwrap().delay_ms;
    let (sa, sb) = (start(&p.ka), start(&p.kb));
    // A stall the delay in force does not cover, whatever it is: a machine that held a sender
    // off before now has raised it already (once to 322 ms, which 300 ms does not raise again).
    let stall_ms = sa.max(sb).ceil() as u64 + 34;
    p.b.pause(Duration::from_millis(stall_ms));
    render_for(&mut card, Duration::from_millis(500));
    card.until("both playing again", || all_playing(&listener, 2));
    render_for(&mut card, Duration::from_secs(2));
    let (da, db) = (
        of(&listener, &p.ka).unwrap().delay_ms,
        of(&listener, &p.kb).unwrap().delay_ms,
    );
    eprintln!("a {stall_ms} ms stall on R: delay L {sa:.3} -> {da:.3} ms, R {sb:.3} -> {db:.3} ms");
    // One packet held that long (the sender then skips to the present): the receive's lateness
    // rises by less than the hold. Both ears rise, from the phone's allowance, and end equal.
    assert!(sa >= 250.0 && sb >= 250.0, "delays at the start {sa} {sb}");
    assert!(da > sa + 30.0 && db > sb + 30.0, "delays {da} {db}");
    assert!((da - db).abs() < 1.0, "delays {da} {db}");
    listener.stop();
}

#[test]
fn the_leader_stopping_leaves_the_follower_playing() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("leader-stops");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let Pair { a, b, ka, kb } = pair_on(
        &listener,
        interface,
        [66, 67],
        [5193, 5195],
        [tone(LEVEL_DB), tone(LEVEL_DB - 10.0)],
        named_ptp,
    );
    let mut card = Card::new(&sink);
    card.until("both playing", || all_playing(&listener, 2));
    heard_at(&mut card, [LEVEL_DB, LEVEL_DB - 10.0]);
    assert_eq!(listener.timing(), ListenTiming::SharedClock);
    let before = of(&listener, &kb).unwrap();
    let from = card.out.len();
    drop(a);
    card.until("timed by arrival", || {
        listener.timing()
            == ListenTiming::ByArrival {
                why: "Stage out stopped".into(),
            }
    });
    heard_at(&mut card, [f64::NAN, LEVEL_DB - 10.0]);
    let after = of(&listener, &kb).unwrap();
    // One step, off the leader's clock (and one for each skip of the card's).
    let skips = card.skips_since(from);
    assert!(
        after.resyncs <= before.resyncs + 1 + skips,
        "{before:?} {after:?}{}",
        card.skipped_since(from)
    );
    assert_eq!(after.state, "playing");
    assert_ne!(of(&listener, &ka).unwrap().state, "playing");
    assert_eq!(listener.streams(), [ka, kb]);
    listener.stop();
    drop(b);
}

/// Re-review: the leader's map changed (a new feed of A replaces the one B follows), then B's
/// sender stops. The new feed of A leads (it does not follow B), so with B gone the ears go by
/// arrival and A plays on its own clock.
#[test]
fn a_leader_remapped_still_leads_and_the_follower_stopping_unpairs() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("leader-remapped");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let Pair { a, b, ka, kb } = pair_on(
        &listener,
        interface,
        [82, 83],
        [5223, 5225],
        [tone(LEVEL_DB), tone(LEVEL_DB - 10.0)],
        named_ptp,
    );
    let mut card = Card::new(&sink);
    card.until("both playing", || all_playing(&listener, 2));
    assert_eq!(listener.timing(), ListenTiming::SharedClock);
    listener
        .set(&ka, &named_ptp(&a.stream), vec![on(Ear::Left, 2)])
        .unwrap();
    // The hand-over from A's old feed to its new one done.
    render_for(&mut card, Duration::from_secs(1));
    card.until("one feed each", || sink.feeds() == 2);
    assert_eq!(listener.timing(), ListenTiming::SharedClock);
    assert_eq!(listener.followers(), [(kb.clone(), ka.clone())]);
    drop(b);
    card.until("timed by arrival", || {
        listener.timing()
            == ListenTiming::ByArrival {
                why: "Booth mix stopped".into(),
            }
    });
    heard_at(&mut card, [LEVEL_DB, f64::NAN]);
    assert_eq!(of(&listener, &ka).unwrap().state, "playing");
    assert_eq!(listener.streams(), [ka, kb]);
    listener.stop();
    drop(a);
}

/// Re-review: the follower stays paired across its leader's hand-over (a map change on A),
/// and follows the new feed of A: A stopping then unpairs it.
#[test]
fn a_follower_stays_paired_across_its_leaders_hand_over() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("follower-hand-over");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let Pair { a, b, ka, kb } = pair_on(
        &listener,
        interface,
        [84, 85],
        [5227, 5229],
        [tone(LEVEL_DB), tone(LEVEL_DB - 10.0)],
        named_ptp,
    );
    let mut card = Card::new(&sink);
    card.until("both playing", || all_playing(&listener, 2));
    listener
        .set(&ka, &named_ptp(&a.stream), vec![on(Ear::Left, 2)])
        .unwrap();
    // Paired all through the hand-over.
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(1) {
        card.run();
        assert_eq!(listener.timing(), ListenTiming::SharedClock);
    }
    card.until("one feed each", || sink.feeds() == 2);
    assert_eq!(listener.timing(), ListenTiming::SharedClock);
    assert_eq!(listener.followers(), [(kb.clone(), ka.clone())]);
    drop(a);
    card.until("timed by arrival", || {
        listener.timing()
            == ListenTiming::ByArrival {
                why: "Stage out stopped".into(),
            }
    });
    assert_eq!(of(&listener, &kb).unwrap().state, "playing");
    assert_eq!(listener.streams(), [ka, kb]);
    listener.stop();
    drop(b);
}

/// Review finding 4: the leader stopping leaves the follower by arrival; the leader back, the
/// follower is on the shared clock again once the leader has played for 2 s.
#[test]
fn the_leader_back_pairs_the_ears_again_after_two_seconds() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("leader-back");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let Pair { a, b, ka, kb } = pair_on(
        &listener,
        interface,
        [78, 79],
        [5215, 5217],
        [tone(LEVEL_DB), tone(LEVEL_DB - 10.0)],
        named_ptp,
    );
    let mut card = Card::new(&sink);
    card.until("both playing", || all_playing(&listener, 2));
    assert_eq!(listener.timing(), ListenTiming::SharedClock);
    let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
    let group = a.stream.destination;
    drop(a);
    let leader_stopped = ListenTiming::ByArrival {
        why: listen_timing::stopped("Stage out"),
    };
    card.until("timed by arrival", || listener.timing() == leader_stopped);
    let a = Sender::start_with(interface, "Stage out", group, 5215, model, tone(LEVEL_DB));
    assert_eq!(key_of(&a.stream), ka);
    // The two seconds count from the leader playing again, whatever the follower does: it is
    // the leader's receive that is watched, as the listener watches it.
    card.until("the leader plays again", || {
        of(&listener, &ka).is_some_and(|s| s.state == "playing")
    });
    let back = Instant::now();
    assert_eq!(listener.timing(), leader_stopped);
    card.until("on the shared clock again", || {
        listener.timing() == ListenTiming::SharedClock
    });
    let took = back.elapsed();
    eprintln!("the leader back: shared clock again after {took:?}");
    assert!(took >= Duration::from_millis(1900), "paired after {took:?}");
    heard_at(&mut card, [LEVEL_DB, LEVEL_DB - 10.0]);
    assert_eq!(listener.streams(), [ka, kb]);
    listener.stop();
    drop((a, b));
}

/// What the shared clock is for: two senders whose clocks differ (B 5 ms ahead) but whose
/// descriptions name one media clock play by timestamp, the same stamped instant in both ears;
/// by arrival they would sit 240 frames apart.
#[test]
fn streams_of_one_media_clock_are_aligned_by_timestamp_not_arrival() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("by-timestamp");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let p = pair_ahead(
        &listener,
        interface,
        [68, 69],
        [5197, 5199],
        [Box::new(Ramp), Box::new(Ramp)],
        named_ptp,
        5_000_000,
    );
    let mut card = Card::new(&sink);
    card.until("both playing", || all_playing(&listener, 2));
    render_for(&mut card, Duration::from_millis(1500));
    let lag = ramp_lag(&mut card);
    eprintln!("shared-clock lag, B's sender 5 ms ahead: {lag} frames");
    assert_eq!(listener.timing(), ListenTiming::SharedClock);
    assert!(lag.abs() <= 1, "the ears are {lag} frames apart");
    listener.stop();
    drop(p);
}

/// A source whose timestamps carry a media clock offset of `offset` frames: the audio of an
/// instant is stamped `offset` past the media frame it was taken at, and sent when it would be
/// with none.
struct Offset {
    inner: Box<dyn PacketSource + Send>,
    offset: i64,
}

impl PacketSource for Offset {
    fn fill(
        &mut self,
        frame: i64,
        model: &ClockModel,
        media: &MediaClock,
        samples: &mut [f32],
    ) -> i64 {
        self.inner.fill(frame, model, media, samples) + self.offset
    }
}

/// Review finding 3: the shift between two streams' timestamps is the difference of their
/// described media clock offsets, in the right direction. A is described with offset 100 and
/// B with 40, each stamping to match: one instant is stamped 60 frames apart, and the ears
/// still play it together (with the shift reversed they would be 120 frames apart).
#[test]
fn streams_whose_media_clock_offsets_differ_play_one_instant_together() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("offsets");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let offset_of = |s: &StreamInfo| if s.name == "Stage out" { 100 } else { 40 };
    let p = pair_on(
        &listener,
        interface,
        [76, 77],
        [5211, 5213],
        [
            Box::new(Offset {
                inner: Box::new(Ramp),
                offset: 100,
            }),
            Box::new(Offset {
                inner: Box::new(Ramp),
                offset: 40,
            }),
        ],
        |s| {
            let mut n = named_ptp(s);
            n.media_clock_offset = Some(offset_of(s));
            n
        },
    );
    let mut card = Card::new(&sink);
    card.until("both playing", || all_playing(&listener, 2));
    render_for(&mut card, Duration::from_millis(1500));
    let lag = ramp_lag(&mut card);
    eprintln!("shared-clock lag, offsets 100 and 40: {lag} frames");
    assert_eq!(listener.timing(), ListenTiming::SharedClock);
    assert!(lag.abs() <= 1, "the ears are {lag} frames apart");
    listener.stop();
    drop(p);
}

#[test]
fn streams_of_two_clocks_differing_play_apart_by_arrival() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("apart");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let p = pair_ahead(
        &listener,
        interface,
        [70, 71],
        [5201, 5203],
        [Box::new(Ramp), Box::new(Ramp)],
        |s| s.clone(),
        5_000_000,
    );
    let mut card = Card::new(&sink);
    card.until("both playing", || all_playing(&listener, 2));
    render_for(&mut card, Duration::from_millis(1500));
    // Recorded: the senders' 5 ms shows whole when each is timed by its own arrivals.
    eprintln!(
        "by-arrival lag, B's sender 5 ms ahead: {} frames",
        lag(&card)
    );
    assert!(matches!(listener.timing(), ListenTiming::ByArrival { .. }));
    listener.stop();
    drop(p);
}

/// The 10 ms blocks of `channel` after `from` (an index into the card's samples) quieter than
/// 1 dB under `level`, as (block, level).
fn dips(card: &Card, from: usize, channel: usize, level: f64) -> Vec<(usize, f64)> {
    card.out[from..]
        .as_chunks::<{ BLOCK * 2 }>()
        .0
        .iter()
        .enumerate()
        .map(|(i, b)| (i, peak_db(b, channel)))
        .filter(|(_, l)| (l - level).abs() >= 1.0)
        .collect()
}

/// The ear a map change does not touch plays on through it: one stream on both ears, then R
/// to another stream; R moved within the stream; L and R swapped within the stream (both play
/// on).
#[test]
fn a_map_change_leaves_no_gap_in_the_ear_it_keeps() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("remap");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
    let a = Sender::start_with(
        interface,
        "Stage out",
        Ipv4Addr::new(239, 69, 252, 74),
        5207,
        model,
        tone(LEVEL_DB),
    );
    let c = Sender::start_with(
        interface,
        "Booth mix",
        Ipv4Addr::new(239, 69, 252, 75),
        5209,
        model,
        tone(LEVEL_DB - 10.0),
    );
    let (ka, kc) = (key_of(&a.stream), key_of(&c.stream));
    listener.set(&ka, &a.stream, both(1)).unwrap();
    let mut card = Card::new(&sink);
    card.most_behind = ON_TIME;
    card.until("playing", || all_playing(&listener, 1));
    heard_at(&mut card, [LEVEL_DB, LEVEL_DB]);

    // A on both, then A on L and C on R: L plays on.
    let from = card.out.len();
    listener
        .set(&ka, &a.stream, vec![on(Ear::Left, 1)])
        .unwrap();
    listener
        .set(&kc, &c.stream, vec![on(Ear::Right, 1)])
        .unwrap();
    card.until("both playing", || all_playing(&listener, 2));
    heard_at(&mut card, [LEVEL_DB, LEVEL_DB - 10.0]);
    render_for(&mut card, Duration::from_millis(300));
    let gaps = dips(&card, from, 0, LEVEL_DB);
    eprintln!(
        "L through A both -> A on L, C on R: {} quiet blocks",
        gaps.len()
    );
    assert!(
        gaps.is_empty(),
        "L dipped: {gaps:?}; A now {:?}{}",
        of(&listener, &ka),
        card.skipped_since(from)
    );

    // R moved within A (A on L and R, channel 2 on R): L plays on.
    listener.remove(&kc);
    let from = card.out.len();
    listener
        .set(&ka, &a.stream, vec![on(Ear::Left, 1), on(Ear::Right, 2)])
        .unwrap();
    heard_at(&mut card, [LEVEL_DB, LEVEL_DB]);
    render_for(&mut card, Duration::from_millis(300));
    let gaps = dips(&card, from, 0, LEVEL_DB);
    eprintln!("L through R moved within A: {} quiet blocks", gaps.len());
    assert!(
        gaps.is_empty(),
        "L dipped: {gaps:?}; A now {:?}{}",
        of(&listener, &ka),
        card.skipped_since(from)
    );

    // Swapped within A: channel 2 on L, channel 1 on R. Both ears play on.
    let from = card.out.len();
    listener
        .set(&ka, &a.stream, vec![on(Ear::Left, 2), on(Ear::Right, 1)])
        .unwrap();
    heard_at(&mut card, [LEVEL_DB, LEVEL_DB]);
    render_for(&mut card, Duration::from_millis(300));
    let (l, r) = (
        dips(&card, from, 0, LEVEL_DB),
        dips(&card, from, 1, LEVEL_DB),
    );
    eprintln!(
        "L and R through a swap within A: {} and {} quiet blocks",
        l.len(),
        r.len()
    );
    assert!(l.is_empty() && r.is_empty(), "L {l:?} R {r:?}");
    listener.stop();
}

/// A Route engine's captured input (a sound device or the system's card), as the phone hears it:
/// played, at the delay it started with. (The phone times a stream by its arrivals, so this held
/// before the engine stamped its packets as sent, too: what is checked is that it still does.)
#[test]
fn a_captured_send_of_an_engine_plays_at_the_delay_it_started_with() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let (mut writer, reader) = anyway_stream::capture::buffer(2, RATE, 65_536);
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let began = net::local_now_ns();
    let capturing = std::thread::spawn(move || {
        for block in 0i64.. {
            net::sleep_until(began + (block + 1) * 10_000_000);
            if stopping.load(Ordering::Relaxed) {
                return;
            }
            let samples: Vec<f32> = (0..480)
                .flat_map(|n| {
                    let t = (block * 480 + n) as f64 / f64::from(RATE);
                    [0.1 * (std::f64::consts::TAU * 1000.0 * t).sin() as f32; 2]
                })
                .collect();
            writer.write(&samples, began + block * 10_000_000);
        }
    });
    let feed = anyway_route::source::captured(reader, 2, RATE, &[0, 1]).unwrap();
    let dir = Folder::new("captured");
    let sink = TestSink::new(2, RATE);
    let listener = listener_on(&dir, interface, &sink);
    let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
    let sender = Sender::start_with(
        interface,
        "Stage in",
        Ipv4Addr::new(239, 69, 252, 90),
        5259,
        model,
        feed,
    );
    listener
        .set(&key_of(&sender.stream), &sender.stream, both(1))
        .unwrap();
    let mut card = Card::new(&sink);
    card.until("playing", || all_playing(&listener, 1));
    let levels = heard_at(&mut card, [LEVEL_DB; 2]);
    let started = first(&listener).unwrap();
    render_for(&mut card, Duration::from_secs(3));
    let after = first(&listener).unwrap();
    eprintln!(
        "{levels:?}; delay {} ms, then {}",
        started.delay_ms, after.delay_ms
    );
    assert!((after.delay_ms - started.delay_ms).abs() < 5.0);
    assert_eq!(after.dropouts, started.dropouts);
    listener.stop();
    drop(sender);
    stop.store(true, Ordering::Relaxed);
    capturing.join().unwrap();
}

/// A stream only the phone hears (SAP, no engine) is a row before any ear plays it: a tap on
/// it starts the first listen.
#[test]
fn act_on_a_heard_stream_starts_a_first_listen() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("first");
    let sink = TestSink::new(2, RATE);
    let core = phone(&dir, interface, &sink);
    let sender = Sender::start(
        interface,
        "Lobby feed",
        Ipv4Addr::new(239, 69, 252, 92),
        5245,
    );
    let id = key_of(&sender.stream);
    let mut card = Card::new(&sink);
    card.until("the stream is listed from SAP", || {
        core.streams().iter().any(|s| s.id == id)
    });
    let destination = format!("{}:{}", sender.stream.destination, sender.stream.port);
    let cell = serde_json::json!({
        "type": "cell",
        "row": row_key("Lobby feed", &destination, 2),
        "col": col_key(LISTEN_DEVICE, Ear::Left.output()),
    })
    .to_string();
    core.lock().hold(0);
    core.act("direct".into(), cell).unwrap();
    assert_eq!(core.listen_patch(), patch(source(&id, 2), None));
    card.until("receiving", || {
        core.listen_report()
            .and_then(|r| r.left)
            .is_some_and(|e| e.stats.state == "playing")
    });
    core.stop();
}

/// A tap let go on a Listen crossing toggles the ear: on, then off. The other ear plays the
/// same channel first.
#[test]
fn act_on_a_listen_cell_toggles_the_ear() {
    let Some(interface) = discover::loopback() else {
        return;
    };
    let dir = Folder::new("act");
    let sink = TestSink::new(2, RATE);
    let core = phone(&dir, interface, &sink);
    let sender = Sender::start(interface, "Act test", Ipv4Addr::new(239, 69, 252, 90), 5241);
    let id = key_of(&sender.stream);
    let mut card = Card::new(&sink);
    card.until("the stream is listed from SAP", || {
        core.streams().iter().any(|s| s.id == id)
    });
    assert_eq!(core.listen_note(), "");
    core.set_listen(patch(None, source(&id, 1))).unwrap();
    card.until("receiving", || {
        core.listen_report()
            .and_then(|r| r.right)
            .is_some_and(|e| e.stats.state == "playing")
    });

    let (name, destination) = (
        "Act test",
        format!("{}:{}", sender.stream.destination, sender.stream.port),
    );
    let cell = serde_json::json!({
        "type": "cell",
        "row": row_key(name, &destination, 1),
        "col": col_key(LISTEN_DEVICE, Ear::Left.output()),
    })
    .to_string();
    core.lock().hold(0);
    let said = core.act("direct".into(), cell.clone()).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&said).unwrap(),
        serde_json::json!({
            "said": "\u{2068}Act test\u{2069} 1 → \u{2068}Listen\u{2069} \u{2068}Left\u{2069} · done",
            "open": null,
        })
    );
    assert_eq!(core.listen_patch(), patch(source(&id, 1), source(&id, 1)));
    card.until("both playing", || both_say(&core, "playing"));
    assert_eq!(core.listen_note(), "Both ears play Act test.");

    core.act("direct".into(), cell.clone()).unwrap();
    assert_eq!(core.listen_patch(), patch(None, source(&id, 1)));

    // Locked, it only opens; a crossing that is gone is refused.
    let said = core.act("locked".into(), cell).unwrap();
    let said: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert_eq!(
        (&said["said"], &said["open"]["type"]),
        (&"".into(), &"trace".into())
    );
    assert_eq!(core.listen_patch(), patch(None, source(&id, 1)));
    let gone = serde_json::json!({ "type": "cell", "row": "x", "col": "y" }).to_string();
    assert_eq!(
        core.act("direct".into(), gone),
        Err(CoreError::Refused {
            reason: anyway_route_app::words::NO_SQUARE.into()
        })
    );
    core.stop();
}
