// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The system's virtual sound card on macOS: the Anyway Card, the Core Audio plug-in of
//! Anyway Stream (`Anyway.driver`), which every program on the Mac sees as a sound device.
//!
//! The engine owns the card through Anyway Stream's card bridge ([`MacCard`]: its
//! [`CardHost`] side to take and size the card, its [`CardIo`] side to read and write it), on
//! two threads of its own. The **card's thread** (real time: no lock, no allocation, no call
//! that blocks) makes a pass every [`PASS`] in step with the card's frame count. The
//! **control thread** does what may block, every [`CONTROL`]: it resizes the card, attaches it
//! again after it changed (the bridge's contract: off real time, tried again every 100 ms),
//! and lets go of what the card's thread is done with. Feeds' mixers and capture buffers reach
//! the card's thread through a channel, never a shared lock:
//!
//! - the engine's **outputs** (the mixer, through a declick [`Guard`]) are written to the
//!   card's *inputs*, what programs record from the card, [`AHEAD_FRAMES`] beyond the lead
//!   the card asks for;
//! - the card's *outputs*, what programs play to it, are read into a capture buffer, the
//!   engine's **inputs**, which the sends are fed from.
//!
//! The card runs at 48 kHz on this Mac's own clock (ratio 1): the mixer and the sends convert
//! between it and the streams' clocks, as they do for a sound device. Its clock logic stays in
//! the card's plug-in (the layout's `CardClock`), reached only through the bridge.
//!
//! One process owns the card: `anyway card` (Anyway Stream's command) and this engine cannot
//! both run it. The plug-in has 2 to 256 channels a side, so a side the patch gives fewer is
//! sized 2, the rest silent.
//!
//! **Several users.** The card's memory goes only to programs of the user at the Mac's screen
//! (the console user). An engine of another user (a background session of fast user
//! switching, say) is refused it: the engine goes on without the card (its sinks and sources
//! stay open and silent, nothing fails, so the engine neither stops nor is started again),
//! says so once, and asks again after [`AWAY_FIRST`], then after waits doubling to
//! [`AWAY_MOST`], and at once when this user is back at the screen. When this user leaves the
//! screen while the engine has the card, the plug-in withdraws its memory: the engine lets go
//! of the card at once and waits the same way. The memory's name never passes through here:
//! the card crate reads and maps it.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyway_card::AttachError;
use anyway_card_bridge::line::{CardIo, Reattach, Reattached, Stale};
use anyway_card_bridge::{CardHost, MacCard, OwnError};
use anyway_stream::capture::{self, CaptureReader, CaptureWriter};
use anyway_stream::net::local_now_ns;
use anyway_stream_audio::mixer::Mixer;
use anyway_stream_audio::{AddError, FeedConfig, FeedId, PlayerStats};

use crate::card::{Count, NO_OUTPUTS};
use crate::declick::Guard;
use crate::levels::{InputPoint, SinkLevels};
use crate::mixer_front::MixerFront;
use crate::runner::SinkOpener;
use crate::sink::Sink;
use crate::source::{SendFeed, SoundSource, SourceOpener};

// Built for the card's private access (layout 3 on): a build against an older card crate (a
// publish or install that took crates.io's layout 2 under the same version number) fails here.
const _: () = assert!(anyway_card_layout::LAYOUT_VERSION >= 3);

/// How long a stale card is unreachable, with /dev/console not saying this user left, before
/// the card is asked for once to learn why.
const UNREACHABLE_ASK: Duration = Duration::from_secs(2);

/// The card's rate: the plug-in's only one.
pub const RATE: u32 = 48_000;
/// How often the card's thread makes a pass.
pub const PASS: Duration = Duration::from_millis(2);
/// How often the control thread looks: the bridge's pace for attaching a card again.
pub const CONTROL: Duration = Duration::from_millis(100);
/// How long a refused resize waits before it is asked again.
pub const RESIZE_RETRY: Duration = Duration::from_secs(1);
/// How long the card's thread may go without a pass before it is said to hang; and how long the
/// line that it runs again stands, for the engine's pass to find.
const HUNG_AFTER: Duration = Duration::from_secs(1);
/// How far beyond the card's input lead the engine's outputs are written: room for a late
/// pass (10 ms and the lead's 3 ms; the card's ring holds 170 ms).
pub const AHEAD_FRAMES: u64 = 480;
/// The most frames read or written at once.
const MOST_FRAMES: usize = 2048;
/// The card's inputs kept in the capture buffer: 2 s.
const CAPTURE_FRAMES: usize = RATE as usize * 2;
/// How often the card is told its owner is still there (it may be taken after 2 s of
/// silence).
const BEAT_NS: i64 = 100_000_000;
/// How far back an unread stretch of the card's outputs is still read; one further back (a
/// stall) is skipped to the present.
const MOST_BEHIND: u64 = 4_096;
/// The fewest channels the plug-in gives a side.
pub const FEWEST: usize = 2;
/// The most a side has: its buffers are made this wide once, so a resize never allocates on
/// the card's thread.
const MOST_CHANNELS: usize = 256;
/// Room in the channels between the threads.
const CHANNEL_ROOM: usize = 64;
/// While another user is at the Mac's screen: the first wait before the card is asked for
/// again.
pub const AWAY_FIRST: Duration = Duration::from_secs(1);
/// The longest wait between two asks (each wait doubles to it).
pub const AWAY_MOST: Duration = Duration::from_secs(30);
/// Said once when the card goes to another user's Anyway.
pub const AWAY: &str = "the Anyway Card: another user is at the Mac's screen, and the card goes to that user's Anyway; this Anyway goes on without it, and takes it back when this user is at the screen again";
/// Said once when it is this user's again.
pub const BACK: &str =
    "the Anyway Card: this user is at the Mac's screen again, and the card is this Anyway's again";

/// Whether this program's user is at the Mac's screen: `None` when it cannot be told (then
/// only the card's own answer counts).
pub type AtScreen = Arc<dyn Fn() -> Option<bool> + Send + Sync>;

/// Whether this program's user owns the console (`/dev/console`), the user at the Mac's
/// screen; root (the login window) is nobody's. A cheap look (one stat), made each
/// [`CONTROL`] while the card waits: only a hint for when to ask again, never a reason to
/// take or keep the card, which the plug-in alone decides.
pub fn at_screen() -> Option<bool> {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: getuid has no preconditions and cannot fail.
    let me = unsafe { libc::getuid() };
    let console = std::fs::metadata("/dev/console").ok()?.uid();
    Some(console != 0 && console == me)
}

/// Whether nobody is at the Mac's screen: the console is root's (the login window).
pub fn nobody_at_screen() -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/dev/console").is_ok_and(|m| m.uid() == 0)
}

/// Said once when the card is refused, or withdrawn, with nobody at the Mac's screen.
pub const NOBODY: &str = "the Anyway Card: nobody is at the Mac's screen, so no Anyway has the card; this Anyway goes on without it, and takes it when this user is at the screen";

/// The words for a refusal (from [`away_words`]), as the console says who is at the screen:
/// at the login window, nobody rather than another user.
fn screen_notice(words: &'static str, nobody: bool) -> &'static str {
    if nobody && words == AWAY {
        NOBODY
    } else {
        words
    }
}

/// The card refused this program because its user is not the one at the Mac's screen (or the
/// memory it had was withdrawn for that reason): a wait, not a failure. The bridge gives these
/// as the card crate's own words, matched here against that crate's text.
fn away_refusal(error: &OwnError) -> bool {
    away_words(error).is_some()
}

/// Said once when Core Audio answers the request for the card's memory with a value meant for
/// another request, each time it is asked (Anyway Stream's AnswerNotForUs): nothing was opened.
pub const NOT_FOR_US: &str = "the Anyway Card: Core Audio answered this Anyway's request for the card with an answer meant for another program, so the card was not taken; this Anyway goes on without it and asks again";

/// The words said while the card waits for this refusal, or `None` when it is not one to wait
/// for.
fn away_words(error: &OwnError) -> Option<&'static str> {
    match error {
        OwnError::Other(words)
            if *words == AttachError::NotConsoleUser.to_string()
                || *words == AttachError::Revoked.to_string() =>
        {
            Some(AWAY)
        }
        OwnError::Other(words) if *words == AttachError::AnswerNotForUs.to_string() => {
            Some(NOT_FOR_US)
        }
        _ => None,
    }
}

/// When to ask for the card again while another user is at the Mac's screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Away {
    wait: Duration,
    next: Instant,
    seen: Option<bool>,
}

impl Away {
    /// Refused at `now`: asked again after [`AWAY_FIRST`].
    pub fn new(now: Instant) -> Away {
        Away {
            wait: AWAY_FIRST,
            next: now + AWAY_FIRST,
            seen: None,
        }
    }

    /// To ask at once (a card let go to learn why it cannot be attached again); refused then,
    /// asked again after [`AWAY_FIRST`].
    pub fn asking_now(now: Instant) -> Away {
        Away {
            wait: AWAY_FIRST / 2,
            next: now,
            seen: None,
        }
    }

    /// Whether to ask now: the wait is over, or this user just came back to the screen.
    pub fn due(&mut self, now: Instant, at_screen: Option<bool>) -> bool {
        let back = at_screen == Some(true) && self.seen != Some(true);
        self.seen = at_screen;
        if back {
            // Asked at once, and the back-off starts over: the plug-in may move the card over
            // a little after the console changes (up to about 2 s), so a refusal now is asked
            // again after AWAY_FIRST, not after the long wait reached while away.
            self.wait = AWAY_FIRST / 2;
        }
        back || now >= self.next
    }

    /// Refused again at `now`: the wait doubles, to [`AWAY_MOST`].
    pub fn refused(&mut self, now: Instant) {
        self.wait = (self.wait * 2).min(AWAY_MOST);
        self.next = now + self.wait;
    }

