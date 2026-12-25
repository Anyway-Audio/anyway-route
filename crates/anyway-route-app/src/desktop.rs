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
//! **What an engine is known by.** Its device ID, which it says of itself and which proves
//! nothing: cards cloned from one image say one ID. An engine that says none is known by its
//! address and its name together. What is one engine, then:
//!
//! - On one connection it is the same one, whatever it calls itself meanwhile.
//! - At the address it was at, with the ID it said (or none, and the name it had), it is the
//!   same one.
//! - An engine draws a number at each start and says it on every connection (GetInstance). **One
//!   ID and one such number is one engine**: at two addresses at once, or at another than before.
//! - **Two that answer at once with one ID, and not one number, are two**, whatever their names:
//!   both are listed, each says of the other that it states its ID, and that is told as an
//!   alert. So are two of an older version, which say no number, unless they are at this
//!   computer's own addresses with one port.
//! - One that comes up at a new address with the ID and the name of one that is silent, and
//!   another number, is listed as that one: started again, or a clone, nobody can tell.
//!
//! **The window follows an engine only by that number.** Otherwise it stays with the address it is
//! on, and any other that may be the engine there (started again elsewhere, a clone, another at
//! its address) is offered, never opened by itself.
//!
//! None of this is security: a device can say another's ID and number.
//!
//! **Nothing leaves the list by itself.** An engine that does not answer stays, and the summary
//! says so, until a person forgets it ([`App::forget`], [`App::forget_lost`]). Past
//! [`LISTED_MOST`] the one lost longest that the person did not add goes, and the history says so.

mod disk;
mod find;
#[cfg(feature = "sample")]
mod sample;

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyway_route_core::view::{isolated, name_order};
use serde::{Deserialize, Serialize};

use crate::awake::{self, Looks, Told};
use crate::control::{self, key, Control, Settings, Watched, DEFAULT_PORT};
use crate::history::{Event, EventKind, Held};
use crate::known::Known;
use crate::watch::{Failed, Seen, Watch};
use crate::words::{self, LocalClock};
use disk::Disk;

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
    /// Who answered at the address a person typed, in a sentence, for two minutes.
    pub answered: Option<String>,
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
    /// It answers now, whatever may need attention on it: false for those [`App::forget_lost`]
    /// lets go of.
    pub answers: bool,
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
    /// the engine chosen, and its page is there over HTTP on that connection: the window never
    /// has an error page to show.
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
/// The most engines listed, those that do not answer any more among them.
pub const LISTED_MOST: usize = 512;
/// The most that do not answer kept of one address, but for the person's own: a device that says
/// another ID at each connection fills no list.
const LOST_AT_ONE: usize = 3;
/// How long it is said who answered at the address typed.
const ANSWERED_SAID_S: u64 = 120;
/// A gap is said for this long.
const GAP_SAID_MS: u64 = 86_400_000;
/// The notifications held for a shell that does not fetch them.
const NOTICES_MOST: usize = 32;
/// The file that says which engine the window goes to.
const CHOSEN: &str = "chosen-engine.json";

/// How long [`App::stop`] waits at most.
pub const STOP_WAIT: Duration = Duration::from_secs(2);

thread_local! {
    /// Whether this is an app's own thread.
    static HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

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

/// What an engine's page address says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Page {
    /// Nothing yet, or a fault of its own.
    Silent,
    /// A page.
    There,
    /// That it has none, or none for us (HTTP 4xx): an engine started with `--no-page`, say.
    None,
}

/// What `url` ([`page_url`]'s) answers over HTTP.
async fn ask_page(url: &str) -> Page {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let Some(host) = url
        .strip_prefix("http://")
        .and_then(|r| r.strip_suffix('/'))
    else {
        return Page::Silent;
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
        Ok(Ok(said)) if said.starts_with(b"HTTP/1.") => match said[9] {
            b'2' | b'3' => Page::There,
            b'4' => Page::None,
            _ => Page::Silent,
        },
        _ => Page::Silent,
    }
}

