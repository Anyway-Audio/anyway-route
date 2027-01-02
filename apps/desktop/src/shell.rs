// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The window, the menus, the tray and the notifications, drawn with Tauri from what the core says.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::menu::{
    CheckMenuItem, IsMenuItem, Menu, MenuBuilder, MenuItem, PredefinedMenuItem, Submenu,
};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::webview::{DownloadEvent, NewWindowResponse, PermissionResponse, WebviewWindowBuilder};
use tauri::{
    AppHandle, Manager, RunEvent, Url, Webview, WebviewUrl, WebviewWindow, WindowEvent, Wry,
};

use anyway_route_core::view::PRESS_SETTLE_MS;

use crate::core::alerts::{Alerts, Do};
use crate::core::links::{Link, Links};
use crate::core::page_life::{Away, End, Ends};
use crate::core::words::clean;
use crate::core::{Changed, Config, Core, Notice, Shown, View, nothing, words};
use crate::guard::{Ask, Go, Guard, Held, Saves};
use crate::menus::{self, Act, Item, Os, System};
use crate::options::Options;
use crate::place::{self, Place};
use crate::system::{self, Told};
use crate::{TRIAL, asks, note, notify, tray_there};

/// Starts the core.
pub type Start = fn(Config, Changed) -> Result<Box<dyn Core>, String>;

const WINDOW: &str = "main";

/// How long until the core is started again when it could not: first, and at most. A disk that hangs
/// holds a thread each time.
const START_AGAIN: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(60)];

/// How long the window may be on its way: then it is sent once more, and then what holds it is given
/// up. A page that will not go (a load of its own started again and again) is closed with its
/// window; of a page that does not come the app says so.
const WAY: [Duration; 2] = [Duration::from_millis(1500), Duration::from_millis(3500)];

/// A page in an endless loop is a picture too: how often it is asked for a sign of life, and how
/// many times in a row it gives none. Counted, not timed: a computer that slept is no reason.
const ALIVE_EVERY: Duration = Duration::from_secs(4);
const ALIVE_MISSED: u32 = 3;
/// A window out of sight is asked only every so many times: one that hangs takes a whole processor
/// there too, but nobody waits for it.
const ALIVE_UNSEEN: u32 = 3;
/// The same of a page that has given none since it was loaded, which may have much to do first.
const ALIVE_FIRST: u32 = 15;

/// How often the memory of an engine's page is looked at; and on Linux, each time of how many its
/// processes are looked up.
const WEIGH_EVERY: Duration = Duration::from_secs(1);
#[cfg(target_os = "linux")]
const WEIGH_ANEW: u32 = 5;

/// How long after a page is asked for its process gets its lower priority.
const GENTLE_AFTER: Duration = Duration::from_secs(1);

/// How long the core may take to show the engine chosen.
const CHOSEN: Duration = Duration::from_millis(500);

/// Where Tauri serves the app's own files.
const OWN: &str = if cfg!(windows) {
    "http://tauri.localhost/index.html"
} else {
    "tauri://localhost/index.html"
};

struct Shell {
    /// None until it has started, and once the app ends: its folder is written and its connections
    /// closed by then.
    core: Mutex<Option<Arc<dyn Core>>>,
    /// Shown while there is none.
    before: Mutex<Shown>,
    /// What was asked for meanwhile, the last of it.
    asked_before: Mutex<Option<Ask>>,
    guard: Mutex<Guard>,
    /// How often a page may have the save dialog up, and the download that waits for it.
    saves: Mutex<Saves>,
    saving: Mutex<Option<Saving>>,
    /// What is drawn now.
    drawn: Mutex<Option<Shown>>,
    /// Why the window is on the app's own page although the core has an engine's to show; also
    /// "opening" when it is not.
    stay: Mutex<Away>,
    /// The web engine keeps to its rules (src/system).
    ruled: AtomicBool,
    /// It did not take them.
    unruled: AtomicBool,
    /// The web view is out of sight and reach: what is in it is not what the title says.
    covered: AtomicBool,
    /// The times the web view's process ended, or the app ended one that hangs.
    ends: Mutex<Ends>,
    /// Not even the app's own page stays.
    ended: AtomicBool,
    /// The page has given a sign of life since it was loaded.
    lived: AtomicBool,
    /// It has not, for longer than one that has may take.
    busy: AtomicBool,
    /// The signs of life asked for since the page last gave one.
    missed: AtomicU32,
    /// Whether the window was in sight when that was asked last.
    watched_seen: AtomicBool,
    /// Whether notifications reach the person.
    alerts: Mutex<Alerts>,
    /// Links that lead out of an engine's page.
    links: Mutex<Links>,
    /// What the times given to the core count from.
    begun: Instant,
    /// The window's title as it is.
    titled: Mutex<String>,
    /// The engines that do not answer as the app's own page has them, and the number of that list:
    /// each other one has another.
    lost: Mutex<(u64, Vec<String>)>,
    /// The app's own page shows the clocks, not the engines.
    clocks: AtomicBool,
    /// What the core was told of that last.
    /// And by which of the looks at whether they are to be seen ([`Shell::tell_clocks`]).
    clocks_told: Mutex<(u64, bool)>,
    clocks_looks: AtomicU64,
    /// What is wrong with the address typed.
    error: Mutex<String>,
    /// A refresh is on its way to the user interface's thread.
    due: AtomicBool,
    /// Counts the ways from page to page, so that a look at one that is over sees that.
    way: AtomicU64,
    /// The window is being closed to be made again, without the page that would not go.
    renewing: AtomicBool,
    /// The window that was closed to be made again had the keyboard: so has the new one.
    front: AtomicBool,
    /// The window was not in the tray when last looked at.
    in_sight: AtomicBool,
    bar: Menu<Wry>,
    engines: Mutex<Live<Submenu<Wry>>>,
    tray: Mutex<Option<(TrayIcon, Live<Menu<Wry>>)>>,
    place: Mutex<Place>,
    folder: PathBuf,
    /// Closing the window without a tray has been explained.
    explained: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Says a failure that leaves the app running.
fn said<T>(what: &str, r: tauri::Result<T>) -> Option<T> {
    r.map_err(|e| note!("{what}: {e}")).ok()
}

/// Does `f` on the user interface's thread after `wait`, never here and now: what tells of a change
/// is in the midst of something.
fn later(app: &AppHandle, wait: Duration, f: impl FnOnce(&AppHandle) + Send + 'static) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(wait);
        let to = app.clone();
        app.run_on_main_thread(move || f(&to))
    });
}

/// A later start of the app, with its arguments, ended for this one.
fn another(app: &AppHandle, args: Vec<String>) {
    if let Some(shell) = app.try_state::<Shell>() {
        if let Ok(Options {
            engine: Some(e), ..
        }) = Options::read(args.into_iter().skip(1))
        {
            shell.ask(app, Ask::Address(e));
        }
        open(app);
    }
}

