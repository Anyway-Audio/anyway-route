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
        ..SystemOutput::default()
    }
}

fn look(outputs: &[&str], default: &str) -> Look {
    Look {
        outputs: outputs.iter().map(|id| output(id, 2)).collect(),
        default: Some(default.into()),
        ..Look::default()
    }
}

fn on(s: &Speakers) -> &str {
    s.on.as_ref().map_or("", |(id, _)| id)
}

/// Steps through `looks`, each `ms` after the one before and a look of its own.
fn steps(s: &mut Speakers, now: &mut u64, looks: &[(u64, &Look)]) {
    for (ms, look) in looks {
        *now += ms;
        s.step(*now, (*now * 100 + 1, &[]), look);
        s.step(*now, (*now * 100 + 2, &[]), look);
    }
}

/// Speakers that are on the output `look` says the computer uses.
fn speakers(look: &Look) -> (Speakers, u64) {
    let (mut s, mut now) = (Speakers::default(), 0);
    steps(&mut s, &mut now, &[(0, look), (1_000, look)]);
    (s, now)
}

#[test]
fn the_speakers_follow_a_choice_and_not_a_device_that_is_gone() {
    let both = look(&["laptop", "usb"], "usb");
    let (mut s, mut now) = speakers(&both);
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

    // While it is away the computer uses one after the other, and what brought that about can't
    // be told: a person, a television that was plugged in, the engine's own card. Silent.
    let away = [
        look(&["laptop", "tv"], "tv"),
        look(&["laptop", "tv"], "laptop"),
        look(&["tv"], "tv"),
        Look::default(),
        look(&["tv"], "our card"),
        look(&["tv"], "tv"),
    ];
    for look in &away {
        steps(&mut s, &mut now, &[(60_000, look), (1_500, look)]);
        assert_eq!(on(&s), "usb");
    }
    // The name is kept for when it is gone.
    assert_eq!(s.on.as_ref().unwrap().1, "The usb");
    // A press ends it, and so does its return; what the computer uses then is no news.
    let three = look(&["laptop", "usb", "tv"], "tv");
    steps(&mut s, &mut now, &[(60_000, &three), (9_000, &three)]);
    assert_eq!(on(&s), "usb");
    let picked = look(&["laptop", "usb", "tv"], "laptop");
    steps(&mut s, &mut now, &[(0, &picked), (1_500, &picked)]);
    assert_eq!(on(&s), "laptop", "somebody picks another, and it is here");
    steps(&mut s, &mut now, &[(0, &away[0])]);
    s.go(&away[0], &away[0].outputs[0]);
    steps(&mut s, &mut now, &[(0, &away[0]), (9_000, &away[0])]);
    assert_eq!(on(&s), "laptop");
}

/// Gone and back between two looks, or its sound broke off: that the computer uses another just
/// then is no choice.
#[test]
fn a_device_that_blinks_keeps_the_speakers() {
    let both = look(&["laptop", "usb"], "usb");
    let turned = look(&["laptop", "usb"], "laptop");
    let went = ["usb".to_string()];
    for told in [true, false] {
        let (mut s, mut now) = speakers(&both);
        now += 100;
        match told {
            true => s.step(now, (now * 100, &went), &turned),
            false => s.doubt(now),
        }
        steps(
            &mut s,
            &mut now,
            &[(300, &turned), (3_000, &turned), (9_000, &turned)],
        );
        assert_eq!(on(&s), "usb");
        steps(&mut s, &mut now, &[(0, &both), (2_000, &both)]);
        steps(&mut s, &mut now, &[(0, &turned), (2_000, &turned)]);
        assert_eq!(on(&s), "laptop", "a choice later is one");
    }
}

/// Windows is asked every 2 s, and a look may have the list from just before a device went and
/// the default from just after: it stands for longer than a choice takes to settle.
#[test]
fn a_look_of_two_moments_is_no_choice() {
    let both = look(&["laptop", "usb"], "usb");
    let torn = look(&["laptop", "usb"], "laptop");
    let after = look(&["laptop"], "laptop");
    let (mut s, mut now) = speakers(&both);
    let looks = 1_000_000;
    for _ in 0..30 {
        now += 100;
        s.step(now, (looks, &[]), &torn);
        assert_eq!(on(&s), "usb");
    }
    for _ in 0..30 {
        now += 100;
        s.step(now, (looks + 1, &[]), &after);
    }
    assert_eq!(on(&s), "usb");
}

