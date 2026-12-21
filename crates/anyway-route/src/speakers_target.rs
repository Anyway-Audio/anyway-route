// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Which sound output the virtual card's outputs are played to on Linux (the speakers
//! passthrough of `pipewire_card`, Linux with feature `pipewire`): never a node of Route's own.
//!
//! The passthrough used to follow the system's default sink. When a person made the card's own
//! "to network" sink (`anyway_route.inputs`) the default output, WirePlumber linked the
//! passthrough into it: what the engine received was sent back out to the network, and nothing
//! played on the speakers. [`SinkChoice`] picks the sink instead, from what PipeWire's registry
//! and its `default` metadata say:
//!
//! 0. the output a person moved the passthrough to (in the sound settings), while it is
//!    there and until the default output changes;
//! 1. the default output (`default.audio.sink`), when it is not one of Route's own nodes;
//! 2. else the output a person chose (`default.configured.audio.sink`), when it is not Route's
//!    own and is there;
//! 3. else the latest default output that was not Route's own and is still there (the one a
//!    person had before they chose the card's sink);
//! 4. else the best ranked real sink there is (highest `priority.session`, then the oldest);
//! 5. else none: the outputs play nowhere.
//!
//! "Route's own" is any node whose `node.name` begins with [`OURS`]. Kept free of PipeWire so
//! that it is tested everywhere with fakes.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The prefix of every node name Route makes in PipeWire (`anyway_route.inputs`,
/// `anyway_route.outputs`, `anyway_route.speakers`, ...).
pub const OURS: &str = "anyway_route.";

/// The metadata key of the default output WirePlumber has made.
pub const DEFAULT_SINK: &str = "default.audio.sink";
/// The metadata key of the default output a person chose.
pub const CONFIGURED_SINK: &str = "default.configured.audio.sink";

/// The most earlier default outputs remembered.
const HISTORY: usize = 8;

/// Whether the node named `name` is one of Route's own.
pub fn is_ours(name: &str) -> bool {
    name.starts_with(OURS)
}

/// The node name in a default's metadata value, `{ "name": "alsa_output.x" }` (SPA JSON).
pub fn default_name(value: &str) -> Option<String> {
    let after = value.split_once("\"name\"")?.1.trim_start();
    let after = after.strip_prefix([':', '='])?.trim_start();
    let mut chars = after.strip_prefix('"')?.chars();
    let mut name = String::new();
    loop {
        match chars.next()? {
            '"' => break,
            '\\' => name.push(chars.next()?),
            c => name.push(c),
        }
    }
    (!name.is_empty()).then_some(name)
}

/// An `Audio/Sink` node in the graph.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Sink {
    name: String,
    serial: Option<String>,
    priority: i32,
}

/// What is known of the graph's sinks and defaults, and the sink chosen from them.
#[derive(Default, Debug)]
pub struct SinkChoice {
    /// Every `Audio/Sink` node by its global id, Route's own included.
    sinks: BTreeMap<u32, Sink>,
    /// `default.audio.sink`.
    default: Option<String>,
    /// `default.configured.audio.sink`.
    configured: Option<String>,
    /// The default outputs seen that were not Route's own, the latest last.
    history: Vec<String>,
    /// The real sink a person moved the passthrough to, if any.
    moved: Option<String>,
}

impl SinkChoice {
    /// An `Audio/Sink` node came: global `id`, named `name`, with its `object.serial` and
    /// `priority.session`.
    pub fn sink_added(&mut self, id: u32, name: &str, serial: Option<&str>, priority: i32) {
        let sink = Sink {
            name: name.to_string(),
            serial: serial.map(str::to_string),
            priority,
        };
        self.sinks.insert(id, sink);
    }

    /// The global `id` went (a sink or anything else).
    pub fn removed(&mut self, id: u32) {
        self.sinks.remove(&id);
    }

    /// The `default` metadata's `key` on subject 0 is now `value` (`None`: deleted; a `None`
    /// key: every key deleted). Returns whether it was a key the choice reads.
    pub fn default_changed(&mut self, key: Option<&str>, value: Option<&str>) -> bool {
        let name = value.and_then(default_name);
        let slot = match key {
            Some(DEFAULT_SINK) => &mut self.default,
            Some(CONFIGURED_SINK) => &mut self.configured,
            Some(_) => return false,
            None => {
                self.default = None;
                self.configured = None;
                return true;
            }
        };
        // A person's newer choice of default output wins over their move.
        if *slot != name {
            self.moved = None;
        }
        slot.clone_from(&name);
        if let Some(name) = name.filter(|n| !is_ours(n)) {
            self.history.retain(|n| *n != name);
            self.history.push(name);
            if self.history.len() > HISTORY {
                self.history.remove(0);
            }
        }
        true
    }