pub fn run(options: Options, start: Start) -> Result<(), Box<dyn Error>> {
    let builder = tauri::Builder::default();
    // First, so that a second start ends before it opens anything. macOS: src/one.rs, in setup.
    #[cfg(not(target_os = "macos"))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| {
        another(app, args)
    }));
    // Not Tauri's own menu bar on macOS: `setup` sets the app's.
    let app = builder
        .enable_macos_default_menu(false)
        .setup(move |app| setup(app.handle(), options, start))
        .on_menu_event(|app, event| {
            if let Some(act) = Act::read(&event.id().0) {
                do_act(app, act);
            }
        })
        .build(tauri::generate_context!())?;
    app.run(|app, event| match event {
        RunEvent::WindowEvent { event, .. } => window_event(app, &event),
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => open(app),
        // The last window is closed only to be made again; quitting has a code.
        RunEvent::ExitRequested {
            code: None, api, ..
        } => api.prevent_exit(),
        // While the web view can still be spoken to.
        RunEvent::ExitRequested { .. } => {
            if let Some(w) = app.get_webview_window(WINDOW) {
                said("the page", system::end_page(&w));
            }
        }
        RunEvent::Exit => {
            if let Some(shell) = app.try_state::<Shell>() {
                shell.keep_place(app);
                drop(lock(&shell.core).take());
            }
            #[cfg(target_os = "linux")]
            system::end_all();
        }
        _ => {}
    });
    Ok(())
}

fn setup(app: &AppHandle, options: Options, start: Start) -> Result<(), Box<dyn Error>> {
    // Before there is a window for anybody to close.
    #[cfg(target_os = "linux")]
    system::hear_signals(app);
    let folder = app.path().app_config_dir()?;
    #[cfg(target_os = "macos")]
    {
        let to = app.clone();
        let args: Vec<String> = std::env::args().collect();
        match crate::one::start(&folder, &args, move |args| {
            later(&to, Duration::ZERO, |app| another(app, args));
        }) {
            Ok(crate::one::One::Second) => std::process::exit(0),
            // Held for as long as the app runs.
            Ok(crate::one::One::First(lock)) => std::mem::forget(lock),
            Err(e) => note!("whether the app runs already is not known: {e}"),
        }
    }
    // After the look for another of the app: its dialog may be up.
    Held::sweep(&std::env::temp_dir());
    let (bar, engines) = menu_bar(app)?;
    // macOS has one menu bar for the app, whatever its window is given.
    #[cfg(target_os = "macos")]
    app.set_menu(bar.clone())?;
    let guard = Guard::new(Url::parse(OWN)?);
    let url = guard.own_now();
    let place = Place::load(&folder).fit(&screens(app));
    app.manage(Shell {
        core: Mutex::new(None),
        before: Mutex::new(before(words::STARTING, words::STARTING_WAITS, false)),
        asked_before: Mutex::new(None),
        guard: Mutex::new(guard),
        saves: Mutex::default(),
        saving: Mutex::default(),
        drawn: Mutex::new(None),
        stay: Mutex::new(Away::Opening),
        ruled: AtomicBool::new(false),
        unruled: AtomicBool::new(false),
        covered: AtomicBool::new(false),
        ends: Mutex::default(),
        ended: AtomicBool::new(false),
        lived: AtomicBool::new(false),
        busy: AtomicBool::new(false),
        missed: AtomicU32::new(0),
        watched_seen: AtomicBool::new(true),
        alerts: Mutex::new(Alerts::load(&folder, asks::here(), this_copy())),
        links: Mutex::default(),
        begun: Instant::now(),
        titled: Mutex::default(),
        lost: Mutex::default(),
        clocks: AtomicBool::new(false),
        clocks_told: Mutex::default(),
        clocks_looks: AtomicU64::new(0),
        error: Mutex::new(String::new()),
        due: AtomicBool::new(false),
        way: AtomicU64::new(0),
        renewing: AtomicBool::new(false),
        front: AtomicBool::new(true),
        in_sight: AtomicBool::new(true),
        bar,
        engines: Mutex::new(engines),
        tray: Mutex::new(None),
        place: Mutex::new(place),
        folder,
        explained: AtomicBool::new(false),
    });
    window(app, &url, place, true)?;
    let tray = said("no tray icon", tray(app));
    *lock(&app.state::<Shell>().tray) = tray;
    let watcher = app.clone();
    // The panel is gone, or GNOME's extension was turned off, while the window was hidden.
    tray_there::watch(move || {
        let app = watcher.clone();
        let _ = watcher.run_on_main_thread(move || {
            if let Some(w) = app.get_webview_window(WINDOW)
                && !w.is_visible().unwrap_or(true)
            {
                said("window", w.show());
                said("window", w.minimize());
            }
        });
    });
    watch_page(app, 0);
    weigh_page(app, 0);
    #[cfg(target_os = "macos")]
    system::notices::hear_presses(app);
    asks::look(app);
    start_core(app, start);
    // Not by Config: an address that is none is then said in the window, and the app runs.
    if let Some(engine) = options.engine {
        app.state::<Shell>().ask(app, Ask::Address(engine));
    }
    refresh_soon(app);
    Ok(())
}

/// What the window says while there is no core.
fn before(heading: &str, line: &str, problem: bool) -> Shown {
    Shown {
        summary: heading.into(),
        problem,
        view: View::Say {
            heading: heading.into(),
            lines: vec![line.into()],
            offer: None,
        },
        ..nothing()
    }
}

/// Starts the core on a thread of its own: it waits for a second copy of the app and for the disk.
/// When it cannot, the window says why, and it is tried again.
fn start_core(app: &AppHandle, start: Start) {
    let app = app.clone();
    std::thread::spawn(move || {
        let shell = app.state::<Shell>();
        let mut wait = START_AGAIN[0];
        loop {
            let teller = app.clone();
            let config = Config {
                state_dir: shell.folder.clone(),
                engine: None,
                loopback: true,
            };
            match start(config, Arc::new(move || refresh_soon(&teller))) {
                Ok(core) => {
                    *lock(&shell.core) = Some(core.into());
                    if let Some(ask) = lock(&shell.asked_before).take() {
                        shell.ask(&app, ask);
                    }
                    return refresh_soon(&app);
                }
                Err(why) => {
                    note!("{why}");
                    *lock(&shell.before) = before(&why, words::STARTING_AGAIN, true);
                    refresh_soon(&app);
                }
            }
            std::thread::sleep(wait);
            wait = (wait * 2).min(START_AGAIN[1]);
        }
    });
}

fn screens(app: &AppHandle) -> Vec<place::Screen> {
    let all = app.available_monitors().unwrap_or_default();
    all.iter()
        .map(|m| {
            let at = m.position().to_logical::<f64>(m.scale_factor());
            let size = m.size().to_logical::<f64>(m.scale_factor());
            (at.x, at.y, size.width, size.height)
        })
        .collect()
}

fn window(app: &AppHandle, own: &Url, place: Place, visible: bool) -> tauri::Result<()> {
    let to = format!("index.html#{}", own.fragment().unwrap_or_default());
    let goes = app.clone();
    let saves = app.clone();
    let shell = app.state::<Shell>();
    shell.ruled.store(false, Ordering::SeqCst);
    shell.unruled.store(false, Ordering::SeqCst);
    shell.covered.store(false, Ordering::SeqCst);
    let mut builder = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App(to.into()))
        .title(words::APP)
        .menu(shell.bar.clone())
        .visible(visible)
        .focused(shell.front.load(Ordering::SeqCst))
        .inner_size(place.width, place.height)
        .min_inner_size(place::SMALLEST.0, place::SMALLEST.1)
        .maximized(place.maximized)
        .on_navigation(move |url| went(&goes, url))
        // A page's window.open or target=_blank: never a second window. Whether it was a press on a
        // link is heard in src/system.
        .on_new_window(|_, _| NewWindowResponse::Deny)
        // Only the report's files, through a save dialog (see [`download`]).
        .on_download(move |_, event| download(&saves, event))
        // Microphone, camera, place, clipboard, notifications: none is an engine's page's.
        .on_permission_request(|_, _| PermissionResponse::Deny)
        .on_page_load(|window, load| {
            // The app's own page says itself when it is there (Ask::Ready).
            lock(&window.state::<Shell>().guard).shows(load.url());
        });
    if let Some((x, y)) = place.at {
        builder = builder.position(x, y);
    }
    #[cfg(windows)]
    {
        builder = builder.initialization_script_for_all_frames(system::FIRST);
    }
    let window = builder.build()?;
    system::set_up(&window)?;
    said("zoom", window.set_zoom(place.zoom));
    Ok(())
}

