// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Listening on the phone: Route's own engine, with one subscription and the phone's sound
//! output as its card (two outputs, left and right), on Anyway Stream's receiver, timed by the
//! stream's own packets. One stream at a time.
//!
//! The engine keeps its patch in memory only (its store, in `state_dir`, is never written) and
//! writes its history to `listen-history.log` in `state_dir`; while it listens a line of counts
//! goes to `listen-stats.csv` there once a second.
//!
//! No PTP: see `ptp_never`, the one place that keeps the engine off it.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyway_route::core::core::{lock, Core, NewPatch, Shared};
use anyway_route::core::patch::{MapEntry, PathEntry, Subscription};
use anyway_route::core::resolve::Fine;
use anyway_route::core::send_state::{SendClock, SendRules};
use anyway_route::core::store::{Mode, Store};
use anyway_route::discover::{Discover, DiscoveryStart};
use anyway_route::engine::{Clock, Engine, EngineOptions};
use anyway_route::runner::{PtpPolicy, Runner};
use anyway_route::send_runner::SessionSends;
use anyway_route::sink::Sink;
use anyway_stream::browse::{Lookup, StreamEvent};
use anyway_stream::delivery::{RunCursor, SilenceCause};
use anyway_stream::playout::LinkOffset;
use anyway_stream::proto::sdp::StreamInfo;
use anyway_stream_audio::{AddError, FeedConfig, FeedId, PlayerStats};

pub use anyway_route::core::view::Ear;

use crate::api::{CoreError, ListenStats};

/// The file names in `state_dir`.
pub const HISTORY_FILE: &str = "listen-history.log";
pub const STATS_FILE: &str = "listen-stats.csv";
const STORE_FILE: &str = "listen-patch.toml";

/// The CSV's columns, in ListenStats' names.
pub const STATS_HEADER: &str = "unix_ms,stream,state,received,lost,late,duplicated,reordered,\
dropouts,underrun_frames,resyncs,jitter_ms,longest_dropout_ms,delay_ms,margin_ms,\
rate_correction_ppm";

// ---------------------------------------------------------------------
// The sound output: one seam.

/// Opens the sound output the engine plays into, as a Route sink of two channels (left,
/// right). The phone's is the system output through cpal ([`system_output`]); a test, or a
/// future pull-style output that the app's audio callback fills ("fill this buffer"), gives
/// another: Route's `TestSink`, whose `render(frames)` is that entry point, is one.
pub type OpenAudio = Arc<dyn Fn() -> Result<Box<dyn Sink>, String> + Send + Sync>;

/// The system's default output, through anyway-stream-audio (cpal).
pub fn system_output() -> OpenAudio {
    Arc::new(|| anyway_route::sink::DeviceSink::open(None).map(|s| Box::new(s) as Box<dyn Sink>))
}

/// How far behind the stream's packets a listen starts, beyond the sound output's own delay:
/// a phone is on Wi-Fi. The receiver's own allowance for a packet-timed stream (Anyway
/// Stream's `STREAM_ALLOWANCE_MS`, 60 ms) started an iPhone 116 ms behind in all, and three
/// Wi-Fi stalls of 123 to 233 ms in 2.5 minutes were heard as gaps before the offset rose to
/// about 350 ms. It still rises on stalls, as before (up to Anyway Stream's
/// `MAX_TOLD_OFFSET_MS`).
pub const START_ALLOWANCE_MS: u32 = 250;

/// Why the output is closed while the app's audio session is down.
const AUDIO_INACTIVE: &str = "the audio session is not active";

/// A feed the sink plays: which ears its map plays and its counts.
struct Feed {
    id: FeedId,
    ears: Vec<Ear>,
    stats: Arc<PlayerStats>,
}

/// The feeds of the sink open now, shared with the listener (a receive reads its counts by the
/// ears its map plays).
type Feeds = Arc<Mutex<Vec<Feed>>>;

