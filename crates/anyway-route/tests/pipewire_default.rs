// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The virtual sound card on a PipeWire and WirePlumber of its own (Linux, feature `pipewire`):
//! the card's nodes say which way their sound goes, WirePlumber never makes them the default
//! output or input on its own, and a person can still choose them; and they are at unity
//! gain (100 %) each time they are made, whatever volume WirePlumber remembers for them.
//!
//! Ignored by `cargo test`: it makes nodes and changes defaults, so it runs only on a private
//! PipeWire, which `scripts/test-pipewire-card.sh` starts (no sound devices, a state directory
//! of its own) and names in `ANYWAY_ROUTE_PRIVATE_PIPEWIRE`. It never runs on the session of
//! the person running the tests.

#![cfg(all(target_os = "linux", feature = "pipewire"))]

use std::process::Command;
use std::time::{Duration, Instant};

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyway_route::core::core::outputs::OutputState;
use anyway_route::core::core::{lock, Core, Shared};
use anyway_route::core::patch::{MapEntry, PathEntry, Subscription};
use anyway_route::core::resolve::Action;
use anyway_route::core::store::Store;
use anyway_route::outputs::{Outputs, System};
use anyway_route::pipewire_card::{Name, PwSink, PwSource};
use anyway_route::pipewire_outputs::{PwOutputs, SPEAKERS_NODE};
use anyway_route::runner::Runner;
use anyway_route::sink::{Sink, TestSink};
use anyway_stream::clock::ClockModel;
use anyway_stream::net::{local_now_ns, system_tai_ns};
use anyway_stream::proto::sdp::StreamInfo;
use anyway_stream::send_session::{SendConfig, SendSession, Tone};

/// Unity gain: 1.0, 0 dB.
const UNITY: f32 = 1.0;

/// The card's name, as `card_name` makes it for an engine named "studio".
const CARD: &str = "Anyway Route (studio)";
/// An ordinary sink and source, with no priority of their own (as AirPlay's or a null sink):
/// the ones the card ties with if its priority is left unset.
const SPEAKERS: &str = "test.speakers";
const MIC: &str = "test.mic";

/// Runs a PipeWire tool, and returns what it wrote; a tool that fails or writes an error
/// fails the test with what it said.
fn tool(program: &str, args: &[&str]) -> String {
    let out = Command::new(program)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("{program} did not run: {e}"));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && !said.contains("Error"),
        "{program} {args:?}: {} {said}",
        out.status
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Makes an ordinary node of `class` named `name`, which stays when pw-cli leaves. Never
/// suspended: WirePlumber 0.4.13 crashes when it suspends a node already taken away.
fn ordinary(name: &str, class: &str) {
    wide(name, class, "FL FR");
}

/// The same, with these channels.
fn wide(name: &str, class: &str, position: &str) {
    let props = format!(
        "{{ factory.name = support.null-audio-sink node.name = {name} media.class = {class} \
           object.linger = true audio.position = [ {position} ] \
           session.suspend-timeout-seconds = 0 }}"
    );
    tool("pw-cli", &["create-node", "adapter", &props]);
}

/// Takes the node named `name` away.
fn gone(name: &str) {
    tool("pw-cli", &["destroy", name]);
}

/// The node WirePlumber has made the default of `kind` ("audio.sink" or "audio.source").
fn default(kind: &str) -> Option<String> {
    let key = format!("default.{kind}");
    let out = tool("pw-metadata", &["-n", "default", "0", &key]);
    let value = out.split("value:'").nth(1)?;
    let name = value.split("\"name\":\"").nth(1)?;
    Some(name.split('"').next()?.to_string())
}

/// Chooses `name` as the default of `kind` by hand, as the sound settings do.
fn choose(kind: &str, name: &str) {
    let key = format!("default.configured.{kind}");
    let value = format!("{{\"name\":\"{name}\"}}");
    tool(
        "pw-metadata",
        &["-n", "default", "0", &key, &value, "Spa:String:JSON"],
    );
}

/// The `node.description` of the node named `name`, if there is one.
fn description(name: &str) -> Option<String> {
    // Not `tool`: asked for until it is there, and pw-cli says "Error" of a node it doesn't know yet.
    let out = Command::new("pw-cli").args(["info", name]).output().ok()?;
    let out = String::from_utf8_lossy(&out.stdout).into_owned();
    let line = out.lines().find(|l| l.contains("node.description = "))?;
    Some(line.split('"').nth(1)?.to_string())
}