/// A download a page has begun, into a folder of the app's own until the person says where.
struct Saving {
    url: Url,
    held: Held,
    name: String,
    /// Where the dialog opens.
    folder: Option<PathBuf>,
}

/// A page's download. Kept only if the guard says so ([`Guard::may_save`], [`Saves`]). The dialog
/// comes after it, and does not block: one run inside the web engine's callback would let a second
/// download into that callback, which ends the program.
fn download(app: &AppHandle, event: DownloadEvent<'_>) -> bool {
    match event {
        DownloadEvent::Requested { url, destination } => hold(app, &url, destination),
        DownloadEvent::Finished { url, success, .. } => {
            let shell = app.state::<Shell>();
            let saving = lock(&shell.saving).take_if(|s| s.url == url);
            if let Some(saving) = saving {
                offer(app, saving, success);
            }
            true
        }
        _ => false,
    }
}

fn hold(app: &AppHandle, from: &Url, destination: &mut PathBuf) -> bool {
    let shell = app.state::<Shell>();
    let suggested = destination.file_name().and_then(|n| n.to_str());
    let Some(name) = suggested.and_then(|n| lock(&shell.guard).may_save(from, n)) else {
        return false;
    };
    if !lock(&shell.saves).ask(Instant::now()) {
        return false;
    }
    let Some(held) = Held::new(&std::env::temp_dir(), &name) else {
        lock(&shell.saves).answered(Instant::now(), true);
        return false;
    };
    let folder = destination.parent().map(Path::to_path_buf);
    *destination = held.file().to_path_buf();
    *lock(&shell.saving) = Some(Saving {
        url: from.clone(),
        held,
        name,
        folder,
    });
    true
}

/// More than any report is (64 engines of 256 KiB).
const MOST_SAVED: u64 = 64 << 20;

/// Asks where `saving` is to go, if it has all come, and puts it there.
fn offer(app: &AppHandle, saving: Saving, success: bool) {
    // Still the page that began it, and of a report's size.
    let shell = app.state::<Shell>();
    let wanted = success
        && lock(&shell.guard)
            .may_save(&saving.url, &saving.name)
            .is_some()
        && std::fs::metadata(saving.held.file()).is_ok_and(|m| m.len() <= MOST_SAVED);
    let (done, held) = (app.clone(), saving.held);
    let put = move |to: Option<PathBuf>| {
        // The dialog has asked about a file that is there.
        let saved = to.is_some();
        if let Some(to) = to
            && let Err(e) = std::fs::copy(held.file(), to)
        {
            note!("save: {e}");
        }
        drop(held);
        lock(&done.state::<Shell>().saves).answered(Instant::now(), saved);
    };
    match app.get_webview_window(WINDOW).filter(|_| wanted) {
        Some(window) => where_to(&window, saving.folder.as_deref(), &saving.name, put),
        None => put(None),
    }
}

fn where_to(
    window: &WebviewWindow,
    folder: Option<&Path>,
    name: &str,
    put: impl FnOnce(Option<PathBuf>) + Send + 'static,
) {
    // In the shell's own tests, the folder the person would pick.
    #[cfg(feature = "fake-core")]
    if let Some(picked) = std::env::var_os("ANYWAY_FAKE_SAVE") {
        return put(Some(PathBuf::from(picked).join(name)));
    }
    system::save_as(window, folder, name, put);
}

/// Looks after the window on its way number `way` (see [`WAY`]). An engine that is lost never stays
/// in sight because its page would not go.
fn look_after(app: &AppHandle, way: u64) {
    let mut wait = Duration::ZERO;
    for (last, more) in [false, true].into_iter().zip(WAY) {
        wait += more;
        later(app, wait, move |app| {
            let shell = app.state::<Shell>();
            let Some(w) = app.get_webview_window(WINDOW).filter(|_| shell.on_way(way)) else {
                return;
            };
            let guard = lock(&shell.guard);
            let (own_there, own) = (guard.on_own_page(), guard.own_now());
            drop(guard);
            match (own_there, last) {
                // An engine's page may take its time to answer.
                (true, false) => {}
                (true, true) => shell.stuck(&w),
                (false, false) => {
                    said("the next page", w.navigate(own));
                }
                (false, true) => shell.remake(&w),
            }
        });
    }
}

fn renew_soon(app: &AppHandle) {
    // After Tauri has let go of the window's name.
    later(app, Duration::ZERO, renew);
}

/// The window is gone with what held it: a new one, on the app's own page.
fn renew(app: &AppHandle) {
    let shell = app.state::<Shell>();
    if !shell.renewing.swap(false, Ordering::SeqCst) {
        return;
    }
    let url = lock(&shell.guard).leave();
    let place = lock(&shell.place).fit(&screens(app));
    lock(&shell.titled).clear();
    let made = said(
        "window",
        window(app, &url, place, shell.in_sight.load(Ordering::SeqCst)),
    );
    if let (Some(()), Some(w), Some(s)) =
        (made, app.get_webview_window(WINDOW), &*lock(&shell.drawn))
    {
        shell.draw_title(&w, s);
    }
}

/// The person pressed a notification (macOS).
#[cfg(target_os = "macos")]
pub fn pressed(app: &AppHandle) {
    later(app, Duration::ZERO, open);
}

/// Something is new about the alerts: drawn where it says something else. Nothing here asks.
pub fn alerts(app: &AppHandle, change: impl FnOnce(&mut Alerts)) {
    let shell = app.state::<Shell>();
    let mut alerts = lock(&shell.alerts);
    let was = alerts.stand();
    change(&mut alerts);
    let new = alerts.stand() != was;
    drop(alerts);
    if new {
        refresh_soon(app);
    }
}

/// This copy of the program, as text: its place, its size and when it was made.
fn this_copy() -> String {
    let Ok(program) = std::env::current_exe() else {
        return String::new();
    };
    let of = std::fs::metadata(&program).ok();
    let size = of.as_ref().map_or(0, |m| m.len());
    let made = of.and_then(|m| m.modified().ok());
    let made = made.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let made = made.map_or(0, |t| t.as_secs());
    format!("{} {size} {made}", program.display())
}

/// Notices an engine's page that grows without end, in sight or not.
fn weigh_page(app: &AppHandle, turn: u32) {
    later(app, WEIGH_EVERY, move |app| {
        weigh_page(app, turn.wrapping_add(1));
        let on_page = lock(&app.state::<Shell>().guard).on_page();
        let Some(w) = app.get_webview_window(WINDOW).filter(|_| on_page) else {
            return;
        };
        #[cfg(target_os = "linux")]
        said(
            "its memory",
            system::weigh(&w, turn.is_multiple_of(WEIGH_ANEW)),
        );
        #[cfg(not(target_os = "linux"))]
        said("its memory", system::weigh(&w));
    });
}

/// A menu's shortcut the web engine heard in the menu's place: whether it is one.
#[cfg(windows)]
pub fn key(app: &AppHandle, key: &str) -> bool {
    let act = menus::by_key(Os::HERE, key);
    let is_one = act.is_some();
    if let Some(act) = act {
        later(app, Duration::ZERO, |app| do_act(app, act));
    }
    is_one
}

