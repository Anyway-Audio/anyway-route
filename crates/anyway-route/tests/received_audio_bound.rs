// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The bound on the memory received audio takes, with real sessions on loopback, in a program of its own: the bound is the whole program's.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::net::{Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyway_route::core::core::{lock, Core, NewPatch, Shared};
use anyway_route::core::health::AlertKind;
use anyway_route::core::patch::{MapEntry, PathEntry, Subscription};
use anyway_route::core::profile::{audio_bytes, Profile};
use anyway_route::core::resolve::{Action, Fine, Report, SecondPath, Sighting};
use anyway_route::core::send_state::SendRules;
use anyway_route::core::store::Store;
use anyway_route::discover::Discover;
use anyway_route::engine::{Clock, Engine, EngineOptions};
use anyway_route::runner::{Runner, BLOCK_OUTPUTS};
use anyway_route::send_runner::SessionSends;
use anyway_route::sink::{Sink, TestSink};
use anyway_stream::browse::{Lookup, StreamEvent};
use anyway_stream::clock::{ClockModel, MediaClock};
use anyway_stream::net::local_now_ns;
use anyway_stream::proto::pcm::Encoding;
use anyway_stream::proto::sdp::{RefClock, StreamInfo};
use anyway_stream::ring::{buffer_bytes, ring_of, set_buffer_limit, ChannelSet};
use anyway_stream::send_session::{PacketSource, SendConfig, SendSession, Tone};

mod common;
use common::{waited_ms, waits, WAITED_MS};

const OUTPUTS: usize = 64;
/// 10 ms.
const BLOCK: usize = 480;

/// Multicast groups that no other program of these tests sends to on this computer, nor another run of
/// this one: a receiver plays whichever sender of a group comes first, and goes over to another when that
/// one pauses, so with two of them what is heard says nothing of the engine. A number of its own is the
/// port that only one program can hold, for as long as it runs.
fn own_group(last: u8) -> Ipv4Addr {
    static OWN: OnceLock<(u8, UdpSocket)> = OnceLock::new();
    let free = |n: u8| {
        let held = UdpSocket::bind((Ipv4Addr::LOCALHOST, 24_100 + u16::from(n)));
        held.ok().map(|socket| (n, socket))
    };
    let own = OWN.get_or_init(|| (100..200).find_map(free).expect("a group of its own"));
    Ipv4Addr::new(239, 69, own.0, last)
}

/// The threads that send a test's streams. They end with the test, also with one that fails: else they
/// would go on sending in the next test, to the groups that it uses itself.
#[derive(Default)]
struct Senders {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Senders {
    /// `send` sends until it is told to stop.
    fn start(&mut self, send: impl FnOnce(&AtomicBool) + Send + 'static) {
        let stop = self.stop.clone();
        self.threads.push(std::thread::spawn(move || send(&stop)));
    }
}

impl Drop for Senders {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let ended = thread.join();
            assert!(ended.is_ok() || std::thread::panicking(), "a sender failed");
        }
    }
}

fn stream(n: u8, channels: u16, sample_rate: u32) -> StreamInfo {
    StreamInfo {
        name: format!("anyway-route bound {n}"),
        origin: Ipv4Addr::LOCALHOST,
        session_id: u64::from(n),
        session_version: 1,
        destination: own_group(n),
        port: 5204 + 2 * u16::from(n),
        ttl: 0,
        payload_type: 97,
        encoding: Encoding::L24,
        sample_rate,
        channels,
        frames_per_packet: 6,
        ref_clock: RefClock::Local,
        media_clock_offset: Some(0),
        source: None,
    }
}

fn join(n: u8, channels: u16, sample_rate: u32) -> Action {
    Action::Join {
        id: u32::from(n),
        stream: stream(n, channels, sample_rate),
        second: None,
        wait_for_ptp_ms: 0,
        stream_clock: true,
        listen: false,
        watch: false,
        from: [Some(Ipv4Addr::LOCALHOST); 2],
        over_running: false,
    }
}

/// `channels` (from 0) on the first outputs.
fn on(channels: impl IntoIterator<Item = u16>) -> Option<Vec<Option<u16>>> {
    let mut map: Vec<_> = channels.into_iter().map(Some).collect();
    map.resize(OUTPUTS, None);
    Some(map)
}

struct Rig {
    runner: Runner,
    sink: TestSink,
    began: Option<i64>,
    rendered: i64,
    /// How often a block came that much too late: the computer stood still.
    stood_still: u32,
}

/// The tests one after another: the bound is the whole program's.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_buffer_limit(usize::MAX);
    turn
}

impl Rig {
    fn new() -> Rig {
        let sink = TestSink::new(OUTPUTS, 48_000);
        let opened = sink.clone();
        let open = Box::new(move || Ok(Box::new(opened.clone()) as Box<dyn Sink>));
        let mut rig = Rig {
            runner: Runner::new(Ipv4Addr::LOCALHOST, open),
            sink,
            began: None,
            rendered: 0,
            stood_still: 0,
        };
        rig.runner.open_if_missing();
        rig
    }

    /// For how many ms of `ms`, heard after `lead` ms, each output is silent: `want`, or it fails.
    /// When the computer stood still meanwhile that says nothing of the program (the senders stood
    /// still as well: 100 to 200 ms of it are 6 to 186 ms of silence here), and it listens again,
    /// ten times at most.
    fn is_silent(&mut self, lead: usize, ms: usize, want: [usize; 4]) {
        for n in 1.. {
            let before = (waits(), self.stood_still);
            self.hear(lead);
            let heard = self.hear(ms);
            let silent = heard.each_ref().map(|o| silent_ms(o));
            if silent == want {
                return;
            }
            let waited = waited_ms(&before.0);
            let stood = self.stood_still - before.1;
            assert!(
                n < 10 && (waited >= WAITED_MS || stood > 0),
                "{silent:?} ms silent, not {want:?}; a thread waited {waited} ms for a processor, \
                 {stood} blocks late; silent from, for (ms): {:?}",
                heard.map(|o| gaps(&o))
            );
        }
    }

    /// What the last four outputs play for `ms`, in real time.
    fn hear(&mut self, ms: usize) -> [Vec<f32>; 4] {
        let mut heard = [const { Vec::new() }; 4];
        for _ in 0..ms / 10 {
            // The sink's clock is the time by which its next block is due.
            let began = *self.began.get_or_insert_with(local_now_ns);
            self.rendered += 1;
            let due = began + self.rendered * 10_000_000;
            let block = self.sink.render(BLOCK);
            for frame in block.as_chunks::<OUTPUTS>().0 {
                for (out, sample) in heard.iter_mut().zip(&frame[60..]) {
                    out.push(*sample);
                }
            }
            self.runner.collect();
            self.runner.reports(local_now_ns());
            let wait = due - local_now_ns();
            self.stood_still += u32::from(-wait > STOOD_STILL_NS);
            if wait > 0 {
                std::thread::sleep(Duration::from_nanos(wait as u64));
            }
        }
        heard
    }

    /// Renders and reports for `ms` of real time, as the engine and the card do. The runner goes
    /// by the clock, so on a slow computer the blocks that are due by then come at once, and
    /// `ms` does not become longer.
    fn run(&mut self, ms: u64) {
        let began = Instant::now();
        let mut blocks = 0;
        while blocks < ms / 10 {
            let due = (began.elapsed().as_millis() as u64 / 10 + 1).min(ms / 10);
            while blocks < due {
                self.sink.render(BLOCK);
                blocks += 1;
            }
            self.runner.collect();
            self.runner.reports(local_now_ns());
            let next = Duration::from_millis(due * 10);
            std::thread::sleep(next.saturating_sub(began.elapsed()));
        }
    }

    fn report(&mut self, id: u32) -> Report {
        let reports = self.runner.reports(local_now_ns());
        let found = reports.into_iter().find(|(i, _)| *i == id);
        found.expect("a report").1
    }

    /// (it has a session, how many channels it finds no room for)
    fn is(&mut self, id: u32) -> (bool, Option<u16>) {
        let r = self.report(id);
        assert_eq!(r.failed, None);
        (r.joined, r.no_room)
    }
}

#[test]
fn received_audio_keeps_to_its_bound() {
    let _turn = turn();
    let mut rig = Rig::new();
    // What is reckoned is what Anyway Stream takes, at each rate, for the channels used.
    for (rate, channels) in [
        (44_100, 2..4),
        (48_000, 0..1),
        (48_000, 0..64),
        (96_000, 5..13),
        (192_000, 0..2),
    ] {
        let used = channels.len() as u16;
        if let Err(e) = rig.runner.apply(&join(1, 64, rate), on(channels)) {
            eprintln!("{e}: skipped");
            return;
        }
        assert_eq!(rig.is(1), (true, None));
        let reckoned = audio_bytes(rate, used);
        assert_eq!(buffer_bytes() as u64, reckoned, "{used} at {rate}");
        rig.runner.apply(&Action::Leave { id: 1 }, None).unwrap();
        rig.run(100);
        assert_eq!(buffer_bytes(), 0);
    }

    // A small device, full: eight stereo streams, two of them of 64 channels.
    let most = Profile::Small.audio_bytes();
    set_buffer_limit(most as usize);
    for n in 1..=8 {
        let channels = if n > 6 { 64 } else { 2 };
        rig.runner
            .apply(&join(n, channels, 48_000), on([0, 1]))
            .unwrap();
        assert_eq!(rig.is(u32::from(n)), (true, None));
    }
    assert_eq!(buffer_bytes() as u64, most);
    // One more waits, and is told to be held after a second, by how much it uses.
    rig.runner.apply(&join(9, 64, 48_000), on(0..64)).unwrap();
    assert_eq!(rig.is(9), (false, None));
    rig.run(1_200);
    assert_eq!(rig.is(9), (false, Some(64)));

    // Joined again with every byte taken: its own room, once its feed has faded, and it is
    // never told as held.
    rig.runner.apply(&join(3, 2, 48_000), on([0, 1])).unwrap();
    for _ in 0..30 {
        assert_eq!(rig.is(3).1, None);
        rig.run(10);
    }
    assert_eq!(rig.is(3), (true, None));
    // Given other channels: within the memory it has.
    let refeed = Action::Refeed { id: 8 };
    rig.runner.apply(&refeed, on([40, 41])).unwrap();
    rig.run(50);
    assert_eq!(rig.is(8), (true, None));
    assert_eq!(buffer_bytes() as u64, most);
    // More channels than there is room for: two of them play, and the rest waits.
    let why = rig.runner.apply(&refeed, on(0..12)).unwrap_err();
    assert!(
        why.contains("no room for its audio: 12 channels") && why.contains("what fits plays"),
        "{why}"
    );
    rig.run(50);
    let report = rig.report(8);
    assert!(report.joined && report.change_waits, "{report:?}");
    assert_eq!(report.audio_bytes, audio_bytes(48_000, 2));
    rig.runner.apply(&refeed, on([40, 41])).unwrap();
    assert!(!rig.report(8).change_waits);

    // No packet came for any of them: after 5 s they give their audio's memory to the one that
    // waits (4 of the 8 MB; their marks stay). That is enough for 12 channels.
    rig.runner
        .apply(&Action::Refeed { id: 9 }, on(0..12))
        .unwrap();
    rig.run(500);
    assert_eq!(rig.is(9), (false, Some(12)));
    rig.run(4_500);
    assert_eq!(rig.is(9), (true, None));
    assert!(buffer_bytes() as u64 <= most);
    assert_eq!(rig.is(1), (true, None), "it listens on");
    // Fewer channels: the memory of the others is given back while the session goes on.
    let taken = buffer_bytes() as u64;
    rig.runner
        .apply(&Action::Refeed { id: 9 }, on([0, 1]))
        .unwrap();
    rig.run(2_200);
    let ten = audio_bytes(48_000, 12) - audio_bytes(48_000, 2);
    assert_eq!(buffer_bytes() as u64, taken - ten);
    rig.runner.stop_all();
    set_buffer_limit(usize::MAX);
}

