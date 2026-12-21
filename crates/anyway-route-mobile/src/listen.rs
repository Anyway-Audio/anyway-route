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

use crate::api::{CoreError, ListenStats};

/// The subscription's id in the listen engine.
const SUB: u32 = 1;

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

/// The sink the engine is given: the one `OpenAudio` opened, failing while the app says its
/// audio session is down (so the engine lets it go and opens it again when it is up), and
/// keeping each feed's PlayerStats for the counts.
struct Seam {
    inner: Box<dyn Sink>,
    active: Arc<AtomicBool>,
    stats: Arc<Mutex<Option<Arc<PlayerStats>>>>,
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
        let (id, stats) = self.inner.add(config)?;
        *self.stats.lock().unwrap_or_else(PoisonError::into_inner) = Some(stats.clone());
        Ok((id, stats))
    }

    fn remove(&mut self, id: FeedId) {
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
// One listen.

/// The map for `channels`: one channel to both outputs, two to left and right.
pub fn listen_map(channels: &[u16], of: u16) -> Result<Vec<MapEntry>, CoreError> {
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

/// What a listen running holds.
struct Running {
    engine: Mutex<Option<Engine>>,
    core: Shared,
    stats: Arc<Mutex<Option<Arc<PlayerStats>>>>,
    /// The longest silence after playing began, in frames, and the cursor that reads them.
    longest: Mutex<(u64, Option<RunCursor>)>,
    rate: u32,
    stream: String,
    /// When the listening began, and whether the stream is multicast: what is said when
    /// nothing has arrived [`NOT_HEARD_AFTER`] on.
    began: Instant,
    multicast: bool,
    /// Whether the stream is being sent as far as the core can tell ([`Listener::set_sent`]):
    /// what is said of a stream not heard is that it is not sent, not that the Wi-Fi lost it.
    sent: AtomicBool,
    stop: Arc<AtomicBool>,
    writer: Mutex<Option<JoinHandle<()>>>,
}

impl Running {
    fn stats(&self) -> ListenStats {
        let nan = f64::NAN;
        let core = lock(&self.core);
        let state = core.state(SUB);
        let counts = core.counters(SUB).map(|c| c.since_start);
        let player = self
            .stats
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let margin = core
            .health()
            .link_summary(SUB)
            .and_then(|l| l.headroom_ms)
            .unwrap_or(nan);
        let mut longest = self.longest.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(p) = &player {
            let (most, cursor) = &mut *longest;
            let cursor = cursor.get_or_insert_with(|| p.silence_runs());
            while let Some(run) = cursor.next_run() {
                if run.cause != SilenceCause::NotStarted {
                    *most = (*most).max(run.frames);
                }
            }
        }
        let c = counts.unwrap_or_default();
        let unheard = c.received == 0 && self.began.elapsed() >= NOT_HEARD_AFTER;
        ListenStats {
            state: if unheard {
                not_heard_word(self.multicast, self.sent.load(Ordering::Relaxed)).to_string()
            } else {
                state_word(state.map(|s| s.fine))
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
            longest_dropout_ms: if player.is_some() && self.rate > 0 {
                longest.0 as f64 * 1000.0 / f64::from(self.rate)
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

/// The phone's listening: at most one stream at a time.
pub struct Listener {
    state_dir: PathBuf,
    /// Where the phone is: read at each listen.
    here: crate::Here,
    audio: OpenAudio,
    active: Arc<AtomicBool>,
    running: Mutex<Option<Arc<Running>>>,
    /// One listen or stop at a time: two listens at once would both start an engine.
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

    /// Plays `channels` of `stream` (its id `id`); stops what played before.
    ///
    /// The same stream again (its send to the phone asked for again while listening): the
    /// listen before is ended but stays in place until this one has started, so the listening
    /// never reads as idle ([`Listener::stats`] None) between the two; it goes if this one
    /// fails to start.
    pub fn listen(&self, id: &str, stream: &StreamInfo, channels: &[u16]) -> Result<(), CoreError> {
        let map = listen_map(channels, stream.channels)?;
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let before = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .filter(|r| r.stream == id);
        match before {
            Some(r) => r.end(),
            None => self.stop_now(),
        }
        let started = self.start(id, stream, map);
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        let said = match started {
            Ok(r) => {
                *running = Some(r);
                Ok(())
            }
            Err(e) => {
                *running = None;
                Err(e)
            }
        };
        drop(running);
        (self.changed)();
        said
    }

    /// Starts the listen engine for `stream` with `map`, the listen before already ended.
    fn start(
        &self,
        id: &str,
        stream: &StreamInfo,
        map: Vec<MapEntry>,
    ) -> Result<Arc<Running>, CoreError> {
        std::fs::create_dir_all(&self.state_dir)
            .map_err(|e| CoreError::refused(format!("cannot write the state folder: {e}")))?;
        let clock = Clock::new();
        let (now, unix) = clock.now();
        let stats = Arc::new(Mutex::new(None));
        let opener = {
            let (audio, active, stats) = (self.audio.clone(), self.active.clone(), stats.clone());
            Box::new(move || {
                if !active.load(Ordering::Relaxed) {
                    return Err(AUDIO_INACTIVE.to_string());
                }
                let inner = audio()?;
                Ok(Box::new(Seam {
                    inner,
                    active: active.clone(),
                    stats: stats.clone(),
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
        lock(&core)
            .add(
                now,
                unix,
                Subscription {
                    id: SUB,
                    label: stream.name.clone(),
                    name: stream.name.clone(),
                    identity: None,
                    enabled: true,
                    last_ptp: false,
                    redundant_set: 0,
                    map,
                    paths: vec![PathEntry {
                        endpoint: SUB,
                        sdp: Some(stream.to_sdp()),
                    }],
                },
            )
            .map_err(|e| CoreError::refused(format!("{e:?}")))?;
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
            stats,
            longest: Mutex::new((0, None)),
            rate: stream.sample_rate,
            stream: id.to_string(),
            began: Instant::now(),
            multicast: stream.destination.is_multicast(),
            sent: AtomicBool::new(true),
            stop: stop.clone(),
            writer: Mutex::new(None),
        });
        // The counts, once a second, while it listens.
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
                            let _ =
                                f.write_all(csv_line(unix_ms(), &r.stream, &r.stats()).as_bytes());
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

    /// Stops listening (nothing when idle).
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

    /// The counts while listening.
    pub fn stats(&self) -> Option<ListenStats> {
        let r = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        Some(r.stats())
    }

    /// Tells the listening whether its stream is being sent (what is said of a stream not
    /// heard); nothing when idle.
    pub fn set_sent(&self, sent: bool) {
        if let Some(r) = &*self.running.lock().unwrap_or_else(PoisonError::into_inner) {
            r.sent.store(sent, Ordering::Relaxed);
        }
    }

    /// The stream listened to.
    pub fn stream(&self) -> Option<String> {
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|r| r.stream.clone())
    }

    /// The app's audio session is up or down: while down the output is closed, and the engine
    /// opens it again once it is up.
    pub fn set_audio_active(&self, active: bool) {
        self.active.store(active, Ordering::Relaxed);
        (self.changed)();
    }

    /// The files to share: the counts (written now as well, so that it is current) and the
    /// history, those that exist.
    pub fn export_files(&self) -> Vec<String> {
        if let Some(s) = self.stats() {
            let stream = self.stream().unwrap_or_default();
            if let Ok(mut f) = open_csv(&self.state_dir.join(STATS_FILE)) {
                let _ = f.write_all(csv_line(unix_ms(), &stream, &s).as_bytes());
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
    fn one_channel_is_dual_mono_two_are_left_and_right() {
        let e = |output, channel| MapEntry { output, channel };
        assert_eq!(listen_map(&[3], 4).unwrap(), vec![e(1, 3), e(2, 3)]);
        assert_eq!(listen_map(&[2, 1], 2).unwrap(), vec![e(1, 2), e(2, 1)]);
        assert_eq!(
            listen_map(&[], 2),
            Err(CoreError::refused("1 or 2 channels"))
        );
        assert_eq!(
            listen_map(&[1, 2, 1], 2),
            Err(CoreError::refused("1 or 2 channels"))
        );
        assert!(listen_map(&[3], 2).is_err());
        assert!(listen_map(&[0], 2).is_err());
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
