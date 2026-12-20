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
//! **To the speakers.** By default the outputs are also played to the default sound output, as
//! the engine played before it had a card: PipeWire's loopback module, loaded in the outputs'
//! own context once their node is in the graph, records the first two outputs (one, for a
//! card of one) and plays them as a stream named `anyway_route.speakers` ("Anyway Route
//! (*engine name*): network to speakers"), which WirePlumber
//! links to the default sink and which a person can move to another output, as any program's
//! sound. It goes with the outputs' node (it is taken down first, so it never falls back to
//! another source). Its capture side is at unity gain as the card's nodes are; its playing
//! side's volume is a person's, which WirePlumber remembers, 100 % at first.
//! The engine renders once; programs recording the outputs are not affected.
//! `anyway-route run --no-speakers` leaves it out.
//!
//! Not the card bridge's `PwCard` (anyway-card-bridge): that card drives its graph from the
//! network's clock through the bridge's own passes and line, which Route's engine, built on a
//! mixer and capture buffers, does not have.

use std::cell::Cell;
use std::ffi::CString;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use ::pipewire as pw;
use anyway_stream::capture::{self, CaptureWriter};
use anyway_stream::net::local_now_ns;
use anyway_stream_audio::mixer::{feed_state, FeedState, Mixer, MixerCommand, MAX_FEEDS};
use anyway_stream_audio::{AddError, FeedConfig, FeedId, PlayerStats};
use pw::properties::properties;
use pw::spa;

use crate::card::{Count, NO_OUTPUTS};
use crate::declick::{Guard, GuardHandle};
use crate::runner::SinkOpener;
use crate::sink::Sink;
use crate::source::{SendFeed, SoundSource, SourceOpener};

/// The card's rate: PipeWire converts to and from the graph's.
pub const RATE: u32 = 48_000;
/// The cycle the nodes ask for (asked, not forced): 256 frames, 5.3 ms.
const LATENCY_FRAMES: u32 = 256;
/// How long the node's thread has to make it before the open is given up.
const MADE_WAIT: Duration = Duration::from_secs(5);
/// Room in the mixer's channels: more than the most feeds there can be.
const CHANNEL_CAPACITY: usize = 128;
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
/// thousands, and a sink that sets none, as AirPlay's or a null sink, has 0), so that
/// WirePlumber never makes the card the default output or input on its own, whichever came
/// first. WirePlumber 0.5 ranks the nodes it may pick by `priority.session` (by
/// `priority.driver` where that is unset), and between equals takes the older one: at 0, a
/// card made before such a sink was picked over it. A person can still choose the card by
/// hand: a chosen node is ranked above every priority. (`node.dont-fallback` is no help here:
/// WirePlumber reads it only when it links a stream, not when it picks a default.)
pub const SESSION_PRIORITY: i32 = -1;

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
    }
}

/// The node property that tells WirePlumber 0.5 (`node/state-stream.lua`) neither to give a
/// node the volume it remembers for it, nor its default one, nor to remember what a person
/// sets: the card's nodes are at unity gain (1.0, 0 dB) each time they are made, as a sound
/// card's digital path is, which is PipeWire's own default. Without it WirePlumber gave the
/// "to network" sink the volume it remembered for it (on one laptop 40 %, -23.88 dB: every
/// send was that much quieter). A person may still change it in the sound settings while the
/// node is there; it is at unity again when the node is made again. (Setting the volume from
/// here once the node is in the graph does not do instead: WirePlumber sets it later.)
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

