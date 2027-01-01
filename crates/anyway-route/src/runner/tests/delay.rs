// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The delay a person chose, on real sockets: measured in the samples at the output, on one path and on two.

use std::sync::atomic::AtomicI64;

use anyway_stream::send_session::PacketSource;

use super::*;
use crate::sim::{frame_of, ramp};
use crate::sink::AHEAD_NS;

/// Audio whose samples say which frame of the stream they are.
struct Stamps;

impl PacketSource for Stamps {
    fn fill(&mut self, frame: i64, _: &ClockModel, _: &MediaClock, samples: &mut [f32]) -> i64 {
        for (n, at) in samples.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            at.fill(ramp(frame + n as i64));
        }
        frame
    }
}

struct Stamped {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    streams: Vec<StreamInfo>,
    model: ClockModel,
    media: MediaClock,
    /// The latest it sent a packet, in ns: woken late, it leaves a gap that is not the engine's.
    late_ns: Arc<AtomicI64>,
}

impl Stamped {
    fn start(interface: Ipv4Addr, name: &str, groups: &[Ipv4Addr], port: u16) -> Stamped {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let late_ns = Arc::new(AtomicI64::new(0));
        let late = late_ns.clone();
        let mut config = SendConfig::new(name, 2);
        config.destination = Some(groups[0]);
        config.port = port;
        if let Some(group) = groups.get(1) {
            let mut second = SecondaryLeg::new(interface);
            second.destination = Some(*group);
            config.secondary = Some(second);
        }
        let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
        let thread = std::thread::spawn(move || {
            let mut session = SendSession::open(interface, config, None, model).unwrap();
            tx.send(session.stream().clone()).unwrap();
            while !stopping.load(Ordering::Relaxed) {
                late.fetch_max(session.send_next(&mut Stamps).late_ns, Ordering::Relaxed);
            }
        });
        let first = rx.recv().unwrap();
        let of = |group: &Ipv4Addr| StreamInfo {
            destination: *group,
            ..first.clone()
        };
        Stamped {
            stop,
            thread: Some(thread),
            streams: groups.iter().map(of).collect(),
            model,
            media: MediaClock {
                sample_rate: RATE,
                offset: 0,
            },
            late_ns,
        }
    }

    /// How many frames after its own time what the card played last on output 1 was heard.
    fn delay(&self, card: &Card, began_ns: i64) -> f64 {
        let frames = (card.out.len() / 2 - 1) as i64;
        let heard_ns = began_ns + frames * 1_000_000_000 / i64::from(RATE) + AHEAD_NS;
        let heard = self.media.frame(self.model.ptp_ns(heard_ns));
        heard as f64 - frame_of(card.out[card.out.len() - 2], heard)
    }
}

impl Drop for Stamped {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.thread.take().unwrap().join();
    }
}

fn delays(us: Option<u32>) -> BTreeMap<u32, u32> {
    us.map(|us| (1, us)).into_iter().collect()
}

