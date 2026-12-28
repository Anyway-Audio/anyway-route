// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What is heard while an NMOS controller (IS-05) works on a stream that plays: the audio an
//! engine renders is captured, and each millisecond of it looked at.
//!
//! - The same activation again, on a Receiver and on a Sender, between two engines on loopback:
//!   the tone breaks and comes back, and how long it was away is printed.
//! - A Receiver's two legs, over two networks (`scripts/test-two-networks.sh`, Linux): a stream
//!   sent twice, from another network namespace over two pairs of virtual interfaces, each
//!   taken down in turn for 5 s. Nothing may be heard. Then on one leg alone, where the same
//!   cut must be heard: so the check would have found it.
//! - A cable out for a moment, on a switch that forgets who wanted what
//!   (`scripts/test-short-break.sh`, Linux): how soon the stream is heard again.

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyway_route::core::core::{lock, Core, NewPatch, NewSend, Shared};
use anyway_route::core::nmos::connection::{snapshot, sync, CoreFace, Served};
use anyway_route::core::nmos::model::api::{Api, Cors, Request};
use anyway_route::core::nmos::model::TaiTime;
use anyway_route::core::nmos::{NodeInterface, NodeSettings};
use anyway_route::core::resolve::Fine;
use anyway_route::core::send_state::{SendClock, SendFine, SendRules};
use anyway_route::core::store::Store;
use anyway_route::discover::{self, SapOnly};
use anyway_route::engine::{Clock, Engine, EngineOptions};
use anyway_route::runner::Runner;
use anyway_route::send_runner::SessionSends;
use anyway_route::sink::{Sink, TestSink};
use anyway_route::source::{SoundSource, ToneSource};
use anyway_stream::browse::Lookup;
use anyway_stream::clock::ClockModel;
use anyway_stream::net;
use anyway_stream::send_session::{SecondaryLeg, SendConfig, SendSession, Tone};

const RATE: u32 = 48_000;
/// 10 ms.
const BLOCK: usize = 480;
const OUTPUTS: usize = 2;
/// 1 ms: one period of the tone.
const MS: usize = 48;
const DEADLINE: Duration = Duration::from_secs(20);
/// Sends on any link, timed by the engine's own clock.
const ANY_LINK: SendRules = SendRules {
    allow_wifi: true,
    clock: SendClock::Own,
};

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let name = format!("anyway-route-nmos-{}-{tag}", std::process::id());
        let d = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An engine with a tone on its inputs, a sink the test renders, and its NMOS Connection API.
struct Node {
    core: Shared,
    engine: Option<Engine>,
    api: Arc<Mutex<Api>>,
    settings: NodeSettings,
    clock: Clock,
    sink: TestSink,
    _dir: Dir,
}

impl Node {
    fn new(tag: &str, interface: Ipv4Addr, second: Option<Ipv4Addr>, send: Option<&str>) -> Node {
        let dir = Dir::new(tag);
        let names = |kind: &str| (1..=OUTPUTS).map(|n| format!("{kind} {n}")).collect();
        let mut core = Core::open_with(
            Store::at(dir.0.join("patch.toml")),
            None,
            NewPatch {
                card: None,
                name: format!("Engine {tag}"),
                device: None,
                outputs: names("Out"),
                input_device: None,
                inputs: names("In"),
                send_name: String::new(),
            },
            ANY_LINK,
            true,
            0,
            unix_ms(),
        );
        if let Some(name) = send {
            let new = NewSend {
                name: name.into(),
                sources: vec![1, 2],
                enabled: true,
            };
            core.add_send(0, unix_ms(), new).unwrap();
        }
        let core: Shared = Arc::new(Mutex::new(core));
        let sink = TestSink::new(OUTPUTS, RATE);
        let mut runner = Runner::new(interface, {
            let sink = sink.clone();
            Box::new(move || Ok(Box::new(sink.clone()) as Box<dyn Sink>))
        });
        runner.set_second_interface(second);
        let tone = ToneSource::new(OUTPUTS);
        let sends = SessionSends::new(
            interface,
            Box::new(move || Ok(Box::new(tone.clone()) as Box<dyn SoundSource>)),
        );
        let clock = Clock::new();
        let options = EngineOptions {
            interface,
            lookup: Lookup::Multicast,
            // SAP alone: no test opens port 5353.
            discovery: Some(SapOnly::starter()),
            tick_ms: 50,
            clock,
            sends: ANY_LINK,
        };
        let engine = Engine::start(
            core.clone(),
            runner,
            Box::new(sends),
            options,
            Box::new(|| {}),
        )
        .expect("the engine starts");
        let settings = NodeSettings {
            address: interface,
            port: 3212,
            hostname: None,
            interfaces: vec![NodeInterface {
                name: "test".into(),
                mac: [0x02, 0, 0, 0, 0, 1],
            }],
            own_clock: true,
            aes70_tcp: None,
            aes70_ws: None,
            connection_api: true,
            ncp: false,
            second_address: second,
        };
        let snap = snapshot(&lock(&core), &settings);
        let mut api = Api::new(snap.resources.clone(), Cors::default());
        let at = TaiTime::new(1, 0).unwrap();
        sync(&mut api, &mut Served::default(), snap, at);
        Node {
            core,
            engine: Some(engine),
            api: Arc::new(Mutex::new(api)),
            settings,
            clock,
            sink,
            _dir: dir,
        }
    }