/// The ears a feed plays, read from its map (output 1 is Listen L, output 2 Listen R).
pub fn ears_of(map: &[Option<u16>]) -> Vec<Ear> {
    [Ear::Left, Ear::Right]
        .into_iter()
        .filter(|e| {
            map.get(usize::from(e.output() - 1))
                .is_some_and(Option::is_some)
        })
        .collect()
}

/// The ears a receive's map plays, left first.
fn ears_of_map(map: &[MapEntry]) -> Vec<Ear> {
    [Ear::Left, Ear::Right]
        .into_iter()
        .filter(|e| map.iter().any(|m| m.output == e.output()))
        .collect()
}

/// The sink the engine is given: the one `OpenAudio` opened, failing while the app says its
/// audio session is down (so the engine lets it go and opens it again when it is up), and
/// keeping each feed's PlayerStats for the counts.
struct Seam {
    inner: Box<dyn Sink>,
    active: Arc<AtomicBool>,
    feeds: Feeds,
}

impl Sink for Seam {
    fn channels(&self) -> usize {
        self.inner.channels()
    }

    fn rate(&self) -> u32 {
        self.inner.rate()
    }

    fn add(&mut self, mut config: FeedConfig) -> Result<(FeedId, Arc<PlayerStats>), AddError> {
        // Packet-timed (the phone has no PTP), with the phone's allowance for Wi-Fi.
        let rate = config.media.sample_rate;
        let frames = (u64::from(START_ALLOWANCE_MS) * u64::from(rate) / 1000) as u32;
        config.link_offset = LinkOffset::told(rate, frames);
        let ears = ears_of(&config.map);
        let (id, stats) = self.inner.add(config)?;
        self.feeds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Feed {
                id,
                ears,
                stats: stats.clone(),
            });
        Ok((id, stats))
    }

    fn remove(&mut self, id: FeedId) {
        self.feeds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|f| f.id != id);
        self.inner.remove(id)
    }

    fn collect(&mut self) {
        self.inner.collect()
    }

    fn failed(&self) -> Option<String> {
        if !self.active.load(Ordering::Relaxed) {
            return Some(AUDIO_INACTIVE.to_string());
        }
        self.inner.failed()
    }

    fn feeds(&self) -> usize {
        self.inner.feeds()
    }
}

// ---------------------------------------------------------------------
// No PTP.

/// The one place the listen engine is kept off PTP: Route's own `PtpPolicy::Never`, the
/// policy desktop engines run with `anyway-route run --ptp never`. No PTP clock is ever
/// started, so no socket is opened on UDP 319 or 320; every stream, one whose description
/// names PTP included, is played by its own packets, with no wait for a lock. This crate also
/// builds anyway-route without its feature `ptp`, so the code that starts a clock is not in
/// the phone's build at all (and Never is the only policy there). The engine's sends (it has
/// none) are on its own clock. A test listens to a stream that names PTP and checks that the
/// engine says nothing of PTP (a clock asked for says "PTP in domain N could not start" where
/// it may not bind UDP 319, and waits for a lock where it may) and, on Linux, that no socket on
/// UDP 319 or 320 is held (which can catch a clock only where binding 319 is allowed, as root).
fn ptp_never(runner: &mut Runner) -> SendRules {
    runner.set_ptp_policy(PtpPolicy::Never);
    SendRules {
        allow_wifi: true,
        clock: SendClock::Own,
    }
}

/// Discovery that finds nothing, opens nothing: the engine plays the description it is given.
struct NoDiscovery;

impl Discover for NoDiscovery {
    fn poll(&mut self, _: &mut Vec<StreamEvent>) -> io::Result<()> {
        std::thread::sleep(Duration::from_millis(50));
        Ok(())
    }
}

fn no_discovery() -> DiscoveryStart {
    Box::new(|_| Ok(Box::new(NoDiscovery) as Box<dyn Discover>))
}

// ---------------------------------------------------------------------
// One engine, a receive per stream.

/// The most streams the phone listens to at once: one per ear.
pub const MAX_RECEIVES: usize = 2;

