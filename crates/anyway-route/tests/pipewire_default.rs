// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The virtual sound card on a PipeWire and WirePlumber of its own (Linux, feature `pipewire`):
//! the card's nodes say which way their sound goes, WirePlumber never makes them the default
//! output or input on its own, and a person can still choose them.
//!
//! Ignored by `cargo test`: it makes nodes and changes defaults, so it runs only on a private
//! PipeWire, which `scripts/test-pipewire-card.sh` starts (no sound devices, a state directory
//! of its own) and names in `ANYWAY_ROUTE_PRIVATE_PIPEWIRE`. It never runs on the session of
//! the person running the tests.

#![cfg(all(target_os = "linux", feature = "pipewire"))]

use std::process::Command;
use std::time::{Duration, Instant};

use anyway_route::pipewire_card::{PwSink, PwSource, SPEAKERS_NODE};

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

#[test]
#[ignore = "needs the private PipeWire of scripts/test-pipewire-card.sh"]
fn the_card_is_never_the_default_on_its_own_but_can_be_chosen() {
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