    /// The `default` metadata went: no defaults are known (the history is kept).
    pub fn defaults_gone(&mut self) {
        self.default = None;
        self.configured = None;
    }

    /// Whether a real (not Route's own) sink named `name` is in the graph.
    fn real(&self, name: &str) -> bool {
        !is_ours(name) && self.sinks.values().any(|s| s.name == name)
    }

    /// The node name of the sink the outputs are to play to, if any (see the module's text).
    pub fn choose(&self) -> Option<&str> {
        let defaults = [
            self.moved.as_deref(),
            self.default.as_deref(),
            self.configured.as_deref(),
        ];
        let remembered = self.history.iter().rev().map(|n| Some(n.as_str()));
        if let Some(name) = defaults
            .into_iter()
            .chain(remembered)
            .flatten()
            .find(|n| self.real(n))
        {
            return Some(name);
        }
        // The best ranked: highest priority, then the lowest id (the oldest).
        self.sinks
            .iter()
            .filter(|(_, s)| !is_ours(&s.name))
            .max_by(|(a_id, a), (b_id, b)| a.priority.cmp(&b.priority).then(b_id.cmp(a_id)))
            .map(|(_, s)| s.name.as_str())
    }

    /// The sink a stream's `target.object` (`by_serial`: an `object.serial` or a node name) or
    /// `target.node` (a global id, or a node name) metadata value names, if it is in the graph.
    pub fn resolve(&self, value: &str, by_serial: bool) -> Option<&str> {
        let value = value.trim().trim_matches('"');
        self.sinks
            .iter()
            .find(|(id, s)| {
                s.name == value
                    || if by_serial {
                        s.serial.as_deref() == Some(value)
                    } else {
                        value.parse() == Ok(**id)
                    }
            })
            .map(|(_, s)| s.name.as_str())
    }

    /// Whether such a value names one of Route's own nodes: a person moved the passthrough
    /// into the card, which is undone.
    pub fn names_ours(&self, value: &str, by_serial: bool) -> bool {
        is_ours(value.trim().trim_matches('"'))
            || self.resolve(value, by_serial).is_some_and(is_ours)
    }

    /// A person moved the passthrough to the sink such a value names: it plays there while
    /// that sink is there and until the default output changes. Returns whether the pick may
    /// have changed (a move into the card, or to no sink in the graph, is not taken).
    pub fn moved_to(&mut self, value: &str, by_serial: bool) -> bool {
        let Some(name) = self.resolve(value, by_serial).filter(|n| !is_ours(n)) else {
            return false;
        };
        let name = name.to_string();
        let changed = self.moved.as_deref() != Some(name.as_str());
        self.moved = Some(name);
        changed
    }
}

/// What to do when PipeWire took the loopback down on its own while its pick stands
/// (WirePlumber 0.4 destroys a stream that says `node.dont-reconnect` when it cannot link it).
#[derive(Debug, PartialEq, Eq)]
pub enum Lost {
    /// Load it again.
    Load,
    /// Loaded again [`Reloads::MOST`] times, each soon after the one before: not again for
    /// now; say so (once).
    GiveUp,
    /// Given up already: nothing.
    Wait,
}

/// How often the loopback was loaded again for one pick: at most [`Reloads::MOST`] times in a
/// row, a row being loads each within [`Reloads::QUIET`] of the one before. A loopback that
/// stayed up that long starts a new row, so take-downs far apart (over the engine's life)
/// never use the limit up; after giving up, the next look a quiet time later tries again.
#[derive(Debug, Default)]
pub struct Reloads {
    count: u32,
    last: Option<Instant>,
    gave_up: bool,
}

impl Reloads {
    /// The most loads again in a row.
    pub const MOST: u32 = 3;
    /// How long a loopback stays up for its row to end.
    pub const QUIET: Duration = Duration::from_secs(10);

    /// Loaded for a new pick at `now`: a new row.
    pub fn fresh(&mut self, now: Instant) {
        *self = Reloads {
            count: 0,
            last: Some(now),
            gave_up: false,
        };
    }