/// One stream received: a subscription of the listen engine.
struct Receive {
    sub: u32,
    stream: String,
    info: StreamInfo,
    /// When the listening began, and whether the stream is multicast: what is said when
    /// nothing has arrived [`NOT_HEARD_AFTER`] on.
    began: Instant,
    multicast: bool,
    /// Whether the stream is being sent as far as the core can tell ([`Listener::set_sent`]):
    /// what is said of a stream not heard is that it is not sent, not that the Wi-Fi lost it.
    sent: bool,
    /// The longest silence after playing began, in frames, and the cursor that reads them
    /// (with the counts it reads, so that a feed made again is read afresh).
    longest: u64,
    cursor: Option<(Arc<PlayerStats>, RunCursor)>,
}

impl Receive {
    fn new(sub: u32, stream: &str, info: &StreamInfo) -> Receive {
        Receive {
            sub,
            stream: stream.to_string(),
            info: info.clone(),
            began: Instant::now(),
            multicast: info.destination.is_multicast(),
            sent: true,
            longest: 0,
            cursor: None,
        }
    }
}

/// The listen engine's subscription for `info`, playing `map`.
fn subscription(id: u32, info: &StreamInfo, map: Vec<MapEntry>) -> Subscription {
    Subscription {
        id,
        label: info.name.clone(),
        name: info.name.clone(),
        identity: None,
        enabled: true,
        last_ptp: false,
        redundant_set: 0,
        map,
        paths: vec![PathEntry {
            endpoint: id,
            sdp: Some(info.to_sdp()),
        }],
    }
}

/// What the listen engine running holds.
struct Running {
    engine: Mutex<Option<Engine>>,
    core: Shared,
    clock: Clock,
    feeds: Feeds,
    /// In the order added.
    receives: Mutex<Vec<Receive>>,
    stop: Arc<AtomicBool>,
    writer: Mutex<Option<JoinHandle<()>>>,
}

impl Running {
    fn receives(&self) -> std::sync::MutexGuard<'_, Vec<Receive>> {
        self.receives.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One edit of the engine's core, at the engine's time.
    fn edit<T>(
        &self,
        f: impl FnOnce(&mut Core, u64, u64) -> Result<T, anyway_route::core::core::Refused>,
    ) -> Result<T, CoreError> {
        let (now, unix) = self.clock.now();
        f(&mut lock(&self.core), now, unix).map_err(|e| CoreError::refused(format!("{e:?}")))
    }

    fn map_of(&self, sub: u32) -> Option<Vec<MapEntry>> {
        lock(&self.core).patch().get(sub).map(|s| s.map.clone())
    }

    /// Each receive's counts, in the order added.
    fn report(&self) -> Vec<(String, ListenStats)> {
        let mut receives = self.receives();
        receives
            .iter_mut()
            .map(|r| (r.stream.clone(), self.stats(r)))
            .collect()
    }