/// At a start of the computer they wait until it is sure what the computer uses. The engine
/// alone started again: they are what they were, away or not.
#[test]
fn after_a_start_the_speakers_are_what_they_were_or_what_the_computer_uses() {
    let were = SpeakersWere {
        on: Some(("usb".into(), "The usb".into())),
        used: Some("usb".into()),
        boot: Some("one".into()),
        ..SpeakersWere::default()
    };
    let laptop = look(&["laptop"], "laptop");
    let both = look(&["laptop", "usb"], "laptop");
    let ours = look(&["laptop"], "our card");
    let ours_both = look(&["laptop", "usb"], "our card");
    let after = |boot: Option<&str>, look: &Look| {
        let (mut s, mut now) = (Speakers::resume(&were, boot), 0);
        steps(&mut s, &mut now, &[(0, look)]);
        let first = on(&s).to_string();
        steps(&mut s, &mut now, &[(5_000, look), (1_500, look)]);
        (first, on(&s).to_string())
    };
    let is = |a: &str, b: &str| (a.to_string(), b.to_string());
    for same in [Some("one"), None] {
        assert_eq!(after(same, &laptop), is("usb", "usb"));
        assert_eq!(after(same, &ours), is("usb", "usb"));
        assert_eq!(after(same, &ours_both), is("usb", "usb"));
        assert_eq!(after(same, &both), is("usb", "laptop"), "picked meanwhile");
    }
    let other = Some("two");
    assert_eq!(after(other, &laptop), is("", "laptop"));
    assert_eq!(after(other, &both), is("", "laptop"));
    assert_eq!(after(other, &ours_both), is("", "usb"));
    assert_eq!(after(other, &ours), is("", ""), "never the first listed");
}

#[test]
fn the_speakers_are_never_the_engines_own_card() {
    // The card is the system's default from the start: none is taken in its place, and a press
    // is offered the one ranked highest, the first of two alike.
    let mut ours = look(&["hdmi", "laptop", "tv"], "our card");
    ours.outputs[1].priority = 5;
    ours.outputs[2].priority = 5;
    let (mut s, mut now) = speakers(&ours);
    steps(&mut s, &mut now, &[(90_000, &ours)]);
    assert_eq!(on(&s), "");
    assert_eq!(ours.next().unwrap().id, "laptop");
    let mut chosen = ours.clone();
    chosen.default = Some("hdmi".into());
    steps(&mut s, &mut now, &[(0, &chosen), (1_100, &chosen)]);
    assert_eq!(on(&s), "hdmi");
    // Made the default later: they stay where they are.
    steps(&mut s, &mut now, &[(0, &ours), (1_100, &ours)]);
    assert_eq!(on(&s), "hdmi");
}

/// A system that has what a test says.
#[derive(Clone, Default)]
struct Fake(Arc<(Mutex<Now>, Condvar)>);

#[derive(Default)]
struct Now {
    look: Look,
    told: Looked,
    /// Those that do not answer.
    hang: Vec<String>,
    refuse: Vec<String>,
    asked: Vec<Ask>,
    /// The outputs open now, by ID, with their blocks.
    open: Vec<(String, u8)>,
    /// How often the sound of all that is open broke off.
    broken: u32,
}

/// An open output of the made-up system, closed when dropped.
struct Opened {
    sink: TestSink,
    is: (String, u8),
    broken: u32,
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
    fn remove_unheard(&mut self, id: anyway_stream_audio::FeedId) -> bool {
        self.sink.remove_unheard(id)
    }
    fn collect(&mut self) {
        self.sink.collect()
    }
    fn failed(&self) -> Option<String> {
        let now = self.system.now();
        let here = now.look.find(&self.is.0).is_some();
        (!here || now.broken != self.broken).then(|| "unplugged".to_string())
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
        let before = std::mem::replace(&mut now.look, look.clone());
        now.told.take_in(&before, look);
    }
}