/// Waits until `good` holds, at most five seconds; says `what` if it never does.
fn until(what: &str, mut good: impl FnMut() -> bool) {
    let start = Instant::now();
    while !good() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "not within five seconds: {what}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Waits until the defaults are `sink` and `source`.
fn defaults_are(sink: &str, source: &str) {
    until(&format!("the defaults are {sink} and {source}"), || {
        default("audio.sink").as_deref() == Some(sink)
            && default("audio.source").as_deref() == Some(source)
    });
}

/// Checks the defaults are still `sink` and `source` a second later (WirePlumber rescans
/// after a node comes).
fn defaults_stay(sink: &str, source: &str) {
    defaults_are(sink, source);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(default("audio.sink").as_deref(), Some(sink));
    assert_eq!(default("audio.source").as_deref(), Some(source));
}

/// The volumes of each channel of the node named `name`, as PipeWire has them: its `volume`
/// times its `channelVolumes` (what the sound settings show and set), and its `softVolumes`.
fn volumes(name: &str) -> Vec<(f32, f32)> {
    let out = tool("pw-cli", &["enum-params", name, "Props"]);
    let floats = |key: &str| -> Vec<f32> {
        let mut lines = out
            .lines()
            .skip_while(|l| !l.contains(&format!("Props:{key} ")));
        lines.next();
        lines
            .take_while(|l| !l.contains("Prop: key"))
            .filter_map(|l| l.trim().strip_prefix("Float ")?.trim().parse().ok())
            .collect()
    };
    let overall = floats("volume").first().copied().unwrap_or(f32::NAN);
    let soft = floats("softVolumes");
    floats("channelVolumes")
        .into_iter()
        .zip(soft)
        .map(|(v, s)| (overall * v, s))
        .collect()
}

/// Waits until every channel of the node named `name` is at `gain` (as the sound settings
/// show it; at unity its `softVolumes` too, so that whichever audioconvert applies is 1.0),
/// then checks it is still there a second later (WirePlumber sets a node's volume after the
/// node comes).
fn volumes_stay(name: &str, gain: f32, channels: usize) {
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    let at = |v: &[(f32, f32)]| {
        v.len() == channels
            && v.iter()
                .all(|&(shown, soft)| near(shown, gain) && (gain != UNITY || near(soft, UNITY)))
    };
    let mut last = Vec::new();
    let start = Instant::now();
    while !at(&last) {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "not within five seconds: {name} is at {last:?}, not {gain}"
        );
        std::thread::sleep(Duration::from_millis(100));
        last = volumes(name);
    }
    std::thread::sleep(Duration::from_secs(1));
    let now = volumes(name);
    assert!(at(&now), "{name} is at {now:?}, not {gain}");
}

/// A program playing silence into the node named `target`, `channels` wide (a node is given its
/// format, and so its channels' volumes, once something is linked to it). Killed when dropped.
/// From a WAV file of a minute of silence: PipeWire 0.3.65's pw-cat has no `--raw`.
struct Player(std::process::Child, std::path::PathBuf);

impl Player {
    /// One that records from it.
    fn from(target: &str) -> Player {
        let wav = std::env::temp_dir().join(format!("anyway-route-from-{}", std::process::id()));
        let child = Command::new("pw-cat")
            .args(["--record", "--target", target])
            .arg(&wav)
            .spawn()
            .expect("pw-cat did not run");
        Player(child, wav)
    }

    fn into(target: &str, channels: usize) -> Player {
        let wav = silence(channels);
        let child = Command::new("pw-cat")
            .args(["--playback", "--target", target])
            .arg(&wav)
            .spawn()
            .expect("pw-cat did not run");
        Player(child, wav)
    }
}

/// A WAV file of 60 s of 16-bit silence at 48 kHz, `channels` wide, in the temporary folder.
fn silence(channels: usize) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "anyway-route-silence-{}-{channels}.wav",
        std::process::id()
    ));
    let channels = channels as u16;
    let rate = 48_000u32;
    let block = 2 * channels;
    let data = rate * 60 * u32::from(block);
    let mut wav = Vec::with_capacity(44 + data as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    wav.extend_from_slice(&block.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    wav.resize(44 + data as usize, 0);
    std::fs::write(&path, wav).expect("the silence is written");
    path
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_file(&self.1);
    }
}

/// Takes away what a test that failed left behind: its nodes stay when it ends, and the tests after
/// it would find outputs they did not make.
fn nothing_left() {
    let (out, mut id) = (tool("pw-cli", &["ls", "Node"]), "");
    for line in out.lines().map(str::trim) {
        if let Some((n, _)) = line.strip_prefix("id ").and_then(|l| l.split_once(',')) {
            id = n;
        } else if line.starts_with("node.name = \"test.") {
            gone(id);
        }
    }
}

