// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! One stream on several sound devices, with a real sender on loopback: each device has its own
//! feeds, and what happens to one is not heard on another.

use std::cell::Cell;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyway_route::core::profile::audio_bytes;
use anyway_route::core::resolve::{Action, Report};
use anyway_route::runner::{Runner, BLOCK_OUTPUTS};
use anyway_route::sink::{Sink, TestSink};
use anyway_stream::clock::ClockModel;
use anyway_stream::net::{local_now_ns, system_tai_ns};
use anyway_stream::proto::sdp::StreamInfo;
use anyway_stream::ring::buffer_bytes;
use anyway_stream::send_session::{SendConfig, SendSession, Tone};

mod common;
use common::{waited_ms, waits, WAITED_MS};

/// Each device has two outputs.
const OUTPUTS: usize = 2;

/// The tests one after another: the memory of received audio is counted for the whole program.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

thread_local! {
    /// The longest a pause of this test lasted beyond its time.
    static OVERSLEPT_MS: Cell<u64> = const { Cell::new(0) };
}

/// Runs `test`, again if it fails on a machine that woke it late, as GitHub's Macs do: the sender
/// is late there too, and the sound has gaps by itself. A failure on a machine that was in time
/// counts at once; one that is late every time is not judged, and that is said.
fn judged(test: fn()) {
    for _ in 0..4 {
        OVERSLEPT_MS.set(0);
        let Err(why) = std::panic::catch_unwind(test) else {
            return;
        };
        if OVERSLEPT_MS.get() < WAITED_MS {
            std::panic::resume_unwind(why);
        }
        eprintln!("a pause was {} ms too long: again", OVERSLEPT_MS.get());
    }
    eprintln!("NOT JUDGED: this machine wakes late every time");
}

struct Sender {
    stream: StreamInfo,
    stop: Arc<AtomicBool>,
}

impl Sender {
    fn start(n: u8) -> Option<Sender> {
        Sender::of(n, 8)
    }