/// Notices a page that no longer runs, in sight or not: an engine's, and the app's own, without which
/// the window says nothing and opens none. `turn` counts.
fn watch_page(app: &AppHandle, turn: u32) {
    later(app, ALIVE_EVERY, move |app| {
        watch_page(app, turn.wrapping_add(1));
        let shell = app.state::<Shell>();
        let Some(w) = app.get_webview_window(WINDOW) else {
            return;
        };
        let seen = w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(true);
        let guard = lock(&shell.guard);
        let (page, own) = (guard.on_page(), guard.on_own_page());
        drop(guard);
        // The app's own page has ended too often: it waits its time (`ended`).
        if !page && shell.ended.load(Ordering::SeqCst) {
            return shell.alive(app);
        }
        // Into sight or out of it: counted anew, for the count goes by another measure.
        let turned = shell.watched_seen.swap(seen, Ordering::SeqCst) != seen;
        if turned {
            shell.alive(app);
        }
        // How many times this one stands for.
        let times = if seen { 1 } else { ALIVE_UNSEEN };
        if !turned && !turn.is_multiple_of(times) {
            return;
        }
        let missed = shell.missed.fetch_add(times, Ordering::SeqCst);
        let lived = shell.lived.load(Ordering::SeqCst);
        // The app's own page has little to do: once there, it answers.
        let most = if own || (page && lived) {
            ALIVE_MISSED * times
        } else {
            ALIVE_FIRST
        };
        if missed >= most {
            shell.alive(app);
            // What holds the app's own page holds its window: another one.
            return shell.ended(&w, !page);
        }
        if !page && !own {
            // It is on its way, and says itself when it is there.
            return;
        }
        if page && !lived && missed >= ALIVE_MISSED && !shell.busy.swap(true, Ordering::SeqCst) {
            refresh_soon(app);
        }
        let to = app.clone();
        let answer = move |_| {
            let shell = to.state::<Shell>();
            if page {
                shell.lived.store(true, Ordering::SeqCst);
            }
            shell.alive(&to);
        };
        said("a sign of life", w.eval_with_callback("1", answer));
    });
}

/// What the web engine tells (src/system).
pub fn told(app: &AppHandle, told: Told) {
    later(app, Duration::ZERO, move |app| {
        let shell = app.state::<Shell>();
        let window = app.get_webview_window(WINDOW);
        match (told, window) {
            (Told::Ruled, w) => {
                shell.ruled.store(true, Ordering::SeqCst);
                if let Some(w) = w {
                    said("the page", shell.onward(&w));
                }
            }
            (Told::Unruled, w) => {
                shell.unruled.store(true, Ordering::SeqCst);
                let aimed = lock(&shell.guard).aimed().is_some();
                if let (Some(w), Some(view), true) = (w, shell.view(), aimed) {
                    said("the page", shell.go(&w, &view));
                }
            }
            (Told::Failed(url), Some(w)) => {
                let guard = lock(&shell.guard);
                // Over an engine's page that is there already a failure changes nothing (a download,
                // say); but WebView2 shows its own page about it, which goes at once.
                let ours = guard.is_page(&url) && (cfg!(windows) || guard.on_own_page());
                drop(guard);
                if ours {
                    shell.stuck(&w);
                }
            }
            (Told::Ended, Some(w)) => shell.ended(&w, false),
            (Told::Left, Some(w)) => {
                let guard = lock(&shell.guard);
                let (there, own) = (guard.on_own_page(), guard.own_now());
                drop(guard);
                if !there {
                    said("own page", w.navigate(own));
                }
            }
            (Told::Floods, Some(w)) => {
                // Said of each; what came with the first is over.
                note!("the page takes too much");
                if lock(&shell.guard).on_page() {
                    shell.ended(&w, false);
                }
            }
            (Told::Gone, Some(w)) => shell.ended(&w, true),
            (_, None) => {}
        }
    });
}

/// The shown page wishes to go to `url`: whether the window does.
pub fn went(app: &AppHandle, url: &Url) -> bool {
    let shell = app.state::<Shell>();
    match shell.judge(url) {
        Go::Here => return true,
        Go::Do(ask) => shell.ask(app, ask),
        Go::Out(_) | Go::No => {}
    }
    false
}

/// Whether a frame may load `url`.
#[cfg(windows)]
pub fn frame_stays(app: &AppHandle, url: &Url) -> bool {
    app.state::<Shell>().judge(url) == Go::Here
}

/// A link on an engine's page that leads elsewhere: what becomes of it is the core's to say
/// ([`Links`]). `pressed`: by the person, for certain; macOS, whose VoiceOver presses without a mouse
/// or a key, does not always know, and Windows never.
pub fn go_out(app: &AppHandle, url: &Url, pressed: bool) {
    let shell = app.state::<Shell>();
    let Go::Out(url) = shell.judge(url) else {
        return;
    };
    let link = lock(&shell.links).pressed(shell.now(), url.as_str(), pressed);
    let question = match link {
        Link::Open => return browse(&url),
        Link::Ask(question) => question,
        Link::Nowhere => return,
    };
    later(app, Duration::ZERO, move |app| {
        let to = app.clone();
        let answer = move |yes| {
            let shell = to.state::<Shell>();
            if lock(&shell.links).answered(shell.now(), yes) {
                browse(&url);
            }
        };
        match app.get_webview_window(WINDOW) {
            Some(w) => system::ask(&w, question, answer),
            None => answer(false),
        }
    });
}

/// Hands `url` to the person's browser.
fn browse(url: &Url) {
    let url = url.to_string();
    // The system's way there may take its time.
    std::thread::spawn(move || {
        #[cfg(windows)]
        system::before_opening();
        if let Err(e) = open::that_detached(url) {
            note!("the browser did not open: {e}");
        }
    });
}

fn refresh_soon(app: &AppHandle) {
    let Some(shell) = app.try_state::<Shell>() else {
        return;
    };
    if !shell.due.swap(true, Ordering::SeqCst) {
        later(app, Duration::ZERO, |app| {
            let shell = app.state::<Shell>();
            shell.due.store(false, Ordering::SeqCst);
            shell.refresh(app);
        });
    }
}

impl Shell {
    /// The core, held by nobody's lock: it may tell of a change before a call to it returns.
    fn core(&self) -> Option<Arc<dyn Core>> {
        lock(&self.core).clone()
    }

    fn judge(&self, url: &Url) -> Go {
        lock(&self.guard).judge(url)
    }

