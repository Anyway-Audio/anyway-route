// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The machine's sound outputs on PipeWire ([`crate::outputs`] on Linux, feature `pipewire`).
//!
//! A thread of its own reads PipeWire's registry: every `Audio/Sink` but Route's own, with its
//! channels, and the default output from the `default` metadata. An output is known by its
//! `node.name`, which stays the same when it is unplugged and plugged in again. Each one that is
//! opened is a stream of its own that renders a mixer ([`crate::pipewire_card`]), told to play to
//! that output and never to another.
//!
//! Moved all the same, by a program that writes PipeWire's metadata, a stream is not followed: the
//! routing page says where it plays, and it must be true. The move is taken back.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use ::pipewire as pw;
use anyway_route_core::patch::SPEAKERS_BLOCK;
use pw::spa;

use crate::outputs::{Ask, Look, Looked, Open, System, SystemCard, SystemOutput};
use crate::pipewire_card::{Name, PlayTo, PwSink, Side};
use crate::sink::Sink;

/// The prefix of every node name Route makes in PipeWire (`anyway_route.inputs`,
/// `anyway_route.outputs`, `anyway_route.speakers`, ...).
pub const OURS: &str = "anyway_route.";
/// The name of the stream that plays to the Speakers.
pub const SPEAKERS_NODE: &str = "anyway_route.speakers";
/// The metadata key of the default output.
const DEFAULT_SINK: &str = "default.audio.sink";
/// How long until PipeWire is asked for again when it isn't running, or went.
const AGAIN: Duration = Duration::from_secs(2);
/// The most channels of one output: PipeWire's own limit.
const MOST_CHANNELS: usize = 64;

/// The name of the stream that plays to the output of `block`.
pub fn node_name(block: u8) -> String {
    match block {
        SPEAKERS_BLOCK => SPEAKERS_NODE.to_string(),
        block => format!("{OURS}out.{block}"),
    }
}

/// The node name in a default's metadata value, `{ "name": "alsa_output.x" }` (SPA JSON).
fn default_name(value: &str) -> Option<String> {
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

/// The SPA positions named in `audio.position`, `[ FL, FR ]`; None if one is not known here.
fn places(words: &str) -> Option<Vec<u32>> {
    use spa::sys::*;
    let words = words.trim().trim_start_matches('[').trim_end_matches(']');
    let names = words.split([',', ' ']).map(|w| w.trim_matches('"'));
    names
        .filter(|w| !w.is_empty())
        .map(|w| {
            if let Some(n) = w.strip_prefix("AUX") {
                let n = n.parse::<u32>().ok().filter(|n| *n < 64)?;
                return Some(SPA_AUDIO_CHANNEL_START_Aux + n);
            }
            Some(match w {
                "MONO" => SPA_AUDIO_CHANNEL_MONO,
                "FL" => SPA_AUDIO_CHANNEL_FL,
                "FR" => SPA_AUDIO_CHANNEL_FR,
                "FC" => SPA_AUDIO_CHANNEL_FC,
                "LFE" => SPA_AUDIO_CHANNEL_LFE,
                "SL" => SPA_AUDIO_CHANNEL_SL,
                "SR" => SPA_AUDIO_CHANNEL_SR,
                "FLC" => SPA_AUDIO_CHANNEL_FLC,
                "FRC" => SPA_AUDIO_CHANNEL_FRC,
                "RC" => SPA_AUDIO_CHANNEL_RC,
                "RL" => SPA_AUDIO_CHANNEL_RL,
                "RR" => SPA_AUDIO_CHANNEL_RR,
                _ => return None,
            })
        })
        .collect()
}

/// An output's channels: how many, and which positions where those are known.
fn channels(count: Option<&str>, position: Option<&str>) -> (usize, Vec<u32>) {
    let known = position.and_then(places).unwrap_or_default();
    let count = count.and_then(|c| c.trim().parse::<usize>().ok());
    // One that says neither plays stereo, as PipeWire takes it (an AirPlay device, say).
    let count = count.unwrap_or(if known.is_empty() { 2 } else { known.len() });
    let count = count.clamp(1, MOST_CHANNELS);
    let known = if known.len() == count {
        known
    } else {
        Vec::new()
    };
    (count, known)
}

/// A card's port for sound out of it (a socket, or the speaker inside).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Port {
    /// The outputs of the card that play through it, by their `card.profile.device`.
    parts: Vec<u32>,
    /// PipeWire says that nothing is plugged into it. Not where it doesn't know.
    unplugged: bool,
}