    /// The wait before the next ask.
    pub fn wait(&self) -> Duration {
        self.wait
    }
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `frames` of the card, in ns.
fn frames_ns(frames: f64) -> i64 {
    (frames * 1e9 / f64::from(RATE)).round() as i64
}

/// Copies `from` (`from_width` channels a frame) into `to` (`to_width`), channel by
/// channel, as many frames as both hold: channels `to` has beyond `from` are silent, those
/// `from` has beyond `to` are left out. Each sample is kept within -1..=1 (and a NaN made
/// silence), as the card asks of what is written to it.
pub fn spread(from: &[f32], from_width: usize, to: &mut [f32], to_width: usize) {
    if to_width == 0 {
        return;
    }
    let shared = from_width.min(to_width);
    for (i, frame) in to.chunks_exact_mut(to_width).enumerate() {
        for (c, sample) in frame.iter_mut().enumerate() {
            *sample = match (c < shared).then(|| from.get(i * from_width + c)).flatten() {
                Some(s) if s.is_nan() => 0.0,
                Some(s) => s.clamp(-1.0, 1.0),
                None => 0.0,
            };
        }
    }
}

/// What the engine renders on the card's thread.
struct Render {
    mixer: Box<Mixer>,
    guard: Guard,
    channels: usize,
    id: u64,
}

/// Where the card's outputs go, for the engine's inputs.
struct Capture {
    writer: CaptureWriter,
    channels: usize,
    id: u64,
}

/// From the engine to the card's thread.
enum Command {
    Render(Box<Render>),
    Capture(Box<Capture>),
    /// The sink or source with this id let go (only the one in place is taken away).
    LetGoRender(u64),
    LetGoCapture(u64),
}

/// What the card's thread hands the control thread.
#[allow(
    dead_code,
    reason = "a render or capture is held only to be dropped there"
)]
enum Handed<Io> {
    /// Done with: dropped there, off real time.
    Render(Box<Render>),
    Capture(Box<Capture>),
    /// The card went stale: attach it again and give it back.
    Stale(Io),
}

/// What the openers, sinks and sources share with the card's threads.
#[derive(Default)]
struct Shared {
    /// To the card's thread, while it runs, and what waits for room there.
    commands: Mutex<Commands>,
    /// The card's (inputs, outputs) the engine wants.
    want: Mutex<(usize, usize)>,
    /// Why the card stopped; `None` while it runs.
    trouble: Mutex<Option<String>>,
    /// A resize the card refused (asked again): not fatal.
    notice: Mutex<Option<String>>,
    /// The passes the card's thread has made, and what was last seen of them: a thread that
    /// hangs while alive makes none, and nothing else tells of it.
    passes: AtomicU64,
    rounds: Mutex<Rounds>,
    /// Counts the times the card was taken: a sink or source of an earlier run is failed.
    generation: AtomicU64,
    /// Why the last run stopped, for the sinks and sources of earlier runs.
    stopped: Mutex<Option<String>>,
    stop: AtomicBool,
    next_id: AtomicU64,
}

/// The way to the card's thread. The engine never waits for that thread: a command its full
/// channel has no room for waits here, in order, for the next command or the control thread.
#[derive(Default)]
struct Commands {
    tx: Option<SyncSender<Command>>,
    waiting: VecDeque<Command>,
}

impl Commands {
    fn send(&mut self, command: Command) {
        if self.tx.is_none() {
            return;
        }
        // What the card's thread would only take and give back is not kept, so what waits stays
        // small however long the thread takes nothing: a side opened or let go replaces the one
        // that still waits, and letting go of one that waits is done here.
        let before = self.waiting.len();
        match &command {
            Command::Render(_) => self.waiting.retain(|c| !matches!(c, Command::Render(_))),
            Command::Capture(_) => self.waiting.retain(|c| !matches!(c, Command::Capture(_))),
            Command::LetGoRender(id) => self
                .waiting
                .retain(|c| !matches!(c, Command::Render(r) if r.id == *id)),
            Command::LetGoCapture(id) => self
                .waiting
                .retain(|c| !matches!(c, Command::Capture(w) if w.id == *id)),
        }
        let done_here = matches!(command, Command::LetGoRender(_) | Command::LetGoCapture(_))
            && self.waiting.len() < before;
        if !done_here {
            self.waiting.push_back(command);
        }
        self.pass_on();
    }

    /// Gives the card's thread what waits, as far as its channel has room.
    fn pass_on(&mut self) {
        let Some(tx) = &self.tx else { return };
        while let Some(command) = self.waiting.pop_front() {
            match tx.try_send(command) {
                Ok(()) => {}
                Err(TrySendError::Full(command)) => {
                    self.waiting.push_front(command);
                    return;
                }
                Err(TrySendError::Disconnected(_)) => return self.waiting.clear(),
            }
        }
    }
}

/// Whether the card's thread goes round, as the engine's passes see its count.
#[derive(Default)]
struct Rounds {
    seen: Option<(u64, Instant)>,
    hung: bool,
    moved: Option<Instant>,
}

impl Rounds {
    /// What to say at `now`, the thread having made `passes`: that it hangs, for as long as it
    /// does; that it runs again, for [`HUNG_AFTER`]; else nothing.
    fn look(&mut self, passes: u64, now: Instant) -> Option<&'static str> {
        match self.seen {
            Some((seen, at)) if seen == passes => {
                self.hung |= now.saturating_duration_since(at) >= HUNG_AFTER;
            }
            _ => {
                self.seen = Some((passes, now));
                if std::mem::take(&mut self.hung) {
                    self.moved = Some(now);
                }
            }
        }
        if self.hung {
            return Some("the Anyway Card's audio thread hangs: nothing is played or captured until it runs again");
        }
        self.moved
            .is_some_and(|at| now.saturating_duration_since(at) < HUNG_AFTER)
            .then_some("the Anyway Card's audio thread runs again")
    }
}

impl Shared {
    /// Sends to the card's thread, never waiting for it.
    fn send(&self, command: Command) {
        lock(&self.commands).send(command);
    }

    fn say(&self, trouble: Option<String>) {
        *lock(&self.trouble) = trouble;
    }
}

/// Set when a card thread ends without being asked (a panic, a card lost for good): the other
/// thread is told to end too, and the trouble says so, unless it already says why.
struct Ending<'a> {
    shared: &'a Shared,
    thread: &'static str,
}

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        if !self.shared.stop.swap(true, Ordering::Relaxed) {
            let mut trouble = lock(&self.shared.trouble);
            if trouble.is_none() {
                *trouble = Some(format!("the Anyway Card's {} thread stopped", self.thread));
            }
        }
    }
}

type Own =
    Box<dyn FnMut((usize, usize), Arc<Shared>) -> Result<Vec<JoinHandle<()>>, String> + Send>;

/// How a card is taken: shared by the first open and the control thread, which takes it again
/// after a wait for this user to be at the Mac's screen.
type Owner<H> = Arc<Mutex<dyn FnMut() -> Result<H, OwnError> + Send>>;

/// The card, owned by two threads of its own from the first open on, while any of the
/// engine's openers, sinks or sources holds it.
pub struct Card {
    shared: Arc<Shared>,
    outputs: Count,
    inputs: Count,
    own: Mutex<Own>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Card {
    /// The Anyway Card, with the patch's `outputs` and `inputs` counted at each open.
    pub fn mac(outputs: Count, inputs: Count) -> Arc<Card> {
        Card::with_host_at_screen(outputs, inputs, Arc::new(at_screen), MacCard::own)
    }

    /// A card taken with `own`, told whether this user is at the Mac's screen by
    /// `at_screen`.
    pub fn with_host_at_screen<H: CardHost>(
        outputs: Count,
        inputs: Count,
        at_screen: AtScreen,
        own: impl FnMut() -> Result<H, OwnError> + Send + 'static,
    ) -> Arc<Card> {
        let owner: Owner<H> = Arc::new(Mutex::new(own));
        let own: Own = Box::new(move |want, shared| {
            let first = (lock(&owner))();
            // Refused for another user at the screen: the threads run without the card and
            // the control thread asks again (Away).
            let (host, io, asked) = match first {
                Err(e) if away_refusal(&e) => {
                    let words = screen_notice(away_words(&e).unwrap_or(AWAY), nobody_at_screen());
                    *lock(&shared.notice) = Some(words.to_string());
                    (None, None, want)
                }
                Err(e) => return Err(own_words(&e)),
                Ok(mut host) => {
                    if host.channels() != want {
                        host.set_channels(want.0, want.1)
                            .map_err(|e| format!("the Anyway Card could not be sized: {e}"))?;
                    }
                    let io = host.io().map_err(|e| e.to_string())?;
                    let asked = io.channels();
                    (Some(host), Some(io), asked)
                }
            };
            let control = Control {
                host,
                asked,
                away: io.is_none().then(|| Away::new(Instant::now())),
                owner: owner.clone(),
                at_screen: at_screen.clone(),
            };
            let (commands_tx, commands) = sync_channel(CHANNEL_ROOM);
            let (handed_tx, handed) = sync_channel(CHANNEL_ROOM);
            let (back_tx, back) = sync_channel(1);
            *lock(&shared.commands) = Commands {
                tx: Some(commands_tx),
                waiting: VecDeque::new(),
            };
            let rt_shared = shared.clone();
            let card = std::thread::Builder::new()
                .name("anyway-mac-card".into())
                .spawn(move || card_thread::<H>(io, commands, handed_tx, back, &rt_shared))
                .map_err(|e| e.to_string())?;
            let control = std::thread::Builder::new()
                .name("anyway-mac-card-control".into())
                .spawn(move || control_thread(control, handed, back_tx, &shared))
                .map_err(|e| e.to_string())?;
            Ok(vec![card, control])
        });
        Arc::new(Card {
            shared: Arc::new(Shared::default()),
            outputs,
            inputs,
            own: Mutex::new(own),
            threads: Mutex::new(Vec::new()),
        })
    }

    /// A card taken with `own` (a test's fake), with the patch's counts; whether this user is
    /// at the screen is not known, so only the card's answers count.
    pub fn with_host<H: CardHost>(
        outputs: Count,
        inputs: Count,
        own: impl FnMut() -> Result<H, OwnError> + Send + 'static,
    ) -> Arc<Card> {
        Card::with_host_at_screen(outputs, inputs, Arc::new(|| None), own)
    }

    /// The card's (inputs, outputs) for the patch's counts now: its inputs are the engine's
    /// outputs, its outputs the engine's inputs.
    fn wanted(&self) -> (usize, usize) {
        let side = |n: usize| n.clamp(FEWEST, MOST_CHANNELS);
        (side((self.outputs)()), side((self.inputs)()))
    }

    /// Takes the card if its threads are not running (again, after they stopped), sized as the
    /// patch says; else asks the running threads for that size. Why it stopped is kept until
    /// it is taken again.
    fn ensure(&self) -> Result<(), String> {
        let want = self.wanted();
        *lock(&self.shared.want) = want;
        let mut threads = lock(&self.threads);
        if !threads.is_empty() && threads.iter().all(|t| !t.is_finished()) {
            return Ok(());
        }
        self.shared.stop.store(true, Ordering::Relaxed);
        for t in threads.drain(..) {
            let _ = t.join();
        }
        *lock(&self.shared.commands) = Commands::default();
        self.shared.stop.store(false, Ordering::Relaxed);
        // Cleared before the take, which may say the card waits for another user.
        *lock(&self.shared.notice) = None;
        match (lock(&self.own))(want, self.shared.clone()) {
            Ok(started) => {
                let why = lock(&self.shared.trouble).take();
                if why.is_some() {
                    *lock(&self.shared.stopped) = why;
                }
                self.shared.generation.fetch_add(1, Ordering::Relaxed);
                *threads = started;
                Ok(())
            }
            Err(e) => {
                self.shared.stop.store(true, Ordering::Relaxed);
                Err(e)
            }
        }
    }

    fn id(&self) -> u64 {
        self.shared.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Relaxed)
    }