    fn ask(&self, app: &AppHandle, ask: Ask) {
        let error = match (self.core(), ask) {
            (_, Ask::Ready) => {
                lock(&self.guard).own_is_there();
                return later(app, Duration::ZERO, |app| {
                    if let Some(w) = app.get_webview_window(WINDOW) {
                        said("own page", app.state::<Shell>().own_is_there(&w));
                    }
                });
            }
            (_, Ask::Alerts(yes)) => {
                let mut what = Do::Nothing;
                alerts(app, |a| what = a.pressed(yes));
                match what {
                    Do::Ask => asks::request(app),
                    Do::Settings => asks::settings(app),
                    Do::Nothing => {}
                }
                return self.asked(app);
            }
            (_, Ask::Clocks(show)) => {
                self.clocks.store(show, Ordering::SeqCst);
                self.tell_clocks(app);
                if show {
                    // No engine's page comes over them; what is wrong with one is said on.
                    let stay = self.stays();
                    later(app, Duration::ZERO, move |app| {
                        let shell = app.state::<Shell>();
                        if let Some(w) = app.get_webview_window(WINDOW) {
                            said("own page", shell.pick(&w));
                        }
                        if stay != Away::Opening {
                            *lock(&shell.stay) = stay;
                        }
                    });
                }
                return refresh_soon(app);
            }
            (None, ask) => {
                *lock(&self.asked_before) = Some(ask);
                return self.asked(app);
            }
            (Some(core), Ask::Forget(id)) => {
                core.forget(&id);
                return self.asked(app);
            }
            (Some(core), Ask::ForgetLost(asked)) => {
                // Another list than was asked about: nothing, and the page asks anew.
                let (number, ids) = lock(&self.lost).clone();
                if number == asked {
                    core.forget_lost(&ids);
                }
                return self.asked(app);
            }
            (Some(core), Ask::Choose(id)) => {
                self.clocks.store(false, Ordering::SeqCst);
                core.choose(&id);
                String::new()
            }
            (Some(core), Ask::Address(a)) => core.choose_address(&a).err().unwrap_or_default(),
        };
        let taken = error.is_empty();
        *lock(&self.error) = error;
        if taken {
            *lock(&self.stay) = Away::Opening;
            lock(&self.ends).clear();
            // The core takes the window there with a new view. When it was that engine's page all
            // along the view stays the same, and it is gone back to.
            later(app, CHOSEN, |app| {
                said("the page", app.state::<Shell>().back(app));
            });
        }
        refresh_soon(app);
    }

    /// The app's own page has asked for something, by a way to nowhere: an engine's page on its way
    /// may have been given up for it.
    fn asked(&self, app: &AppHandle) {
        later(app, Duration::ZERO, |app| {
            if let Some(w) = app.get_webview_window(WINDOW) {
                said("the page", app.state::<Shell>().onward(&w));
            }
        });
    }

    /// The time as the core is given it, in ms.
    fn now(&self) -> u64 {
        self.begun.elapsed().as_millis() as u64
    }

    /// Nothing is missed of the page.
    fn alive(&self, app: &AppHandle) {
        self.missed.store(0, Ordering::SeqCst);
        if self.busy.swap(false, Ordering::SeqCst) {
            refresh_soon(app);
        }
    }

    /// What the core says, and what does not work in this window, which only the shell knows.
    fn with_own(&self, mut shown: Shown) -> Shown {
        // Not for want of notifications: who refused them on purpose would have the tray's mark of
        // trouble for good, and see no other.
        shown.problem |= shown.trouble.is_some() || self.ended.load(Ordering::SeqCst);
        let own = [
            (&self.ended, words::WINDOW_ENDED),
            (&self.busy, words::BUSY),
        ];
        let mut all: Vec<String> = shown.trouble.take().into_iter().collect();
        all.extend(
            own.iter()
                .filter(|(is, _)| is.load(Ordering::SeqCst))
                .map(|(_, words)| words.to_string()),
        );
        shown.trouble = (!all.is_empty()).then(|| all.join(" "));
        shown
    }

    /// Draws what the core says, where it differs from what is drawn. The title, the menus and the
    /// tray first: they are the system's own, and hold whatever the web engine does.
    fn refresh(&self, app: &AppHandle) {
        let (notices, new) = match self.core() {
            Some(core) => (core.notices(), self.with_own(core.shown())),
            None => (Vec::new(), self.with_own(lock(&self.before).clone())),
        };
        for notice in notices {
            notify(app, notice);
        }
        let window = app.get_webview_window(WINDOW);
        let old = lock(&self.drawn).replace(new.clone());
        let old = old.as_ref();
        if let Some(w) = &window {
            self.draw_title(w, &new);
        }
        // The window has a line of its own for the alerts (`draw_own`).
        let mut menus = new.clone();
        let wrong = lock(&self.alerts).wrong().map(str::to_string);
        let all: Vec<String> = menus.trouble.take().into_iter().chain(wrong).collect();
        menus.trouble = (!all.is_empty()).then(|| all.join(" "));
        said("tray", self.draw_tray(app, old, &menus));
        said(
            "menu",
            lock(&self.engines).draw(app, menus::engine_menu(&menus)),
        );
        let Some(window) = window else { return };
        if old.is_none_or(|o| o.view != new.view) {
            let mut stay = lock(&self.stay);
            let picking = *stay == Away::Picking;
            if !picking {
                *stay = Away::Opening;
            }
            drop(stay);
            if !picking {
                said("the page", self.go(&window, &new.view));
            }
        }
        self.tell_clocks(app);
        self.draw_own(&window);
    }