/// The page asked for ([`ask_page`]) of one connection to one engine.
struct Asked {
    /// The row in [`Control`], its connection, and the address.
    of: (String, u64, String),
    answered: Arc<Mutex<Page>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Asked {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Which engine the window goes to: which, and where.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Chosen {
    /// What it says it is ([`known_by`]); None: an address typed, nobody answered yet.
    #[serde(default)]
    id: Option<String>,
    /// Its row in [`Control`]: the address.
    row: String,
    /// Where it is ([`Row::places`]).
    place: String,
    #[serde(default)]
    name: String,
}

/// What a press asks for, carried out on the app's own thread.
enum Act {
    Choose(String),
    Address(String),
    Forget(String),
    ForgetLost,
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
    /// Hung up as the app's thread ends.
    ended: Option<Mutex<Receiver<()>>>,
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
        make(&dir)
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
        let disk::Found { disk, gap, chosen } = Disk::open(&dir, awake::wall_ms());
        let known = Known::load(dir.join(crate::known::FILE));
        let known = if disk.second {
            known.only_read()
        } else {
            known
        };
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
        let held = disk.held();
        let files = [crate::history::OLD, crate::history::FILE];
        let files = files.map(|f| dir.join(f)).to_vec();
        let mut inside = Inside::new(
            control,
            disk,
            gap,
            chosen,
            options.clock,
            shared.clone(),
            runtime.handle().clone(),
        );
        if let Some(id) = typed {
            inside.act(Act::Address(id));
        }
        // What is shown first is there before this returns.
        inside.look();
        let (alive, ended) = channel::<()>();
        std::thread::Builder::new()
            .name("anyway-watch".into())
            .spawn(move || {
                let _alive = alive;
                HERE.set(true);
                inside.run(&*changed, runtime);
            })
            .map_err(|e| format!("The app cannot start: {e}"))?;
        Ok(App {
            #[cfg(feature = "sample")]
            sample: None,
            shared,
            held,
            files,
            ended: Some(Mutex::new(ended)),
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
            ended: None,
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

    /// Lets go of every engine that does not answer now, as [`App::forget`] does of one: ask
    /// first, with their number.
    pub fn forget_lost(&self) {
        self.shared.poke(Some(Act::ForgetLost));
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
    /// Waits for that, for [`STOP_WAIT`] at most: a disk that hangs keeps no app from ending.
    pub fn stop(self) {}
}

impl Drop for App {
    fn drop(&mut self) {
        lock(&self.shared.post).stop = true;
        self.shared.wake.notify_one();
        // The last hold may be let go inside `changed`, on that very thread.
        if let Some(ended) = self.ended.take().filter(|_| !HERE.get()) {
            let _ = lock(&ended).recv_timeout(STOP_WAIT);
        }
    }
}

/// Makes the app's folder, for the user alone; one that is there stays as it is.
fn make(dir: &std::path::Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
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
        answered: None,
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

/// What a device says it is: its ID, or, saying none, its name at `place`.
fn known_by(aid: Option<[u8; 16]>, place: &str, name: &str) -> String {
    match aid {
        Some(aid) => crate::known::Who::hex(&aid),
        None => format!("at {place} {name}"),
    }
}

/// Where a device is, as far as two of them are told apart by it: its address, but one place
/// for every address of this computer's own with one port.
fn place(w: &Watched, nics: &[find::Nic]) -> String {
    match w.at.or_else(|| anyway_route_core::reach::literal(&w.id)) {
        Some(at) if find::is_here(nics, at.ip()) => format!("here:{}", at.port()),
        _ => w.id.clone(),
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

/// One engine as it stands.
#[derive(Clone, Debug)]
struct Row {
    /// [`Engine::id`]: [`known_by`], and for a second one that says the same, where it is. Its
    /// own for as long as it is listed.
    id: String,
    aid: Option<[u8; 16]>,
    /// The number it drew at its start ([`Watched::instance`]), as it said last.
    instance: Option<[u8; 16]>,
    name: String,
    /// Where it is or was ([`place`]), the last one first.
    places: Vec<String>,
    /// Its rows in [`Control`] as they are now, or as they were last: those that answer first.
    rows: Vec<Watched>,
    /// Others have answered at once with its ID: none that is silent is taken for it any more.
    twice: bool,
    /// Who does now: their names and addresses.
    twins: Vec<String>,
    /// Since when it does not answer, in seconds since 1970; None when it does, or never did
    /// since the app started.
    lost_at: Option<u64>,
    /// When it was seen last, by the steady clock.
    seen: u64,
}

impl Row {
    fn up(&self) -> bool {
        self.rows.first().is_some_and(|r| r.up)
    }

    /// What has failed on it; that another states its ID is one of it.
    fn failed(&self) -> Vec<Failed> {
        let twin = (!self.twins.is_empty()).then(|| Failed {
            number: 0,
            subject: "device ID".to_string(),
            text: words::same_id(&self.twins),
            acknowledged: false,
        });
        let own = self.rows.first().map(|w| w.failed.clone());
        twin.into_iter().chain(own.unwrap_or_default()).collect()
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
        let failed = self.failed();
        let alerts: Vec<&Failed> = failed.iter().chain(&r.warned).collect();
        let shown = |a: &Failed| words::clean(&a.text, words::TEXT_MOST);
        match alerts.as_slice() {
            _ if !r.attention && self.twins.is_empty() => (words::OK.to_string(), true),
            [] => ("needs attention".to_string(), false),
            [one] => (shown(one), false),
            [one, more @ ..] => (format!("{} and {} more", shown(one), more.len()), false),
        }
    }
}

/// The app's thread.
struct Inside {
    control: Control,
    disk: Disk,
    clock: LocalClock,
    shared: Arc<Shared>,
    watch: Watch,
    looks: Looks,
    marked: u64,
    /// The engines seen since the start, by [`Row::id`].
    rows: BTreeMap<String, Row>,
    /// The number the engine chosen drew at its start, while the window was on it. In memory only.
    chosen_instance: Option<[u8; 16]>,
    /// What the person added and is no engine, by its row in [`Control`]: its name.
    no_engines: BTreeMap<String, String>,
    /// Who answered at the address typed last, and until when it is said (seconds since 1970).
    answered: Option<(String, u64)>,
    /// What [`Inside::gather`] let go of, for the history.
    dropped: Vec<Event>,
    chosen: Option<Chosen>,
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
        control: Control,
        disk: Disk,
        gap: Option<awake::Gap>,
        chosen: Option<Vec<u8>>,
        clock: LocalClock,
        shared: Arc<Shared>,
        runtime: tokio::runtime::Handle,
    ) -> Inside {
        let (steady, wall) = (awake::steady_ms(), awake::wall_ms());
        let gap = gap.map(|g| gap_event(g, words::GAP_CLOSED));
        // One of before the app was closed is said on, for its day.
        let before = || {
            let held = disk.held().newest(usize::MAX).into_iter();
            held.into_iter().find(|e| e.kind == EventKind::Gap)
        };
        let last = gap.clone().or_else(before);
        disk.events(gap.into_iter().collect());
        disk.mark(wall);
        let chosen = chosen.and_then(|b| serde_json::from_slice(&b).ok());
        Inside {
            control,
            disk,
            clock,
            shared,
            watch: Watch::new(steady),
            looks: Looks::default(),
            marked: steady,
            rows: BTreeMap::new(),
            chosen_instance: None,
            no_engines: BTreeMap::new(),
            answered: None,
            dropped: Vec::new(),
            chosen,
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
        self.disk.mark(awake::wall_ms());
        self.disk.end();
        self.control.shutdown();
        runtime.shutdown_background();
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Address(id) => {
                let id = self.control.add(&id);
                self.typed.insert(id.clone());
                self.answered = None;
                self.choose(Chosen {
                    id: None,
                    name: String::new(),
                    place: id.clone(),
                    row: id,
                });
            }
            Act::Choose(id) => self.choose_id(&id),
            Act::Forget(id) => {
                self.forget(&id);
            }
            Act::ForgetLost => {
                let lost = self.rows.values().filter(|r| !r.up());
                let lost: Vec<String> = lost.map(|r| r.id.clone()).collect();
                for id in lost {
                    self.forget(&id);
                }
            }
        }
    }

    fn forget(&mut self, id: &str) {
        let Some(row) = self.rows.remove(id) else {
            return;
        };
        for r in &row.rows {
            if let Some(saved) = self.control.saved_as(&r.id) {
                let _ = self.control.forget(&saved);
            }
        }
        if self.chosen.as_ref().is_some_and(|c| is(c, &row)) {
            self.chosen = None;
            self.keep_chosen();
        }
    }

    fn choose_id(&mut self, id: &str) {
        // The other device at a saved one's address.
        let other = self.rows.values().find_map(|row| {
            let (r, other) = row.other()?;
            (known_by(other.aid, &r.id, &other.name) == id).then(|| r.id.clone())
        });
        if let Some(row) = other {
            let taken = self.control.shown_now(&row);
            if taken.is_some_and(|shown| self.control.use_this(&shown).is_ok()) {
                // Whoever goes on answering there on that connection.
                self.choose(Chosen {
                    id: None,
                    place: row.clone(),
                    row,
                    name: String::new(),
                });
            }
            return;
        }
        let first = self.rows.get(id).and_then(|r| r.rows.first());
        if let Some(first) = first.filter(|w| w.up && !w.own) {
            // Kept from now on. Refused when it is another by this very moment: the next look
            // says so.
            if let Some(shown) = self.control.shown_now(&first.id) {
                let _ = self.control.add_shown(&shown);
            }
        }
        self.choose_row(id);
    }

    /// The window goes to the row `id`, where it answers now.
    fn choose_row(&mut self, id: &str) {
        let Some(row) = self.rows.get(id) else {
            return;
        };
        let (Some(first), Some(place)) = (row.rows.first(), row.places.first()) else {
            return;
        };
        self.choose(Chosen {
            id: Some(known_by(row.aid, place, &row.name)),
            row: first.id.clone(),
            place: place.clone(),
            name: row.name.clone(),
        });
    }

    fn choose(&mut self, chosen: Chosen) {
        if self.chosen.as_ref().map(|c| &c.id) != Some(&chosen.id) {
            self.chosen_instance = None;
        }
        if self.chosen.as_ref() != Some(&chosen) {
            self.chosen = Some(chosen);
            self.keep_chosen();
        }
    }

    fn keep_chosen(&self) {
        let text = serde_json::to_string(&self.chosen).unwrap_or_default();
        self.disk.chosen(text);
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
        self.meant();
        self.gather(self.control.engines(), steady, wall, &nics);
        events.append(&mut self.dropped);
        let seen: Vec<Seen> = self
            .rows
            .values()
            .map(|r| Seen {
                id: r.id.clone(),
                name: words::name(&r.name),
                up: r.up(),
                failed: r.failed(),
            })
            .collect();
        let (told, notices) = self.watch.look(steady, wall, network, &seen);
        events.extend(told);
        if let Some(gap) = events.iter().rev().find(|e| e.kind == EventKind::Gap) {
            self.gap = Some(gap.clone());
        }
        if steady.saturating_sub(self.marked) >= awake::MARK_MS {
            self.marked = steady;
            self.disk.mark(wall);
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
        self.disk.events(events);
        any
    }

    /// Whoever answers first at an address typed since the start is the one meant.
    fn meant(&self) {
        if self.typed.is_empty() {
            return;
        }
        for w in self.control.engines() {
            let first = w.other.as_ref().is_some_and(|o| o.first);
            if first && self.typed.contains(&w.id) {
                if let Some(shown) = self.control.shown_now(&w.id) {
                    let _ = self.control.use_this(&shown);
                }
            }
        }
    }

    /// The engines as [`Control`] has them now, each with the engine it is (see the module), and
    /// those of before that do not answer.
    fn gather(&mut self, all: Vec<Watched>, steady: u64, wall: u64, nics: &[find::Nic]) {
        let (no, now): (Vec<_>, Vec<_>) = all.into_iter().partition(|w| w.engine == Some(false));
        self.no_engines = no.into_iter().map(|w| (w.id, w.name)).collect();
        let before: BTreeSet<String> = self
            .rows
            .values()
            .filter(|r| r.up())
            .map(|r| r.id.clone())
            .collect();
        // What each row held last; what is not there any more stays as it was, silent.
        let mut held: BTreeMap<String, Vec<Watched>> = BTreeMap::new();
        for row in self.rows.values_mut() {
            held.insert(row.id.clone(), std::mem::take(&mut row.rows));
            row.twins.clear();
        }
        let (up, down): (Vec<Watched>, Vec<Watched>) = now.into_iter().partition(|w| w.up);
        // Those that are where they were first, so that no other is taken for them.
        let mut new = Vec::new();
        for w in up {
            match self.same(&held, &w, &place(&w, nics)) {
                Some(id) => self.join(&id, w, nics, steady),
                None => new.push(w),
            }
        }
        for w in new {
            let at = place(&w, nics);
            let of_its_id = || {
                self.rows
                    .values()
                    .filter(|r| w.aid.is_some() && r.aid == w.aid)
            };
            // The very same, by the number it drew; else one that is silent, moved.
            let same = of_its_id().find(|r| w.instance.is_some() && r.instance == w.instance);
            let silent = |r: &&Row| r.rows.is_empty() && !r.twice && r.name == w.name;
            let moved = same.or_else(|| of_its_id().find(silent));
            match moved.map(|r| r.id.clone()) {
                Some(id) => self.join(&id, w, nics, steady),
                None => self.add_row(w, at, steady),
            }
        }
        self.part(steady, nics);
        for w in down {
            let at = place(&w, nics);
            let theirs = |r: &&Row| {
                r.places.contains(&at) && (w.aid.is_none() || r.aid.is_none() || r.aid == w.aid)
            };
            // The last that was there; one the person added is listed before it ever answered.
            let row = self
                .rows
                .values()
                .filter(theirs)
                .max_by_key(|r| (r.up(), r.seen));
            match row.map(|r| r.id.clone()) {
                Some(id) => self.rows.entry(id).and_modify(|r| r.rows.push(w)),
                None if w.own => {
                    self.add_row(w, at, steady);
                    continue;
                }
                None => continue,
            };
        }
        for row in self.rows.values_mut() {
            if row.rows.is_empty() {
                let mut last = held.remove(&row.id).unwrap_or_default();
                for w in &mut last {
                    (w.up, w.conn, w.own, w.other) = (false, 0, false, None);
                }
                row.rows = last;
            }
            match (before.contains(&row.id), row.up()) {
                (_, true) => row.lost_at = None,
                (true, false) => row.lost_at = Some(wall / 1000),
                (false, false) => {}
            }
        }
        self.twins();
        self.drop_past_the_most(wall);
        self.follow(wall / 1000, nics);
    }

    /// The row `w`, which answers at `at`, was before, by its connection or its place.
    fn same(
        &self,
        held: &BTreeMap<String, Vec<Watched>>,
        w: &Watched,
        at: &String,
    ) -> Option<String> {
        let on = |(_, rows): &(&String, &Vec<Watched>)| {
            rows.iter()
                .any(|b| b.up && b.id == w.id && b.conn == w.conn)
        };
        if let Some((id, _)) = held.iter().find(on) {
            return Some(id.clone());
        }
        let there = |r: &&Row| {
            let named = w.aid.is_some() || r.name == w.name;
            r.aid == w.aid && named && r.places.contains(at)
        };
        self.rows.values().find(there).map(|r| r.id.clone())
    }

    fn join(&mut self, id: &str, w: Watched, nics: &[find::Nic], steady: u64) {
        let Some(row) = self.rows.get_mut(id) else {
            return;
        };
        let at = place(&w, nics);
        if row.rows.is_empty() {
            row.places.retain(|p| *p != at);
            row.places.insert(0, at);
        } else if !row.places.contains(&at) {
            row.places.push(at);
        }
        (row.name, row.seen, row.instance) = (w.name.clone(), steady, w.instance);
        row.rows.push(w);
    }

    /// A row of its own for `w` at `at`.
    fn add_row(&mut self, w: Watched, at: String, steady: u64) {
        // One typed that had said nothing is this one, now that it says something.
        let blank = |r: &Row| r.aid.is_none() && r.lost_at.is_none() && r.name.is_empty();
        self.rows
            .retain(|_, r| !(w.up && blank(r) && r.rows.is_empty() && r.places.contains(&at)));
        let mut id = known_by(w.aid, &at, &w.name);
        if self.rows.contains_key(&id) {
            id = format!("{id} at {at}");
        }
        while self.rows.contains_key(&id) {
            id.push('+');
        }
        let twice = w.aid.is_some() && self.rows.values().any(|r| r.aid == w.aid && r.twice);
        let row = Row {
            id: id.clone(),
            aid: w.aid,
            instance: w.instance,
            name: w.name.clone(),
            places: vec![at],
            rows: vec![w],
            twice,
            twins: Vec::new(),
            lost_at: None,
            seen: steady,
        };
        self.rows.insert(id, row);
    }

    /// Two that answer in one row from two places are two, unless they say one number: the
    /// window's, or else the one connected first, stays the engine it was.
    fn part(&mut self, steady: u64, nics: &[find::Nic]) {
        let chosen = self.chosen.as_ref().map(|c| c.row.clone());
        let mut out = Vec::new();
        for row in self.rows.values_mut().filter(|r| r.rows.len() > 1) {
            row.rows
                .sort_by_key(|w| (chosen.as_ref() != Some(&w.id), w.conn));
            let stays = row.rows[0].clone();
            let at = place(&stays, nics);
            let (kept, parted): (Vec<_>, Vec<_>) =
                std::mem::take(&mut row.rows).into_iter().partition(|w| {
                    let one = w.instance.is_some() && w.instance == stays.instance;
                    one || place(w, nics) == at
                });
            row.rows = kept;
            (row.name, row.instance) = (stays.name, stays.instance);
            row.places.retain(|p| *p != at);
            row.places.insert(0, at);
            if !parted.is_empty() {
                row.twice = true;
                row.places
                    .retain(|p| !parted.iter().any(|w| place(w, nics) == *p));
            }
            out.extend(parted);
        }
        for w in out {
            let at = place(&w, nics);
            self.add_row(w, at, steady);
        }
    }

    /// Says of each engine that answers who else does with its ID.
    fn twins(&mut self) {
        let mut by_aid: BTreeMap<[u8; 16], Vec<(String, String)>> = BTreeMap::new();
        for r in self.rows.values().filter(|r| r.up()) {
            if let Some(aid) = r.aid {
                let said = words::name_at(&r.name, &r.rows[0].id);
                by_aid.entry(aid).or_default().push((r.id.clone(), said));
            }
        }
        for all in by_aid.values().filter(|all| all.len() > 1) {
            for (id, _) in all {
                let Some(row) = self.rows.get_mut(id) else {
                    continue;
                };
                row.twice = true;
                let others = all.iter().filter(|(other, _)| other != id);
                row.twins = others.map(|(_, said)| said.clone()).collect();
            }
        }
    }

    /// Keeps the list within [`LISTED_MOST`] and [`LOST_AT_ONE`].
    fn drop_past_the_most(&mut self, wall: u64) {
        let may = |r: &&Row| {
            let chosen = self.chosen.as_ref().is_some_and(|c| is(c, r));
            !r.up() && !r.own() && !chosen
        };
        let mut lost: Vec<&Row> = self.rows.values().filter(may).collect();
        lost.sort_by_key(|r| std::cmp::Reverse(r.seen));
        let mut at_one: BTreeMap<&str, usize> = BTreeMap::new();
        let mut over = self.rows.len().saturating_sub(LISTED_MOST);
        let mut gone: Vec<(String, String)> = Vec::new();
        for r in &lost {
            let n = at_one.entry(r.places[0].as_str()).or_default();
            *n += 1;
            if *n > LOST_AT_ONE {
                gone.push((r.id.clone(), r.name.clone()));
                over = over.saturating_sub(1);
            }
        }
        for r in lost.iter().rev() {
            if over > 0 && !gone.iter().any(|(id, _)| *id == r.id) {
                gone.push((r.id.clone(), r.name.clone()));
                over -= 1;
            }
        }
        for (id, name) in gone {
            self.rows.remove(&id);
            self.dropped.push(Event {
                at: wall,
                from: 0,
                kind: EventKind::Dropped,
                engine: id,
                name: words::name(&name),
                text: String::new(),
            });
        }
    }

    /// The engine chosen, as it calls itself now and where it is; and who answered at an address
    /// typed.
    fn follow(&mut self, now: u64, nics: &[find::Nic]) {
        let Some(chosen) = &self.chosen else { return };
        let up = || self.rows.values().filter(|r| r.up());
        let there = |w: &&Watched| w.up && w.id == chosen.row;
        // On the connection the window is on it is the same one, whatever it says; else it has
        // to be the one chosen, at the place it was chosen at.
        let stayed = up().find_map(|r| {
            let w = r.rows.iter().find(there)?;
            let on = self.page.as_ref() == Some(&(w.id.clone(), w.conn));
            (chosen.id.is_none() || on || is(chosen, r)).then_some((r, w))
        });
        // Or it says the number it said there, somewhere else.
        let number = |w: &&Watched| w.up && w.instance == self.chosen_instance;
        let went = || {
            let (r, w) = up().find_map(|r| Some((r, r.rows.iter().find(number)?)))?;
            let same = r
                .aid
                .is_some_and(|a| chosen.id == Some(crate::known::Who::hex(&a)));
            (self.chosen_instance.is_some() && same).then_some((r, w))
        };
        let Some((row, w)) = stayed.or_else(went) else {
            return;
        };
        let place = place(w, nics);
        let now_chosen = Chosen {
            id: Some(known_by(row.aid, &place, &row.name)),
            row: w.id.clone(),
            place,
            name: row.name.clone(),
        };
        self.chosen_instance = w.instance;
        if self.typed.remove(&w.id) {
            let said = words::answered(&row.name, &w.id);
            self.answered = Some((said, now + ANSWERED_SAID_S));
        }
        self.choose(now_chosen);
    }

    /// What the page at `url` of the engine `w` has answered on the connection up now. Asked for
    /// anew on each connection, until it is there.
    fn page_answers(&mut self, w: &Watched, url: &str) -> Page {
        let of = (w.id.clone(), w.conn, url.to_string());
        if self.asked.as_ref().is_none_or(|a| a.of != of) {
            let answered = Arc::new(Mutex::new(Page::Silent));
            let (url, says, shared) = (url.to_string(), answered.clone(), self.shared.clone());
            let task = self.runtime.spawn(async move {
                loop {
                    let now = ask_page(&url).await;
                    if std::mem::replace(&mut *lock(&says), now) != now {
                        shared.poke(None);
                    }
                    if now == Page::There {
                        return;
                    }
                    tokio::time::sleep(PAGE_EVERY).await;
                }
            });
            self.asked = Some(Asked { of, answered, task });
        }
        let asked = self.asked.as_ref();
        asked.map_or(Page::Silent, |a| *lock(&a.answered))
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
            let own = self.rows.values().find(here).map(|r| r.id.clone());
            if let Some(own) = own {
                self.choose_row(&own);
                self.follow(now, nics);
            }
        }
        let chosen = self.chosen.clone();
        let row = chosen.as_ref().and_then(|c| {
            let theirs = self.rows.values().find(|r| is(c, r));
            theirs.cloned()
        });
        let row = row.as_ref();
        let name = |r: &Row| match r.name.is_empty() {
            true => r.rows.first().map(|w| w.id.clone()).unwrap_or_default(),
            false => words::name(&r.name),
        };
        // The connection the window is on: at the address chosen, never another of its own.
        let on = chosen.as_ref().zip(row).and_then(|(c, r)| {
            let at = |w: &&Watched| w.up && (w.id == c.row || place(w, nics) == c.place);
            r.rows.iter().find(at)
        });
        let url = on.and_then(|w| Some((w, page_url(w.at?, &w.page)?)));
        let says = url.as_ref().map(|(w, u)| self.page_answers(w, u));
        let page = url.zip(says).filter(|(_, says)| *says != Page::None);
        let page = page.map(|((_, u), says)| (u, says == Page::There));
        let view = self.view(row, on, page, network, now);
        self.page = on.map(|w| (w.id.clone(), w.conn));
        let title = match (row, &self.chosen) {
            (Some(r), _) => name(r),
            (None, Some(c)) if !c.name.is_empty() => words::name(&c.name),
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
                answers: r.up(),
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
        let answered = self.answered.as_ref().filter(|(_, until)| now < *until);
        let answered = answered.map(|(said, _)| said.clone());
        Shown {
            title,
            summary: words::summary(engines.len(), off, ill),
            problem: off + ill > 0,
            engines,
            view,
            gap: gap.map(|g| words::gap(&self.clock, g.from / 1000, g.at / 1000, now, &g.text)),
            answered,
            trouble: self.disk.trouble(),
        }
    }

    /// What answers in place of the engine chosen, called `name`, in words and offered: another at
    /// its address, itself at another, or one that says its ID.
    fn instead(&self, chosen: &Chosen, row: Option<&Row>, name: &str) -> Option<View> {
        let say = |heading, lines, r: &Row| {
            let offer = Some((r.id.clone(), words::use_it(&r.name)));
            Some(View::Say {
                heading,
                lines,
                offer,
            })
        };
        let up = || self.rows.values().filter(|r| r.up());
        let there = |r: &&Row| !is(chosen, r) && r.rows.iter().any(|w| w.up && w.id == chosen.row);
        if let Some(r) = up().find(there) {
            let who = words::other_who(&r.name, Some(&isolated(name)));
            return say(words::other_here(&chosen.row), vec![who], r);
        }
        if let Some(r) = row.filter(|r| r.up()) {
            let now = words::now_at(name, &r.rows[0].id);
            return say(now, vec![words::was_at(&chosen.row)], r);
        }
        let hex = |r: &&Row| {
            r.aid
                .is_some_and(|a| chosen.id == Some(crate::known::Who::hex(&a)))
        };
        let r = up().find(hex)?;
        let who = words::same_id(&[words::name_at(&r.name, &r.rows[0].id)]);
        say(words::lost(name), vec![who], r)
    }

    /// `on`: the connection the window is on; `page`: the address of its page, and whether it has
    /// answered.
    fn view(
        &self,
        row: Option<&Row>,
        on: Option<&Watched>,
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
        let Some(chosen) = &self.chosen else {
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
        let known = row.map(|r| &r.name).filter(|n| !n.is_empty());
        let name = known.unwrap_or(&chosen.name);
        let name = if name.is_empty() { &chosen.row } else { name };
        let shown = isolated(&words::name(name));
        if let (Some(row), Some(w)) = (row, on) {
            return match page {
                Some((url, true)) => View::Page {
                    engine: row.id.clone(),
                    url,
                    visit: w.conn,
                },
                Some((_, false)) => say(
                    format!("The page of {shown} does not answer yet"),
                    words::PAGE_LINES.map(line).to_vec(),
                    None,
                ),
                None => say(
                    format!("{shown} has no page"),
                    words::NO_PAGE_LINES.map(line).to_vec(),
                    None,
                ),
            };
        }
        if let Some(offer) = self.instead(chosen, row, name) {
            return offer;
        }
        if let Some(what) = self.no_engines.get(&chosen.row) {
            return say(words::no_engine(what, &chosen.row), Vec::new(), None);
        }
        if let Some((w, other)) = row.and_then(Row::other) {
            let id = known_by(other.aid, &w.id, &other.name);
            let offer = Some((id, words::use_it(&other.name)));
            // Where none was before, there is no other: it is only said who it is.
            return match other.first {
                true => say(words::answers_here(&other.name, &w.id), Vec::new(), offer),
                false => {
                    let who = words::other_who(&other.name, Some(&shown));
                    say(words::other_here(&w.id), vec![who], offer)
                }
            };
        }
        let (heading, mut lines) = match row.and_then(|r| r.lost_at) {
            Some(at) => (
                words::lost(name),
                vec![
                    format!("Since {}.", words::time(&self.clock, at, now)),
                    line(words::SOUND_UNKNOWN),
                ],
            ),
            None => (format!("{shown} {}", words::NOT_YET), Vec::new()),
        };
        lines.push(line(if network {
            words::TRIED_AGAIN
        } else {
            words::NO_NETWORK
        }));
        say(heading, lines, None)
    }
}

/// Whether `row` is the engine chosen: what it says it is, and one of the places it was at. With
/// one ID in two places, the place decides.
fn is(chosen: &Chosen, row: &Row) -> bool {
    match &chosen.id {
        Some(id) => {
            let says = |p: &String| known_by(row.aid, p, &row.name) == *id;
            row.places.contains(&chosen.place) && says(&chosen.place)
        }
        None => row.rows.iter().any(|r| r.id == chosen.row),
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
