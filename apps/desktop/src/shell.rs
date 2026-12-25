// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The window, the menus, the tray and the notifications, drawn with Tauri from what the core says.

use std::error::Error;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::menu::{
    CheckMenuItem, IsMenuItem, Menu, MenuBuilder, MenuItem, PredefinedMenuItem, Submenu,
};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::webview::{NewWindowResponse, PageLoadEvent, PermissionResponse, WebviewWindowBuilder};
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WindowEvent, Wry};

use anyway_route_core::view::PRESS_SETTLE_MS;

use crate::core::words::clean;
use crate::core::{Changed, Config, Core, Notice, Shown, View, nothing, words};
use crate::guard::{Ask, Go, Guard};
use crate::menus::{self, Act, Item, Os, System};
use crate::options::Options;
use crate::place::{self, Place};
use crate::{TRIAL, notify, tray_there};

/// Starts the core.
pub type Start = fn(Config, Changed) -> Result<Box<dyn Core>, String>;

const WINDOW: &str = "main";

/// The least time between two pages opened in the browser: an engine's page cannot open a
/// hundred.
const BROWSER_EVERY: Duration = Duration::from_secs(1);

/// How long a page may hold the window that is leaving it (a question before it goes, a load of
/// its own started again and again) until it is asked once more, and then closed with its window.
const LEAVE: [Duration; 2] = [Duration::from_millis(1500), Duration::from_millis(3500)];

/// How long the core may take to show the engine chosen.
const CHOSEN: Duration = Duration::from_millis(500);

/// Where Tauri serves the app's own files.
const OWN: &str = if cfg!(windows) {
    "http://tauri.localhost/index.html"
} else {
    "tauri://localhost/index.html"
};

struct Shell {
    /// None once the app ends: its folder is written and its connections closed by then.
    core: Mutex<Option<Arc<dyn Core>>>,
    guard: Mutex<Guard>,
    /// What is drawn now.
    drawn: Mutex<Option<Shown>>,
    /// The app's own page is loaded and takes what it is to show.
    own_ready: AtomicBool,
    /// The person asked for the list of engines: the window stays on it until they choose.
    picking: AtomicBool,
    /// The engine's page would not open: the window stays on the app's own.
    stuck: AtomicBool,
    /// What is wrong with the address typed.
    error: Mutex<String>,
    /// A refresh is on its way to the user interface's thread.
    due: AtomicBool,
    /// Counts the ways from page to page, so that a look at one that is over sees that.
    way: AtomicU64,
    /// The window is being closed to be made again, without the page that would not go.
    renewing: AtomicBool,
    /// The window was not in the tray when last looked at.
    in_sight: AtomicBool,
    bar: Menu<Wry>,
    engines: Mutex<Live<Submenu<Wry>>>,
    tray: Mutex<Option<(TrayIcon, Live<Menu<Wry>>)>>,
    place: Mutex<Place>,
    folder: PathBuf,
    browser: Mutex<Option<Instant>>,
    /// Closing the window without a tray has been explained.
    explained: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Says a failure that leaves the app running.
fn said<T>(what: &str, r: tauri::Result<T>) -> Option<T> {
    r.map_err(|e| eprintln!("{what}: {e}")).ok()
}

pub fn run(options: Options, start: Start) -> Result<(), Box<dyn Error>> {
    let app = tauri::Builder::default()
        // First, so that a second start ends before it opens anything.
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if let Some(shell) = app.try_state::<Shell>() {
                if let Ok(Options {
                    engine: Some(e), ..
                }) = Options::read(args.into_iter().skip(1))
                {
                    shell.ask(app, Ask::Address(e));
                }
                open(app);
            }
        }))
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
        RunEvent::Exit => {
            if let Some(shell) = app.try_state::<Shell>() {
                shell.keep_place(app);
                drop(lock(&shell.core).take());
            }
        }
        _ => {}
    });
    Ok(())
}