    /// The clocks are asked for only while they are to be seen: on the app's own page, with its
    /// window not in the tray.
    fn tell_clocks(&self, app: &AppHandle) {
        let Some(core) = self.core() else { return };
        let look = self.clocks_looks.fetch_add(1, Ordering::SeqCst) + 1;
        let window = app.get_webview_window(WINDOW);
        let seen = window
            .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false));
        let show = self.clocks.load(Ordering::SeqCst) && seen && lock(&self.guard).on_own_page();
        // Held until the core is told, and never by an older look than the last: two threads
        // would leave it asking, or not, by what is over. (The window is not asked meanwhile: the
        // main thread, which answers for it, may wait here.)
        let mut told = lock(&self.clocks_told);
        if look < told.0 {
            return;
        }
        let was = std::mem::replace(&mut *told, (look, show)).1;
        if was != show {
            core.show_clocks(show);
        }
    }

    /// The window's title: the engine, and what is wrong in the app itself, over an engine's page
    /// too.
    fn draw_title(&self, window: &WebviewWindow, shown: &Shown) {
        let own = [
            (&self.ended, words::WINDOW_ENDED),
            (&self.busy, words::BUSY),
        ];
        let own = own.iter().filter(|(is, _)| is.load(Ordering::SeqCst));
        let wrong: Vec<&str> = shown
            .brief
            .into_iter()
            .chain(own.map(|(_, w)| *w))
            .chain(lock(&self.alerts).brief())
            .collect();
        let mut title = words::title(&shown.title, &wrong);
        if !TRIAL.is_empty() {
            title = format!("{TRIAL} \u{2013} {title}");
        }
        let mut titled = lock(&self.titled);
        if *titled != title {
            said("title", window.set_title(&title));
            *titled = title;
        }
    }

    fn draw_tray(&self, app: &AppHandle, old: Option<&Shown>, new: &Shown) -> tauri::Result<()> {
        let mut tray = lock(&self.tray);
        let Some((tray, menu)) = &mut *tray else {
            return Ok(());
        };
        if old.is_none_or(|o| o.problem != new.problem) {
            let icon = Some(icon(new.problem)?);
            #[cfg(target_os = "macos")]
            tray.set_icon_templated(icon)?;
            #[cfg(not(target_os = "macos"))]
            tray.set_icon(icon)?;
        }
        if old.is_none_or(|o| o.summary != new.summary) {
            tray.set_tooltip(Some(words::tooltip(&new.summary)))?;
        }
        menu.draw(app, menus::tray_menu(new))
    }

    /// The core's view, as drawn last.
    fn view(&self) -> Option<View> {
        lock(&self.drawn).as_ref().map(|s| s.view.clone())
    }

    fn stays(&self) -> Away {
        *lock(&self.stay)
    }

    /// From the app's own page to the engine's page it should show, unless it is on its way.
    fn back(&self, app: &AppHandle) -> tauri::Result<()> {
        let (Some(w), Some(view @ View::Page { .. })) =
            (app.get_webview_window(WINDOW), self.view())
        else {
            return Ok(());
        };
        if self.stays() != Away::Opening || lock(&self.guard).aimed().is_some() {
            return Ok(());
        }
        self.go_again(&w, &view)
    }

    /// As `go`, asked for by the person: a web engine that took no rules is given them anew.
    fn go_again(&self, window: &WebviewWindow, view: &View) -> tauri::Result<()> {
        if let (true, View::Page { url, .. }) = (self.unruled.load(Ordering::SeqCst), view) {
            lock(&self.guard).aim(Some(url));
            self.remake(window);
            return Ok(());
        }
        self.go(window, view)
    }

    /// Takes the window to what `view` is about: over the app's own page, always.
    fn go(&self, window: &WebviewWindow, view: &View) -> tauri::Result<()> {
        lock(&self.error).clear();
        let page = match view {
            View::Page { .. } if self.unruled.load(Ordering::SeqCst) => {
                *lock(&self.stay) = Away::Unruled;
                None
            }
            View::Page { url, .. } => Some(url.as_str()),
            View::Say { .. } => None,
        };
        if let Some(page) = page {
            lock(&self.ends).goes_to(page);
        }
        let mut guard = lock(&self.guard);
        let had = guard.aimed().is_some();
        let aimed = guard.aim(page);
        let own_there = guard.on_own_page();
        drop(guard);
        if !own_there {
            return self.leave(window);
        }
        if had && !aimed {
            system::stop(window)?;
        }
        self.draw_own(window);
        self.set_out(window)
    }

    /// To the app's own page from whatever is in the window, which is out of sight at once.
    fn leave(&self, window: &WebviewWindow) -> tauri::Result<()> {
        self.covered.store(true, Ordering::SeqCst);
        self.alive(window.app_handle());
        said("the page left", web(window).hide());
        if lock(&self.guard).on_page() && !driven() {
            said("the page left", system::end_page(window));
        }
        let own = lock(&self.guard).leave();
        let way = self.way.fetch_add(1, Ordering::SeqCst) + 1;
        look_after(window.app_handle(), way);
        window.navigate(own)
    }

    /// The app's own page is there: into sight with it, and on to the engine's.
    fn own_is_there(&self, window: &WebviewWindow) -> tauri::Result<()> {
        self.alive(window.app_handle());
        // Chosen over an engine's page, or before the page came back: nobody has asked for them.
        self.tell_clocks(window.app_handle());
        self.draw_own(window);
        if self.covered.swap(false, Ordering::SeqCst) {
            web(window).show()?;
        }
        // GTK gives a widget shown again, or in a window made behind another, no focus of itself;
        // elsewhere taking it would bring the window forward.
        if cfg!(target_os = "linux") || window.is_focused().unwrap_or(false) {
            web(window).set_focus()?;
        }
        self.set_out(window)
    }

    /// From the app's own page to the engine's, if there is one to go to.
    fn set_out(&self, window: &WebviewWindow) -> tauri::Result<()> {
        let way = self.way.fetch_add(1, Ordering::SeqCst) + 1;
        if lock(&self.guard).next().is_some() {
            look_after(window.app_handle(), way);
        }
        self.onward(window)
    }

    /// Loads the engine's page over the app's own, which stays in sight until it is there.
    fn onward(&self, window: &WebviewWindow) -> tauri::Result<()> {
        let next = lock(&self.guard).next();
        match next.filter(|_| self.ruled.load(Ordering::SeqCst)) {
            Some(url) => {
                self.lived.store(false, Ordering::SeqCst);
                // The page may have a process of its own, which is there by then.
                later(window.app_handle(), GENTLE_AFTER, |app| {
                    if let Some(w) = app.get_webview_window(WINDOW) {
                        said("a lower priority", system::gentle(&w));
                    }
                });
                self.alive(window.app_handle());
                window.navigate(url)
            }
            None => Ok(()),
        }
    }

    /// Whether the window is still on its way number `way`.
    fn on_way(&self, way: u64) -> bool {
        self.way.load(Ordering::SeqCst) == way && !lock(&self.guard).has_arrived()
    }

    /// The engine's page does not open.
    fn stuck(&self, window: &WebviewWindow) {
        *lock(&self.stay) = Away::Stuck;
        said("own page", self.go(window, &nothing().view));
    }

    /// What drew the page has ended, and what stands in the window is a picture of it; `gone`: the
    /// web view with it.
    fn ended(&self, window: &WebviewWindow, gone: bool) {
        let was_page = lock(&self.guard).on_page();
        let End {
            number,
            often,
            again,
        } = lock(&self.ends).ended(self.now(), !was_page);
        note!("the web engine ended: engine's page {was_page}, often {often}");
        if was_page {
            *lock(&self.stay) = Away::Ended { often };
            lock(&self.guard).aim(None);
        } else if let (Away::Stuck, Some(View::Page { url, .. })) = (self.stays(), self.view()) {
            // The engine's page did not open, maybe for want of the app's own: once more.
            *lock(&self.stay) = Away::Opening;
            lock(&self.guard).aim(Some(&url));
        }
        // The app's own page too, again and again: nothing is left to say it in but the title, the
        // menus and the tray.
        let hold = often && !was_page;
        self.ended.store(hold, Ordering::SeqCst);
        refresh_soon(window.app_handle());
        if hold {
            self.covered.store(true, Ordering::SeqCst);
            said("the page left", web(window).hide());
            // No longer on its way: it is not looked after.
            self.way.fetch_add(1, Ordering::SeqCst);
        } else {
            self.afresh(window, gone);
        }
        let Some(again) = again else { return };
        later(
            window.app_handle(),
            Duration::from_millis(again),
            move |app| {
                let shell = app.state::<Shell>();
                let last = lock(&shell.ends).is_last(number);
                let Some(w) = app.get_webview_window(WINDOW).filter(|_| last) else {
                    return;
                };
                if hold {
                    shell.ended.store(false, Ordering::SeqCst);
                    refresh_soon(app);
                    shell.afresh(&w, gone);
                } else if shell.stays() == (Away::Ended { often: false }) {
                    *lock(&shell.stay) = Away::Opening;
                    said("the page", shell.back(app));
                }
            },
        );
    }

    fn afresh(&self, window: &WebviewWindow, gone: bool) {
        if gone {
            self.remake(window);
        } else {
            said("own page", self.leave(window));
        }
    }

    /// Closes the window, to be made again without what is in it (`renew`).
    fn remake(&self, window: &WebviewWindow) {
        self.keep_place(window.app_handle());
        let front = window.is_focused().unwrap_or(false);
        self.front.store(front, Ordering::SeqCst);
        said("what held the window", system::end_page(window));
        self.renewing.store(true, Ordering::SeqCst);
        // Else the menu bar goes with it, and the new window has none.
        #[cfg(not(target_os = "macos"))]
        said("menu", window.remove_menu());
        said("window", window.destroy());
    }

    /// The list of engines, asked for by the person.
    fn pick(&self, window: &WebviewWindow) -> tauri::Result<()> {
        *lock(&self.stay) = Away::Picking;
        self.go(window, &nothing().view)
    }

    /// Tells the app's own page what to show, when it is the one in the window.
    fn draw_own(&self, window: &WebviewWindow) {
        if !lock(&self.guard).on_own_page() {
            return;
        }
        let drawn = lock(&self.drawn);
        let Some(shown) = &*drawn else { return };
        let ((heading, lines), offer) = match &shown.view {
            View::Say {
                heading,
                lines,
                offer,
            } => ((heading.clone(), lines.clone()), offer.clone()),
            View::Page { engine, .. } => {
                let chosen = shown.engines.iter().find(|e| e.chosen);
                let who = chosen.map(|e| e.name.as_str()).unwrap_or_default();
                let away = self.stays();
                let again = away.offers();
                (
                    away.says(who),
                    again.map(|words| (engine.clone(), words.to_string())),
                )
            }
        };
        let engines: Vec<_> = shown
            .engines
            .iter()
            .map(|e| {
                serde_json::json!({ "id": e.id, "name": e.listed, "state": clean(&e.state, 80), "ok": e.ok, "forget": !e.answers })
            })
            .collect();
        let lost: Vec<String> = shown
            .engines
            .iter()
            .filter(|e| !e.answers)
            .map(|e| e.id.clone())
            .collect();
        let list = {
            let mut last = lock(&self.lost);
            if last.1 != lost {
                *last = (last.0 + 1, lost.clone());
            }
            last.0
        };
        let alerts = lock(&self.alerts).line();
        let state = serde_json::json!({
            "heading": heading,
            "address": words::ADDRESS_OF,
            "open": words::OPEN,
            "list": words::ENGINES,
            "lines": lines,
            "offer": offer.map(|(id, words)| serde_json::json!({ "id": id, "words": words })),
            "engines": engines,
            "gap": shown.gap,
            "answered": shown.answered,
            "trouble": shown.trouble,
            "alerts": alerts.map(|l| serde_json::json!({
                "said": l.said.join(" ").trim(),
                "press": l.press,
                "not": l.not,
                "bad": l.bad,
            })),
            "tabs": [words::ENGINES, words::CLOCK],
            "on_clocks": self.clocks.load(Ordering::SeqCst),
            "clocks": shown.clocks,
            "error": *lock(&self.error),
            "forget": {
                "lost": lost.len(),
                "list": list,
                "all": words::FORGET_LOST,
                "ask": words::forget_ask(lost.len()),
                "one": words::FORGET,
                "keep": words::KEEP,
            },
            "settle": { "ms": PRESS_SETTLE_MS, "moved": words::PAGE_MOVED },
        });
        said("own page", window.eval(format!("window.__show?.({state})")));
    }

    /// Notes where the window is and writes it down.
    fn keep_place(&self, app: &AppHandle) {
        let Some(w) = app.get_webview_window(WINDOW) else {
            return;
        };
        let visible = w.is_visible().unwrap_or(false);
        self.in_sight.store(visible, Ordering::SeqCst);
        let mut place = lock(&self.place);
        if visible && !w.is_minimized().unwrap_or(true) {
            place.maximized = w.is_maximized().unwrap_or(false);
            let whole = w.is_fullscreen().unwrap_or(false);
            if let (false, false, Ok(scale)) = (place.maximized, whole, w.scale_factor()) {
                if let Ok(size) = w.inner_size() {
                    let size = size.to_logical::<f64>(scale);
                    (place.width, place.height) = (size.width, size.height);
                }
                if let Ok(at) = w.outer_position() {
                    let at = at.to_logical::<f64>(scale);
                    // Wayland answers 0, 0 for wherever it is.
                    place.at = (at.x != 0.0 || at.y != 0.0).then_some((at.x, at.y));
                }
            }
        }
        if let Err(e) = place.save(&self.folder) {
            note!("the window's place is not kept: {e}");
        }
    }
}