    /// Found taken down at `now`, its pick unchanged.
    pub fn lost(&mut self, now: Instant) -> Lost {
        let quiet = self
            .last
            .is_none_or(|l| now.saturating_duration_since(l) >= Self::QUIET);
        if quiet {
            self.count = 0;
            self.gave_up = false;
        }
        if self.count < Self::MOST {
            self.count += 1;
            self.last = Some(now);
            Lost::Load
        } else if !self.gave_up {
            self.gave_up = true;
            Lost::GiveUp
        } else {
            Lost::Wait
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_again_are_limited_in_a_row_and_the_limit_resets_once_quiet() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut r = Reloads::default();
        r.fresh(at(0));
        // Taken down at once, again and again: three loads, then given up, said once.
        assert_eq!(r.lost(at(100)), Lost::Load);
        assert_eq!(r.lost(at(200)), Lost::Load);
        assert_eq!(r.lost(at(300)), Lost::Load);
        assert_eq!(r.lost(at(400)), Lost::GiveUp);
        assert_eq!(r.lost(at(500)), Lost::Wait);
        // A quiet time later it is tried again.
        assert_eq!(r.lost(at(300 + 10_000)), Lost::Load);

        // Take-downs far apart (the engine's life) never use the limit up.
        let mut r = Reloads::default();
        r.fresh(at(0));
        for i in 1..=10 {
            assert_eq!(r.lost(at(i * 60_000)), Lost::Load, "take-down {i}");
        }

        // A new pick starts a new row.
        let mut r = Reloads::default();
        for ms in [1, 2, 3] {
            assert_eq!(r.lost(at(ms)), Lost::Load);
        }
        assert_eq!(r.lost(at(4)), Lost::GiveUp);
        r.fresh(at(5));
        assert_eq!(r.lost(at(6)), Lost::Load);
    }

    const LAPTOP: &str = "alsa_output.laptop";
    const HDMI: &str = "alsa_output.hdmi";
    const CARD: &str = "anyway_route.inputs";

    fn json(name: &str) -> String {
        format!("{{\"name\":\"{name}\"}}")
    }

    /// A graph with the laptop's speakers (id 40), HDMI (41, ranked lower) and the card's sink
    /// (50), the laptop's speakers the default.
    fn graph() -> SinkChoice {
        let mut c = SinkChoice::default();
        c.sink_added(40, LAPTOP, Some("400"), 1000);
        c.sink_added(41, HDMI, Some("410"), 900);
        c.sink_added(50, CARD, Some("500"), -1);
        c.default_changed(Some(DEFAULT_SINK), Some(&json(LAPTOP)));
        c.default_changed(Some(CONFIGURED_SINK), Some(&json(LAPTOP)));
        c
    }

    #[test]
    fn the_default_output_is_followed_when_it_is_not_ours() {
        let mut c = graph();
        assert_eq!(c.choose(), Some(LAPTOP));
        c.default_changed(Some(DEFAULT_SINK), Some(&json(HDMI)));
        c.default_changed(Some(CONFIGURED_SINK), Some(&json(HDMI)));
        assert_eq!(c.choose(), Some(HDMI));
    }

    #[test]
    fn the_cards_own_sink_as_the_default_keeps_the_output_before_it() {
        // The bug: a person makes "to network" the default output.
        let mut c = graph();
        c.default_changed(Some(DEFAULT_SINK), Some(&json(HDMI)));
        c.default_changed(Some(CONFIGURED_SINK), Some(&json(HDMI)));
        c.default_changed(Some(CONFIGURED_SINK), Some(&json(CARD)));
        c.default_changed(Some(DEFAULT_SINK), Some(&json(CARD)));
        assert_eq!(
            c.choose(),
            Some(HDMI),
            "the previous default, not the best ranked"
        );
        // ... and when that one goes, the latest before it.
        c.removed(41);
        assert_eq!(c.choose(), Some(LAPTOP));
    }

    #[test]
    fn with_no_real_default_known_the_best_ranked_real_sink_is_taken() {
        let mut c = SinkChoice::default();
        c.sink_added(50, CARD, None, 5000);
        c.sink_added(41, HDMI, None, 900);
        c.sink_added(40, LAPTOP, None, 1000);
        c.default_changed(Some(DEFAULT_SINK), Some(&json(CARD)));
        assert_eq!(
            c.choose(),
            Some(LAPTOP),
            "the card's high priority does not count"
        );
        // Equal priorities: the oldest.
        c.sink_added(39, "alsa_output.usb", None, 1000);
        assert_eq!(c.choose(), Some("alsa_output.usb"));
    }

    #[test]
    fn with_only_our_own_sinks_there_is_nowhere_to_play() {
        let mut c = SinkChoice::default();
        assert_eq!(c.choose(), None);
        c.sink_added(50, CARD, None, -1);
        c.sink_added(51, "anyway_route.other", None, 2000);
        c.default_changed(Some(DEFAULT_SINK), Some(&json(CARD)));
        assert_eq!(c.choose(), None);
        // A real sink appears: it is taken.
        c.sink_added(60, LAPTOP, None, 1000);
        assert_eq!(c.choose(), Some(LAPTOP));
        c.removed(60);
        assert_eq!(c.choose(), None);
    }

    #[test]
    fn a_default_that_is_not_in_the_graph_is_passed_over() {
        let mut c = graph();
        c.default_changed(Some(CONFIGURED_SINK), Some(&json("bluez_output.gone")));
        c.default_changed(Some(DEFAULT_SINK), Some(&json(CARD)));
        assert_eq!(c.choose(), Some(LAPTOP));
        // It comes back: it is the person's choice, and is taken.
        c.sink_added(70, "bluez_output.gone", None, 1010);
        assert_eq!(c.choose(), Some("bluez_output.gone"));
    }

    #[test]
    fn deleted_defaults_and_gone_metadata_leave_the_ranking() {
        let mut c = graph();
        c.default_changed(Some(DEFAULT_SINK), None);
        c.default_changed(Some(CONFIGURED_SINK), None);
        assert_eq!(c.choose(), Some(LAPTOP), "remembered");
        c.default_changed(None, None);
        c.defaults_gone();
        c.removed(40);
        assert_eq!(c.choose(), Some(HDMI));
        assert!(!c.default_changed(Some("default.audio.source"), Some(&json(LAPTOP))));
    }

    #[test]
    fn a_move_into_our_own_sink_is_recognised_by_name_serial_or_id() {
        let c = graph();
        assert!(c.names_ours("500", true));
        assert!(c.names_ours("\"anyway_route.inputs\"", true));
        assert!(c.names_ours("50", false));
        assert!(!c.names_ours("400", true));
        assert!(!c.names_ours("40", false));
        assert!(!c.names_ours("-1", true));
        assert!(!c.names_ours(LAPTOP, true));
    }

    #[test]
    fn a_move_to_a_real_sink_is_played_until_the_default_changes_or_it_goes() {
        let mut c = graph();
        assert!(c.moved_to("410", true));
        assert!(!c.moved_to("410", true), "the same move again");
        assert_eq!(c.choose(), Some(HDMI));
        // WirePlumber writes the same default again: the move stays.
        c.default_changed(Some(DEFAULT_SINK), Some(&json(LAPTOP)));
        assert_eq!(c.choose(), Some(HDMI));
        // A person chooses a default output: it wins.
        c.default_changed(Some(CONFIGURED_SINK), Some(&json(CARD)));
        assert_eq!(c.choose(), Some(LAPTOP));
        // A move by id; the sink moved to goes.
        assert!(c.moved_to("41", false));
        assert_eq!(c.choose(), Some(HDMI));
        c.removed(41);
        assert_eq!(c.choose(), Some(LAPTOP));
        // Into the card, to a sink not there, or "-1" (follow the default): not taken.
        assert!(!c.moved_to("500", true));
        assert!(!c.moved_to("999", true));
        assert!(!c.moved_to("-1", false));
        assert_eq!(c.choose(), Some(LAPTOP));
        assert_eq!(c.resolve(LAPTOP, false), Some(LAPTOP));
    }

    #[test]
    fn default_values_are_read_as_pipewire_writes_them() {
        assert_eq!(
            default_name(r#"{"name":"alsa_output.x"}"#).as_deref(),
            Some("alsa_output.x")
        );
        assert_eq!(
            default_name(r#"{ "name": "a\"b" }"#).as_deref(),
            Some("a\"b")
        );
        assert_eq!(
            default_name(r#"{ "name" = "spa" }"#).as_deref(),
            Some("spa")
        );
        assert_eq!(default_name("{}"), None);
        assert_eq!(default_name(r#"{"name":""}"#), None);
        assert_eq!(default_name(r#"{"name":"unterminated"#), None);
    }

    #[test]
    fn route_names_are_ours() {
        assert!(is_ours("anyway_route.inputs"));
        assert!(is_ours("anyway_route.speakers"));
        assert!(!is_ours("alsa_output.pci"));
        assert!(!is_ours("anyway-card"));
    }
}
