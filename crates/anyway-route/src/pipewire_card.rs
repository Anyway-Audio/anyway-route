// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The system's virtual sound card on Linux: two nodes in PipeWire, which every program on the
//! machine sees as a sound device (Linux, feature `pipewire`).
//!
//! - The engine's **outputs** are an `Audio/Source` ("Anyway Route (*engine name*): from
//!   network" among the inputs in the system's sound settings): programs record what the
//!   engine plays there. The engine's mixer
//!   is rendered in the node's `process` callback, as a sound device's callback renders it.
//! - The engine's **inputs** are an `Audio/Sink` ("Anyway Route (*engine name*): to network"
//!   among the outputs): programs play to it, and what they play is written to a capture buffer the sends read, as a sound
//!   device's input is.
//!
//! Each is a `pw_stream` on a thread of its own that owns every PipeWire object it makes, and
//! takes it down when the sink or the source is dropped (the engine drops and opens it again
//! when a person changes the count). Neither drives the graph: they follow its driver (the
//! machine's sound card, or PipeWire's own when there is none), and PipeWire converts between
//! the graph's rate and theirs, 48 kHz. A direction with no channels has no node. Neither is
//! made the default output or input by WirePlumber on its own ([`SESSION_PRIORITY`]); a
//! person may choose either. Both are at unity gain each time they are made: WirePlumber
//! keeps no volume for them (`state.restore-props = false`).
//!
//! The outputs are rendered through a [`Guard`], which holds them back 5 ms (the card's delay is
//! that much more), so that a feed that breaks off or jumps (a cable pulled or plugged in, a new
//! PTP leader) fades out and in rather than popping (see [`crate::declick`]).
//!
//! **To the speakers.** By default the outputs are also played to a sound output of the
//! machine, as the engine played before it had a card: PipeWire's loopback module, loaded in
//! the outputs' own context once their node is in the graph, records the first two outputs
//! (one, for a card of one) and plays them as a stream named `anyway_route.speakers` ("Anyway
//! Route (*engine name*): network to speakers"). It never plays to one of Route's own nodes:
//! the outputs' thread watches PipeWire's registry and its `default` metadata, picks the sink
//! ([`crate::speakers_target`]: the default output when it is not the card's own "to network"
//! sink, else the one before it, else the best ranked real sink) and names it in the stream's
//! `target.object`, with `node.dont-fallback`, so that WirePlumber never falls back to the
//! default output (which may be the card's sink: what the engine received would be sent back
//! to the network). When the pick changes (the default output changes, a sink comes or goes)
//! the loopback is loaded again for the new one; with no real sink it is not loaded, and the
//! log says so once. The stream follows the default output a person chooses; the sound settings cannot
//! move it by itself (PipeWire's PulseAudio server refuses that for a stream that says
//! `node.dont-reconnect`). Moved in PipeWire's own metadata (`pw-metadata`) it goes to that output
//! (the engine sees the move and loads the loopback again for it), but not into the card: such a move is undone, and the loopback loaded afresh. The loopback is loaded in a context of its own (see
//! `Module`). It goes with the outputs' node (it is taken
//! down first, so it never falls back to another source). Its capture side is at unity gain
//! as the card's nodes are; its playing side's volume is a person's, which WirePlumber
//! remembers, 100 % at first. The engine renders once; programs recording the outputs are
//! not affected. `anyway-route run --no-speakers` leaves it out.
//!
//! Neither of the card's nodes is linked by WirePlumber on its own (they are not connected
//! with `AUTOCONNECT`), so the only link the engine makes is outputs to the loopback's capture
//! side (which is kept on the outputs) and its playing side to a real sink.
//!
//! Not the card bridge's `PwCard` (anyway-card-bridge): that card drives its graph from the
//! network's clock through the bridge's own passes and line, which Route's engine, built on a
//! mixer and capture buffers, does not have.

use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::BTreeSet;
use std::ffi::CString;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use ::pipewire as pw;
use anyway_stream::capture::{self, CaptureWriter};
use anyway_stream::net::local_now_ns;
use anyway_stream_audio::mixer::Mixer;
use anyway_stream_audio::{AddError, FeedConfig, FeedId, PlayerStats};
use pw::properties::properties;
use pw::spa;

use crate::card::{Count, NO_OUTPUTS};
use crate::declick::Guard;
use crate::levels::{InputPoint, Levels};
use crate::mixer_front::MixerFront;
use crate::runner::SinkOpener;
use crate::sink::Sink;
use crate::source::{SendFeed, SoundSource, SourceOpener};
use crate::speakers_target::{Lost, Reloads, SinkChoice};

/// The card's rate: PipeWire converts to and from the graph's.
pub const RATE: u32 = 48_000;
/// The cycle the nodes ask for (asked, not forced): 256 frames, 5.3 ms.
const LATENCY_FRAMES: u32 = 256;
/// How long the node's thread has to make it before the open is given up.
const MADE_WAIT: Duration = Duration::from_secs(5);
/// Frames in the capture buffer: two seconds.
const CAPTURE_FRAMES: usize = RATE as usize * 2;
/// The most frames one callback hands over (a cycle of 8192 at most, PipeWire's own limit).
const MOST_FRAMES: usize = 8192;

/// What the node's thread and its owner share: the last failure.
#[derive(Default)]
struct Trouble(Mutex<Option<String>>);