/// A stream joined again, as when its sender moves, waits for the memory it has just given up,
/// which is back once its feed has faded: with room for one of its channels meanwhile it does
/// not begin with that one, which would leave the rest to others.
#[test]
fn a_stream_joined_again_waits_for_all_it_had() {
    let _turn = turn();
    let mut rig = Rig::new();
    let (one, four) = (audio_bytes(48_000, 1), audio_bytes(48_000, 4));
    set_buffer_limit((four + one) as usize);
    if let Err(e) = rig.runner.apply(&join(1, 8, 48_000), on(0..4)) {
        eprintln!("{e}: skipped");
        return;
    }
    rig.run(100);
    assert_eq!(rig.is(1), (true, None));
    // Nothing is rendered yet, so its feed has not faded.
    rig.runner.apply(&join(1, 8, 48_000), on(0..4)).unwrap();
    assert_eq!(rig.is(1), (false, None));
    assert_eq!(buffer_bytes() as u64, four);
    rig.run(500);
    let report = rig.report(1);
    assert!(report.joined && !report.change_waits, "{report:?}");
    assert_eq!(report.audio_bytes, four);
    rig.runner.stop_all();
    set_buffer_limit(usize::MAX);
}

/// An output given another channel, with room: the memory of the channel it had is kept for as
/// long as the feed that has it may be heard, and goes with it. (Given back a pass too early, the
/// output was silent for 180 ms.)
#[test]
fn a_replaced_channel_keeps_its_memory_until_its_feed_goes() {
    let _turn = turn();
    let mut rig = Rig::new();
    if let Err(e) = rig.runner.apply(&join(1, 8, 48_000), on([0])) {
        eprintln!("{e}: skipped");
        return;
    }
    rig.run(400);
    let (one, two) = (audio_bytes(48_000, 1), audio_bytes(48_000, 2));
    assert_eq!(rig.report(1).audio_bytes, one);
    let change = Action::Refeed { id: 1 };
    for channel in [1, 2, 3, 0] {
        rig.runner.apply(&change, on([channel])).unwrap();
        // Nobody sends, so nobody has heard the feed before: it is taken back, and until the card has
        // said so it may begin.
        assert_eq!(rig.report(1).audio_bytes, two);
        rig.run(100);
        assert_eq!(rig.report(1).audio_bytes, one);
    }
    rig.runner.stop_all();
    set_buffer_limit(usize::MAX);
}

/// Milliseconds of `heard` (one output) with next to nothing in them.
fn silent_ms(heard: &[f32]) -> usize {
    let quiet = |ms: &[f32]| ms.iter().all(|s| s.abs() < 0.01);
    heard.chunks(48).filter(|ms| quiet(ms)).count()
}

/// Each stretch of those: from which ms, and how many.
fn gaps(heard: &[f32]) -> Vec<(usize, usize)> {
    let mut all: Vec<(usize, usize)> = Vec::new();
    for (at, ms) in heard.chunks(48).enumerate() {
        if silent_ms(ms) == 0 {
            continue;
        }
        match all.last_mut() {
            Some((from, n)) if *from + *n == at => *n += 1,
            _ => all.push((at, 1)),
        }
    }
    all
}

/// A change of map never takes away the sound of an output it keeps, with every byte taken: the
/// change is made within the memory the stream has, or in part, and the rest waits.
#[test]
fn a_change_never_silences_what_it_keeps() {
    let _turn = turn();
    let mut config = SendConfig::new("anyway-route bound tone", 8);
    config.destination = Some(own_group(100));
    let model = ClockModel::fixed(local_now_ns(), 1_797_000_000_000_000_000);
    let Ok(mut send) = SendSession::open(Ipv4Addr::LOCALHOST, config, None, model) else {
        eprintln!("cannot send on loopback here: skipped");
        return;
    };
    let tone = send.stream().clone();
    let mut senders = Senders::default();
    senders.start(move |stop| {
        let mut source = Tone::new(1_000.0, -20.0, 48_000, 8);
        while !stop.load(Ordering::Relaxed) {
            send.send_next(&mut source);
        }
    });
    let mut rig = Rig::new();
    // Room for a stream nobody sends, and two channels of the tone.
    let two = audio_bytes(48_000, 2);
    set_buffer_limit(2 * two as usize);
    if let Err(e) = rig.runner.apply(&join(50, 2, 48_000), on([0, 1])) {
        eprintln!("{e}: skipped");
        return;
    }
    let played = Action::Join {
        id: 1,
        stream: tone,
        second: None,
        wait_for_ptp_ms: 0,
        stream_clock: true,
        listen: false,
        watch: false,
        from: [Some(Ipv4Addr::LOCALHOST); 2],
        over_running: false,
    };
    let map = |channels: [Option<u16>; 4]| {
        let mut map = vec![None; OUTPUTS];
        map[60..].copy_from_slice(&channels);
        Some(map)
    };
    let change = Action::Refeed { id: 1 };
    rig.runner
        .apply(&played, map([Some(0), Some(1), None, None]))
        .unwrap();
    rig.hear(1_000);
    let heard = rig.hear(500);
    assert_eq!(heard.map(|o| silent_ms(&o)), [0, 0, 500, 500]);

    // Another channel on the second output, with no room for a third: the first plays on.
    rig.runner
        .apply(&change, map([Some(0), Some(5), None, None]))
        .unwrap();
    let [first, second, ..] = rig.hear(1_000);
    let (kept, changed) = (silent_ms(&first), silent_ms(&second));
    println!("measured: the output kept silent {kept} ms, the one changed {changed} ms");
    assert_eq!(kept, 0);
    assert!(changed < 1_000, "{changed}");

    // Two more channels: no room, so all plays on as it did.
    let more = map([Some(0), Some(5), Some(2), Some(3)]);
    let why = rig.runner.apply(&change, more).unwrap_err();
    assert!(why.contains("no room for its audio: 4 channels"), "{why}");
    let heard = rig.hear(500);
    assert_eq!(heard.map(|o| silent_ms(&o)), [0, 0, 500, 500]);
    assert!(rig.report(1).change_waits);
    // The second output is taken away while the change waits: it stops, the first plays on, and
    // there is room for one of those that wait.
    let less = map([Some(0), None, Some(2), Some(3)]);
    rig.runner.apply(&change, less).unwrap_err();
    rig.hear(400);
    let heard = rig.hear(300);
    assert_eq!(heard.map(|o| silent_ms(&o)), [0, 300, 0, 300]);
    assert!(rig.report(1).change_waits);
    // Neither of its outputs is left: they stop, and the first two of the new ones play.
    let others = map([None; 4]).map(|mut m| {
        m[..4].copy_from_slice(&[Some(4), Some(6), Some(2), Some(3)]);
        m
    });
    rig.runner.apply(&change, others.clone()).unwrap_err();
    rig.hear(400);
    let heard = rig.hear(100);
    assert_eq!(heard.map(|o| silent_ms(&o)), [100; 4]);
    assert_eq!(rig.is(1), (true, None));
    assert!(rig.report(1).change_waits);
    assert_eq!(rig.report(1).audio_bytes, two);
    // Joined again meanwhile, as when its sender moves.
    let _ = rig.runner.apply(&played, others);
    // Back to the two there is room for.
    rig.runner
        .apply(&change, map([Some(0), Some(5), None, None]))
        .unwrap();
    rig.hear(500);
    assert_eq!(rig.is(1), (true, None));
    let more = map([Some(0), Some(5), Some(2), Some(3)]);
    let _ = rig.runner.apply(&change, more);
    // The stream nobody sends gives its room up 5 s after it began, and the change is made,
    // the outputs that stay never silent.
    let began = std::time::Instant::now();
    while rig.report(1).change_waits {
        assert!(began.elapsed().as_secs() < 8, "{:?}", rig.report(1));
        let [first, second, ..] = rig.hear(100);
        assert_eq!((silent_ms(&first), silent_ms(&second)), (0, 0));
    }
    let [first, second, ..] = rig.hear(1_000);
    assert_eq!((silent_ms(&first), silent_ms(&second)), (0, 0));
    let heard = rig.hear(200);
    assert_eq!(heard.map(|o| silent_ms(&o)), [0; 4]);
    drop(senders);
    rig.runner.stop_all();
    set_buffer_limit(usize::MAX);
}

