// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The desktop app's one object, [`App`] (feature `desktop`): which engines there are, the one
//! chosen, what its window shows, the notifications due, and the history. The shell (a window,
//! a tray icon, the system's notifications) draws what [`App::shown`] says and hands presses
//! back. It holds no rule and no text of its own.
//!
//! ```no_run
//! # use std::sync::{mpsc, Arc};
//! use anyway_route_app::desktop::{App, Config, View};
//!
//! let (tell, told) = mpsc::channel();
//! let config = Config { state_dir: "/tmp/anyway".into(), ..Config::default() };
//! let app = App::start(config, Arc::new(move || drop(tell.send(()))))?;
//! while told.recv().is_ok() {
//!     let shown = app.shown();
//!     println!("{}", shown.summary);
//!     if let View::Page { url, .. } = shown.view {
//!         println!("the window shows {url}");
//!     }
//!     for n in app.notices() {
//!         println!("{}: {}", n.title, n.body);
//!     }
//! }
//! # Ok::<(), String>(())
//! ```
//!
//! `examples/desktop.rs` is a whole shell in a terminal: `cargo run -p anyway-route-app
//! --features desktop --example desktop -- --help`.
//!
//! **Any runtime, or none.** `App` has threads of its own and is no `Future`: each call returns
//! at once, from any thread, inside an async runtime or not. `changed` is called from one of
//! its threads, at most ten times a second: post it to the UI thread, then read
//! [`App::shown`] and [`App::notices`] again there.
//!
//! **What an engine is known by.** Its device ID. Two addresses that say one device ID and one
//! name are one engine (a computer on Wi-Fi and cable); with another name, the second is listed
//! by itself, for cards cloned from one image. An engine that says no device ID is known by its
//! address and its name together: at another address it is another engine, and so is one that
//! says another name at the same address, unless the name changed while its connection was up.
//! The window never goes to such another by itself: it says so, and offers it. A device ID is
//! what a device says of itself and proves nothing.

mod find;
#[cfg(feature = "sample")]
mod sample;

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use anyway_route_core::view::{display_name, isolated, name_order};
use serde::{Deserialize, Serialize};

use crate::awake::{self, Looks, Marker, Told};
use crate::control::{self, key, Control, Settings, Watched, DEFAULT_PORT};
use crate::files::Kept;
use crate::history::{Event, EventKind, Held, History};
use crate::known::Known;
use crate::watch::{Seen, Watch};
use crate::words::{self, LocalClock};

pub use crate::watch::Notice;

#[cfg(all(feature = "sample", not(debug_assertions)))]
compile_error!("the feature `sample` shows made-up engines: it is for trying, never for a release");

/// What the app is started with.
#[derive(Clone, Debug, Default)]
pub struct Config {
    /// The app's own folder for what it keeps: the devices the person added, the engine
    /// chosen, the history. Made when it is not there. One running app per folder.
    pub state_dir: PathBuf,
    /// An engine's address from the command line: as [`App::choose_address`].
    pub engine: Option<String>,
    /// Loopback counts as a place an engine may be: this computer's own engine at 127.0.0.1,
    /// and the tests' engines.
    pub loopback: bool,
}

/// What the window and the tray show now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The window's title: the chosen engine's name, or the app's.
    pub title: String,
    /// All engines in a line, for the tray: "3 engines, all well".
    pub summary: String,
    /// Something needs attention: the tray icon says so.
    pub problem: bool,
    /// The engines, by name.
    pub engines: Vec<Engine>,
    /// What the window holds.
    pub view: View,
    /// When nothing was watched last (the computer slept, the app was closed), in a sentence;
    /// None when there is nothing to say, or it was more than a day ago. To be shown where the
    /// engines are listed: silence before it says nothing.
    pub gap: Option<String>,
    /// What the app could not keep on this computer's disk, in a sentence, to be shown where the
    /// engines are listed; None when all is kept.
    pub trouble: Option<String>,
}

/// One engine in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Engine {
    /// What it is known by; not to be parsed or shown. Its device ID, not its address: it is the
    /// same engine after its address changed. One that says no device ID is known by its
    /// address and name together.
    pub id: String,
    pub name: String,
    /// How it does, in words.
    pub state: String,
    /// Nothing to see to: it answers, and nothing on it needs attention.
    pub ok: bool,
    /// The one the window shows, or waits for.
    pub chosen: bool,
    /// The person chose or added it: kept in the list and over a restart.
    pub own: bool,
    /// It runs on this computer.
    pub here: bool,
}

/// What the window holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    /// The chosen engine's own page. Only while its AES70 connection is up, what answers there is
    /// the engine chosen, and its page has answered over HTTP on that connection: the window
    /// never has a browser's error page to show.
    Page {
        /// [`Engine::id`].
        engine: String,
        /// `http://`, the address it is connected at, and its page's port.
        url: String,
        /// Another number after each reconnect: load the page again.
        visit: u64,
    },
    /// Words in place of a page.
    Say {
        heading: String,
        lines: Vec<String>,
        /// A button: what to give [`App::choose`], and its text.
        offer: Option<(String, String)>,
    },
}