impl Trouble {
    fn set(&self, why: String) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
    }
    fn get(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// A node on its thread: stops it and waits for it when dropped.
struct Node {
    quit: Option<pw::channel::Sender<()>>,
    thread: Option<JoinHandle<()>>,
    trouble: Arc<Trouble>,
}

impl Drop for Node {
    fn drop(&mut self) {
        if let Some(quit) = self.quit.take() {
            let _ = quit.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Which node.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    /// The engine's outputs: an `Audio/Source` programs record from.
    Outputs,
    /// The engine's inputs: an `Audio/Sink` programs play to.
    Inputs,
}

/// What a node's `process` callback does with its buffers.
enum Work {
    /// Renders the mixer into them, through its click guard.
    Render(Box<Mixer>, Box<Guard>),
    /// Writes them to the capture buffer.
    Capture(CaptureWriter),
}

/// The session priority of both nodes: below every ordinary device's (ALSA's are in the
/// thousands, and a sink that sets none, as AirPlay's or a null sink, has 0 in WirePlumber
/// 0.5 and -1 in WirePlumber 0.4), so that WirePlumber never makes the card the default output
/// or input on its own, whichever came first. WirePlumber ranks the nodes it may pick by
/// `priority.session` (0.5: by `priority.driver` where that is unset), and between equals
/// takes the older one: at 0 (on 0.5) or -1 (on 0.4), a card made before such a sink was
/// picked over it. A person can still choose the card by hand: a chosen node is ranked above
/// every priority. (`node.dont-fallback` is no help here: WirePlumber reads it only when it
/// links a stream, not when it picks a default.)
pub const SESSION_PRIORITY: i32 = -2;

/// What the sound settings call the node of `side`, for a card named `name`: which way its
/// sound goes.
fn description(side: Side, name: &str) -> String {
    match side {
        Side::Outputs => format!("{name}: from network"),
        Side::Inputs => format!("{name}: to network"),
    }
}

/// The properties of a node: its class, its names, its priority, the cycle it asks for, and
/// that WirePlumber keeps no volume for it ([`RESTORE_PROPS`]).
fn node_props(side: Side, name: &str, channels: usize) -> pw::properties::PropertiesBox {
    let (class, node) = match side {
        Side::Outputs => ("Audio/Source", "anyway_route.outputs"),
        Side::Inputs => ("Audio/Sink", "anyway_route.inputs"),
    };
    let description = description(side, name);
    properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Duplex",
        *pw::keys::MEDIA_CLASS => class,
        *pw::keys::NODE_NAME => node,
        *pw::keys::NODE_DESCRIPTION => description.as_str(),
        "node.nick" => description.as_str(),
        *pw::keys::PRIORITY_SESSION => SESSION_PRIORITY.to_string(),
        *pw::keys::PRIORITY_DRIVER => SESSION_PRIORITY.to_string(),
        *pw::keys::NODE_LATENCY => format!("{LATENCY_FRAMES}/{RATE}"),
        "node.rate" => format!("1/{RATE}"),
        *pw::keys::NODE_ALWAYS_PROCESS => "true",
        *pw::keys::AUDIO_CHANNELS => channels.to_string(),
        RESTORE_PROPS => "false",
        NO_RESTORE_04 => "1",
        NO_SUSPEND => "0",
    }
}

/// Never suspended by WirePlumber: 0 turns its idle timer off. WirePlumber 0.4.13's
/// `suspend-node.lua` keeps the timer of a node that goes away and suspends it when the timer
/// fires, and crashes: seen on Debian 12 with a test sink taken away within 5 s of going
/// idle. A card node taken away so (a count changed, the engine stopped) could do the same;
/// the card's nodes always process, so suspending them saves nothing.
const NO_SUSPEND: &str = "session.suspend-timeout-seconds";

/// For WirePlumber 0.4, which reads no `state.restore-props = false` (its `restore-stream.lua`
/// compares the property, a string, with Lua's `false`): its volume store keeps only device
/// nodes with no `device.routes` (or 0), whose volumes it does not otherwise keep; a node
/// that says it has routes is left alone, neither given a volume nor remembered.
/// WirePlumber 0.5's `node/state-stream.lua` passes such nodes over the same way, which
/// [`RESTORE_PROPS`] already does there. The card's nodes have no device, so no device-route
/// handling reads it; PipeWire does not.
const NO_RESTORE_04: &str = "device.routes";

/// The node property that tells WirePlumber 0.5 (`node/state-stream.lua`) neither to give a
/// node the volume it remembers for it, nor its default one, nor to remember what a person
/// sets: the card's nodes are at unity gain (1.0, 0 dB) each time they are made, as a sound
/// card's digital path is, which is PipeWire's own default. Without it WirePlumber gave the
/// "to network" sink the volume it remembered for it (on one laptop 40 %, -23.88 dB: every
/// send was that much quieter). A person may still change it in the sound settings while the
/// node is there; it is at unity again when the node is made again. (Setting the volume from
/// here once the node is in the graph does not do instead: WirePlumber sets it later.)
/// WirePlumber 0.4 reads it wrongly: see [`NO_RESTORE_04`].
const RESTORE_PROPS: &str = "state.restore-props";

/// The oldest PipeWire the outputs are played to the speakers on: 0.3.64, the first with
/// `target.object` (Debian 12 has 0.3.65).
const SPEAKERS_SINCE: (u32, u32, u32) = (0, 3, 64);

/// A PipeWire version, "1.6.12" or "0.3.65", as three numbers.
fn version(words: &str) -> Option<(u32, u32, u32)> {
    let mut parts = words.trim().split('.').map(|p| {
        p.chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse::<u32>()
            .ok()
    });
    let major = parts.next()??;
    let minor = parts.next().flatten().unwrap_or(0);
    let micro = parts.next().flatten().unwrap_or(0);
    Some((major, minor, micro))
}

/// The name of the loopback's stream that plays the outputs to the speakers.
pub const SPEAKERS_NODE: &str = "anyway_route.speakers";

/// `words` as a string of SPA JSON (PipeWire's module arguments), quoted and escaped.
fn spa_string(words: &str) -> String {
    let mut out = String::with_capacity(words.len() + 2);
    out.push('"');
    for c in words.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The speakers passthrough of a card of `channels` outputs named `name` (see the module's
/// text).
struct Speakers {
    name: String,
    channels: usize,
}

/// The arguments of PipeWire's loopback module that plays a card of `channels` outputs, named
/// `name`, to the sink named `target`: its first two outputs as left and right (its one as
/// mono). The capture side takes only the card's outputs node, and is never moved to another
/// source (not at first, not when the node goes); WirePlumber keeps no volume for it, so it
/// copies at unity (WirePlumber 0.4 reads no `state.restore-props = false`, so the engine
/// puts it back at unity itself whenever it is not, see [`Watch`]: on every version, so a
/// person's change to it in the sound settings is undone too; it is an internal path). The playing side goes only to `target`, never
/// to the default output, which may be the card's own sink: `node.dont-fallback` (WirePlumber
/// 0.5: it waits for `target`, `node.linger`, rather than destroying it) and
/// `node.dont-reconnect` (WirePlumber 0.4 has no `node.dont-fallback`: without it, once
/// `target` went, it linked the stream to the default output until the engine took it down;
/// with it, it destroys the stream instead, and the engine loads the loopback again for its
/// next pick) and `node.dont-move` (WirePlumber 0.5 links a moved stream that says
/// `node.dont-reconnect` to the new target beside the old one, and leaves both when the move is
/// undone). WirePlumber neither moves it nor restores a target for it
/// (`state.restore-target`): a person's move is followed by the engine (see
/// [`crate::speakers_target`]). Its volume is a person's, as any program's sound is:
/// WirePlumber gives it its default (100 %) at first and remembers what a person sets. Both
/// sides linger.
#[doc(hidden)]
pub fn speakers_args(name: &str, channels: usize, target: &str) -> String {
    let (capture, playback) = match channels {
        1 => ("[ MONO ]", "[ MONO ]"),
        2 => ("[ FL FR ]", "[ FL FR ]"),
        _ => ("[ AUX0 AUX1 ]", "[ FL FR ]"),
    };
    let wide = channels.min(2);
    let description = spa_string(&format!("{name}: network to speakers"));
    let target = spa_string(target);
    format!(
        "{{ node.description = {description} \
           capture.props = {{ node.name = \"anyway_route.speakers.capture\" \
             target.object = \"anyway_route.outputs\" node.target = \"anyway_route.outputs\" \
             node.dont-reconnect = true state.restore-props = false \
             node.dont-fallback = true node.dont-move = true node.linger = true \
             stream.dont-remix = true audio.channels = {wide} audio.position = {capture} }} \
           playback.props = {{ node.name = \"{SPEAKERS_NODE}\" media.role = \"Music\" \
             target.object = {target} node.dont-fallback = true node.linger = true \
             node.dont-reconnect = true node.dont-move = true state.restore-target = false \
             audio.channels = {wide} audio.position = {playback} }} }}"
    )
}

/// The node's format: 32-bit float at [`RATE`], `channels` wide (front left and right for two,
/// mono for one, auxiliary channels otherwise).
fn format_pod(channels: usize) -> Result<Vec<u8>, String> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(RATE);
    info.set_channels(channels as u32);
    let mut places = [0u32; spa::param::audio::MAX_CHANNELS];
    for (index, place) in places.iter_mut().take(channels).enumerate() {
        *place = position(channels, index);
    }
    info.set_position(places);
    let object = spa::pod::Object {
        type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    };
    spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &spa::pod::Value::Object(object),
    )
    .map(|(cursor, _)| cursor.into_inner())
    .map_err(|e| format!("the format could not be written: {e:?}"))
}

/// The SPA position of channel `index` of `channels`.
fn position(channels: usize, index: usize) -> u32 {
    match (channels, index) {
        (1, _) => spa::sys::SPA_AUDIO_CHANNEL_MONO,
        (2, 0) => spa::sys::SPA_AUDIO_CHANNEL_FL,
        (2, _) => spa::sys::SPA_AUDIO_CHANNEL_FR,
        (_, i) => spa::sys::SPA_AUDIO_CHANNEL_START_Aux + i as u32,
    }
}

/// Starts a node's thread, and waits until the node is made (or not).
fn start(
    side: Side,
    name: &str,
    channels: usize,
    work: Work,
    speakers: Option<Speakers>,
) -> Result<Node, String> {
    let trouble = Arc::new(Trouble::default());
    let (made_tx, made_rx) = std::sync::mpsc::channel::<Result<pw::channel::Sender<()>, String>>();
    let (name, kept) = (name.to_string(), trouble.clone());
    let thread = std::thread::Builder::new()
        .name("anyway-pipewire-card".into())
        .spawn(move || run(side, &name, channels, work, speakers, kept, made_tx))
        .map_err(|e| format!("the card's thread could not be started: {e}"))?;
    match made_rx.recv_timeout(MADE_WAIT) {
        Ok(Ok(quit)) => Ok(Node {
            quit: Some(quit),
            thread: Some(thread),
            trouble,
        }),
        Ok(Err(why)) => {
            let _ = thread.join();
            Err(why)
        }
        Err(_) => Err("PipeWire did not answer in 5 s".into()),
    }
}

/// The node's thread: makes the stream, runs PipeWire's loop until told to quit, then takes the
/// stream down (the loopback to the speakers first, if any; then the stream disconnected, its
/// listener dropped, then the stream). `speakers`: the passthrough, whose loopback is loaded
/// once the node is in the graph and the sink to play to is known (see [`Watch`]).
fn run(
    side: Side,
    name: &str,
    channels: usize,
    work: Work,
    speakers: Option<Speakers>,
    trouble: Arc<Trouble>,
    made: std::sync::mpsc::Sender<Result<pw::channel::Sender<()>, String>>,
) {
    pw::init();
    let said = |why: String| {
        let _ = made.send(Err(why));
    };
    let mainloop = match pw::main_loop::MainLoopRc::new(None) {
        Ok(m) => m,
        Err(e) => return said(format!("PipeWire's loop could not be made: {e}")),
    };
    let context = match pw::context::ContextRc::new(&mainloop, None) {
        Ok(c) => c,
        Err(e) => return said(format!("PipeWire's context could not be made: {e}")),
    };
    let core = match context.connect_rc(None) {
        Ok(c) => c,
        Err(e) => return said(format!("PipeWire is not running for this user ({e})")),
    };
    // The speakers passthrough's state, and how the callbacks that change it ask the loop to
    // look at it again.
    let watch = speakers.map(|plan| Rc::new(RefCell::new(Watch::new(plan))));
    let (poke_tx, poke_rx) = pw::channel::channel::<Poke>();
    // PipeWire stopping (or restarting) is told as an error on the core: the engine then drops
    // the card and opens it again, which waits until PipeWire is back.
    let lost = trouble.clone();
    let (synced, poke) = (watch.clone(), poke_tx.clone());
    let _core_listener = core
        .add_listener_local()
        .error(move |id, _, res, message| {
            if id == pw::core::PW_ID_CORE {
                lost.set(format!("PipeWire: {message} ({res})"));
            }
        })
        .done(move |id, seq| {
            let Some(watch) = &synced else { return };
            let mut w = watch.borrow_mut();
            if id == pw::core::PW_ID_CORE && w.waiting == Some(seq) {
                w.waiting = None;
                let _ = poke.send(Poke::Look);
            }
        })
        .register();
    let stream =
        match pw::stream::StreamBox::new(&core, "anyway-route", node_props(side, name, channels)) {
            Ok(s) => s,
            Err(e) => return said(format!("the PipeWire node could not be made: {e}")),
        };
    let stride = 4 * channels;
    let mut scratch = vec![0f32; MOST_FRAMES * channels];
    let mut work = work;
    let failed = trouble.clone();
    let quitting = Arc::new(AtomicBool::new(false));
    let leaving = quitting.clone();
    // The loopback to the speakers is loaded from the loop, not from the stream's callback,
    // once the node is in the graph (so that its capture side finds it at once).
    let load_tx = poke_tx.clone();
    let mut to_load = watch.is_some();
    let listener = stream
        .add_local_listener_with_user_data(())
        .state_changed(move |_, _, _, state| match state {
            pw::stream::StreamState::Error(words) => failed.set(format!("PipeWire: {words}")),
            pw::stream::StreamState::Unconnected if !quitting.load(Ordering::Relaxed) => {
                failed.set("PipeWire took the card's node away".into())
            }
            pw::stream::StreamState::Paused | pw::stream::StreamState::Streaming if to_load => {
                to_load = false;
                let _ = load_tx.send(Poke::InGraph);
            }
            _ => {}
        })
        .process(move |stream, _| {
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let requested = buffer.requested() as usize;
            let Some(data) = buffer.datas_mut().first_mut() else {
                return;
            };
            match &mut work {
                Work::Render(mixer, guard) => {
                    let frames = match data.data() {
                        Some(bytes) => {
                            let room = bytes.len() / stride;
                            let want = if requested == 0 {
                                LATENCY_FRAMES as usize
                            } else {
                                requested
                            };
                            let frames = room.min(want).min(MOST_FRAMES);
                            let block = &mut scratch[..frames * channels];
                            // The block plays a cycle from now, as PipeWire's adapter hands it on.
                            let ahead = frames as i64 * 1_000_000_000 / i64::from(RATE);
                            guard.render(mixer, block, local_now_ns() + ahead, ahead);
                            for (out, sample) in
                                bytes.as_chunks_mut::<4>().0.iter_mut().zip(block.iter())
                            {
                                *out = sample.to_le_bytes();
                            }
                            frames
                        }
                        None => 0,
                    };
                    let chunk = data.chunk_mut();
                    *chunk.offset_mut() = 0;
                    *chunk.stride_mut() = stride as i32;
                    *chunk.size_mut() = (frames * stride) as u32;
                }
                Work::Capture(writer) => {
                    let (offset, size) =
                        (data.chunk().offset() as usize, data.chunk().size() as usize);
                    let Some(bytes) = data.data().and_then(|d| d.get(offset..offset + size)) else {
                        return;
                    };
                    let mut n = 0;
                    for (b, sample) in bytes.as_chunks::<4>().0.iter().zip(scratch.iter_mut()) {
                        *sample = f32::from_le_bytes(*b);
                        n += 1;
                    }
                    let frames = n / channels;
                    if frames == 0 {
                        return;
                    }
                    // Its first frame was played a cycle ago.
                    let behind = frames as i64 * 1_000_000_000 / i64::from(RATE);
                    writer.write(&scratch[..frames * channels], local_now_ns() - behind);
                }
            }
        })
        .register();
    let listener = match listener {
        Ok(l) => l,
        Err(e) => return said(format!("the PipeWire node could not be listened to: {e}")),
    };
    let format = match format_pod(channels) {
        Ok(f) => f,
        Err(e) => return said(e),
    };
    let Some(pod) = spa::pod::Pod::from_bytes(&format) else {
        return said("the format does not read".into());
    };
    let direction = match side {
        Side::Outputs => spa::utils::Direction::Output,
        Side::Inputs => spa::utils::Direction::Input,
    };
    let mut params = [pod];
    if let Err(e) = stream.connect(
        direction,
        None,
        pw::stream::StreamFlags::MAP_BUFFERS | pw::stream::StreamFlags::RT_PROCESS,
        &mut params,
    ) {
        return said(format!("the PipeWire node could not be connected: {e}"));
    }
    let (quit_tx, quit_rx) = pw::channel::channel::<()>();
    let stopper = mainloop.clone();
    let _attached = quit_rx.attach(mainloop.loop_(), move |()| stopper.quit());
    let loopback = Rc::new(Loopback::default());
    // The registry, read for the sinks and the default metadata (speakers only).
    let registry = match &watch {
        Some(w) => match core.get_registry_rc() {
            Ok(r) => Some(r),
            Err(e) => {
                eprintln!("the card's outputs are not played to the speakers: PipeWire's registry could not be read ({e})");
                w.borrow_mut().broken = true;
                None
            }
        },
        None => None,
    };
    let _registry_listener = match (&watch, &registry) {
        (Some(w), Some(r)) => Some(watch_registry(w, r, &core, &poke_tx)),
        _ => None,
    };
    if let (Some(w), Some(_)) = (&watch, &registry) {
        // The first pick waits for the registry's first burst of globals.
        w.borrow_mut().waiting = core.sync(0).ok();
    }
    let (loaded, on_loop, looked) = (loopback.clone(), mainloop.clone(), watch.clone());
    let _poked = poke_rx.attach(mainloop.loop_(), move |poke| {
        if let Some(watch) = &looked {
            let mut w = watch.borrow_mut();
            if matches!(poke, Poke::InGraph) {
                w.in_graph = true;
            }
            w.settle(&loaded, &on_loop);
        }
    });
    if made.send(Ok(quit_tx)).is_err() {
        return;
    }
    mainloop.run();
    loopback.unload();
    if let Some(w) = &watch {
        w.borrow_mut().metadata = None;
    }
    leaving.store(true, Ordering::Relaxed);
    let _ = stream.disconnect();
    drop(listener);
    drop(stream);
}

/// The name of the loopback's stream that records the outputs.
const CAPTURE_NODE: &str = "anyway_route.speakers.capture";

/// A `Props` param of `channels` channels at unity gain, unmuted.
fn unity_pod(channels: usize) -> Result<Vec<u8>, String> {
    use spa::pod::{Object, Property, Value, ValueArray};
    let object = Object {
        type_: spa::utils::SpaTypes::ObjectParamProps.as_raw(),
        id: spa::param::ParamType::Props.as_raw(),
        properties: vec![
            Property::new(spa::sys::SPA_PROP_volume, Value::Float(1.0)),
            Property::new(spa::sys::SPA_PROP_mute, Value::Bool(false)),
            Property::new(
                spa::sys::SPA_PROP_channelVolumes,
                Value::ValueArray(ValueArray::Float(vec![1.0; channels])),
            ),
        ],
    };
    spa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &Value::Object(object),
    )
    .map(|(cursor, _)| cursor.into_inner())
    .map_err(|e| format!("the volume could not be written: {e:?}"))
}

/// The channels of a `Props` param, if it is off unity gain (a volume or a channel's volume
/// not 1.0, or muted).
fn off_unity(param: &spa::pod::Pod) -> Option<usize> {
    use spa::pod::{Value, ValueArray};
    let (_, Value::Object(object)) =
        spa::pod::deserialize::PodDeserializer::deserialize_any_from(param.as_bytes()).ok()?
    else {
        return None;
    };
    let near = |v: f32| (v - 1.0).abs() < 1e-6;
    let mut channels = None;
    let mut off = false;
    for p in &object.properties {
        match (p.key, &p.value) {
            (spa::sys::SPA_PROP_volume, Value::Float(v)) => off |= !near(*v),
            (spa::sys::SPA_PROP_mute, Value::Bool(m)) => off |= *m,
            (spa::sys::SPA_PROP_channelVolumes, Value::ValueArray(ValueArray::Float(v))) => {
                off |= !v.iter().all(|v| near(*v));
                channels = Some(v.len());
            }
            _ => {}
        }
    }
    channels.filter(|_| off)
}

/// What the callbacks of the outputs' thread tell its loop about the speakers.
enum Poke {
    /// The outputs' node is in the graph.
    InGraph,
    /// Something the pick reads changed: look again.
    Look,
}

/// The speakers passthrough on the outputs' thread: what is known of the graph's sinks and
/// defaults, and which sink the loopback plays to. Changed only on that thread (by the
/// registry's, the metadata's and the core's callbacks), and acted on from its loop
/// ([`Watch::settle`]).
struct Watch {
    plan: Speakers,
    choice: SinkChoice,
    /// The global ids of the loopbacks' playing sides (by their name, [`SPEAKERS_NODE`]).
    streams: BTreeSet<u32>,
    /// Whether the outputs' node is in the graph.
    in_graph: bool,
    /// The core sync the first pick waits for (the registry's first burst of globals, then
    /// the default metadata's values), if any.
    waiting: Option<spa::utils::result::AsyncSeq>,
    /// The `default` metadata: its global id, its proxy and its listener.
    metadata: Option<(u32, pw::metadata::Metadata, pw::metadata::MetadataListener)>,
    /// Moves of a playing side into the card to undo: its id and the key.
    undo: Vec<(u32, &'static str)>,
    /// The loopback's capture side: its global id, its proxy and the listener of its volume.
    capture: Option<(u32, pw::node::Node, pw::node::NodeListener)>,
    /// The capture side is off unity gain (WirePlumber 0.4 gave it a volume it remembers):
    /// how many channels to put back at 1.0.
    capture_off: Option<usize>,
    /// How often the loopback was loaded again for the same pick after PipeWire took it
    /// down ([`Reloads`]).
    again: Reloads,
    /// The sink the loopback was loaded for, if any.
    playing_to: Option<String>,
    /// Whether the log has said there is no real sink (said once, until there is one).
    told_none: bool,
    /// The loopback cannot be loaded here (an old PipeWire): not tried again.
    broken: bool,
}

impl Watch {
    fn new(plan: Speakers) -> Watch {
        Watch {
            plan,
            choice: SinkChoice::default(),
            streams: BTreeSet::new(),
            in_graph: false,
            waiting: None,
            metadata: None,
            undo: Vec::new(),
            capture: None,
            capture_off: None,
            again: Reloads::default(),
            playing_to: None,
            told_none: false,
            broken: false,
        }
    }

    /// Undoes moves into the card and puts the capture side back at unity, then, once the
    /// node is in the graph and the first burst is read, loads the loopback again if the pick
    /// changed (or takes it down if there is none). A loopback PipeWire took down on its own
    /// (WirePlumber 0.4 destroys the playing side when it cannot link it) is loaded again for
    /// the same pick, [`Reloads::MOST`] times in a row at most (said once when it gives up).
    fn settle(&mut self, loopback: &Loopback, mainloop: &pw::main_loop::MainLoopRc) {
        if let (Some(channels), Some((_, node, _))) = (self.capture_off.take(), &self.capture) {
            match unity_pod(channels) {
                Ok(pod) => match spa::pod::Pod::from_bytes(&pod) {
                    Some(pod) => node.set_param(spa::param::ParamType::Props, 0, pod),
                    None => eprintln!("the speakers' capture side: the volume does not read"),
                },
                Err(why) => eprintln!("the speakers' capture side: {why}"),
            }
        }
        if let Some((_, metadata, _)) = &self.metadata {
            for (subject, key) in std::mem::take(&mut self.undo) {
                eprintln!(
                    "the card's outputs are not played into the card itself: the move is undone"
                );
                metadata.set_property(subject, key, None, None);
                // Loaded afresh: a link a session manager made into the card meanwhile goes
                // with the stream, whatever it would have done with it.
                self.playing_to = None;
            }
        }
        if !self.in_graph || self.waiting.is_some() || self.broken {
            return;
        }
        let want = self.choice.choose().map(str::to_string);
        let now = std::time::Instant::now();
        if want == self.playing_to {
            if want.is_none() || loopback.loaded() {
                return;
            }
            match self.again.lost(now) {
                Lost::Load => {}
                Lost::GiveUp => {
                    eprintln!(
                        "the card's outputs are not played to the speakers for now: PipeWire took the stream down {} times in a row (tried again on the next change, {} s from now at the soonest)",
                        Reloads::MOST + 1,
                        Reloads::QUIET.as_secs()
                    );
                    return;
                }
                Lost::Wait => return,
            }
        } else {
            self.again.fresh(now);
        }
        loopback.unload();
        self.playing_to = None;
        let Some(target) = want else {
            if !self.told_none {
                eprintln!(
                    "the card's outputs are not played to the speakers: there is no sound output but the card's own"
                );
                self.told_none = true;
            }
            return;
        };
        let args = speakers_args(&self.plan.name, self.plan.channels, &target);
        match loopback.load(mainloop, &args) {
            Ok(()) => {
                eprintln!("the card's outputs are played to the sound output {target}");
                self.told_none = false;
                self.playing_to = Some(target);
            }
            Err(why) => {
                eprintln!("the card's outputs are not played to the speakers: {why}");
                self.broken = true;
            }
        }
    }
}

/// Watches the registry for `watch`: the `Audio/Sink` nodes, the loopbacks' playing sides and
/// the `default` metadata (bound when it comes, its values waited for by a core sync). Each
/// change pokes the loop.
fn watch_registry(
    watch: &Rc<RefCell<Watch>>,
    registry: &pw::registry::RegistryRc,
    core: &pw::core::CoreRc,
    poke: &pw::channel::Sender<Poke>,
) -> pw::registry::Listener {
    let (came, went) = (watch.clone(), watch.clone());
    let (weak, core) = (registry.downgrade(), core.clone());
    let (poke_came, poke_went) = (poke.clone(), poke.clone());
    registry
        .add_listener_local()
        .global(move |global| {
            let Some(props) = global.props else { return };
            match global.type_ {
                pw::types::ObjectType::Node => {
                    let name = props.get("node.name").unwrap_or_default();
                    let mut w = came.borrow_mut();
                    if props.get("media.class") == Some("Audio/Sink") {
                        let priority = props
                            .get("priority.session")
                            .or_else(|| props.get("priority.driver"))
                            .and_then(|p| p.parse().ok())
                            .unwrap_or(0);
                        w.choice
                            .sink_added(global.id, name, props.get("object.serial"), priority);
                    } else if name == CAPTURE_NODE {
                        // Kept at unity gain (WirePlumber 0.4 gives it what it remembers).
                        let Some(registry) = weak.upgrade() else {
                            return;
                        };
                        let Ok(node) = registry.bind::<pw::node::Node, _>(global) else {
                            return;
                        };
                        let (told, poke) = (Rc::downgrade(&came), poke_came.clone());
                        let listener = node
                            .add_listener_local()
                            .param(move |_, id, _, _, param| {
                                let off = param.filter(|_| id == spa::param::ParamType::Props);
                                if let (Some(n), Some(watch)) =
                                    (off.and_then(off_unity), told.upgrade())
                                {
                                    watch.borrow_mut().capture_off = Some(n);
                                    let _ = poke.send(Poke::Look);
                                }
                            })
                            .register();
                        node.subscribe_params(&[spa::param::ParamType::Props]);
                        w.capture = Some((global.id, node, listener));
                        return;
                    } else if name != SPEAKERS_NODE {
                        return;
                    }
                    if name == SPEAKERS_NODE {
                        w.streams.insert(global.id);
                        // PipeWire 0.3.65 tells a client of metadata about an object only
                        // once the client has spoken since the object came
                        // (pw_impl_client_check_permissions answers -ESTALE before; found in
                        // a Debian 12 run): a round trip, so that a person's move of this
                        // stream is heard.
                        let _ = core.sync(0);
                    }
                }
                pw::types::ObjectType::Metadata
                    if props.get("metadata.name") == Some("default") =>
                {
                    if came.borrow().metadata.is_some() {
                        return;
                    }
                    let Some(registry) = weak.upgrade() else {
                        return;
                    };
                    let Ok(metadata) = registry.bind::<pw::metadata::Metadata, _>(global) else {
                        return;
                    };
                    let (told, poke) = (Rc::downgrade(&came), poke_came.clone());
                    let listener = metadata
                        .add_listener_local()
                        .property(move |subject, key, _, value| {
                            if let Some(watch) = told.upgrade() {
                                metadata_changed(
                                    &mut watch.borrow_mut(),
                                    subject,
                                    key,
                                    value,
                                    &poke,
                                );
                            }
                            0
                        })
                        .register();
                    let mut w = came.borrow_mut();
                    w.metadata = Some((global.id, metadata, listener));
                    // The first pick waits for the metadata's values too.
                    if w.waiting.is_some() {
                        w.waiting = core.sync(0).ok();
                    }
                }
                _ => return,
            }
            let _ = poke_came.send(Poke::Look);
        })
        .global_remove(move |id| {
            let mut w = went.borrow_mut();
            w.choice.removed(id);
            w.streams.remove(&id);
            if w.capture.as_ref().is_some_and(|(c, _, _)| *c == id) {
                w.capture = None;
            }
            if w.metadata.as_ref().is_some_and(|(m, _, _)| *m == id) {
                w.metadata = None;
                w.choice.defaults_gone();
            }
            let _ = poke_went.send(Poke::Look);
        })
        .register()
}

/// The `default` metadata's `key` of `subject` is now `value`: a default output (subject 0),
/// or a move of a loopback's playing side: undone if it is into one of Route's own sinks,
/// else followed.
fn metadata_changed(
    w: &mut Watch,
    subject: u32,
    key: Option<&str>,
    value: Option<&str>,
    poke: &pw::channel::Sender<Poke>,
) {
    let changed = if subject == pw::core::PW_ID_CORE {
        w.choice.default_changed(key, value)
    } else if w.streams.contains(&subject) {
        let key = match key {
            Some("target.object") => "target.object",
            Some("target.node") => "target.node",
            _ => return,
        };
        let Some(value) = value else { return };
        let by_serial = key == "target.object";
        if w.choice.names_ours(value, by_serial) {
            w.undo.push((subject, key));
            true
        } else {
            // A person's move to a real sink: the loopback is loaded again for it
            // (WirePlumber does not move a stream that says `node.dont-reconnect`).
            w.choice.moved_to(value, by_serial)
        }
    } else {
        false
    };
    if changed {
        let _ = poke.send(Poke::Look);
    }
}

/// A loaded loopback module, the context of its own it is loaded in, and the hook PipeWire
/// tells through when it is destroyed (by us, or on its own, as when its stream is destroyed
/// under it).
///
/// Its own context, not the node's: in a context that is already connected the module uses
/// that connection, adds two listeners to it, and never removes them when it is destroyed
/// (`impl_destroy` in PipeWire's module-loopback.c, 0.3.65 to 1.6, removes them only from a
/// connection it made itself): the node's connection then held freed memory, read on the next
/// error of the connection or when it is closed (and touched each time the loopback was
/// loaded again). In a context of its own, with no connection, the module makes its own
/// connection and closes it, its listeners with it, when it is destroyed.
struct Module {
    /// The module; null once destroyed.
    module: Cell<*mut pw::sys::pw_impl_module>,
    /// In the module's listener list while the module lives.
    hook: UnsafeCell<spa::sys::spa_hook>,
    /// The module's context: dropped after the module is destroyed.
    _context: pw::context::ContextRc,
}

/// The module's events: only its destruction is listened to.
static MODULE_EVENTS: pw::sys::pw_impl_module_events = pw::sys::pw_impl_module_events {
    version: pw::sys::PW_VERSION_IMPL_MODULE_EVENTS,
    destroy: Some(module_destroyed),
    free: None,
    initialized: None,
    registered: None,
};

/// The module is being destroyed: it is not to be destroyed again.
unsafe extern "C" fn module_destroyed(data: *mut std::ffi::c_void) {
    // SAFETY: `data` is the `Module` the hook was added with, boxed, and freed only after its
    // module is destroyed (see `Loopback::unload`).
    let module = unsafe { &*data.cast::<Module>() };
    module.module.set(std::ptr::null_mut());
}

/// PipeWire's loopback module, loaded on a node's loop to play the outputs to the speakers.
#[derive(Default)]
struct Loopback(Cell<Option<std::ptr::NonNull<Module>>>);

impl Loopback {
    /// Loads `libpipewire-module-loopback` with `args` in a context of its own on `mainloop`
    /// (as `pw-loopback` does; see [`Module`]).
    /// Not on a PipeWire older than [`SPEAKERS_SINCE`], whose session managers may not keep
    /// the capture side on the card (`target.object`, `node.dont-fallback`), and could play
    /// the default source (a microphone) instead.
    fn load(&self, mainloop: &pw::main_loop::MainLoopRc, args: &str) -> Result<(), String> {
        self.unload();
        // SAFETY: pw_get_library_version returns a static NUL-terminated string (or null,
        // checked), which is copied at once.
        let running = unsafe {
            let v = pw::sys::pw_get_library_version();
            (!v.is_null()).then(|| std::ffi::CStr::from_ptr(v).to_string_lossy().into_owned())
        };
        let (major, minor, micro) = SPEAKERS_SINCE;
        match running.as_deref().and_then(version) {
            Some(v) if v >= SPEAKERS_SINCE => {}
            _ => {
                return Err(format!(
                    "PipeWire {} is older than {major}.{minor}.{micro}, which this needs",
                    running.as_deref().unwrap_or("of an unknown version")
                ))
            }
        }
        let name = c"libpipewire-module-loopback";
        let args = CString::new(args).map_err(|_| "its arguments hold a NUL".to_string())?;
        let context = pw::context::ContextRc::new(mainloop, None)
            .map_err(|e| format!("a PipeWire context could not be made for it: {e}"))?;
        // SAFETY: the context is alive (held here, then by the `Module`) and on this thread,
        // the only one that uses it; both strings are NUL-terminated and outlive the call, which copies
        // them; no properties are given (null is allowed).
        let module = unsafe {
            pw::sys::pw_context_load_module(
                context.as_raw_ptr(),
                name.as_ptr(),
                args.as_ptr(),
                std::ptr::null_mut(),
            )
        };
        if module.is_null() {
            return Err(format!(
                "PipeWire's loopback module could not be loaded ({})",
                std::io::Error::last_os_error()
            ));
        }
        let boxed = Box::into_raw(Box::new(Module {
            module: Cell::new(module),
            // SAFETY: a zeroed spa_hook is the unlinked hook spa_hook_list_append expects.
            hook: UnsafeCell::new(unsafe { std::mem::zeroed() }),
            _context: context,
        }));
        // SAFETY: `module` is alive (just loaded, on this thread); the hook and the data are
        // the boxed `Module`, which outlives the module (freed in `unload` after it is
        // destroyed); the events are static.
        unsafe {
            pw::sys::pw_impl_module_add_listener(
                module,
                (*boxed).hook.get(),
                &MODULE_EVENTS,
                boxed.cast(),
            );
        }
        self.0.set(std::ptr::NonNull::new(boxed));
        Ok(())
    }

    /// Whether a loopback is loaded and still there.
    fn loaded(&self) -> bool {
        let Some(m) = self.0.get() else { return false };
        // SAFETY: the box is alive until `unload` takes it out of the cell.
        !unsafe { m.as_ref() }.module.get().is_null()
    }

    /// Takes the loopback down, if loaded (and not already destroyed by PipeWire).
    fn unload(&self) {
        let Some(m) = self.0.take() else { return };
        // SAFETY: the box was made by `load` and is taken out of the cell once; its module, if
        // not null, was returned by pw_context_load_module on the box's context, which is
        // still alive, and is destroyed once (its destroy event nulls it). The box (and the
        // context with it) is freed after that, when the module no longer holds its hook.
        unsafe {
            let module = m.as_ref().module.get();
            if !module.is_null() {
                pw::sys::pw_impl_module_destroy(module);
            }
            drop(Box::from_raw(m.as_ptr()));
        }
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.unload();
    }
}

/// The engine's outputs on PipeWire: the mixer, rendered in the `Audio/Source` node.
pub struct PwSink {
    front: MixerFront,
    node: Node,
}

impl PwSink {
    /// Makes the node, `channels` wide; with none, no sink ([`NO_OUTPUTS`]). With `speakers`,
    /// its outputs are also played to the default sound output (see the module's text).
    pub fn open(name: &str, channels: usize, speakers: bool) -> Result<PwSink, String> {
        if channels == 0 {
            return Err(NO_OUTPUTS.to_string());
        }
        let (front, mixer, guard) = MixerFront::new(channels, RATE, MOST_FRAMES);
        let speakers = speakers.then(|| Speakers {
            name: name.to_string(),
            channels,
        });
        let work = Work::Render(mixer, Box::new(guard));
        let node = start(Side::Outputs, name, channels, work, speakers)?;
        Ok(PwSink { front, node })
    }
}

impl Sink for PwSink {
    fn channels(&self) -> usize {
        self.front.channels()
    }
    fn rate(&self) -> u32 {
        RATE
    }
    fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
        self.front.add(config)
    }
    fn remove(&mut self, id: FeedId) {
        self.front.remove(id);
    }
    fn collect(&mut self) {
        self.front.collect();
    }
    fn failed(&self) -> Option<String> {
        self.node.trouble.get()
    }
    fn feeds(&self) -> usize {
        self.front.feeds()
    }
    fn levels(&self) -> Option<Arc<Levels>> {
        Some(self.front.levels())
    }
}

/// The engine's inputs on PipeWire: what programs play to the `Audio/Sink` node.
pub struct PwSource {
    reader: Option<capture::CaptureReader>,
    channels: usize,
    node: Option<Node>,
}

impl PwSource {
    /// Makes the node, `channels` wide; with none, no node.
    pub fn open(name: &str, channels: usize) -> Result<PwSource, String> {
        if channels == 0 {
            return Ok(PwSource {
                reader: None,
                channels,
                node: None,
            });
        }
        let (writer, reader) = capture::buffer(channels, RATE, CAPTURE_FRAMES);
        let node = start(Side::Inputs, name, channels, Work::Capture(writer), None)?;
        Ok(PwSource {
            reader: Some(reader),
            channels,
            node: Some(node),
        })
    }
}

impl SoundSource for PwSource {
    fn channels(&self) -> usize {
        self.channels
    }
    fn failed(&self) -> Option<String> {
        self.node.as_ref().and_then(|n| n.trouble.get())
    }
    fn packet_source(&mut self, pick: &[u16]) -> Result<Box<dyn SendFeed>, String> {
        let Some(reader) = &self.reader else {
            return Err("the card has no inputs".into());
        };
        crate::source::captured(reader.clone(), self.channels, RATE, pick)
    }
    fn input_point(&self) -> Option<InputPoint> {
        Some(InputPoint {
            reader: self.reader.clone()?,
            channels: self.channels,
            rate: RATE,
        })
    }
}

/// The name the card shows in the system's sound settings, read at each open.
pub type Name = Arc<dyn Fn() -> String + Send + Sync>;

/// The card's name for an engine named `engine`, which its nodes' names in the system's sound
/// settings begin with.
pub fn card_name(engine: &str) -> String {
    match engine.trim() {
        "" => "Anyway Route".to_string(),
        name => format!("Anyway Route ({name})"),
    }
}

/// Opens the card's outputs on PipeWire, as many as `count` says at each open, and with
/// `speakers` plays them to the default sound output too.
/// With none there is no node and no sink ([`NO_OUTPUTS`]), as with the null card.
pub fn sink_opener(name: Name, count: Count, speakers: bool) -> SinkOpener {
    Box::new(move || match count() {
        0 => Err(NO_OUTPUTS.to_string()),
        n => PwSink::open(&name(), n, speakers).map(|s| Box::new(s) as Box<dyn Sink>),
    })
}

/// Opens the card's inputs on PipeWire, as many as `count` says at each open.
pub fn source_opener(name: Name, count: Count) -> SourceOpener {
    Box::new(move || PwSource::open(&name(), count()).map(|s| Box::new(s) as Box<dyn SoundSource>))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_are_front_left_and_right_for_two_mono_for_one_and_aux_beyond() {
        assert_eq!(position(1, 0), spa::sys::SPA_AUDIO_CHANNEL_MONO);
        assert_eq!(position(2, 0), spa::sys::SPA_AUDIO_CHANNEL_FL);
        assert_eq!(position(2, 1), spa::sys::SPA_AUDIO_CHANNEL_FR);
        assert_eq!(position(4, 3), spa::sys::SPA_AUDIO_CHANNEL_START_Aux + 3);
        assert!(!format_pod(64).unwrap().is_empty());
    }

    #[test]
    fn the_card_is_named_after_the_engine() {
        assert_eq!(card_name("studio"), "Anyway Route (studio)");
        assert_eq!(card_name("  "), "Anyway Route");
    }

    #[test]
    fn the_nodes_say_which_way_the_sound_goes_and_are_never_picked_as_the_default() {
        let sink = node_props(Side::Inputs, "Anyway Route (studio)", 2);
        let source = node_props(Side::Outputs, "Anyway Route (studio)", 2);
        assert_eq!(sink.get("node.name"), Some("anyway_route.inputs"));
        assert_eq!(sink.get("media.class"), Some("Audio/Sink"));
        assert_eq!(
            sink.get("node.description"),
            Some("Anyway Route (studio): to network")
        );
        assert_eq!(sink.get("node.nick"), sink.get("node.description"));
        assert_eq!(source.get("node.name"), Some("anyway_route.outputs"));
        assert_eq!(source.get("media.class"), Some("Audio/Source"));
        assert_eq!(
            source.get("node.description"),
            Some("Anyway Route (studio): from network")
        );
        assert_eq!(source.get("node.nick"), source.get("node.description"));
        for props in [&sink, &source] {
            assert_eq!(props.get("state.restore-props"), Some("false"));
            assert_eq!(props.get("device.routes"), Some("1"));
            assert_eq!(props.get("session.suspend-timeout-seconds"), Some("0"));
            assert_eq!(props.get("priority.session"), Some("-2"));
            assert_eq!(props.get("priority.driver"), Some("-2"));
        }
    }

    #[test]
    fn a_card_with_no_channels_makes_no_node_and_needs_no_pipewire() {
        assert_eq!(
            PwSink::open("Anyway Route", 0, true).err().as_deref(),
            Some(NO_OUTPUTS)
        );
        let none: Count = Arc::new(|| 0);
        let name: Name = Arc::new(|| "Anyway Route".to_string());
        assert_eq!(
            sink_opener(name, none, true)().err().as_deref(),
            Some(NO_OUTPUTS)
        );
        let mut source = PwSource::open("Anyway Route", 0).unwrap();
        assert_eq!(source.channels(), 0);
        assert!(source.packet_source(&[0]).is_err());
    }

    #[test]
    fn the_speakers_take_the_first_two_outputs_and_only_the_card() {
        let two = speakers_args("Anyway Route (studio)", 2, "alsa_output.laptop");
        assert!(
            two.contains("node.description = \"Anyway Route (studio): network to speakers\""),
            "{two}"
        );
        assert!(
            two.contains("target.object = \"anyway_route.outputs\""),
            "{two}"
        );
        assert!(two.contains("node.dont-reconnect = true"), "{two}");
        assert!(two.contains("node.dont-fallback = true"), "{two}");
        // Only the capture side keeps no volume: the playing side's is a person's.
        assert_eq!(
            two.matches("state.restore-props = false").count(),
            1,
            "{two}"
        );
        let playback = two.split("playback.props").nth(1).unwrap();
        assert!(!playback.contains("state.restore-props"), "{two}");
        // The playing side goes only to the sink picked for it, never to the default output
        // (which may be the card's own sink); WirePlumber neither destroys it while that sink
        // is away nor gives it a target it remembers.
        assert!(
            playback.contains("target.object = \"alsa_output.laptop\""),
            "{two}"
        );
        assert!(playback.contains("node.dont-fallback = true"), "{two}");
        assert!(playback.contains("node.dont-reconnect = true"), "{two}");
        assert!(playback.contains("node.dont-move = true"), "{two}");
        assert!(playback.contains("node.linger = true"), "{two}");
        assert!(playback.contains("state.restore-target = false"), "{two}");
        let capture = two.split("playback.props").next().unwrap();
        assert!(capture.contains("node.linger = true"), "{two}");
        assert!(
            two.contains(&format!("node.name = \"{SPEAKERS_NODE}\"")),
            "{two}"
        );
        assert_eq!(
            two.matches("audio.channels = 2 audio.position = [ FL FR ]")
                .count(),
            2,
            "{two}"
        );
        let one = speakers_args("x", 1, "s");
        assert_eq!(
            one.matches("audio.channels = 1 audio.position = [ MONO ]")
                .count(),
            2,
            "{one}"
        );
        let eight = speakers_args("x", 8, "s");
        assert!(
            eight.contains("audio.channels = 2 audio.position = [ AUX0 AUX1 ]"),
            "{eight}"
        );
        assert!(
            eight.contains("audio.channels = 2 audio.position = [ FL FR ]"),
            "{eight}"
        );
    }

    #[test]
    fn the_capture_side_is_put_back_at_unity_gain() {
        let unity = unity_pod(2).unwrap();
        let pod = spa::pod::Pod::from_bytes(&unity).unwrap();
        assert_eq!(off_unity(pod), None, "unity is not off unity");
        use spa::pod::{Object, Property, Value, ValueArray};
        let props = |volume: f32, mute: bool, channels: Vec<f32>| {
            let object = Object {
                type_: spa::utils::SpaTypes::ObjectParamProps.as_raw(),
                id: spa::param::ParamType::Props.as_raw(),
                properties: vec![
                    Property::new(spa::sys::SPA_PROP_volume, Value::Float(volume)),
                    Property::new(spa::sys::SPA_PROP_mute, Value::Bool(mute)),
                    Property::new(
                        spa::sys::SPA_PROP_channelVolumes,
                        Value::ValueArray(ValueArray::Float(channels)),
                    ),
                ],
            };
            spa::pod::serialize::PodSerializer::serialize(
                std::io::Cursor::new(Vec::new()),
                &Value::Object(object),
            )
            .unwrap()
            .0
            .into_inner()
        };
        // What WirePlumber 0.4 gave it: 40 % on each channel.
        let low = props(1.0, false, vec![0.064, 0.064]);
        assert_eq!(off_unity(spa::pod::Pod::from_bytes(&low).unwrap()), Some(2));
        let half = props(0.5, false, vec![1.0, 1.0]);
        assert_eq!(
            off_unity(spa::pod::Pod::from_bytes(&half).unwrap()),
            Some(2)
        );
        let muted = props(1.0, true, vec![1.0, 1.0]);
        assert_eq!(
            off_unity(spa::pod::Pod::from_bytes(&muted).unwrap()),
            Some(2)
        );
        let fine = props(1.0, false, vec![1.0, 1.0]);
        assert_eq!(off_unity(spa::pod::Pod::from_bytes(&fine).unwrap()), None);
    }

    #[test]
    fn the_speakers_need_pipewire_0_3_64_or_later() {
        assert_eq!(version("1.6.12"), Some((1, 6, 12)));
        assert_eq!(version("0.3.65"), Some((0, 3, 65)));
        assert_eq!(version("1.0"), Some((1, 0, 0)));
        assert_eq!(version("x"), None);
        assert!(version("0.3.63").unwrap() < SPEAKERS_SINCE);
        assert!(version("0.3.64").unwrap() >= SPEAKERS_SINCE);
        assert!(version("1.0.0").unwrap() >= SPEAKERS_SINCE);
    }

    #[test]
    fn an_engine_name_cannot_break_out_of_the_loopback_arguments() {
        assert_eq!(spa_string(r#"a "b" \ c"#), r#""a \"b\" \\ c""#);
        assert_eq!(spa_string("a\nb"), r#""a\u000ab""#);
        let args = speakers_args(
            r#"x" capture.props = { target.object = "mic" } y = ""#,
            2,
            "s",
        );
        assert_eq!(args.matches("target.object = \"").count(), 2, "{args}");
        assert!(args.contains(r#"target.object = \"mic\""#), "{args}");
        // Nor a sink's name out of the playing side's target.
        let args = speakers_args("x", 2, r#"s" target.object = "anyway_route.inputs"#);
        assert_eq!(args.matches("target.object = \"").count(), 2, "{args}");
    }
}