impl System for Fake {
    fn look(&mut self) -> Looked {
        let mut now = self.now();
        now.told.count += 1;
        now.told.take()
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
            let broken = now.broken;
            drop(now);
            Ok(Box::new(Opened {
                sink: TestSink::new(usize::from(ask.channels), 48_000),
                is,
                broken,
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
    /// With the output the computer uses known for sure, where it uses one.
    fn new(tag: &str, look: Look, copied: bool) -> Rig {
        let mut rig = Rig::just_started(tag, look, copied);
        rig.run(1_050);
        rig
    }

    /// The engine starts again, the computer too if `boot` is another.
    fn restart(&mut self, boot: &str) {
        self.outputs.stop(&mut self.runner);
        let store = Store::at(self.dir.join("patch.toml"));
        let outputs = vec!["Out 1".into(), "Out 2".into()];
        let core = Core::open(store, None, "x", None, outputs, true, 0, 1_000);
        self.core = Arc::new(Mutex::new(core));
        let opener = Box::new(|| Ok(Box::new(TestSink::new(2, 48_000)) as Box<dyn Sink>));
        self.runner = Runner::new(Ipv4Addr::LOCALHOST, opener);
        let look = self.system.now().look.clone();
        self.system.0 .0.lock().unwrap().told = Looked::default();
        self.system.has(look);
        self.outputs = Outputs::new(Box::new(self.system.clone()), false);
        self.outputs.boot = Some(boot.into());
        self.now_ms = 0;
    }

    fn just_started(tag: &str, look: Look, copied: bool) -> Rig {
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
        let mut outputs = Outputs::new(Box::new(system.clone()), copied);
        outputs.boot = Some("first".into());
        Rig {
            core: Arc::new(Mutex::new(core)),
            runner: Runner::new(Ipv4Addr::LOCALHOST, opener),
            outputs,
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
            delay_us: None,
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

/// A stream that a program moved is told in the history, once a move.
#[test]
fn a_move_taken_back_is_said() {
    let mut r = Rig::new("moved", look(&["laptop"], "laptop"), false);
    r.run(500);
    r.system.now().told.moved = true;
    r.run(500);
    let core = lock(&r.core);
    let said = core.history().since(0);
    assert_eq!(said.iter().filter(|e| e.line == MOVED).count(), 1);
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

/// An output that is gone for a moment, too short for a look to find it away, again and again:
/// its stream breaks off each time, and it is silent for the first wait each time, not for twice the
/// last one. That it was away may be told before its stream breaks off, or after. One that breaks
/// off and was never away is asked further and further apart.
#[test]
fn an_output_that_blinks_again_and_again_is_opened_as_soon_each_time() {
    let away = |r: &Rig| r.system.now().told.went.push("laptop".into());
    let silent_ms = |r: &mut Rig| {
        let began = r.now_ms;
        while r.open().is_empty() {
            assert!(r.now_ms - began < 100_000, "silent for good");
            r.run(50);
        }
        r.now_ms - began
    };
    for told_first in [true, false] {
        let mut r = Rig::new("blinks", look(&["laptop"], "laptop"), false);
        r.route(1, &[257]);
        r.run(2_000);
        for blink in 1..=8 {
            if told_first {
                away(&r);
                r.run(50);
            }
            r.system.now().broken += 1;
            r.run(50);
            if !told_first {
                away(&r);
            }
            let ms = silent_ms(&mut r);
            assert!(ms <= 5_100, "blink {blink}, {told_first}: {ms} ms");
            r.run(2_000);
        }
    }
    let mut r = Rig::new("breaks", look(&["laptop"], "laptop"), false);
    r.route(1, &[257]);
    r.run(2_000);
    let mut waits = Vec::new();
    for _ in 0..6 {
        r.system.now().broken += 1;
        r.run(50);
        waits.push(silent_ms(&mut r).div_ceil(5_000) * 5);
        r.run(2_000);
    }
    assert_eq!(waits, [5, 10, 20, 40, 60, 60], "in seconds");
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

/// Devices come and go, a person picks the system's output or sends the Speakers on, the engine
/// and the computer start again, and routes change, in any order. At every look: what is open is
/// open on the very device it is shown as, nothing twice, and nothing on a device that is not
/// routed to beyond a while. The Speakers are what somebody chose last, however often devices
/// were pulled out and whatever the system turned to.
#[test]
fn whatever_comes_and_goes_nothing_plays_elsewhere() {
    const ALL: [&str; 4] = ["laptop", "usb", "tv", "bt"];
    for seed in 1..=60u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut here = vec![0usize, 1];
        // What the system uses, and what the Speakers are to be.
        let (mut uses, mut is) = (1usize, 1usize);
        let look = |here: &[usize], uses: usize| {
            let ids: Vec<&str> = here.iter().map(|i| ALL[*i]).collect();
            look(&ids, ALL[uses])
        };
        let mut done = Vec::new();
        let mut r = Rig::new(&format!("random-{seed}"), look(&here, uses), seed % 2 == 0);
        let mut boots = 0;
        for step in 0..40 {
            let mut started = false;
            let what = match dice.roll(8) {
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
                        // Its own is not here: that the system turns to it changes nothing.
                        if !here.contains(&is) && dice.roll(2) == 0 {
                            uses = *back;
                        }
                    }
                    "one is back".to_string()
                }
                2 => {
                    let to = here[dice.roll(here.len())];
                    if here.contains(&is) && to != uses {
                        is = to;
                    }
                    uses = to;
                    format!("somebody picks {}", ALL[uses])
                }
                3 => {
                    let sent = lock(&r.core).move_speakers(ALL[uses].to_string());
                    let known = lock(&r.core).output_groups().iter().any(|g| g.block == 1);
                    assert_eq!(sent, known && !here.contains(&is), "seed {seed}: {done:#?}");
                    if sent {
                        is = uses;
                    }
                    "a press".to_string()
                }
                4 => {
                    r.restart(&format!("boot {boots}"));
                    r.run(0);
                    started = true;
                    "the engine starts again".to_string()
                }
                5 => {
                    boots += 1;
                    r.restart(&format!("boot {boots}"));
                    (is, started) = (uses, true);
                    "the computer starts again".to_string()
                }
                _ => {
                    let known = lock(&r.core).patch().known_outputs.clone();
                    let mut to = vec![1];
                    let some = known.iter().filter(|_| dice.roll(2) == 0);
                    to.extend(some.map(|k| k.first()));
                    r.route(1, &to);
                    format!("routed to {to:?}")
                }
            };
            // The first start of all is of no known boot.
            if boots == 0 && started {
                boots = 1;
                r.restart("boot 1");
                is = uses;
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
            assert_eq!(speakers, ALL[is], "seed {seed}, step {step}: {what:#?}");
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
        if lock(&r.core).patch().get(1).is_some() {
            r.route(1, &[1]);
            r.run(11_000);
        }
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
            if let Some(look) = new.lock().unwrap().new.take() {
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

/// At a start the system may not know yet which output it uses: nothing plays until it does.
#[test]
fn nothing_plays_before_the_computers_output_is_known() {
    let unknown = look(&["pa", "laptop"], "unknown yet");
    let mut r = Rig::just_started("late", unknown, true);
    r.run(0);
    r.route(1, &[257]);
    r.run(2_500);
    assert_eq!(r.open(), is(&[]));
    assert_eq!(r.alert(AlertKind::OutputAway), None, "it may come yet");
    r.run(1_000);
    let told = "silent: Speakers: no output chosen";
    assert_eq!(r.alert(AlertKind::OutputAway).as_deref(), Some(told));
    let next = Some(("pa".to_string(), "The pa".to_string()));
    assert_eq!(r.group(1).next, next, "a press names one");
    // The system says one, and another at once: only what stands.
    r.system.has(look(&["pa", "laptop"], "pa"));
    r.run(500);
    r.system.has(look(&["pa", "laptop"], "laptop"));
    r.run(900);
    assert_eq!(r.open(), is(&[]));
    r.run(300);
    assert_eq!(r.open(), is(&[(1, "laptop")]));
    assert_eq!(r.alert(AlertKind::OutputAway), None);
    let asked = r.system.now().asked.len();
    assert_eq!(asked, 1, "never the first");

    // The engine's own card is the default for good: a person says where to.
    let mut r = Rig::new("card-default", look(&["pa"], "our card"), false);
    r.route(1, &[257]);
    r.run(9_000);
    assert_eq!(r.open(), is(&[]));
    assert!(lock(&r.core).move_speakers("pa".into()));
    r.run(100);
    assert_eq!(r.open(), is(&[(1, "pa")]));
}

/// The engine alone starts again while the Speakers' device is out: silent, as before it did.
/// The computer starts again: what it uses.
#[test]
fn a_start_of_the_engine_ends_no_silence() {
    let mut r = Rig::new("restart", look(&["laptop", "usb"], "usb"), false);
    r.route(1, &[257]);
    r.run(100);
    assert_eq!(r.open(), is(&[(1, "usb")]));
    r.system.has(look(&["laptop"], "laptop"));
    r.run(2_000);
    r.restart("first");
    r.run(20_000);
    assert_eq!(r.open(), is(&[]));
    let told = "silent: Speakers: The usb is not here";
    assert_eq!(r.alert(AlertKind::OutputAway).as_deref(), Some(told));
    // Nothing there at all is said too.
    r.system.has(Look::default());
    r.restart("first");
    r.run(20_000);
    assert_eq!(r.alert(AlertKind::OutputAway).as_deref(), Some(told));
    r.system.has(look(&["laptop", "usb"], "laptop"));
    r.run(100);
    assert_eq!(r.open(), is(&[(1, "usb")]));
    r.restart("second");
    r.run(1_200);
    assert_eq!(r.open(), is(&[(1, "laptop")]));
}

/// An output that is no longer there and another of its name: the spare plays, and nothing moves
/// back by itself.
#[test]
fn a_spare_plays_on_the_routes_of_the_one_it_replaces() {
    let twins = |ids: &[&str]| Look {
        outputs: ids
            .iter()
            .map(|id| SystemOutput {
                name: "Scarlett".into(),
                ..output(id, 2)
            })
            .collect(),
        ..Look::default()
    };
    let mut r = Rig::new("spare", twins(&["a"]), false);
    r.route(1, &[513]);
    r.run(200);
    assert_eq!(r.open(), is(&[(2, "a")]));
    r.system.has(twins(&[]));
    r.run(1_000);
    r.system.has(twins(&["b"]));
    r.run(3_000);
    assert_eq!(r.open(), is(&[]), "the first may be back in a moment");
    r.run(1_500);
    assert_eq!(r.open(), is(&[(2, "b")]));
    let told = "a spare plays: Scarlett";
    assert_eq!(r.alert(AlertKind::SparePlays).as_deref(), Some(told));
    r.system.has(twins(&["a", "b"]));
    r.run(9_000);
    assert_eq!(r.open(), is(&[(2, "b")]));
    // Pulled out: the first is there with columns of its own, and nothing plays by itself.
    r.system.has(twins(&["a"]));
    r.run(20_000);
    assert_eq!(r.open(), is(&[]));
    // Both there and known, one pulled out: the other is no spare.
    let mut r = Rig::new("twins", twins(&["a", "b"]), false);
    r.route(1, &[513]);
    r.run(200);
    r.system.has(twins(&["b"]));
    r.run(60_000);
    assert_eq!(r.open(), is(&[]));
}

/// Back with fewer channels: what is routed to the rest is silent and said, for the Speakers by
/// what their device has.
#[test]
fn fewer_channels_are_said() {
    let l = |n| Look {
        outputs: vec![output("usb", n)],
        default: Some("usb".into()),
        ..Look::default()
    };
    let mut r = Rig::new("fewer", l(8), false);
    r.route(1, &[258, 519]);
    r.run(300);
    r.system.has(l(2));
    r.run(5_000);
    let told = "silent: The usb has only 2 outputs now";
    assert_eq!(r.alert(AlertKind::OutputAway).as_deref(), Some(told));
    r.system.has(l(1));
    r.run(5_000);
    let told = "silent: Speakers: The usb has only 1 output now; The usb has only 1 output now";
    assert_eq!(r.alert(AlertKind::OutputAway).as_deref(), Some(told));
    r.system.has(l(8));
    r.run(5_000);
    assert_eq!(r.alert(AlertKind::OutputAway), None);
}

/// An output whose ID is no text for the patch file is opened by the system's own ID of it.
#[test]
fn an_output_with_an_odd_id_plays() {
    let id = "x\ty".repeat(100);
    let mut r = Rig::new("odd", look(&[&id], &id), false);
    r.route(1, &[257, 513]);
    r.run(300);
    assert_eq!(r.open(), is(&[(1, &id), (2, &id)]));
}

/// The engine starts before anybody has logged in, and finds no output: that is said, and the
/// routes on App are made on the Speakers once there is one, however late, after another start too.
#[test]
fn routes_on_app_wait_for_the_first_output() {
    let mut r = Rig::just_started("login", Look::default(), true);
    r.route(1, &[1]);
    r.run(9_000);
    let said = |r: &Rig| {
        let all = lock(&r.core).history().since(0);
        let said = all
            .iter()
            .filter(|e| e.line.contains("no sound output yet"));
        said.count()
    };
    assert_eq!((said(&r), r.alert(AlertKind::OutputAway)), (0, None));
    r.run(600_000);
    let told = "silent: Speakers: no sound output here yet";
    assert_eq!(said(&r), 1);
    assert_eq!(r.alert(AlertKind::OutputAway).as_deref(), Some(told));
    r.restart("second");
    r.outputs.copied = true;
    r.run(20_000);
    assert_eq!(r.alert(AlertKind::OutputAway).as_deref(), Some(told));
    // Nothing on App: nothing to say.
    lock(&r.core)
        .set_enabled(r.now_ms, 1_000, 1, false)
        .unwrap();
    r.run(1_000);
    assert_eq!(r.alert(AlertKind::OutputAway), None);
    lock(&r.core).set_enabled(r.now_ms, 1_000, 1, true).unwrap();
    r.system.has(look(&["laptop"], "laptop"));
    r.run(2_000);
    assert_eq!(r.open(), is(&[(1, "laptop")]), "heard as before");
    assert_eq!(r.alert(AlertKind::OutputAway), None);
}

/// One card of two profiles: the output of the other one takes the place of the first.
fn profile(card: Option<&str>, part: &str, unplugged: &[&str]) -> Look {
    let number = |part: &str| match part {
        "hdmi" => 0,
        _ => 1,
    };
    let id = format!("pci.{part}");
    let mut look = look(&[&id, "usb"], &id);
    look.outputs[0].card = card.map(str::to_string);
    look.outputs[0].part = Some(number(part));
    look.cards = card
        .map(|id| SystemCard {
            id: id.into(),
            unplugged: unplugged.iter().map(|p| number(p)).collect(),
        })
        .into_iter()
        .collect();
    look
}

/// Another profile of the same card, picked in the sound settings, is a person's choice. Not where
/// the card went, if only for a moment, nor where the plug was pulled out of the card; nor where
/// the computer goes on with another card.
#[test]
fn another_profile_of_the_card_is_followed_and_a_card_that_went_is_not() {
    let on = |tag: &str, looks: &[(Look, u64)]| {
        let mut r = Rig::new(tag, profile(Some("7"), "hdmi", &[]), false);
        r.route(1, &[257]);
        r.run(200);
        assert_eq!(r.open(), is(&[(1, "pci.hdmi")]));
        for (look, ms) in looks {
            r.system.has(look.clone());
            r.run(*ms);
        }
        r
    };
    let analog = |card, unplugged: &[&str]| profile(card, "analog", unplugged);
    let between = Look {
        cards: analog(Some("7"), &[]).cards,
        ..look(&["usb"], "usb")
    };
    let r = on(
        "profile",
        &[(between.clone(), 300), (analog(Some("7"), &[]), 900)],
    );
    assert_eq!(r.open(), is(&[]), "not sure yet");
    let r = on(
        "profile",
        &[(between.clone(), 300), (analog(Some("7"), &[]), 1_200)],
    );
    assert_eq!(r.open(), is(&[(1, "pci.analog")]));
    assert_eq!(r.alert(AlertKind::OutputAway), None);
    let gone = look(&["usb"], "usb");
    for (what, looks) in [
        ("the plug", vec![(analog(Some("7"), &["hdmi"]), 20_000)]),
        ("another card", vec![(between.clone(), 20_000)]),
        (
            "replugged",
            vec![(gone, 300), (analog(Some("8"), &[]), 20_000)],
        ),
        ("not told", vec![(analog(None, &[]), 20_000)]),
        // The card goes a moment after its output did.
        (
            "late",
            vec![(between, 500), (look(&["usb"], "usb"), 20_000)],
        ),
    ] {
        let r = on("no-profile", &looks);
        assert_eq!(r.open(), is(&[]), "{what}");
    }
}

/// The HDMI output stays listed as its cable is pulled out, and the system turns to another: silent,
/// until it is plugged in again or a person says so. Where it is not known whether anything is
/// plugged in, or the system stays with it, nothing is made of it.
#[test]
fn an_output_that_stays_listed_unplugged_is_no_choice() {
    let system = |plugged: Option<bool>, default: &str| {
        let mut look = look(&["hdmi", "laptop", "usb"], default);
        // The laptop's own is of another card, or of the same.
        for (n, output) in look.outputs.iter_mut().enumerate().take(2) {
            (output.card, output.part) = (Some("7".into()), plugged.map(|_| n as u32));
        }
        look.cards = vec![SystemCard {
            id: "7".into(),
            unplugged: match plugged {
                Some(false) => vec![0],
                _ => Vec::new(),
            },
        }];
        look
    };
    let on = |tag: &str, looks: &[(Look, u64)]| {
        let mut r = Rig::new(tag, system(Some(true), "hdmi"), false);
        r.route(1, &[257]);
        r.run(200);
        assert_eq!(r.open(), is(&[(1, "hdmi")]));
        for (look, ms) in looks {
            r.system.has(look.clone());
            r.run(*ms);
            assert!(r.open().get(&1).is_none_or(|o| o == "hdmi"));
        }
        r
    };
    let told = "silent: Speakers: The hdmi is not here";
    let (yes, no) = (Some(true), Some(false));
    for (what, looks) in [
        ("at once", vec![(system(no, "laptop"), 9_000)]),
        (
            "first the plug",
            vec![(system(no, "hdmi"), 9_000), (system(no, "laptop"), 9_000)],
        ),
        (
            "first the default",
            vec![(system(yes, "laptop"), 500), (system(no, "laptop"), 9_000)],
        ),
        (
            "another card",
            vec![(system(no, "usb"), 9_000), (system(no, "laptop"), 9_000)],
        ),
    ] {
        let mut r = on("unplugged", &looks);
        assert_eq!(r.open(), is(&[]), "{what}");
        assert_eq!(
            r.alert(AlertKind::OutputAway).as_deref(),
            Some(told),
            "{what}"
        );
        // The engine starts again meanwhile: as before.
        r.restart("first");
        r.run(9_000);
        assert_eq!(r.open(), is(&[]), "{what}");
        assert_eq!(r.alert(AlertKind::OutputAway).as_deref(), Some(told));
        // Plugged in again: there, and what the system uses is no news.
        r.system.has(system(yes, "laptop"));
        r.run(9_000);
        assert_eq!(r.open(), is(&[(1, "hdmi")]), "{what}");
        assert_eq!(r.alert(AlertKind::OutputAway), None);
        r.system.has(system(yes, "usb"));
        r.run(2_000);
        assert_eq!(r.open(), is(&[(1, "usb")]), "a choice later is one");
    }
    let r = on("unplugged-press", &[(system(no, "laptop"), 9_000)]);
    let mut r = r;
    assert!(lock(&r.core).move_speakers("laptop".into()));
    r.run(9_000);
    assert_eq!(r.open(), is(&[(1, "laptop")]));
    // Unplugged, and the system stays: nothing changes.
    let r = on("unplugged-stays", &[(system(no, "hdmi"), 9_000)]);
    assert_eq!(r.open(), is(&[(1, "hdmi")]));
    // Not known: a choice, as ever.
    let mut r = on("unplugged-unknown", &[]);
    r.system.has(system(None, "laptop"));
    r.run(2_000);
    assert_eq!(r.open(), is(&[(1, "laptop")]));
}

/// The computer uses another output than when the engine stopped: nothing plays until that is
/// sure, neither the one from before nor another.
#[test]
fn a_choice_made_while_the_engine_was_stopped_is_played_alone() {
    let mut r = Rig::new("stopped", look(&["laptop", "usb"], "usb"), false);
    r.route(1, &[257]);
    r.run(200);
    r.restart("first");
    r.run(100);
    assert_eq!(r.open(), is(&[(1, "usb")]), "as it was: at once");
    r.system.has(look(&["laptop", "usb"], "laptop"));
    r.restart("first");
    r.system.now().asked.clear();
    r.run(900);
    assert_eq!(r.open(), is(&[]));
    r.run(400);
    assert_eq!(r.open(), is(&[(1, "laptop")]));
    let asked: Vec<String> = r.system.now().asked.iter().map(|a| a.id.clone()).collect();
    assert_eq!(asked, ["laptop"]);
}

/// Whatever the system does, and starts of the engine between: the Speakers are never on another
/// output than the last one they were on while that went away.
#[test]
fn no_storm_moves_the_speakers_off_a_device_that_went() {
    for seed in 1..=60u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let names = ["usb", "laptop", "tv", "hdmi"];
        let at = |id: &str| names.iter().position(|n| *n == id).unwrap();
        let (mut here, mut default) = ([true; 4], 0usize);
        let all = |here: &[bool; 4], default: usize| {
            let ids: Vec<&str> = (0..4).filter(|i| here[*i]).map(|i| names[i]).collect();
            look(&ids, names.get(default).unwrap_or(&"our card"))
        };
        let mut r = Rig::new(&format!("storm-{seed}"), all(&here, 0), false);
        r.route(1, &[257]);
        r.route(2, &[513]);
        r.run(100);
        let mut on = "usb".to_string();
        for step in 0..60 {
            let mut went = !here[at(&on)];
            match dice.roll(6) {
                0..=2 => {
                    let i = dice.roll(4);
                    here[i] = !here[i];
                    if !here[default.min(3)] || dice.roll(3) == 0 {
                        default = dice.roll(5);
                    }
                    went |= !here[at(&on)];
                }
                3 | 4 => default = dice.roll(5),
                _ => r.restart("first"),
            }
            r.system.has(all(&here, default));
            r.run([50, 400, 1_200, 6_000][dice.roll(4)]);
            if let Some(now) = r.open().get(&1) {
                assert!(*now == on || !went, "seed {seed}, step {step}: {on}, {now}");
                assert!(here[at(now)]);
                on.clone_from(now);
            }
        }
        here = [true; 4];
        r.system.has(all(&here, at(&on)));
        r.run(20_000);
        assert_eq!(r.open().get(&1), Some(&on), "seed {seed}");
    }
}

/// What is remembered of the Speakers is older than the patch, cut off, or gone, or the patch is:
/// every route stays, and they are found again.
#[test]
fn files_that_disagree_lose_nothing() {
    let mut r = Rig::new("disagree", look(&["laptop", "usb"], "usb"), false);
    r.route(1, &[257]);
    r.run(200);
    let file = r.dir.join("speakers.toml");
    let old = std::fs::read_to_string(&file).unwrap();
    r.system.has(look(&["laptop", "usb"], "laptop"));
    r.run(3_000);
    let gone = "on = [\"gone\", \"Gone\"]\nboot = \"first\"\n";
    for (text, plays) in [
        (old.as_str(), Some("laptop")),
        ("", Some("laptop")),
        ("on = [", Some("laptop")),
        (gone, None),
        ("app_heard = false\n", Some("laptop")),
    ] {
        std::fs::write(&file, text).unwrap();
        r.restart("first");
        r.run(8_000);
        assert_eq!(r.open().get(&1).map(String::as_str), plays, "{text:?}");
        let away = r.alert(AlertKind::OutputAway);
        assert_eq!(away.is_some(), plays.is_none(), "{text:?}: {away:?}");
        assert_eq!(lock(&r.core).patch().subscriptions.len(), 1);
    }
}

/// More outputs than are kept come and go: a pass stays short, those routed to keep their
/// numbers, and the patch file is not written for the others.
#[test]
fn many_outputs_that_come_and_go_are_not_written_each_time() {
    let ids: Vec<String> = (0..64).map(|i| format!("dev{i}")).collect();
    let some = |on: &dyn Fn(usize) -> bool| {
        let all: Vec<&str> = (0..64)
            .filter(|i| on(*i))
            .map(|i| ids[i].as_str())
            .collect();
        look(&all, "dev0")
    };
    let mut r = Rig::new("many", some(&|i| i < 32), false);
    let first = lock(&r.core).patch().known_outputs[1].clone();
    r.route(1, &[first.first()]);
    r.run(100);
    let file = r.dir.join("patch.toml");
    let (mut last, mut writes) = (std::fs::read(&file).unwrap(), 0);
    for n in 0..200usize {
        r.system.has(some(&|i| i == 0 || (i + n * 32) % 64 < 32));
        r.run(0);
        r.now_ms += 100;
        let now = std::fs::read(&file).unwrap();
        writes += usize::from(now != last);
        last = now;
    }
    assert!(writes <= 1, "written {writes} times");
    let known = lock(&r.core).patch().known_outputs.clone();
    assert!(known.contains(&first));
    r.restart("first");
    r.run(100);
    assert_eq!(r.open(), is(&[(first.block, "dev0")]));
}