/// A device silent for three of these is lost: 6 s, a pulled cable included. With what
/// [`crate::watch`] waits, a loss is told within about 10 s.
const KEEP_ALIVE_MS: u32 = 2_000;
const RETRY_MOST: Duration = Duration::from_secs(10);
/// The most devices connected to because they were found.
const FOUND_MOST: usize = 256;
/// Between two looks: at least, when something waits for its time, and at most.
const LOOK_LEAST: Duration = Duration::from_millis(100);
const LOOK_SOON: Duration = Duration::from_millis(250);
const LOOK_MOST: Duration = Duration::from_secs(1);
/// One only found that does not answer any more is listed for this long.
const LISTED_FOR_MS: u64 = 3_600_000;
/// A gap is said for this long.
const GAP_SAID_MS: u64 = 86_400_000;
/// The notifications held for a shell that does not fetch them.
const NOTICES_MOST: usize = 32;
/// The file that says which engine the window goes to.
const CHOSEN: &str = "chosen-engine.json";

/// What a test sets otherwise.
#[doc(hidden)]
#[derive(Clone)]
pub struct Options {
    /// Whether anything is looked for on the network (DNS-SD, `anyway.local`).
    pub search: bool,
    /// The port this computer's own engine is looked for on; None: not looked for.
    pub own_port: Option<u16>,
    pub clock: LocalClock,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            search: true,
            own_port: Some(DEFAULT_PORT),
            clock: Arc::new(crate::local_time::system),
        }
    }
}

/// How often an engine's page is asked for while it has not answered, and how long it may take.
const PAGE_EVERY: Duration = Duration::from_secs(1);
const PAGE_WAIT: Duration = Duration::from_secs(2);

/// Whether `url` ([`page_url`]'s) answers over HTTP, with anything but a fault of its own.
async fn answers_http(url: &str) -> bool {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let Some(host) = url
        .strip_prefix("http://")
        .and_then(|r| r.strip_suffix('/'))
    else {
        return false;
    };
    let ask = async {
        let mut to = tokio::net::TcpStream::connect(host).await?;
        let ask = format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        to.write_all(ask.as_bytes()).await?;
        // "HTTP/1.1 200"
        let mut said = [0; 12];
        to.read_exact(&mut said).await?;
        std::io::Result::Ok(said)
    };
    match tokio::time::timeout(PAGE_WAIT, ask).await {
        Ok(Ok(said)) => said.starts_with(b"HTTP/1.") && matches!(said[9], b'1'..=b'4'),
        _ => false,
    }
}