/// A test drives the page over WebDriver, whose session ends with the page's process. (What becomes
/// of pages that are left is for tests/hostile.mjs, which does without.)
fn driven() -> bool {
    cfg!(feature = "fake-core")
        && std::env::var_os("TAURI_WEBVIEW_AUTOMATION").is_some_and(|v| v == "true")
}

/// The web view of a window, whose own methods show and hide the window.
fn web(window: &WebviewWindow) -> &Webview {
    window.as_ref()
}

fn notify(app: &AppHandle, notice: Notice) {
    let (heard, to) = (app.clone(), app.clone());
    let done = move |taken| {
        alerts(&heard, |a| a.sent(taken));
        if !taken {
            // Turned off in the system's settings, perhaps.
            asks::look(&heard);
        }
    };
    notify::show(notice, &app.config().identifier, done, move || {
        later(&to, Duration::ZERO, open);
    });
}

fn window_event(app: &AppHandle, event: &WindowEvent) {
    let Some(shell) = app.try_state::<Shell>() else {
        return;
    };
    // Out of sight, or back.
    if matches!(event, WindowEvent::Focused(_)) {
        shell.tell_clocks(app);
    }
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            close(app);
        }
        WindowEvent::Destroyed => renew_soon(app),
        WindowEvent::Focused(false) => shell.keep_place(app),
        // Back from the system's settings, perhaps, where alerts were allowed or turned off.
        WindowEvent::Focused(true) => asks::look(app),
        _ => {}
    }
}

/// Brings the window to the front, wherever it was.
fn open(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(WINDOW) {
        said("window", w.show());
        // GTK shows all that is in it.
        if app.state::<Shell>().covered.load(Ordering::SeqCst) {
            said("the page left", web(&w).hide());
        }
        said("window", w.unminimize());
        said("window", w.set_focus());
    }
}

/// Closes the window into the tray; where the desktop has none, minimizes it.
fn close(app: &AppHandle) {
    app.state::<Shell>().keep_place(app);
    let app = app.clone();
    std::thread::spawn(move || {
        let there = tray_there::now();
        let on = app.clone();
        let _ = app.run_on_main_thread(move || {
            let Some(w) = on.get_webview_window(WINDOW) else {
                return;
            };
            let shell = on.state::<Shell>();
            if there && lock(&shell.tray).is_some() {
                said("window", w.hide());
                shell.tell_clocks(&on);
                return;
            }
            said("window", w.minimize());
            if !shell.explained.swap(true, Ordering::SeqCst) {
                notify(
                    &on,
                    Notice {
                        title: words::GOES_ON.0.into(),
                        body: words::GOES_ON.1.into(),
                    },
                );
            }
        });
    });
}

fn do_act(app: &AppHandle, act: Act) {
    let shell = app.state::<Shell>();
    // Without a window too, between one and the next.
    match &act {
        Act::Quit => return app.exit(0),
        Act::Choose(id) => {
            shell.ask(app, Ask::Choose(id.clone()));
            return open(app);
        }
        _ => {}
    }
    let Some(w) = app.get_webview_window(WINDOW) else {
        return;
    };
    let zoom = |steps: Option<i32>| {
        let mut place = lock(&shell.place);
        place.zoom = steps.map_or(1.0, |s| place::zoomed(place.zoom, s));
        said("zoom", w.set_zoom(place.zoom));
    };
    match act {
        Act::Open => open(app),
        Act::Choose(_) | Act::Quit => {}
        Act::Other => {
            open(app);
            shell.clocks.store(false, Ordering::SeqCst);
            said("own page", shell.pick(&w));
        }
        Act::Clocks => {
            open(app);
            shell.clocks.store(true, Ordering::SeqCst);
            said("own page", shell.pick(&w));
            shell.tell_clocks(app);
        }
        Act::Reload => {
            // By its address, so that a page that failed to load is loaded, and not its error.
            if let Some(view @ View::Page { .. }) = shell.view() {
                *lock(&shell.stay) = Away::Opening;
                lock(&shell.ends).clear();
                said("reload", shell.go_again(&w, &view));
            }
        }
        Act::Browser => {
            if let Some(View::Page { url, .. }) = shell.view()
                && let Some(url) = Url::parse(&url).ok().filter(|u| u.scheme() == "http")
                && lock(&shell.links).opens(shell.now())
            {
                browse(&url);
            }
        }
        Act::ZoomIn => zoom(Some(1)),
        Act::ZoomOut => zoom(Some(-1)),
        Act::ZoomNone => zoom(None),
        Act::Fullscreen => {
            said(
                "full screen",
                w.set_fullscreen(!w.is_fullscreen().unwrap_or(false)),
            );
        }
        Act::Close => close(app),
        Act::Source => {
            if let Ok(url) = Url::parse(env!("CARGO_PKG_REPOSITORY"))
                && lock(&shell.links).opens(shell.now())
            {
                browse(&url);
            }
        }
    }
}