/// A session that takes the place of one that plays (a path is added) needs its memory beside
/// that one's. Without it what plays goes on, and may be changed, and the state says that the
/// change of paths waits; once there is room it is made, with no break, and what the old session
/// had is given back.
#[test]
fn a_session_with_no_memory_beside_the_one_that_plays_waits_for_it() {
    let _turn = turn();
    let mut config = SendConfig::new("anyway-route bound beside", 8);
    config.destination = Some(own_group(113));
    let model = ClockModel::fixed(local_now_ns(), 1_797_000_000_000_000_000);
    let Ok(mut send) = SendSession::open(Ipv4Addr::LOCALHOST, config, None, model) else {
        eprintln!("cannot send on loopback here: skipped");
        return;
    };
    let stream = send.stream().clone();
    let mut senders = Senders::default();
    senders.start(move |stop| {
        let mut source = Tone::new(1_000.0, -20.0, 48_000, 8);
        while !stop.load(Ordering::Relaxed) {
            send.send_next(&mut source);
        }
    });
    let join = |over_running| Action::Join {
        id: 1,
        stream: stream.clone(),
        second: None,
        wait_for_ptp_ms: 0,
        stream_clock: true,
        listen: false,
        watch: false,
        from: [Some(Ipv4Addr::LOCALHOST); 2],
        over_running,
    };
    let map = |channels: [Option<u16>; 4]| {
        let mut map = vec![None; OUTPUTS];
        map[60..].copy_from_slice(&channels);
        Some(map)
    };
    let mut rig = Rig::new();
    rig.runner.set_second_retry_ms(100, 400);
    let (one, two) = (audio_bytes(48_000, 1), audio_bytes(48_000, 2));
    // For two channels and one more, which another session cannot begin with.
    set_buffer_limit((two + two - one) as usize);
    let stereo = map([Some(0), Some(1), None, None]);
    if let Err(e) = rig.runner.apply(&join(false), stereo.clone()) {
        eprintln!("{e}: skipped");
        return;
    }
    rig.hear(1_000);
    let why = rig.runner.apply(&join(true), stereo).unwrap_err();
    assert!(
        why.contains("no memory for it beside what plays; what plays goes on"),
        "{why}"
    );
    let waits = |r: &Report| match &r.second_path {
        SecondPath::NotPlayed(why) => why.contains("a change of its paths waits: no memory"),
        _ => false,
    };
    let heard = rig.hear(1_000);
    assert_eq!(heard.map(|o| silent_ms(&o)), [0, 0, 1_000, 1_000]);
    let r = rig.report(1);
    assert!(waits(&r) && r.joined && r.no_room.is_none(), "{r:?}");
    // Its map is changed meanwhile, as ever.
    let other = map([Some(0), Some(5), None, None]);
    let change = Action::Refeed { id: 1 };
    rig.runner.apply(&change, other.clone()).unwrap();
    let [first, ..] = rig.hear(1_000);
    assert_eq!(silent_ms(&first), 0);
    assert!(waits(&rig.report(1)));
    // Room: the change is made, on the map as it is now.
    set_buffer_limit(usize::MAX);
    let began = std::time::Instant::now();
    while waits(&rig.report(1)) {
        assert!(began.elapsed().as_secs() < 5, "never made");
        let [first, second, ..] = rig.hear(10);
        assert_eq!((silent_ms(&first), silent_ms(&second)), (0, 0));
    }
    // A change right after it, while the old session is what is heard: it waits for the new one.
    let last = map([Some(0), Some(5), Some(2), None]);
    rig.hear(30);
    rig.runner.apply(&change, last).unwrap();
    let [first, second, third, _] = rig.hear(1_500);
    assert_eq!((silent_ms(&first), silent_ms(&second)), (0, 0));
    let late = silent_ms(&third);
    println!("measured: a change right after a new session is heard after {late} ms");
    assert!(late < 1_000, "{late}");
    assert_eq!(rig.sink.feeds(), 1);
    assert_eq!(buffer_bytes() as u64, audio_bytes(48_000, 3));
    // Changed and changed back right after another new session: it never falls back on the old
    // one, which goes.
    let now = map([Some(0), Some(5), Some(2), None]);
    rig.runner.apply(&join(true), now.clone()).unwrap();
    rig.hear(30);
    let _ = rig
        .runner
        .apply(&change, map([Some(0), Some(1), Some(2), None]));
    rig.hear(30);
    let _ = rig.runner.apply(&change, now);
    let heard = rig.hear(1_500);
    assert_eq!(heard.map(|o| silent_ms(&o)), [0, 0, 0, 1_500]);
    assert_eq!(rig.sink.feeds(), 1);
    drop(senders);
    rig.runner.stop_all();
    set_buffer_limit(usize::MAX);
}

/// What plays on while a change waits is the old stream's, on the outputs it still has: it is no
/// part of a join to another stream, nor of one whose outputs have gone to another meanwhile.
#[test]
fn a_join_takes_along_only_what_is_still_its_own() {
    let _turn = turn();
    let mut senders = Senders::default();
    let mut streams = Vec::new();
    for group in [111, 112] {
        let mut config = SendConfig::new(format!("anyway-route bound own {group}"), 8);
        config.destination = Some(own_group(group));
        let model = ClockModel::fixed(local_now_ns(), 1_797_000_000_000_000_000);
        let Ok(mut send) = SendSession::open(Ipv4Addr::LOCALHOST, config, None, model) else {
            eprintln!("cannot send on loopback here: skipped");
            return;
        };
        streams.push(send.stream().clone());
        senders.start(move |stop| {
            let mut source = Tone::new(1_000.0, -20.0, 48_000, 8);
            while !stop.load(Ordering::Relaxed) {
                send.send_next(&mut source);
            }
        });
    }
    let join = |id: u32, stream: usize| Action::Join {
        id,
        stream: streams[stream].clone(),
        second: None,
        wait_for_ptp_ms: 0,
        stream_clock: true,
        listen: false,
        watch: false,
        from: [Some(Ipv4Addr::LOCALHOST); 2],
        over_running: false,
    };
    let map = |channels: [Option<u16>; 4]| {
        let mut map = vec![None; OUTPUTS];
        map[60..].copy_from_slice(&channels);
        Some(map)
    };
    let leave = Action::Leave { id: 1 };
    let change = Action::Refeed { id: 1 };
    let two = map([Some(0), Some(1), None, None]);
    let four = map([Some(0), Some(1), Some(2), Some(3)]);
    let mut rig = Rig::new();
    // Room for a stream of two channels and one of one.
    let room = audio_bytes(48_000, 2) + audio_bytes(48_000, 1);
    set_buffer_limit(room as usize);
    if let Err(e) = rig.runner.apply(&join(1, 0), two.clone()) {
        eprintln!("{e}: skipped");
        return;
    }
    rig.runner
        .apply(
            &join(2, 1),
            map([None; 4]).map(|mut m| {
                m[0] = Some(7);
                m
            }),
        )
        .unwrap();
    rig.hear(1_000);
    rig.runner.apply(&change, four.clone()).unwrap_err();
    rig.is_silent(0, 500, [0, 0, 500, 500]);
    // Another stream in its place, on other channels there is no room for: nothing of it sounds
    // on the old map.
    rig.runner.apply(&leave, None).unwrap();
    rig.runner
        .apply(&join(1, 1), map([Some(2), Some(3), Some(4), Some(5)]))
        .unwrap();
    rig.hear(400);
    let heard = rig.hear(1_000);
    assert_eq!(heard.map(|o| silent_ms(&o)), [1_000; 4]);
    assert_eq!(rig.is(1), (false, Some(4)));

    // Back to the first, with a change that waits; its first output goes to the other stream,
    // and it joins again with a map that no longer has it.
    rig.runner.apply(&join(1, 0), two).unwrap();
    rig.hear(1_000);
    rig.runner.apply(&change, four).unwrap_err();
    rig.hear(200);
    rig.runner
        .apply(&Action::Refeed { id: 2 }, map([Some(7), None, None, None]))
        .unwrap();
    rig.runner.apply(&leave, None).unwrap();
    let rest = map([None, Some(1), Some(2), Some(3)]);
    rig.runner.apply(&join(1, 0), rest).unwrap();
    // Output 61 is the other stream's, 62 played on, and what 61 had is room for 63.
    rig.is_silent(1_000, 1_000, [0, 0, 0, 1_000]);
    drop(senders);
    rig.runner.stop_all();
    set_buffer_limit(usize::MAX);
}

/// Every sample of a channel says which stream and channel it is.
struct Says {
    stream: usize,
}

/// The streams of the random test, their channels, and the outputs they are played on.
const STREAMS: usize = 4;
const CHANNELS: usize = 8;
const HEARD: usize = 8;
/// The first of them on another sound device than the engine's card.
const ELSEWHERE: usize = 5;

/// The most frames of a fade: 20 ms.
const MOST_FADE: usize = 960;

fn level(stream: usize, channel: u16) -> f32 {
    (stream * CHANNELS + usize::from(channel) + 1) as f32 / 40.0
}

impl PacketSource for Says {
    fn fill(&mut self, frame: i64, _: &ClockModel, _: &MediaClock, samples: &mut [f32]) -> i64 {
        for frame in samples.as_chunks_mut::<CHANNELS>().0 {
            for (channel, sample) in (0..).zip(frame) {
                *sample = level(self.stream, channel);
            }
        }
        frame
    }
}

/// xorshift64*: a seed gives the same run again.
struct Dice(u64);

impl Dice {
    /// 0 to n - 1.
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % n
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for n in (1..items.len()).rev() {
            items.swap(n, self.roll(n + 1));
        }
    }
}

type Outputs<T> = [Option<T>; HEARD];

/// What the model knows: the stream each subscription is of, and which subscription and channel
/// each output is asked to play. An output belongs to one subscription, as in the patch.
#[derive(Clone, PartialEq, Debug)]
struct Asked {
    of: [usize; STREAMS],
    outputs: Outputs<(usize, u16)>,
}

impl Asked {
    fn map(&self, sub: usize) -> Option<Vec<Option<u16>>> {
        let mut map = vec![None; BLOCK_OUTPUTS + HEARD];
        for (output, asked) in self.outputs.iter().enumerate() {
            let at = match output.checked_sub(ELSEWHERE) {
                None => output,
                Some(there) => BLOCK_OUTPUTS + there,
            };
            map[at] = asked.filter(|(s, _)| *s == sub).map(|(_, c)| c);
        }
        map.iter().any(Option::is_some).then_some(map)
    }

    /// The stream and channel an output is asked to play.
    fn on(&self, output: usize) -> Option<(usize, u16)> {
        self.outputs[output].map(|(sub, channel)| (self.of[sub], channel))
    }
}

/// How late a sleep may end before the machine counts as having stood still.
const STOOD_STILL_NS: i64 = 30_000_000;

struct Random {
    runner: Runner,
    sink: TestSink,
    opens: Arc<Mutex<TestSink>>,
    streams: Vec<StreamInfo>,
    asked: Asked,
    /// Which subscriptions the runner was told to join.
    joined: [bool; STREAMS],
    device: bool,
    /// The other device; None: it is away.
    second: Option<TestSink>,
    began_ns: i64,
    rendered: i64,
    /// The other device's outputs, and its frames in 10 ms: each that comes is of another width
    /// and rate.
    kind: (usize, usize),
    /// How often a sleep ended far too late: no thread waited for a processor, as far as the
    /// system knows, and the machine stood still (a virtual one, say).
    stood_still: u32,
    /// What each output played at the end of the last step.
    sounded: Outputs<(usize, u16)>,
}

impl Random {
    fn runner(opens: &Arc<Mutex<TestSink>>) -> Runner {
        let opens = opens.clone();
        let open = Box::new(move || {
            let sink = opens.lock().unwrap().clone();
            Ok(Box::new(sink) as Box<dyn Sink>)
        });
        Runner::new(Ipv4Addr::LOCALHOST, open)
    }

    /// As the engine does before it applies an edit.
    fn tell_wanted(&mut self) {
        let mut wanted = vec![None; BLOCK_OUTPUTS + HEARD];
        for (output, asked) in self.asked.outputs.iter().enumerate() {
            let at = match output.checked_sub(ELSEWHERE) {
                None => output,
                Some(there) => BLOCK_OUTPUTS + there,
            };
            wanted[at] = asked.map(|(sub, _)| sub as u32);
        }
        self.runner.set_wanted(wanted, BTreeSet::new());
    }

