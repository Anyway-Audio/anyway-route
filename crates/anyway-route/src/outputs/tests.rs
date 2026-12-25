// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The sound outputs with a made-up system: what is open is what is asked for, on the device it
//! is for and on no other, whatever comes and goes.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyway_route_core::core::outputs::OutputGroup;
use anyway_route_core::core::{lock, Core, Shared};
use anyway_route_core::health::AlertKind;
use anyway_route_core::patch::{MapEntry, PathEntry, Subscription};
use anyway_route_core::store::Store;

use super::*;
use crate::sink::TestSink;

fn output(id: &str, channels: u16) -> SystemOutput {
    SystemOutput {
        id: id.into(),
        name: format!("The {id}"),
        channels,
        priority: 0,
        twice: false,
    }
}

fn look(outputs: &[&str], default: &str) -> Look {
    Look {
        outputs: outputs.iter().map(|id| output(id, 2)).collect(),
        default: Some(default.into()),
    }
}

fn on(s: &Speakers) -> &str {
    s.on.as_ref().map_or("", |(id, _)| id)
}

/// Steps through `looks`, each `ms` after the one before.
fn steps(s: &mut Speakers, now: &mut u64, looks: &[(u64, &Look)]) {
    for (ms, look) in looks {
        *now += ms;
        s.step(*now, look);
    }
}

#[test]
fn the_speakers_follow_a_choice_and_not_a_device_that_is_gone() {
    let (mut s, mut now) = (Speakers::default(), 0);
    let both = look(&["laptop", "usb"], "usb");
    let chosen = look(&["laptop", "usb"], "laptop");
    let pulled = look(&["laptop"], "laptop");
    steps(&mut s, &mut now, &[(0, &both)]);
    assert_eq!(on(&s), "usb");
    // Somebody picks the laptop's: followed once it is sure that the other is still here.
    steps(&mut s, &mut now, &[(0, &chosen), (900, &chosen)]);
    assert_eq!(on(&s), "usb");
    steps(&mut s, &mut now, &[(200, &chosen)]);
    assert_eq!(on(&s), "laptop");
    steps(&mut s, &mut now, &[(0, &both), (1_100, &both)]);
    assert_eq!(on(&s), "usb");

    // Pulled out, in each order the system may tell it: they stay with it, for good.
    let first_gone = look(&["laptop"], "usb");
    for order in [
        &[(0, &pulled)][..],
        &[(0, &first_gone), (300, &pulled)],
        &[(0, &chosen), (400, &pulled)],
        // Gone for a moment only, and the system stays where it went.
        &[(0, &pulled), (300, &chosen)],
    ] {
        steps(&mut s, &mut now, order);
        steps(&mut s, &mut now, &[(1_500, order[order.len() - 1].1)]);
        assert_eq!(on(&s), "usb", "{order:?}");
        // Back, and used again.
        steps(&mut s, &mut now, &[(60_000, &both), (1_500, &both)]);
        assert_eq!(on(&s), "usb");
    }

    // While it is away somebody picks another: that is a choice.
    let three = look(&["laptop", "tv"], "laptop");
    let tv = look(&["laptop", "tv"], "tv");
    steps(&mut s, &mut now, &[(0, &three), (1_500, &three)]);
    assert_eq!(on(&s), "usb");
    steps(&mut s, &mut now, &[(0, &tv), (1_500, &tv)]);
    assert_eq!(on(&s), "tv");
    // The name is kept for when it is gone.
    assert_eq!(s.on.as_ref().unwrap().1, "The tv");
}

#[test]
fn the_speakers_are_never_the_engines_own_card() {
    let (mut s, mut now) = (Speakers::default(), 0);
    // The card is the system's default, from the start: the output ranked highest, the first of
    // two alike.
    let mut ours = look(&["hdmi", "laptop", "tv"], "our card");
    ours.outputs[1].priority = 5;
    ours.outputs[2].priority = 5;
    steps(&mut s, &mut now, &[(0, &ours), (2_000, &ours)]);
    assert_eq!(on(&s), "laptop");
    let mut chosen = ours.clone();
    chosen.default = Some("hdmi".into());
    steps(&mut s, &mut now, &[(0, &chosen), (1_100, &chosen)]);
    assert_eq!(on(&s), "hdmi");
    // Made the default later: they stay where they are.
    steps(&mut s, &mut now, &[(0, &ours), (1_100, &ours)]);
    assert_eq!(on(&s), "hdmi");
    // Nothing there at all, then something.
    let mut s = Speakers::default();
    s.step(0, &Look::default());
    assert_eq!(on(&s), "");
    s.step(50, &ours);
    assert_eq!(on(&s), "laptop");
}