/// Checks the run is on the private PipeWire of scripts/test-pipewire-card.sh, with no node of
/// another test.
fn on_the_private_pipewire() {
    let private = std::env::var("ANYWAY_ROUTE_PRIVATE_PIPEWIRE")
        .expect("run by scripts/test-pipewire-card.sh, on a private PipeWire");
    assert_eq!(
        std::env::var("XDG_RUNTIME_DIR").ok().as_deref(),
        Some(private.as_str()),
        "not the private PipeWire"
    );
    assert!(
        std::env::var_os("PIPEWIRE_REMOTE").is_none(),
        "not the private PipeWire"
    );
    assert_eq!(
        std::env::var("PIPEWIRE_RUNTIME_DIR").ok().as_deref(),
        Some(private.as_str()),
        "not the private PipeWire"
    );
    nothing_left();
}

#[test]
#[ignore = "needs the private PipeWire of scripts/test-pipewire-card.sh"]
fn the_card_is_never_the_default_on_its_own_but_can_be_chosen() {
    on_the_private_pipewire();

    // An ordinary sink and source are the defaults; the card comes, and they stay.
    ordinary(SPEAKERS, "Audio/Sink");
    ordinary(MIC, "Audio/Source");
    defaults_are(SPEAKERS, MIC);
    let outputs = PwSink::open(CARD, 2).expect("the card's outputs");
    let inputs = PwSource::open(CARD, 2).expect("the card's inputs");
    until("the card's nodes are in the graph", || {
        description("anyway_route.inputs").is_some()
            && description("anyway_route.outputs").is_some()
    });
    defaults_stay(SPEAKERS, MIC);

    // The names say which way the sound goes.
    assert_eq!(
        description("anyway_route.inputs").as_deref(),
        Some("Anyway Route (studio): to network")
    );
    assert_eq!(
        description("anyway_route.outputs").as_deref(),
        Some("Anyway Route (studio): from network")
    );

    // The card came first and the ordinary nodes later: they still win (between nodes of one
    // priority WirePlumber takes the older, which was the card).
    gone(SPEAKERS);
    gone(MIC);
    defaults_are("anyway_route.inputs", "anyway_route.outputs");
    ordinary(SPEAKERS, "Audio/Sink");
    ordinary(MIC, "Audio/Source");
    defaults_stay(SPEAKERS, MIC);

    // A person can still choose the card, and choose the ordinary nodes back.
    choose("audio.sink", "anyway_route.inputs");
    choose("audio.source", "anyway_route.outputs");
    defaults_stay("anyway_route.inputs", "anyway_route.outputs");
    choose("audio.sink", SPEAKERS);
    choose("audio.source", MIC);
    defaults_stay(SPEAKERS, MIC);

    drop(inputs);
    drop(outputs);
    gone(SPEAKERS);
    gone(MIC);
}

/// The script's WirePlumber remembers 40 % (0.064 linear, -23.88 dB) for the card's nodes,
/// as a laptop's did for the sink: they are at unity all the same. A person can
/// still turn the "to network" sink down; it stays where they put it while the node is there,
/// and is at unity again when it is made again.
#[test]
#[ignore = "needs the private PipeWire of scripts/test-pipewire-card.sh"]
fn the_card_is_at_unity_gain_whatever_wireplumber_remembers() {
    on_the_private_pipewire();
    ordinary(SPEAKERS, "Audio/Sink");
    let outputs = PwSink::open(CARD, 2).expect("the card's outputs");
    let inputs = PwSource::open(CARD, 4).expect("the card's inputs");
    until("the card's nodes are in the graph", || {
        description("anyway_route.inputs").is_some()
            && description("anyway_route.outputs").is_some()
    });
    let player = Player::into("anyway_route.inputs", 4);
    volumes_stay("anyway_route.inputs", UNITY, 4);
    let recorder = Player::from("anyway_route.outputs");
    volumes_stay("anyway_route.outputs", UNITY, 2);
    drop(recorder);

    // A person turns the sink down, as in the sound settings: it stays there.
    tool(
        "pw-cli",
        &[
            "set-param",
            "anyway_route.inputs",
            "Props",
            "{ channelVolumes: [ 0.5, 0.5, 0.5, 0.5 ] }",
        ],
    );
    volumes_stay("anyway_route.inputs", 0.5, 4);

    // Made again (a count changed, PipeWire restarting): at unity again.
    drop(player);
    drop(inputs);
    until("the card's inputs are gone", || {
        Command::new("pw-cli")
            .args(["info", "anyway_route.inputs"])
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stderr).contains("unknown global"))
    });
    let inputs = PwSource::open(CARD, 4).expect("the card's inputs, again");
    until("the card's inputs are back", || {
        description("anyway_route.inputs").is_some()
    });
    let player = Player::into("anyway_route.inputs", 4);
    volumes_stay("anyway_route.inputs", UNITY, 4);

    drop(player);
    drop(inputs);
    drop(outputs);
    gone(SPEAKERS);
}