fn setup(app: &AppHandle, options: Options, start: Start) -> Result<(), Box<dyn Error>> {
    let folder = app.path().app_config_dir()?;
    let teller = app.clone();
    let config = Config {
        state_dir: folder.clone(),
        engine: None,
        loopback: true,
    };
    let core = start(config, Arc::new(move || refresh_soon(&teller)))?;
    let (bar, engines) = menu_bar(app)?;
    let guard = Guard::new(Url::parse(OWN)?);
    let url = guard.own_now();
    let place = Place::load(&folder).fit(&screens(app));
    app.manage(Shell {
        core: Mutex::new(Some(core.into())),
        guard: Mutex::new(guard),
        drawn: Mutex::new(None),
        own_ready: AtomicBool::new(false),
        picking: AtomicBool::new(false),
        stuck: AtomicBool::new(false),
        error: Mutex::new(String::new()),
        due: AtomicBool::new(false),
        way: AtomicU64::new(0),
        renewing: AtomicBool::new(false),
        in_sight: AtomicBool::new(true),
        bar,
        engines: Mutex::new(engines),
        tray: Mutex::new(None),
        place: Mutex::new(place),
        folder,
        browser: Mutex::new(None),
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
    // Not by Config: an address that is none is then said in the window, and the app runs.
    if let Some(engine) = options.engine {
        app.state::<Shell>().ask(app, Ask::Address(engine));
    }
    refresh_soon(app);
    Ok(())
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
    let (goes, opens) = (app.clone(), app.clone());
    let mut builder = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App(to.into()))
        .title("Anyway")
        .menu(app.state::<Shell>().bar.clone())
        .visible(visible)
        .inner_size(place.width, place.height)
        .min_inner_size(place::SMALLEST.0, place::SMALLEST.1)
        .maximized(place.maximized)
        .on_navigation(move |url| went(&goes, url))
        // A page's window.open or target=_blank: never a second window.
        .on_new_window(move |url, _| {
            if let Go::Browser(url) = opens.state::<Shell>().judge(&url) {
                browse(&opens, &url);
            }
            NewWindowResponse::Deny
        })
        .on_download(|_, _| false)
        // Microphone, camera, place, clipboard, notifications: none is an engine's page's.
        .on_permission_request(|_, _| PermissionResponse::Deny)
        .on_page_load(|window, load| {
            let shell = window.state::<Shell>();
            let own = {
                let mut guard = lock(&shell.guard);
                guard.shows(load.url()) && guard.on_own_page()
            };
            let ready = own && matches!(load.event(), PageLoadEvent::Finished);
            shell.own_ready.store(ready, Ordering::SeqCst);
            if ready {
                shell.draw_own(&window);
            }
        });
    if let Some((x, y)) = place.at {
        builder = builder.position(x, y);
    }
    let window = builder.build()?;
    said("zoom", window.set_zoom(place.zoom));
    Ok(())
}

/// Looks after the window on its way number `way`: asked to go once more, and then made again, on
/// the app's own page. An engine that is lost never stays in sight because its page would not go.
fn left_soon(app: &AppHandle, way: u64) {
    let app = app.clone();
    std::thread::spawn(move || {
        for (again, wait) in [true, false].into_iter().zip(LEAVE) {
            std::thread::sleep(wait);
            let to = app.clone();
            let _ = app.run_on_main_thread(move || {
                let shell = to.state::<Shell>();
                let Some(w) = to.get_webview_window(WINDOW).filter(|_| shell.on_way(way)) else {
                    return;
                };
                if again {
                    let guard = lock(&shell.guard);
                    let url = guard.now();
                    drop(guard);
                    said("the next page", w.navigate(url));
                } else {
                    shell.keep_place(&to);
                    shell.renewing.store(true, Ordering::SeqCst);
                    said("window", w.destroy());
                }
            });
        }
    });
}

fn renew_soon(app: &AppHandle) {
    // After Tauri has let go of the window's name.
    let to = app.clone();
    std::thread::spawn(move || {
        let app = to.clone();
        to.run_on_main_thread(move || renew(&app))
    });
}

/// The window is gone with the page that held it: a new one, on the app's own page.
fn renew(app: &AppHandle) {
    let shell = app.state::<Shell>();
    if !shell.renewing.swap(false, Ordering::SeqCst) {
        return;
    }
    // It is the page to come that will not open, when the window was not meant for the own one.
    let stuck = !lock(&shell.guard).on_own_page();
    shell.stuck.store(stuck, Ordering::SeqCst);
    let url = lock(&shell.guard).go_own();
    shell.own_ready.store(false, Ordering::SeqCst);
    let place = lock(&shell.place).fit(&screens(app));
    let made = said(
        "window",
        window(app, &url, place, shell.in_sight.load(Ordering::SeqCst)),
    );
    if let (Some(()), Some(w), Some(s)) =
        (made, app.get_webview_window(WINDOW), &*lock(&shell.drawn))
    {
        said("title", w.set_title(&title(&s.title)));
    }
}

/// The shown page wishes to go to `url`: whether the window does.
fn went(app: &AppHandle, url: &Url) -> bool {
    let shell = app.state::<Shell>();
    match shell.judge(url) {
        Go::Here => return true,
        Go::Do(ask) => shell.ask(app, ask),
        Go::Browser(url) => browse(app, &url),
        Go::No => {}
    }
    false
}

fn browse(app: &AppHandle, url: &Url) {
    let shell = app.state::<Shell>();
    let mut last = lock(&shell.browser);
    if last.is_some_and(|t| t.elapsed() < BROWSER_EVERY) {
        return;
    }
    *last = Some(Instant::now());
    if let Err(e) = open::that_detached(url.as_str()) {
        eprintln!("the browser did not open: {e}");
    }
}

fn refresh_soon(app: &AppHandle) {
    let Some(shell) = app.try_state::<Shell>() else {
        return;
    };
    if !shell.due.swap(true, Ordering::SeqCst) {
        let app = app.clone();
        // From another thread always: on its own the user interface would draw here and now, in the
        // midst of whatever asked for it.
        std::thread::spawn(move || {
            let to = app.clone();
            app.run_on_main_thread(move || {
                let shell = to.state::<Shell>();
                shell.due.store(false, Ordering::SeqCst);
                said("drawing", shell.refresh(&to));
            })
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
            (None, _) => return,
            (Some(core), Ask::Forget(id)) => return core.forget(&id),
            (Some(core), Ask::ForgetLost(n)) => {
                // Another number than was asked about: nothing, and the page asks anew.
                if lost(&core.shown()) == n {
                    core.forget_lost();
                }
                return;
            }
            (Some(core), Ask::Choose(id)) => {
                core.choose(&id);
                String::new()
            }
            (Some(core), Ask::Address(a)) => core.choose_address(&a).err().unwrap_or_default(),
        };
        let taken = error.is_empty();
        *lock(&self.error) = error;
        if taken {
            self.picking.store(false, Ordering::SeqCst);
            // The core takes the window there with a new view. When it was that engine's page all
            // along the view stays the same, and it is gone back to.
            let app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(CHOSEN);
                let to = app.clone();
                app.run_on_main_thread(move || {
                    said("the page", to.state::<Shell>().back(&to));
                })
            });
        }
        refresh_soon(app);
    }

    /// Draws what the core says, where it differs from what is drawn.
    fn refresh(&self, app: &AppHandle) -> tauri::Result<()> {
        let (notices, new) = match self.core() {
            Some(core) => (core.notices(), core.shown()),
            None => return Ok(()),
        };
        for notice in notices {
            say(app, notice);
        }
        let Some(window) = app.get_webview_window(WINDOW) else {
            return Ok(());
        };
        let old = lock(&self.drawn).replace(new.clone());
        let old = old.as_ref();
        if old.is_none_or(|o| o.title != new.title) {
            window.set_title(&title(&new.title))?;
        }
        lock(&self.engines).draw(app, menus::engine_menu(&new))?;
        if let Some((tray, menu)) = &mut *lock(&self.tray) {
            menu.draw(app, menus::tray_menu(&new))?;
            if old.is_none_or(|o| o.summary != new.summary) {
                tray.set_tooltip(Some(format!("Anyway: {}", clean(&new.summary, 80))))?;
            }
            if old.is_none_or(|o| o.problem != new.problem) {
                let icon = Some(icon(new.problem)?);
                #[cfg(target_os = "macos")]
                tray.set_icon_templated(icon)?;
                #[cfg(not(target_os = "macos"))]
                tray.set_icon(icon)?;
            }
        }
        if old.is_none_or(|o| o.view != new.view) && !self.picking.load(Ordering::SeqCst) {
            self.go(&window, &new.view)?;
        }
        self.draw_own(&window);
        Ok(())
    }

    /// From the app's own page to the engine's page it should show.
    fn back(&self, app: &AppHandle) -> tauri::Result<()> {
        let view = lock(&self.drawn).as_ref().map(|s| s.view.clone());
        let (Some(w), Some(view @ View::Page { .. })) = (app.get_webview_window(WINDOW), view)
        else {
            return Ok(());
        };
        let stays = self.picking.load(Ordering::SeqCst) || self.stuck.load(Ordering::SeqCst);
        if stays || !lock(&self.guard).on_own_page() {
            return Ok(());
        }
        self.go(&w, &view)
    }

    /// Takes the window to what `view` is about.
    fn go(&self, window: &WebviewWindow, view: &View) -> tauri::Result<()> {
        let to = {
            let mut guard = lock(&self.guard);
            let page = match view {
                View::Page { url, .. } => guard.go_page(url),
                View::Say { .. } => None,
            };
            match page {
                Some(page) => page,
                // The own page is there already, and is told what is new.
                None if guard.on_own_page() => return Ok(()),
                None => guard.go_own(),
            }
        };
        self.own_ready.store(false, Ordering::SeqCst);
        self.stuck.store(false, Ordering::SeqCst);
        lock(&self.error).clear();
        let way = self.way.fetch_add(1, Ordering::SeqCst) + 1;
        left_soon(window.app_handle(), way);
        window.navigate(to)
    }

    /// Whether the window is still on its way number `way`.
    fn on_way(&self, way: u64) -> bool {
        self.way.load(Ordering::SeqCst) == way && !lock(&self.guard).has_arrived()
    }

    /// The list of engines, asked for by the person.
    fn pick(&self, window: &WebviewWindow) -> tauri::Result<()> {
        self.picking.store(true, Ordering::SeqCst);
        self.go(window, &nothing().view)?;
        self.draw_own(window);
        Ok(())
    }

    /// Tells the app's own page what to show, when it is the one in the window.
    fn draw_own(&self, window: &WebviewWindow) {
        if !self.own_ready.load(Ordering::SeqCst) {
            return;
        }
        let drawn = lock(&self.drawn);
        let Some(shown) = &*drawn else { return };
        let (heading, lines, offer) = match &shown.view {
            View::Say {
                heading,
                lines,
                offer,
            } => (heading.as_str(), lines.clone(), offer.clone()),
            View::Page { .. } if self.picking.load(Ordering::SeqCst) => {
                (words::CHOOSE, Vec::new(), None)
            }
            View::Page { .. } if self.stuck.load(Ordering::SeqCst) => {
                (words::PAGE_STUCK, Vec::new(), None)
            }
            View::Page { .. } => ("", Vec::new(), None),
        };
        let engines: Vec<_> = shown
            .engines
            .iter()
            .map(|e| {
                let here = if e.here { format!(" ({})", words::HERE) } else { String::new() };
                let name = format!("{}{here}", words::name(&e.name));
                serde_json::json!({ "id": e.id, "name": name, "state": clean(&e.state, 80), "ok": e.ok, "forget": !e.answers })
            })
            .collect();
        let state = serde_json::json!({
            "heading": heading,
            "address": words::ADDRESS_OF,
            "lines": lines,
            "offer": offer.map(|(id, words)| serde_json::json!({ "id": id, "words": words })),
            "engines": engines,
            "gap": shown.gap,
            "answered": shown.answered,
            "trouble": shown.trouble,
            "error": *lock(&self.error),
            "forget": {
                "lost": lost(shown),
                "all": words::FORGET_LOST,
                "ask": words::forget_ask(lost(shown)),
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
            eprintln!("the window's place is not kept: {e}");
        }
    }
}

/// How many engines do not answer.
fn lost(shown: &Shown) -> usize {
    shown.engines.iter().filter(|e| !e.answers).count()
}

fn title(of: &str) -> String {
    let of = clean(of, 80);
    let mut parts = vec![TRIAL, &of, words::APP];
    parts.retain(|p| !p.is_empty());
    parts.dedup();
    parts.join(" \u{2013} ")
}

fn say(app: &AppHandle, notice: Notice) {
    let to = app.clone();
    notify::show(notice, &app.config().identifier, move || {
        let app = to.clone();
        let _ = to.run_on_main_thread(move || open(&app));
    });
}

fn window_event(app: &AppHandle, event: &WindowEvent) {
    let Some(shell) = app.try_state::<Shell>() else {
        return;
    };
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            close(app);
        }
        WindowEvent::Destroyed => renew_soon(app),
        WindowEvent::Focused(false) => shell.keep_place(app),
        _ => {}
    }
}