/// The page asked for ([`answers_http`]) of one connection to one engine.
struct Asked {
    /// The row in [`Control`], its connection, and the address.
    of: (String, u64, String),
    answered: Arc<std::sync::atomic::AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Asked {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Which engine the window goes to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Chosen {
    /// What it is known by ([`Engine::id`]); None: an address typed, nobody answered yet.
    #[serde(default)]
    id: Option<String>,
    /// The device's row in [`Control`].
    row: String,
    #[serde(default)]
    name: String,
}

/// What a press asks for, carried out on the app's own thread.
enum Act {
    Choose(String),
    Address(String),
    Forget(String),
}

/// What the app's thread and the shell's calls share.
#[derive(Default)]
struct Post {
    acts: Vec<Act>,
    poked: bool,
    stop: bool,
}

struct Shared {
    post: Mutex<Post>,
    wake: Condvar,
    shown: Mutex<Arc<Shown>>,
    notices: Mutex<Vec<Notice>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn poke(&self, act: Option<Act>) {
        let mut post = lock(&self.post);
        post.acts.extend(act);
        post.poked = true;
        drop(post);
        self.wake.notify_one();
    }
}

/// The app's core. Dropped, or stopped, it lets go of every engine; their sound goes on.
pub struct App {
    #[cfg(feature = "sample")]
    sample: Option<Arc<sample::Fake>>,
    shared: Arc<Shared>,
    held: Held,
    files: Vec<PathBuf>,
    thread: Option<JoinHandle<()>>,
}

impl App {
    /// Starts it. Err: why it cannot, in a sentence (its folder cannot be made, say).
    pub fn start(config: Config, changed: Arc<dyn Fn() + Send + Sync>) -> Result<App, String> {
        App::start_with(config, changed, Options::default())
    }

    #[doc(hidden)]
    pub fn start_with(
        config: Config,
        changed: Arc<dyn Fn() + Send + Sync>,
        options: Options,
    ) -> Result<App, String> {
        let dir = config.state_dir;
        let typed = config.engine.as_deref().map(address).transpose()?;
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("The app's folder cannot be made ({e}): {}", dir.display()))?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("anyway-app")
            .enable_all()
            .build()
            .map_err(|e| format!("The app cannot start: {e}"))?;
        let shared = Arc::new(Shared {
            post: Mutex::default(),
            wake: Condvar::new(),
            shown: Mutex::new(Arc::new(nothing())),
            notices: Mutex::default(),
        });
        let poker = {
            let shared = Arc::downgrade(&shared);
            move || {
                if let Some(s) = shared.upgrade() {
                    s.poke(None);
                }
            }
        };
        let settings = Settings {
            keep_alive_ms: KEEP_ALIVE_MS,
            retry_most: RETRY_MOST,
            found_most: FOUND_MOST,
            anyway_first: true,
            web_page: true,
        };
        let known = Known::load(dir.join(crate::known::FILE));
        let loopback = config.loopback;
        let control = Control::with(runtime.handle().clone(), Arc::new(poker), settings).remember(
            known,
            Arc::new(move || find::reach_of(&find::nics(), loopback)),
        );
        if options.search {
            runtime.spawn(find::by_dns_sd(control.clone()));
            runtime.spawn(find::by_name(control.clone()));
        }
        if let Some(port) = options.own_port {
            runtime.spawn(find::own(control.clone(), loopback, port));
        }
        let history = History::open(&dir, crate::history::LIMIT);
        let held = history.held();
        let files = [crate::history::OLD, crate::history::FILE];
        let files = files.map(|f| dir.join(f)).to_vec();
        let mut inside = Inside::new(
            &dir,
            control,
            history,
            options.clock,
            shared.clone(),
            runtime.handle().clone(),
        );
        if let Some(id) = typed {
            inside.act(Act::Address(id));
        }
        // What is shown first is there before this returns.
        inside.look();
        let thread = std::thread::Builder::new()
            .name("anyway-watch".into())
            .spawn(move || inside.run(&*changed, runtime))
            .map_err(|e| format!("The app cannot start: {e}"))?;
        Ok(App {
            #[cfg(feature = "sample")]
            sample: None,
            shared,
            held,
            files,
            thread: Some(thread),
        })
    }

    /// An app with made-up engines and no network, to try a shell on.
    #[cfg(feature = "sample")]
    pub fn sample(changed: Arc<dyn Fn() + Send + Sync>) -> App {
        App {
            sample: Some(sample::Fake::start(changed)),
            shared: Arc::new(Shared {
                post: Mutex::default(),
                wake: Condvar::new(),
                shown: Mutex::new(Arc::new(nothing())),
                notices: Mutex::default(),
            }),
            held: Held::default(),
            files: Vec::new(),
            thread: None,
        }
    }

    /// What to show now, from memory.
    pub fn shown(&self) -> Shown {
        #[cfg(feature = "sample")]
        if let Some(s) = &self.sample {
            return s.shown();
        }
        let shown = lock(&self.shared.shown).clone();
        Arc::unwrap_or_clone(shown)
    }

    /// The window goes to engine `id`: one of [`Shown::engines`], or the one a [`View::Say`]
    /// offers ("yes, take this other device"). It is the person's own from now on, and
    /// remembered. Nothing for one not there any more.
    pub fn choose(&self, id: &str) {
        #[cfg(feature = "sample")]
        if let Some(s) = &self.sample {
            return s.choose(id);
        }
        self.shared.poke(Some(Act::Choose(id.to_string())));
    }

    /// The window goes to the engine at `text`, as a person typed it: an address or a name, with
    /// a port or without. Whoever answers there first, as long as the app runs, is the one
    /// meant; it is remembered as that device. Err: the sentence to show, nothing done.
    pub fn choose_address(&self, text: &str) -> Result<(), String> {
        let id = address(text)?;
        self.shared.poke(Some(Act::Address(id)));
        Ok(())
    }

    /// Lets go of engine `id`: it is no more the person's own, nor listed unless it is found on
    /// the network again. For one that will not come back.
    pub fn forget(&self, id: &str) {
        self.shared.poke(Some(Act::Forget(id.to_string())));
    }

    /// The notifications due now, each handed over once. Grouping, engines that come and go, and
    /// quiet after the computer woke are settled here ([`crate::watch`]): show what comes.
    pub fn notices(&self) -> Vec<Notice> {
        #[cfg(feature = "sample")]
        if let Some(s) = &self.sample {
            return s.notices();
        }
        std::mem::take(&mut lock(&self.shared.notices))
    }

    /// The newest `most` records of the history, the newest first (at most
    /// [`crate::history::HELD`] are held).
    pub fn history(&self, most: usize) -> Vec<Event> {
        self.held.newest(most)
    }

    /// The history's files, the older first, to be given away; one may not be there yet.
    pub fn history_files(&self) -> &[PathBuf] {
        &self.files
    }

    /// Ends it: that the app watched until now is written down, and every connection closed.
    /// Waits for that, well under a second.
    pub fn stop(self) {}
}

impl Drop for App {
    fn drop(&mut self) {
        lock(&self.shared.post).stop = true;
        self.shared.wake.notify_one();
        if let Some(t) = self.thread.take() {
            // The last hold may be let go inside `changed`, on that very thread.
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
    }
}

/// Before anything is known.
fn nothing() -> Shown {
    Shown {
        title: words::APP.to_string(),
        summary: words::LOOKING.to_string(),
        problem: false,
        engines: Vec::new(),
        view: View::Say {
            heading: words::LOOKING.to_string(),
            lines: words::LOOKING_LINES.map(str::to_string).to_vec(),
            offer: None,
        },
        gap: None,
        trouble: None,
    }
}

/// What a person typed as a device's row (`host:port`). Err: what to say.
fn address(text: &str) -> Result<String, String> {
    let text = text.trim();
    let wrong = || {
        format!(
            "\u{201c}{text}\u{201d} is no address. {}",
            words::TYPE_ADDRESS
        )
    };
    if text.is_empty() {
        return Err(words::TYPE_ADDRESS.to_string());
    }
    if let Ok(ip) = text
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
    {
        return Ok(key(&ip.to_string(), DEFAULT_PORT));
    }
    if let Ok(at) = text.parse::<SocketAddr>() {
        return match at.port() {
            0 => Err(wrong()),
            port => Ok(key(&at.ip().to_string(), port)),
        };
    }
    let (host, port) = match text.rsplit_once(':') {
        None => (text, DEFAULT_PORT),
        Some((host, port)) => match port.parse::<u16>() {
            Ok(port) if port != 0 => (host, port),
            _ => return Err(wrong()),
        },
    };
    let of_name = |c: char| c.is_alphanumeric() || matches!(c, '-' | '.' | '_');
    // Digits and dots alone would be an address, and it is none.
    let digits = host.chars().all(|c| c.is_ascii_digit() || c == '.');
    if host.is_empty() || host.len() > 253 || digits || !host.chars().all(of_name) {
        return Err(wrong());
    }
    Ok(key(host, port))
}

/// What a device is known by ([`Engine::id`]): `row` is its row in [`Control`].
fn known_by(aid: Option<[u8; 16]>, row: &str, name: &str) -> String {
    match aid {
        Some(aid) => crate::known::Who::hex(&aid),
        None => format!("at {row} {name}"),
    }
}

/// `http://` with the address connected to and the port of the page `said` by the engine: an
/// engine cannot send the window elsewhere. None for no page, for another scheme, and for an
/// address no link can name (IPv6 with a zone).
fn page_url(at: SocketAddr, said: &str) -> Option<String> {
    let rest = said.strip_prefix("http://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let port: u16 = match host.rsplit_once(':') {
        Some((_, port)) if !port.ends_with(']') => port.parse().ok()?,
        _ => 80,
    };
    let zone = matches!(at, SocketAddr::V6(v6) if v6.scope_id() != 0);
    (port != 0 && !zone)
        .then(|| format!("http://{}/", SocketAddr::new(at.ip().to_canonical(), port)))
}

/// One engine as it stands: one or more rows of [`Control`].
#[derive(Clone, Debug)]
struct Row {
    id: String,
    name: String,
    /// Its rows in [`Control`], the one that counts first.
    rows: Vec<Watched>,
    /// Since when it does not answer, in seconds since 1970; None when it does, or never did
    /// since the app started.
    lost_at: Option<u64>,
    /// When it answered last, by the steady clock.
    seen: u64,
}

impl Row {
    fn up(&self) -> bool {
        self.rows.first().is_some_and(|r| r.up)
    }