    fn join(&mut self, sub: usize) {
        self.join_anew(sub, false);
    }

    /// `over`: what plays goes on until the new session sounds, as when a path is added.
    fn join_anew(&mut self, sub: usize, over: bool) {
        self.tell_wanted();
        let action = Action::Join {
            id: sub as u32,
            stream: self.streams[self.asked.of[sub]].clone(),
            second: None,
            wait_for_ptp_ms: 0,
            stream_clock: true,
            listen: false,
            watch: false,
            from: [Some(Ipv4Addr::LOCALHOST); 2],
            over_running: over,
        };
        let map = self.asked.map(sub);
        self.joined[sub] = map.is_some();
        if map.is_some() {
            let _ = self.runner.apply(&action, map);
        }
    }

    fn leave(&mut self, sub: usize) {
        self.tell_wanted();
        self.joined[sub] = false;
        let _ = self.runner.apply(&Action::Leave { id: sub as u32 }, None);
    }

    /// As the core does after an edit: what has a map is joined, what has none is left.
    fn change(&mut self, sub: usize) {
        self.tell_wanted();
        match (self.joined[sub], self.asked.map(sub)) {
            (true, None) => self.leave(sub),
            (true, map) => {
                let _ = self.runner.apply(&Action::Refeed { id: sub as u32 }, map);
            }
            (false, None) => {}
            (false, _) => self.join(sub),
        }
    }

    /// A new card at the time it is now.
    fn new_sink(&mut self) {
        let next = TestSink::new(OUTPUTS, 48_000);
        next.start_clock_at(self.began_ns + self.rendered * 10_000_000);
        self.sink = next.clone();
        *self.opens.lock().unwrap() = next;
    }

    /// The other device comes, or goes.
    fn swap_second(&mut self) {
        match self.second.take() {
            Some(sink) => {
                sink.fail("unplugged");
                assert_eq!(self.runner.cards_failed().len(), 1);
            }
            None => self.second = Some(self.a_second()),
        }
    }

    fn a_second(&mut self) -> TestSink {
        let n = (self.rendered as usize).wrapping_mul(2_654_435_761) >> 7;
        let channels = [HEARD, 3, 2, 1][n % 4];
        let rate = [48_000, 96_000, 44_100][n / 4 % 3];
        let sink = TestSink::new(channels, rate);
        self.kind = (channels, rate as usize / 100);
        sink.start_clock_at(self.began_ns + self.rendered * 10_000_000);
        self.runner.set_card(1, Some(Box::new(sink.clone())));
        sink
    }

    /// Whether the device an output is on is there.
    fn there(&self, output: usize) -> bool {
        match output < ELSEWHERE {
            true => self.device,
            false => self.second.is_some() && output - ELSEWHERE < self.kind.0,
        }
    }

    /// What each thread has waited for a processor so far, and how often the machine stood still.
    fn waits(&self) -> (BTreeMap<OsString, u64>, u32) {
        (waits(), self.stood_still)
    }

    /// Whether the machine was busy since `before`.
    fn busy_since(&self, before: &(BTreeMap<OsString, u64>, u32)) -> bool {
        self.stood_still > before.1 || waited_ms(&before.0) >= WAITED_MS
    }

    /// Plays for `ms` in real time, a pass every block; what each output played, for each block.
    fn hear(&mut self, ms: i64) -> Vec<Vec<f32>> {
        let mut blocks = Vec::new();
        for _ in 0..ms / 10 {
            self.rendered += 1;
            let due = self.began_ns + self.rendered * 10_000_000;
            let mut block = match self.device {
                true => self.sink.render(BLOCK),
                false => vec![0.0; BLOCK * OUTPUTS],
            };
            if let Some(second) = &self.second {
                let (wide, long) = self.kind;
                let there = second.render(long);
                let frames = block.as_chunks_mut::<OUTPUTS>().0.iter_mut();
                for (at, frame) in frames.enumerate() {
                    let at = at * long / BLOCK * wide;
                    let n = wide.min(HEARD - ELSEWHERE);
                    frame[ELSEWHERE..ELSEWHERE + n].copy_from_slice(&there[at..at + n]);
                }
            }
            blocks.push(block);
            self.runner.collect();
            self.runner.reports(local_now_ns());
            let wait = due - local_now_ns();
            if wait > 0 {
                std::thread::sleep(Duration::from_nanos(wait as u64));
                self.stood_still += u32::from(local_now_ns() > due + STOOD_STILL_NS);
            }
        }
        blocks
    }

    /// Listens for `ms`: an output plays what it is asked to, or nothing. What each played;
    /// an error names the output.
    fn listen(&mut self, ms: i64) -> Result<Outputs<(usize, u16)>, String> {
        let blocks = self.hear(ms);
        let mut played = [None; HEARD];
        for (output, played) in played.iter_mut().enumerate() {
            let asked = self.asked.on(output);
            let frames = blocks.iter().flat_map(|b| b.as_chunks::<OUTPUTS>().0);
            let samples: Vec<f32> = frames.map(|f| f[output]).collect();
            let near = |s: f32, level: f32| (s - level).abs() < 0.005;
            let level = asked.map_or(0.0, |(stream, channel)| level(stream, channel));
            // One that waited may begin meanwhile, with a fade.
            let fades = |s: &&f32| !near(**s, 0.0) && !near(**s, level);
            let other = samples.iter().filter(fades).count();
            if other > if asked.is_some() { MOST_FADE } else { 0 } {
                let steps = samples.iter().map(|s| (s * 40.0).round() as i32);
                let steps: std::collections::BTreeSet<i32> = steps.collect();
                return Err(format!(
                    "output {output}, asked {asked:?}, plays {steps:?} for {other} frames"
                ));
            }
            if samples.last().is_some_and(|s| near(*s, level)) {
                *played = asked;
            }
        }
        Ok(played)
    }

    /// Listens until nothing is wrong, neither with what sounds nor with what `wrong` finds in
    /// it (told what plays and whether there is a device). What is wrong counts at once, unless
    /// a thread waited for a processor, now or before (`busy`): then it counts once it lasts
    /// for 3 s in which none waited, longer than a feed takes to find its place again.
    fn settles(
        &mut self,
        mut busy: bool,
        wrong: impl Fn(&Outputs<(usize, u16)>, bool) -> Option<String>,
    ) -> Result<Outputs<(usize, u16)>, String> {
        let mut quiet_ms = 0;
        let mut last = String::new();
        for _ in 0..40 {
            let before_it = self.waits();
            let heard = self.listen(100);
            let heard = heard.and_then(|played| match wrong(&played, self.device) {
                Some(why) => Err(why),
                None => Ok(played),
            });
            if self.busy_since(&before_it) {
                (busy, quiet_ms) = (true, 0);
            }
            match heard {
                Err(why) if busy && quiet_ms < 3_000 => last = why,
                Err(why) => {
                    // Whether it stays so, for whoever reads it.
                    let from = self.rendered;
                    let right =
                        |r: &mut Random| r.listen(100).is_ok_and(|p| wrong(&p, r.device).is_none());
                    let again = (0..40).any(|_| right(self));
                    let ms = (self.rendered - from) * 10;
                    return Err(match again {
                        true => format!("{why} (right again after {ms} ms)"),
                        false => format!("{why} (4 s later too)"),
                    });
                }
                heard => return heard,
            }
            let before_it = self.waits();
            self.hear(500);
            quiet_ms = match self.busy_since(&before_it) {
                true => 0,
                false => quiet_ms + 600,
            };
        }
        Err(format!("{last} (for 24 s, the machine busy all the while)"))
    }
}

/// Edits, joins of the same stream (also over what plays) and of others, memory taken and given back, the sound device
/// away, another one pulled out and back, a restart, in any order, against a simple model. After each: no output plays what the
/// newest map does not ask for; none that is asked for the same as before goes silent; what waits
/// has no room; and once there is room, everything asked for plays.
///
/// `ANYWAY_ROUTE_BOUND_SEED` and `ANYWAY_ROUTE_BOUND_STEPS` choose another run.
#[test]
fn whatever_happens_what_plays_is_what_the_newest_map_asks_for() {
    let from_env = |name: &str| std::env::var(name).ok().and_then(|v| v.parse().ok());
    random(
        from_env("ANYWAY_ROUTE_BOUND_SEED").unwrap_or(10),
        from_env("ANYWAY_ROUTE_BOUND_STEPS").unwrap_or(20),
    );
}

/// The same, a run in which both devices are away and memory is short: what played on the
/// engine's card has its memory when the card is back, though a stream that is only asked for on
/// the other device waits for room meanwhile.
#[test]
fn a_stream_that_waits_for_the_card_keeps_its_memory() {
    random(203, 18);
}

/// The same, a run in which a hasty change on both devices is corrected before it is heard, with no
/// memory for all of it: the feed that goes on after all does not play a channel that the other
/// device brings back.
#[test]
fn a_feed_that_goes_on_plays_no_channel_that_another_device_brings_back() {
    random(714, 18);
}

/// The same, a run in which a stream starts again just as another is due to be joined over what it
/// plays: that one does not take the memory which the first has given up a moment before.
#[test]
fn a_join_over_what_plays_leaves_the_memory_of_a_stream_that_starts_again() {
    random(532, 11);
}

/// The same, runs in which an output is given to a stream that there is no memory for beside what is
/// heard, which gives way then; and in which what is given away is on an output that the device does not
/// have, where nothing is heard to go on.
#[test]
fn what_is_still_heard_keeps_no_room_that_another_needs() {
    random(1002, 1);
    random(1016, 13);
}