/// Every link in the graph, as (output node, input node) names, from `pw-link -l`.
fn links() -> Vec<(String, String)> {
    let out = tool("pw-link", &["-l"]);
    let node = |port: &str| port.trim().rsplit_once(':').map(|(n, _)| n.to_string());
    let mut found = Vec::new();
    let mut from = None;
    for line in out.lines() {
        if let Some(to) = line.trim_start().strip_prefix("|->") {
            if let (Some(a), Some(b)) = (from.clone(), node(to)) {
                found.push((a, b));
            }
        } else if line.trim_start().starts_with("|<-") {
            continue;
        } else {
            from = node(line);
        }
    }
    found
}

/// The nodes the stream named `node` is linked to.
fn plays_to(node: &str) -> Vec<String> {
    let mut to: Vec<String> = links()
        .into_iter()
        .filter(|(a, _)| a == node)
        .map(|(_, b)| b)
        .collect();
    to.sort();
    to.dedup();
    to
}

/// Every link made while it lives (`pw-link -m -l`), for links too brief for a look to see.
struct LinkWatch(std::process::Child, std::path::PathBuf);

impl LinkWatch {
    fn start() -> LinkWatch {
        let path = std::env::temp_dir().join(format!("anyway-route-links-{}", std::process::id()));
        let out = std::fs::File::create(&path).expect("the links' file");
        let child = Command::new("pw-link")
            .args(["-m", "-l"])
            .stdout(out)
            .spawn()
            .expect("pw-link did not run");
        LinkWatch(child, path)
    }

    /// Stops watching: every link it saw made, and what it wrote. PipeWire 0.3.65 writes
    /// `+ out:port -> in:port` (`=` for those there when it started); 1.6 writes `*port`, then
    /// `+  |-> in:port` or `+  |<- out:port` under it (`-` for links taken away).
    fn seen(mut self) -> (Vec<(String, String)>, String) {
        // Asked to quit, so that it writes out what it holds.
        let _ = Command::new("kill")
            .args(["-INT", &self.0.id().to_string()])
            .status();
        let _ = self.0.wait();
        let out = std::fs::read_to_string(&self.1).unwrap_or_default();
        let _ = std::fs::remove_file(&self.1);
        let node = |port: &str| port.trim().rsplit_once(':').map(|(n, _)| n.to_string());
        let mut made = Vec::new();
        let mut port = None;
        for line in out.lines() {
            let Some(mark) = line.chars().next() else {
                continue;
            };
            let rest = line[mark.len_utf8()..].trim_start();
            let kept = mark == '+' || mark == '=';
            if let Some(to) = rest.strip_prefix("|->") {
                if let (true, Some(a), Some(b)) = (kept, port.clone(), node(to)) {
                    made.push((a, b));
                }
            } else if let Some(from) = rest.strip_prefix("|<-") {
                if let (true, Some(a), Some(b)) = (kept, node(from), port.clone()) {
                    made.push((a, b));
                }
            } else if let Some((a, b)) = rest.split_once(" -> ") {
                if let (true, Some(a), Some(b)) = (kept, node(a), node(b)) {
                    made.push((a, b));
                }
            } else {
                port = node(rest);
            }
        }
        (made, out)
    }
}

impl Drop for LinkWatch {
    /// Never outlives the test (a panic before `seen`): a `pw-link -m` left running holds the
    /// job's output open after PipeWire stops, and the job hangs.
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_file(&self.1);
    }
}

/// Waits until the default output is the node named `name`.
fn sink_is(name: &str) {
    until(&format!("the default output is {name}"), || {
        default("audio.sink").as_deref() == Some(name)
    });
}

/// The global id and the `object.serial` of the node named `name`.
fn ids(name: &str) -> (String, String) {
    let out = tool("pw-cli", &["info", name]);
    let id = out
        .lines()
        .find_map(|l| l.trim().strip_prefix("id: "))
        .expect("an id")
        .trim()
        .to_string();
    let serial = out
        .lines()
        .find(|l| l.contains("object.serial = "))
        .and_then(|l| l.split('"').nth(1))
        .expect("a serial")
        .to_string();
    (id, serial)
}

fn name() -> Name {
    Arc::new(|| CARD.to_string())
}