/// Chosen before the join, it is there from the first sample (as after a restart); changed while it plays, it
/// is what the output does then, to the sample; and back to automatic.
fn a_chosen_delay_is_at_the_output(name: &str, last: &[u8], port: u16) {
    let Some(interface) = interface() else { return };
    let groups: Vec<_> = last
        .iter()
        .map(|n| Ipv4Addr::new(239, 69, 251, *n))
        .collect();
    let sender = Stamped::start(interface, name, &groups, port);
    let sink = TestSink::new(2, RATE);
    let mut runner = Runner::new(interface, opener(&sink));
    runner.set_delays(delays(Some(60_000)));
    let action = match &sender.streams[..] {
        [one] => join(one),
        both => join_both(&both[0], &both[1]),
    };
    runner.apply(&action, Some(vec![Some(0), None])).unwrap();
    let mut card = Card::new(&sink, 2);
    let began_ns = sink.began_ns();
    until_playing(&mut runner, &mut card);
    if last.len() > 1 {
        until_report(&mut runner, &mut card, "both paths", played([true, true]));
    }
    let settle = |runner: &mut Runner, card: &mut Card| {
        for _ in 0..40 {
            card.run_blocks(1);
            report(runner);
        }
    };
    settle(&mut runner, &mut card);
    let first = sender.delay(&card, began_ns);
    // Timed by its packets: their way here is in it, which is less than 3 ms on this machine.
    assert!(
        (first - 2_880.0).abs() < 144.0,
        "60 ms chosen: {first} frames"
    );
    let from = card.out.len();
    let mut before = (60_000, first);
    for us in [120_000, 250_000, 80_250] {
        runner.set_delays(delays(Some(us)));
        settle(&mut runner, &mut card);
        let now = sender.delay(&card, began_ns);
        let moved = f64::from(us as i32 - before.0) * 48.0 / 1_000.0;
        // The clock it is timed by moves a little meanwhile.
        assert!(
            (now - before.1 - moved).abs() < 24.0,
            "{us} us: {now} frames, before {before:?}"
        );
        let said = report(&mut runner).delay_ms.unwrap();
        assert!(
            (said - us as f32 / 1_000.0).abs() < 0.1,
            "{us} us: says {said} ms"
        );
        before = (us as i32, now);
    }
    runner.set_delays(delays(None));
    settle(&mut runner, &mut card);
    let automatic = sender.delay(&card, began_ns);
    let says = f64::from(report(&mut runner).delay_ms.unwrap()) * 48.0;
    assert_eq!(runner.held[&1].source().unwrap().chosen, None);
    assert!(
        (automatic - says - (first - 2_880.0)).abs() < 24.0,
        "automatic: {automatic} frames, says {says}"
    );
    let end = report(&mut runner);
    let sent_late_ms = sender.late_ns.load(Ordering::Relaxed) / 1_000_000;
    if card.latest * 10 <= LATE_MS && sent_late_ms < 4 {
        assert_eq!(end.counters, [0, 0, 0, 0], "{end:?}");
        let out = Card::channel(&card.out[from..], 0, 2);
        // Where the ramp begins anew the resampler rings by a seventh of the step.
        let least = out.iter().fold(1.0f32, |l, s| l.min(*s));
        assert!(
            least > 0.1,
            "a gap: {least}, packets {sent_late_ms} ms late"
        );
    }
    assert_eq!(runner.take_notes(), []);
    runner.stop_all();
}

#[test]
fn a_chosen_delay_is_at_the_output_of_one_path() {
    a_chosen_delay_is_at_the_output("anyway-route runner delay", &[181], 5281);
}

#[test]
fn a_chosen_delay_is_at_the_output_of_two_paths() {
    a_chosen_delay_is_at_the_output("anyway-route runner two delays", &[182, 183], 5282);
}

/// Shorter than the device can do: it plays at the least that it can, without a gap, and that is said once.
#[test]
fn a_delay_that_is_too_short_is_said_and_plays() {
    let Some(interface) = interface() else { return };
    let groups = [Ipv4Addr::new(239, 69, 251, 184)];
    let sender = Stamped::start(interface, "anyway-route runner short", &groups, 5284);
    let sink = TestSink::new(2, RATE);
    let mut runner = Runner::new(interface, opener(&sink));
    let map = Some(vec![Some(0), None]);
    runner.apply(&join(&sender.streams[0]), map).unwrap();
    let mut card = Card::new(&sink, 2);
    until_playing(&mut runner, &mut card);
    runner.set_delays(delays(Some(1_000)));
    let from = card.out.len();
    for _ in 0..100 {
        card.run_blocks(1);
        report(&mut runner);
    }
    let plays = report(&mut runner).delay_ms.unwrap();
    assert!(plays > 10.0, "a block of 10 ms and the device: {plays}");
    let notes = runner.take_notes();
    assert!(!notes.is_empty() && notes.len() < 4, "{notes:?}");
    assert!(
        notes[0].1.contains("the chosen delay of 1 ms is too short"),
        "{notes:?}"
    );
    let sent_late_ms = sender.late_ns.load(Ordering::Relaxed) / 1_000_000;
    if card.latest * 10 <= LATE_MS && sent_late_ms < 4 {
        let out = Card::channel(&card.out[from..], 0, 2);
        // Where the ramp begins anew the resampler rings by a seventh of the step.
        let least = out.iter().fold(1.0f32, |l, s| l.min(*s));
        assert!(
            least > 0.1,
            "a gap: {least}, packets {sent_late_ms} ms late"
        );
    }
    runner.stop_all();
}