fn random(seed: u64, steps: u64) {
    let _turn = turn();
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);

    let mut senders = Senders::default();
    let mut streams = Vec::new();
    for stream in 0..STREAMS {
        let mut config = SendConfig::new(format!("anyway-route random {stream}"), CHANNELS as u16);
        config.destination = Some(own_group(120 + stream as u8));
        let model = ClockModel::fixed(local_now_ns(), 1_797_000_000_000_000_000);
        let Ok(mut send) = SendSession::open(Ipv4Addr::LOCALHOST, config, None, model) else {
            eprintln!("cannot send on loopback here: skipped");
            return;
        };
        streams.push(send.stream().clone());
        senders.start(move |stop| {
            while !stop.load(Ordering::Relaxed) {
                send.send_next(&mut Says { stream });
            }
        });
    }
    // Room for two streams of one channel to all of four but one: mostly less than is asked.
    let channel = (audio_bytes(48_000, 2) - audio_bytes(48_000, 1)) as usize;
    let limit = audio_bytes(48_000, 1) as usize * 2 + dice.roll(10) * channel;
    set_buffer_limit(limit);

    let sink = TestSink::new(OUTPUTS, 48_000);
    let began_ns = local_now_ns();
    sink.start_clock_at(began_ns);
    let opens = Arc::new(Mutex::new(sink.clone()));
    let mut runner = Random::runner(&opens);
    runner.set_second_retry_ms(100, 400);
    runner.open_if_missing();
    let mut r = Random {
        runner,
        sink,
        opens,
        streams,
        asked: Asked {
            of: [0, 1, 2, 3],
            outputs: std::array::from_fn(|_| {
                Some((dice.roll(STREAMS), dice.roll(CHANNELS) as u16))
            }),
        },
        joined: [false; STREAMS],
        device: true,
        second: None,
        began_ns,
        rendered: 0,
        stood_still: 0,
        kind: (HEARD, BLOCK),
        sounded: [None; HEARD],
    };
    r.swap_second();
    for sub in 0..STREAMS {
        r.join(sub);
    }
    r.hear(1_500);
    r.sounded = r.listen(100).expect("what is asked for, or nothing");
    let mut filler = None;
    let mut filler_bytes = 0;
    // Memory was taken while the device was away, and so what played may find none.
    let mut taken_away = false;
    let mut done: Vec<String> = Vec::new();
    // Steps in which breaks were not judged, a thread having waited.
    let mut not_judged = 0;
    for step in 0..steps {
        let before = r.asked.clone();
        let before_it = r.waits();
        // What was asked for meanwhile, and what was heard of it, where changes come quickly.
        let mut meanwhile: Vec<Asked> = Vec::new();
        let mut heard_meanwhile = Vec::new();
        // At which block of that each of them was over.
        let mut ends: Vec<usize> = Vec::new();
        // Whether the outputs that stay are to sound on without a break; else once it settled.
        let mut unbroken = true;
        let mut keeps = true;
        let mut order: Vec<usize> = (0..STREAMS).collect();
        dice.shuffle(&mut order);
        let what = match dice.roll(20) {
            17..=19 => {
                // Nothing on the engine's card may notice; an edit in the same pass now and then.
                r.swap_second();
                if dice.roll(3) == 0 {
                    let entry = Some((dice.roll(STREAMS), dice.roll(CHANNELS) as u16));
                    r.asked.outputs[dice.roll(HEARD)] = entry;
                    for sub in &order {
                        if r.asked.map(*sub) != before.map(*sub) {
                            r.change(*sub);
                        }
                    }
                }
                match r.second {
                    Some(_) => "the other device is back",
                    None => "the other device goes away",
                }
            }
            14..=16 => {
                // Joined again over what plays, up to three times, one in two with an edit in
                // the same pass, and with quick changes between.
                let sub = dice.roll(STREAMS);
                for again in 0..=dice.roll(3) {
                    if again > 0 {
                        meanwhile.push(r.asked.clone());
                        heard_meanwhile.extend(r.hear(10 + 10 * dice.roll(25) as i64));
                        ends.push(heard_meanwhile.len());
                    }
                    let last = r.asked.clone();
                    if dice.roll(2) == 0 {
                        let to = if dice.roll(2) == 0 {
                            sub
                        } else {
                            dice.roll(STREAMS)
                        };
                        let entry = Some((to, dice.roll(CHANNELS) as u16));
                        r.asked.outputs[dice.roll(HEARD)] = entry;
                    }
                    let joins = r.joined[sub] && dice.roll(4) > 0;
                    for other in &order {
                        if *other == sub && joins && r.asked.map(sub).is_some() {
                            r.join_anew(sub, true);
                        } else if r.asked.map(*other) != last.map(*other) {
                            r.change(*other);
                        }
                    }
                }
                "joined over itself"
            }
            0..=4 => {
                // An edit: some outputs to a subscription, or to none, whoever had them. One in
                // two is a hasty one: up to three more follow, before it was heard or as it is.
                let hasty = if dice.roll(2) == 0 {
                    1 + dice.roll(3)
                } else {
                    0
                };
                for change in 0..=hasty {
                    if change > 0 {
                        meanwhile.push(r.asked.clone());
                        heard_meanwhile.extend(r.hear(10 + 10 * dice.roll(25) as i64));
                        ends.push(heard_meanwhile.len());
                    }
                    let last = r.asked.clone();
                    let sub = dice.roll(STREAMS);
                    for _ in 0..=dice.roll(4) {
                        let entry = (dice.roll(6) > 0).then(|| (sub, dice.roll(CHANNELS) as u16));
                        r.asked.outputs[dice.roll(HEARD)] = entry;
                    }
                    for sub in &order {
                        if r.asked.map(*sub) != last.map(*sub) {
                            r.change(*sub);
                        }
                    }
                }
                "edit"
            }
            5 | 6 => {
                // The sender moves, with an edit in the same pass half the time.
                let sub = dice.roll(STREAMS);
                if dice.roll(2) == 0 {
                    r.asked.outputs[dice.roll(HEARD)] = Some((sub, dice.roll(CHANNELS) as u16));
                }
                let left_first = dice.roll(2) == 0;
                for other in order {
                    if other == sub {
                        if left_first {
                            r.leave(sub);
                        }
                        r.join(sub);
                        if !r.joined[sub] {
                            r.leave(sub);
                        }
                    } else if r.asked.map(other) != before.map(other) {
                        r.change(other);
                    }
                }
                unbroken = false;
                "the sender moves"
            }
            7 => {
                let (sub, stream) = (dice.roll(STREAMS), dice.roll(STREAMS));
                r.asked.of[sub] = stream;
                r.leave(sub);
                r.join(sub);
                unbroken = false;
                "another stream"
            }
            8 | 9 => {
                let wide = 1 + dice.roll(3);
                let before = buffer_bytes();
                filler = match filler.take() {
                    Some(_) => None,
                    None => ring_of(wide, 65_536, ChannelSet::ALL).ok(),
                };
                filler_bytes = match filler {
                    Some(_) => buffer_bytes() - before,
                    None => 0,
                };
                taken_away |= filler.is_some() && !r.device;
                match filler {
                    Some(_) => "memory is taken",
                    None => "memory is given back",
                }
            }
            10..=12 => {
                if r.device {
                    r.sink.fail("unplugged");
                    r.device = false;
                    r.runner.drop_failed();
                    // The old card goes with its feeds, which hold their streams' memory.
                    r.new_sink();
                    // As the core does: each is left, and joined again when there is a device.
                    for sub in order {
                        if r.joined[sub] {
                            r.leave(sub);
                            r.join(sub);
                        }
                    }
                    unbroken = false;
                    "the device goes away"
                } else {
                    r.device = true;
                    keeps = !std::mem::take(&mut taken_away);
                    r.new_sink();
                    assert!(r.runner.open_if_missing());
                    for sub in order {
                        if r.joined[sub] {
                            r.join(sub);
                        }
                    }
                    unbroken = false;
                    "the device is back"
                }
            }
            _ => {
                r.runner.stop_all();
                r.device = true;
                r.new_sink();
                r.runner = Random::runner(&r.opens);
                r.runner.set_second_retry_ms(100, 400);
                r.runner.open_if_missing();
                r.second = Some(r.a_second());
                for sub in order {
                    r.join(sub);
                }
                (unbroken, keeps, taken_away) = (false, false, false);
                "a restart"
            }
        };
        done.push(format!(
            "{step}: {what}: {:?} of {:?}; {:?} sounded, {} of {limit} bytes taken",
            r.asked.outputs,
            r.asked.of,
            r.sounded.map(|s| s.is_some()),
            buffer_bytes()
        ));
        let tell = |why: String| -> ! {
            let last = done[done.len().saturating_sub(8)..].join("\n");
            panic!("seed {seed}, step {step}: {why}\n{last}");
        };
        let stay = |output: &usize| {
            keeps && (r.there(*output) || *output < ELSEWHERE) && r.sounded[*output].is_some() && r.asked.on(*output) == r.sounded[*output]
                // By the same subscription: moved to another, it is another feed's.
                && r.asked.outputs[*output].map(|(s, _)| s)
                    == before.outputs[*output].map(|(s, _)| s)
                && meanwhile.iter().all(|a| a.outputs[*output] == r.asked.outputs[*output])
        };
        let staying: Vec<usize> = (0..HEARD).filter(stay).collect();
        // Fades, and the new feed's way to its first sound.
        let mut blocks = r.hear(700);
        let busy = r.busy_since(&before_it);
        {
            blocks.splice(0..0, heard_meanwhile);
            // Whatever is heard on the way was asked for: nothing but levels of the maps before,
            // between and last, silence, and fades from one to the next.
            let maps = || meanwhile.iter().chain([&before, &r.asked]);
            for output in 0..HEARD {
                let levels: Vec<f32> = maps()
                    .filter_map(|asked| asked.on(output))
                    .map(|(stream, channel)| level(stream, channel))
                    .chain([0.0])
                    .collect();
                let (mut other, mut longest) = (0, 0);
                for frame in blocks.iter().flat_map(|b| b.as_chunks::<OUTPUTS>().0) {
                    let known = levels.iter().any(|l| (frame[output] - l).abs() < 0.005);
                    other = if known { 0 } else { other + 1 };
                    longest = longest.max(other);
                }
                if longest > MOST_FADE {
                    tell(format!(
                        "output {output} plays what no map asked for, {longest} frames on end"
                    ));
                }
                // Once it has gone on from a map, it does not go back to it: neither at once, nor
                // after a silence.
                let last = meanwhile.len() + 1;
                let of = |m: &Asked| m.on(output).map_or(0.0, |(s, c)| level(s, c));
                let order: Vec<f32> = std::iter::once(of(&before))
                    .chain(meanwhile.iter().map(of))
                    .chain([of(&r.asked)])
                    .collect();
                // Which map is played now, how long it was silent before, and how long a level
                // has stood, in frames.
                let (mut plays, mut quiet, mut stood, mut at) = (0usize, 0usize, 0usize, f32::NAN);
                for (n, block) in blocks.iter().enumerate() {
                    let newest = (1 + ends.iter().filter(|e| **e <= n).count()).min(last);
                    let settled = n > 30 + ends.last().copied().unwrap_or(0);
                    for frame in block.as_chunks::<OUTPUTS>().0 {
                        let heard = frame[output];
                        stood = if (heard - at).abs() < 0.005 {
                            stood + 1
                        } else {
                            at = heard;
                            1
                        };
                        if heard.abs() < 0.005 {
                            quiet += 1;
                            continue;
                        }
                        if stood != 240 {
                            continue;
                        }
                        let was_quiet = std::mem::take(&mut quiet) >= 960 + 240;
                        let is = |map: &usize| (order[*map] - heard).abs() < 0.006;
                        let Some(map) = (plays..=newest).find(is) else {
                            tell(format!("output {output} goes back to {heard} at block {n}, order {order:?}, ends {ends:?}, from {plays}"));
                        };
                        let still = (map..=newest).rev().find(is);
                        let old = still != Some(newest) && plays == map && map > 0;
                        if was_quiet && old && settled {
                            tell(format!("output {output} sounds {heard} again after a silence at block {n}, order {order:?}, ends {ends:?}"));
                        }
                        plays = map;
                    }
                }
            }
        }
        not_judged += u32::from(busy && unbroken && r.device);
        if unbroken && !busy {
            for output in staying.iter().filter(|o| r.there(**o)) {
                let (stream, channel) = r.asked.on(*output).unwrap();
                let frames = blocks.iter().flat_map(|b| b.as_chunks::<OUTPUTS>().0);
                let wrong = frames.map(|f| f[*output] - level(stream, channel));
                let wrong: Vec<f32> = wrong.filter(|by| by.abs() > 0.012).collect();
                if let (Some(first), n) = (wrong.first(), wrong.len()) {
                    tell(format!(
                        "output {output} stays, and is off by {first} for {n} frames"
                    ));
                }
            }
        }
        let there: Vec<bool> = (0..HEARD).map(|o| r.there(o)).collect();
        let is_there = there.clone();
        let silent = |played: &Outputs<(usize, u16)>, _: bool| {
            let silent = staying.iter().find(|o| there[**o] && played[**o].is_none());
            silent.map(|output| format!("output {output} stays, and is silent"))
        };
        let played = r.settles(busy, silent).unwrap_or_else(|e| tell(e));
        // What played on the card before it went away comes first when it is back, as far as no
        // edit meanwhile asked for something else. The other device plays on.
        r.sounded = std::array::from_fn(|o| match there[o] {
            true => played[o],
            false => r.sounded[o].filter(|_| staying.contains(&o)),
        });
        // Now and then time for what waits: then either all plays, or there is no room.
        if r.device && dice.roll(3) == 0 {
            let before_it = r.waits();
            r.hear(1_600);
            let asked = r.asked.clone();
            let waits_with_room = |played: &Outputs<(usize, u16)>, _| {
                let free = limit.saturating_sub(buffer_bytes());
                (0..STREAMS).find_map(|sub| {
                    let mine = |o: &usize| {
                        is_there[*o] && asked.outputs[*o].is_some_and(|(s, _)| s == sub)
                    };
                    let (sound, wait): (Vec<usize>, Vec<usize>) =
                        (0..HEARD).filter(mine).partition(|o| played[*o].is_some());
                    let used = asked.map(sub).unwrap_or_default();
                    let used = ChannelSet::of(used.into_iter().flatten());
                    let used = (0..64).filter(|c| used.has(*c)).count() as u16;
                    let need = match sound.is_empty() {
                        false => channel,
                        true => audio_bytes(48_000, used) as usize,
                    };
                    (!wait.is_empty() && need <= free)
                        .then(|| format!("outputs {wait:?} wait, with {free} bytes free"))
                })
            };
            // Memory for what is asked for, and for no more.
            let most: u64 = (0..STREAMS)
                .filter_map(|sub| r.asked.map(sub))
                .map(|map| {
                    let used = ChannelSet::of(map.into_iter().flatten());
                    audio_bytes(48_000, (0..64).filter(|c| used.has(*c)).count() as u16)
                })
                .sum();
            let taken = buffer_bytes() - filler_bytes;
            if taken as u64 > most && !r.busy_since(&before_it) {
                tell(format!(
                    "{taken} bytes taken, where all that is asked for needs {most}"
                ));
            }
            let busy = r.busy_since(&before_it);
            let played = r.settles(busy, waits_with_room);
            r.sounded = played.unwrap_or_else(|e| tell(e));
        }
    }
    // Room for all, and a device.
    drop(filler);
    set_buffer_limit(usize::MAX);
    if !r.device {
        r.device = true;
        r.new_sink();
        r.runner.open_if_missing();
        for sub in 0..STREAMS {
            if r.joined[sub] {
                r.join(sub);
            }
        }
    }
    // The last device has them all, at any rate.
    while r.second.is_none() || r.kind.0 < HEARD - ELSEWHERE {
        r.swap_second();
        r.hear(10);
    }
    let before_it = r.waits();
    r.hear(3_500);
    let asked: Outputs<(usize, u16)> = std::array::from_fn(|output| r.asked.on(output));
    let all = |played: &Outputs<(usize, u16)>, _| {
        (*played != asked).then(|| format!("with room for all, {played:?} of {asked:?} play"))
    };
    let busy = r.busy_since(&before_it);
    if let Err(why) = r.settles(busy, all) {
        panic!("seed {seed}, at the end: {why}\n{}", done.join("\n"));
    }
    println!("measured: seed {seed}: {steps} steps, all as the model says ({not_judged} not judged for breaks)");
    drop(senders);
    r.runner.stop_all();
    set_buffer_limit(usize::MAX);
}