    /// Why a sink or source opened in run `generation` failed: the card stopped, or it was
    /// taken again since (that side's mixer or capture went to the stopped thread).
    fn failed(&self, generation: u64) -> Option<String> {
        if generation != self.generation() {
            return Some(
                lock(&self.shared.stopped)
                    .clone()
                    .unwrap_or_else(|| "the Anyway Card stopped and was taken again".to_string()),
            );
        }
        lock(&self.shared.trouble).clone()
    }

    /// Said, not fatal: the card's thread hangs, or runs again; else a resize refused.
    fn notice(&self) -> Option<String> {
        // Stopped: `failed` says why.
        if !self.shared.stop.load(Ordering::Relaxed) {
            let passes = self.shared.passes.load(Ordering::Relaxed);
            if let Some(line) = lock(&self.shared.rounds).look(passes, Instant::now()) {
                return Some(line.to_string());
            }
        }
        lock(&self.shared.notice).clone()
    }

    /// Opens the engine's outputs, `channels` wide, on the card.
    fn open_sink(self: &Arc<Card>, channels: usize) -> Result<MacSink, String> {
        if channels == 0 {
            return Err(NO_OUTPUTS.to_string());
        }
        // No wider than the card can be: the card's thread renders at most that many.
        let channels = channels.min(MOST_CHANNELS);
        self.ensure()?;
        let generation = self.generation();
        let (front, mixer, guard) = MixerFront::new(channels, RATE, MOST_FRAMES);
        let id = self.id();
        self.shared.send(Command::Render(Box::new(Render {
            mixer,
            guard,
            channels,
            id,
        })));
        Ok(MacSink {
            front,
            card: self.clone(),
            id,
            generation,
        })
    }

    /// Opens the engine's inputs, `channels` wide, on the card; with none, nothing is read.
    fn open_source(self: &Arc<Card>, channels: usize) -> Result<MacSource, String> {
        let channels = channels.min(MOST_CHANNELS);
        self.ensure()?;
        let generation = self.generation();
        let id = self.id();
        let reader = if channels > 0 {
            let (writer, reader) = capture::buffer(channels, RATE, CAPTURE_FRAMES);
            self.shared.send(Command::Capture(Box::new(Capture {
                writer,
                channels,
                id,
            })));
            Some(reader)
        } else {
            None
        };
        Ok(MacSource {
            reader,
            channels,
            card: self.clone(),
            id,
            generation,
        })
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        *lock(&self.shared.commands) = Commands::default();
        for t in lock(&self.threads).drain(..) {
            let _ = t.join();
        }
    }
}

/// The words for why the card could not be taken.
fn own_words(error: &OwnError) -> String {
    match error {
        OwnError::Missing => "the Anyway Card is not installed on this Mac (its driver, \
            Anyway.driver, comes with the Anyway Route package): reinstall Anyway Route"
            .to_string(),
        OwnError::Owned { pid: Some(pid), .. } => format!(
            "the Anyway Card is in use by another program (process {pid}; an \
             `anyway card`, say): only one program can run it"
        ),
        OwnError::Other(words) if words.contains("layout version") => {
            format!(
                "the Anyway Card's driver is not the one this program is built for ({}): {}",
                card_words(words),
                layout_advice(words)
            )
        }
        error => format!(
            "the Anyway Card could not be taken: {}",
            card_words(&error.to_string())
        ),
    }
}

/// What to do about a driver of another layout, from the card crate's words ("layout version
/// F, this program needs version E"): a newer driver than this program (installed with a newer
/// Anyway Route, or by hand) wants this program updated; an older one, the package reinstalled.
fn layout_advice(words: &str) -> &'static str {
    let number = |after: &str| -> Option<u32> {
        let rest = &words[words.find(after)? + after.len()..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    match (number("layout version "), number("needs version ")) {
        (Some(found), Some(expected)) if found > expected => {
            "update Anyway Route (the card's driver is newer than this program)"
        }
        _ => "restart the Mac, and if it says so again, reinstall Anyway Route",
    }
}

/// The card crate's words without its advice for a card installed by hand
/// (`macos-driver/install.sh`): this card comes with the package, whose words are given in
/// its place.
fn card_words(words: &str) -> &str {
    let words = words.trim_end_matches('.');
    [
        "; reinstall the card",
        ": reinstall the card",
        " (run macos-driver/install.sh)",
    ]
    .iter()
    .filter_map(|cut| words.find(cut))
    .min()
    .map_or(words, |at| &words[..at])
}

/// What the Anyway Card's driver that Core Audio runs now says of its version (`pdVr`), against
/// the layout of the card's memory this program is built for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Driver {
    /// It serves this program's layout: its words ("0.1.0 layout 3-3").
    Serves(String),
    /// It does not: its words, or what it is.
    Other(String),
    /// Not read: why.
    Unread(String),
}

/// The layout of the card's memory this program is built for.
pub const LAYOUT: u32 = anyway_card_layout::LAYOUT_VERSION;

/// Reads the version of the driver Core Audio runs (its `pdVr`, through Core Audio; the card's
/// memory is not touched).
pub fn driver() -> Driver {
    judge_driver(anyway_card::control::plugin_version().map_err(|e| match e {
        anyway_card::control::ControlError::NotInstalled => {
            "Core Audio lists no Anyway Card".to_string()
        }
        e => e.to_string(),
    }))
}

/// What to do about a driver of another layout, from [`Driver::Other`]'s words ("0.1.0
/// layout L-H"): one that serves only newer layouts than this program's wants this program
/// updated; an older one (or one that does not say), the package reinstalled.
pub fn driver_advice(words: &str) -> &'static str {
    let lowest = words
        .split_once(" layout ")
        .and_then(|(_, l)| l.split_once('-'))
        .and_then(|(low, _)| low.parse::<u32>().ok());
    match lowest {
        Some(low) if low > LAYOUT => {
            "update Anyway Route (the card's driver is newer than this program)"
        }
        _ => "restart the Mac, and if it says so again, reinstall Anyway Route",
    }
}

fn judge_driver(read: Result<Option<anyway_card::control::PluginVersion>, String>) -> Driver {
    match read {
        Ok(Some(v)) => {
            let words = format!("{} layout {}-{}", v.version, v.layouts.0, v.layouts.1);
            if (v.layouts.0..=v.layouts.1).contains(&LAYOUT) {
                Driver::Serves(words)
            } else {
                Driver::Other(words)
            }
        }
        Ok(None) => Driver::Other("a driver from before it said its version".to_string()),
        Err(why) => Driver::Unread(why),
    }
}

/// The card's thread: a pass every [`PASS`] until told to stop. Real time: it takes no lock,
/// allocates nothing (its buffers are made at start, as wide as a side can be) and never
/// blocks; a stale card goes to the control thread and comes back attached again.
fn card_thread<H: CardHost>(
    io: Option<H::Io>,
    commands: Receiver<Command>,
    handed: SyncSender<Handed<H::Io>>,
    back: Receiver<H::Io>,
    shared: &Shared,
) {
    let _ending = Ending {
        shared,
        thread: "audio",
    };
    // Made before the thread is real time.
    let mut pass = Pass::new();
    let pass_ns = PASS.as_nanos() as u64;
    let granted = anyway_stream::realtime::promote_current_thread(pass_ns, pass_ns / 4);
    crate::log::granted::CARD.is(granted);
    let mut io = io;
    let mut render: Option<Box<Render>> = None;
    let mut capture: Option<Box<Capture>> = None;
    let mut beat_at: Option<i64> = None;
    // What the control thread is to drop, held while its channel is full (it is behind); made
    // before real time, never grown (past it, dropped here: never seen in practice).
    let mut held: Vec<Handed<H::Io>> = Vec::with_capacity(CHANNEL_ROOM);
    let hand = |what: Handed<H::Io>, held: &mut Vec<Handed<H::Io>>| match handed.try_send(what) {
        Ok(()) | Err(TrySendError::Disconnected(_)) => {}
        Err(TrySendError::Full(what)) if held.len() < held.capacity() => held.push(what),
        Err(TrySendError::Full(what)) => drop(what),
    };
    while !shared.stop.load(Ordering::Relaxed) {
        shared.passes.fetch_add(1, Ordering::Relaxed);
        while let Some(what) = held.pop() {
            match handed.try_send(what) {
                Ok(()) | Err(TrySendError::Disconnected(_)) => {}
                Err(TrySendError::Full(what)) => {
                    held.push(what);
                    break;
                }
            }
        }
        while let Ok(command) = commands.try_recv() {
            match command {
                Command::Render(r) => {
                    if let Some(old) = render.replace(r) {
                        hand(Handed::Render(old), &mut held);
                    }
                }
                Command::Capture(c) => {
                    if let Some(old) = capture.replace(c) {
                        hand(Handed::Capture(old), &mut held);
                    }
                }
                Command::LetGoRender(id) => {
                    if render.as_ref().is_some_and(|r| r.id == id) {
                        hand(Handed::Render(render.take().expect("looked at")), &mut held);
                    }
                }
                Command::LetGoCapture(id) => {
                    if capture.as_ref().is_some_and(|c| c.id == id) {
                        hand(
                            Handed::Capture(capture.take().expect("looked at")),
                            &mut held,
                        );
                    }
                }
            }
        }
        if io.is_none() {
            if let Ok(again) = back.try_recv() {
                io = Some(again);
                pass.start_over();
            }
        }
        if let Some(card) = &io {
            let now = local_now_ns();
            if beat_at.is_none_or(|at| now - at >= BEAT_NS) {
                card.publish_line(now, card.frame_at(now), 1.0);
                beat_at = Some(now);
            }
            if pass
                .run(card, render.as_deref_mut(), capture.as_deref_mut(), now)
                .is_err()
            {
                match handed.try_send(Handed::Stale(io.take().expect("looked at"))) {
                    Ok(()) => {}
                    // Kept, and handed on the next pass.
                    Err(TrySendError::Full(Handed::Stale(card))) => io = Some(card),
                    Err(_) => break,
                }
            }
        }
        // Without the card (another user's, or attached again): no pass to make, so the
        // thread wakes at the control thread's pace, not 500 times a second.
        std::thread::sleep(if io.is_some() { PASS } else { CONTROL });
    }
}