/// The outputs of the machine as the engine sees them: name, channels, by the system's name; the
/// default one marked. The card is none of them, though it is a sink too, nor when it is the
/// default.
#[test]
#[ignore = "needs the private PipeWire of scripts/test-pipewire-card.sh"]
fn the_machines_outputs_are_seen_as_they_come_and_go() {
    on_the_private_pipewire();
    const USB: &str = "test.usb";
    ordinary(SPEAKERS, "Audio/Sink");
    wide(USB, "Audio/Sink", "AUX0 AUX1 AUX2 AUX3 AUX4 AUX5");
    sink_is(SPEAKERS);
    let inputs = PwSource::open(CARD, 2).expect("the card's inputs");
    let mut system = PwOutputs::new(name());
    let mut now = None;
    let mut sees = |what: &str, want: &[(&str, u16)], default: Option<&str>| {
        until(what, || {
            if let Some(look) = system.look().new {
                now = Some(look);
            }
            now.as_ref().is_some_and(|look| {
                let mut all: Vec<(&str, u16)> = look
                    .outputs
                    .iter()
                    .map(|o| (o.id.as_str(), o.channels))
                    .collect();
                all.sort();
                all == want && look.default.as_deref() == default
            })
        });
    };
    sees("both", &[(SPEAKERS, 2), (USB, 6)], Some(SPEAKERS));
    choose("audio.sink", USB);
    sees("another default", &[(SPEAKERS, 2), (USB, 6)], Some(USB));
    let card = "anyway_route.inputs";
    choose("audio.sink", card);
    sees(
        "the card as default",
        &[(SPEAKERS, 2), (USB, 6)],
        Some(card),
    );
    choose("audio.sink", USB);
    sees("and back", &[(SPEAKERS, 2), (USB, 6)], Some(USB));
    choose("audio.sink", SPEAKERS);
    sees("the first", &[(SPEAKERS, 2), (USB, 6)], Some(SPEAKERS));
    gone(USB);
    sees("one gone", &[(SPEAKERS, 2)], Some(SPEAKERS));
    drop(inputs);
    gone(SPEAKERS);
}

/// A tone sent on loopback, eight channels wide.
struct Sender(StreamInfo, Arc<AtomicBool>);

impl Sender {
    fn start(n: u8) -> Sender {
        let mut config = SendConfig::new(format!("pipewire outputs {n}"), 8);
        config.destination = Some(Ipv4Addr::new(239, 69, 245, n));
        config.port = 5376;
        let model = ClockModel::fixed(local_now_ns(), system_tai_ns());
        let mut send = SendSession::open(Ipv4Addr::LOCALHOST, config, None, model)
            .expect("a send on loopback");
        let sender = Sender(send.stream().clone(), Arc::default());
        let stop = sender.1.clone();
        std::thread::spawn(move || {
            let mut tone = Tone::new(1_000.0, -20.0, 48_000, 8);
            while !stop.load(Ordering::Relaxed) {
                send.send_next(&mut tone);
            }
        });
        sender
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.1.store(true, Ordering::Relaxed);
    }
}

/// The engine's part that plays on the machine's outputs, going round on a thread as the engine
/// does, with one stream.
struct Plays {
    core: Shared,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    dir: std::path::PathBuf,
    _sender: Sender,
}