    fn own(&self) -> bool {
        self.rows.iter().any(|r| r.own)
    }

    fn other(&self) -> Option<(&Watched, &control::Other)> {
        if self.up() {
            return None;
        }
        let other = |r: &'_ Watched| r.other.is_some();
        let r = self.rows.iter().find(|r| other(r))?;
        Some((r, r.other.as_ref()?))
    }

    /// Its state in words, and whether there is nothing to see to.
    fn state(&self, clock: &LocalClock, now: u64) -> (String, bool) {
        let first = self.rows.first().filter(|r| r.up);
        let Some(r) = first else {
            let said = match self.lost_at {
                _ if self.other().is_some() => words::ANOTHER.to_string(),
                Some(at) => format!("does not answer since {}", words::time(clock, at, now)),
                None => words::NOT_YET.to_string(),
            };
            return (said, false);
        };
        let alerts: Vec<&String> = r.failed.iter().chain(&r.warned).collect();
        match alerts.as_slice() {
            _ if !r.attention => (words::OK.to_string(), true),
            [] => ("needs attention".to_string(), false),
            [one] => (display_name(one), false),
            [one, more @ ..] => (
                format!("{} and {} more", display_name(one), more.len()),
                false,
            ),
        }
    }
}

/// The app's thread.
struct Inside {
    control: Control,
    history: History,
    clock: LocalClock,
    shared: Arc<Shared>,
    watch: Watch,
    looks: Looks,
    marker: Marker,
    marked: u64,
    /// The engines seen since the start, by what they are known by.
    rows: BTreeMap<String, Row>,
    chosen: Option<Chosen>,
    chosen_file: Kept,
    /// Which connection the window is on: the row and its number.
    page: Option<(String, u64)>,
    /// Whether the page the window is to show answers.
    asked: Option<Asked>,
    runtime: tokio::runtime::Handle,
    /// Rows typed since the start: whoever answers there first is the one meant.
    typed: BTreeSet<String>,
    /// The last time nothing was watched.
    gap: Option<Event>,
}

impl Inside {
    fn new(
        dir: &Path,
        control: Control,
        mut history: History,
        clock: LocalClock,
        shared: Arc<Shared>,
        runtime: tokio::runtime::Handle,
    ) -> Inside {
        let (steady, wall) = (awake::steady_ms(), awake::wall_ms());
        let marker = Marker::new(dir);
        let gap = marker.gap(wall).map(|g| gap_event(g, words::GAP_CLOSED));
        // One of before the app was closed is said on, for its day.
        let before = || {
            let held = history.newest(usize::MAX).into_iter();
            held.into_iter().find(|e| e.kind == EventKind::Gap)
        };
        let last = gap.clone().or_else(before);
        history.add(gap.into_iter().collect());
        marker.mark(wall);
        let path = dir.join(CHOSEN);
        let chosen = std::fs::read(&path).ok();
        let chosen = chosen.and_then(|b| serde_json::from_slice(&b).ok());
        Inside {
            control,
            history,
            clock,
            shared,
            watch: Watch::new(steady),
            looks: Looks::default(),
            marker,
            marked: steady,
            rows: BTreeMap::new(),
            chosen,
            chosen_file: Kept::new(path),
            page: None,
            asked: None,
            runtime,
            typed: BTreeSet::new(),
            gap: last,
        }
    }

