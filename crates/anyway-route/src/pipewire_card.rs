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
//! Nothing of the card is heard on the machine's speakers by itself: they are sound outputs of
//! their own, that streams are routed to ([`crate::pipewire_outputs`]). Neither of the card's
//! nodes is linked by WirePlumber on its own (they are not connected with `AUTOCONNECT`).
//!
//! Not the card bridge's `PwCard` (anyway-card-bridge): that card drives its graph from the
//! network's clock through the bridge's own passes and line, which Route's engine, built on a
//! mixer and capture buffers, does not have.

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
use crate::levels::{InputPoint, SinkLevels};
use crate::mixer_front::MixerFront;
use crate::runner::SinkOpener;
use crate::sink::Sink;
use crate::source::{SendFeed, SoundSource, SourceOpener};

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
pub(crate) struct Node {
    quit: Option<pw::channel::Sender<()>>,
    thread: Option<JoinHandle<()>>,
    trouble: Arc<Trouble>,
}

impl Node {
    /// Why it is there no more, if so.
    pub(crate) fn failed(&self) -> Option<String> {
        self.trouble.get()
    }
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
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Side {
    /// The engine's outputs: an `Audio/Source` programs record from.
    Outputs,
    /// The engine's inputs: an `Audio/Sink` programs play to.
    Inputs,
    /// A stream that plays to one sound output of the machine.
    Play(PlayTo),
}

/// Where a stream plays, and as what.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct PlayTo {
    /// Its own `node.name`.
    pub node: String,
    /// The `node.name` of the sound output.
    pub target: String,
    /// It plays as programs do: its volume is a person's, remembered by the session manager, and
    /// PipeWire fits its channels to the output's. Else channel for channel, at unity gain.
    pub mixed: bool,
    /// The SPA positions of its channels.
    pub places: Vec<u32>,
}