    /// Sends one `PATCH` that activates at once, as a controller does, from a thread of its own
    /// (the card is rendered meanwhile); asserts the 200.
    fn activate(&self, sender: bool, keys: &str) -> std::thread::JoinHandle<()> {
        let (kind, id) = {
            let api = self.api.lock().unwrap();
            let r = api.resources();
            if sender {
                ("senders", r.senders[0].core.id)
            } else {
                ("receivers", r.receivers[0].core.id)
            }
        };
        let target = format!("/x-nmos/connection/v1.1/single/{kind}/{id}/staged");
        let body = format!(
            r#"{{"master_enable": true, "activation": {{"mode": "activate_immediate"}}{keys}}}"#
        );
        let clock = self.clock;
        let mut face = CoreFace {
            core: self.core.clone(),
            settings: self.settings.clone(),
            now: Arc::new(move || clock.now()),
            tai: Arc::new(|| TaiTime::new(2, 0).unwrap()),
            edits: Arc::new(AtomicU64::new(0)),
            known: Default::default(),
            activated: Default::default(),
            who: CoreFace::source(None),
            find: None,
        };
        let api = self.api.clone();
        std::thread::spawn(move || {
            let req = Request::new("PATCH", &target)
                .with_host("192.0.2.10:3212")
                .with_json(body.as_bytes());
            let at = TaiTime::new(2, 0).unwrap();
            let r = api.lock().unwrap().handle(&req, at, &mut face);
            assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        })
    }

    /// The patch has the one subscription, and its state is `fine`.
    fn is(&self, fine: Fine) -> bool {
        let c = lock(&self.core);
        let Some(id) = c.patch().subscriptions.first().map(|s| s.id) else {
            return false;
        };
        c.state(id).is_some_and(|s| s.fine == fine)
    }

    fn lines(&self) -> Vec<String> {
        let c = lock(&self.core);
        let all = c.history().newest(1000);
        all.into_iter().map(|e| e.line).collect()
    }

    /// Whether the first and the second path are said down.
    fn down(&self) -> [bool; 2] {
        let c = lock(&self.core);
        let id = c.patch().subscriptions[0].id;
        let f = c.state(id).unwrap().flags;
        [f.first_path_down, f.second_path_down]
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        if let Some(e) = self.engine.take() {
            e.stop();
        }
    }
}

/// `"transport_file"` with this SDP, after a comma.
fn file(sdp: &str) -> String {
    let data = sdp.replace("\r\n", "\\r\\n");
    format!(r#", "transport_file": {{"data": "{data}", "type": "application/sdp"}}"#)
}

/// Renders a sink as a card would, a block for each 10 ms of real time, and keeps the first
/// output.
struct Card {
    sink: TestSink,
    began: Instant,
    blocks: u64,
    out: Vec<f32>,
}

impl Card {
    fn new(sink: &TestSink) -> Card {
        sink.start_clock_at(net::local_now_ns());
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
            let block = self.sink.render(BLOCK);
            self.out.extend(block.iter().step_by(OUTPUTS));
            self.blocks += 1;
        }
    }

    fn until(&mut self, what: &str, mut done: impl FnMut() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(
                began.elapsed() < DEADLINE,
                "{what}: not within {DEADLINE:?}"
            );
            self.run();
        }
    }

    fn run_for(&mut self, d: Duration) {
        let end = Instant::now() + d;
        while Instant::now() < end {
            self.run();
        }
    }

    /// Renders until the tone has been whole for 100 ms.
    fn until_heard(&mut self, level: f32) {
        let began = Instant::now();
        while !(self.out.len() > 100 * MS
            && look(&self.out[self.out.len() - 100 * MS..], level).whole())
        {
            assert!(began.elapsed() < DEADLINE, "the tone was never heard");
            self.run();
        }
    }
}

