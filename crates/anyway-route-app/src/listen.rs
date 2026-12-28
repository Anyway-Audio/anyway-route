// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Listening on the phone: Route's own engine, with the phone's sound output as its card (two
//! outputs: output 1 is Listen L, output 2 Listen R), on Anyway Stream's receiver, timed by
//! the streams' own packets. Listen L and R are two independent mono receives: one
//! subscription per distinct stream (a stream on both ears is one), at most two, added,
//! re-mapped and removed while the engine runs; the two are kept in step
//! ([`crate::listen_timing`]).
//!
//! The engine keeps its patch in memory only (its store, in `state_dir`, is never written) and
//! writes its log ([`anyway_route::log`]) to `listen.engine.log` in `state_dir`, one for as long as
//! the app runs, from the first listening on; while it listens a line of counts for each receive goes to `listen-stats.csv` there once a second.
//!
//! No PTP: see `ptp_never`, the one place that keeps the engine off it.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyway_route::discover::{Discover, DiscoveryStart};
use anyway_route::engine::{Clock, Engine, EngineOptions};
use anyway_route::levels::{LevelHub, LevelReader};
use anyway_route::log::mark::How;
use anyway_route::log::{self, Log};
use anyway_route::runner::{PtpPolicy, Runner};
use anyway_route::send_runner::SessionSends;
use anyway_route::sink::Sink;
use anyway_route_core::core::{lock, Core, NewPatch, Shared};
use anyway_route_core::levels::{Level, LevelPlan, LevelSource as _};
use anyway_route_core::patch::Follow as GoesBy;
use anyway_route_core::patch::{MapEntry, PathEntry, Subscription};
use anyway_route_core::resolve::Fine;
use anyway_route_core::send_state::{SendClock, SendRules};
use anyway_route_core::store::{Mode, Store};
use anyway_stream::browse::{Lookup, StreamEvent};
use anyway_stream::clock::ClockSource;
use anyway_stream::delivery::{RunCursor, SilenceCause};
use anyway_stream::playout::LinkOffset;
use anyway_stream::proto::sdp::StreamInfo;
use anyway_stream_audio::{AddError, FeedConfig, FeedId, FeedStart, PlayerStats};

pub use anyway_route_core::view::Ear;

use crate::api::{CoreError, ListenStats};
use crate::listen_timing::{
    self, shared_timeline, told_lateness, FollowClock, ListenTiming, LATE_EVERY, REPAIR_AFTER,
};

/// What the log's files are named after: `listen.engine.log`, and `listen.engine.1.log`, the full
/// one before it.
const LOG_STEM: &str = "listen";
/// The file names in `state_dir`.
pub const LOG_FILE: &str = "listen.engine.log";
pub const STATS_FILE: &str = "listen-stats.csv";
const STORE_FILE: &str = "listen-patch.toml";

/// The CSV's columns, in ListenStats' names.
pub const STATS_HEADER: &str = "unix_ms,stream,state,received,lost,late,duplicated,reordered,\
dropouts,underrun_frames,resyncs,jitter_ms,longest_dropout_ms,delay_ms,margin_ms,\
rate_correction_ppm";

/// How long the app waits for its log's disk.
const LOG_WAIT: Duration = Duration::from_secs(1);

struct LogTime(Clock);

impl log::Time for LogTime {
    fn now(&self) -> (u64, u64) {
        self.0.now()
    }
}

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

/// A feed the sink plays: which ears its map plays, what it is timed by, and its counts.
struct Feed {
    id: FeedId,
    ears: Vec<Ear>,
    /// The receive it is of, as the listener wrote it for these ears (None if not known).
    stream: Option<(String, StreamInfo)>,
    media_offset: u32,
    /// Its own clock and lateness, as the receive gave them.
    own_clock: Arc<dyn ClockSource>,
    own_late: Arc<AtomicU32>,
    /// The lateness it is told (in its own frames), and its rate: see [`told_lateness`].
    told_late: Arc<AtomicU32>,
    rate: u32,
    stats: Arc<PlayerStats>,
    /// Played by another feed's clock: this feed is the follower.
    follows: Option<Follow>,
    /// Its streams and the other's name one media clock, but it arrived not stream-timed.
    cannot_tell: bool,
}