/// What the control thread holds: the card while this user has it, and the wait for it while
/// another user is at the Mac's screen.
struct Control<H: CardHost> {
    /// `None` while another user is at the screen.
    host: Option<H>,
    /// The size last asked of the card.
    asked: (usize, usize),
    /// `Some` while waiting for the card.
    away: Option<Away>,
    owner: Owner<H>,
    at_screen: AtScreen,
}

/// The control thread: every [`CONTROL`], passes on the commands that waited for room, drops what the card's thread is done with,
/// attaches a stale card again and hands it back, and asks for the size the engine wants
/// (again after [`RESIZE_RETRY`] when refused, the refusal said meanwhile). A card withdrawn
/// because another user came to the Mac's screen is let go of at once; while it is that
/// user's, the card is asked for again as [`Away`] says, and handed to the card's thread
/// when it is this user's again.
fn control_thread<H: CardHost>(
    mut control: Control<H>,
    handed: Receiver<Handed<H::Io>>,
    back: SyncSender<H::Io>,
    shared: &Shared,
) {
    let _ending = Ending {
        shared,
        thread: "control",
    };
    let mut stale: Option<H::Io> = None;
    let mut retry_at: Option<Instant> = None;
    // Since when the stale card has been unreachable while /dev/console did not say this user
    // had left (the plug-in judges by the session's own record, which can differ for a time).
    let mut unreachable_since: Option<Instant> = None;
    while !shared.stop.load(Ordering::Relaxed) {
        while let Ok(what) = handed.try_recv() {
            match what {
                Handed::Stale(card) => stale = Some(card),
                done => drop(done),
            }
        }
        lock(&shared.commands).pass_on();
        if let Some(mut card) = stale.take() {
            match card.reattach() {
                Reattached::Counts(..) => {
                    unreachable_since = None;
                    if back.send(card).is_err() {
                        break;
                    }
                }
                Reattached::Busy(pid) => {
                    if !shared.stop.load(Ordering::Relaxed) {
                        shared.say(Some(own_words(&OwnError::owned(pid))));
                    }
                    break;
                }
                // Not reachable, and this user is not at the screen: the plug-in withdrew the
                // memory for another user. Let go of the card now (its real-time side, then
                // its owner) and wait.
                Reattached::Unavailable if (control.at_screen)() == Some(false) => {
                    drop(card);
                    control.host = None;
                    control.away = Some(Away::new(Instant::now()));
                    *lock(&shared.notice) =
                        Some(screen_notice(AWAY, nobody_at_screen()).to_string());
                }
                // Not reachable for now (Core Audio restarting): tried again next time; after
                // UNREACHABLE_ASK, the card is asked for once, and a refusal for another user
                // is the plug-in's word that this user is not at the screen.
                _ => {
                    let now = Instant::now();
                    let since = *unreachable_since.get_or_insert(now);
                    if now.duration_since(since) >= UNREACHABLE_ASK {
                        // Let go of the card first (its real-time side, then its owner): the
                        // card crate answers Busy to a program that still holds it, before it
                        // asks the plug-in. Then it is asked for at once, as when away: taken
                        // again, a wait for another user, or the reason said.
                        drop(card);
                        control.host = None;
                        control.away = Some(Away::asking_now(now));
                        unreachable_since = None;
                        continue;
                    }
                    stale = Some(card);
                }
            }
        }
        let want = *lock(&shared.want);
        if let Some(away) = control.away.as_mut() {
            let now = Instant::now();
            if away.due(now, (control.at_screen)()) {
                let taken = (lock(&control.owner))();
                match taken {
                    Ok(mut host) => {
                        let sized = if host.channels() == want {
                            Ok(())
                        } else {
                            host.set_channels(want.0, want.1)
                        };
                        let io = sized.and_then(|()| host.io());
                        match io {
                            Ok(io) => {
                                if back.send(io).is_err() {
                                    break;
                                }
                                control.host = Some(host);
                                control.asked = want;
                                control.away = None;
                                retry_at = None;
                                // "Back" only after something was said about it going.
                                let mut notice = lock(&shared.notice);
                                if notice.is_some() {
                                    *notice = Some(BACK.to_string());
                                }
                            }
                            Err(e) => {
                                shared
                                    .say(Some(format!("the Anyway Card could not be taken: {e}")));
                                break;
                            }
                        }
                    }
                    Err(e) if away_refusal(&e) => {
                        away.refused(now);
                        // Said again only when the reason changes.
                        let words =
                            screen_notice(away_words(&e).unwrap_or(AWAY), nobody_at_screen());
                        let mut notice = lock(&shared.notice);
                        if notice.as_deref() != Some(words) {
                            *notice = Some(words.to_string());
                        }
                    }
                    Err(e) => {
                        shared.say(Some(own_words(&e)));
                        break;
                    }
                }
            }
        }
        if let Some(host) = control.host.as_mut() {
            if want != control.asked && retry_at.is_none_or(|at| Instant::now() >= at) {
                match host.set_channels(want.0, want.1) {
                    Ok(()) => {
                        control.asked = want;
                        retry_at = None;
                        *lock(&shared.notice) = None;
                    }
                    Err(e) => {
                        retry_at = Some(Instant::now() + RESIZE_RETRY);
                        *lock(&shared.notice) = Some(format!(
                            "the Anyway Card was not resized to {} inputs and {} outputs: {e}; \
                             asked again each second",
                            want.0, want.1
                        ));
                    }
                }
            }
        }
        std::thread::sleep(CONTROL);
    }
    // The card's real-time side goes first, then the host (the bridge's rule for a card). This
    // thread may end before the audio thread's last pass has: it tells it to end, then waits
    // for its channel to close, which that thread does after it has let the card go.
    drop(_ending);
    drop(stale);
    while handed.recv().is_ok() {}
}

/// Where the card's thread is in the card's frames, and its buffers.
struct Pass {
    /// The next card input frame to write.
    written: Option<u64>,
    /// The next card output frame to read.
    read: Option<u64>,
    block: Vec<f32>,
    card: Vec<f32>,
}

impl Pass {
    /// Buffers as wide as a side can be, made once.
    fn new() -> Pass {
        Pass {
            written: None,
            read: None,
            block: vec![0.0; MOST_FRAMES * MOST_CHANNELS],
            card: vec![0.0; MOST_FRAMES * MOST_CHANNELS],
        }
    }

    /// The card was attached again: its frames start over; the buffers are kept.
    fn start_over(&mut self) {
        self.written = None;
        self.read = None;
    }

    /// One pass at local time `now`: writes the engine's outputs up to [`AHEAD_FRAMES`]
    /// beyond the card's lead, and reads the card's outputs up to its lag. `Err` when the
    /// card went stale (attach again).
    fn run(
        &mut self,
        io: &impl CardIo,
        mut render: Option<&mut Render>,
        mut capture: Option<&mut Capture>,
        now: i64,
    ) -> Result<(), Stale> {
        io.tick(now.max(0) as u64);
        let at = io.frame_at(now);
        if !at.is_finite() || at < 0.0 {
            return Ok(());
        }
        let present = at as u64;
        let (card_inputs, card_outputs) = io.channels();
        let (card_inputs, card_outputs) = (
            card_inputs.min(MOST_CHANNELS),
            card_outputs.min(MOST_CHANNELS),
        );

        let first = present + u64::from(io.input_lead());
        let last = first + AHEAD_FRAMES;
        // Written on from where it was, also when this pass came late and that is less than the
        // lead ahead: the card has not read it yet. Once the card is there, what is past cannot
        // be delivered, and it begins again at the lead (as Anyway Stream's own engine does).
        let mut from = match self.written {
            Some(w) if w > present && w <= last => w,
            _ => first,
        };
        while from < last && card_inputs > 0 {
            let frames = ((last - from) as usize).min(MOST_FRAMES);
            let out = &mut self.card[..frames * card_inputs];
            match render.as_deref_mut() {
                Some(r) => {
                    let block = &mut self.block[..frames * r.channels.min(MOST_CHANNELS)];
                    let play_ns = now + frames_ns(from as f64 - at);
                    r.guard.render(&mut r.mixer, block, play_ns, play_ns - now);
                    spread(block, r.channels, out, card_inputs);
                }
                None => out.fill(0.0),
            }
            io.write_input(from, out)?;
            from += frames as u64;
        }
        self.written = Some(from);

        let lag = u64::from(io.output_lag());
        if card_outputs == 0 || present < lag {
            return Ok(());
        }
        let ready = present - lag;
        let mut from = match self.read {
            Some(r) if r <= ready && ready - r <= MOST_BEHIND => r,
            _ => ready,
        };
        while from < ready {
            let frames = ((ready - from) as usize).min(MOST_FRAMES);
            let read = &mut self.card[..frames * card_outputs];
            io.read_output(from, read)?;
            if let Some(c) = capture.as_deref_mut() {
                let picked = &mut self.block[..frames * c.channels.min(MOST_CHANNELS)];
                spread(read, card_outputs, picked, c.channels);
                c.writer.write(picked, now - frames_ns(at - from as f64));
            }
            from += frames as u64;
        }
        self.read = Some(from);
        Ok(())
    }
}

/// The engine's outputs on the card.
pub struct MacSink {
    front: MixerFront,
    card: Arc<Card>,
    id: u64,
    generation: u64,
}

