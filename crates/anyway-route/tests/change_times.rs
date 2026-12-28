// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! How long a change of what an output plays takes, and how long the output is silent for it: real
//! senders on loopback, the runner with a pass every 10 ms, and a card that plays blocks of 10 ms in
//! real time. Each figure is told as "measured"; on a machine that wakes late it is not judged.

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyway_route::core::resolve::Action;
use anyway_route::runner::Runner;
use anyway_route::sink::{Sink, TestSink};
use anyway_stream::clock::{ClockModel, MediaClock};
use anyway_stream::net::{local_now_ns, system_tai_ns};
use anyway_stream::proto::sdp::StreamInfo;
use anyway_stream::send_session::{PacketSource, SendConfig, SendSession};

const OUTPUTS: usize = 4;
const CHANNELS: usize = 4;
const TIMES: usize = 20;

/// Every sample of a channel says which it is.
struct Says(usize);

fn level(stream: usize, channel: usize) -> f32 {
    (stream * CHANNELS + channel + 1) as f32 / 20.0
}

impl PacketSource for Says {
    fn fill(&mut self, frame: i64, _: &ClockModel, _: &MediaClock, samples: &mut [f32]) -> i64 {
        for (n, sample) in samples.iter_mut().enumerate() {
            *sample = level(self.0, n % CHANNELS);
        }
        frame
    }
}

type Map = [Option<u16>; OUTPUTS];

struct Rig {
    runner: Runner,
    sink: TestSink,
    streams: Vec<StreamInfo>,
    stop: Arc<AtomicBool>,
    began_ns: i64,
    blocks: i64,
    out: [Vec<f32>; OUTPUTS],
    /// The latest a block was played, in ms.
    late_ms: i64,
    /// What each subscription (from 1) is to play.
    maps: Vec<Map>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.runner.stop_all();
    }
}

impl Rig {
    /// Subscription 1 plays stream 0 on output 0, and subscription 2 stream 1 on output 3.
    fn new() -> Option<Rig> {
        anyway_route::discover::loopback()?;
        let stop = Arc::new(AtomicBool::new(false));
        let mut streams = Vec::new();
        for n in 0..3 {
            let mut config = SendConfig::new(format!("change times {n}"), CHANNELS as u16);
            config.destination = Some(Ipv4Addr::new(239, 69, 245, 1 + n as u8));
            config.port = 5394;
            let model = ClockModel::fixed(local_now_ns(), system_tai_ns());
            let mut send = SendSession::open(Ipv4Addr::LOCALHOST, config, None, model).ok()?;
            streams.push(send.stream().clone());
            let stopping = stop.clone();
            std::thread::spawn(move || {
                while !stopping.load(Ordering::Relaxed) {
                    send.send_next(&mut Says(n));
                }
            });
        }
        let sink = TestSink::new(OUTPUTS, 48_000);
        let opened = sink.clone();
        let open = Box::new(move || Ok(Box::new(opened.clone()) as Box<dyn Sink>));
        let mut runner = Runner::new(Ipv4Addr::LOCALHOST, open);
        runner.open_if_missing();
        let began_ns = local_now_ns();
        sink.start_clock_at(began_ns);
        let mut rig = Rig {
            runner,
            sink,
            streams,
            stop,
            began_ns,
            blocks: 0,
            out: Default::default(),
            late_ms: 0,
            maps: vec![[None; OUTPUTS]; 3],
        };
        rig.play(300);
        rig.maps[0][0] = Some(0);
        rig.maps[1][3] = Some(0);
        rig.join(1, false);
        rig.join(2, false);
        rig.play(700);
        assert_eq!(rig.is(0), level(0, 0));
        Some(rig)
    }

    fn map(&self, id: usize) -> Option<Vec<Option<u16>>> {
        let map = self.maps[id - 1].to_vec();
        map.iter().any(Option::is_some).then_some(map)
    }

    fn join(&mut self, id: usize, over_running: bool) {
        let action = Action::Join {
            id: id as u32,
            stream: self.streams[id - 1].clone(),
            second: None,
            wait_for_ptp_ms: 0,
            stream_clock: true,
            listen: false,
            watch: false,
            from: [Some(Ipv4Addr::LOCALHOST), None],
            over_running,
        };
        let map = self.map(id);
        self.runner.apply(&action, map).unwrap();
    }

    /// The engine's part of an edit: what each output is wanted for, and then each subscription's part.
    fn edit(&mut self, output: usize, to: Option<(usize, u16)>) {
        let before = self.maps.clone();
        for map in &mut self.maps {
            map[output] = None;
        }
        if let Some((id, channel)) = to {
            self.maps[id - 1][output] = Some(channel);
        }
        self.wanted();
        for id in 1..=self.maps.len() {
            let had = before[id - 1].iter().any(Option::is_some);
            if before[id - 1] == self.maps[id - 1] {
                continue;
            }
            match self.map(id) {
                None => self.runner.apply(&Action::Leave { id: id as u32 }, None),
                Some(_) if !had => {
                    self.join(id, false);
                    Ok(())
                }
                map => self.runner.apply(&Action::Refeed { id: id as u32 }, map),
            }
            .unwrap();
        }
    }