/// What a stretch of captured audio holds, against a 1 kHz tone of one level.
#[derive(Debug, Default)]
struct Heard {
    /// Milliseconds with nothing in them (below -60 dBFS).
    silent_ms: usize,
    /// Milliseconds in which the tone was not at its level (silent ones, and fades).
    off_level_ms: usize,
    /// Samples that do not go on from the two before them as the tone does (a click, a jump).
    jumps: usize,
    /// The largest such step.
    worst: f32,
}

impl Heard {
    fn whole(&self) -> bool {
        self.off_level_ms == 0 && self.jumps == 0
    }
}

fn look(out: &[f32], level: f32) -> Heard {
    let mut h = Heard::default();
    for ms in out.as_chunks::<MS>().0 {
        let peak = ms.iter().fold(0.0f32, |p, s| p.max(s.abs()));
        h.silent_ms += usize::from(peak < 0.001);
        h.off_level_ms += usize::from((peak / level - 1.0).abs() > 0.05);
    }
    // Each sample of a sine is 2 cos(w) times the one before it, less the one before that.
    let k = 2.0 * (std::f64::consts::TAU * 1000.0 / f64::from(RATE)).cos() as f32;
    for s in out.windows(3) {
        let step = (s[2] - k * s[1] + s[0]).abs() / level;
        h.worst = h.worst.max(step);
        h.jumps += usize::from(step > 0.02);
    }
    h
}

/// The level of the tone source's first input: -6 dBFS.
fn source_level() -> f32 {
    10f32.powf(-6.0 / 20.0)
}

/// Starts two engines, one playing the other's send through its Receiver.
fn two_engines(tag: &str, on: Ipv4Addr) -> (Node, Node, Card) {
    let a = Node::new(
        &format!("{tag}-a"),
        on,
        None,
        Some(&format!("anyway {tag}")),
    );
    let b = Node::new(&format!("{tag}-b"), on, None, None);
    let mut card = Card::new(&b.sink);
    let sending = || {
        let c = lock(&a.core);
        let s = c.send_state(c.patch().sends[0].id)?;
        s.sdp.clone().filter(|_| s.fine == SendFine::Sending)
    };
    card.until("sending", || sending().is_some());
    b.activate(false, &file(&sending().unwrap()))
        .join()
        .unwrap();
    card.until("receiving", || b.is(Fine::Receiving));
    card.until_heard(source_level());
    card.run_for(Duration::from_secs(1));
    (a, b, card)
}

/// The same activation again on a Receiver, then on a Sender, of a stream that plays. Each is
/// heard as one break, after which the tone is whole again. `ANYWAY_TEST_REPEATS` measures it
/// that many times.
#[test]
fn the_same_activation_again_is_one_short_break() {
    let Some(on) = discover::loopback() else {
        return;
    };
    let repeats = std::env::var("ANYWAY_TEST_REPEATS");
    let repeats: usize = repeats.ok().and_then(|n| n.parse().ok()).unwrap_or(1);
    for n in 0..repeats {
        for sender in [false, true] {
            let (a, b, mut card) = two_engines(&format!("again{n}{sender}"), on);
            let from = card.out.len();
            let node = if sender { &a } else { &b };
            let asked = node.activate(sender, "");
            card.until("answered", || asked.is_finished());
            asked.join().unwrap();
            card.run_for(Duration::from_secs(1));
            card.until_heard(source_level());
            let heard = look(&card.out[from..], source_level());
            let whole = look(&card.out[..from][from - 500 * MS..], source_level());
            assert!(whole.whole(), "before: {whole:?}");
            let what = if sender {
                "opened again"
            } else {
                "joined again"
            };
            let said = node.lines();
            assert!(said.iter().any(|l| l.contains(what)), "{said:?}");
            assert!(heard.off_level_ms > 0, "no break: {heard:?}");
            println!(
                "break, {}: {} ms silent, {} ms not at level",
                if sender { "Sender" } else { "Receiver" },
                heard.silent_ms,
                heard.off_level_ms
            );
        }
    }
}