/// A system that has what a test says.
#[derive(Clone, Default)]
struct Fake(Arc<(Mutex<Now>, Condvar)>);

#[derive(Default)]
struct Now {
    look: Look,
    new: bool,
    /// Those that do not answer.
    hang: Vec<String>,
    refuse: Vec<String>,
    asked: Vec<Ask>,
    /// The outputs open now, by ID, with their blocks.
    open: Vec<(String, u8)>,
}

/// An open output of the made-up system, closed when dropped.
struct Opened {
    sink: TestSink,
    is: (String, u8),
    system: Fake,
}

impl Drop for Opened {
    fn drop(&mut self) {
        let mut now = self.system.now();
        if let Some(at) = now.open.iter().position(|o| *o == self.is) {
            now.open.remove(at);
        }
    }
}

impl Sink for Opened {
    fn channels(&self) -> usize {
        self.sink.channels()
    }
    fn rate(&self) -> u32 {
        self.sink.rate()
    }
    fn add(
        &mut self,
        config: anyway_stream_audio::FeedConfig,
    ) -> Result<
        (
            anyway_stream_audio::FeedId,
            Arc<anyway_stream_audio::PlayerStats>,
        ),
        anyway_stream_audio::AddError,
    > {
        self.sink.add(config)
    }
    fn remove(&mut self, id: anyway_stream_audio::FeedId) {
        self.sink.remove(id)
    }
    fn collect(&mut self) {
        self.sink.collect()
    }
    fn failed(&self) -> Option<String> {
        let now = self.system.now();
        let here = now.look.find(&self.is.0).is_some();
        (!here).then(|| "unplugged".to_string())
    }
    fn feeds(&self) -> usize {
        self.sink.feeds()
    }
}

impl Fake {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.0 .0.lock().unwrap()
    }

    fn has(&self, look: Look) {
        let mut now = self.now();
        (now.look, now.new) = (look, true);
    }
}

impl System for Fake {
    fn look(&mut self) -> Option<Look> {
        let mut now = self.now();
        std::mem::take(&mut now.new).then(|| now.look.clone())
    }

    fn open(&self) -> Open {
        let system = self.clone();
        Arc::new(move |ask| {
            let mut now = system.now();
            now.asked.push(ask.clone());
            while now.hang.contains(&ask.id) {
                now = system.0 .1.wait(now).unwrap();
            }
            if now.refuse.contains(&ask.id) || now.look.find(&ask.id).is_none() {
                return Err("busy".to_string());
            }
            let is = (ask.id.clone(), ask.block);
            now.open.push(is.clone());
            drop(now);
            Ok(Box::new(Opened {
                sink: TestSink::new(usize::from(ask.channels), 48_000),
                is,
                system: system.clone(),
            }))
        })
    }
}