/// What a node's `process` callback does with its buffers.
pub(crate) enum Work {
    /// Renders the mixer into them, through its click guard.
    Render(Box<Mixer>, Box<Guard>),
    /// Writes them to the capture buffer.
    Capture(Box<CaptureWriter>),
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
fn description(side: &Side, name: &str) -> String {
    match side {
        Side::Play(_) => name.to_string(),
        Side::Outputs => format!("{name}: from network"),
        Side::Inputs => format!("{name}: to network"),
    }
}

/// The properties of a node: its class, its names, its priority, the cycle it asks for, and
/// that WirePlumber keeps no volume for it ([`RESTORE_PROPS`]).
fn node_props(side: &Side, name: &str, channels: usize) -> pw::properties::PropertiesBox {
    let (class, node) = match side {
        Side::Play(to) => return play_props(to, name, channels),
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

/// The properties of a stream that plays to one sound output: to that one, and nowhere else.
///
/// `node.dont-fallback` (WirePlumber 0.5: while its output is away it waits, `node.linger`, and
/// is not given the default one, which may be the card's own sink: what the engine receives
/// would go back to the network), `node.dont-reconnect` (WirePlumber 0.4 has no
/// `node.dont-fallback`; with this it ends the stream when its output goes, and the engine makes
/// it again when that is back), `node.dont-move` (WirePlumber 0.5 links a moved stream to the new
/// output beside the old one) and no target remembered (`state.restore-target`).
fn play_props(to: &PlayTo, name: &str, channels: usize) -> pw::properties::PropertiesBox {
    let mut props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Playback",
        *pw::keys::NODE_NAME => to.node.as_str(),
        *pw::keys::NODE_DESCRIPTION => name,
        "media.name" => name,
        "node.nick" => name,
        "target.object" => to.target.as_str(),
        "node.dont-fallback" => "true",
        "node.dont-reconnect" => "true",
        "node.dont-move" => "true",
        "node.linger" => "true",
        "state.restore-target" => "false",
        *pw::keys::NODE_LATENCY => format!("{LATENCY_FRAMES}/{RATE}"),
        "node.rate" => format!("1/{RATE}"),
        *pw::keys::AUDIO_CHANNELS => channels.to_string(),
    };
    if to.mixed {
        props.insert(*pw::keys::MEDIA_ROLE, "Music");
    } else {
        props.insert("stream.dont-remix", "true");
        props.insert(RESTORE_PROPS, "false");
        props.insert(NO_RESTORE_04, "1");
    }
    props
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

/// The node's format: 32-bit float at [`RATE`], `channels` wide (front left and right for two,
/// mono for one, auxiliary channels otherwise).
fn format_pod(channels: usize, places: &[u32]) -> Result<Vec<u8>, String> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(RATE);
    info.set_channels(channels as u32);
    let mut all = [0u32; spa::param::audio::MAX_CHANNELS];
    for (index, place) in all.iter_mut().take(channels).enumerate() {
        let given = places.get(index).copied();
        *place = given.unwrap_or_else(|| position(channels, index));
    }
    info.set_position(all);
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
pub(crate) fn start(side: Side, name: &str, channels: usize, work: Work) -> Result<Node, String> {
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
    let stream = match pw::stream::StreamBox::new(
        &core,
        "anyway-route",
        node_props(&side, name, channels),
    ) {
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
    let places = match &side {
        Side::Play(to) => to.places.as_slice(),
        _ => &[],
    };
    let format = match format_pod(channels, places) {
        Ok(f) => f,
        Err(e) => return said(e),
    };
    let Some(pod) = spa::pod::Pod::from_bytes(&format) else {
        return said("the format does not read".into());
    };
    let direction = match side {
        Side::Outputs | Side::Play(_) => spa::utils::Direction::Output,
        Side::Inputs => spa::utils::Direction::Input,
    };
    let mut flags = pw::stream::StreamFlags::MAP_BUFFERS | pw::stream::StreamFlags::RT_PROCESS;
    if matches!(side, Side::Play(_)) {
        flags |= pw::stream::StreamFlags::AUTOCONNECT;
    }
    let mut params = [pod];
    if let Err(e) = stream.connect(direction, None, flags, &mut params) {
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
    front: MixerFront,
    node: Node,
}

impl PwSink {
    /// Makes the node, `channels` wide; with none, no sink ([`NO_OUTPUTS`]).
    pub fn open(name: &str, channels: usize) -> Result<PwSink, String> {
        if channels == 0 {
            return Err(NO_OUTPUTS.to_string());
        }
        PwSink::on(Side::Outputs, name, channels)
    }

    pub(crate) fn on(side: Side, name: &str, channels: usize) -> Result<PwSink, String> {
        let (front, mixer, guard) = MixerFront::new(channels, RATE, MOST_FRAMES);
        let work = Work::Render(mixer, Box::new(guard));
        let node = start(side, name, channels, work)?;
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
    fn remove_unheard(&mut self, id: FeedId) -> bool {
        self.front.remove_unheard(id)
    }
    fn collect(&mut self) {
        self.front.collect();
    }
    fn failed(&self) -> Option<String> {
        self.node.failed()
    }
    fn feeds(&self) -> usize {
        self.front.feeds()
    }
    fn levels(&self) -> Option<SinkLevels> {
        Some(self.front.levels().into())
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
        let node = start(
            Side::Inputs,
            name,
            channels,
            Work::Capture(Box::new(writer)),
        )?;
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
        self.node.as_ref().and_then(Node::failed)
    }
    fn packet_source(&mut self, pick: &[u16]) -> Result<Box<dyn SendFeed>, String> {
        let Some(reader) = &self.reader else {
            return Err("the card has no inputs".into());
        };
        crate::source::captured(reader.clone(), self.channels, RATE, pick)
    }
    fn delay_ms(&self) -> Option<f64> {
        self.reader
            .as_ref()
            .map(|_| anyway_stream::capture::DEFAULT_CAPTURE_DELAY_MS)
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
        assert!(!format_pod(64, &[]).unwrap().is_empty());
    }

    #[test]
    fn the_card_is_named_after_the_engine() {
        assert_eq!(card_name("studio"), "Anyway Route (studio)");
        assert_eq!(card_name("  "), "Anyway Route");
    }

    #[test]
    fn the_nodes_say_which_way_the_sound_goes_and_are_never_picked_as_the_default() {
        let sink = node_props(&Side::Inputs, "Anyway Route (studio)", 2);
        let source = node_props(&Side::Outputs, "Anyway Route (studio)", 2);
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

    #[test]
    fn a_stream_plays_to_its_output_and_nowhere_else() {
        let to = |mixed| PlayTo {
            node: "anyway_route.speakers".into(),
            target: "alsa_output.laptop".into(),
            mixed,
            places: vec![],
        };
        let speakers = node_props(&Side::Play(to(true)), "Studio: Speakers", 2);
        let other = node_props(&Side::Play(to(false)), "Studio: USB", 8);
        for props in [&speakers, &other] {
            assert_eq!(props.get("target.object"), Some("alsa_output.laptop"));
            for never in ["fallback", "reconnect", "move"] {
                let key = format!("node.dont-{never}");
                assert_eq!(props.get(&key), Some("true"), "{key}");
            }
            assert_eq!(props.get("node.linger"), Some("true"));
            assert_eq!(props.get("state.restore-target"), Some("false"));
            assert_eq!(props.get("media.class"), None, "a stream, not a device");
        }
        // The Speakers' volume is a person's; the others are channel for channel at unity.
        assert_eq!(speakers.get("state.restore-props"), None);
        assert_eq!(other.get("state.restore-props"), Some("false"));
        assert_eq!(other.get("stream.dont-remix"), Some("true"));
    }
}