/// The peer of the tests below: sends a 1 kHz tone twice (SMPTE ST 2022-7), a leg from each of
/// its two interfaces (once, where it has one), and writes the description where it is told.
/// Until it is killed.
#[test]
#[ignore = "run by scripts/test-two-networks.sh and test-short-break.sh, in the peer's namespace"]
fn send_twice() {
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} is not set"));
    let one: Ipv4Addr = var("ANYWAY_TEST_PEER").parse().unwrap();
    let two = std::env::var("ANYWAY_TEST_PEER_2").map(|two| two.parse().unwrap());
    let mut config = SendConfig::new("anyway two networks", 2);
    config.destination = Some(Ipv4Addr::new(239, 69, 253, 1));
    config.port = 5170;
    if let Ok(two) = two {
        let mut second = SecondaryLeg::new(two);
        second.destination = Some(Ipv4Addr::new(239, 70, 253, 1));
        config.secondary = Some(second);
    }
    let model = ClockModel::fixed(net::local_now_ns(), net::system_tai_ns());
    let mut session = SendSession::open(one, config, None, model).expect("the sender opens");
    let to = var("ANYWAY_TEST_SDP");
    std::fs::write(format!("{to}.part"), session.description()).unwrap();
    std::fs::rename(format!("{to}.part"), &to).unwrap();
    let mut tone = Tone::new(1000.0, -20.0, RATE, 2);
    loop {
        session.send_next(&mut tone);
    }
}

/// Kills the peer on the way out.
struct Peer(std::process::Child);

impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "run by scripts/test-two-networks.sh, which makes the two networks"]
fn a_receivers_two_legs_play_through_either_network_failing() {
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} is not set"));
    let peer_ns = var("ANYWAY_TEST_PEER_NETNS");
    let dir = Dir::new("sdp");
    let at = dir.0.join("twice.sdp");
    let _peer = Peer(
        std::process::Command::new("nsenter")
            .arg(format!("--net={peer_ns}"))
            .arg(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "send_twice", "--nocapture"])
            .env("ANYWAY_TEST_SDP", &at)
            .spawn()
            .unwrap(),
    );
    let link = |name: &str, up: &str| {
        let ok = std::process::Command::new("nsenter")
            .arg(format!("--net={peer_ns}"))
            .args(["ip", "link", "set", name, up])
            .status()
            .unwrap();
        assert!(ok.success());
    };
    let [one, two]: [Ipv4Addr; 2] =
        ["ANYWAY_TEST_ONE", "ANYWAY_TEST_TWO"].map(|k| var(k).parse().unwrap());
    let b = Node::new("two-nets", one, Some(two), None);
    let mut card = Card::new(&b.sink);
    card.until("the description", || at.exists());
    let sdp = std::fs::read_to_string(&at).unwrap();
    assert!(sdp.contains("a=group:DUP"), "{sdp}");
    b.activate(false, &file(&sdp)).join().unwrap();
    card.until("receiving", || b.is(Fine::Receiving));
    let level = 0.1;
    card.until_heard(level);
    card.until("both paths", || b.down() == [false, false]);
    card.run_for(Duration::from_secs(1));

    // Each network fails for 5 s; the other brings every packet.
    let from = card.out.len();
    for (leg, name) in ["s0", "s1"].into_iter().enumerate() {
        link(name, "down");
        card.run_for(Duration::from_secs(5));
        let mut only = [false, false];
        only[leg] = true;
        assert_eq!(b.down(), only, "{:?}", b.lines());
        link(name, "up");
        card.until("back", || b.down() == [false, false]);
        card.run_for(Duration::from_secs(1));
    }
    let heard = look(&card.out[from..], level);
    println!(
        "two legs: {} s captured with each network down for 5 s in turn: {heard:?}",
        (card.out.len() - from) / RATE as usize
    );
    assert!(heard.whole(), "{heard:?}: {:?}", b.lines());
    assert!(!b.lines().iter().any(|l| l.starts_with("dropout")));

    // One leg alone: the same cut is heard.
    let off = r#", "transport_params": [{}, {"rtp_enabled": false}]"#;
    let asked = b.activate(false, off);
    card.until("answered", || asked.is_finished());
    asked.join().unwrap();
    card.run_for(Duration::from_secs(1));
    card.until_heard(level);
    let from = card.out.len();
    link("s0", "down");
    card.run_for(Duration::from_secs(2));
    link("s0", "up");
    card.until_heard(level);
    let heard = look(&card.out[from..], level);
    println!("one leg, its network down for 2 s: {heard:?}");
    assert!(heard.silent_ms > 1_000, "{heard:?}");
}

/// The receiver's cable, at its other end, the switch's port: one `ip` that is told each time, so
/// that a break of 5 ms is one of 5 ms.
struct Cable(std::process::Child);

impl Cable {
    fn set(&mut self, state: &str) {
        use std::io::Write;
        let ip = self.0.stdin.as_mut().unwrap();
        writeln!(ip, "link set cable {state}").unwrap();
        ip.flush().unwrap();
    }
}