/// The port that a card's `EnumRoute` says; None for one of its inputs.
fn port(pod: &spa::pod::Pod) -> Option<Port> {
    use spa::pod::{deserialize::PodDeserializer, Value, ValueArray};
    let (_, value) = PodDeserializer::deserialize_any_from(pod.as_bytes()).ok()?;
    let Value::Object(object) = value else {
        return None;
    };
    let of = |key: u32| {
        let property = object.properties.iter().find(|p| p.key == key);
        property.map(|p| &p.value)
    };
    let is = |key: u32, id: u32| of(key) == Some(&Value::Id(spa::utils::Id(id)));
    let Some(Value::ValueArray(ValueArray::Int(parts))) = of(spa::sys::SPA_PARAM_ROUTE_devices)
    else {
        return None;
    };
    let out = is(
        spa::sys::SPA_PARAM_ROUTE_direction,
        spa::sys::SPA_DIRECTION_OUTPUT,
    );
    out.then(|| Port {
        parts: parts
            .iter()
            .filter_map(|p| u32::try_from(*p).ok())
            .collect(),
        unplugged: is(
            spa::sys::SPA_PARAM_ROUTE_available,
            spa::sys::SPA_PARAM_AVAILABILITY_no,
        ),
    })
}

/// A card's outputs with nothing plugged in: every port they play through says so.
fn unplugged(ports: &[Port]) -> Vec<u32> {
    let mut all: Vec<u32> = ports.iter().flat_map(|p| &p.parts).copied().collect();
    all.sort_unstable();
    all.dedup();
    all.retain(|part| {
        let mut its = ports.iter().filter(|p| p.parts.contains(part));
        its.all(|p| p.unplugged)
    });
    all
}

/// What the watching thread and the engine share.
#[derive(Default)]
struct Seen {
    look: Look,
    /// The channels' positions of each output.
    places: BTreeMap<String, Vec<u32>>,
    told: Looked,
}

impl Seen {
    fn is_now(&mut self, look: Look, places: BTreeMap<String, Vec<u32>>) {
        self.told.take_in(&self.look, look.clone());
        (self.look, self.places) = (look, places);
    }
}

fn seen(shared: &Mutex<Seen>) -> MutexGuard<'_, Seen> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The machine's sound outputs, watched until dropped.
pub struct PwOutputs {
    name: Name,
    seen: Arc<Mutex<Seen>>,
    quit: Option<pw::channel::Sender<Tell>>,
    thread: Option<JoinHandle<()>>,
}

/// What wakes the watching thread.
enum Tell {
    Quit,
    /// Something it reads changed.
    Look,
}

impl PwOutputs {
    /// `name`: what the engine's card is called, which each stream's name begins with.
    pub fn new(name: Name) -> PwOutputs {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let (quit, told) = pw::channel::channel();
        let (shared, wake) = (seen.clone(), quit.clone());
        let thread = std::thread::Builder::new()
            .name("route-outputs".into())
            .spawn(move || watch(&shared, &wake, told));
        PwOutputs {
            name,
            seen,
            quit: Some(quit),
            thread: thread.ok(),
        }
    }
}