/// Brings the window to the front, wherever it was.
fn open(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(WINDOW) {
        said("window", w.show());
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
                return;
            }
            said("window", w.minimize());
            if !shell.explained.swap(true, Ordering::SeqCst) {
                say(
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
        Act::Choose(id) => {
            shell.ask(app, Ask::Choose(id));
            open(app);
        }
        Act::Other => {
            open(app);
            said("own page", shell.pick(&w));
        }
        Act::Reload => {
            // By its address, so that a page that failed to load is loaded, and not its error.
            let view = lock(&shell.drawn).as_ref().map(|s| s.view.clone());
            if let Some(view @ View::Page { .. }) = view {
                said("reload", shell.go(&w, &view));
            }
        }
        Act::Browser => {
            if let Some(View::Page { url, .. }) = lock(&shell.drawn).as_ref().map(|s| &s.view)
                && let Some(url) = Url::parse(url).ok().filter(|u| u.scheme() == "http")
            {
                browse(app, &url);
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
            if let Ok(url) = Url::parse(env!("CARGO_PKG_REPOSITORY")) {
                browse(app, &url);
            }
        }
        Act::Quit => app.exit(0),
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
        .tooltip("Anyway")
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
        if name == "Engine" {
            engines = Some(menu);
        }
    }
    let engines = engines.map_or_else(|| Submenu::new(app, "Engine", true).map(Live::new), Ok)?;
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
        System::About => P::about(app, Some("About Anyway"), None),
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