impl Sink for MacSink {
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
        self.card.failed(self.generation)
    }
    fn notice(&self) -> Option<String> {
        self.card.notice()
    }
    fn feeds(&self) -> usize {
        self.front.feeds()
    }
    fn levels(&self) -> Option<SinkLevels> {
        Some(self.front.levels().into())
    }
}

impl Drop for MacSink {
    fn drop(&mut self) {
        // Not sent (a card thread that is not draining): the render stays in place, playing
        // the silence of a mixer nobody feeds, until the next sink takes its place.
        self.card.shared.send(Command::LetGoRender(self.id));
    }
}

/// The engine's inputs on the card.
pub struct MacSource {
    reader: Option<CaptureReader>,
    channels: usize,
    card: Arc<Card>,
    id: u64,
    generation: u64,
}

impl SoundSource for MacSource {
    fn channels(&self) -> usize {
        self.channels
    }
    fn failed(&self) -> Option<String> {
        self.card.failed(self.generation)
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

impl Drop for MacSource {
    fn drop(&mut self) {
        self.card.shared.send(Command::LetGoCapture(self.id));
    }
}

/// Opens the engine's outputs on `card`, as many as the patch has at each open; with none
/// there is no sink ([`NO_OUTPUTS`]), as with the null card.
pub fn sink_opener(card: Arc<Card>) -> SinkOpener {
    Box::new(move || {
        let n = (card.outputs)();
        card.open_sink(n).map(|s| Box::new(s) as Box<dyn Sink>)
    })
}

/// Opens the engine's inputs on `card`, as many as the patch has at each open.
pub fn source_opener(card: Arc<Card>) -> SourceOpener {
    Box::new(move || {
        let n = (card.inputs)();
        card.open_source(n)
            .map(|s| Box::new(s) as Box<dyn SoundSource>)
    })
}

/// The openers of the Anyway Card, the engine's outputs and inputs as the patch counts them.
pub fn openers(outputs: Count, inputs: Count) -> (SinkOpener, SourceOpener) {
    let card = Card::mac(outputs, inputs);
    (sink_opener(card.clone()), source_opener(card))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_card_bridge::fake::{FakeCardHandle, FakeHost};

    fn count(n: usize) -> Count {
        Arc::new(move || n)
    }

    /// A card on a fake, taken once, and the handle on the fake.
    fn fake(outputs: usize, inputs: usize) -> (Arc<Card>, FakeCardHandle) {
        let (host, handle) = FakeHost::new();
        let mut host = Some(host);
        let card = Card::with_host(count(outputs), count(inputs), move || {
            host.take().ok_or(OwnError::Missing)
        });
        (card, handle)
    }

    fn wait_for(what: impl Fn() -> bool) {
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while !what() {
            assert!(std::time::Instant::now() < until, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn spread_copies_the_shared_channels_and_silences_the_rest() {
        let mut to = [9.0; 4];
        spread(&[0.1, 0.2], 1, &mut to, 2);
        assert_eq!(to, [0.1, 0.0, 0.2, 0.0]);
        let mut to = [9.0; 4];
        spread(&[0.1, 0.2, 0.3, 0.4, 0.5, 0.6], 3, &mut to, 2);
        assert_eq!(to, [0.1, 0.2, 0.4, 0.5]);
    }

    #[test]
    fn spread_keeps_samples_in_full_scale_and_makes_nan_silence() {
        let mut to = [9.0; 3];
        spread(&[1.5, -2.0, f32::NAN], 3, &mut to, 3);
        assert_eq!(to, [1.0, -1.0, 0.0]);
    }

    #[test]
    fn spread_is_unity_gain() {
        // -20 dBFS stays -20 dBFS: no scaling on the way to or from the card.
        let level = 10f32.powf(-20.0 / 20.0);
        let mut to = [0.0; 2];
        spread(&[level, -level], 2, &mut to, 2);
        assert_eq!(to, [level, -level]);
    }

    #[test]
    fn no_outputs_is_no_sink() {
        let (card, _handle) = fake(0, 2);
        assert_eq!(card.open_sink(0).err(), Some(NO_OUTPUTS.to_string()));
    }

    /// The real card, not a fake: Anyway.driver installed and loaded by coreaudiod. Taken,
    /// sized to the patch's counts, both sides opened, and running after a second with no
    /// trouble said. CI's macOS job installs the driver it builds and runs this
    /// (`-- --ignored the_installed_anyway_card`); on a Mac with the package installed, stop
    /// the engine first: one process owns the card.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "needs Anyway.driver installed and loaded by coreaudiod, and no engine running"]
    fn the_installed_anyway_card_is_taken_sized_and_opened_on_both_sides() {
        let (mut sink, mut source) = openers(count(4), count(2));
        let sink = sink().unwrap_or_else(|e| panic!("the card's inputs side: {e}"));
        assert_eq!(sink.channels(), 4);
        assert_eq!(sink.rate(), RATE);
        let source = source().unwrap_or_else(|e| panic!("the card's outputs side: {e}"));
        assert_eq!(source.channels(), 2);
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(sink.failed(), None, "the card's thread");
        assert_eq!(source.failed(), None);
    }

    #[test]
    fn a_missing_card_says_it_is_not_installed() {
        let card = Card::with_host(count(2), count(2), || Err::<FakeHost, _>(OwnError::Missing));
        let error = card.open_sink(2).err().unwrap();
        assert!(error.contains("not installed"), "{error}");
    }

    #[test]
    fn the_card_is_sized_to_the_patch_and_at_least_two_a_side() {
        let (card, handle) = fake(4, 1);
        let _sink = card.open_sink(4).unwrap();
        assert_eq!(handle.channels(), (4, 2));
    }

    /// The card's passes at the times given (local time in ms, the card at frame 1 000 000 at 0):
    /// each stretch of the card's inputs written, as (first frame, frames).
    fn written_at(passes_ms: impl IntoIterator<Item = f64>) -> Vec<(u64, u64)> {
        let (mut host, handle) = FakeHost::new();
        let io = host.io().unwrap();
        io.publish_line(0, 1_000_000.0, 1.0);
        let mut pass = Pass::new();
        for ms in passes_ms {
            assert!(pass.run(&io, None, None, (ms * 1e6) as i64).is_ok());
        }
        let wide = io.channels().0;
        let writes = handle.written_inputs().into_iter();
        writes
            .map(|(frame, samples)| (frame, (samples.len() / wide) as u64))
            .collect()
    }

    /// The holes between stretches written, as (first frame missed, frames missed); what is
    /// written goes forward only, each frame once.
    fn holes(writes: &[(u64, u64)]) -> Vec<(u64, u64)> {
        let ends = writes.iter().map(|(frame, n)| frame + n);
        ends.zip(&writes[1..])
            .filter(|(end, (next, _))| {
                assert!(next >= end, "written twice from {next}");
                next > end
            })
            .map(|(end, (next, _))| (end, next - end))
            .collect()
    }

    #[test]
    fn outputs_are_written_without_a_gap_ahead_of_the_lead() {
        // A pass each 2 ms: the first writes from the lead (3 ms) on, 10 ms of it.
        let writes = written_at((0..500).map(|n| f64::from(n) * 2.0));
        assert_eq!(writes[0], (1_000_000 + 144, AHEAD_FRAMES));
        assert_eq!(holes(&writes), []);
        // The last one held off, to when the card has all but come to where it stopped (13 ms
        // after the last pass): written on from there, late but before the card reads it.
        for held in [3.0, 9.0, 10.5, 12.9] {
            let times = (0..=50).map(|n| f64::from(n) * 2.0);
            let after = (0..50).map(|n| 100.0 + held + f64::from(n) * 2.0);
            let writes = written_at(times.chain(after));
            assert_eq!(holes(&writes), [], "a pass {held} ms after the last");
        }
    }

    #[test]
    fn a_pass_held_past_what_was_written_begins_again_at_the_lead() {
        // At 100 ms the card is at frame 1 004 800, and written to 1 005 424. The next pass
        // comes 20 ms on, at 1 005 760: what lies before it is past.
        let times = (0..=50).map(|n| f64::from(n) * 2.0);
        let after = (0..50).map(|n| 120.0 + f64::from(n) * 2.0);
        let again = 1_005_760 + 144;
        assert_eq!(
            holes(&written_at(times.chain(after))),
            [(1_005_424, again - 1_005_424)],
            "one hole, and none after it"
        );
    }

    /// The card's own thread, in real time: how often it comes is the machine's, so holes are
    /// not judged here (see the two tests above).
    #[test]
    fn the_cards_thread_writes_silence_forward_while_nothing_plays() {
        let (card, handle) = fake(2, 2);
        let _sink = card.open_sink(2).unwrap();
        let writes = Mutex::new(Vec::new());
        wait_for(|| {
            // (Taking the writes clears the fake's record of them.)
            lock(&writes).extend(handle.written_inputs());
            lock(&writes).len() >= 10
        });
        let writes = writes.into_inner().unwrap();
        assert!(writes.iter().all(|(_, s)| s.iter().all(|x| *x == 0.0)));
        let stretches: Vec<_> = writes
            .iter()
            .map(|(frame, s)| (*frame, (s.len() / 2) as u64))
            .collect();
        holes(&stretches);
    }

    #[test]
    fn the_card_outputs_are_captured_for_the_inputs() {
        let (card, handle) = fake(2, 2);
        handle.play_outputs(|_, c| if c == 0 { 0.1 } else { -0.1 });
        let source = card.open_source(2).unwrap();
        let reader = source.reader.clone().unwrap();
        wait_for(|| reader.head() > 480);
    }

    #[test]
    fn a_card_taken_by_another_program_is_said() {
        let (card, handle) = fake(2, 2);
        let sink = card.open_sink(2).unwrap();
        handle.reattach_answers(vec![Reattached::Busy(Some(42))]);
        handle.make_stale();
        wait_for(|| sink.failed().is_some());
        assert!(sink.failed().unwrap().contains("process 42"));
    }

    /// The engine's pass opens and lets go of sides: a card thread that hangs, its channel full,
    /// must not hold it up.
    #[test]
    fn a_card_thread_that_takes_nothing_never_holds_the_engine_up() {
        let (tx, rx) = sync_channel(CHANNEL_ROOM);
        let shared = Arc::new(Shared::default());
        lock(&shared.commands).tx = Some(tx);
        let render = |id| {
            let (_front, mixer, guard) = MixerFront::new(2, RATE, MOST_FRAMES);
            Command::Render(Box::new(Render {
                mixer,
                guard,
                channels: 2,
                id,
            }))
        };
        let last = 2 * CHANNEL_ROOM as u64;
        let (done_tx, done) = sync_channel(1);
        let engine = shared.clone();
        std::thread::spawn(move || {
            for id in 0..last {
                engine.send(render(id));
                engine.send(Command::LetGoRender(id));
            }
            engine.send(render(last));
            let _ = done_tx.send(());
        });
        // A guard against a hang, not a measure: nothing here waits.
        done.recv_timeout(Duration::from_secs(60))
            .expect("the engine is not held up");
        assert!(lock(&shared.commands).waiting.len() <= 2, "it stays small");
        // The thread goes on: it has every command that still matters, in order, the last side
        // opened in place.
        let mut in_place = None;
        for _ in 0..4 {
            while let Ok(command) = rx.try_recv() {
                match command {
                    Command::Render(r) => in_place = Some(r.id),
                    Command::LetGoRender(id) if in_place == Some(id) => in_place = None,
                    _ => {}
                }
            }
            lock(&shared.commands).pass_on();
        }
        assert_eq!(in_place, Some(last));
        assert!(lock(&shared.commands).waiting.is_empty());
    }

    #[test]
    fn letting_go_of_the_card_releases_it() {
        let (card, handle) = fake(2, 2);
        let (mut sinks, mut sources) = (sink_opener(card.clone()), source_opener(card));
        let (sink, source) = (sinks().unwrap(), sources().unwrap());
        drop((sink, source, sinks, sources));
        assert_eq!(handle.release_order(), ["io", "host"]);
    }

    /// What a watched card saw: who attached it again and when, and whether its real-time
    /// side should panic.
    #[derive(Default)]
    struct Watch {
        reattaches: Mutex<Vec<(String, Instant)>>,
        panic: AtomicBool,
        /// The real-time side's next pass takes 300 ms, and says when it has begun.
        slow: AtomicBool,
        in_slow_pass: AtomicBool,
        /// The audio thread hangs in its pass while set.
        hang: AtomicBool,
    }

    /// A fake card that is watched ([`Watch`]).
    struct Watched {
        inner: FakeHost,
        watch: Arc<Watch>,
    }

    struct WatchedIo {
        inner: anyway_card_bridge::fake::FakeIo,
        watch: Arc<Watch>,
    }

    impl CardHost for Watched {
        type Io = WatchedIo;
        fn own() -> Result<Self, OwnError> {
            Err(OwnError::Missing)
        }
        fn channels(&self) -> (usize, usize) {
            self.inner.channels()
        }
        fn most_channels(&self) -> usize {
            self.inner.most_channels()
        }
        fn set_channels(
            &mut self,
            inputs: usize,
            outputs: usize,
        ) -> Result<(), anyway_card_bridge::CardError> {
            self.inner.set_channels(inputs, outputs)
        }
        fn set_names(
            &mut self,
            inputs: &[(u32, String)],
            outputs: &[(u32, String)],
        ) -> Result<(), anyway_card_bridge::CardError> {
            self.inner.set_names(inputs, outputs)
        }
        fn clear_names(&mut self) -> Result<(), anyway_card_bridge::CardError> {
            self.inner.clear_names()
        }
        fn io(&mut self) -> Result<WatchedIo, anyway_card_bridge::CardError> {
            Ok(WatchedIo {
                inner: self.inner.io()?,
                watch: self.watch.clone(),
            })
        }
    }

    impl CardIo for WatchedIo {
        fn channels(&self) -> (usize, usize) {
            self.inner.channels()
        }
        fn input_lead(&self) -> u32 {
            self.inner.input_lead()
        }
        fn output_lag(&self) -> u32 {
            self.inner.output_lag()
        }
        fn tick(&self, now_local_ns: u64) {
            assert!(
                !self.watch.panic.load(Ordering::Relaxed),
                "the card's side panicked"
            );
            while self.watch.hang.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            if self.watch.slow.swap(false, Ordering::Relaxed) {
                self.watch.in_slow_pass.store(true, Ordering::Relaxed);
                std::thread::sleep(3 * CONTROL);
            }
            self.inner.tick(now_local_ns);
        }
        fn frame_at(&self, local_ns: i64) -> f64 {
            self.inner.frame_at(local_ns)
        }
        fn publish_line(&self, local_ns: i64, frame: f64, ratio: f64) {
            self.inner.publish_line(local_ns, frame, ratio);
        }
        fn write_input(&self, frame: u64, samples: &[f32]) -> Result<(), Stale> {
            self.inner.write_input(frame, samples)
        }
        fn read_output(&self, frame: u64, out: &mut [f32]) -> Result<usize, Stale> {
            self.inner.read_output(frame, out)
        }
    }

    impl Reattach for WatchedIo {
        fn reattach(&mut self) -> Reattached {
            let name = std::thread::current().name().unwrap_or("").to_string();
            lock(&self.watch.reattaches).push((name, Instant::now()));
            self.inner.reattach()
        }
    }

    /// A watched card whose engine outputs are counted from `outputs` at each open; each own
    /// takes the next of `hosts`.
    fn watched(
        outputs: Arc<std::sync::atomic::AtomicUsize>,
        hosts: Vec<(FakeHost, Arc<Watch>)>,
    ) -> Arc<Card> {
        let mut hosts = std::collections::VecDeque::from(hosts);
        let count: Count = Arc::new(move || outputs.load(Ordering::Relaxed));
        Card::with_host(count, Arc::new(|| 2), move || {
            hosts
                .pop_front()
                .map(|(inner, watch)| Watched { inner, watch })
                .ok_or(OwnError::Missing)
        })
    }

    /// The bridge's rule for a card (`CardHost`, "Stop"): the real-time side goes first, then
    /// the host, however long the audio thread's last pass takes.
    #[test]
    fn the_host_is_let_go_after_an_audio_thread_that_is_slow_to_end() {
        let (host, handle) = FakeHost::new();
        let watch = Arc::new(Watch::default());
        let card = watched(
            Arc::new(std::sync::atomic::AtomicUsize::new(2)),
            vec![(host, watch.clone())],
        );
        let sink = sink_opener(card.clone())().unwrap();
        watch.slow.store(true, Ordering::Relaxed);
        wait_for(|| watch.in_slow_pass.load(Ordering::Relaxed));
        drop((sink, card));
        assert_eq!(handle.release_order(), ["io", "host"]);
    }

    #[test]
    fn a_thread_that_makes_no_pass_for_a_second_is_said_to_hang_and_once_to_run_again() {
        let mut rounds = Rounds::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        // Each pass of the engine's, 100 ms apart: the thread stands still from 300 to 2000 ms.
        let said: Vec<(u64, &str)> = (0..50u64)
            .filter_map(|i| {
                let ms = i * 100;
                let passes = if ms < 300 {
                    ms
                } else {
                    300 + ms.saturating_sub(2_000)
                };
                rounds.look(passes, at(ms)).map(|line| (ms, line))
            })
            .collect();
        let of = |word: &str| -> Vec<u64> {
            let with = said.iter().filter(|(_, l)| l.contains(word));
            with.map(|(ms, _)| *ms).collect()
        };
        let (hangs, again) = (of("hangs"), of("thread runs again"));
        assert_eq!((hangs[0], hangs[hangs.len() - 1]), (1_300, 2_000));
        assert_eq!((again[0], again[again.len() - 1]), (2_100, 3_000));
        assert_eq!(hangs.len() + again.len(), said.len());
        // An engine that did not look for long, the thread running: nothing to say.
        assert_eq!(rounds.look(9_000, at(60_000)), None);
    }

    #[test]
    fn an_audio_thread_that_hangs_is_a_notice_and_not_a_failure() {
        let (host, _handle) = FakeHost::new();
        let watch = Arc::new(Watch::default());
        let card = watched(
            Arc::new(std::sync::atomic::AtomicUsize::new(2)),
            vec![(host, watch.clone())],
        );
        let sink = sink_opener(card)().unwrap();
        watch.hang.store(true, Ordering::Relaxed);
        wait_for(|| sink.notice().is_some_and(|l| l.contains("hangs")));
        assert_eq!(sink.failed(), None);
        watch.hang.store(false, Ordering::Relaxed);
        wait_for(|| {
            sink.notice()
                .is_some_and(|l| l.contains("thread runs again"))
        });
        wait_for(|| sink.notice().is_none());
    }

    #[test]
    fn a_patch_wider_than_the_card_is_opened_as_wide_as_the_card() {
        let (card, handle) = fake(300, 300);
        let sink = sink_opener(card.clone())().unwrap();
        let source = source_opener(card.clone())().unwrap();
        assert_eq!(sink.channels(), MOST_CHANNELS);
        assert_eq!(source.channels(), MOST_CHANNELS);
        wait_for(|| handle.channels() == (MOST_CHANNELS, MOST_CHANNELS));
    }

    #[test]
    fn a_driver_of_another_layout_says_to_reinstall_the_package() {
        let words = own_words(&OwnError::Other(
            "The Anyway Card is layout version 3, this program needs version 2: reinstall the \
             card (run macos-driver/install.sh)."
                .into(),
        ));
        // Newer than this program (layout 2): update it.
        assert!(words.contains("update Anyway Route"), "{words}");
        assert!(words.contains("layout version 3"), "{words}");
        assert!(!words.contains("install.sh"), "{words}");
    }

    #[test]
    fn a_refused_resize_is_said_and_asked_again_until_it_lands() {
        let (host, handle) = FakeHost::new();
        let outputs = Arc::new(std::sync::atomic::AtomicUsize::new(2));
        let card = watched(outputs.clone(), vec![(host, Arc::default())]);
        let mut open = sink_opener(card.clone());
        let first = open().unwrap();
        assert_eq!(handle.channels(), (2, 2));

        handle.refuse_resizes(Some(anyway_card_bridge::CardError::Refused("busy".into())));
        outputs.store(4, Ordering::Relaxed);
        let second = open().unwrap();
        wait_for(|| second.notice().is_some_and(|t| t.contains("not resized")));
        // Not fatal: the engine keeps the sink.
        assert!(second.failed().is_none());
        let tries = handle
            .resizes_asked()
            .iter()
            .filter(|s| **s == (4, 2))
            .count();
        assert!(tries >= 1);

        handle.refuse_resizes(None);
        wait_for(|| handle.channels() == (4, 2));
        wait_for(|| second.notice().is_none());
        assert!(
            handle
                .resizes_asked()
                .iter()
                .filter(|s| **s == (4, 2))
                .count()
                > tries
        );
        drop((first, second));
    }

    #[test]
    fn a_stale_card_is_attached_again_off_the_audio_thread_every_100_ms() {
        let (host, handle) = FakeHost::new();
        let watch = Arc::new(Watch::default());
        let card = watched(
            Arc::new(std::sync::atomic::AtomicUsize::new(2)),
            vec![(host, watch.clone())],
        );
        let sink = sink_opener(card.clone())().unwrap();
        handle.reattach_answers(vec![Reattached::Unavailable]);
        handle.make_stale();
        std::thread::sleep(Duration::from_millis(550));
        let tries = lock(&watch.reattaches).clone();
        assert!(
            (2..=8).contains(&tries.len()),
            "{} tries in 550 ms",
            tries.len()
        );
        assert!(tries
            .iter()
            .all(|(name, _)| name == "anyway-mac-card-control"));
        for pair in tries.windows(2) {
            assert!(pair[1].1 - pair[0].1 >= Duration::from_millis(90));
        }
        assert!(sink.failed().is_none());

        // Core Audio is back: the card is attached again and written to.
        handle.reattach_answers(vec![Reattached::Counts(2, 2)]);
        handle.record_inputs(true);
        let _ = handle.written_inputs();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!handle.written_inputs().is_empty());
    }

    #[test]
    fn a_panic_on_the_card_thread_is_said_and_kept_until_the_card_is_taken_again() {
        let (first, _h1) = FakeHost::new();
        let (second, _h2) = FakeHost::new();
        let watch = Arc::new(Watch::default());
        let card = watched(
            Arc::new(std::sync::atomic::AtomicUsize::new(2)),
            vec![(first, watch.clone()), (second, Arc::default())],
        );
        let mut open = sink_opener(card.clone());
        let sink = open().unwrap();
        watch.panic.store(true, Ordering::Relaxed);
        wait_for(|| sink.failed().is_some_and(|t| t.contains("stopped")));

        // Taken again: running, nothing to say.
        let again = open().unwrap();
        assert!(again.failed().is_none());
        drop((sink, again));
    }

    #[test]
    fn a_side_opened_before_the_card_stopped_stays_failed_when_the_other_reopens() {
        let (first, _h1) = FakeHost::new();
        let (second, _h2) = FakeHost::new();
        let watch = Arc::new(Watch::default());
        let card = watched(
            Arc::new(std::sync::atomic::AtomicUsize::new(2)),
            vec![(first, watch.clone()), (second, Arc::default())],
        );
        let mut open_sink = sink_opener(card.clone());
        let mut open_source = source_opener(card.clone());
        let sink = open_sink().unwrap();
        let source = open_source().unwrap();
        watch.panic.store(true, Ordering::Relaxed);
        wait_for(|| sink.failed().is_some() && source.failed().is_some());

        // The sink side reopens first: the card runs again, but the old source's capture went
        // to the stopped thread, so it still says so (and is reopened by the engine).
        let new_sink = open_sink().unwrap();
        assert!(new_sink.failed().is_none());
        assert!(source.failed().is_some_and(|t| t.contains("stopped")));
        let new_source = open_source().unwrap();
        assert!(new_source.failed().is_none());
        drop((sink, source, new_sink, new_source));
    }

    #[test]
    fn trouble_is_kept_while_the_card_cannot_be_taken_again() {
        let (first, _h1) = FakeHost::new();
        let watch = Arc::new(Watch::default());
        let card = watched(
            Arc::new(std::sync::atomic::AtomicUsize::new(2)),
            vec![(first, watch.clone())],
        );
        let mut open = sink_opener(card.clone());
        let sink = open().unwrap();
        watch.panic.store(true, Ordering::Relaxed);
        wait_for(|| sink.failed().is_some());
        // No card the next time: the open fails, and why it stopped is still said.
        assert!(open().is_err());
        assert!(sink.failed().is_some_and(|t| t.contains("stopped")));
    }

    // --- Several users: the card goes to the user at the Mac's screen. ---

    #[test]
    fn away_waits_one_second_then_doubles_to_thirty() {
        let t0 = Instant::now();
        let mut away = Away::new(t0);
        assert!(!away.due(t0, Some(false)));
        assert!(!away.due(t0 + Duration::from_millis(999), Some(false)));
        let mut at = t0 + AWAY_FIRST;
        let mut waits = Vec::new();
        for _ in 0..7 {
            assert!(away.due(at, Some(false)), "due after {:?}", away.wait());
            away.refused(at);
            waits.push(away.wait().as_secs());
            assert!(!away.due(at + away.wait() - Duration::from_millis(1), Some(false)));
            at += away.wait();
        }
        assert_eq!(waits, [2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn away_starts_its_back_off_over_when_this_user_comes_back() {
        // Back at the screen before the plug-in has moved the card over: the ask at once is
        // refused, and the next is 1 s later, not the 30 s reached while away.
        let t0 = Instant::now();
        let mut away = Away::new(t0);
        for _ in 0..5 {
            away.refused(t0);
        }
        assert_eq!(away.wait(), AWAY_MOST);
        assert!(away.due(t0, Some(true)));
        away.refused(t0);
        assert_eq!(away.wait(), AWAY_FIRST);
        assert!(!away.due(t0 + Duration::from_millis(999), Some(true)));
        assert!(away.due(t0 + AWAY_FIRST, Some(true)));
        away.refused(t0 + AWAY_FIRST);
        assert_eq!(away.wait(), AWAY_FIRST * 2, "then doubling again");
    }

    #[test]
    fn away_asks_at_once_when_this_user_is_back_at_the_screen() {
        let t0 = Instant::now();
        let mut away = Away::new(t0);
        for _ in 0..5 {
            away.refused(t0);
        }
        assert!(!away.due(t0, Some(false)));
        assert!(
            away.due(t0, Some(true)),
            "back at the screen: asked at once"
        );
        // Only on the change: still at the screen, the wait holds.
        away.refused(t0);
        assert!(!away.due(t0, Some(true)));
        // Unknown (the console cannot be looked at): only the wait counts.
        assert!(!away.due(t0, None));
    }

    #[test]
    fn the_card_crates_refusals_for_another_user_are_waits_and_nothing_else_is() {
        assert!(away_refusal(&OwnError::Other(
            AttachError::NotConsoleUser.to_string()
        )));
        assert!(away_refusal(&OwnError::Other(
            AttachError::Revoked.to_string()
        )));
        assert!(!away_refusal(&OwnError::Missing));
        assert!(!away_refusal(&OwnError::owned(Some(7))));
        // Core Audio's answer meant for another request: a wait too, with plain words of its
        // own (not "another user").
        let not_for_us = OwnError::Other(AttachError::AnswerNotForUs.to_string());
        assert_eq!(away_words(&not_for_us), Some(NOT_FOR_US));
        assert!(!NOT_FOR_US.contains("another user"));
        assert_eq!(
            away_words(&OwnError::Other(AttachError::NotConsoleUser.to_string())),
            Some(AWAY)
        );
        assert!(!away_refusal(&OwnError::Other("the system refused".into())));
    }

    /// Whether the test's user is at the screen, as the card's control thread sees it.
    fn screen(at: bool) -> (Arc<AtomicBool>, AtScreen) {
        let flag = Arc::new(AtomicBool::new(at));
        let seen = flag.clone();
        (flag, Arc::new(move || Some(seen.load(Ordering::Relaxed))))
    }

    /// A card whose own() is refused for another user while `refused` is set, and else gives a
    /// new fake each time (its handle sent to `handles`); counts the asks.
    fn shared_mac(
        at_screen: AtScreen,
        refused: Arc<AtomicBool>,
    ) -> (
        Arc<Card>,
        Arc<AtomicU64>,
        std::sync::mpsc::Receiver<FakeCardHandle>,
    ) {
        let asks = Arc::new(AtomicU64::new(0));
        let counted = asks.clone();
        let (handles_tx, handles) = std::sync::mpsc::channel();
        // As the card crate does: while this program still holds the card, it answers Busy
        // with this program's own pid, before the plug-in is asked anything.
        let held: Arc<Mutex<Option<FakeCardHandle>>> = Arc::new(Mutex::new(None));
        let card = Card::with_host_at_screen(count(2), count(2), at_screen, move || {
            counted.fetch_add(1, Ordering::Relaxed);
            let mut held = lock(&held);
            if held.as_ref().is_some_and(|h| h.dropped() != (true, true)) {
                return Err(OwnError::owned(Some(std::process::id())));
            }
            if refused.load(Ordering::Relaxed) {
                return Err(OwnError::Other(AttachError::NotConsoleUser.to_string()));
            }
            let (host, handle) = FakeHost::new();
            *held = Some(handle.clone());
            let _ = handles_tx.send(handle);
            Ok(host)
        });
        (card, asks, handles)
    }

    #[test]
    fn a_second_account_is_refused_and_the_engine_waits_without_the_card() {
        let (_flag, at_screen) = screen(false);
        let refused = Arc::new(AtomicBool::new(true));
        let (card, asks, _handles) = shared_mac(at_screen, refused);
        // Not an error: the engine opens its sides and goes on, without the card.
        let sink = card.open_sink(2).expect("a wait, not a failure");
        let source = card.open_source(2).expect("a wait, not a failure");
        assert_eq!(sink.notice().as_deref(), Some(AWAY));
        std::thread::sleep(Duration::from_millis(1_600));
        assert!(sink.failed().is_none(), "{:?}", sink.failed());
        assert!(source.failed().is_none(), "{:?}", source.failed());
        // Asked at the start, after 1 s, and not again before 3 s: no retry every pass.
        let n = asks.load(Ordering::Relaxed);
        assert!((1..=2).contains(&n), "{n} asks in 1.6 s");
        assert_eq!(sink.notice().as_deref(), Some(AWAY), "said once, kept");
    }

    #[test]
    fn an_answer_meant_for_another_request_is_waited_out_and_said_plainly() {
        // Whether this user is at the screen is not known: only the wait counts (no early ask
        // that could race the notice read below).
        let asks = Arc::new(AtomicU64::new(0));
        let counted = asks.clone();
        let card = Card::with_host(count(2), count(2), move || {
            if counted.fetch_add(1, Ordering::Relaxed) == 0 {
                return Err(OwnError::Other(AttachError::AnswerNotForUs.to_string()));
            }
            Ok(FakeHost::new().0)
        });
        let sink = card.open_sink(2).expect("a wait, not a failure");
        assert_eq!(sink.notice().as_deref(), Some(NOT_FOR_US));
        // Asked again after the first wait (1 s), and taken.
        wait_for(|| sink.notice().as_deref() == Some(BACK));
        assert!(sink.failed().is_none());
        assert_eq!(asks.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn the_card_is_taken_at_once_when_this_user_comes_back_to_the_screen() {
        let (flag, at_screen) = screen(false);
        let refused = Arc::new(AtomicBool::new(true));
        let (card, _asks, handles) = shared_mac(at_screen, refused.clone());
        let sink = card.open_sink(2).unwrap();
        assert!(handles.try_recv().is_err(), "no card yet");
        refused.store(false, Ordering::Relaxed);
        flag.store(true, Ordering::Relaxed);
        let handle = handles
            .recv_timeout(Duration::from_millis(500))
            .expect("asked again within a control pass of coming back");
        wait_for(|| handle.channels() == (2, 2));
        handle.record_inputs(true);
        let _ = handle.written_inputs();
        std::thread::sleep(Duration::from_millis(200));
        assert!(!handle.written_inputs().is_empty(), "written to again");
        assert_eq!(sink.notice().as_deref(), Some(BACK));
        assert!(sink.failed().is_none());
    }

    #[test]
    fn a_withdrawn_card_is_let_go_at_once_and_waited_for() {
        let (flag, at_screen) = screen(true);
        let refused = Arc::new(AtomicBool::new(false));
        let (card, asks, handles) = shared_mac(at_screen, refused.clone());
        let sink = card.open_sink(2).unwrap();
        let first = handles.try_recv().expect("taken");
        assert!(sink.notice().is_none());

        // Another user comes to the screen: the plug-in withdraws the memory (the card goes
        // stale and cannot be attached again for this user).
        refused.store(true, Ordering::Relaxed);
        flag.store(false, Ordering::Relaxed);
        first.reattach_answers(vec![Reattached::Unavailable]);
        first.make_stale();
        wait_for(|| first.dropped() == (true, true));
        assert_eq!(sink.notice().as_deref(), Some(AWAY));
        assert!(sink.failed().is_none(), "the engine goes on");
        let before = asks.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(
            asks.load(Ordering::Relaxed),
            before,
            "no ask within the first second"
        );

        // Back at the screen: taken again.
        refused.store(false, Ordering::Relaxed);
        flag.store(true, Ordering::Relaxed);
        let second = handles
            .recv_timeout(Duration::from_millis(500))
            .expect("taken again");
        wait_for(|| sink.notice().as_deref() == Some(BACK));
        assert_eq!(second.dropped(), (false, false));
    }

    #[test]
    fn a_withdrawn_card_is_let_go_even_when_the_console_still_names_this_user() {
        // The plug-in judges by the session's own record, /dev/console a moment later (a fast
        // user switch's login window, say): after a while unreachable, the card is asked for
        // once, and its refusal is the plug-in's word.
        let (_flag, at_screen) = screen(true);
        let refused = Arc::new(AtomicBool::new(false));
        let (card, _asks, handles) = shared_mac(at_screen, refused.clone());
        let sink = card.open_sink(2).unwrap();
        let first = handles.try_recv().expect("taken");
        refused.store(true, Ordering::Relaxed);
        first.reattach_answers(vec![Reattached::Unavailable]);
        first.make_stale();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(first.dropped(), (false, false), "not at once");
        let until = Instant::now() + Duration::from_secs(4);
        while first.dropped() != (true, true) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(first.dropped(), (true, true), "let go after the refusal");
        assert_eq!(sink.notice().as_deref(), Some(AWAY));
        assert!(sink.failed().is_none());
    }

    #[test]
    fn at_the_login_window_the_card_says_nobody_is_at_the_screen() {
        assert_eq!(screen_notice(AWAY, true), NOBODY);
        assert_eq!(screen_notice(AWAY, false), AWAY);
        assert_eq!(screen_notice(NOT_FOR_US, true), NOT_FOR_US);
    }

    #[test]
    fn a_driver_changed_under_a_running_engine_is_said_not_retried_for_ever() {
        // A stale card that cannot be attached again, the driver now of another layout: the
        // card is let go before it is asked for, so the card crate reaches the plug-in (not
        // its own Busy for this program), and the words are said.
        let (_flag, at_screen) = screen(true);
        let asks = Arc::new(AtomicU64::new(0));
        let counted = asks.clone();
        let held: Arc<Mutex<Option<FakeCardHandle>>> = Arc::new(Mutex::new(None));
        let kept = held.clone();
        let card = Card::with_host_at_screen(count(2), count(2), at_screen, move || {
            let n = counted.fetch_add(1, Ordering::Relaxed);
            let mut held = lock(&kept);
            if held.as_ref().is_some_and(|h| h.dropped() != (true, true)) {
                return Err(OwnError::owned(Some(std::process::id())));
            }
            if n > 0 {
                return Err(OwnError::Other(
                    AttachError::Version {
                        found: 4,
                        expected: 3,
                    }
                    .to_string(),
                ));
            }
            let (host, handle) = FakeHost::new();
            *held = Some(handle);
            Ok(host)
        });
        let sink = card.open_sink(2).unwrap();
        let first = lock(&held).clone().expect("taken");
        first.reattach_answers(vec![Reattached::Unavailable]);
        first.make_stale();
        let said = |s: &MacSink| {
            let words = format!("{:?} {:?}", s.notice(), s.failed());
            words.contains("update Anyway Route").then_some(words)
        };
        let until = Instant::now() + Duration::from_secs(5);
        while said(&sink).is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            said(&sink).is_some(),
            "{:?} {:?}",
            sink.notice(),
            sink.failed()
        );
        assert_eq!(first.dropped(), (true, true));
        let n = asks.load(Ordering::Relaxed);
        assert!(n <= 3, "asked {n} times: retried in a loop");
    }

    #[test]
    fn a_stale_card_while_this_user_is_at_the_screen_is_kept_and_attached_again() {
        // Core Audio restarting, not another user: the card is kept, as before.
        let (_flag, at_screen) = screen(true);
        let (card, _asks, handles) = shared_mac(at_screen, Arc::new(AtomicBool::new(false)));
        let sink = card.open_sink(2).unwrap();
        let handle = handles.try_recv().unwrap();
        handle.reattach_answers(vec![Reattached::Unavailable]);
        handle.make_stale();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(handle.dropped(), (false, false));
        assert!(sink.notice().is_none());
        handle.reattach_answers(vec![Reattached::Counts(2, 2)]);
        handle.record_inputs(true);
        let _ = handle.written_inputs();
        std::thread::sleep(Duration::from_millis(300));
        assert!(!handle.written_inputs().is_empty());
    }

    #[test]
    fn a_runner_on_a_refused_card_has_its_device_and_does_not_drop_it() {
        // The engine's side: the open succeeds, and no failure is reported pass after pass,
        // so the engine neither ends nor reopens the card in a loop.
        let (_flag, at_screen) = screen(false);
        let (card, _asks, _handles) = shared_mac(at_screen, Arc::new(AtomicBool::new(true)));
        let mut runner =
            crate::runner::Runner::new(std::net::Ipv4Addr::LOCALHOST, sink_opener(card));
        assert!(runner.device_present(), "{:?}", runner.device_error());
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(runner.drop_failed(), None);
        }
        assert!(runner.device_present());
        assert_eq!(runner.notice().as_deref(), Some(AWAY));
    }

    #[test]
    fn the_words_for_a_driver_name_the_package_never_the_hand_install() {
        // An older driver than this program: reinstall the package.
        let words = own_words(&OwnError::Other(
            AttachError::Version {
                found: 2,
                expected: 3,
            }
            .to_string(),
        ));
        // In the order card-version says it: a restart first (an old helper still running is
        // the usual cause after an upgrade), then the package again.
        assert!(
            words.contains("restart the Mac, and if it says so again, reinstall Anyway Route"),
            "{words}"
        );
        assert!(!words.contains("update Anyway Route"), "{words}");
        assert!(!words.contains("install.sh"), "{words}");
        // A newer one: update this program.
        let words = own_words(&OwnError::Other(
            AttachError::Version {
                found: 4,
                expected: 3,
            }
            .to_string(),
        ));
        assert!(words.contains("update Anyway Route"), "{words}");
        assert!(!words.contains("reinstall"), "{words}");
        assert!(!words.contains("install.sh"), "{words}");
        let words = own_words(&OwnError::Other(AttachError::NotInstalled.to_string()));
        assert!(!words.contains("install.sh"), "{words}");
        assert!(own_words(&OwnError::Missing).contains("reinstall Anyway Route"));
    }
    #[test]
    fn the_driver_is_judged_by_the_layouts_it_serves() {
        use anyway_card::control::PluginVersion;
        let v = |low, high| {
            Ok(Some(PluginVersion {
                version: "0.1.0".into(),
                layouts: (low, high),
            }))
        };
        assert_eq!(
            judge_driver(v(LAYOUT, LAYOUT)),
            Driver::Serves(format!("0.1.0 layout {LAYOUT}-{LAYOUT}"))
        );
        assert_eq!(
            judge_driver(v(LAYOUT - 1, LAYOUT - 1)),
            Driver::Other(format!("0.1.0 layout {0}-{0}", LAYOUT - 1))
        );
        assert!(matches!(judge_driver(Ok(None)), Driver::Other(_)));
        assert_eq!(judge_driver(Err("no".into())), Driver::Unread("no".into()));
        assert_eq!(LAYOUT, 3, "the layout of private access");
        assert!(driver_advice(&format!("0.2.0 layout {0}-{0}", LAYOUT + 1))
            .contains("update Anyway Route"));
        let older = driver_advice(&format!("0.1.0 layout {0}-{0}", LAYOUT - 1));
        assert!(
            older.contains("reinstall Anyway Route") && !older.contains("update"),
            "{older}"
        );
        assert!(driver_advice("a driver from before it said its version")
            .contains("reinstall Anyway Route"));
    }
}