    fn wanted(&mut self) {
        let of = |o: usize| self.maps.iter().position(|m| m[o].is_some());
        let wanted = (0..OUTPUTS).map(|o| of(o).map(|n| n as u32 + 1)).collect();
        self.runner.set_wanted(wanted, Default::default());
    }

    /// Plays for `ms` in real time, with a pass after each block.
    fn play(&mut self, ms: i64) {
        for _ in 0..ms / 10 {
            let due = self.began_ns + self.blocks * 10_000_000;
            let wait = due - local_now_ns();
            if wait > 0 {
                std::thread::sleep(Duration::from_nanos(wait as u64));
            }
            self.late_ms = self.late_ms.max((local_now_ns() - due) / 1_000_000);
            self.blocks += 1;
            let block = self.sink.render(480);
            for frame in block.as_chunks::<OUTPUTS>().0 {
                for (out, sample) in self.out.iter_mut().zip(frame) {
                    out.push(*sample);
                }
            }
            self.runner.collect();
            self.runner.reports(local_now_ns());
        }
    }

    /// The level an output plays now, or 0 for one that is none.
    fn is(&self, output: usize) -> f32 {
        let now = *self.out[output].last().unwrap();
        let all = (0..3).flat_map(|s| (0..CHANNELS).map(move |c| level(s, c)));
        all.into_iter()
            .find(|l| (now - l).abs() < 1e-3)
            .unwrap_or(0.0)
    }

    /// Does `change` [`TIMES`] times, `back` after each, and tells how long it took until output 0
    /// played `want` for good, and how long it was silent. The most of each.
    fn measure(
        &mut self,
        what: &str,
        want: f32,
        change: impl Fn(&mut Rig),
        back: impl Fn(&mut Rig),
    ) -> (f64, f64) {
        let ms = |frames: usize| frames as f64 / 48.0;
        let (mut took, mut silent) = (Vec::new(), Vec::new());
        self.late_ms = 0;
        for _ in 0..TIMES {
            let from = self.out[0].len();
            change(self);
            self.play(600);
            let heard = &self.out[0][from..];
            let other = heard.iter().rposition(|s| (s - want).abs() > 1e-3);
            took.push(ms(other.map_or(0, |n| n + 1)));
            silent.push(ms(heard.iter().filter(|s| s.abs() < 0.04).count()));
            back(self);
            self.play(600);
        }
        for all in [&mut took, &mut silent] {
            all.sort_by(f64::total_cmp);
        }
        let of = |all: &[f64]| (all[TIMES / 2], all[TIMES - 1]);
        println!(
            "measured: {what}: {:.0} ms until it plays ({:.0} at most), {:.0} ms silent ({:.0} at most); a block came {} ms late at most",
            of(&took).0, of(&took).1, of(&silent).0, of(&silent).1, self.late_ms
        );
        match self.late_ms >= 20 {
            true => (0.0, 0.0),
            false => (of(&took).1, of(&silent).1),
        }
    }
}

#[test]
fn a_change_is_heard_soon_and_silences_nothing() {
    let Some(mut rig) = Rig::new() else { return };
    let first = |rig: &mut Rig| rig.edit(0, Some((1, 0)));
    // Subscription 1 has channel 1 on another output already.
    rig.edit(1, Some((1, 1)));
    rig.play(500);
    let received = rig.measure(
        "a channel that is received already",
        level(0, 1),
        |rig| rig.edit(0, Some((1, 1))),
        first,
    );
    let new = rig.measure(
        "a channel of the stream that nobody used",
        level(0, 2),
        |rig| rig.edit(0, Some((1, 2))),
        first,
    );
    let again = rig.measure(
        "a session in the place of the one that plays",
        level(0, 0),
        |rig| rig.join(1, true),
        |_| (),
    );
    rig.edit(1, None);
    rig.play(500);
    let press = rig.measure(
        "a press on another stream, which is received already",
        level(1, 0),
        |rig| rig.edit(0, Some((2, 0))),
        first,
    );
    let cold = rig.measure(
        "a press on a stream that nobody receives",
        level(2, 0),
        |rig| rig.edit(0, Some((3, 0))),
        first,
    );
    rig.edit(1, Some((1, 1)));
    rig.play(500);
    let off = rig.measure(
        "switched off, and another output on",
        0.0,
        |rig| rig.edit(0, None),
        first,
    );
    // The card had the 200 ms to learn, and only the audio is waited for: 60 ms of the stream's delay,
    // some blocks, and a fade.
    for (what, (took, silent), most) in [
        ("received", received, 40.0),
        ("new channel", new, 150.0),
        ("new session", again, 150.0),
        ("another stream, received", press, 40.0),
        // Its clock is new too, and is listened to for 200 ms.
        ("another stream, not received", cold, 330.0),
    ] {
        assert!(
            took <= most && silent == 0.0,
            "{what}: {took} ms, {silent} silent"
        );
    }
    assert!(off.0 <= 30.0, "{off:?}");
}