impl Drop for Cable {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A cable out for a moment, at random moments, on a switch that forgets what its port wanted and
/// does not ask (`scripts/test-short-break.sh`, which says what can be set): how soon the tone is
/// heard again, whole for half a second.
#[test]
#[ignore = "run by scripts/test-short-break.sh, which makes the network"]
fn a_stream_is_heard_again_at_once_after_a_break_of_any_length() {
    let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} is not set"));
    let set = |k: &str, or: &str| {
        let set = std::env::var(k).ok().filter(|v| !v.is_empty());
        set.unwrap_or_else(|| or.to_string())
    };
    let dir = Dir::new("short");
    let at = dir.0.join("once.sdp");
    let _peer = Peer(
        std::process::Command::new("nsenter")
            .arg(format!("--net={}", var("ANYWAY_TEST_PEER_NETNS")))
            .arg(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "send_twice", "--nocapture"])
            .env("ANYWAY_TEST_SDP", &at)
            .spawn()
            .unwrap(),
    );
    let mut cable = Cable(
        std::process::Command::new("nsenter")
            .arg(format!("--net={}", var("ANYWAY_TEST_SWITCH_NETNS")))
            .args(["ip", "-batch", "-"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let one: Ipv4Addr = var("ANYWAY_TEST_ONE").parse().unwrap();
    let node = Node::new("short", one, None, None);
    let mut card = Card::new(&node.sink);
    card.until("the description", || at.exists());
    let sdp = std::fs::read_to_string(&at).unwrap();
    node.activate(false, &file(&sdp)).join().unwrap();
    card.until("receiving", || node.is(Fine::Receiving));
    let level = 0.1;
    card.until_heard(level);

    let times: usize = set("SHORT_BREAK_TIMES", "3").parse().unwrap();
    let listens: usize = set("SHORT_BREAK_LISTENS", "0").parse().unwrap();
    let mut seed = 0x9E37_79B9_7F4A_7C15 ^ u64::from(std::process::id());
    let mut worst = 0;
    // The switch is asked every 125 s what its ports want: who is not back by then is not coming.
    const GIVEN_UP_MS: usize = 140_000;
    for length in set("SHORT_BREAK_MS", "5 50 200 500 999 1500").split_whitespace() {
        let length: u64 = length.parse().unwrap();
        let mut took = Vec::new();
        for _ in 0..times {
            for (left, right) in [(13, false), (7, true), (17, false)] {
                seed ^= if right { seed >> left } else { seed << left };
            }
            card.run_for(Duration::from_millis(1_500 + seed % 1_500));
            cable.set("down");
            card.run_for(Duration::from_millis(length.saturating_sub(4)));
            std::thread::sleep(Duration::from_millis(length.min(4)));
            cable.set("up");
            // From here on by the card's own samples: 10 ms at a time.
            card.run();
            card.out.clear();
            let back = loop {
                card.run();
                let ms = card.out.as_chunks::<MS>().0;
                let whole = ms.iter().rev().take_while(|ms| {
                    let peak = ms.iter().fold(0.0f32, |p, s| p.max(s.abs()));
                    (peak / level - 1.0).abs() <= 0.05
                });
                let whole = whole.count();
                if whole >= 500 || ms.len() >= GIVEN_UP_MS {
                    break ms.len() - whole;
                }
            };
            took.push(back);
        }
        println!("raw route {length} {took:?}");
        took.sort_unstable();
        println!(
            "Route: out for {length} ms, {times} times: heard again after {} ms (median), {} ms (worst)",
            (took[(times - 1) / 2] + took[times / 2]) / 2,
            took[times - 1]
        );
        worst = worst.max(took[times - 1]);
    }
    // The return is noticed within a second and the next try is 2 s later (anyway-stream
    // 0.1.0-beta.17; 1.5 s in all with the next). Where the switch takes nothing at first: at the
    // next try after it does.
    let most = match listens {
        0 => 4_000,
        s => 2_000 * s + 16_000,
    };
    assert!(
        worst < most,
        "heard again only after {worst} ms: {:?}",
        node.lines()
    );
}

/// The check itself: a tone is whole; one with a packet's millisecond silent, or a quarter of
/// one left out, is not.
#[test]
fn the_check_finds_one_missing_millisecond() {
    let tone: Vec<f32> = (0..RATE)
        .map(|n| {
            let phase = std::f64::consts::TAU * 1000.0 * f64::from(n) / f64::from(RATE);
            0.1 * phase.sin() as f32
        })
        .collect();
    assert!(look(&tone, 0.1).whole());
    let mut gap = tone.clone();
    gap[10_000..10_048].fill(0.0);
    assert!(!look(&gap, 0.1).whole());
    let mut skipped = tone.clone();
    skipped.drain(10_000..10_012);
    assert!(!look(&skipped, 0.1).whole());
}