struct Rig {
    core: Shared,
    runner: Runner,
    outputs: Outputs,
    system: Fake,
    now_ms: u64,
    dir: std::path::PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.system.now().hang.clear();
        self.system.0 .1.notify_all();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
    fn new(tag: &str, look: Look, copied: bool) -> Rig {
        let name = format!("anyway-route-outputs-{}-{tag}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = Core::open(
            Store::at(dir.join("patch.toml")),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into(), "Out 2".into()],
            true,
            0,
            1_000,
        );
        let system = Fake::default();
        system.has(look);
        let opener = Box::new(|| Ok(Box::new(TestSink::new(2, 48_000)) as Box<dyn Sink>));
        Rig {
            core: Arc::new(Mutex::new(core)),
            runner: Runner::new(Ipv4Addr::LOCALHOST, opener),
            outputs: Outputs::new(Box::new(system.clone()), copied),
            system,
            now_ms: 0,
            dir,
        }
    }

    /// Passes for `ms` of the engine's time, a thread that opens or closes having the time it
    /// needs in between.
    fn run(&mut self, ms: u64) {
        let until = self.now_ms + ms;
        loop {
            self.outputs
                .pass(self.now_ms, 1_000, &self.core, &mut self.runner);
            lock(&self.core).tick(self.now_ms, 1_000);
            let began = Instant::now();
            let hangs = self.system.now().hang.len();
            while self.outputs.at_work() > hangs && began.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_micros(200));
            }
            if self.now_ms >= until {
                return;
            }
            self.now_ms = (self.now_ms + 50).min(until);
        }
    }

    /// Stream `id` is routed to these outputs.
    fn route(&mut self, id: u32, outputs: &[u16]) {
        let entry = |output: &u16| MapEntry {
            output: *output,
            channel: 1,
        };
        let map: Vec<MapEntry> = outputs.iter().map(entry).collect();
        let mut core = lock(&self.core);
        if core.patch().get(id).is_some() {
            return core.set_map(self.now_ms, 1_000, id, map).unwrap();
        }
        let sub = Subscription {
            id,
            label: String::new(),
            name: format!("Stream {id}"),
            identity: None,
            follow: None,
            enabled: true,
            last_ptp: false,
            redundant_set: 0,
            map,
            paths: vec![PathEntry {
                endpoint: id,
                sdp: None,
            }],
        };
        core.add(self.now_ms, 1_000, sub).unwrap();
    }

    /// What is open, by block.
    fn open(&self) -> BTreeMap<u8, String> {
        let now = self.system.now();
        now.open.iter().map(|(id, b)| (*b, id.clone())).collect()
    }

    fn group(&self, block: u8) -> OutputGroup {
        let all = lock(&self.core).output_groups();
        all.into_iter().find(|g| g.block == block).unwrap()
    }

    fn alert(&self, kind: AlertKind) -> Option<String> {
        let core = lock(&self.core);
        let mut all = core.health().alerts().iter();
        all.find(|a| a.kind == kind).map(|a| a.text.clone())
    }
}

fn is(all: &[(u8, &str)]) -> BTreeMap<u8, String> {
    all.iter().map(|(b, id)| (*b, id.to_string())).collect()
}

/// Opened while something is routed to it, and closed a while after nothing is. One that nothing
/// is routed to is never opened.
#[test]
fn an_output_is_open_while_something_is_routed_to_it() {
    let mut r = Rig::new("open", look(&["laptop", "usb"], "laptop"), false);
    r.run(500);
    assert!(r.open().is_empty(), "{:?}", r.open());
    r.route(1, &[1, 257]);
    r.run(100);
    assert_eq!(r.open(), is(&[(1, "laptop")]));
    assert_eq!(r.group(1).state, OutputState::Plays);
    r.route(1, &[1, 257, 770]);
    r.run(100);
    assert_eq!(r.open(), is(&[(1, "laptop"), (3, "usb")]));
    // Off and on again: it stays open; off for good, it closes.
    r.route(1, &[1, 770]);
    r.run(5_000);
    r.route(1, &[1, 257, 770]);
    r.run(9_000);
    assert_eq!(r.system.now().asked.len(), 2, "none was opened anew");
    r.route(1, &[1]);
    r.run(9_900);
    assert_eq!(r.open().len(), 2);
    r.run(300);
    assert!(r.open().is_empty());
    assert_eq!(r.group(1).state, OutputState::Ready);
}