    fn of(n: u8, channels: u16) -> Option<Sender> {
        let mut config = SendConfig::new(format!("several cards {n}"), channels);
        config.destination = Some(Ipv4Addr::new(239, 69, 246, n));
        config.port = 5374;
        let model = ClockModel::fixed(local_now_ns(), system_tai_ns());
        let mut send = SendSession::open(Ipv4Addr::LOCALHOST, config, None, model)
            .map_err(|e| eprintln!("cannot send on loopback here ({e}): skipped"))
            .ok()?;
        let stream = send.stream().clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        std::thread::spawn(move || {
            let mut tone = Tone::new(1_000.0, -20.0, 48_000, usize::from(channels));
            while !stopping.load(Ordering::Relaxed) {
                send.send_next(&mut tone);
            }
        });
        Some(Sender { stream, stop })
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A sound device that is rendered in real time, and what its outputs played.
struct Card {
    sink: TestSink,
    rate: u32,
    began_ns: i64,
    blocks: i64,
    out: [Vec<f32>; OUTPUTS],
}

impl Card {
    fn new(rate: u32) -> Card {
        let (sink, began_ns) = (TestSink::new(OUTPUTS, rate), local_now_ns());
        sink.start_clock_at(began_ns);
        Card {
            sink,
            rate,
            began_ns,
            blocks: 0,
            out: Default::default(),
        }
    }

    fn boxed(&self) -> Box<dyn Sink> {
        Box::new(self.sink.clone())
    }

    /// Plays the blocks of 10 ms due by now.
    fn play(&mut self) {
        while self.began_ns + self.blocks * 10_000_000 <= local_now_ns() {
            self.blocks += 1;
            let block = self.sink.render(self.rate as usize / 100);
            for frame in block.as_chunks::<OUTPUTS>().0 {
                for (out, sample) in self.out.iter_mut().zip(frame) {
                    out.push(*sample);
                }
            }
        }
    }

    /// How many ms of what `output` played since `from` (in frames) were silent.
    fn silent_ms(&self, output: usize, from: usize) -> usize {
        let ms = self.rate as usize / 1_000;
        let heard = self.out[output][from..].chunks_exact(ms);
        heard.filter(|ms| ms.iter().all(|s| s.abs() < 0.05)).count()
    }

    fn now(&self) -> usize {
        self.out[0].len()
    }
}

struct Rig {
    runner: Runner,
    first: Card,
    /// The others, by block; None: it stands still.
    others: Vec<(usize, Option<Card>)>,
    /// What each thread had waited for a processor when it began.
    began: std::collections::BTreeMap<std::ffi::OsString, u64>,
}

impl Rig {
    fn new(second: Option<Card>) -> Rig {
        let first = Card::new(48_000);
        let sink = first.sink.clone();
        let open = Box::new(move || Ok(Box::new(sink.clone()) as Box<dyn Sink>));
        let mut runner = Runner::new(Ipv4Addr::LOCALHOST, open);
        runner.open_if_missing();
        if let Some(card) = &second {
            runner.set_card(1, Some(card.boxed()));
        }
        let others = second.into_iter().map(|c| (1, Some(c))).collect();
        Rig {
            runner,
            first,
            others,
            began: waits(),
        }
    }

    /// `ms` of silence, where `most` may be: more is a fault, unless a thread had to wait for a
    /// processor meanwhile.
    fn silent(&self, ms: usize, most: usize, what: &str) {
        let waited = waited_ms(&self.began);
        if ms > most && waited >= WAITED_MS {
            eprintln!("NOT JUDGED: {what}: {ms} ms silent; a thread waited {waited} ms");
            return;
        }
        assert!(ms <= most, "{what}: {ms} ms silent, of {most}");
    }

    fn second(&self) -> &Card {
        self.others[0].1.as_ref().unwrap()
    }

    /// Runs for `ms`, a pass every 10 ms, as the engine does.
    fn run(&mut self, ms: i64) -> Vec<Report> {
        let until = local_now_ns() + ms * 1_000_000;
        let mut seen = Vec::new();
        while local_now_ns() < until {
            self.first.play();
            for (_, card) in &mut self.others {
                card.iter_mut().for_each(Card::play);
            }
            self.runner.collect();
            let reports = self.runner.reports(local_now_ns());
            seen.extend(reports.into_iter().map(|(_, r)| r));
            let slept = std::time::Instant::now();
            std::thread::sleep(Duration::from_millis(5));
            let over = slept.elapsed().as_millis() as u64;
            OVERSLEPT_MS.set(OVERSLEPT_MS.get().max(over.saturating_sub(5)));
        }
        for r in &seen {
            assert_eq!(r.failed, None);
        }
        seen
    }
}

fn join(stream: &StreamInfo) -> Action {
    Action::Join {
        id: 1,
        stream: stream.clone(),
        second: None,
        wait_for_ptp_ms: 0,
        stream_clock: true,
        listen: false,
        watch: false,
        from: [Some(Ipv4Addr::LOCALHOST), None],
        over_running: false,
    }
}

const CHANGE: Action = Action::Refeed { id: 1 };

/// A map: the two outputs of the engine's card, and the two of the second device.
fn map(card: [Option<u16>; 2], second: [Option<u16>; 2]) -> Option<Vec<Option<u16>>> {
    let mut map = card.to_vec();
    map.resize(BLOCK_OUTPUTS, None);
    map.extend(second);
    Some(map)
}

#[test]
fn a_stream_plays_on_two_devices_and_a_change_on_one_is_none_on_the_other() {
    judged(|| {
        let _turn = turn();
        let Some(sender) = Sender::start(1) else {
            return;
        };
        // The second runs at a rate of its own.
        let mut rig = Rig::new(Some(Card::new(44_100)));
        let both = map([Some(0), Some(1)], [Some(2), None]);
        rig.runner.apply(&join(&sender.stream), both).unwrap();
        rig.run(1_000);
        let (from, there) = (rig.first.now(), rig.second().now());
        rig.run(500);
        rig.silent(
            rig.first.silent_ms(0, from),
            0,
            "the engine's card, output 0, from from",
        );
        rig.silent(
            rig.first.silent_ms(1, from),
            0,
            "the engine's card, output 1, from from",
        );
        rig.silent(
            rig.second().silent_ms(0, there),
            0,
            "the other, output 0, from there",
        );
        assert!(
            rig.second().silent_ms(1, there) >= 480,
            "nothing is routed there"
        );
        // Changes on the second alone, faster than they are heard: no feed more on the first.
        let (from, there) = (rig.first.now(), rig.second().now());
        for n in 0..8 {
            let more = (n % 2 == 0).then_some(3);
            let to = map([Some(0), Some(1)], [Some(2), more]);
            rig.runner.apply(&CHANGE, to).unwrap();
            rig.run(130);
            assert_eq!(rig.first.sink.feeds(), 1);
        }
        let to = map([Some(0), Some(1)], [Some(2), Some(3)]);
        rig.runner.apply(&CHANGE, to).unwrap();
        rig.run(700);
        rig.silent(
            rig.first.silent_ms(0, from),
            0,
            "the engine's card, output 0, from from",
        );
        rig.silent(
            rig.first.silent_ms(1, from),
            0,
            "the engine's card, output 1, from from",
        );
        rig.silent(rig.second().silent_ms(0, there), 0, "what a change keeps");
        let last = rig.second().now() - 4_410;
        rig.silent(
            rig.second().silent_ms(1, last),
            0,
            "the last change is made",
        );
        // Off the second altogether, and the first goes on.
        let from = rig.first.now();
        rig.runner
            .apply(&CHANGE, map([Some(0), Some(1)], [None; 2]))
            .unwrap();
        rig.run(300);
        rig.silent(
            rig.first.silent_ms(0, from),
            0,
            "the engine's card, output 0, from from",
        );
        assert_eq!(rig.second().sink.feeds(), 0);
        rig.runner.stop_all();
    });
}

/// Pulled out: that device is silent, and nothing else changes. Back, it plays by itself.
#[test]
fn a_device_pulled_out_and_back_costs_the_other_nothing() {
    judged(|| {
        let _turn = turn();
        let Some(sender) = Sender::start(2) else {
            return;
        };
        let mut rig = Rig::new(Some(Card::new(48_000)));
        let both = map([Some(0), None], [Some(1), Some(2)]);
        rig.runner.apply(&join(&sender.stream), both).unwrap();
        rig.run(1_000);
        let from = rig.first.now();
        let packets = |rig: &mut Rig| rig.runner.take_samples()[0].1.packets;
        let before = packets(&mut rig);
        rig.second().sink.fail("unplugged");
        let failed = rig.runner.cards_failed();
        let failed: Vec<_> = failed
            .iter()
            .map(|(b, why, _)| (*b, why.as_str()))
            .collect();
        assert_eq!(failed, [(1, "unplugged")]);
        assert!(rig.runner.cards_failed().is_empty(), "said once");
        rig.others.clear();
        assert!(rig.run(500).iter().all(|r| r.joined && r.playing));
        // A change while it is away, for it and for the other.
        rig.runner
            .apply(&CHANGE, map([Some(0), Some(3)], [None, Some(2)]))
            .unwrap();
        rig.run(500);
        let back = Card::new(48_000);
        rig.runner.set_card(1, Some(back.boxed()));
        rig.others.push((1, Some(back)));
        rig.run(600);
        let there = rig.second().now() - 4_800;
        rig.silent(rig.second().silent_ms(1, there), 0, "it plays again");
        // All it played, which on a machine that wakes late is a little less than the time.
        let (silent, all) = (rig.second().silent_ms(0, 0), rig.second().now() / 48);
        assert!(
            all > 400 && silent + 10 >= all,
            "by the map as it is now: {silent} of {all} ms"
        );
        rig.silent(
            rig.first.silent_ms(0, from),
            0,
            "the engine's card, output 0, from from",
        );
        // The stream was received all along, by one session.
        let after = packets(&mut rig);
        assert!(after > before + 1_400, "{before} {after}");
        rig.runner.stop_all();
    });
}

/// A device that takes no more sound (a Bluetooth output that stalls) holds up no change on
/// another, however long it stands.
#[test]
fn a_device_that_stands_still_holds_up_no_other() {
    judged(|| {
        let _turn = turn();
        let Some(sender) = Sender::start(3) else {
            return;
        };
        let mut rig = Rig::new(Some(Card::new(48_000)));
        let both = map([Some(0), None], [Some(1), None]);
        rig.runner.apply(&join(&sender.stream), both).unwrap();
        rig.run(800);
        let stands = rig.others[0].1.take().unwrap();
        let from = rig.first.now();
        for n in 0..4 {
            // Every map is another on both; the second's changes wait for it.
            let on = (n % 2 == 0).then_some(4);
            rig.runner
                .apply(&CHANGE, map([Some(0), on], [Some(1), on]))
                .unwrap();
            let at = rig.first.now();
            rig.run(600);
            let silent = rig.first.silent_ms(1, at);
            match on {
                Some(_) => rig.silent(silent, 330, &format!("change {n}, until it is heard")),
                None => assert!(silent > 200, "change {n}: goes on for {silent} ms"),
            }
        }
        rig.silent(
            rig.first.silent_ms(0, from),
            0,
            "the engine's card, output 0, from from",
        );
        // Its own feeds don't pile up: the one that is heard, one that is to be, and the one
        // dropped for it, which goes when the device takes it.
        assert!(stands.sink.feeds() <= 3, "{}", stands.sink.feeds());
        rig.runner.stop_all();
    });
}

/// Routed to a device that isn't there: it is received, and heard as soon as the device is.
#[test]
fn a_stream_for_a_missing_device_waits_joined() {
    judged(|| {
        let _turn = turn();
        let Some(sender) = Sender::start(4) else {
            return;
        };
        let mut rig = Rig::new(None);
        let there = map([None; 2], [Some(0), Some(1)]);
        rig.runner.apply(&join(&sender.stream), there).unwrap();
        let seen = rig.run(500);
        // Nothing is amiss with the stream: that the device is away is the device's to say.
        assert!(seen.iter().all(|r| r.joined));
        assert!(seen.last().unwrap().playing, "received as it is to be");
        assert!(seen.last().unwrap().packet_age_ms.is_some_and(|a| a < 100));
        let card = Card::new(48_000);
        rig.runner.set_card(1, Some(card.boxed()));
        rig.others.push((1, Some(card)));
        rig.run(600);
        let from = rig.second().now() - 4_800;
        rig.silent(
            rig.second().silent_ms(0, from),
            0,
            "the other, output 0, from from",
        );
        rig.runner.stop_all();
    });
}

/// The engine's card is made again (its count of outputs changed): the other device plays on.
#[test]
fn the_card_made_again_costs_the_other_nothing() {
    judged(|| {
        let _turn = turn();
        let Some(sender) = Sender::start(5) else {
            return;
        };
        let mut rig = Rig::new(Some(Card::new(48_000)));
        let both = map([Some(0), Some(1)], [Some(2), Some(3)]);
        rig.runner.apply(&join(&sender.stream), both).unwrap();
        rig.run(1_000);
        let there = rig.second().now();
        assert!(rig.runner.reopen_device());
        rig.run(1_000);
        for output in 0..2 {
            let silent = rig.second().silent_ms(output, there);
            rig.silent(silent, 0, "the other device, as the card is made again");
            let last = rig.first.now() - 9_600;
            let silent = rig.first.silent_ms(output, last);
            rig.silent(silent, 0, "the card, made again");
        }
        rig.runner.stop_all();
    });
}

/// Received audio takes memory for what is played, on whichever device, and for no more: also
/// once nothing is asked for on a device, there or pulled out.
#[test]
fn a_device_no_longer_routed_to_gives_its_memory_back() {
    judged(|| {
        let _turn = turn();
        let Some(sender) = Sender::start(6) else {
            return;
        };
        let mut rig = Rig::new(Some(Card::new(48_000)));
        let card = [Some(0), None];
        let mut first = Some(join(&sender.stream));
        let mut to = |rig: &mut Rig, second, channels: u16| {
            let action = first.take().unwrap_or(CHANGE);
            rig.runner.apply(&action, map(card, second)).unwrap();
            rig.run(1_200);
            let taken = buffer_bytes() as u64;
            assert_eq!(taken, audio_bytes(48_000, channels), "{second:?}");
        };
        to(&mut rig, [None; 2], 1);
        to(&mut rig, [Some(1), Some(2)], 3);
        to(&mut rig, [Some(1), None], 2);
        // The same channel on both is kept once.
        to(&mut rig, [Some(1), Some(0)], 2);
        to(&mut rig, [None; 2], 1);
        to(&mut rig, [Some(1), Some(2)], 3);
        rig.second().sink.fail("unplugged");
        assert_eq!(rig.runner.cards_failed().len(), 1);
        rig.others.clear();
        // Kept for when it is back; and gone with the routes.
        to(&mut rig, [Some(1), Some(2)], 3);
        to(&mut rig, [None; 2], 1);
        rig.runner.stop_all();
    });
}

/// Both devices change, and a moment later the card is corrected: the change on the other is
/// heard as if there had been none.
#[test]
fn a_quick_correction_on_one_device_leaves_a_change_on_the_other_alone() {
    judged(|| {
        let _turn = turn();
        let Some(sender) = Sender::start(7) else {
            return;
        };
        let mut rig = Rig::new(Some(Card::new(48_000)));
        let start = map([Some(0), None], [Some(1), Some(2)]);
        rig.runner.apply(&join(&sender.stream), start).unwrap();
        rig.run(1_000);
        for (there, card) in [(Some(4), Some(5)), (Some(2), Some(6)), (Some(5), None)] {
            let (from, other) = (rig.first.now(), rig.second().now());
            let to = |second| map([Some(0), second], [Some(1), there]);
            rig.runner.apply(&CHANGE, to(Some(3))).unwrap();
            rig.run(60);
            rig.runner.apply(&CHANGE, to(card)).unwrap();
            rig.run(900);
            rig.silent(rig.first.silent_ms(0, from), 0, "what the card keeps");
            let kept = rig.second().silent_ms(0, other);
            rig.silent(kept, 0, "what the other keeps");
            let changed = rig.second().silent_ms(1, other);
            rig.silent(changed, 0, "what changes on the other");
        }
        rig.runner.stop_all();
    });
}

/// A device that takes no feed.
struct Refuses(TestSink);

impl Sink for Refuses {
    fn channels(&self) -> usize {
        self.0.channels()
    }
    fn rate(&self) -> u32 {
        self.0.rate()
    }
    fn add(
        &mut self,
        _: anyway_stream_audio::FeedConfig,
    ) -> Result<
        (
            anyway_stream_audio::FeedId,
            Arc<anyway_stream_audio::PlayerStats>,
        ),
        anyway_stream_audio::AddError,
    > {
        Err(anyway_stream_audio::AddError::Map("no".into()))
    }
    fn remove(&mut self, _: anyway_stream_audio::FeedId) {}
    fn remove_unheard(&mut self, _: anyway_stream_audio::FeedId) -> bool {
        false
    }
    fn collect(&mut self) {}
    fn failed(&self) -> Option<String> {
        None
    }
    fn feeds(&self) -> usize {
        0
    }
}

/// Refused by one device, a stream plays on the other; refused by all, it has failed, and says
/// so.
#[test]
fn a_stream_every_device_refuses_has_failed() {
    judged(|| {
        let _turn = turn();
        let Some(sender) = Sender::start(8) else {
            return;
        };
        for all in [false, true] {
            let sink = TestSink::new(OUTPUTS, 48_000);
            let open = move || -> Result<Box<dyn Sink>, String> {
                Ok(match all {
                    true => Box::new(Refuses(sink.clone())),
                    false => Box::new(sink.clone()),
                })
            };
            let mut runner = Runner::new(Ipv4Addr::LOCALHOST, Box::new(open));
            runner.open_if_missing();
            let refuses = Refuses(TestSink::new(OUTPUTS, 48_000));
            runner.set_card(1, Some(Box::new(refuses)));
            let both = map([Some(0), None], [Some(1), None]);
            let said = runner.apply(&join(&sender.stream), both).unwrap_err();
            assert!(said.contains("could not be played"), "{said}");
            let (_, report) = runner.reports(local_now_ns()).remove(0);
            assert_eq!((report.joined, report.failed.is_some()), (!all, all));
            runner.stop_all();
        }
    });
}

/// One change for a card that is away and for another device: the memory it was given is for
/// both, at once. The part for the card must not give back what the other's is to play, which
/// another stream would then take. (Random run 517.)
#[test]
fn a_change_on_two_devices_keeps_the_memory_of_both() {
    judged(|| {
        let _turn = turn();
        let Some(sender) = Sender::start(8) else {
            return;
        };
        let mut rig = Rig::new(Some(Card::new(48_000)));
        let one = map([None; 2], [None, Some(3)]);
        rig.runner.apply(&join(&sender.stream), one).unwrap();
        rig.run(500);
        rig.first.sink.fail("the sound server went");
        assert!(rig.runner.drop_failed().is_some());
        let more = map([Some(2), None], [Some(5), Some(3)]);
        rig.runner.apply(&CHANGE, more).unwrap();
        assert_eq!(buffer_bytes() as u64, audio_bytes(48_000, 3));
        rig.runner.stop_all();
    });
}

/// A device just plugged in finds its time in its first seconds, and may jump as it does: that is
/// its start, not a stream with dropouts, which would be shown red for a minute. A jump after that
/// is one.
#[test]
fn what_a_device_does_as_it_starts_is_no_dropout() {
    judged(|| {
        let _turn = turn();
        let Some(sender) = Sender::start(9) else {
            return;
        };
        let mut rig = Rig::new(None);
        rig.runner
            .apply(&join(&sender.stream), map([None; 2], [Some(1), None]))
            .unwrap();
        rig.run(300);
        let usb = Card::new(48_000);
        rig.runner.set_card(1, Some(usb.boxed()));
        rig.others.push((1, Some(usb)));
        let jumps = |rig: &mut Rig| {
            rig.second().sink.skip(4_800);
            let last = rig.run(600).pop().unwrap();
            (
                last.playing,
                last.counters[3],
                rig.runner.take_samples()[0].1.resyncs,
            )
        };
        rig.run(800);
        assert_eq!(jumps(&mut rig), (true, 0, 0), "as it starts");
        rig.run(2_500);
        let (playing, counted, sampled) = jumps(&mut rig);
        assert!(playing && counted > 0 && sampled > 0, "{counted} {sampled}");
        rig.runner.stop_all();
    });
}

/// A device that comes back with fewer outputs: what is on the missing ones is silent, as if they
/// were away, and nothing has failed. So a new route, or the device with all its outputs again,
/// sounds at once, not at the next try of a stream that failed.
#[test]
fn a_stream_for_outputs_a_device_lacks_is_only_silent() {
    judged(|| {
        let _turn = turn();
        let Some(sender) = Sender::start(9) else {
            return;
        };
        let mut rig = Rig::new(Some(Card::new(48_000)));
        let third = |channel| {
            let mut map = map([None; 2], [None; 2]).unwrap();
            map.push(channel);
            Some(map)
        };
        rig.runner
            .apply(&join(&sender.stream), third(Some(1)))
            .unwrap();
        let seen = rig.run(600);
        assert!(seen.iter().all(|r| r.joined));
        assert!(seen.last().unwrap().playing, "received, and silent");
        assert_eq!(rig.runner.take_notes(), []);
        let from = rig.second().now();
        let to = map([None; 2], [Some(0), None]);
        rig.runner.apply(&CHANGE, to).unwrap();
        rig.run(600);
        let late = rig.second().silent_ms(0, from);
        assert!(late < 400, "{late} ms until the new route sounds");
        // Back to the one it lacks, and then a wider device.
        rig.runner.apply(&CHANGE, third(Some(1))).unwrap();
        rig.run(300);
        let wide = TestSink::new(3, 48_000);
        let began = local_now_ns();
        wide.start_clock_at(began);
        rig.others.clear();
        rig.runner.set_card(1, Some(Box::new(wide.clone())));
        let (mut silent, mut blocks) = (0, 0);
        while blocks < 60 {
            rig.run(10);
            // Those due by now, as a device plays them: on a machine that wakes late, several.
            while blocks < 60 && began + blocks * 10_000_000 <= local_now_ns() {
                blocks += 1;
                let block = wide.render(480);
                if !block.chunks(3).any(|f| f[2].abs() > 0.05) {
                    silent = blocks;
                }
            }
        }
        assert!(silent < 40, "{silent} blocks of 10 ms until it sounds");
        rig.runner.stop_all();
    });
}

/// A send that has fewer channels now, played on two devices: the outputs on those that are not
/// there are silent, on whichever device, and the others play on with no break; a device with none
/// left has no feed, and nothing has failed. With its channels again, all play.
#[test]
fn a_send_that_loses_channels_is_silent_only_on_their_outputs() {
    judged(|| {
        let _turn = turn();
        let (Some(eight), Some(two)) = (Sender::start(10), Sender::of(11, 2)) else {
            return;
        };
        // The resolver joins the send as it is announced now over what plays.
        let over = |stream: &StreamInfo| match join(stream) {
            Action::Join {
                id,
                stream,
                second,
                wait_for_ptp_ms,
                stream_clock,
                listen,
                watch,
                from,
                ..
            } => Action::Join {
                id,
                stream,
                second,
                wait_for_ptp_ms,
                stream_clock,
                listen,
                watch,
                from,
                over_running: true,
            },
            other => other,
        };
        for second in [[Some(2), Some(0)], [Some(2), None]] {
            let mut rig = Rig::new(Some(Card::new(48_000)));
            let all = map([Some(0), Some(5)], second);
            rig.runner.apply(&join(&eight.stream), all.clone()).unwrap();
            rig.run(1_000);
            let (from, there) = (rig.first.now(), rig.second().now());
            rig.runner.apply(&over(&two.stream), all.clone()).unwrap();
            rig.run(1_000);
            rig.silent(
                rig.first.silent_ms(0, from),
                0,
                "its channel is still there",
            );
            let tail = rig.first.now() - 24_000;
            assert!(rig.first.silent_ms(1, tail) >= 499, "channel 6 is not");
            let tail = rig.second().now() - 24_000;
            assert!(rig.second().silent_ms(0, tail) >= 499, "nor is channel 3");
            if second[1].is_some() {
                rig.silent(rig.second().silent_ms(1, there), 0, "the other device's");
            } else {
                assert_eq!(rig.second().sink.feeds(), 0);
            }
            assert_eq!(rig.runner.take_notes(), [], "nothing to say of it");
            // Another map meanwhile, with one that is there and one that is not.
            let to = map([Some(1), Some(6)], [Some(1), Some(7)]);
            rig.runner.apply(&CHANGE, to).unwrap();
            rig.run(600);
            let (one, other) = (rig.first.now() - 4_800, rig.second().now() - 4_800);
            rig.silent(rig.first.silent_ms(0, one), 0, "channel 2 here");
            rig.silent(rig.second().silent_ms(0, other), 0, "and on the other");
            assert!(rig.first.silent_ms(1, one) >= 99 && rig.second().silent_ms(1, other) >= 99);
            // It has them all again.
            rig.runner.apply(&over(&eight.stream), all).unwrap();
            rig.run(1_000);
            let (one, other) = (rig.first.now() - 4_800, rig.second().now() - 4_800);
            for output in 0..2 {
                rig.silent(rig.first.silent_ms(output, one), 0, "all again");
            }
            rig.silent(rig.second().silent_ms(0, other), 0, "all again, there too");
            rig.runner.stop_all();
        }
    });
}