impl Drop for PwOutputs {
    fn drop(&mut self) {
        if let Some(quit) = self.quit.take() {
            let _ = quit.send(Tell::Quit);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl System for PwOutputs {
    fn look(&mut self) -> Looked {
        let mut seen = seen(&self.seen);
        // PipeWire tells of each change as it comes: every look is a new one.
        seen.told.count += 1;
        seen.told.take()
    }

    fn open(&self) -> Open {
        let (name, shared) = (self.name.clone(), self.seen.clone());
        Arc::new(move |ask: &Ask| {
            let mixed = ask.block == SPEAKERS_BLOCK;
            // The Speakers are stereo, whatever they play on; PipeWire mixes for the output.
            let channels = if mixed { 2 } else { usize::from(ask.channels) };
            let places = match mixed {
                true => None,
                false => seen(&shared).places.get(&ask.id).cloned(),
            };
            let to = PlayTo {
                node: node_name(ask.block),
                target: ask.id.clone(),
                mixed,
                places: places.unwrap_or_default(),
            };
            let title = format!("{}: {}", name(), ask.name);
            PwSink::on(Side::Play(to), &title, channels).map(|s| Box::new(s) as Box<dyn Sink>)
        })
    }
}

/// Watches until told to quit; PipeWire gone, there is no output, until it is back.
fn watch(
    shared: &Arc<Mutex<Seen>>,
    wake: &pw::channel::Sender<Tell>,
    told: pw::channel::Receiver<Tell>,
) {
    pw::init();
    let mut told = Some(told);
    loop {
        let (left, quit) = match told.take() {
            Some(told) => session(shared, wake, told),
            None => return,
        };
        told = left;
        let mut now = seen(shared);
        if now.look != Look::default() {
            now.is_now(Look::default(), BTreeMap::new());
        }
        drop(now);
        if quit {
            return;
        }
    }
}

/// One connection to PipeWire, until it is lost or the thread is to quit (true).
fn session(
    shared: &Arc<Mutex<Seen>>,
    wake: &pw::channel::Sender<Tell>,
    told: pw::channel::Receiver<Tell>,
) -> (Option<pw::channel::Receiver<Tell>>, bool) {
    let Ok(mainloop) = pw::main_loop::MainLoopRc::new(None) else {
        return (Some(told), false);
    };
    let connected = pw::context::ContextRc::new(&mainloop, None).and_then(|c| c.connect_rc(None));
    let core = connected.ok();
    let registry = core.as_ref().and_then(|c| c.get_registry_rc().ok());
    let state = Rc::new(RefCell::new(Graph::default()));
    let quit = Rc::new(Cell::new(false));
    let on = mainloop.clone();
    let attached = {
        let (mainloop, quit) = (mainloop.clone(), quit.clone());
        let (state, shared) = (state.clone(), shared.clone());
        told.attach(on.loop_(), move |tell| match tell {
            Tell::Quit => {
                quit.set(true);
                mainloop.quit();
            }
            Tell::Look => state.borrow_mut().publish(&shared),
        })
    };
    if let (Some(core), Some(registry)) = (core, registry) {
        let lost = mainloop.clone();
        let (synced, wake_synced) = (state.clone(), wake.clone());
        let _core = core
            .add_listener_local()
            .error(move |id, _, _, _| {
                if id == pw::core::PW_ID_CORE {
                    lost.quit();
                }
            })
            .done(move |id, seq| {
                let mut graph = synced.borrow_mut();
                if id == pw::core::PW_ID_CORE && graph.waiting == Some(seq) {
                    graph.waiting = None;
                    let _ = wake_synced.send(Tell::Look);
                }
            })
            .register();
        let _registry = listen(&state, &registry, &core, wake);
        state.borrow_mut().waiting = core.sync(0).ok();
        mainloop.run();
        // The proxies before their connection.
        *state.borrow_mut() = Graph::default();
    }
    if !quit.get() {
        // Not at once again; told to quit meanwhile, it does.
        let began = std::time::Instant::now();
        while let Some(left) = AGAIN.checked_sub(began.elapsed()).filter(|_| !quit.get()) {
            mainloop.loop_().iterate(pw::loop_::Timeout::Finite(left));
        }
    }
    (Some(attached.deattach()), quit.get())
}

/// A sound output of the graph, with its proxy and the listener of what it says of itself.
struct Output {
    out: SystemOutput,
    /// The global id of the card it is of.
    card: Option<u32>,
    places: Vec<u32>,
    _node: Option<(pw::node::Node, pw::node::NodeListener)>,
}

/// A sound card of the graph.
struct Card {
    /// Its serial number, which no other object gets, or its global id where there is none.
    serial: String,
    ports: Vec<Port>,
    _device: Option<(pw::device::Device, pw::device::DeviceListener)>,
}

/// What is known of PipeWire's graph.
#[derive(Default)]
struct Graph {
    outputs: BTreeMap<u32, Output>,
    cards: BTreeMap<u32, Card>,
    default: Option<String>,
    metadata: Option<(u32, pw::metadata::Metadata, pw::metadata::MetadataListener)>,
    /// The global ids of the engine's own streams.
    streams: BTreeSet<u32>,
    /// The outputs that went since the last look was told, though one may be back by then.
    went: Vec<String>,
    /// Moves of those to take back: the stream and the key.
    moved: Vec<(u32, String)>,
    /// The core's answer that ends the first burst: nothing is told before it.
    waiting: Option<spa::utils::result::AsyncSeq>,
}

impl Graph {
    fn publish(&mut self, shared: &Mutex<Seen>) {
        if let Some((_, metadata, _)) = &self.metadata {
            for (stream, key) in std::mem::take(&mut self.moved) {
                eprintln!(
                    "a sound stream of the engine was moved to another output by a program: the move is taken back (route to that output on the page)"
                );
                metadata.set_property(stream, &key, None, None);
            }
        }
        if self.waiting.is_some() {
            return;
        }
        let outputs = self.outputs.values();
        let of_card = |o: &Output| SystemOutput {
            card: o
                .card
                .and_then(|c| Some(self.cards.get(&c)?.serial.clone())),
            ..o.out.clone()
        };
        let cards = self.cards.values().map(|c| SystemCard {
            id: c.serial.clone(),
            unplugged: unplugged(&c.ports),
        });
        let look = Look {
            outputs: outputs.clone().map(of_card).collect(),
            cards: cards.collect(),
            default: self.default.clone(),
        };
        let mut seen = seen(shared);
        seen.told.went.append(&mut self.went);
        if seen.look != look {
            let places = outputs.map(|o| (o.out.id.clone(), o.places.clone()));
            let places = places.collect();
            seen.is_now(look, places);
        }
    }

    /// The `default` metadata's `key` of `subject` is now `value`. Whether that matters.
    fn property(&mut self, subject: u32, key: Option<&str>, value: Option<&str>) -> bool {
        if subject == pw::core::PW_ID_CORE {
            match key {
                Some(DEFAULT_SINK) => self.default = value.and_then(default_name),
                None => self.default = None,
                Some(_) => return false,
            }
            return true;
        }
        let moves = matches!(key, Some("target.object" | "target.node"));
        if !moves || value.is_none() || !self.streams.contains(&subject) {
            return false;
        }
        self.moved
            .push((subject, key.unwrap_or_default().to_string()));
        true
    }
}

/// Listens to the registry: the outputs, the engine's own streams and the `default` metadata.
fn listen(
    state: &Rc<RefCell<Graph>>,
    registry: &pw::registry::RegistryRc,
    core: &pw::core::CoreRc,
    wake: &pw::channel::Sender<Tell>,
) -> pw::registry::Listener {
    let (came, went) = (state.clone(), state.clone());
    let (weak, core) = (registry.downgrade(), core.clone());
    let (wake_came, wake_went) = (wake.clone(), wake.clone());
    registry
        .add_listener_local()
        .global(move |global| {
            let (Some(props), Some(registry)) = (global.props, weak.upgrade()) else {
                return;
            };
            match global.type_ {
                pw::types::ObjectType::Node => {
                    let name = props.get("node.name").unwrap_or_default();
                    if name.starts_with(OURS) {
                        came.borrow_mut().streams.insert(global.id);
                        // PipeWire 0.3.65 tells a client of an object's metadata only once the
                        // client has spoken since the object came.
                        let _ = core.sync(0);
                        return;
                    }
                    if props.get("media.class") != Some("Audio/Sink") || name.is_empty() {
                        return;
                    }
                    let priority = props
                        .get("priority.session")
                        .or_else(|| props.get("priority.driver"));
                    let said = props.get("node.description").filter(|d| !d.is_empty());
                    let (count, places) =
                        channels(props.get("audio.channels"), props.get("audio.position"));
                    let out = SystemOutput {
                        id: name.to_string(),
                        name: said.unwrap_or(name).to_string(),
                        channels: count as u16,
                        priority: priority.and_then(|p| p.parse().ok()).unwrap_or(0),
                        ..SystemOutput::default()
                    };
                    let card = props.get("device.id").and_then(|d| d.parse().ok());
                    // The registry gives few of its properties, and not its channels.
                    let bound = registry.bind::<pw::node::Node, _>(global).ok();
                    let bound = bound.map(|node| {
                        let (told, wake) = (Rc::downgrade(&came), wake_came.clone());
                        let id = global.id;
                        let listener = node
                            .add_listener_local()
                            .info(move |info| {
                                let (Some(graph), Some(props)) = (told.upgrade(), info.props())
                                else {
                                    return;
                                };
                                let part = props.get("card.profile.device");
                                if let (Some(graph), Some(part)) = (told.upgrade(), part) {
                                    let mut graph = graph.borrow_mut();
                                    let output = graph.outputs.get_mut(&id);
                                    let part = part.parse().ok();
                                    if let Some(o) = output.filter(|o| o.out.part != part) {
                                        o.out.part = part;
                                        let _ = wake.send(Tell::Look);
                                    }
                                }
                                let count = props.get("audio.channels");
                                let position = props.get("audio.position");
                                if count.is_none() && position.is_none() {
                                    // Something else of it changed, or it never says.
                                    return;
                                }
                                let mut graph = graph.borrow_mut();
                                if let Some(output) = graph.outputs.get_mut(&id) {
                                    let (count, places) = channels(count, position);
                                    output.out.channels = count as u16;
                                    output.places = places;
                                    let _ = wake.send(Tell::Look);
                                }
                            })
                            .register();
                        (node, listener)
                    });
                    let mut graph = came.borrow_mut();
                    // Told only once it has said how many channels it has: within a round trip.
                    graph.waiting = core.sync(0).ok();
                    let _node = bound;
                    let output = Output {
                        out,
                        card,
                        places,
                        _node,
                    };
                    graph.outputs.insert(global.id, output);
                }
                pw::types::ObjectType::Device
                    if props.get("media.class") == Some("Audio/Device") =>
                {
                    let serial = props.get("object.serial").map(str::to_string);
                    let bound = registry.bind::<pw::device::Device, _>(global).ok();
                    let bound = bound.map(|device| {
                        let (told, wake) = (Rc::downgrade(&came), wake_came.clone());
                        let id = global.id;
                        let listener = device
                            .add_listener_local()
                            .param(move |_, _, index, _, pod| {
                                let Some(graph) = told.upgrade() else {
                                    return;
                                };
                                let mut graph = graph.borrow_mut();
                                if let Some(card) = graph.cards.get_mut(&id) {
                                    if index == 0 {
                                        card.ports.clear();
                                    }
                                    card.ports.extend(pod.and_then(port));
                                    let _ = wake.send(Tell::Look);
                                }
                            })
                            .register();
                        device.subscribe_params(&[spa::param::ParamType::EnumRoute]);
                        (device, listener)
                    });
                    let mut graph = came.borrow_mut();
                    graph.waiting = core.sync(0).ok();
                    let card = Card {
                        serial: serial.unwrap_or_else(|| global.id.to_string()),
                        ports: Vec::new(),
                        _device: bound,
                    };
                    graph.cards.insert(global.id, card);
                }
                pw::types::ObjectType::Metadata
                    if props.get("metadata.name") == Some("default")
                        && came.borrow().metadata.is_none() =>
                {
                    let Ok(metadata) = registry.bind::<pw::metadata::Metadata, _>(global) else {
                        return;
                    };
                    let (told, wake) = (Rc::downgrade(&came), wake_came.clone());
                    let listener = metadata
                        .add_listener_local()
                        .property(move |subject, key, _, value| {
                            let graph = told.upgrade();
                            if graph.is_some_and(|g| g.borrow_mut().property(subject, key, value)) {
                                let _ = wake.send(Tell::Look);
                            }
                            0
                        })
                        .register();
                    let mut graph = came.borrow_mut();
                    graph.metadata = Some((global.id, metadata, listener));
                    graph.waiting = core.sync(0).ok();
                }
                _ => {}
            }
        })
        .global_remove(move |id| {
            let mut graph = went.borrow_mut();
            graph.streams.remove(&id);
            let gone = graph.outputs.remove(&id);
            graph.went.extend(gone.iter().map(|o| o.out.id.clone()));
            let card = graph.cards.remove(&id);
            if graph.metadata.as_ref().is_some_and(|(m, _, _)| *m == id) {
                // The session manager went: which output is used is not known for now.
                graph.metadata = None;
                graph.default = None;
            }
            drop(graph);
            drop((gone, card));
            let _ = wake_went.send(Tell::Look);
        })
        .register()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_default_is_read_from_its_metadata() {
        let name = |v| default_name(v);
        assert_eq!(
            name(r#"{"name":"alsa_output.x"}"#).as_deref(),
            Some("alsa_output.x")
        );
        assert_eq!(name(r#"{ "name": "a\"b" }"#).as_deref(), Some("a\"b"));
        for none in ["", "{}", r#"{"name":""}"#, r#"{"name":"#, "null"] {
            assert_eq!(name(none), None, "{none}");
        }
    }

    /// A port as a card says it (the shape read on a laptop with a socket for headphones).
    fn said(direction: u32, devices: &[i32], available: Option<u32>) -> Option<Port> {
        use spa::pod::{serialize::PodSerializer, Object, Pod, Property, Value, ValueArray};
        let id = |id: u32| Value::Id(spa::utils::Id(id));
        let mut properties = vec![
            Property::new(spa::sys::SPA_PARAM_ROUTE_index, Value::Int(3)),
            Property::new(spa::sys::SPA_PARAM_ROUTE_direction, id(direction)),
            Property::new(
                spa::sys::SPA_PARAM_ROUTE_devices,
                Value::ValueArray(ValueArray::Int(devices.to_vec())),
            ),
        ];
        let available = available.map(id);
        properties.extend(available.map(|a| Property::new(spa::sys::SPA_PARAM_ROUTE_available, a)));
        let object = Value::Object(Object {
            type_: spa::sys::SPA_TYPE_OBJECT_ParamRoute,
            id: spa::sys::SPA_PARAM_EnumRoute,
            properties,
        });
        let bytes = PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &object);
        let bytes = bytes.unwrap().0.into_inner();
        port(Pod::from_bytes(&bytes).unwrap())
    }

    #[test]
    fn what_has_nothing_plugged_in_is_told_by_the_cards_ports() {
        use spa::sys::*;
        let (out, no) = (SPA_DIRECTION_OUTPUT, SPA_PARAM_AVAILABILITY_no);
        let (yes, unknown) = (SPA_PARAM_AVAILABILITY_yes, SPA_PARAM_AVAILABILITY_unknown);
        let ports = |all: &[(u32, &[i32], Option<u32>)]| {
            let said = all
                .iter()
                .filter_map(|(d, devices, a)| said(*d, devices, *a));
            unplugged(&said.collect::<Vec<_>>())
        };
        // A speaker, a microphone, and headphones pulled out.
        let speaker: (u32, &[i32], _) = (out, &[0], Some(unknown));
        let mic: (u32, &[i32], _) = (SPA_DIRECTION_INPUT, &[1], Some(no));
        assert_eq!(ports(&[speaker, mic, (out, &[3], Some(no))]), [3]);
        // Not known is not "nothing".
        for says in [Some(yes), Some(unknown), None] {
            assert!(ports(&[speaker, mic, (out, &[3], says)]).is_empty());
        }
        // Speaker and headphones of one output.
        assert!(ports(&[speaker, (out, &[0], Some(no))]).is_empty());
        assert_eq!(
            ports(&[(out, &[4, 5], Some(no)), (out, &[5], Some(yes))]),
            [4]
        );
        assert!(ports(&[]).is_empty());
    }

    #[test]
    fn an_outputs_channels_are_read_as_it_says_them() {
        use spa::sys::*;
        let (fl, fr) = (SPA_AUDIO_CHANNEL_FL, SPA_AUDIO_CHANNEL_FR);
        assert_eq!(channels(Some("2"), Some("[ FL, FR ]")), (2, vec![fl, fr]));
        assert_eq!(channels(None, Some("FL,FR")), (2, vec![fl, fr]));
        let aux = SPA_AUDIO_CHANNEL_START_Aux;
        assert_eq!(
            channels(Some("2"), Some("[ AUX0 AUX1 ]")),
            (2, vec![aux, aux + 1])
        );
        // One not known, or not as many as it has: by their count alone.
        assert_eq!(channels(Some("3"), Some("[ FL FR TFC ]")), (3, vec![]));
        assert_eq!(channels(Some("18"), Some("[ FL FR ]")), (18, vec![]));
        assert_eq!(channels(None, None), (2, vec![]));
        assert_eq!(channels(Some("0"), None), (1, vec![]));
        assert_eq!(channels(Some("9999"), None), (64, vec![]));
    }
}