    fn stats(&self, r: &mut Receive) -> ListenStats {
        let nan = f64::NAN;
        let (state, counts, margin, map) = {
            let core = lock(&self.core);
            (
                core.state(r.sub).cloned(),
                core.counters(r.sub).map(|c| c.since_start),
                core.health()
                    .link_summary(r.sub)
                    .and_then(|l| l.headroom_ms)
                    .unwrap_or(nan),
                core.patch().get(r.sub).map(|s| s.map.clone()),
            )
        };
        let ears = map.as_deref().map(ears_of_map).unwrap_or_default();
        let player = self
            .feeds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .rev()
            .find(|f| !ears.is_empty() && f.ears == ears)
            .map(|f| f.stats.clone());
        if let Some(p) = &player {
            if !r.cursor.as_ref().is_some_and(|(q, _)| Arc::ptr_eq(p, q)) {
                r.cursor = Some((p.clone(), p.silence_runs()));
            }
            if let Some((_, cursor)) = r.cursor.as_mut() {
                while let Some(run) = cursor.next_run() {
                    if run.cause != SilenceCause::NotStarted {
                        r.longest = r.longest.max(run.frames);
                    }
                }
            }
        }
        let rate = r.info.sample_rate;
        let c = counts.unwrap_or_default();
        let unheard = c.received == 0 && r.began.elapsed() >= NOT_HEARD_AFTER;
        ListenStats {
            state: if unheard {
                not_heard_word(r.multicast, r.sent).to_string()
            } else {
                state_word(state.as_ref().map(|s| s.fine))
            },
            unheard,
            received: c.received,
            lost: c.lost,
            late: c.late,
            duplicated: c.duplicates,
            reordered: c.reordered,
            dropouts: c.dropouts,
            underrun_frames: player.as_ref().map_or(0, |p| p.underrun_frames()),
            resyncs: c.resyncs,
            // Route does not give the receiver's interarrival jitter yet.
            jitter_ms: nan,
            longest_dropout_ms: if player.is_some() && rate > 0 {
                r.longest as f64 * 1000.0 / f64::from(rate)
            } else {
                nan
            },
            delay_ms: state.and_then(|s| s.delay_ms).map_or(nan, f64::from),
            margin_ms: margin,
            rate_correction_ppm: player.as_ref().map_or(nan, |p| p.read().0),
        }
    }
}

/// How long the listening waits for the stream's first packet before saying it is not heard.
pub const NOT_HEARD_AFTER: Duration = Duration::from_secs(4);

/// What is said when nothing has arrived. A stream the core knows is not being sent (its
/// engine no longer answers, its send is off, its announcement went) is said to be so. A
/// multicast stream that is sent and does not reach the phone is most often a Wi-Fi that keeps
/// multicast off the air (or an app without the multicast entitlement), which the person can do
/// nothing about from here but should know.
fn not_heard_word(multicast: bool, sent: bool) -> &'static str {
    if !sent {
        "not heard: the stream is not being sent"
    } else if multicast {
        "not heard: this Wi-Fi does not pass multicast to the phone"
    } else {
        "not heard: nothing has arrived from the stream"
    }
}

/// The state in the routing page's words (anyway-route-core `view::fine_text`); "starting"
/// before the engine has said.
fn state_word(fine: Option<Fine>) -> String {
    fine.map_or("starting", anyway_route::core::view::fine_text)
        .to_string()
}