/// The arguments of PipeWire's loopback module that plays a card of `channels` outputs, named
/// `name`, to the default sound output: its first two outputs as left and right (its one as
/// mono). The capture side takes only the card's outputs node, and is never moved to another
/// source (not at first, not when the node goes); WirePlumber keeps no volume for it, so it
/// copies at unity. The playing side's volume is a person's, as any program's sound is:
/// WirePlumber gives it its default (100 %) at first and remembers what a person sets.
fn speakers_args(name: &str, channels: usize) -> String {
    let (capture, playback) = match channels {
        1 => ("[ MONO ]", "[ MONO ]"),
        2 => ("[ FL FR ]", "[ FL FR ]"),
        _ => ("[ AUX0 AUX1 ]", "[ FL FR ]"),
    };
    let wide = channels.min(2);
    let description = spa_string(&format!("{name}: network to speakers"));
    format!(
        "{{ node.description = {description} \
           capture.props = {{ node.name = \"anyway_route.speakers.capture\" \
             target.object = \"anyway_route.outputs\" node.target = \"anyway_route.outputs\" \
             node.dont-reconnect = true state.restore-props = false \
             node.dont-fallback = true node.dont-move = true stream.dont-remix = true \
             audio.channels = {wide} audio.position = {capture} }} \
           playback.props = {{ node.name = \"{SPEAKERS_NODE}\" media.role = \"Music\" \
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
    speakers: Option<String>,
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
/// listener dropped, then the stream). `speakers`: the loopback module's arguments, loaded once
/// the node is in the graph.
fn run(
    side: Side,
    name: &str,
    channels: usize,
    work: Work,
    speakers: Option<String>,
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
    // PipeWire stopping (or restarting) is told as an error on the core: the engine then drops
    // the card and opens it again, which waits until PipeWire is back.
    let lost = trouble.clone();
    let _core_listener = core
        .add_listener_local()
        .error(move |id, _, res, message| {
            if id == pw::core::PW_ID_CORE {
                lost.set(format!("PipeWire: {message} ({res})"));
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
    let (load_tx, load_rx) = pw::channel::channel::<()>();
    let mut to_load = speakers.is_some();
    let listener = stream
        .add_local_listener_with_user_data(())
        .state_changed(move |_, _, _, state| match state {
            pw::stream::StreamState::Error(words) => failed.set(format!("PipeWire: {words}")),
            pw::stream::StreamState::Unconnected if !quitting.load(Ordering::Relaxed) => {
                failed.set("PipeWire took the card's node away".into())
            }
            pw::stream::StreamState::Paused | pw::stream::StreamState::Streaming if to_load => {
                to_load = false;
                let _ = load_tx.send(());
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
    let loaded = loopback.clone();
    let in_context = context.clone();
    let _speakers = load_rx.attach(mainloop.loop_(), move |()| {
        if let Some(args) = &speakers {
            if let Err(why) = loaded.load(&in_context, args) {
                eprintln!("the card's outputs are not played to the speakers: {why}");
            }
        }
    });
    if made.send(Ok(quit_tx)).is_err() {
        return;
    }
    mainloop.run();
    loopback.unload();
    leaving.store(true, Ordering::Relaxed);
    let _ = stream.disconnect();
    drop(listener);
    drop(stream);
}

/// PipeWire's loopback module, loaded in a node's context to play the outputs to the speakers.
#[derive(Default)]
struct Loopback(Cell<Option<std::ptr::NonNull<pw::sys::pw_impl_module>>>);

impl Loopback {
    /// Loads `libpipewire-module-loopback` with `args` in `context` (as `pw-loopback` does).
    /// Not on a PipeWire older than [`SPEAKERS_SINCE`], whose session managers may not keep
    /// the capture side on the card (`target.object`, `node.dont-fallback`), and could play
    /// the default source (a microphone) instead.
    fn load(&self, context: &pw::context::ContextRc, args: &str) -> Result<(), String> {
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
        // SAFETY: the context is alive (held by the caller) and on this thread, the only one
        // that uses it; both strings are NUL-terminated and outlive the call, which copies
        // them; no properties are given (null is allowed).
        let module = unsafe {
            pw::sys::pw_context_load_module(
                context.as_raw_ptr(),
                name.as_ptr(),
                args.as_ptr(),
                std::ptr::null_mut(),
            )
        };
        match std::ptr::NonNull::new(module) {
            Some(m) => {
                self.0.set(Some(m));
                Ok(())
            }
            None => Err(format!(
                "PipeWire's loopback module could not be loaded ({})",
                std::io::Error::last_os_error()
            )),
        }
    }

    /// Takes the loopback down, if loaded.
    fn unload(&self) {
        if let Some(m) = self.0.take() {
            // SAFETY: `m` was returned by pw_context_load_module on this thread's context, which
            // is still alive, and is destroyed once (taken out of the cell).
            unsafe { pw::sys::pw_impl_module_destroy(m.as_ptr()) };
        }
    }
}

/// The engine's outputs on PipeWire: the mixer, rendered in the `Audio/Source` node.
pub struct PwSink {
    commands: SyncSender<MixerCommand>,
    retired: Receiver<Box<FeedState>>,
    held: Vec<FeedId>,
    removals: Vec<FeedId>,
    next_id: u32,
    channels: usize,
    guard: GuardHandle,
    node: Node,
}

impl PwSink {
    /// Makes the node, `channels` wide; with none, no sink ([`NO_OUTPUTS`]). With `speakers`,
    /// its outputs are also played to the default sound output (see the module's text).
    pub fn open(name: &str, channels: usize, speakers: bool) -> Result<PwSink, String> {
        if channels == 0 {
            return Err(NO_OUTPUTS.to_string());
        }
        let (commands, command_rx) = sync_channel(CHANNEL_CAPACITY);
        let (retired_tx, retired) = sync_channel(CHANNEL_CAPACITY);
        let mixer = Box::new(Mixer::new(channels, RATE, command_rx, retired_tx));
        let (guard, handle) = Guard::new(channels, RATE, MOST_FRAMES);
        let speakers = speakers.then(|| speakers_args(name, channels));
        let work = Work::Render(mixer, Box::new(guard));
        let node = start(Side::Outputs, name, channels, work, speakers)?;
        Ok(PwSink {
            commands,
            retired,
            held: Vec::new(),
            removals: Vec::new(),
            next_id: 0,
            channels,
            guard: handle,
            node,
        })
    }

    fn drain(&mut self) {
        self.guard.collect();
        while let Ok(feed) = self.retired.try_recv() {
            if let Some(id) = feed.id() {
                self.held.retain(|h| *h != id);
                self.removals.retain(|r| *r != id);
            }
        }
        while let Some(&id) = self.removals.first() {
            if self.commands.try_send(MixerCommand::Remove(id)).is_err() {
                break;
            }
            self.removals.remove(0);
        }
    }
}

impl Sink for PwSink {
    fn channels(&self) -> usize {
        self.channels
    }
    fn rate(&self) -> u32 {
        RATE
    }
    fn add(&mut self, config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
        self.drain();
        if self.held.len() >= MAX_FEEDS {
            return Err(AddError::Full);
        }
        let map = config.map.clone();
        let state = feed_state(config, RATE, self.channels).map_err(AddError::Map)?;
        let stats = state.stats();
        let id = FeedId(self.next_id);
        self.next_id = self.next_id.checked_add(1).ok_or(AddError::Full)?;
        self.guard.watch(id, &stats, &map);
        if self
            .commands
            .try_send(MixerCommand::Add(id, state))
            .is_err()
        {
            self.guard.unwatch(id);
            return Err(AddError::Busy);
        }
        self.held.push(id);
        Ok((id, stats))
    }
    fn remove(&mut self, id: FeedId) {
        if self.held.contains(&id) && !self.removals.contains(&id) {
            self.removals.push(id);
            self.guard.unwatch(id);
        }
        self.drain();
    }
    fn collect(&mut self) {
        self.drain();
    }
    fn failed(&self) -> Option<String> {
        self.node.trouble.get()
    }
    fn feeds(&self) -> usize {
        self.held.len()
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
            assert_eq!(props.get("priority.session"), Some("-1"));
            assert_eq!(props.get("priority.driver"), Some("-1"));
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
        let two = speakers_args("Anyway Route (studio)", 2);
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
        let one = speakers_args("x", 1);
        assert_eq!(
            one.matches("audio.channels = 1 audio.position = [ MONO ]")
                .count(),
            2,
            "{one}"
        );
        let eight = speakers_args("x", 8);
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
        let args = speakers_args(r#"x" capture.props = { target.object = "mic" } y = ""#, 2);
        assert_eq!(args.matches("target.object = \"").count(), 1, "{args}");
        assert!(args.contains(r#"target.object = \"mic\""#), "{args}");
    }
}