    fn run(mut self, changed: &(dyn Fn() + Send + Sync), runtime: tokio::runtime::Runtime) {
        loop {
            let wait = if self.watch.busy() {
                LOOK_SOON
            } else {
                LOOK_MOST
            };
            let acts = {
                let post = lock(&self.shared.post);
                let idle = |p: &mut Post| !p.poked && !p.stop;
                let (mut post, _) = self
                    .shared
                    .wake
                    .wait_timeout_while(post, wait, idle)
                    .unwrap_or_else(PoisonError::into_inner);
                if post.stop {
                    break;
                }
                post.poked = false;
                std::mem::take(&mut post.acts)
            };
            for act in acts {
                self.act(act);
            }
            if self.look() {
                changed();
            }
            std::thread::sleep(LOOK_LEAST);
        }
        self.marker.mark(awake::wall_ms());
        self.control.shutdown();
        runtime.shutdown_background();
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Address(id) => {
                let id = self.control.add(&id);
                self.typed.insert(id.clone());
                self.choose(Chosen {
                    id: None,
                    name: String::new(),
                    row: id,
                });
            }
            Act::Choose(id) => self.choose_id(&id),
            Act::Forget(id) => {
                let Some(row) = self.rows.remove(&id) else {
                    return;
                };
                for r in &row.rows {
                    if let Some(saved) = self.control.saved_as(&r.id) {
                        let _ = self.control.forget(&saved);
                    }
                }
                if self.chosen.as_ref().is_some_and(|c| self.is(c, &row)) {
                    self.chosen = None;
                    self.keep_chosen();
                }
            }
        }
    }

    fn choose_id(&mut self, id: &str) {
        // The other device at a saved one's address.
        let other = self.rows.values().find_map(|row| {
            let (r, other) = row.other()?;
            (known_by(other.aid, &r.id, &other.name) == id).then(|| (r.id.clone(), other.aid))
        });
        if let Some((row, aid)) = other {
            let taken = self.control.shown_now(&row);
            let taken = taken.is_some_and(|shown| self.control.use_this(&shown).is_ok());
            if taken {
                let id = aid.map(|aid| known_by(Some(aid), &row, ""));
                self.choose(Chosen {
                    id,
                    row,
                    name: String::new(),
                });
            }
            return;
        }
        let Some(row) = self.rows.get(id) else {
            return;
        };
        let Some(first) = row.rows.first() else {
            return;
        };
        if !row.own() {
            // Kept from now on. Refused when it is another by this very moment: the next look
            // says so.
            if let Some(shown) = self.control.shown_now(&first.id) {
                let _ = self.control.add_shown(&shown);
            }
        }
        self.choose(Chosen {
            id: Some(id.to_string()),
            row: first.id.clone(),
            name: row.name.clone(),
        });
    }

    fn choose(&mut self, chosen: Chosen) {
        if self.chosen.as_ref() != Some(&chosen) {
            self.chosen = Some(chosen);
            self.keep_chosen();
        }
    }

    fn keep_chosen(&self) {
        let text = serde_json::to_string(&self.chosen).unwrap_or_default();
        self.chosen_file.write(self.chosen_file.number(), &text);
    }

    /// Whether `row` is the engine chosen.
    fn is(&self, chosen: &Chosen, row: &Row) -> bool {
        match &chosen.id {
            Some(id) => *id == row.id,
            None => row.rows.iter().any(|r| r.id == chosen.row),
        }
    }