fn csv_line(unix_ms: u64, stream: &str, s: &ListenStats) -> String {
    let f = |v: f64| {
        if v.is_nan() {
            String::new()
        } else {
            format!("{v:.3}")
        }
    };
    let quoted = |t: &str| format!("\"{}\"", t.replace('"', "\"\""));
    format!(
        "{unix_ms},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
        quoted(stream),
        quoted(&s.state),
        s.received,
        s.lost,
        s.late,
        s.duplicated,
        s.reordered,
        s.dropouts,
        s.underrun_frames,
        s.resyncs,
        f(s.jitter_ms),
        f(s.longest_dropout_ms),
        f(s.delay_ms),
        f(s.margin_ms),
        f(s.rate_correction_ppm),
    )
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn open_csv(path: &Path) -> io::Result<File> {
    let new = !path.exists();
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    if new {
        writeln!(f, "{STATS_HEADER}")?;
    }
    Ok(f)
}

/// The phone's listening: one engine, with a receive for each stream the Listen patch names
/// (at most [`MAX_RECEIVES`]).
pub struct Listener {
    state_dir: PathBuf,
    /// Where the phone is: read when the engine starts.
    here: crate::Here,
    audio: OpenAudio,
    active: Arc<AtomicBool>,
    running: Mutex<Option<Arc<Running>>>,
    /// One change at a time: two at once could both start an engine.
    turn: Mutex<()>,
    changed: Arc<dyn Fn() + Send + Sync>,
}

impl Listener {
    pub fn new(
        state_dir: PathBuf,
        here: crate::Here,
        audio: OpenAudio,
        changed: Arc<dyn Fn() + Send + Sync>,
    ) -> Listener {
        Listener {
            state_dir,
            here,
            audio,
            active: Arc::new(AtomicBool::new(true)),
            running: Mutex::new(None),
            turn: Mutex::new(()),
            changed,
        }
    }

    fn running(&self) -> Option<Arc<Running>> {
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Adds the receive of `stream` (its key) from `info` playing `map`, or, when it is held,
    /// changes its map (the same `info`) or replaces it (a new `info`: a send to the phone
    /// asked again), in place, so that it never reads as idle between the two. No other
    /// receive is touched. The engine starts with the first receive.
    pub fn set(
        &self,
        stream: &str,
        info: &StreamInfo,
        map: Vec<MapEntry>,
    ) -> Result<(), CoreError> {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let said = self.set_now(stream, info, map);
        (self.changed)();
        said
    }

    /// `set`, with the turn held.
    fn set_now(
        &self,
        stream: &str,
        info: &StreamInfo,
        map: Vec<MapEntry>,
    ) -> Result<(), CoreError> {
        let Some(r) = self.running() else {
            let r = self.start(stream, info, map)?;
            *self.running.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
            return Ok(());
        };
        let held = r
            .receives()
            .iter()
            .find(|x| x.stream == stream)
            .map(|x| (x.sub, x.info.clone()));
        match held {
            Some((sub, old)) if old == *info => {
                r.edit(|core, now, unix| core.set_map(now, unix, sub, map))
            }
            Some((sub, _)) => {
                r.edit(|core, now, unix| {
                    core.replace_subscription(now, unix, subscription(sub, info, map))
                })?;
                if let Some(x) = r.receives().iter_mut().find(|x| x.sub == sub) {
                    *x = Receive::new(sub, stream, info);
                }
                Ok(())
            }
            None => {
                if r.receives().len() >= MAX_RECEIVES {
                    return Err(CoreError::refused(
                        "the phone listens to two streams at most",
                    ));
                }
                let sub = r.edit(|core, now, unix| {
                    let id = core.patch().next_id();
                    core.add(now, unix, subscription(id, info, map))
                })?;
                r.receives().push(Receive::new(sub, stream, info));
                Ok(())
            }
        }
    }

    /// Removes the receive of `stream` only (nothing when it is not held); the engine stops
    /// with the last.
    pub fn remove(&self, stream: &str) {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        self.remove_now(stream);
    }

    /// `remove`, with the turn held.
    fn remove_now(&self, stream: &str) {
        let Some(r) = self.running() else {
            return;
        };
        let (sub, last) = {
            let mut receives = r.receives();
            let Some(i) = receives.iter().position(|x| x.stream == stream) else {
                return;
            };
            let sub = receives.remove(i).sub;
            (sub, receives.is_empty())
        };
        if last {
            self.stop_now();
        } else {
            let _ = r.edit(|core, now, unix| core.remove(now, unix, sub));
            (self.changed)();
        }
    }

    /// Starts the listen engine with its first receive.
    fn start(
        &self,
        stream: &str,
        info: &StreamInfo,
        map: Vec<MapEntry>,
    ) -> Result<Arc<Running>, CoreError> {
        std::fs::create_dir_all(&self.state_dir)
            .map_err(|e| CoreError::refused(format!("cannot write the state folder: {e}")))?;
        let clock = Clock::new();
        let (now, unix) = clock.now();
        let feeds: Feeds = Arc::new(Mutex::new(Vec::new()));
        let opener = {
            let (audio, active, feeds) = (self.audio.clone(), self.active.clone(), feeds.clone());
            Box::new(move || {
                if !active.load(Ordering::Relaxed) {
                    return Err(AUDIO_INACTIVE.to_string());
                }
                let inner = audio()?;
                // A sink opened again starts with no feeds.
                feeds.lock().unwrap_or_else(PoisonError::into_inner).clear();
                Ok(Box::new(Seam {
                    inner,
                    active: active.clone(),
                    feeds: feeds.clone(),
                }) as Box<dyn Sink>)
            })
        };
        let interface = (self.here)();
        let mut runner = Runner::new(interface, opener);
        let rules = ptp_never(&mut runner);
        let core = Core::open_with(
            Store::at(self.state_dir.join(STORE_FILE)).with_mode(Mode::ReadOnly),
            Some(&self.state_dir.join(HISTORY_FILE)),
            NewPatch {
                card: None,
                name: "Phone".to_string(),
                device: None,
                outputs: vec!["Left".to_string(), "Right".to_string()],
                input_device: None,
                inputs: Vec::new(),
                send_name: String::new(),
            },
            rules,
            true,
            now,
            unix,
        );
        let core: Shared = Arc::new(Mutex::new(core));
        let sub = {
            let mut c = lock(&core);
            let id = c.patch().next_id();
            c.add(now, unix, subscription(id, info, map))
                .map_err(|e| CoreError::refused(format!("{e:?}")))?
        };
        let changed = self.changed.clone();
        let engine = Engine::start(
            core.clone(),
            runner,
            Box::new(SessionSends::new(
                interface,
                Box::new(|| Err("the phone does not send".to_string())),
            )),
            EngineOptions {
                interface,
                lookup: Lookup::Multicast,
                discovery: Some(no_discovery()),
                tick_ms: 50,
                clock,
                sends: rules,
            },
            Box::new(move || changed()),
        )
        .map_err(|e| CoreError::refused(format!("the player could not start: {e}")))?;
        let stop = Arc::new(AtomicBool::new(false));
        let running = Arc::new(Running {
            engine: Mutex::new(Some(engine)),
            core,
            clock,
            feeds,
            receives: Mutex::new(vec![Receive::new(sub, stream, info)]),
            stop: stop.clone(),
            writer: Mutex::new(None),
        });
        // The counts of each receive, once a second, while it listens.
        let writer = {
            let (running, path) = (Arc::downgrade(&running), self.state_dir.join(STATS_FILE));
            std::thread::Builder::new()
                .name("mobile-stats".into())
                .spawn(move || {
                    let mut file = open_csv(&path).ok();
                    while !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_secs(1));
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let Some(r) = running.upgrade() else { break };
                        if let Some(f) = file.as_mut() {
                            let at = unix_ms();
                            for (stream, s) in r.report() {
                                let _ = f.write_all(csv_line(at, &stream, &s).as_bytes());
                            }
                        }
                    }
                })
                .ok()
        };
        *running
            .writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = writer;
        Ok(running)
    }

    /// Stops listening to every stream (nothing when idle).
    pub fn stop(&self) {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        self.stop_now();
    }

    /// `stop`, with the turn held.
    fn stop_now(&self) {
        let taken = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(r) = taken {
            r.end();
            (self.changed)();
        }
    }

    /// The streams held, in the order added.
    pub fn streams(&self) -> Vec<String> {
        self.running().map_or_else(Vec::new, |r| {
            r.receives().iter().map(|x| x.stream.clone()).collect()
        })
    }

    /// The map a held stream plays, as the engine has it.
    pub fn map_of(&self, stream: &str) -> Option<Vec<MapEntry>> {
        let r = self.running()?;
        let sub = r.receives().iter().find(|x| x.stream == stream)?.sub;
        r.map_of(sub)
    }

    /// The counts of each receive, in [`Listener::streams`] order; empty when idle.
    pub fn report(&self) -> Vec<(String, ListenStats)> {
        self.running().map_or_else(Vec::new, |r| r.report())
    }

    /// Tells the receive of `stream` whether it is being sent (what is said of a stream not
    /// heard); nothing when it is not held.
    pub fn set_sent(&self, stream: &str, sent: bool) {
        if let Some(r) = self.running() {
            if let Some(x) = r.receives().iter_mut().find(|x| x.stream == stream) {
                x.sent = sent;
            }
        }
    }

    /// The app's audio session is up or down: while down the output is closed, and the engine
    /// opens it again once it is up.
    pub fn set_audio_active(&self, active: bool) {
        self.active.store(active, Ordering::Relaxed);
        (self.changed)();
    }

    /// The files to share: the counts (written now as well, so that they are current) and the
    /// history, those that exist.
    pub fn export_files(&self) -> Vec<String> {
        let report = self.report();
        if !report.is_empty() {
            if let Ok(mut f) = open_csv(&self.state_dir.join(STATS_FILE)) {
                let at = unix_ms();
                for (stream, s) in &report {
                    let _ = f.write_all(csv_line(at, stream, s).as_bytes());
                }
            }
        }
        [STATS_FILE, HISTORY_FILE]
            .iter()
            .map(|n| self.state_dir.join(n))
            .filter(|p| p.exists())
            .filter_map(|p| std::path::absolute(&p).ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }

    // -----------------------------------------------------------------
    // The one-stream calls, until their callers are moved onto `set` (they go then).

    /// Plays `channels` of `stream` (its id `id`) as the only receive: one channel in both
    /// ears, two in L and R.
    pub fn listen(&self, id: &str, stream: &StreamInfo, channels: &[u16]) -> Result<(), CoreError> {
        let map = listen_map(channels, stream.channels)?;
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        for other in self.streams().into_iter().filter(|s| s != id) {
            self.remove_now(&other);
        }
        let said = self.set_now(id, stream, map);
        (self.changed)();
        said
    }

    /// The first receive's counts.
    pub fn stats(&self) -> Option<ListenStats> {
        self.report().into_iter().next().map(|(_, s)| s)
    }

    /// The first receive's stream.
    pub fn stream(&self) -> Option<String> {
        self.streams().into_iter().next()
    }
}

/// The map for `channels`: one channel to both outputs, two to left and right (the one-stream
/// calls' rule, until they go).
pub(crate) fn listen_map(channels: &[u16], of: u16) -> Result<Vec<MapEntry>, CoreError> {
    let entry = |output, channel| MapEntry { output, channel };
    if channels.iter().any(|&c| c == 0 || c > of) {
        return Err(CoreError::refused(format!(
            "no such channel: the stream has {of}"
        )));
    }
    match channels {
        [a] => Ok(vec![entry(1, *a), entry(2, *a)]),
        [a, b] => Ok(vec![entry(1, *a), entry(2, *b)]),
        _ => Err(CoreError::refused("1 or 2 channels")),
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Running {
    /// Stops the counts and the engine, and waits for both.
    fn end(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let writer = self
            .writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(w) = writer {
            let _ = w.join();
        }
        let engine = self
            .engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(e) = engine {
            e.stop();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(e) = self
            .engine
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            e.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_not_sent_is_said_so_not_blamed_on_the_wifi() {
        assert_eq!(
            not_heard_word(true, false),
            "not heard: the stream is not being sent"
        );
        assert_eq!(
            not_heard_word(false, false),
            "not heard: the stream is not being sent"
        );
        assert_eq!(
            not_heard_word(true, true),
            "not heard: this Wi-Fi does not pass multicast to the phone"
        );
        assert_eq!(
            not_heard_word(false, true),
            "not heard: nothing has arrived from the stream"
        );
    }

    #[test]
    fn a_feeds_ears_are_read_from_its_map() {
        assert_eq!(ears_of(&[Some(0), None]), vec![Ear::Left]);
        assert_eq!(ears_of(&[None, Some(1)]), vec![Ear::Right]);
        assert_eq!(ears_of(&[Some(0), Some(0)]), vec![Ear::Left, Ear::Right]);
        assert_eq!(ears_of(&[None, None]), Vec::<Ear>::new());
    }

    /// A description of a stream nothing is sent to (on loopback, so no group is joined).
    fn fixture(name: &str, port: u16) -> StreamInfo {
        StreamInfo {
            name: name.to_string(),
            origin: std::net::Ipv4Addr::LOCALHOST,
            session_id: u64::from(port),
            session_version: 1,
            destination: std::net::Ipv4Addr::LOCALHOST,
            port,
            ttl: 1,
            payload_type: 97,
            encoding: anyway_stream::proto::pcm::Encoding::L24,
            sample_rate: 48_000,
            channels: 2,
            frames_per_packet: 48,
            ref_clock: anyway_stream::proto::sdp::RefClock::Local,
            media_clock_offset: None,
            source: None,
        }
    }

    fn test_listener(tag: &str) -> (Listener, anyway_route::sink::TestSink, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "anyway-route-mobile-unit-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let sink = anyway_route::sink::TestSink::new(2, 48_000);
        let opened = sink.clone();
        let listener = Listener::new(
            dir.clone(),
            Arc::new(|| std::net::Ipv4Addr::LOCALHOST),
            Arc::new(move || Ok(Box::new(opened.clone()) as Box<dyn Sink>)),
            Arc::new(|| {}),
        );
        (listener, sink, dir)
    }

    fn on(ear: Ear, channel: u16) -> MapEntry {
        MapEntry {
            output: ear.output(),
            channel,
        }
    }

    #[test]
    fn a_third_stream_is_refused() {
        let (listener, _sink, dir) = test_listener("third");
        let (a, b, c) = (
            fixture("Stage out", 5201),
            fixture("Booth mix", 5203),
            fixture("Third", 5205),
        );
        listener.set("a", &a, vec![on(Ear::Left, 1)]).unwrap();
        listener.set("b", &b, vec![on(Ear::Right, 1)]).unwrap();
        assert_eq!(
            listener.set("c", &c, vec![on(Ear::Right, 2)]),
            Err(CoreError::refused(
                "the phone listens to two streams at most"
            ))
        );
        assert_eq!(listener.streams(), ["a", "b"]);
        assert_eq!(listener.map_of("b"), Some(vec![on(Ear::Right, 1)]));
        assert_eq!(listener.report().len(), 2);
        // A held stream's map changes in place.
        listener.set("a", &a, vec![on(Ear::Left, 2)]).unwrap();
        assert_eq!(listener.map_of("a"), Some(vec![on(Ear::Left, 2)]));
        assert_eq!(listener.streams(), ["a", "b"]);
        listener.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn removing_the_last_receive_stops_the_engine() {
        let (listener, sink, dir) = test_listener("last");
        let a = fixture("Stage out", 5207);
        listener.set("a", &a, vec![on(Ear::Left, 1)]).unwrap();
        assert_eq!(listener.streams(), ["a"]);
        listener.remove("a");
        assert!(listener.streams().is_empty());
        assert!(listener.report().is_empty());
        assert_eq!(listener.map_of("a"), None);
        // The feed is let go: retired once the output has rendered its fade.
        let mut card = sink.clone();
        for _ in 0..100 {
            card.render(480);
            card.collect();
        }
        assert_eq!(card.feeds(), 0);
        listener.remove("a"); // nothing held: nothing
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_csv_names_the_counts_as_cielo_does() {
        let s = ListenStats {
            state: "playing".into(),
            unheard: false,
            received: 10,
            lost: 1,
            late: 0,
            duplicated: 0,
            reordered: 0,
            dropouts: 0,
            underrun_frames: 0,
            resyncs: 0,
            jitter_ms: f64::NAN,
            longest_dropout_ms: 0.0,
            delay_ms: 2.5,
            margin_ms: f64::NAN,
            rate_correction_ppm: -1.25,
        };
        let line = csv_line(5, "239.69.0.1:5004|Desk", &s);
        assert_eq!(
            line,
            "5,\"239.69.0.1:5004|Desk\",\"playing\",10,1,0,0,0,0,0,0,,0.000,2.500,,-1.250\n"
        );
        assert_eq!(STATS_HEADER.split(',').count(), line.split(',').count());
    }
}