/// Pulled out: silent, told, and nothing is opened in its place, for the Speakers no less than
/// for one routed to by name. Back, it plays; and a person can send the Speakers on.
#[test]
fn a_device_pulled_out_is_replaced_by_none() {
    let both = look(&["laptop", "usb"], "usb");
    let mut r = Rig::new("pulled", both.clone(), false);
    r.route(1, &[1]);
    r.run(100);
    // The Speakers (the USB device), and that device itself (block 3).
    r.route(1, &[257, 769]);
    r.run(2_000);
    assert_eq!(r.open(), is(&[(1, "usb"), (3, "usb")]));
    r.system.has(look(&["laptop"], "laptop"));
    r.run(100_000);
    assert!(r.open().is_empty(), "{:?}", r.open());
    let told = "silent: Speakers: The usb is not here; The usb is not here";
    assert_eq!(r.alert(AlertKind::OutputAway).as_deref(), Some(told));
    assert_eq!(r.group(1).now, "The usb");
    r.system.has(both);
    r.run(100);
    assert_eq!(r.open(), is(&[(1, "usb"), (3, "usb")]));
    assert_eq!(r.alert(AlertKind::OutputAway), None);

    r.system.has(look(&["laptop"], "laptop"));
    r.run(5_000);
    let send = |r: &Rig, id: &str| lock(&r.core).move_speakers(id.to_string());
    assert_eq!(
        r.group(1).next,
        Some(("laptop".into(), "The laptop".into()))
    );
    assert!(
        !send(&r, "tv") && !send(&r, ""),
        "only where they were told to go"
    );
    // Asked for, and the computer uses another before the engine gets to it: nowhere.
    assert!(send(&r, "laptop"));
    r.system.has(look(&["laptop", "tv"], "tv"));
    r.run(0);
    assert_eq!(r.outputs.speakers.on.as_ref().unwrap().0, "usb");
    r.system.has(look(&["laptop"], "laptop"));
    r.run(100);
    // Asked for, and their own device is back before that: they play there.
    assert!(send(&r, "laptop"));
    r.system.has(look(&["laptop", "usb"], "laptop"));
    r.run(300);
    assert_eq!(r.open(), is(&[(1, "usb"), (3, "usb")]));
    assert!(!send(&r, "laptop"), "they work: nobody moves them");
    r.system.has(look(&["laptop"], "laptop"));
    r.run(5_000);
    // Two controllers at once, and a second press: moved once.
    assert!(send(&r, "laptop") && send(&r, "laptop"));
    r.run(100);
    assert!(!send(&r, "laptop"));
    assert_eq!(r.open(), is(&[(1, "laptop")]));
    let told = "silent: The usb is not here";
    assert_eq!(r.alert(AlertKind::OutputAway).as_deref(), Some(told));
}

/// An output the system doesn't open, or takes for ever over, holds up nothing: the others open,
/// and a pass doesn't wait.
#[test]
fn an_output_that_does_not_open_holds_up_no_other() {
    let mut r = Rig::new("hang", look(&["laptop", "bt", "tv"], "laptop"), false);
    r.system.now().hang = vec!["bt".into()];
    r.system.now().refuse = vec!["tv".into()];
    r.run(0);
    let block = |r: &Rig, id: &str| {
        let core = lock(&r.core);
        let mut known = core.patch().known_outputs.iter();
        known
            .find(|k| k.id == id)
            .map(|k| (k.block, k.first()))
            .unwrap()
    };
    let (bt, tv) = (block(&r, "bt"), block(&r, "tv"));
    r.route(1, &[bt.1, tv.1]);
    r.route(2, &[257]);
    let began = Instant::now();
    r.outputs.pass(1, 1_000, &r.core, &mut r.runner);
    assert!(began.elapsed() < Duration::from_millis(100));
    r.run(1_000);
    assert_eq!(r.open(), is(&[(1, "laptop")]));
    assert_eq!(r.group(tv.0).state, OutputState::Failed("busy".into()));
    assert_eq!(r.group(bt.0).state, OutputState::Ready);
    r.run(10_000);
    let told = r.alert(AlertKind::OutputFailed).unwrap();
    assert!(
        told.contains("The bt: the system does not open it"),
        "{told}"
    );
    // Tried again, further and further apart; and it plays once it can.
    r.run(600_000);
    let tries = |r: &Rig| r.system.now().asked.iter().filter(|a| a.id == "tv").count();
    assert!((8..=16).contains(&tries(&r)), "{}", tries(&r));
    assert_eq!(
        r.system.now().asked.iter().filter(|a| a.id == "bt").count(),
        1
    );
    r.system.now().refuse.clear();
    r.system.now().hang.clear();
    r.system.0 .1.notify_all();
    r.run(61_000);
    assert_eq!(r.open().len(), 3);
    assert_eq!(r.alert(AlertKind::OutputFailed), None);
}