    /// Looks at everything once: whether there is something new to show, to tell or in the
    /// history.
    fn look(&mut self) -> bool {
        let (steady, wall) = (awake::steady_ms(), awake::wall_ms());
        let mut events = Vec::new();
        match self.looks.look(steady, wall) {
            Told::Awake => {}
            Told::Slept(gap) => {
                self.watch.quiet(steady);
                // Written down again at once: a stop soon after is no longer gap than it was.
                self.marked = 0;
                events.push(gap_event(gap, words::GAP_ASLEEP));
            }
            Told::ClockSet(by) => events.push(Event {
                at: wall,
                from: 0,
                kind: EventKind::ClockSet,
                engine: String::new(),
                name: String::new(),
                text: format!(
                    "This computer's clock was set {} {}.",
                    words::long(by.unsigned_abs()),
                    if by > 0 { "forward" } else { "back" }
                ),
            }),
        }
        let nics = find::nics();
        let network = {
            let reach = self.control.reach();
            reach.loopback || !reach.own.is_empty()
        };
        self.gather(steady, wall);
        let seen: Vec<Seen> = self
            .rows
            .values()
            .map(|r| Seen {
                id: r.id.clone(),
                name: display_name(&r.name),
                up: r.up(),
                failed: r.rows.first().map(|w| w.failed.clone()).unwrap_or_default(),
            })
            .collect();
        let (told, notices) = self.watch.look(steady, wall, network, &seen);
        events.extend(told);
        if let Some(gap) = events.iter().rev().find(|e| e.kind == EventKind::Gap) {
            self.gap = Some(gap.clone());
        }
        if steady.saturating_sub(self.marked) >= awake::MARK_MS {
            self.marked = steady;
            self.marker.mark(wall);
        }
        let shown = self.shown(wall / 1000, network, &nics);
        let news = {
            let mut now = lock(&self.shared.shown);
            let news = **now != shown;
            if news {
                *now = Arc::new(shown);
            }
            news
        };
        let any = news || !notices.is_empty() || !events.is_empty();
        if !notices.is_empty() {
            let mut held = lock(&self.shared.notices);
            held.extend(notices);
            let over = held.len().saturating_sub(NOTICES_MOST);
            held.drain(..over);
        }
        self.history.add(events);
        any
    }

    /// The engines as [`Control`] has them now, made one where two rows are one engine, with
    /// those of before that it has let go of.
    fn gather(&mut self, steady: u64, wall: u64) {
        let mut now = self.control.engines();
        // Whoever answers first at an address typed since the start is the one meant.
        for w in &now {
            if w.other.as_ref().is_some_and(|o| o.first) && self.typed.contains(&w.id) {
                if let Some(shown) = self.control.shown_now(&w.id) {
                    let _ = self.control.use_this(&shown);
                }
            }
            if w.up {
                self.typed.remove(&w.id);
            }
        }
        // The one that counts first: the one the window is on, then those that answer, the
        // person's own, and the one connected longest.
        let page = self.page.clone();
        let on = |w: &Watched| {
            page.as_ref()
                .is_some_and(|(r, c)| *r == w.id && *c == w.conn)
        };
        now.sort_by(|a, b| {
            let of = |w: &Watched| (!w.up, !on(w), !w.own, w.conn);
            of(a).cmp(&of(b)).then_with(|| a.id.cmp(&b.id))
        });
        // One only found says who it is while it answers: silent, it is the one it was.
        let mut was: BTreeMap<&str, &String> = BTreeMap::new();
        for (id, row) in self.rows.iter().filter(|(_, r)| !r.rows.is_empty()) {
            let known = row.rows.iter().filter(|w| w.aid.is_some());
            was.extend(known.map(|w| (w.id.as_str(), id)));
        }
        let mut there: BTreeMap<String, Row> = BTreeMap::new();
        for mut w in now {
            let mut id = known_by(w.aid, &w.id, &w.name);
            let before = was.get(w.id.as_str()).filter(|_| !w.up && w.aid.is_none());
            if let Some(before) = before {
                id = before.to_string();
                let rows = self.rows.get(&id).map(|r| r.rows.as_slice());
                let same = rows.and_then(|r| r.iter().find(|b| b.id == w.id));
                w.aid = same.and_then(|b| b.aid);
            }
            let clone = |r: &Row| r.up() && w.up && r.name != w.name;
            if there.get(&id).is_some_and(clone) {
                id = format!("{id} at {}", w.id);
            }
            let row = there.entry(id.clone()).or_insert_with(|| Row {
                id,
                name: w.name.clone(),
                rows: Vec::new(),
                lost_at: None,
                seen: steady,
            });
            row.rows.push(w);
        }
        for (id, row) in &mut there {
            let Some(was) = self.rows.get(id) else {
                continue;
            };
            if !row.up() {
                row.seen = was.seen;
                row.lost_at = was.lost_at.or(was.up().then_some(wall / 1000));
            }
        }
        // Another at the same place that says no device ID either: what the old one was called
        // is over, not lost.
        let places: BTreeSet<&str> = there
            .values()
            .flat_map(|r| r.rows.iter().map(|w| w.id.as_str()))
            .collect();
        let chosen = self.chosen.as_ref().and_then(|c| c.id.clone());
        let mut kept: Vec<Row> = Vec::new();
        for (id, was) in &self.rows {
            if there.contains_key(id) {
                continue;
            }
            let replaced = was
                .rows
                .iter()
                .all(|w| w.aid.is_none() && places.contains(w.id.as_str()));
            let old = steady.saturating_sub(was.seen) > LISTED_FOR_MS;
            if replaced || (old && chosen.as_deref() != Some(id)) {
                continue;
            }
            let mut was = was.clone();
            if was.up() {
                was.lost_at = Some(wall / 1000);
            }
            for w in &mut was.rows {
                (w.up, w.conn, w.own) = (false, 0, false);
            }
            kept.push(was);
        }
        there.extend(kept.into_iter().map(|r| (r.id.clone(), r)));
        self.rows = there;
        self.follow();
    }