/// Every channel its own level, the same in every stream.
struct Steps;

fn step(channel: u16) -> f32 {
    f32::from(channel + 1) / 16.0
}

impl PacketSource for Steps {
    fn fill(&mut self, frame: i64, _: &ClockModel, _: &MediaClock, samples: &mut [f32]) -> i64 {
        for frame in samples.as_chunks_mut::<CHANNELS>().0 {
            for (channel, sample) in (0..).zip(frame) {
                *sample = step(channel);
            }
        }
        frame
    }
}

/// What this thread has worked so far, in ns of processor time (Linux; 0 elsewhere).
fn worked_ns() -> u64 {
    let line = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
    let ns = line.split_whitespace().next().map(str::parse);
    ns.and_then(Result::ok).unwrap_or(0)
}

/// New maps for eight streams at once, faster than a feed comes to sound, with all of a small
/// device's memory taken: no stream stops, the feeds held stay few, the output each stream
/// keeps never goes silent, and the maps given last are what plays once the changes stop.
///
/// `ANYWAY_ROUTE_STORM_S` says for how long each storm goes on, in seconds; what a block of
/// 10 ms took is printed, for a person to read.
#[test]
fn new_maps_for_eight_streams_at_the_limit_leave_what_stays_whole() {
    const STORMING: usize = 8;
    let _turn = turn();
    let from_env = std::env::var("ANYWAY_ROUTE_STORM_S").ok();
    let seconds: u64 = from_env.and_then(|v| v.parse().ok()).unwrap_or(5);
    let mut senders = Senders::default();
    let mut streams = Vec::new();
    // The latest each sender has sent a packet, in us: a Mac says nothing of what a thread
    // waited, and a sender woken late leaves the hole by itself.
    let lates: [Arc<AtomicU64>; STORMING] = Default::default();
    for (n, late) in lates.iter().enumerate() {
        let mut config = SendConfig::new(format!("anyway-route storm {n}"), CHANNELS as u16);
        config.destination = Some(own_group(130 + n as u8));
        let model = ClockModel::fixed(local_now_ns(), 1_797_000_000_000_000_000);
        let Ok(mut send) = SendSession::open(Ipv4Addr::LOCALHOST, config, None, model) else {
            eprintln!("cannot send on loopback here: skipped");
            return;
        };
        streams.push(send.stream().clone());
        let late = late.clone();
        senders.start(move |stop| {
            // As the engine's own senders ask; refused, the lateness is allowed for below.
            anyway_stream::realtime::promote_current_thread(1_000_000, 100_000);
            while !stop.load(Ordering::Relaxed) {
                let ns = send.send_next(&mut Steps).late_ns;
                late.fetch_max(ns.max(0) as u64 / 1_000, Ordering::Relaxed);
            }
        });
    }
    set_buffer_limit(Profile::Small.audio_bytes() as usize);
    let sink = TestSink::new(OUTPUTS, 48_000);
    let began_ns = local_now_ns();
    sink.start_clock_at(began_ns);
    let opened = sink.clone();
    let open = Box::new(move || Ok(Box::new(opened.clone()) as Box<dyn Sink>));
    let mut runner = Runner::new(Ipv4Addr::LOCALHOST, open);
    runner.open_if_missing();
    // Four outputs a stream, the first of which always plays its first channel.
    let map = |stream: usize, others: [Option<u16>; 3]| {
        let mut map = vec![None; OUTPUTS];
        map[stream * 4] = Some(0);
        map[stream * 4 + 1..stream * 4 + 4].copy_from_slice(&others);
        Some(map)
    };
    for (n, stream) in streams.iter().enumerate() {
        let join = Action::Join {
            id: n as u32,
            stream: stream.clone(),
            second: None,
            wait_for_ptp_ms: 0,
            stream_clock: true,
            listen: false,
            watch: false,
            from: [Some(Ipv4Addr::LOCALHOST); 2],
            over_running: false,
        };
        runner.apply(&join, map(n, [None; 3])).unwrap();
    }
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let mut rendered = 0;
    // Plays the blocks due and makes a pass, as the card and the engine do; the blocks.
    let mut pass = |runner: &mut Runner, blocks: &mut Vec<(Vec<f32>, u64)>| -> usize {
        let since_ns = local_now_ns();
        while began_ns + rendered * 10_000_000 <= local_now_ns() {
            assert!(
                local_now_ns() < since_ns + 20_000_000_000,
                "this machine is too busy, or this build too slow, to play in real time"
            );
            rendered += 1;
            let before = worked_ns();
            let block = sink.render(BLOCK);
            blocks.push((block, worked_ns() - before));
        }
        runner.collect();
        let feeds = sink.feeds();
        for (id, report) in runner.reports(local_now_ns()) {
            assert!(report.joined && report.failed.is_none(), "{id}: {report:?}");
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        feeds
    };
    for every_ms in [200, 100, 30] {
        // The feeds begin, and the card catches up: going through the storm before held it off,
        // and a change on a card more than 40 ms late may be heard.
        let mut blocks = Vec::new();
        let settled = std::time::Instant::now();
        while settled.elapsed().as_millis() < 2_000 {
            pass(&mut runner, &mut blocks);
        }
        blocks.clear();
        let (mut most, mut rounds) = (0, 0);
        let waited = waits();
        for late in &lates {
            late.store(0, Ordering::Relaxed);
        }
        let storm = std::time::Instant::now();
        while storm.elapsed().as_secs() < seconds {
            if storm.elapsed().as_millis() >= rounds * every_ms {
                rounds += 1;
                for n in 0..STORMING {
                    let any = |dice: &mut Dice| {
                        (dice.roll(2) == 0).then(|| 1 + dice.roll(CHANNELS - 1) as u16)
                    };
                    let others = std::array::from_fn(|_| any(&mut dice));
                    // What does not fit is said, and waits.
                    let _ = runner.apply(&Action::Refeed { id: n as u32 }, map(n, others));
                }
            }
            most = most.max(pass(&mut runner, &mut blocks));
        }
        // What fits all eight: two channels each.
        for n in 0..STORMING {
            let _ = runner.apply(
                &Action::Refeed { id: n as u32 },
                map(n, [Some(3), None, None]),
            );
        }
        let ended = blocks.len();
        let last = std::time::Instant::now();
        while last.elapsed().as_millis() < 6_000 {
            most = most.max(pass(&mut runner, &mut blocks));
        }
        let late_ms = lates.iter().map(|l| l.load(Ordering::Relaxed)).max();
        let late_ms = late_ms.unwrap_or(0) / 1_000;
        let mut waited = waited_ms(&waited);
        if cfg!(target_os = "macos") {
            waited = waited.max(late_ms);
        }
        let near = |s: f32, level: f32| (s - level).abs() < 0.01;
        let kept = |n: usize| {
            let frames = blocks.iter().flat_map(|(b, _)| b.as_chunks::<OUTPUTS>().0);
            frames.filter(|f| f[n * 4] < step(0) - 0.01).count() / 48
        };
        let silent_ms: Vec<usize> = (0..STORMING).map(kept).collect();
        let mut worked: Vec<u64> = blocks.iter().map(|(_, ns)| ns / 1_000).collect();
        worked.sort_unstable();
        println!(
            "measured: maps every {every_ms} ms for {seconds} s: {rounds} rounds, {most} feeds at \
             most, the kept outputs low for {silent_ms:?} ms; a block took {} us of processor \
             time in the median, {} at most of {ended}; a thread waited {waited} ms, a sender was \
             {late_ms} ms late",
            worked[worked.len() / 2],
            worked[worked.len() - 1],
        );
        for f in blocks[blocks.len() - 10..]
            .iter()
            .flat_map(|(b, _)| b.as_chunks::<OUTPUTS>().0)
        {
            for n in 0..STORMING {
                let plays = &f[n * 4..n * 4 + 4];
                let asked = [step(0), step(3), 0.0, 0.0];
                let right = plays.iter().zip(asked).all(|(s, level)| near(*s, level));
                assert!(right, "every {every_ms} ms, stream {n} plays {plays:?}");
            }
        }
        // For each stream the feed that plays, three that wait, and as many fading out.
        assert!(most <= STORMING * 8, "{most} feeds were held");
        if waited < WAITED_MS {
            assert_eq!(silent_ms, [0; STORMING], "every {every_ms} ms");
        }
        // A busy machine makes a hole as long as it held a thread off, and none longer.
        let most_ms = silent_ms.iter().copied().max().unwrap_or(0) as u64;
        assert!(most_ms <= waited, "{silent_ms:?} ms, {waited} ms waited");
    }
    drop(senders);
    runner.stop_all();
    set_buffer_limit(usize::MAX);
}

/// How soon a change is heard, by the card's time: 32 streams changed by one press sound
/// together, in the same frame; a second press 100 ms on, as a person who mispressed makes it, is
/// heard as soon after as the first alone; and going straight back changes nothing at all.
#[test]
fn a_correction_is_heard_as_soon_as_a_change_and_a_salvo_lands_together() {
    // As many at once as this machine plays in real time, in this build and with what else it does.
    let heard = salvo::<32>().or_else(salvo::<8>).or_else(salvo::<2>);
    heard.expect("this machine does not play two streams in real time");
}

/// The same with `TOGETHER` streams. None: this machine is too slow for that many.
fn salvo<const TOGETHER: usize>() -> Option<()> {
    /// The feed's way to its first sound (0.2 s) and room for a busy machine.
    const SOON_MS: usize = 300;
    let _turn = turn();
    let mut senders = Senders::default();
    let mut config = SendConfig::new("anyway-route salvo", CHANNELS as u16);
    config.destination = Some(own_group(140));
    let model = ClockModel::fixed(local_now_ns(), 1_797_000_000_000_000_000);
    let Ok(mut send) = SendSession::open(Ipv4Addr::LOCALHOST, config, None, model) else {
        eprintln!("cannot send on loopback here: skipped");
        return Some(());
    };
    let stream = send.stream().clone();
    senders.start(move |stop| {
        while !stop.load(Ordering::Relaxed) {
            send.send_next(&mut Steps);
        }
    });
    let sink = TestSink::new(OUTPUTS, 48_000);
    let began_ns = local_now_ns();
    sink.start_clock_at(began_ns);
    let opened = sink.clone();
    let open = Box::new(move || Ok(Box::new(opened.clone()) as Box<dyn Sink>));
    let mut runner = Runner::new(Ipv4Addr::LOCALHOST, open);
    runner.open_if_missing();
    let press = |runner: &mut Runner, channel: u16, first: bool| {
        for n in 0..TOGETHER {
            let mut map = vec![None; OUTPUTS];
            map[n] = Some(channel);
            let id = n as u32;
            let action = match first {
                true => Action::Join {
                    id,
                    stream: stream.clone(),
                    second: None,
                    wait_for_ptp_ms: 0,
                    stream_clock: true,
                    listen: false,
                    watch: false,
                    from: [Some(Ipv4Addr::LOCALHOST); 2],
                    over_running: false,
                },
                false => Action::Refeed { id },
            };
            runner.apply(&action, Some(map)).unwrap();
        }
    };
    let mut rendered = 0;
    // Plays for `ms`: every frame of the outputs.
    let slow = std::cell::Cell::new(false);
    let mut play = |runner: &mut Runner, ms: i64| -> Vec<[f32; TOGETHER]> {
        let until = local_now_ns() + ms * 1_000_000;
        let mut heard = Vec::new();
        while local_now_ns() < until {
            while began_ns + rendered * 10_000_000 <= local_now_ns() {
                // It would never catch up: this loop went on for 40 minutes on a busy machine.
                if local_now_ns() > until + 500_000_000 {
                    slow.set(true);
                    return heard;
                }
                rendered += 1;
                let block = sink.render(BLOCK);
                let frames = block.as_chunks::<OUTPUTS>().0;
                heard.extend(frames.iter().map(|f| std::array::from_fn(|n| f[n])));
            }
            runner.collect();
            runner.reports(local_now_ns());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        heard
    };
    press(&mut runner, 0, true);
    play(&mut runner, 2_000);
    // From which frame on each output plays `channel` for good.
    let from = |heard: &[[f32; TOGETHER]], channel: u16| -> [usize; TOGETHER] {
        std::array::from_fn(|n| {
            let other = |f: &[f32; TOGETHER]| (f[n] - step(channel)).abs() > 0.01;
            heard.iter().rposition(other).map_or(0, |at| at + 1)
        })
    };
    let mut said = String::new();
    let mut now = 0;
    // A machine that stands still for a moment says nothing: one good run will do.
    let trying = std::time::Instant::now();
    let good = (0..100).any(|n| {
        if slow.get() || (n >= 5 && trying.elapsed().as_secs() >= 60) {
            return false;
        }
        let [one, two, three] = [now + 1, now + 2, now + 3].map(|c| c % CHANNELS as u16);
        press(&mut runner, one, false);
        let alone = from(&play(&mut runner, 1_000), one);
        press(&mut runner, two, false);
        play(&mut runner, 100);
        press(&mut runner, three, false);
        let corrected = from(&play(&mut runner, 1_000), three);
        press(&mut runner, two, false);
        let mut back = play(&mut runner, 50);
        press(&mut runner, three, false);
        back.extend(play(&mut runner, 1_000));
        now = three;
        let same = |all: &[usize; TOGETHER]| all.iter().all(|at| *at == all[0]);
        said = format!(
            "heard from frame {alone:?}, corrected {corrected:?}, back {:?}",
            from(&back, three)
        );
        println!("measured: {said}");
        same(&alone)
            && same(&corrected)
            && alone[0].max(corrected[0]) < SOON_MS * 48
            && from(&back, three) == [0; TOGETHER]
    });
    drop(senders);
    runner.stop_all();
    if slow.get() {
        eprintln!("{TOGETHER} streams at once are more than this machine plays in real time");
        return None;
    }
    assert!(good, "{said}");
    Some(())
}

/// Finds nothing: the test says what is announced. The test's senders announce themselves too,
/// two of them as one stream, and an engine that heard them would move between them on its own.
struct FindsNothing;

impl Discover for FindsNothing {
    fn poll(&mut self, _: &mut Vec<StreamEvent>) -> std::io::Result<()> {
        std::thread::sleep(std::time::Duration::from_millis(20));
        Ok(())
    }
}

/// A whole engine on the patch file in `dir`, a small device, and the card that hears it.
struct Whole {
    core: Shared,
    engine: Option<Engine>,
    clock: Clock,
    sink: TestSink,
    /// What the engine opens as its sound device.
    opens: Arc<Mutex<TestSink>>,
    began_ns: i64,
    rendered: i64,
}

impl Whole {
    fn start(dir: &std::path::Path) -> Whole {
        let core = Core::open_with(
            Store::at(dir.join("patch.toml")).with_profile(Profile::Small),
            None,
            NewPatch {
                card: None,
                name: "Bound".into(),
                device: None,
                outputs: (1..=OUTPUTS).map(|n| format!("Out {n}")).collect(),
                input_device: None,
                inputs: Vec::new(),
                send_name: String::new(),
            },
            SendRules::default(),
            true,
            0,
            1_000,
        );
        let core: Shared = Arc::new(Mutex::new(core));
        let sink = TestSink::new(OUTPUTS, 48_000);
        let opens = Arc::new(Mutex::new(sink.clone()));
        let opened = opens.clone();
        let open = Box::new(move || {
            let sink = opened.lock().unwrap().clone();
            Ok(Box::new(sink) as Box<dyn Sink>)
        });
        let clock = Clock::new();
        let engine = Engine::start(
            core.clone(),
            Runner::new(Ipv4Addr::LOCALHOST, open),
            Box::new(SessionSends::new(
                Ipv4Addr::LOCALHOST,
                Box::new(|| Err("no input".to_string())),
            )),
            EngineOptions {
                interface: Ipv4Addr::LOCALHOST,
                lookup: Lookup::Multicast,
                discovery: Some(Box::new(|_| Ok(Box::new(FindsNothing)))),
                tick_ms: 20,
                clock,
                sends: SendRules::default(),
            },
            Box::new(|| {}),
        );
        Whole {
            core,
            engine: Some(engine.expect("the engine starts")),
            clock,
            began_ns: local_now_ns(),
            sink,
            opens,
            rendered: 0,
        }
    }

    /// The outputs (from 1) that sound in the last 100 ms of `ms`, in real time.
    fn sounds(&mut self, ms: i64) -> Vec<usize> {
        let mut last = Vec::new();
        for n in 0..ms / 10 {
            self.rendered += 1;
            let block = self.sink.render(BLOCK);
            if n >= ms / 10 - 10 {
                last.extend(block);
            }
            let wait = self.began_ns + self.rendered * 10_000_000 - local_now_ns();
            if wait > 0 {
                std::thread::sleep(Duration::from_nanos(wait as u64));
            } else if wait < -100_000_000 {
                // This thread stood still: made up for in one burst, the time would pass for the
                // card alone, and the engine would have none of it.
                self.began_ns -= wait;
            }
        }
        let frames = last.as_chunks::<OUTPUTS>().0;
        let sounds = |out: &usize| frames.iter().any(|f| f[*out].abs() > 0.01);
        (0..OUTPUTS).filter(sounds).map(|out| out + 1).collect()
    }

    /// After `ms` these outputs sound, and no others; on a busy machine up to 5 s later.
    fn settles(&mut self, ms: i64, want: &[usize], what: &str) {
        let mut is = self.sounds(ms);
        for _ in 0..10 {
            if is == want {
                return;
            }
            is = self.sounds(500);
        }
        let core = lock(&self.core);
        let all = core.history().newest(12);
        let said: Vec<String> = all.iter().map(|e| e.line.clone()).collect();
        assert_eq!(
            is,
            want,
            "{what}: {:?}, newest first: {said:#?}",
            core.state(1)
        );
    }

    fn edit<T>(&self, edit: impl FnOnce(&mut Core, u64, u64) -> T) -> T {
        let (now, unix) = self.clock.now();
        edit(&mut lock(&self.core), now, unix)
    }

    /// What the alert about what does not run says.
    fn alert(&self) -> String {
        let core = lock(&self.core);
        let mut alerts = core.health().alerts().iter();
        let found = alerts.find(|a| a.kind == AlertKind::PatchOverProfile);
        found.map(|a| a.text.clone()).unwrap_or_default()
    }

    /// The sound device fails; the next one opened works.
    fn lose_the_device(&mut self) {
        let next = TestSink::new(OUTPUTS, 48_000);
        next.start_clock_at(self.began_ns + self.rendered * 10_000_000);
        let lost = std::mem::replace(&mut self.sink, next.clone());
        *self.opens.lock().unwrap() = next;
        lost.fail("unplugged");
    }

    fn fine(&self) -> Fine {
        lock(&self.core).state(1).unwrap().fine
    }

    /// The engine says that it receives the stream: at once, on a busy machine up to 5 s later.
    fn receives(&mut self, what: &str) {
        for _ in 0..10 {
            if self.fine() == Fine::Receiving {
                return;
            }
            eprintln!("{what}: it sounds, and is said to be {:?}", self.fine());
            self.sounds(500);
        }
        assert_eq!(self.fine(), Fine::Receiving, "{what}");
    }
}

impl Drop for Whole {
    fn drop(&mut self) {
        drop(self.engine.take());
    }
}

/// Channel n on the nth of `outputs`.
fn entries(outputs: &[u16]) -> Vec<MapEntry> {
    let entry = |(output, channel): (&u16, u16)| MapEntry {
        output: *output,
        channel,
    };
    outputs.iter().zip(1..).map(entry).collect()
}

/// In a whole engine: a change made in part, with one of the old outputs left or none, plays on
/// through every new join (the sender moves, and back; the sound device goes away and comes back; the
/// engine is started again: then it waits as a whole), and the rest by itself once there is room.
#[test]
fn a_change_that_waits_survives_a_moved_sender_a_lost_device_and_a_restart() {
    let _turn = turn();
    let mut senders = Senders::default();
    // One stream, announced at either of two addresses, and sent to both.
    let mut streams = Vec::new();
    for (group, name) in [
        (101, "anyway-route bound moves"),
        (102, "anyway-route bound moves"),
        (103, "anyway-route bound other"),
    ] {
        let mut config = SendConfig::new(name, 8);
        config.destination = Some(own_group(group));
        let model = ClockModel::fixed(local_now_ns(), 1_797_000_000_000_000_000);
        let Ok(mut send) = SendSession::open(Ipv4Addr::LOCALHOST, config, None, model) else {
            eprintln!("cannot send on loopback here: skipped");
            return;
        };
        streams.push(send.stream().clone());
        senders.start(move |stop| {
            let mut source = Tone::new(1_000.0, -20.0, 48_000, 8);
            while !stop.load(Ordering::Relaxed) {
                send.send_next(&mut source);
            }
        });
    }
    let sighting = |at: usize, frames_per_packet: u32| Sighting {
        keywords: None,
        stream: StreamInfo {
            frames_per_packet,
            ..streams[at].clone()
        },
        key: format!("sap 127.0.0.1 {}", if at == 2 { 8 } else { 7 }),
        heard_from: Some(Ipv4Addr::LOCALHOST),
        second: None,
        addresses: Vec::new(),
    };
    // The sender moves, and back, which the engine leaves and joins; and it describes itself
    // otherwise where it is, which is a join alone.
    let joins = [(1, 48), (0, 48), (0, 6), (0, 48)];
    let dir = std::env::temp_dir().join(format!("anyway-route-bound-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Takes all of a small device's 8 MB but what two streams of two channels need: not reckoned
    // with by the engine's core, so its edits are accepted, and wait.
    let fill = || ring_of(22, 65_536, ChannelSet::ALL).expect("room for it");
    let eight = [51, 52, 53, 54, 55, 56, 57, 58];

    let mut whole = Whole::start(&dir);
    whole.edit(|core, now, unix| {
        for (id, at, outputs) in [(1, 0, [5, 6]), (2, 2, [1, 2])] {
            core.found(now, unix, sighting(at, 48));
            let sub = Subscription {
                id,
                label: String::new(),
                name: streams[at].name.clone(),
                identity: None,
                enabled: true,
                last_ptp: false,
                redundant_set: 0,
                delay_us: None,
                follow: Default::default(),
                map: entries(&outputs),
                paths: vec![PathEntry {
                    endpoint: id,
                    sdp: None,
                }],
            };
            core.add(now, unix, sub).unwrap();
        }
    });
    whole.settles(1_500, &[1, 2, 5, 6], "");
    let filled = fill();
    let set = |whole: &Whole, outputs: &[u16]| {
        whole.edit(|core, now, unix| core.set_map(now, unix, 1, entries(outputs)).unwrap());
    };
    // One output stays: it sounds through every join, with the one other there is room for.
    set(&whole, &[5, 51, 52, 53, 54, 55, 56, 57]);
    whole.settles(1_500, &[1, 2, 5, 51], "");
    for (at, frames) in joins {
        whole.edit(|core, now, unix| core.found(now, unix, sighting(at, frames)));
        whole.settles(2_000, &[1, 2, 5, 51], &format!("{at}, {frames}"));
        whole.receives(&format!("{at}, {frames}"));
    }
    let alert = whole.alert();
    assert!(alert.contains("playing in part"), "{alert}");
    // The sound device goes away, and is back 5 s later: the same.
    whole.lose_the_device();
    whole.settles(2_000, &[0usize; 0], "");
    whole.settles(7_000, &[1, 2, 5, 51], "the device is back");
    // None stays: the first two of the new ones play, through every join.
    set(&whole, &eight);
    whole.settles(1_500, &[1, 2, 51, 52], "");
    for (at, frames) in joins {
        whole.edit(|core, now, unix| core.found(now, unix, sighting(at, frames)));
        whole.settles(2_000, &[1, 2, 51, 52], &format!("{at}, {frames}"));
        whole.receives(&format!("{at}, {frames}"));
    }
    whole.lose_the_device();
    whole.settles(9_000, &[1, 2, 51, 52], "the device is back");
    drop(filled);
    let all = [1, 2, 51, 52, 53, 54, 55, 56, 57, 58];
    whole.settles(2_500, &all, "by itself");
    assert_eq!(whole.fine(), Fine::Receiving);

    // The engine is started again while a change waits: the whole stream waits, since the old map
    // is kept nowhere, and what is said names the memory, and what to switch off.
    set(&whole, &[5, 6]);
    whole.settles(3_000, &[1, 2, 5, 6], "");
    let filled = fill();
    set(&whole, &[5, 51, 52, 53, 54, 55, 56, 57]);
    whole.settles(1_500, &[1, 2, 5, 51], "");
    drop(whole);
    let mut whole = Whole::start(&dir);
    whole.edit(|core, now, unix| {
        core.found(now, unix, sighting(0, 48));
        core.found(now, unix, sighting(2, 48));
    });
    whole.settles(3_500, &[1, 2], "");
    assert_eq!(whole.fine(), Fine::Held);
    let alert = whole.alert();
    for part in [
        "no room for their audio: \"anyway-route bound moves\"",
        "all streams together may take 8 MB",
        "use fewer of their channels here, or switch off others",
        "the most is taken by \"anyway-route bound other\" (1 MB)",
    ] {
        assert!(alert.contains(part), "{part}: {alert}");
    }
    let said = "held: no room for its audio: 8 channels are used here";
    let history = lock(&whole.core).history().since(0);
    assert!(history.iter().any(|e| e.line == said), "{history:?}");
    drop(filled);
    let all = [1, 2, 5, 51, 52, 53, 54, 55, 56, 57];
    whole.settles(2_500, &all, "after a restart");
    drop(whole);
    drop(senders);
    let _ = std::fs::remove_dir_all(&dir);
    set_buffer_limit(usize::MAX);
}

/// In a whole engine: a stream whose description names a shorter packet than its sender sends (a
/// device set to another packet time that lists nothing anew, or a description pasted by hand) is
/// played, by an engine that has just started and by one that was started again.
#[test]
fn a_stream_with_longer_packets_than_described_is_played() {
    let _turn = turn();
    let mut senders = Senders::default();
    let mut config = SendConfig::new("anyway-route bound longer", 2);
    config.destination = Some(own_group(104));
    let model = ClockModel::fixed(local_now_ns(), 1_797_000_000_000_000_000);
    let Ok(mut send) = SendSession::open(Ipv4Addr::LOCALHOST, config, None, model) else {
        eprintln!("cannot send on loopback here: skipped");
        return;
    };
    let mut stream = send.stream().clone();
    assert_eq!(stream.frames_per_packet, 48);
    stream.frames_per_packet = 6;
    senders.start(move |stop| {
        let mut source = Tone::new(1_000.0, -20.0, 48_000, 2);
        while !stop.load(Ordering::Relaxed) {
            send.send_next(&mut source);
        }
    });
    let dir = std::env::temp_dir().join(format!("anyway-route-longer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for start in ["the first start", "started again"] {
        let mut whole = Whole::start(&dir);
        whole.edit(|core, now, unix| {
            let sighting = Sighting {
                keywords: None,
                stream: stream.clone(),
                key: "sap 127.0.0.1 9".into(),
                heard_from: Some(Ipv4Addr::LOCALHOST),
                second: None,
                addresses: Vec::new(),
            };
            core.found(now, unix, sighting);
            if start == "the first start" {
                let sub = Subscription {
                    id: 1,
                    label: String::new(),
                    name: stream.name.clone(),
                    identity: None,
                    enabled: true,
                    last_ptp: false,
                    redundant_set: 0,
                    delay_us: None,
                    follow: Default::default(),
                    map: entries(&[5, 6]),
                    paths: vec![PathEntry {
                        endpoint: 1,
                        sdp: None,
                    }],
                };
                core.add(now, unix, sub).unwrap();
            }
        });
        // On a busy machine up to 5 s later.
        let heard = (0..10).any(|_| whole.sounds(500) == [5, 6]);
        let state = lock(&whole.core).state(1).cloned();
        assert!(heard, "{start}: {state:?}");
    }
    drop(senders);
    let _ = std::fs::remove_dir_all(&dir);
}