impl Plays {
    /// `routes`: channel (from 1) by output number.
    fn start(n: u8, routes: &[(u16, u16)]) -> Plays {
        let sender = Sender::start(n);
        let dir = std::env::temp_dir().join(format!("anyway-route-pw-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let outputs = vec!["Out 1".into(), "Out 2".into()];
        let store = Store::at(dir.join("patch.toml"));
        let core = Core::open(store, None, "studio", None, outputs, true, 0, 1_000);
        let core = Arc::new(Mutex::new(core));
        let card = TestSink::new(2, 48_000);
        let opener = Box::new(move || Ok(Box::new(card.clone()) as Box<dyn Sink>));
        let mut runner = Runner::new(Ipv4Addr::LOCALHOST, opener);
        let mut outputs = Outputs::new(Box::new(PwOutputs::new(name())), false);
        let stop = Arc::new(AtomicBool::new(false));
        let (stream, stopping, shared) = (sender.0.clone(), stop.clone(), core.clone());
        let routes = routes.to_vec();
        let thread = std::thread::spawn(move || {
            let began = Instant::now();
            let mut joined = false;
            while !stopping.load(Ordering::Relaxed) {
                let now = began.elapsed().as_millis() as u64;
                outputs.pass(now, 1_000, &shared, &mut runner);
                if !joined && outputs.offers() {
                    joined = true;
                    let entry = |(output, channel): &(u16, u16)| MapEntry {
                        output: *output,
                        channel: *channel,
                    };
                    let sub = Subscription {
                        id: 1,
                        label: String::new(),
                        name: stream.name.clone(),
                        identity: None,
                        follow: None,
                        enabled: true,
                        last_ptp: false,
                        redundant_set: 0,
                        delay_us: None,
                        map: routes.iter().map(entry).collect(),
                        paths: vec![PathEntry {
                            endpoint: 1,
                            sdp: None,
                        }],
                    };
                    let mut core = lock(&shared);
                    core.add(now, 1_000, sub).unwrap();
                    let map = core.patch().feed_map(1);
                    drop(core);
                    let join = Action::Join {
                        id: 1,
                        stream: stream.clone(),
                        second: None,
                        wait_for_ptp_ms: 0,
                        stream_clock: true,
                        listen: false,
                        watch: false,
                        from: [Some(Ipv4Addr::LOCALHOST), None],
                        over_running: false,
                    };
                    runner.apply(&join, map).unwrap();
                }
                runner.reports(local_now_ns());
                runner.collect();
                lock(&shared).tick(now, 1_000);
                std::thread::sleep(Duration::from_millis(20));
            }
            runner.stop_all();
            outputs.stop(&mut runner);
        });
        Plays {
            core,
            stop,
            thread: Some(thread),
            dir,
            _sender: sender,
        }
    }

    /// Waits until the output of `block` is told to be `there`, and to play if so.
    fn told(&self, block: u8, there: bool) {
        until(&format!("block {block} there: {there}"), || {
            let all = lock(&self.core).output_groups();
            let group = all.iter().find(|g| g.block == block);
            group.is_some_and(|g| g.there == there && (!there || g.state == OutputState::Plays))
        });
    }
}

impl Drop for Plays {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The peak of each channel of what the sink named `name` plays, over a second.
fn heard(name: &str, map: &str) -> Vec<f32> {
    let channels = map.split(',').count();
    let path = std::env::temp_dir().join(format!("anyway-route-heard-{}.wav", std::process::id()));
    let mut child = Command::new("pw-cat")
        .args([
            "--record",
            "--target",
            name,
            "-P",
            "stream.capture.sink=true",
        ])
        .args(["--format", "f32", "--rate", "48000"])
        .args(["--channels", &channels.to_string()])
        .args(["--channel-map", map])
        .arg(&path)
        .spawn()
        .expect("pw-cat did not run");
    std::thread::sleep(Duration::from_millis(1_500));
    let _ = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status();
    let _ = child.wait();
    let wav = std::fs::read(&path).expect("what was recorded");
    let _ = std::fs::remove_file(&path);
    let data = wav
        .windows(4)
        .position(|w| w == b"data")
        .expect("a WAV file")
        + 8;
    let samples = wav[data..].as_chunks::<4>().0.iter();
    let samples: Vec<f32> = samples.map(|b| f32::from_le_bytes(*b)).collect();
    assert!(
        samples.len() > 20_000 * channels,
        "{} samples",
        samples.len()
    );
    let peak = |c: usize| {
        let all = samples.iter().skip(c).step_by(channels);
        all.fold(0.0f32, |p, s| p.max(s.abs()))
    };
    (0..channels).map(peak).collect()
}

/// Checks what a sink plays: a tone at -20 dBFS on the channels `on`, and silence on the rest.
fn hears(sink: &str, on: &[usize]) {
    let map = match sink {
        "test.usb" => "AUX0,AUX1,AUX2,AUX3,AUX4,AUX5",
        _ => "FL,FR",
    };
    let heard = heard(sink, map);
    for (channel, peak) in heard.iter().enumerate() {
        let want = if on.contains(&channel) { 0.1 } else { 0.0 };
        assert!((peak - want).abs() < 0.005, "{sink}: {heard:?}, on {on:?}");
    }
}

/// With the card's own "to network" sink made the default output, the speakers' stream once
/// followed it, and what the engine received was sent back to the network. Each stream plays to
/// the output it is for and to no other, whatever is default, comes, goes, or is moved; and only
/// what is routed there is heard, on its own channel.
#[test]
#[ignore = "needs the private PipeWire of scripts/test-pipewire-card.sh"]
fn each_stream_plays_to_its_own_output_and_nowhere_else() {
    on_the_private_pipewire();
    const HDMI: &str = "test.hdmi";
    const USB: &str = "test.usb";
    const SIX: &str = "AUX0 AUX1 AUX2 AUX3 AUX4 AUX5";
    ordinary(SPEAKERS, "Audio/Sink");
    choose("audio.sink", SPEAKERS);
    sink_is(SPEAKERS);
    wide(USB, "Audio/Sink", SIX);
    let outputs = PwSink::open(CARD, 2).expect("the card's outputs");
    let inputs = PwSource::open(CARD, 2).expect("the card's inputs");
    until("the card's nodes are in the graph", || {
        description("anyway_route.inputs").is_some()
    });
    let watch = LinkWatch::start();
    // Known in no order here: both sinks get a block, and the USB one's is asked for.
    let mut look = PwOutputs::new(name());
    let mut all = None;
    until("the outputs are seen", || {
        all = look.look().new.or(all.take());
        all.as_ref().is_some_and(|l| l.outputs.len() == 2)
    });
    let at = all
        .unwrap()
        .outputs
        .iter()
        .position(|o| o.id == USB)
        .unwrap();
    drop(look);
    let block = 2 + at as u8;
    let first = u16::from(block) * 256 + 1;
    // Channel 1 on Speakers 2 alone, channel 2 on the USB device's fifth.
    let plays = Plays::start(1, &[(258, 1), (first + 4, 2)]);
    let usb_node = format!("anyway_route.out.{block}");
    let stays = |what: &str, speakers: &[&str], usb: &[&str]| {
        let now = || (plays_to(SPEAKERS_NODE), plays_to(&usb_node));
        let start = Instant::now();
        while now().0 != speakers || now().1 != usb {
            // What is heard where, and what the system uses: without them a failure tells nothing.
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "not within five seconds: {what}: it is {:?}, the system uses {:?}",
                now(),
                default("audio.sink")
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(now().0, speakers, "{what}, a second later");
        assert_eq!(now().1, usb, "{what}, a second later");
    };
    stays("both play", &[SPEAKERS], &[USB]);
    plays.told(1, true);
    plays.told(block, true);
    hears(SPEAKERS, &[1]);
    hears(USB, &[4]);
    assert_eq!(
        description(SPEAKERS_NODE).as_deref(),
        Some("Anyway Route (studio): Speakers")
    );

    // The card's own sink is made the default output: nothing plays into it.
    choose("audio.sink", "anyway_route.inputs");
    sink_is("anyway_route.inputs");
    std::thread::sleep(Duration::from_millis(1_500));
    stays("the card is the default", &[SPEAKERS], &[USB]);
    choose("audio.sink", SPEAKERS);
    sink_is(SPEAKERS);

    // One goes: silent, and the other plays on. The system uses another meanwhile.
    ordinary(HDMI, "Audio/Sink");
    gone(USB);
    stays("the USB device is gone", &[SPEAKERS], &[]);
    plays.told(block, false);
    hears(SPEAKERS, &[1]);
    wide(USB, "Audio/Sink", SIX);
    stays("it is back", &[SPEAKERS], &[USB]);
    hears(USB, &[4]);
    gone(SPEAKERS);
    std::thread::sleep(Duration::from_millis(2_500));
    stays("the speakers are gone", &[], &[USB]);
    plays.told(1, false);
    ordinary(SPEAKERS, "Audio/Sink");
    stays("they are back", &[SPEAKERS], &[USB]);
    hears(SPEAKERS, &[1]);

    // Somebody picks another output in the system: the speakers go there.
    choose("audio.sink", HDMI);
    sink_is(HDMI);
    stays("another is picked", &[HDMI], &[USB]);
    hears(HDMI, &[1]);

    // A program moves a stream, into the card or elsewhere: it plays where it is shown to.
    let (_, card) = ids("anyway_route.inputs");
    let (_, other) = ids(SPEAKERS);
    for to in [&card, &other].into_iter().cycle().take(10) {
        until("the speakers play", || plays_to(SPEAKERS_NODE) == [HDMI]);
        let (stream, _) = ids(SPEAKERS_NODE);
        tool(
            "pw-metadata",
            &["-n", "default", &stream, "target.object", to, "Spa:Id"],
        );
        std::thread::sleep(Duration::from_millis(300));
        let now = plays_to(SPEAKERS_NODE);
        assert!(now.is_empty() || now == [HDMI], "moved to {now:?}");
    }
    until("it plays on", || plays_to(SPEAKERS_NODE) == [HDMI]);

    drop(plays);
    until("the streams are closed", || {
        plays_to(SPEAKERS_NODE).is_empty() && plays_to(&usb_node).is_empty()
    });
    drop(inputs);
    drop(outputs);
    // Not even for a moment.
    let (seen, out) = watch.seen();
    let of_the_speakers = |(a, _): &&(String, String)| a == SPEAKERS_NODE;
    assert!(
        seen.iter().any(|l| of_the_speakers(&l)),
        "it saw none: {out}"
    );
    for (a, b) in seen {
        if a == SPEAKERS_NODE {
            assert!(b == SPEAKERS || b == HDMI, "the speakers played to {b}");
        } else if a == usb_node {
            assert_eq!(b, USB);
        }
        let card = a.starts_with("anyway_route.") && b.starts_with("anyway_route.");
        assert!(!card, "{a} played into the card");
    }
    for sink in [SPEAKERS, HDMI, USB] {
        gone(sink);
    }
}

/// An output that is gone for a moment, however short: the Speakers play on it again, and on no
/// other, though the system used another meanwhile.
#[test]
#[ignore = "needs the private PipeWire of scripts/test-pipewire-card.sh"]
fn an_output_that_blinks_plays_again() {
    on_the_private_pipewire();
    const HDMI: &str = "test.hdmi";
    ordinary(SPEAKERS, "Audio/Sink");
    ordinary(HDMI, "Audio/Sink");
    choose("audio.sink", SPEAKERS);
    sink_is(SPEAKERS);
    let plays = Plays::start(9, &[(258, 1)]);
    until("plays", || plays_to(SPEAKERS_NODE) == [SPEAKERS]);
    for ms in [0u64, 0, 0, 5, 20, 60, 150, 400, 900, 1_500] {
        std::thread::sleep(Duration::from_secs(2));
        gone(SPEAKERS);
        std::thread::sleep(Duration::from_millis(ms));
        ordinary(SPEAKERS, "Audio/Sink");
        // An older PipeWire may refuse a stream just then: it is asked again after 5 s.
        let began = Instant::now();
        let mut steady = 0;
        while steady < 20 {
            std::thread::sleep(Duration::from_millis(100));
            let to = plays_to(SPEAKERS_NODE);
            assert!(
                !to.iter().any(|t| t != SPEAKERS),
                "gone for {ms} ms: {to:?}"
            );
            steady = if to.is_empty() { 0 } else { steady + 1 };
            let now = lock(&plays.core).output_groups().remove(0);
            let told = format!("{:?}, there: {}, {}", now.state, now.there, now.now);
            assert!(
                began.elapsed() < Duration::from_secs(25),
                "gone for {ms} ms: {told}"
            );
        }
    }
    drop(plays);
    gone(SPEAKERS);
    gone(HDMI);
}

/// A made-up sound card, there while this lives: a device object of PipeWire on a card number no
/// computer has, so that no sound device is opened. It has no profiles of its own.
struct MadeUpCard(std::process::Child, String);

impl MadeUpCard {
    fn new(name: &str) -> MadeUpCard {
        use std::io::Write;
        let mut cli = std::process::Command::new("pw-cli")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            // It names what it doesn't know of the graph.
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let line = format!(
            "create-device spa-device-factory {{ factory.name = api.alsa.pcm.device api.alsa.path = \"hw:99\" device.name = {name} media.class = Audio/Device }}\n"
        );
        let input = cli.stdin.as_mut().unwrap();
        input.write_all(line.as_bytes()).unwrap();
        let mut id = String::new();
        until("the made-up card", || {
            // Each one's "id 40, type ...", then its properties.
            let (out, own) = (tool("pw-cli", &["ls", "Device"]), format!("\"{name}\""));
            for line in out.lines() {
                if let Some((n, _)) = line
                    .trim()
                    .strip_prefix("id ")
                    .and_then(|l| l.split_once(','))
                {
                    id = n.to_string();
                }
                if line.contains("device.name") && line.contains(&own) {
                    return true;
                }
            }
            false
        });
        MadeUpCard(cli, id)
    }

    /// An output of it, which its profile `part` has.
    fn output(&self, name: &str, part: &str) {
        let props = format!(
            "{{ factory.name = support.null-audio-sink node.name = {name} media.class = Audio/Sink \
               object.linger = true audio.position = [ FL FR ] device.id = {} \
               device.profile.name = {part} session.suspend-timeout-seconds = 0 }}",
            self.1
        );
        tool("pw-cli", &["create-node", "adapter", &props]);
    }
}

impl Drop for MadeUpCard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Another profile of one card picked in the sound settings takes the old output away: the
/// Speakers go to the new one. The card itself pulled out: they are silent.
#[test]
#[ignore = "needs the private PipeWire of scripts/test-pipewire-card.sh"]
fn another_profile_of_a_card_is_followed_and_a_card_pulled_out_is_not() {
    on_the_private_pipewire();
    const ANALOG: &str = "test.card.analog";
    const DIGITAL: &str = "test.card.digital";
    ordinary(SPEAKERS, "Audio/Sink");
    let card = MadeUpCard::new("test.card");
    card.output(ANALOG, "analog-stereo");
    choose("audio.sink", ANALOG);
    sink_is(ANALOG);
    let plays = Plays::start(11, &[(258, 1)]);
    until("the first plays", || plays_to(SPEAKERS_NODE) == [ANALOG]);
    gone(ANALOG);
    std::thread::sleep(Duration::from_millis(300));
    card.output(DIGITAL, "hdmi-stereo");
    choose("audio.sink", DIGITAL);
    sink_is(DIGITAL);
    until("the other plays", || plays_to(SPEAKERS_NODE) == [DIGITAL]);
    hears(DIGITAL, &[1]);
    // Pulled out: its output goes, and then it.
    gone(DIGITAL);
    drop(card);
    choose("audio.sink", SPEAKERS);
    sink_is(SPEAKERS);
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        assert!(plays_to(SPEAKERS_NODE).is_empty());
    }
    plays.told(1, false);
    // Plugged in again with another profile: another output, and nothing tells that it is it.
    let card = MadeUpCard::new("test.card");
    card.output(ANALOG, "analog-stereo");
    choose("audio.sink", ANALOG);
    sink_is(ANALOG);
    std::thread::sleep(Duration::from_secs(3));
    assert!(plays_to(SPEAKERS_NODE).is_empty());
    drop(plays);
    for sink in [ANALOG, SPEAKERS] {
        gone(sink);
    }
}