    /// The engine chosen, by what it is known by now.
    fn follow(&mut self) {
        let Some(chosen) = &self.chosen else { return };
        let row = match &chosen.id {
            Some(id) if self.rows.contains_key(id) => self.rows.get(id),
            // It says no device ID, and changed its name on the connection the window is on.
            Some(_) => self.rows.values().find(|r| {
                let first = r.rows.first();
                let on = first.map(|w| (w.id.clone(), w.conn));
                r.up() && self.page.is_some() && self.page == on
            }),
            // An address typed: who answers there now.
            None => {
                let up = |r: &&Row| r.up() && r.rows.iter().any(|w| w.id == chosen.row);
                self.rows.values().find(up)
            }
        };
        let Some(row) = row.filter(|r| r.up()) else {
            return;
        };
        let now = Chosen {
            id: Some(row.id.clone()),
            row: match &chosen.id {
                None => chosen.row.clone(),
                Some(_) => row.rows[0].id.clone(),
            },
            name: row.name.clone(),
        };
        self.choose(now);
    }

    /// Whether the page at `url` of the engine `w` has answered on the connection up now. Asked
    /// for anew on each connection, until it does.
    fn page_answers(&mut self, w: &Watched, url: &str) -> bool {
        use std::sync::atomic::{AtomicBool, Ordering};
        let of = (w.id.clone(), w.conn, url.to_string());
        if self.asked.as_ref().is_none_or(|a| a.of != of) {
            let answered = Arc::new(AtomicBool::new(false));
            let (url, yes, shared) = (url.to_string(), answered.clone(), self.shared.clone());
            let task = self.runtime.spawn(async move {
                while !answers_http(&url).await {
                    tokio::time::sleep(PAGE_EVERY).await;
                }
                yes.store(true, Ordering::SeqCst);
                shared.poke(None);
            });
            self.asked = Some(Asked { of, answered, task });
        }
        let asked = self.asked.as_ref();
        asked.is_some_and(|a| a.answered.load(Ordering::SeqCst))
    }

    fn shown(&mut self, now: u64, network: bool, nics: &[find::Nic]) -> Shown {
        let is_here = |r: &Row| {
            let at = r.rows.iter().filter_map(|w| w.at);
            at.into_iter().any(|at| find::is_here(nics, at.ip()))
        };
        let here = |r: &&Row| r.up() && is_here(r);
        // Nothing chosen: this computer's own engine, which is the one chosen from then on. What
        // answers at its address later is another, and only offered.
        if self.chosen.is_none() {
            let own = self.rows.values().find(here);
            let own = own.and_then(|r| {
                Some(Chosen {
                    id: Some(r.id.clone()),
                    row: r.rows.first()?.id.clone(),
                    name: r.name.clone(),
                })
            });
            if let Some(own) = own {
                self.choose(own);
            }
        }
        let chosen = self.chosen.as_ref();
        let row = chosen.and_then(|c| self.rows.values().find(|r| self.is(c, r)));
        let chosen_name = self.chosen.as_ref().map(|c| c.name.clone());
        let name = |r: &Row| {
            let known = chosen_name.as_deref();
            match (r.name.is_empty(), known) {
                (true, Some(n)) if !n.is_empty() => display_name(n),
                (true, _) => r.rows.first().map(|w| w.id.clone()).unwrap_or_default(),
                _ => display_name(&r.name),
            }
        };
        let row = row.cloned();
        let row = row.as_ref();
        let up = row.and_then(|r| r.rows.first()).filter(|w| w.up);
        let url = up.and_then(|w| Some((w, page_url(w.at?, &w.page)?)));
        let answers = url.as_ref().is_some_and(|(w, u)| self.page_answers(w, u));
        let view = self.view(row, url.map(|(_, u)| (u, answers)), network, now);
        self.page = up.map(|w| (w.id.clone(), w.conn));
        let title = match (row, &self.chosen) {
            (Some(r), _) => name(r),
            (None, Some(c)) if !c.name.is_empty() => display_name(&c.name),
            (None, Some(c)) => c.row.clone(),
            (None, None) => words::APP.to_string(),
        };
        let chosen = row.map(|r| r.id.clone());
        let mut engines: Vec<Engine> = Vec::with_capacity(self.rows.len());
        let (mut off, mut ill) = (0, 0);
        for r in self.rows.values() {
            let (state, ok) = r.state(&self.clock, now);
            off += usize::from(!r.up());
            ill += usize::from(r.up() && !ok);
            engines.push(Engine {
                id: r.id.clone(),
                name: name(r),
                state,
                ok,
                chosen: chosen.as_ref() == Some(&r.id),
                own: r.own(),
                here: is_here(r),
            });
        }
        engines.sort_by(|a, b| name_order(&a.name, &b.name).then_with(|| a.id.cmp(&b.id)));
        let gap = self.gap.as_ref().filter(|g| {
            let said = now.saturating_mul(1000).saturating_sub(g.at);
            g.from > 0 && said < GAP_SAID_MS
        });
        let trouble = self.history.trouble().map(str::to_string);
        let trouble = trouble.or_else(|| self.chosen_file.trouble());
        Shown {
            title,
            summary: words::summary(engines.len(), off, ill),
            problem: off + ill > 0,
            engines,
            view,
            gap: gap.map(|g| words::gap(&self.clock, g.from / 1000, g.at / 1000, now, &g.text)),
            trouble: trouble.map(|why| words::not_kept(&why)),
        }
    }

