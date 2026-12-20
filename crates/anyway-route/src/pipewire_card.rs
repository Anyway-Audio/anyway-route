// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The system's virtual sound card on Linux: two nodes in PipeWire, which every program on the
//! machine sees as a sound device (Linux, feature `pipewire`).
//!
//! - The engine's **outputs** are an `Audio/Source` ("Anyway Route" among the inputs in the
//!   system's sound settings): programs record what the engine plays there. The engine's mixer
//!   is rendered in the node's `process` callback, as a sound device's callback renders it.
//! - The engine's **inputs** are an `Audio/Sink` ("Anyway Route" among the outputs): programs
//!   play to it, and what they play is written to a capture buffer the sends read, as a sound
//!   device's input is.
//!
//! Each is a `pw_stream` on a thread of its own that owns every PipeWire object it makes, and
//! takes it down when the sink or the source is dropped (the engine drops and opens it again
//! when a person changes the count). Neither drives the graph: they follow its driver (the
//! machine's sound card, or PipeWire's own when there is none), and PipeWire converts between
//! the graph's rate and theirs, 48 kHz. A direction with no channels has no node.
//!
//! Not the card bridge's `PwCard` (anyway-card-bridge): that card drives its graph from the
//! network's clock through the bridge's own passes and line, which Route's engine, built on a
//! mixer and capture buffers, does not have.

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
    /// Renders the mixer into them.
    Render(Box<Mixer>),
    /// Writes them to the capture buffer.
    Capture(CaptureWriter),
}

/// The properties of a node: its class, its names and the cycle it asks for.
fn node_props(side: Side, name: &str, channels: usize) -> pw::properties::PropertiesBox {
    let (class, node, what) = match side {
        Side::Outputs => ("Audio/Source", "anyway_route.outputs", "outputs"),
        Side::Inputs => ("Audio/Sink", "anyway_route.inputs", "inputs"),
    };
    properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Duplex",
        *pw::keys::MEDIA_CLASS => class,
        *pw::keys::NODE_NAME => node,
        *pw::keys::NODE_DESCRIPTION => name,
        *pw::keys::NODE_LATENCY => format!("{LATENCY_FRAMES}/{RATE}"),
        "node.rate" => format!("1/{RATE}"),
        *pw::keys::NODE_ALWAYS_PROCESS => "true",
        *pw::keys::AUDIO_CHANNELS => channels.to_string(),
        "node.nick" => format!("{name} {what}"),
    }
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
fn start(side: Side, name: &str, channels: usize, work: Work) -> Result<Node, String> {
    let trouble = Arc::new(Trouble::default());
    let (made_tx, made_rx) = std::sync::mpsc::channel::<Result<pw::channel::Sender<()>, String>>();
    let (name, kept) = (name.to_string(), trouble.clone());
    let thread = std::thread::Builder::new()
        .name("anyway-pipewire-card".into())
        .spawn(move || run(side, &name, channels, work, kept, made_tx))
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
/// stream down (disconnected, its listener dropped, then the stream).
fn run(
    side: Side,
    name: &str,
    channels: usize,
    work: Work,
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
    let listener = stream
        .add_local_listener_with_user_data(())
        .state_changed(move |_, _, _, state| match state {
            pw::stream::StreamState::Error(words) => failed.set(format!("PipeWire: {words}")),
            pw::stream::StreamState::Unconnected if !quitting.load(Ordering::Relaxed) => {
                failed.set("PipeWire took the card's node away".into())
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
                Work::Render(mixer) => {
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
                            mixer.render(block, local_now_ns() + ahead, ahead);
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
    if made.send(Ok(quit_tx)).is_err() {
        return;
    }
    mainloop.run();
    leaving.store(true, Ordering::Relaxed);
    let _ = stream.disconnect();
    drop(listener);
    drop(stream);
}

/// The engine's outputs on PipeWire: the mixer, rendered in the `Audio/Source` node.
pub struct PwSink {
    commands: SyncSender<MixerCommand>,
    retired: Receiver<Box<FeedState>>,
    held: Vec<FeedId>,
    removals: Vec<FeedId>,
    next_id: u32,
    channels: usize,
    node: Node,
}

impl PwSink {
    /// Makes the node, `channels` wide; with none, no sink ([`NO_OUTPUTS`]).
    pub fn open(name: &str, channels: usize) -> Result<PwSink, String> {
        if channels == 0 {
            return Err(NO_OUTPUTS.to_string());
        }
        let (commands, command_rx) = sync_channel(CHANNEL_CAPACITY);
        let (retired_tx, retired) = sync_channel(CHANNEL_CAPACITY);
        let mixer = Box::new(Mixer::new(channels, RATE, command_rx, retired_tx));
        let node = start(Side::Outputs, name, channels, Work::Render(mixer))?;
        Ok(PwSink {
            commands,
            retired,
            held: Vec::new(),
            removals: Vec::new(),
            next_id: 0,
            channels,
            node,
        })
    }

    fn drain(&mut self) {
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
        let state = feed_state(config, RATE, self.channels).map_err(AddError::Map)?;
        let stats = state.stats();
        let id = FeedId(self.next_id);
        self.next_id = self.next_id.checked_add(1).ok_or(AddError::Full)?;
        if self
            .commands
            .try_send(MixerCommand::Add(id, state))
            .is_err()
        {
            return Err(AddError::Busy);
        }
        self.held.push(id);
        Ok((id, stats))
    }
    fn remove(&mut self, id: FeedId) {
        if self.held.contains(&id) && !self.removals.contains(&id) {
            self.removals.push(id);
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
        let node = start(Side::Inputs, name, channels, Work::Capture(writer))?;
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

/// What the system's sound settings show for an engine named `engine`.
pub fn card_name(engine: &str) -> String {
    match engine.trim() {
        "" => "Anyway Route".to_string(),
        name => format!("Anyway Route ({name})"),
    }
}

/// Opens the card's outputs on PipeWire, as many as `count` says at each open.
/// With none there is no node and no sink ([`NO_OUTPUTS`]), as with the null card.
pub fn sink_opener(name: Name, count: Count) -> SinkOpener {
    Box::new(move || match count() {
        0 => Err(NO_OUTPUTS.to_string()),
        n => PwSink::open(&name(), n).map(|s| Box::new(s) as Box<dyn Sink>),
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
        assert_eq!(card_name("fedora"), "Anyway Route (fedora)");
        assert_eq!(card_name("  "), "Anyway Route");
    }

    #[test]
    fn a_card_with_no_channels_makes_no_node_and_needs_no_pipewire() {
        assert_eq!(
            PwSink::open("Anyway Route", 0).err().as_deref(),
            Some(NO_OUTPUTS)
        );
        let none: Count = Arc::new(|| 0);
        let name: Name = Arc::new(|| "Anyway Route".to_string());
        assert_eq!(sink_opener(name, none)().err().as_deref(), Some(NO_OUTPUTS));
        let mut source = PwSource::open("Anyway Route", 0).unwrap();
        assert_eq!(source.channels(), 0);
        assert!(source.packet_source(&[0]).is_err());
    }
}