/// A follower's pairing with its leader.
struct Follow {
    /// None once the leader's feed has gone: alone for good.
    leader: Option<FeedId>,
    paired: Arc<AtomicBool>,
    /// The leader has been seen playing since the pairing began (a leader not playing yet has
    /// not stopped), and since when it plays now.
    seen: bool,
    since: Option<Instant>,
    /// The follower's own stream has been seen playing, and plays now: one that stops leaves
    /// its ear silent, and the ears are not in step.
    own_seen: bool,
    own_playing: bool,
}

/// What the sound output and the listener share: the receives' descriptions by the ears they
/// play (written by the listener before the engine changes the receive), and the feeds of the
/// sink open now.
struct Pairing {
    wanted: Vec<(String, Vec<Ear>, StreamInfo)>,
    live: Vec<Feed>,
}

type Paired = Arc<Mutex<Pairing>>;

fn pairing(p: &Paired) -> std::sync::MutexGuard<'_, Pairing> {
    p.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Pairing {
    fn new() -> Pairing {
        Pairing {
            wanted: Vec::new(),
            live: Vec::new(),
        }
    }

    /// `stream` is to play `ears` from `info`.
    fn want(&mut self, stream: &str, ears: Vec<Ear>, info: &StreamInfo) {
        self.wanted.retain(|(s, _, _)| s != stream);
        self.wanted.push((stream.to_string(), ears, info.clone()));
    }

    fn unwant(&mut self, stream: &str) {
        self.wanted.retain(|(s, _, _)| s != stream);
    }

    /// The feed heard on `ears`, or, where none is yet, the newest for them: one that waits to take
    /// over counts what nobody hears.
    fn feed(&self, ears: &[Ear]) -> Option<&Feed> {
        let on = |f: &&Feed| !ears.is_empty() && f.ears == ears;
        let heard = |f: &&Feed| on(f) && f.stats.start() == FeedStart::Began;
        let newest = self.live.iter().rev();
        newest
            .clone()
            .find(heard)
            .or_else(|| newest.clone().find(on))
    }

    /// Feed `id` goes. A feed of the same receive that replaced it (a map change: the same session, so
    /// the same clock) leads on; else a follower of it is alone now, for good.
    fn gone(&mut self, id: FeedId) {
        let Some(at) = self.live.iter().position(|f| f.id == id) else {
            return;
        };
        let key = |f: &Feed| f.stream.as_ref().map(|(k, _)| k.clone());
        let gone = key(&self.live.remove(at));
        let successor = gone.and_then(|k| {
            let mut newest = self.live.iter().rev();
            newest.find(|f| key(f).as_ref() == Some(&k)).map(|f| f.id)
        });
        for f in &mut self.live {
            if let Some(follow) = f.follows.as_mut().filter(|w| w.leader == Some(id)) {
                follow.leader = successor;
                if successor.is_none() {
                    follow.paired.store(false, Ordering::Relaxed);
                }
            }
        }
    }

    /// The feeds taken back before anybody heard them, or whose output is gone.
    fn forget_unheard(&mut self) {
        let never = self.live.iter();
        let never = never.filter(|f| f.stats.start() == FeedStart::Never);
        for id in never.map(|f| f.id).collect::<Vec<_>>() {
            self.gone(id);
        }
    }

    /// The follower whose leader still plays, and that leader.
    fn pair(&self) -> Option<(&Feed, &Follow, &Feed)> {
        self.pairs().next()
    }

    /// Every follower whose leader still plays, and that leader: two while a map change hands
    /// the follower's feed over to its successor.
    fn pairs(&self) -> impl Iterator<Item = (&Feed, &Follow, &Feed)> {
        self.live.iter().filter_map(|f| {
            let follow = f.follows.as_ref()?;
            let leader = self.live.iter().find(|l| Some(l.id) == follow.leader)?;
            Some((f, follow, leader))
        })
    }
}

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
/// audio session is down (so the engine lets it go and opens it again when it is up), keeping
/// each feed's PlayerStats for the counts, and keeping two feeds in step
/// ([`crate::listen_timing`]).
struct Seam {
    inner: Box<dyn Sink>,
    active: Arc<AtomicBool>,
    pairing: Paired,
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
        let mut p = pairing(&self.pairing);
        let stream = p
            .wanted
            .iter()
            .find(|(_, e, _)| *e == ears)
            .map(|(s, _, i)| (s.clone(), i.clone()));
        // Every feed is told one lateness: the latest of the receives' own, in time.
        let told_late = Arc::new(AtomicU32::new(config.running_late.load(Ordering::Relaxed)));
        let own_late = std::mem::replace(&mut config.running_late, told_late.clone());
        let own_clock = config.clock.clone();
        let media_offset = config.media.offset;
        let (mut follows, mut cannot_tell) = (None, false);
        let leader = stream.as_ref().and_then(|(key, info)| {
            // A feed of another stream that follows this one's (its feed a map change is
            // replacing now) is not a leader: this feed leads, and is handed the follower when
            // the feed it replaces goes.
            let of_this = |id: FeedId| {
                p.live
                    .iter()
                    .any(|x| x.id == id && x.stream.as_ref().is_some_and(|(k, _)| k == key))
            };
            // The newest: a feed a map change replaced plays on only until its successor sounds.
            p.live
                .iter()
                .rev()
                .filter(|l| {
                    !l.follows
                        .as_ref()
                        .and_then(|w| w.leader)
                        .is_some_and(of_this)
                })
                .filter_map(|l| Some((l, l.stream.as_ref()?)))
                .find(|(_, (k, _))| k != key)
                .and_then(|(l, (_, li))| Some((l, shared_timeline(li, info)?)))
        });
        if let (Some((l, shift)), Some((_, info))) = (leader, &stream) {
            if media_offset == 0 && l.media_offset == 0 {
                let paired = Arc::new(AtomicBool::new(true));
                config.clock = Arc::new(FollowClock::new(
                    l.own_clock.clone(),
                    own_clock.clone(),
                    shift,
                    info.sample_rate,
                    paired.clone(),
                ));
                follows = Some(Follow {
                    leader: Some(l.id),
                    paired,
                    seen: false,
                    since: None,
                    own_seen: false,
                    own_playing: false,
                });
            } else {
                cannot_tell = true;
            }
        }
        let (id, stats) = self.inner.add(config)?;
        p.live.push(Feed {
            id,
            ears,
            stream,
            media_offset,
            own_clock,
            own_late,
            told_late,
            rate,
            stats: stats.clone(),
            follows,
            cannot_tell,
        });
        Ok((id, stats))
    }

    fn remove(&mut self, id: FeedId) {
        pairing(&self.pairing).gone(id);
        self.inner.remove(id)
    }

    /// Its entry stays until the mixer has said that nobody has heard it: it may have begun, and lead.
    fn remove_unheard(&mut self, id: FeedId) -> bool {
        self.inner.remove_unheard(id)
    }

    fn collect(&mut self) {
        self.inner.collect();
        pairing(&self.pairing).forget_unheard();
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

/// The listen engine's subscription for `info`, playing `map`: by its description, until it is
/// announced so.
fn subscription(id: u32, info: &StreamInfo, map: Vec<MapEntry>) -> Subscription {
    Subscription {
        id,
        label: info.name.clone(),
        name: info.name.clone(),
        identity: None,
        follow: Some(GoesBy::Sdp),
        enabled: true,
        last_ptp: false,
        redundant_set: 0,
        delay_us: None,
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
    pairing: Paired,
    /// In the order added.
    receives: Mutex<Vec<Receive>>,
    /// The listener's: whether the app can receive multicast.
    can_multicast: Arc<AtomicBool>,
    /// What each ear is given, read beside the sound.
    levels: Mutex<LevelReader>,
    stop: Arc<AtomicBool>,
    writer: Mutex<Option<JoinHandle<()>>>,
    /// Keeps the shared lateness and the pairing up to date, every [`LATE_EVERY`].
    pairer: Mutex<Option<JoinHandle<()>>>,
}

/// How the ears are timed, as the history says it.
fn timing_words(t: &ListenTiming) -> String {
    match t {
        ListenTiming::Silent => "listening: silent".into(),
        ListenTiming::OneEar => "listening: one ear".into(),
        ListenTiming::OneStream => "listening: one stream in both ears".into(),
        ListenTiming::SharedClock => "listening: the ears in step by timestamp".into(),
        ListenTiming::ByArrival { why } => format!("listening: the ears by arrival: {why}"),
    }
}

impl Running {
    /// How the ears are timed now.
    fn timing(&self) -> ListenTiming {
        let subs: Vec<u32> = self.receives().iter().map(|x| x.sub).collect();
        match subs.as_slice() {
            [] => ListenTiming::Silent,
            [one] => {
                let ears = self.map_of(*one).map(|m| ears_of_map(&m));
                if ears.is_some_and(|e| e.len() == 2) {
                    ListenTiming::OneStream
                } else {
                    ListenTiming::OneEar
                }
            }
            _ => {
                let p = pairing(&self.pairing);
                let why = if let Some((follower, follow, leader)) = p.pair() {
                    let name_of = |f: &Feed| {
                        let name = f.stream.as_ref().map_or("", |(_, i)| i.name.as_str());
                        anyway_route_core::view::display_name(name)
                    };
                    if follow.own_seen && !follow.own_playing {
                        listen_timing::stopped(&name_of(follower))
                    } else if follow.paired.load(Ordering::Relaxed) {
                        return ListenTiming::SharedClock;
                    } else {
                        listen_timing::stopped(&name_of(leader))
                    }
                } else if p.live.iter().any(|f| f.cannot_tell) {
                    listen_timing::CANNOT_TELL.to_string()
                } else {
                    listen_timing::NOT_ONE_CLOCK.to_string()
                };
                ListenTiming::ByArrival { why }
            }
        }
    }

    /// One look, every [`LATE_EVERY`]: every feed told the latest lateness in time
    /// ([`told_lateness`]); the follower off its leader's clock while the leader does not play
    /// (once it has), and on it again after [`REPAIR_AFTER`] of playing; a change of timing
    /// said in the history.
    fn tick(&self, last: &mut Option<ListenTiming>) {
        let lead = {
            let p = pairing(&self.pairing);
            // Known limit (review finding 5, in the backlog): a follower's own lateness is its
            // receive's, measured against its own stream clock (its arrivals), even while it
            // plays on its leader's clock; how late it runs against the leader's timeline is
            // not what is shared.
            let own: Vec<(u32, u32)> = p
                .live
                .iter()
                .map(|f| (f.own_late.load(Ordering::Relaxed), f.rate))
                .collect();
            for (f, told) in p.live.iter().zip(told_lateness(&own)) {
                f.told_late.store(told, Ordering::Relaxed);
            }
            let key = |f: &Feed| f.stream.as_ref().map(|(k, _)| k.clone());
            p.pairs()
                .map(|(f, _, l)| (f.id, key(f), key(l)))
                .collect::<Vec<_>>()
        };
        let receiving = |key: Option<String>| {
            let sub = key.and_then(|k| {
                self.receives()
                    .iter()
                    .find(|x| x.stream == k)
                    .map(|x| x.sub)
            });
            sub.is_some_and(|s| {
                lock(&self.core)
                    .state(s)
                    .is_some_and(|st| st.fine == Fine::Receiving)
            })
        };
        for (follower, own, key) in lead {
            let own_playing = receiving(own);
            let playing = receiving(key);
            let now = Instant::now();
            let mut p = pairing(&self.pairing);
            if let Some(w) = p
                .live
                .iter_mut()
                .find(|f| f.id == follower)
                .and_then(|f| f.follows.as_mut())
            {
                w.own_seen |= own_playing;
                w.own_playing = own_playing;
                if playing {
                    w.seen = true;
                    let since = *w.since.get_or_insert(now);
                    if !w.paired.load(Ordering::Relaxed) && now - since >= REPAIR_AFTER {
                        w.paired.store(true, Ordering::Relaxed);
                    }
                } else {
                    w.since = None;
                    if w.seen {
                        w.paired.store(false, Ordering::Relaxed);
                    }
                }
            }
        }
        let t = self.timing();
        if last.as_ref() != Some(&t) {
            if last.is_some() {
                let (_, unix) = self.clock.now();
                lock(&self.core).say(unix, 0, timing_words(&t));
            }
            *last = Some(t);
        }
    }

    fn receives(&self) -> std::sync::MutexGuard<'_, Vec<Receive>> {
        self.receives.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One edit of the engine's core, at the engine's time.
    fn edit<T>(
        &self,
        f: impl FnOnce(&mut Core, u64, u64) -> Result<T, anyway_route_core::core::Refused>,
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
        let player = pairing(&self.pairing).feed(&ears).map(|f| f.stats.clone());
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
                not_heard_word(
                    r.multicast,
                    r.sent,
                    self.can_multicast.load(Ordering::Relaxed),
                )
                .to_string()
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
/// multicast stream that is sent and does not reach an app that cannot receive multicast
/// (`app_multicast` false: its build does not claim the multicast entitlement yet) is said to
/// be the app's, so that no one looks at the Wi-Fi for it. Else a multicast stream that does
/// not reach the phone is most often a Wi-Fi that keeps multicast off the air, which the
/// person can do nothing about from here but should know.
fn not_heard_word(multicast: bool, sent: bool, app_multicast: bool) -> &'static str {
    if !sent {
        "not heard: the stream is not being sent"
    } else if multicast && !app_multicast {
        "not heard: this version of the app can't receive multicast streams yet"
    } else if multicast {
        "not heard: this Wi-Fi does not pass multicast to the phone"
    } else {
        "not heard: nothing has arrived from the stream"
    }
}

/// The state in the routing page's words (anyway-route-core `view::fine_text`); "starting"
/// before the engine has said.
fn state_word(fine: Option<Fine>) -> String {
    fine.map_or("starting", anyway_route_core::view::fine_text)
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
    /// Whether the app can receive multicast ([`Listener::set_can_multicast`]).
    can_multicast: Arc<AtomicBool>,
    running: Mutex<Option<Arc<Running>>>,
    /// One change at a time: two at once could both start an engine.
    turn: Mutex<()>,
    log: OnceLock<Log>,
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
            can_multicast: Arc::new(AtomicBool::new(true)),
            running: Mutex::new(None),
            turn: Mutex::new(()),
            log: OnceLock::new(),
            changed,
        }
    }

    /// The log, opened when it is first asked for. It writes by a thread of its own: a disk that
    /// hangs holds no listening up.
    fn log(&self) -> &Log {
        self.log.get_or_init(|| {
            let (log, _) = Log::open(log::Options {
                folder: Some(self.state_dir.clone()),
                state: None,
                stem: LOG_STEM.to_string(),
                small: true,
                version: env!("CARGO_PKG_VERSION"),
                boot: None,
                time: Arc::new(LogTime(Clock::new())),
                panics: |_| {},
            });
            log
        })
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
        let of = info.channels;
        if map.iter().any(|m| m.channel == 0 || m.channel > of) {
            return Err(CoreError::refused(format!(
                "no such channel: the stream has {of}"
            )));
        }
        let Some(r) = self.running() else {
            let r = self.start(stream, info, map)?;
            *self.running.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
            return Ok(());
        };
        let held = r
            .receives()
            .iter()
            .find(|x| x.stream == stream)
            .map(|x| x.sub);
        if held.is_none() && r.receives().len() >= MAX_RECEIVES {
            return Err(CoreError::refused(
                "the phone listens to two streams at most",
            ));
        }
        // What the sound output is to know of the feeds the change makes, before it makes them.
        let before = pairing(&r.pairing).wanted.clone();
        {
            let ears = ears_of_map(&map);
            let mut p = pairing(&r.pairing);
            // The outputs `map` names are taken from any other receive (as the core does).
            for (_, e, _) in p.wanted.iter_mut().filter(|(s, _, _)| s != stream) {
                e.retain(|x| !ears.contains(x));
            }
            p.want(stream, ears, info);
        }
        let said = self.change(&r, held, stream, info, map);
        if said.is_err() {
            pairing(&r.pairing).wanted = before;
        }
        said
    }

    /// The change `set` makes on a running engine.
    fn change(
        &self,
        r: &Running,
        held: Option<u32>,
        stream: &str,
        info: &StreamInfo,
        map: Vec<MapEntry>,
    ) -> Result<(), CoreError> {
        let held = held.and_then(|sub| {
            r.receives()
                .iter()
                .find(|x| x.sub == sub)
                .map(|x| (x.sub, x.info.clone()))
        });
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
        pairing(&r.pairing).unwant(stream);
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
        let paired: Paired = Arc::new(Mutex::new(Pairing::new()));
        pairing(&paired).want(stream, ears_of_map(&map), info);
        let opener = {
            let (audio, active, paired) = (self.audio.clone(), self.active.clone(), paired.clone());
            Box::new(move || {
                if !active.load(Ordering::Relaxed) {
                    return Err(AUDIO_INACTIVE.to_string());
                }
                let inner = audio()?;
                // A sink opened again starts with no feeds.
                pairing(&paired).live.clear();
                Ok(Box::new(Seam {
                    inner,
                    active: active.clone(),
                    pairing: paired.clone(),
                }) as Box<dyn Sink>)
            })
        };
        let interface = (self.here)();
        let mut runner = Runner::new(interface, opener);
        let rules = ptp_never(&mut runner);
        let hub = Arc::new(LevelHub::default());
        runner.set_level_hub(hub.clone());
        let log = self.log();
        log.engine_starts();
        let core = Core::open_with(
            Store::at(self.state_dir.join(STORE_FILE)).with_mode(Mode::ReadOnly),
            Some(Arc::new(log.clone())),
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
            pairing: paired,
            receives: Mutex::new(vec![Receive::new(sub, stream, info)]),
            can_multicast: self.can_multicast.clone(),
            levels: Mutex::new(LevelReader::new(hub)),
            stop: stop.clone(),
            writer: Mutex::new(None),
            pairer: Mutex::new(None),
        });
        // The pairing, every LATE_EVERY, while it listens.
        let pairer = {
            let (running, stop) = (Arc::downgrade(&running), stop.clone());
            std::thread::Builder::new()
                .name("mobile-pair".into())
                .spawn(move || {
                    let mut last = None;
                    while !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(LATE_EVERY);
                        let Some(r) = running.upgrade() else { break };
                        r.tick(&mut last);
                    }
                })
                .ok()
        };
        *running
            .pairer
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = pairer;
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

    /// The level of what each ear plays since the last call ([`crate::levels::OwnLevels`]);
    /// measured only between a call with `on` and one without.
    pub fn levels(&self, on: bool) -> [Option<Level>; 2] {
        // No session, no sound: what still comes in is heard by nobody.
        let running = self
            .running()
            .filter(|_| self.active.load(Ordering::Relaxed));
        let Some(r) = running else {
            return [None; 2];
        };
        let (plan, plays) = {
            let core = lock(&r.core);
            let plan = LevelPlan::of(core.patch());
            // What comes in for an ear whose sound does not run is heard by nobody either.
            let plays = |ear: usize| {
                let of = plan.receives.get(ear).copied().flatten();
                let state = of.and_then(|(sub, _)| core.state(sub));
                state.is_some_and(|s| s.fine == Fine::Receiving)
            };
            let plays = [plays(0), plays(1)];
            (plan, plays)
        };
        let mut levels = r.levels.lock().unwrap_or_else(PoisonError::into_inner);
        levels.watch(on);
        if !on {
            return [None; 2];
        }
        let read = levels.read(&plan).receives;
        [0, 1].map(|ear| read.get(ear).copied().flatten().filter(|_| plays[ear]))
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

    /// The description a held stream is played from.
    pub fn info_of(&self, stream: &str) -> Option<StreamInfo> {
        let r = self.running()?;
        let info = r
            .receives()
            .iter()
            .find(|x| x.stream == stream)
            .map(|x| x.info.clone());
        info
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

    /// Which stream's feed follows which's clock now, (follower, leader), by stream: for
    /// tests and the history.
    #[doc(hidden)]
    pub fn followers(&self) -> Vec<(String, String)> {
        let Some(r) = self.running() else {
            return Vec::new();
        };
        let p = pairing(&r.pairing);
        let key = |f: &Feed| f.stream.as_ref().map(|(k, _)| k.clone());
        p.pairs()
            .filter_map(|(f, _, l)| Some((key(f)?, key(l)?)))
            .collect()
    }

    /// How the ears are timed now.
    pub fn timing(&self) -> ListenTiming {
        self.running().map_or(ListenTiming::Silent, |r| r.timing())
    }

    /// Whether the app can receive multicast at all (true until told): an iPhone app needs
    /// Apple's multicast entitlement, and one built without it hears no multicast on any
    /// network, which is what a multicast stream not heard is then said to be.
    pub fn set_can_multicast(&self, can: bool) {
        self.can_multicast.store(can, Ordering::Relaxed);
    }

    pub fn can_multicast(&self) -> bool {
        self.can_multicast.load(Ordering::Relaxed)
    }

    /// The app's audio session is up or down: while down the output is closed, and the engine
    /// opens it again once it is up.
    pub fn set_audio_active(&self, active: bool) {
        self.active.store(active, Ordering::Relaxed);
        (self.changed)();
    }

    /// The files to share: the counts (written now as well, so that they are current) and the
    /// log, those that exist.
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
        if let Some(log) = self.log.get() {
            log.flush(LOG_WAIT);
        }
        let names = log::names(&self.state_dir, LOG_STEM);
        [self.state_dir.join(STATS_FILE), names.old, names.log]
            .into_iter()
            .filter(|p| p.exists())
            .filter_map(|p| std::path::absolute(&p).ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop();
        if let Some(log) = self.log.get() {
            // Its thread ends with it, and lets go of the file.
            log.end(How::Stopped, "".into(), LOG_WAIT);
        }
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
        let pairer = self
            .pairer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(p) = pairer {
            let _ = p.join();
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
        for app in [true, false] {
            assert_eq!(
                not_heard_word(true, false, app),
                "not heard: the stream is not being sent"
            );
            assert_eq!(
                not_heard_word(false, false, app),
                "not heard: the stream is not being sent"
            );
            assert_eq!(
                not_heard_word(false, true, app),
                "not heard: nothing has arrived from the stream"
            );
        }
        assert_eq!(
            not_heard_word(true, true, true),
            "not heard: this Wi-Fi does not pass multicast to the phone"
        );
    }

    /// An app without multicast access (the entitlement not granted yet, the build switched
    /// off) cannot hear a multicast stream on any network: that is said, and the Wi-Fi is not
    /// blamed.
    #[test]
    fn an_app_without_multicast_access_says_so_and_does_not_blame_the_wifi() {
        let words = not_heard_word(true, true, false);
        assert_eq!(
            words,
            "not heard: this version of the app can't receive multicast streams yet"
        );
        assert!(!words.contains("Wi-Fi"));
        assert!(!words.contains("network"));
    }

    #[test]
    fn the_listener_can_receive_multicast_unless_told_otherwise() {
        let l = Listener::new(
            std::env::temp_dir(),
            Arc::new(|| std::net::Ipv4Addr::LOCALHOST),
            Arc::new(|| Err("no output".to_string())),
            Arc::new(|| {}),
        );
        assert!(l.can_multicast());
        l.set_can_multicast(false);
        assert!(!l.can_multicast());
    }

    #[test]
    fn a_feeds_ears_are_read_from_its_map() {
        assert_eq!(ears_of(&[Some(0), None]), vec![Ear::Left]);
        assert_eq!(ears_of(&[None, Some(1)]), vec![Ear::Right]);
        assert_eq!(ears_of(&[Some(0), Some(0)]), vec![Ear::Left, Ear::Right]);
        assert_eq!(ears_of(&[None, None]), Vec::<Ear>::new());
    }

    /// The feed that leads is taken back before anybody heard it: until the output has answered, the
    /// other ear follows it, and then it follows the one that plays on, of the same stream.
    #[test]
    fn a_leader_taken_back_unheard_leaves_the_other_ear_to_the_one_before_it() {
        use anyway_stream::clock::{ClockModel, MediaClock};
        use anyway_stream::proto::sdp::RefClock;

        struct Fixed(ClockModel);
        impl ClockSource for Fixed {
            fn clock(&self) -> Option<ClockModel> {
                Some(self.0)
            }
            fn try_clock(&self) -> Option<Option<ClockModel>> {
                Some(Some(self.0))
            }
            fn stream_timed(&self) -> Option<bool> {
                Some(true)
            }
        }
        let sink = anyway_route::sink::TestSink::new(2, 48_000);
        let paired: Paired = Arc::new(Mutex::new(Pairing::new()));
        let of = |name: &str, port| StreamInfo {
            ref_clock: RefClock::PtpTraceable,
            media_clock_offset: Some(0),
            ..fixture(name, port)
        };
        pairing(&paired).want("one", vec![Ear::Left], &of("one", 5004));
        pairing(&paired).want("two", vec![Ear::Right], &of("two", 5006));
        let mut seam = Seam {
            inner: Box::new(sink.clone()),
            active: Arc::new(AtomicBool::new(true)),
            pairing: paired.clone(),
        };
        let mut add = |map: [Option<u16>; 2]| {
            let (writer, reader) = anyway_stream::ring::ring(1, 65_536);
            let clock = Arc::new(Fixed(ClockModel::fixed(0, 1_000_000_000)));
            let media = MediaClock {
                sample_rate: 48_000,
                offset: 0,
            };
            let offset = LinkOffset::told(48_000, 480);
            let config = FeedConfig::new(reader, clock, media, offset, 1, map.to_vec());
            let id = seam.add(config).unwrap().0;
            (id, writer)
        };
        let leads = |p: &Paired| {
            let p = pairing(p);
            let follow = p.live.iter().find_map(|f| f.follows.as_ref());
            follow.map(|f| (f.leader, f.paired.load(Ordering::Relaxed)))
        };
        let (left, right) = ([Some(0), None], [None, Some(0)]);
        // It begins alone on its output, though nothing is sent.
        let (first, _a) = add(left);
        (0..30).for_each(|_| drop(sink.render(480)));
        // Another feed of the same stream (a change of its map), which waits; the other ear follows
        // that, as the newest.
        let (second, _b) = add(left);
        let (_, _c) = add(right);
        assert_eq!(leads(&paired), Some((Some(second), true)));
        assert!(seam.remove_unheard(second));
        assert_eq!(
            leads(&paired),
            Some((Some(second), true)),
            "not answered yet"
        );
        sink.render(480);
        seam.collect();
        assert_eq!(leads(&paired), Some((Some(first), true)));
        assert_eq!(pairing(&paired).live.len(), 2);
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
    fn a_channel_beyond_the_stream_is_refused_and_changes_nothing() {
        let (listener, _sink, dir) = test_listener("beyond");
        let a = fixture("Stage out", 5209);
        let refused = Err(CoreError::refused("no such channel: the stream has 2"));
        assert_eq!(listener.set("a", &a, vec![on(Ear::Left, 3)]), refused);
        assert!(listener.streams().is_empty());
        listener.set("a", &a, vec![on(Ear::Left, 2)]).unwrap();
        assert_eq!(listener.set("a", &a, vec![on(Ear::Left, 0)]), refused);
        assert_eq!(listener.map_of("a"), Some(vec![on(Ear::Left, 2)]));
        assert_eq!(listener.info_of("a"), Some(a));
        assert_eq!(listener.info_of("b"), None);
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
