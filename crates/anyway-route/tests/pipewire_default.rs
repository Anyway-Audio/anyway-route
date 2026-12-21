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

use anyway_route::pipewire_card::{PwSink, PwSource, SPEAKERS_NODE};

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

/// Makes an ordinary node of `class` named `name`, which stays when pw-cli leaves.
fn ordinary(name: &str, class: &str) {
    let props = format!(
        "{{ factory.name = support.null-audio-sink node.name = {name} media.class = {class} \
           object.linger = true audio.position = [ FL FR ] }}"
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
    let out = tool("pw-cli", &["info", name]);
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
    let master = floats("volume").first().copied().unwrap_or(f32::NAN);
    let soft = floats("softVolumes");
    floats("channelVolumes")
        .into_iter()
        .zip(soft)
        .map(|(v, s)| (master * v, s))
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
struct Player(std::process::Child);

impl Player {
    fn into(target: &str, channels: usize) -> Player {
        let zero = std::fs::File::open("/dev/zero").expect("/dev/zero");
        let child = Command::new("pw-cat")
            .args(["--playback", "--raw", "--format", "f32", "--rate", "48000"])
            .args(["--channels", &channels.to_string(), "--target", target, "-"])
            .stdin(zero)
            .spawn()
            .expect("pw-cat did not run");
        Player(child)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Checks the run is on the private PipeWire of scripts/test-pipewire-card.sh.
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
}

#[test]
#[ignore = "needs the private PipeWire of scripts/test-pipewire-card.sh"]
fn the_card_is_never_the_default_on_its_own_but_can_be_chosen() {
    on_the_private_pipewire();

    // An ordinary sink and source are the defaults; the card comes, and they stay.
    ordinary(SPEAKERS, "Audio/Sink");
    ordinary(MIC, "Audio/Source");
    defaults_are(SPEAKERS, MIC);
    let outputs = PwSink::open(CARD, 2, true).expect("the card's outputs");
    let inputs = PwSource::open(CARD, 2).expect("the card's inputs");
    until(
        "the card's nodes and the speakers' stream are in the graph",
        || {
            description("anyway_route.inputs").is_some()
                && description("anyway_route.outputs").is_some()
                && description(SPEAKERS_NODE).is_some()
        },
    );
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
    assert_eq!(
        description(SPEAKERS_NODE).as_deref(),
        Some("Anyway Route (studio): network to speakers")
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

/// The script's WirePlumber remembers 40 % (0.064 linear, -23.88 dB) for the card's nodes and
/// the speakers' capture side, as a laptop's did for the sink: they are at unity all the same. A person can
/// still turn the "to network" sink down; it stays where they put it while the node is there,
/// and is at unity again when it is made again.
#[test]
#[ignore = "needs the private PipeWire of scripts/test-pipewire-card.sh"]
fn the_card_is_at_unity_gain_whatever_wireplumber_remembers() {
    on_the_private_pipewire();
    ordinary(SPEAKERS, "Audio/Sink");
    let outputs = PwSink::open(CARD, 2, true).expect("the card's outputs");
    let inputs = PwSource::open(CARD, 4).expect("the card's inputs");
    until(
        "the card's nodes and the speakers' stream are in the graph",
        || {
            description("anyway_route.inputs").is_some()
                && description("anyway_route.outputs").is_some()
                && description("anyway_route.speakers.capture").is_some()
        },
    );
    let player = Player::into("anyway_route.inputs", 4);
    volumes_stay("anyway_route.inputs", UNITY, 4);
    volumes_stay("anyway_route.outputs", UNITY, 2);
    volumes_stay("anyway_route.speakers.capture", UNITY, 2);
    // The speakers' playing side is a person's, as any program's sound: remembered by
    // WirePlumber, and at its default, 100 %, the first time.
    volumes_stay(SPEAKERS_NODE, UNITY, 2);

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

/// The nodes the speakers' playing side is linked to.
fn speakers_play_to() -> Vec<String> {
    let mut to: Vec<String> = links()
        .into_iter()
        .filter(|(a, _)| a == SPEAKERS_NODE)
        .map(|(_, b)| b)
        .collect();
    to.sort();
    to.dedup();
    to
}

/// No link joins two of Route's own nodes but the outputs to the speakers' capture side.
fn no_loop() {
    for (a, b) in links() {
        if a.starts_with("anyway_route.") && b.starts_with("anyway_route.") {
            assert_eq!(
                (a.as_str(), b.as_str()),
                ("anyway_route.outputs", "anyway_route.speakers.capture"),
                "a link between the card's own nodes"
            );
        }
    }
}

/// Waits until the speakers play to `sinks` (none: the stream links nowhere), then checks
/// they still do a second later and nothing loops.
fn speakers_stay_on(sinks: &[&str]) {
    let start = Instant::now();
    let mut now = speakers_play_to();
    while now != sinks {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "not within five seconds: the speakers play to {now:?}, not {sinks:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
        now = speakers_play_to();
    }
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(speakers_play_to(), sinks);
    no_loop();
}

/// Waits until the default output is the node named `name`.
fn sink_is(name: &str) {
    until(&format!("the default output is {name}"), || {
        default("audio.sink").as_deref() == Some(name)
    });
}

/// Whether a node named `name` is in the graph.
fn exists(name: &str) -> bool {
    Command::new("pw-cli")
        .args(["info", name])
        .output()
        .is_ok_and(|o| !String::from_utf8_lossy(&o.stderr).contains("unknown global"))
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

/// B-2026-12-21-c: with the card's own "to network" sink made the default output, the
/// speakers' stream followed it, and what the engine received was sent back to the network
/// instead of played. It plays to a real sink whatever the default is, follows sinks coming
/// and going, plays nowhere when there is none, and a move into the card is undone.
#[test]
#[ignore = "needs the private PipeWire of scripts/test-pipewire-card.sh"]
fn the_speakers_never_play_into_the_card_itself() {
    on_the_private_pipewire();
    const HDMI: &str = "test.hdmi";
    ordinary(SPEAKERS, "Audio/Sink");
    sink_is(SPEAKERS);
    let outputs = PwSink::open(CARD, 2, true).expect("the card's outputs");
    let inputs = PwSource::open(CARD, 2).expect("the card's inputs");
    until("the card's nodes are in the graph", || {
        description("anyway_route.inputs").is_some() && description(SPEAKERS_NODE).is_some()
    });
    speakers_stay_on(&[SPEAKERS]);

    // The bug: a person makes the card's sink the default output.
    choose("audio.sink", "anyway_route.inputs");
    sink_is("anyway_route.inputs");
    speakers_stay_on(&[SPEAKERS]);

    // Another sink comes, and the one played to goes: the new one is played to.
    ordinary(HDMI, "Audio/Sink");
    speakers_stay_on(&[SPEAKERS]);
    gone(SPEAKERS);
    speakers_stay_on(&[HDMI]);

    // No real sink: the outputs play nowhere (and not into the card).
    gone(HDMI);
    speakers_stay_on(&[]);
    assert!(!exists(SPEAKERS_NODE), "no stream with nowhere to play");

    // One comes back: it is played to.
    ordinary(SPEAKERS, "Audio/Sink");
    speakers_stay_on(&[SPEAKERS]);

    // A person moves the stream into the card, as the sound settings do: undone.
    let (stream, _) = ids(SPEAKERS_NODE);
    let (_, card) = ids("anyway_route.inputs");
    tool(
        "pw-metadata",
        &["-n", "default", &stream, "target.object", &card, "Spa:Id"],
    );
    speakers_stay_on(&[SPEAKERS]);
    // ... and to another real output: kept.
    ordinary(HDMI, "Audio/Sink");
    let (_, hdmi) = ids(HDMI);
    tool(
        "pw-metadata",
        &["-n", "default", &stream, "target.object", &hdmi, "Spa:Id"],
    );
    speakers_stay_on(&[HDMI]);

    // The person chooses the first real output as the default again: their move is kept, as
    // any program's.
    choose("audio.sink", SPEAKERS);
    sink_is(SPEAKERS);
    speakers_stay_on(&[HDMI]);

    drop(inputs);
    drop(outputs);
    gone(SPEAKERS);
    gone(HDMI);
}