fn icon(problem: bool) -> tauri::Result<Image<'static>> {
    Image::from_bytes(match (cfg!(target_os = "macos"), problem) {
        (false, false) => include_bytes!("../icons/tray.png").as_slice(),
        (false, true) => include_bytes!("../icons/tray-problem.png"),
        (true, false) => include_bytes!("../icons/tray-template.png"),
        (true, true) => include_bytes!("../icons/tray-template-problem.png"),
    })
}

fn tray(app: &AppHandle) -> tauri::Result<(TrayIcon, Live<Menu<Wry>>)> {
    let mut menu = Live::new(Menu::new(app)?);
    menu.draw(app, menus::tray_menu(&nothing()))?;
    let builder = TrayIconBuilder::with_id("anyway");
    #[cfg(target_os = "macos")]
    let builder = builder.icon_templated(icon(false)?);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.icon(icon(false)?);
    let tray = builder
        .tooltip(words::APP)
        .menu(&menu.menu)
        // Windows: a click opens the window, the other button the menu.
        .show_menu_on_left_click(!cfg!(windows))
        .on_tray_icon_event(|tray, event| {
            if cfg!(target_os = "macos") {
                return;
            }
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle().clone();
                let _ = tray.app_handle().run_on_main_thread(move || open(&app));
            }
        })
        .build(app)?;
    Ok((tray, menu))
}

/// The menu bar, and its menu "Engine".
fn menu_bar(app: &AppHandle) -> tauri::Result<(Menu<Wry>, Live<Submenu<Wry>>)> {
    let mut bar = MenuBuilder::new(app);
    let mut engines = None;
    for (name, items) in menus::bar(Os::HERE, &nothing()) {
        let mut menu = Live::new(Submenu::new(app, name, true)?);
        menu.draw(app, items)?;
        bar = bar.item(&menu.menu);
        if name == words::MENU_ENGINE {
            engines = Some(menu);
        }
    }
    let engines = engines.map_or_else(
        || Submenu::new(app, words::MENU_ENGINE, true).map(Live::new),
        Ok,
    )?;
    Ok((bar.build()?, engines))
}

/// A menu that is drawn again while a person may have it open: what stays is kept in its place, and
/// only its words change.
struct Live<M> {
    menu: M,
    items: Vec<(Item, Drawn)>,
}

/// An item drawn, for as much of it as changes.
enum Drawn {
    Plain(MenuItem<Wry>),
    Check(CheckMenuItem<Wry>),
    Fixed(PredefinedMenuItem<Wry>),
}

/// A menu of the bar, or the tray's.
trait Holds {
    fn put(&self, item: &dyn IsMenuItem<Wry>, at: usize) -> tauri::Result<()>;
    fn take(&self, at: usize) -> tauri::Result<()>;
}

impl Holds for Menu<Wry> {
    fn put(&self, item: &dyn IsMenuItem<Wry>, at: usize) -> tauri::Result<()> {
        self.insert(item, at)
    }

    fn take(&self, at: usize) -> tauri::Result<()> {
        self.remove_at(at).map(|_| ())
    }
}

impl Holds for Submenu<Wry> {
    fn put(&self, item: &dyn IsMenuItem<Wry>, at: usize) -> tauri::Result<()> {
        self.insert(item, at)
    }

    fn take(&self, at: usize) -> tauri::Result<()> {
        self.remove_at(at).map(|_| ())
    }
}

impl<M: Holds> Live<M> {
    fn new(menu: M) -> Live<M> {
        Live {
            menu,
            items: Vec::new(),
        }
    }

    fn draw(&mut self, app: &AppHandle, new: Vec<Item>) -> tauri::Result<()> {
        // What stands at both ends stays; between them the engines that came or went are drawn anew.
        // (Also: on Linux an item added after another was taken out has lost its shortcut.)
        let same = |(was, now): &(&Item, &Item)| was.stays(now);
        let was = || self.items.iter().map(|(i, _)| i);
        let head = was().zip(&new).take_while(same).count();
        let most = self.items.len().min(new.len()) - head;
        let tail = was()
            .rev()
            .zip(new.iter().rev())
            .take_while(same)
            .count()
            .min(most);
        for _ in head..self.items.len() - tail {
            self.menu.take(head)?;
            self.items.remove(head);
        }
        for (at, item) in new.iter().enumerate().take(new.len() - tail).skip(head) {
            let drawn = drawn(app, item)?;
            self.menu.put(
                match &drawn {
                    Drawn::Plain(i) => i,
                    Drawn::Check(i) => i,
                    Drawn::Fixed(i) => i,
                },
                at,
            )?;
            self.items.insert(at, (item.clone(), drawn));
        }
        for ((was, drawn), now) in self.items.iter_mut().zip(new) {
            if *was == now {
                continue;
            }
            match (&*drawn, &now) {
                (Drawn::Plain(i), Item::Act(_, words, _) | Item::Say(words)) => {
                    i.set_text(words)?
                }
                (Drawn::Check(i), Item::Engine(_, words, chosen)) => {
                    i.set_text(words)?;
                    i.set_checked(*chosen)?;
                }
                _ => {}
            }
            *was = now;
        }
        Ok(())
    }
}

fn drawn(app: &AppHandle, item: &Item) -> tauri::Result<Drawn> {
    Ok(match item {
        Item::Act(id, words, key) => Drawn::Plain(MenuItem::with_id(app, id, words, true, *key)?),
        Item::Engine(id, words, chosen) => Drawn::Check(CheckMenuItem::with_id(
            app,
            id,
            words,
            true,
            *chosen,
            None::<&str>,
        )?),
        Item::Say(words) => Drawn::Plain(MenuItem::new(app, words, false, None::<&str>)?),
        Item::Line => Drawn::Fixed(PredefinedMenuItem::separator(app)?),
        Item::System(s) => Drawn::Fixed(system(app, *s)?),
    })
}

fn system(app: &AppHandle, item: System) -> tauri::Result<PredefinedMenuItem<Wry>> {
    use PredefinedMenuItem as P;
    match item {
        System::About => P::about(app, Some(words::ABOUT_APP), None),
        System::Services => P::services(app, None),
        System::Hide => P::hide(app, None),
        System::HideOthers => P::hide_others(app, None),
        System::ShowAll => P::show_all(app, None),
        System::Undo => P::undo(app, None),
        System::Redo => P::redo(app, None),
        System::Cut => P::cut(app, None),
        System::Copy => P::copy(app, None),
        System::Paste => P::paste(app, None),
        System::SelectAll => P::select_all(app, None),
        System::Minimize => P::minimize(app, None),
        System::Maximize => P::maximize(app, None),
        System::Fullscreen => P::fullscreen(app, None),
    }
}