    /// Another engine in the list that answers where the one chosen, called `name`, was, in
    /// words and offered: one that says another device ID, or none and another name.
    fn in_its_place(&self, chosen: &Chosen, name: &str) -> Option<View> {
        let there = |r: &&Row| {
            r.up() && !self.is(chosen, r) && r.rows.iter().any(|w| w.up && w.id == chosen.row)
        };
        let other = self.rows.values().find(there)?;
        Some(View::Say {
            heading: words::other_here(&chosen.row),
            lines: vec![words::other_who(&other.name, Some(&isolated(name)))],
            offer: Some((other.id.clone(), words::use_it(&other.name))),
        })
    }

    /// `page`: the address of its page, and whether it has answered.
    fn view(
        &self,
        row: Option<&Row>,
        page: Option<(String, bool)>,
        network: bool,
        now: u64,
    ) -> View {
        let say = |heading: String, lines: Vec<String>, offer| View::Say {
            heading,
            lines,
            offer,
        };
        let line = |s: &str| s.to_string();
        let Some(row) = row else {
            if let Some(c) = &self.chosen {
                let name = if c.name.is_empty() { &c.row } else { &c.name };
                if let Some(offer) = self.in_its_place(c, name) {
                    return offer;
                }
                let heading = format!("{} {}", isolated(name), words::NOT_YET);
                return say(heading, vec![line(words::TRIED_AGAIN)], None);
            }
            let mut up = self.rows.values().filter(|r| r.up());
            return match (up.next(), up.next()) {
                (None, _) if !network => say(line(words::NO_NETWORK), vec![], None),
                (None, _) if self.rows.is_empty() => nothing().view,
                (Some(one), None) => {
                    let button = words::use_it(&one.name);
                    say(line(words::CHOOSE), vec![], Some((one.id.clone(), button)))
                }
                _ => say(line(words::CHOOSE), vec![], None),
            };
        };
        let name = match (&row.name, &self.chosen) {
            (n, Some(c)) if n.is_empty() && !c.name.is_empty() => &c.name,
            (n, _) if n.is_empty() => &row.rows[0].id,
            (n, _) => n,
        };
        let name = isolated(name);
        if let Some(w) = row.rows.first().filter(|w| w.up) {
            return match page {
                Some((url, true)) => View::Page {
                    engine: row.id.clone(),
                    url,
                    visit: w.conn,
                },
                Some((_, false)) => say(
                    format!("The page of {name} does not answer yet"),
                    words::PAGE_LINES.map(line).to_vec(),
                    None,
                ),
                None => say(
                    format!("{name} has no page"),
                    words::NO_PAGE_LINES.map(line).to_vec(),
                    None,
                ),
            };
        }
        if let Some(offer) = self.chosen.as_ref().and_then(|c| {
            let name = if c.name.is_empty() {
                &row.name
            } else {
                &c.name
            };
            self.in_its_place(c, name)
        }) {
            return offer;
        }
        if let Some((w, other)) = row.other() {
            let id = known_by(other.aid, &w.id, &other.name);
            return say(
                words::other_here(&w.id),
                vec![words::other_who(
                    &other.name,
                    (!other.first).then_some(&name),
                )],
                Some((id, words::use_it(&other.name))),
            );
        }
        let (heading, mut lines) = match row.lost_at {
            Some(at) => (
                format!("{name} does not answer"),
                vec![
                    format!("Since {}.", words::time(&self.clock, at, now)),
                    line(words::SOUND_UNKNOWN),
                ],
            ),
            None => (format!("{name} {}", words::NOT_YET), Vec::new()),
        };
        lines.push(line(if network {
            words::TRIED_AGAIN
        } else {
            words::NO_NETWORK
        }));
        say(heading, lines, None)
    }
}

fn gap_event(gap: awake::Gap, why: &str) -> Event {
    Event {
        at: gap.to,
        from: gap.from,
        kind: EventKind::Gap,
        engine: String::new(),
        name: String::new(),
        text: why.to_string(),
    }
}

#[cfg(test)]
mod tests;
