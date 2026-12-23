// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The bound on the memory received audio takes, with real sessions on loopback (no packet is
//! sent but in the second test), in a program of its own: the bound is the whole program's.

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyway_route::core::profile::{audio_bytes, Profile};
use anyway_route::core::resolve::{Action, Report};
use anyway_route::runner::Runner;
use anyway_route::sink::{Sink, TestSink};
use anyway_stream::clock::ClockModel;
use anyway_stream::net::local_now_ns;
use anyway_stream::proto::pcm::Encoding;
use anyway_stream::proto::sdp::{RefClock, StreamInfo};
use anyway_stream::ring::{buffer_bytes, set_buffer_limit};
use anyway_stream::send_session::{SendConfig, SendSession, Tone};

const OUTPUTS: usize = 64;
/// 10 ms.
const BLOCK: usize = 480;

fn stream(n: u8, channels: u16, sample_rate: u32) -> StreamInfo {
    StreamInfo {
        name: format!("anyway-route bound {n}"),
        origin: Ipv4Addr::LOCALHOST,
        session_id: u64::from(n),
        session_version: 1,
        destination: Ipv4Addr::new(239, 69, 247, n),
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
        };
        rig.runner.open_if_missing();
        rig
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
            if wait > 0 {
                std::thread::sleep(std::time::Duration::from_nanos(wait as u64));
            }
        }
        heard
    }

    /// Renders and reports for `ms`, as the engine and the card do, faster than real time but
    /// for the runner's clock.
    fn run(&mut self, ms: u64) {
        for _ in 0..ms / 10 {
            self.sink.render(BLOCK);
            self.runner.collect();
            self.runner.reports(local_now_ns());
            std::thread::sleep(std::time::Duration::from_millis(10));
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
    // More channels than there is room for: it goes on as it was, and the change waits.
    let why = rig.runner.apply(&refeed, on(0..12)).unwrap_err();
    assert!(
        why.contains("no room for its audio: 12 channels") && why.contains("the rest plays on"),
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

/// Milliseconds of `heard` (one output) with next to nothing in them.
fn silent_ms(heard: &[f32]) -> usize {
    let quiet = |ms: &[f32]| ms.iter().all(|s| s.abs() < 0.01);
    heard.chunks(48).filter(|ms| quiet(ms)).count()
}

/// A change of map never takes away the sound of an output it keeps, with every byte taken: the
/// change is made within the memory the stream has, or waits while the old map plays on.
#[test]
fn a_change_never_silences_what_it_keeps() {
    let _turn = turn();
    let mut config = SendConfig::new("anyway-route bound tone", 8);
    config.destination = Some(Ipv4Addr::new(239, 69, 247, 100));
    let model = ClockModel::fixed(local_now_ns(), 1_797_000_000_000_000_000);
    let Ok(mut send) = SendSession::open(Ipv4Addr::LOCALHOST, config, None, model) else {
        eprintln!("cannot send on loopback here: skipped");
        return;
    };
    let tone = send.stream().clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let sender = std::thread::spawn(move || {
        let mut source = Tone::new(1_000.0, -20.0, 48_000, 8);
        while !stopping.load(Ordering::Relaxed) {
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
    // The second output is taken away while the change waits: it stops, the first plays on.
    let less = map([Some(0), None, Some(2), Some(3)]);
    rig.runner.apply(&change, less).unwrap_err();
    rig.hear(400);
    let heard = rig.hear(300);
    assert_eq!(heard.map(|o| silent_ms(&o)), [0, 300, 300, 300]);
    assert!(rig.report(1).change_waits);
    // Neither of its outputs is left: nothing plays, and it is held till there is room.
    let others = map([None, None, Some(2), Some(3)]);
    let others = others.map(|mut m| {
        m[..2].copy_from_slice(&[Some(4), Some(6)]);
        m
    });
    rig.runner.apply(&change, others).unwrap_err();
    rig.hear(400);
    let heard = rig.hear(100);
    assert_eq!(heard.map(|o| silent_ms(&o)), [100; 4]);
    assert_eq!(rig.is(1), (true, Some(4)));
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
    stop.store(true, Ordering::Relaxed);
    sender.join().unwrap();
    rig.runner.stop_all();
    set_buffer_limit(usize::MAX);
}