/// A system that never answers is asked by a few threads and no more, however often a person
/// changes their mind.
#[test]
fn the_threads_that_wait_for_the_system_are_few() {
    let ids: Vec<String> = (0..20).map(|n| format!("d{n}")).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let mut r = Rig::new("threads", look(&ids, "d0"), false);
    r.system.now().hang = ids.iter().map(|i| i.to_string()).collect();
    r.run(0);
    for round in 0..200u16 {
        r.route(1, &[513 + 256 * (round % 20)]);
        r.now_ms += 50;
        r.outputs.pass(r.now_ms, 1_000, &r.core, &mut r.runner);
        assert!(r.outputs.at_work() <= MOST_THREADS);
    }
    assert_eq!(r.outputs.at_work(), MOST_THREADS);
    // And at most eight open at once; the ninth says why.
    let mut r = Rig::new("eight", look(&ids, "d0"), false);
    r.run(0);
    let nine: Vec<u16> = (0..9).map(|n| 513 + 256 * n).collect();
    r.route(1, &nine);
    r.run(500);
    assert_eq!(r.open().len(), MOST_OPEN);
    let told = r.alert(AlertKind::OutputFailed).unwrap();
    assert!(
        told.ends_with("The d8: 8 sound outputs are open already"),
        "{told}"
    );
    r.route(1, &nine[1..]);
    r.run(12_000);
    assert_eq!(r.open().len(), MOST_OPEN);
    assert_eq!(r.alert(AlertKind::OutputFailed), None);
}

/// xorshift64*.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % n
    }
}

/// Devices come and go, a person picks the system's output, and routes change, in any order. At
/// every look: what is open is open on the very device it is shown as, nothing twice, and
/// nothing on a device that is not routed to beyond a while. The Speakers are what somebody
/// chose last, however often devices were pulled out.
#[test]
fn whatever_comes_and_goes_nothing_plays_elsewhere() {
    const ALL: [&str; 4] = ["laptop", "usb", "tv", "bt"];
    for seed in 1..=60u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut here = vec![0usize, 1];
        let mut uses = 1usize;
        let mut chosen = 1usize;
        let look = |here: &[usize], uses: usize| {
            let ids: Vec<&str> = here.iter().map(|i| ALL[*i]).collect();
            look(&ids, ALL[uses])
        };
        let mut done = Vec::new();
        let mut r = Rig::new(&format!("random-{seed}"), look(&here, uses), seed % 2 == 0);
        r.run(0);
        for step in 0..40 {
            let what = match dice.roll(5) {
                0 if here.len() > 1 => {
                    let gone = here.remove(dice.roll(here.len()));
                    if gone == uses {
                        let next = here[dice.roll(here.len())];
                        // The system may turn to another first, and then say that it is gone.
                        if dice.roll(2) == 0 {
                            let mut still = here.clone();
                            still.push(gone);
                            r.system.has(look(&still, next));
                            r.run(100 * dice.roll(5) as u64);
                        }
                        uses = next;
                    }
                    format!("{} is pulled out", ALL[gone])
                }
                1 => {
                    let away: Vec<usize> = (0..4).filter(|i| !here.contains(i)).collect();
                    if let Some(back) = away.first() {
                        here.push(*back);
                    }
                    "one is back".to_string()
                }
                2 => {
                    uses = here[dice.roll(here.len())];
                    chosen = uses;
                    format!("somebody picks {}", ALL[uses])
                }
                _ => {
                    let known = lock(&r.core).patch().known_outputs.clone();
                    let mut to = vec![1];
                    to.extend(
                        known
                            .iter()
                            .filter(|_| dice.roll(2) == 0)
                            .map(|k| k.first()),
                    );
                    r.route(1, &to);
                    format!("routed to {to:?}")
                }
            };
            // A choice of the one it uses already changes nothing the engine can see.
            let same = r.outputs.speakers.used.as_deref() == Some(ALL[uses]);
            if what.starts_with("somebody") && same {
                chosen = usize::MAX;
            }
            r.system.has(look(&here, uses));
            r.run(2_000);
            let here_now: Vec<&str> = here.iter().map(|i| ALL[*i]).collect();
            done.push(format!(
                "{what}: {here_now:?}, the system uses {}",
                ALL[uses]
            ));
            let what = &done[done.len().saturating_sub(6)..];
            let speakers = r.outputs.speakers.on.clone().unwrap().0;
            match ALL.get(chosen) {
                Some(chosen) => {
                    assert_eq!(speakers, *chosen, "seed {seed}, step {step}: {what:#?}")
                }
                None => chosen = ALL.iter().position(|i| *i == speakers).unwrap(),
            }
            let core = lock(&r.core);
            let routed = core.blocks_in_use();
            let known = &core.patch().known_outputs;
            let open = r.system.now().open.clone();
            for (id, block) in &open {
                let shown = known.iter().find(|k| k.block == *block).unwrap();
                let shown = if *block == 1 { &speakers } else { &shown.id };
                assert_eq!(id, shown, "seed {seed}, step {step}: {what:#?}: {open:?}");
                assert_eq!(open.iter().filter(|(_, b)| b == block).count(), 1);
            }
            for known in known.iter().filter(|k| routed.contains(&k.block)) {
                let id = if known.block == 1 {
                    &speakers
                } else {
                    &known.id
                };
                let is_here = here.iter().any(|i| ALL[*i] == id);
                let is_open = open.iter().any(|(_, b)| *b == known.block);
                assert_eq!(
                    is_open, is_here,
                    "seed {seed}, step {step}: {what:#?}: {id}"
                );
            }
        }
        r.route(1, &[1]);
        r.run(11_000);
        assert!(r.open().is_empty());
    }
}

