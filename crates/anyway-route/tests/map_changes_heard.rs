// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What is counted as silence is held against what was heard, while maps change: real senders on
//! loopback, the runner, and a card that keeps what it played. After a change the replaced feed
//! plays on until the new one sounds, which is no silence; a card that stands still is.

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyway_route::core::dropouts::Dropouts;
use anyway_route::core::resolve::{Action, Fine};
use anyway_route::runner::Runner;
use anyway_route::sink::{Sink, TestSink};
use anyway_stream::clock::ClockModel;
use anyway_stream::net::{local_now_ns, system_tai_ns};
use anyway_stream::proto::sdp::StreamInfo;
use anyway_stream::send_session::{SendConfig, SendSession, Tone};

const OUTPUTS: usize = 64;
/// A block of 10 ms at 48 kHz.
const BLOCK: usize = 480;

fn sender(interface: Ipv4Addr, n: u8, stop: Arc<AtomicBool>) -> StreamInfo {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut config = SendConfig::new(format!("map changes {n}"), 8);
        config.destination = Some(Ipv4Addr::new(239, 69, 247, n));
        config.port = 5324;
        let model = ClockModel::fixed(local_now_ns(), system_tai_ns());
        let mut session = SendSession::open(interface, config, None, model).unwrap();
        tx.send(session.stream().clone()).unwrap();
        let mut tone = Tone::new(1000.0, -20.0, 48_000, 8);
        while !stop.load(Ordering::Relaxed) {
            session.send_next(&mut tone);
        }
    });
    rx.recv().unwrap()
}

/// Streams, each on outputs of its own from `4 * id`; every other map has one output more.
fn map(id: u32, more: bool) -> Vec<Option<u16>> {
    let mut map = vec![None; OUTPUTS];
    let at = id as usize * 4;
    (map[at], map[at + 1]) = (Some(0), Some(1));
    map[at + 2] = more.then_some(3);
    map
}

struct Heard {
    /// Of each stream: dropouts, their time, the longest time unplayed (ms).
    counted: Vec<(u64, u64, u64)>,
    /// How long the output each map keeps was silent, in ms.
    silent_ms: Vec<u64>,
    lines: Vec<String>,
}

/// Plays `streams` for 8 s with a new map for each every `every` ms and a pass every `pass` ms;
/// the card stands still while `stuck` says so (ms since the maps began to change).
fn play(streams: &[StreamInfo], every: u64, pass: u64, stuck: std::ops::Range<u64>) -> Heard {
    let sink = TestSink::new(OUTPUTS, 48_000);
    let card = sink.clone();
    let open = move || Ok(Box::new(card.clone()) as Box<dyn Sink>);
    let mut runner = Runner::new(Ipv4Addr::LOCALHOST, Box::new(open));
    runner.open_if_missing();
    sink.start_clock_at(local_now_ns());
    let ids = 1..=streams.len() as u32;
    for (id, stream) in ids.clone().zip(streams) {
        let join = Action::Join {
            id,
            stream: stream.clone(),
            second: None,
            wait_for_ptp_ms: 0,
            stream_clock: true,
            watch: false,
            listen: false,
            from: [Some(stream.origin), None],
            over_running: false,
        };
        runner.apply(&join, Some(map(id, false))).unwrap();
    }
    let mut dropouts = Dropouts::new();
    let mut heard = Heard {
        counted: Vec::new(),
        silent_ms: vec![0; streams.len()],
        lines: Vec::new(),
    };
    const SETTLE: u64 = 2_000;
    let began = Instant::now();
    let (mut blocks, mut changed, mut passed, mut maps, mut on) = (0, 0, 0, 0u32, false);
    loop {
        let now = began.elapsed().as_millis() as u64;
        let at = now.saturating_sub(SETTLE);
        if at >= 8_000 {
            break;
        }
        if on && now - changed >= every && at < 7_000 {
            (changed, maps) = (now, maps + 1);
            for id in ids.clone() {
                let map = map(id, maps % 2 == 1);
                let _ = runner.apply(&Action::Refeed { id }, Some(map));
            }
        }
        while blocks < now / 10 {
            if on && stuck.contains(&at) {
                // The time passes, and nothing of it is played.
                sink.skip(BLOCK);
                heard.silent_ms.iter_mut().for_each(|s| *s += 10);
            } else {
                let block = sink.render(BLOCK);
                for (id, silent) in ids.clone().zip(&mut heard.silent_ms) {
                    let output = block.iter().skip(id as usize * 4).step_by(OUTPUTS);
                    for ms in output.copied().collect::<Vec<f32>>().chunks(48) {
                        let peak = ms.iter().fold(0f32, |p, s| p.max(s.abs()));
                        *silent += u64::from(on && peak < 0.05);
                    }
                }
            }
            blocks += 1;
        }
        if now - passed >= pass {
            passed = now;
            runner.reports(local_now_ns());
            for (id, sample) in runner.take_samples() {
                if now < SETTLE {
                    continue;
                }
                heard.lines.extend(dropouts.sample(now, now, id, &sample));
                if !on {
                    dropouts.state(now, now, id, Fine::Receiving);
                }
            }
            on = now >= SETTLE;
            let lines = dropouts.tick(now, now, &|id| format!("Stage {id}"));
            heard.lines.extend(lines.into_iter().map(|(_, l)| l));
        }
        runner.collect();
        std::thread::sleep(Duration::from_millis(2));
    }
    for id in ids {
        let c = dropouts.counters(id).unwrap();
        let since = c.since_start;
        heard
            .counted
            .push((since.dropouts, since.dropout_ms, c.longest_unplayed_ms));
    }
    runner.stop_all();
    heard
}

#[test]
fn only_what_was_not_heard_is_counted_while_maps_change() {
    let Some(interface) = anyway_route::discover::loopback() else {
        return;
    };
    let stop = Arc::new(AtomicBool::new(false));
    let all: Vec<StreamInfo> = (1..=8)
        .map(|n| sender(interface, n, stop.clone()))
        .collect();
    for (streams, every, pass) in [(8, 200, 50), (8, 30, 100), (1, 60, 50), (1, 30, 600)] {
        let what = format!("{streams} streams, a map every {every} ms, a pass every {pass} ms");
        let h = play(&all[..streams], every, pass, 0..0);
        for (counted, silent_ms) in h.counted.iter().zip(&h.silent_ms) {
            // A machine held up may really be silent, and that is counted.
            assert!(
                *silent_ms >= 20 || (counted.0, counted.2) == (0, 0),
                "{what}: silent {silent_ms} ms, counted {counted:?}: {:?}",
                h.lines
            );
        }
        let silent = h.silent_ms.iter().any(|ms| *ms >= 1_900);
        assert!(
            silent || !h.lines.iter().any(|l| l.contains("is played")),
            "{what}: {:?}",
            h.lines
        );
    }
    // The card stands still for 3 s, and the maps go on changing.
    let h = play(&all[..2], 200, 50, 2_000..5_000);
    for (counted, silent_ms) in h.counted.iter().zip(&h.silent_ms) {
        assert!(counted.0 >= 1, "{counted:?}: {:?}", h.lines);
        assert!(
            counted.1.abs_diff(*silent_ms) <= 300,
            "silent {silent_ms} ms, counted {counted:?}"
        );
    }
    let said = h
        .lines
        .iter()
        .any(|l| l.starts_with("nothing of 2 streams"));
    assert!(said, "{:?}", h.lines);
    stop.store(true, Ordering::Relaxed);
}