/// Two devices with one ID are one group of columns that is never opened and says why; also when
/// it is the one the computer uses. The others are as ever.
#[test]
fn two_devices_with_one_id_are_shown_and_not_opened() {
    let mut r = Rig::new("twice", look(&["usb", "laptop", "usb"], "usb"), false);
    r.route(1, &[1]);
    r.run(100);
    let usb = r.group(2);
    assert_eq!(usb.name, "The usb (two with one ID)");
    assert_eq!(usb.state, OutputState::Failed(TWICE.into()));
    assert_eq!(r.group(3).name, "The laptop");
    assert_eq!(r.alert(AlertKind::OutputFailed), None, "nobody asks for it");
    r.route(1, &[257, 513, 769]);
    r.run(3_000);
    assert_eq!(r.open(), is(&[(3, "laptop")]));
    let told = r.alert(AlertKind::OutputFailed).unwrap();
    assert_eq!(told.matches(TWICE).count(), 2, "{told}");
    // One of them is pulled out: the other can be told, and plays.
    r.system.has(look(&["usb", "laptop"], "usb"));
    r.run(2_000);
    assert_eq!(r.open(), is(&[(1, "usb"), (2, "usb"), (3, "laptop")]));
    assert_eq!(r.group(2).name, "The usb");
}

/// The system answers with an error, or its library faults, as it is asked: what was there stays,
/// and it is asked again.
#[test]
fn an_error_or_a_fault_in_asking_the_system_ends_nothing() {
    let mut turn = 0;
    let every = Duration::from_millis(5);
    let (new, ends) = asked_every(every, move || {
        turn += 1;
        match turn {
            1 => Some(look(&["laptop"], "laptop")),
            2 | 3 => None,
            4 | 5 => panic!("made to fault, for this test"),
            6..=8 => Some(look(&["laptop"], "laptop")),
            _ => Some(look(&["laptop", "usb"], "usb")),
        }
    });
    let next = || {
        let began = Instant::now();
        loop {
            if let Some(look) = new.lock().unwrap().take() {
                return look;
            }
            assert!(began.elapsed() < Duration::from_secs(5), "it ended");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    assert_eq!(next(), look(&["laptop"], "laptop"));
    assert_eq!(next(), look(&["laptop", "usb"], "usb"), "nothing between");
    drop(ends);
}
