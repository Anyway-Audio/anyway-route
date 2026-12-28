// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The desktop app's object against real engine faces on loopback.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyway_route_app::desktop::{App, Config, Engine, Notice, Options, Shown, View};
use anyway_route_app::history::EventKind;
use anyway_route_core::control::{self, Clock, Listen};
use anyway_route_core::core::{lock, Core, Identity, NewPatch};
use anyway_route_core::send_state::SendRules;
use anyway_route_core::store::{Mode, Store};

struct Folder(PathBuf);

impl Folder {
    fn new(tag: &str) -> Folder {
        let d = std::env::temp_dir().join(format!("anyway-desktop-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Folder(d)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An engine's page, as far as this goes: a server that says it is there. Dropped, it is not.
struct Page {
    port: u16,
    stop: Arc<AtomicBool>,
}

impl Page {
    fn serve() -> Page {
        Page::serve_at(0)
    }

    fn serve_at(port: u16) -> Page {
        Page::saying("200 OK", port)
    }

    /// One that answers with this status.
    fn saying(status: &'static str, port: u16) -> Page {
        use std::io::{Read, Write};
        // The one before it on this port lets go of it on its own thread.
        let bind = || std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port));
        let listener = (0..100).find_map(|_| {
            let bound = bind().ok();
            if bound.is_none() {
                std::thread::sleep(Duration::from_millis(20));
            }
            bound
        });
        let listener = listener.expect("the port is free within 2 s");
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        std::thread::spawn(move || {
            while let Ok((mut c, _)) = listener.accept() {
                if stopping.load(Ordering::SeqCst) {
                    return;
                }
                let _ = c.read(&mut [0; 512]);
                let said = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n");
                let _ = c.write_all(said.as_bytes());
            }
        });
        Page { port, stop }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
    }
}

/// An engine's face on loopback; dropped, it is gone.
struct Face {
    page: Option<Page>,
    _folder: Folder,
    port: u16,
    runtime: Option<tokio::runtime::Runtime>,
    stop: Arc<AtomicBool>,
}

impl Face {
    /// `aid`: the last byte of its device ID; 0: it says none.
    fn serve(name: &str, aid: u8, port: u16) -> Face {
        Face::serve_run(name, aid, port, None)
    }

    /// `run`: which run of the program it says it is (GetInstance).
    fn serve_run(name: &str, aid: u8, port: u16, run: Option<u8>) -> Face {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = Folder::new(&format!("engine-{n}"));
        let core = Arc::new(Mutex::new(Core::open_with(
            Store::at(folder.0.join("patch.toml")).with_mode(Mode::Normal),
            None,
            NewPatch {
                card: None,
                name: name.into(),
                device: None,
                outputs: vec!["L".into()],
                input_device: None,
                inputs: vec!["Mic".into()],
                send_name: name.into(),
            },
            SendRules::default(),
            true,
            0,
            1_000,
        )));
        // The address it gives is another's: only the port is taken from it.
        let page = Page::serve();
        let said = format!("http://198.51.100.1:{}/", page.port);
        lock(&core).set_web_url(said);
        let start = Instant::now();
        let clock: Clock = Arc::new(move || {
            let ms = start.elapsed().as_millis() as u64;
            (ms, 1_000 + ms)
        });
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let listen = Listen {
            tcp: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            web: None,
            core_web: None,
        };
        let served = runtime
            .block_on(control::serve_on(
                control::build(core.clone(), clock),
                listen,
            ))
            .expect("the face binds on loopback");
        if let Some(run) = run {
            lock(&core).set_instance([run; 16]);
        }
        // After it was built: its objects are an engine's whatever the capabilities say.
        if aid != 0 {
            let mut id = [0x5a; 16];
            id[15] = aid;
            lock(&core).set_identity(Identity { aid: id, caps: 0 });
        }
        let port = served.server.bound()[0].addr.port();
        runtime.spawn(served.server.run());
        let stop = Arc::new(AtomicBool::new(false));
        let (notify, stopping) = (served.notify, stop.clone());
        std::thread::spawn(move || {
            while !stopping.load(Ordering::Relaxed) {
                notify();
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        Face {
            page: Some(page),
            _folder: folder,
            port,
            runtime: Some(runtime),
            stop,
        }
    }

    fn at(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    /// Where its page is.
    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.page.as_ref().unwrap().port)
    }

    fn gone(mut self) -> u16 {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_timeout(Duration::from_secs(1));
        }
        self.port
    }
}

impl Drop for Face {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_background();
        }
    }
}

fn start(dir: &Folder, engine: Option<String>, own_port: Option<u16>) -> App {
    App::start_with(
        Config {
            state_dir: dir.0.clone(),
            engine,
            loopback: true,
        },
        Arc::new(|| {}),
        Options {
            search: false,
            own_port,
            ..Options::default()
        },
    )
    .unwrap()
}

fn until(app: &App, what: &str, mut f: impl FnMut(&Shown) -> bool) -> Shown {
    let start = Instant::now();
    loop {
        let shown = app.shown();
        if f(&shown) {
            return shown;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "{what}: {shown:#?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Another controller names the engine.
fn rename(face: &Face, name: &str) {
    use anyway_control_client::generated::calls::oca_device_manager::set_device_name;
    use anyway_control_client::Caller as _;
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let to = anyway_control_net::controller::connect_tcp(face.at(), Default::default());
        let client = to.await.unwrap();
        client.call(set_device_name(1, name.into())).await.unwrap();
        client.close();
    });
}

fn page(s: &Shown) -> Option<(&str, u64)> {
    match &s.view {
        View::Page { url, visit, .. } => Some((url, *visit)),
        View::Say { .. } => None,
    }
}

fn say(s: &Shown) -> (String, Vec<String>, Option<(String, String)>) {
    let plain = |s: &String| s.replace(['\u{2068}', '\u{2069}'], "");
    match &s.view {
        View::Page { url, .. } => panic!("a page: {url}"),
        View::Say {
            heading,
            lines,
            offer,
        } => (
            plain(heading),
            lines.iter().map(plain).collect(),
            offer.as_ref().map(|(id, b)| (id.clone(), plain(b))),
        ),
    }
}

/// A build as it is given out holds no engine that is not there.
#[test]
fn nothing_there_is_said_as_that() {
    let dir = Folder::new("nothing");
    let app = start(&dir, None, None);
    let s = app.shown();
    assert_eq!(s.engines, []);
    assert_eq!(
        (s.title.as_str(), s.summary.as_str()),
        ("Anyway", "Looking for engines")
    );
    assert!(!s.problem);
    assert_eq!(say(&s).0, "Looking for engines");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(app.shown(), s);
    assert_eq!(app.notices(), []);
}

#[test]
fn this_computers_own_engine_is_found_and_shown_with_nothing_chosen() {
    let dir = Folder::new("own");
    let face = Face::serve("Desk", 1, 0);
    let app = start(&dir, None, Some(face.port));
    let s = until(&app, "its page", |s| page(s).is_some());
    // The address connected to, never the one it says; only the port is its word.
    let url = format!("http://127.0.0.1:{}/", face.page.as_ref().unwrap().port);
    assert_eq!(page(&s).unwrap().0, url);
    assert_eq!(s.title, "Desk");
    assert_eq!(s.summary, "1 engine, well");
    let id = format!("{}01", "5a".repeat(15));
    assert_eq!(
        s.engines,
        [Engine {
            id,
            name: "Desk".into(),
            listed: "Desk (this computer)".into(),
            state: "ok".into(),
            ok: true,
            answers: true,
            chosen: true,
            own: false,
            here: true,
        }]
    );
}

#[test]
fn an_engine_typed_is_remembered_and_its_loss_and_return_are_told_once() {
    let dir = Folder::new("typed");
    let face = Face::serve("Desk", 1, 0);
    let app = start(&dir, Some(face.at()), None);
    let s = until(&app, "its page", |s| page(s).is_some());
    assert!(s.engines[0].own && s.engines[0].chosen);
    let first = page(&s).unwrap().1;
    // Started again, with nothing typed.
    app.stop();
    let app = start(&dir, None, None);
    until(&app, "its page again", |s| page(s).is_some());
    let (port, went) = (face.gone(), Instant::now());
    let s = until(&app, "lost", |s| page(s).is_none());
    let (heading, lines, offer) = say(&s);
    assert_eq!(heading, "Desk does not answer");
    assert!(lines[0].starts_with("Since "), "{lines:?}");
    assert_eq!(offer, None);
    assert_eq!(s.summary, "1 engine, 1 does not answer");
    assert!(s.problem && !s.engines[0].ok);
    let mut told: Vec<Notice> = Vec::new();
    until(&app, "told", |_| {
        told.extend(app.notices());
        !told.is_empty()
    });
    // Right after the start, too.
    let took = went.elapsed();
    assert!(took < Duration::from_secs(6), "told after {took:?}");
    let face = Face::serve("Desk", 1, port);
    until(&app, "back", |s| page(s).is_some_and(|p| p.1 != first));
    until(&app, "told of it", |_| {
        told.extend(app.notices());
        told.len() >= 2
    });
    let titles: Vec<&str> = told.iter().map(|n| n.title.as_str()).collect();
    assert_eq!(titles, ["Desk does not answer", "Desk is back"]);
    let kinds: Vec<EventKind> = app.history(3).iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [EventKind::Back, EventKind::Lost, EventKind::Found]);
    drop(face);
}

/// Another engine has the chosen one's address now: its page is not shown, it is offered.
#[test]
fn another_engine_at_the_address_is_offered_and_never_shown_by_itself() {
    let dir = Folder::new("another");
    let face = Face::serve("Desk", 1, 0);
    let app = start(&dir, Some(face.at()), None);
    until(&app, "its page", |s| page(s).is_some());
    let port = face.gone();
    let face = Face::serve("Lobby", 2, port);
    let s = until(&app, "said", |s| {
        assert!(page(s).is_none_or(|_| s.title == "Desk"), "{s:?}");
        matches!(&s.view, View::Say { offer: Some(_), .. })
    });
    let (heading, lines, offer) = say(&s);
    assert_eq!(heading, format!("Another device answers at {}", face.at()));
    assert_eq!(lines, ["It is Lobby; it was Desk."]);
    let (id, button) = offer.unwrap();
    assert_eq!(button, "Use Lobby");
    assert_eq!(s.title, "Desk");
    app.choose(&id);
    let s = until(&app, "the other's page", |s| page(s).is_some());
    assert_eq!(s.title, "Lobby");
    // And it is the one from then on.
    app.stop();
    let app = start(&dir, None, None);
    let s = until(&app, "its page again", |s| page(s).is_some());
    assert_eq!(s.title, "Lobby");
}

/// The window went to this computer's own engine by itself: that one is the one chosen from then
/// on. Lost, it is said by name; another device at its address is offered, never opened.
#[test]
fn an_engine_the_window_went_to_by_itself_is_the_one_chosen() {
    let dir = Folder::new("by-itself");
    let face = Face::serve("Desk", 1, 0);
    let app = start(&dir, None, Some(face.port));
    until(&app, "its page", |s| page(s).is_some());
    let port = face.gone();
    let s = until(&app, "lost", |s| page(s).is_none());
    let (heading, lines, _) = say(&s);
    assert_eq!(
        (s.title.as_str(), heading.as_str()),
        ("Desk", "Desk does not answer")
    );
    assert!(lines[0].starts_with("Since "), "{lines:?}");
    let face = Face::serve("Stranger", 2, port);
    let s = until(&app, "the other is there", |s| {
        assert!(page(s).is_none(), "opened by itself: {s:?}");
        matches!(&s.view, View::Say { offer: Some(_), .. })
    });
    let (heading, lines, offer) = say(&s);
    assert_eq!(heading, format!("Another device answers at {}", face.at()));
    assert_eq!(lines, ["It is Stranger; it was Desk."]);
    // Nor after a start.
    app.stop();
    let app = start(&dir, None, Some(port));
    let s = until(&app, "said again", |s| {
        assert!(page(s).is_none(), "opened by itself: {s:?}");
        matches!(&s.view, View::Say { offer: Some(_), .. })
    });
    assert_eq!(s.title, "Desk");
    app.choose(&offer.unwrap().0);
    let s = until(&app, "its page", |s| page(s).is_some());
    assert_eq!(s.title, "Stranger");
}

/// Two that say no device ID, one after the other at one address, are two devices.
#[test]
fn one_with_no_device_id_is_not_taken_for_another() {
    let dir = Folder::new("no-id");
    let face = Face::serve("Old desk", 0, 0);
    let app = start(&dir, Some(face.at()), None);
    until(&app, "its page", |s| page(s).is_some());
    // Renamed while it is connected: it is the same one.
    rename(&face, "Old desk 2");
    let s = until(&app, "its new name", |s| s.title == "Old desk 2");
    assert!(page(&s).is_some(), "{s:?}");
    assert_eq!(s.engines.len(), 1);
    let port = face.gone();
    until(&app, "lost", |s| page(s).is_none());
    let _face = Face::serve("Stranger", 0, port);
    let s = until(&app, "said", |s| {
        assert!(page(s).is_none(), "{s:?}");
        matches!(&s.view, View::Say { offer: Some(_), .. })
    });
    let (heading, _, offer) = say(&s);
    assert!(
        heading.starts_with("Another device answers at"),
        "{heading}"
    );
    app.choose(&offer.unwrap().0);
    let s = until(&app, "its page", |s| page(s).is_some());
    assert_eq!(s.title, "Stranger");
}

#[test]
fn one_chosen_from_the_list_is_kept_and_one_forgotten_is_gone() {
    let dir = Folder::new("choose");
    let (a, b) = (Face::serve("A", 1, 0), Face::serve("B", 2, 0));
    let app = start(&dir, Some(a.at()), Some(b.port));
    let s = until(&app, "both", |s| {
        s.engines.len() == 2 && s.engines.iter().all(|e| e.ok)
    });
    assert_eq!((s.title.as_str(), s.engines[1].own), ("A", false));
    app.choose(&s.engines[1].id);
    let s = until(&app, "the other", |s| s.title == "B" && page(s).is_some());
    assert!(s.engines[1].own && !s.engines[0].chosen);
    app.forget(&s.engines[0].id);
    let s = until(&app, "one", |s| s.engines.len() == 1);
    assert_eq!(s.title, "B");
}

/// One only found, not added: silent, it is still the one it was, once in the list.
#[test]
fn one_only_found_that_is_lost_is_listed_once() {
    let dir = Folder::new("found-lost");
    let face = Face::serve("Desk", 1, 0);
    let app = start(&dir, None, Some(face.port));
    let s = until(&app, "its page", |s| page(s).is_some());
    let id = s.engines[0].id.clone();
    let port = face.gone();
    until(&app, "lost", |s| s.summary == "1 engine, 1 does not answer");
    for _ in 0..50 {
        let s = app.shown();
        assert_eq!((s.engines.len(), &s.engines[0].id), (1, &id), "{s:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
    let _face = Face::serve("Desk", 1, port);
    let s = until(&app, "back", |s| s.engines[0].ok);
    assert_eq!(s.engines.len(), 1);
}

#[test]
fn the_time_the_app_was_closed_is_said() {
    let dir = Folder::new("gap");
    start(&dir, None, None).stop();
    assert_eq!(
        start(&dir, None, None).shown().gap,
        None,
        "closed for a moment"
    );
    // As if it had been closed an hour ago.
    let file = dir.0.join(anyway_route_app::awake::FILE);
    let then = anyway_route_app::awake::wall_ms() - 3_600_000;
    std::fs::write(&file, format!("{then:020}\n")).unwrap();
    let app = start(&dir, None, None);
    let gap = app.shown().gap.expect("said");
    assert!(
        gap.starts_with("Anyway did not watch the engines "),
        "{gap}"
    );
    assert!(gap.ends_with(". The app was closed."), "{gap}");
    assert_eq!(app.history(1)[0].from, then);
    // Still said after another start.
    app.stop();
    assert_eq!(start(&dir, None, None).shown().gap, Some(gap));
}

/// The shell's UI thread may be anything, an async runtime's too, and `changed` may let go of
/// the app.
#[test]
fn it_is_driven_from_inside_a_runtime_and_let_go_of_inside_its_own_call() {
    let dir = Folder::new("runtime");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let face = Face::serve("Desk", 1, 0);
    let slot: Arc<Mutex<Option<App>>> = Arc::default();
    let calls = Arc::new(AtomicUsize::new(0));
    rt.block_on(async {
        let (last, called) = (slot.clone(), calls.clone());
        let app = App::start_with(
            Config {
                state_dir: dir.0.clone(),
                engine: Some(face.at()),
                loopback: true,
            },
            Arc::new(move || {
                called.fetch_add(1, Ordering::SeqCst);
                drop(last.lock().unwrap().take());
            }),
            Options {
                search: false,
                own_port: None,
                ..Options::default()
            },
        )
        .unwrap();
        *slot.lock().unwrap() = Some(app);
        let start = Instant::now();
        while calls.load(Ordering::SeqCst) == 0 || slot.lock().unwrap().is_some() {
            assert!(start.elapsed() < Duration::from_secs(10));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
}

/// Everything shown and told for `secs`.
fn follow(app: &App, secs: u64) -> (Vec<Shown>, Vec<Notice>) {
    let (start, mut all, mut told) = (Instant::now(), Vec::<Shown>::new(), Vec::new());
    while start.elapsed() < Duration::from_secs(secs) {
        let s = app.shown();
        if all.last() != Some(&s) {
            all.push(s);
        }
        told.extend(app.notices());
        std::thread::sleep(Duration::from_millis(10));
    }
    (all, told)
}

/// Two engines with one device ID, the window on the second one typed, `a`.
fn clones(tag: &str, a: &str, b: &str) -> (Folder, Face, Face, App) {
    let dir = Folder::new(tag);
    let (one, other) = (Face::serve(a, 1, 0), Face::serve(b, 1, 0));
    let app = start(&dir, Some(other.at()), None);
    until(&app, "the first", |s| page(s).is_some());
    app.choose_address(&one.at()).unwrap();
    let url = one.url();
    until(&app, "the one typed", |s| {
        page(s).is_some_and(|p| p.0 == url)
    });
    (dir, one, other, app)
}

/// Review r1 and r2: the clone chosen goes; the other, whatever its name, is not opened.
#[test]
fn the_page_of_a_clone_is_never_opened_by_itself() {
    for (tag, a, b) in [("clone-name", "Desk", "Lobby"), ("clone", "Route", "Route")] {
        let (_dir, one, _other, app) = clones(tag, a, b);
        let url = one.url();
        let (all, _) = follow(&app, 4);
        let on = |s: &Shown| page(s).is_some_and(|p| p.0 == url);
        assert!(all.iter().all(on), "the window flips: {all:#?}");
        // One name and no number: it may be one engine, which is said once.
        let said = all.last().unwrap().engines.iter().filter(|e| !e.ok).count();
        assert_eq!(said, if a == b { 1 } else { 2 });
        let at = one.at();
        one.gone();
        let (all, told) = follow(&app, 7);
        assert!(all
            .iter()
            .all(|s| s.title.starts_with(a) && (page(s).is_none() || on(s))));
        // Two of one name are told apart by the address.
        let gone = match a == b {
            true => format!("{a} at {at} does not answer"),
            false => format!("{a} does not answer"),
        };
        assert!(told.iter().any(|n| n.title == gone), "{told:?}");
    }
}

/// One engine at two addresses, as it says by its instance: one in the list, and the window goes
/// on at the other when the first goes. Two that say two: a clone, not opened.
#[test]
fn an_engine_is_followed_by_the_instance_it_says() {
    for (tag, runs) in [("one-run", [5, 5]), ("two-runs", [5, 6])] {
        let dir = Folder::new(tag);
        let a = Face::serve_run("Desk", 1, 0, Some(runs[0]));
        let b = Face::serve_run("Desk", 1, 0, Some(runs[1]));
        let app = start(&dir, Some(a.at()), Some(b.port));
        until(&app, "its page", |s| page(s).is_some());
        std::thread::sleep(Duration::from_secs(1));
        let one = runs[0] == runs[1];
        assert_eq!(app.shown().engines.len(), if one { 1 } else { 2 });
        let (url_a, url_b) = (a.url(), b.url());
        assert_eq!(page(&app.shown()).unwrap().0, url_a);
        let at = a.at();
        a.gone();
        let (all, told) = follow(&app, 6);
        let last = all.last().unwrap();
        assert_eq!(page(last).map(|p| p.0), one.then_some(url_b.as_str()));
        // Two of one name are told apart by the address.
        let gone = format!("Desk at {at} does not answer");
        let titles: Vec<&str> = told.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(titles, if one { vec![] } else { vec![gone.as_str()] });
    }
}

/// Review r8: the engine chosen is off as the app starts, and its clone answers.
#[test]
fn a_clone_is_not_opened_when_the_one_chosen_is_off_at_the_start() {
    let dir = Folder::new("clone-start");
    let desk = Face::serve("Desk", 1, 0);
    let app = start(&dir, Some(desk.at()), None);
    until(&app, "its page", |s| page(s).is_some());
    app.stop();
    let at = desk.at();
    desk.gone();
    let lobby = Face::serve("Lobby", 1, 0);
    let app = start(&dir, None, Some(lobby.port));
    let (all, _) = follow(&app, 6);
    assert!(all.iter().all(|s| page(s).is_none()), "{all:#?}");
    assert_eq!(all.last().unwrap().title, "Desk");
    let kept = std::fs::read_to_string(dir.0.join("chosen-engine.json")).unwrap();
    assert!(kept.contains(&at), "{kept}");
}

/// Review r3: two that say one ID and no number are listed both, and renamed neither is lost.
#[test]
fn two_of_one_id_renamed_are_not_told_as_lost() {
    let (_dir, a, b, app) = clones("renamed", "Route", "Route");
    follow(&app, 2);
    rename(&a, "Desk");
    std::thread::sleep(Duration::from_millis(150));
    rename(&b, "Desk");
    let (all, told) = follow(&app, 8);
    let lost = |n: &Notice| n.title.contains("does not answer");
    assert!(!told.iter().any(lost), "{told:?}");
    assert_eq!(all.last().unwrap().engines.len(), 2);
}

/// The person typed an address: who answered there is said, and it is that device from then on.
#[test]
fn who_answered_at_the_address_typed_is_said() {
    let dir = Folder::new("answered");
    let face = Face::serve("Desk", 1, 0);
    let app = start(&dir, None, None);
    app.choose_address(&face.at()).unwrap();
    let s = until(&app, "its page", |s| {
        if let View::Say { heading, .. } = &s.view {
            assert!(
                !heading.contains("nother"),
                "none was there before: {heading}"
            );
        }
        page(s).is_some()
    });
    assert_eq!(s.answered, Some(format!("Desk answered at {}.", face.at())));
    // Not under "Desk does not answer", and not again when it is back.
    let at = face.gone();
    let s = until(&app, "lost", |s| page(s).is_none());
    assert_eq!(s.answered, None);
    let face = Face::serve("Desk", 1, at);
    let s = until(&app, "back", |s| page(s).is_some());
    assert_eq!(s.answered, None);
    app.stop();
    let port = face.gone();
    let _face = Face::serve("Lobby", 2, port);
    let app = start(&dir, None, None);
    let s = until(&app, "another", |s| {
        assert!(page(s).is_none(), "{s:?}");
        matches!(&s.view, View::Say { offer: Some(_), .. })
    });
    assert_eq!(s.title, "Desk");
}

/// The engine answers and its page does not (the engine has just started, say): said, and shown
/// once it does.
#[test]
fn a_page_is_shown_only_once_it_answers() {
    let dir = Folder::new("page");
    let mut face = Face::serve("Desk", 1, 0);
    let port = face.page.take().unwrap().port;
    let app = start(&dir, Some(face.at()), None);
    let s = until(&app, "said", |s| {
        assert!(page(s).is_none());
        s.engines.first().is_some_and(|e| e.ok)
    });
    let (heading, _, offer) = say(&s);
    assert_eq!(
        (heading.as_str(), offer),
        ("The page of Desk does not answer yet", None)
    );
    assert!(!s.problem, "the engine is well");
    let _page = Page::serve_at(port);
    until(&app, "its page", |s| page(s).is_some());
}

/// An engine started without its page answers there with 404: that is no page to show.
#[test]
fn an_answer_that_is_no_page_is_never_shown() {
    let dir = Folder::new("no-page");
    let mut face = Face::serve("Desk", 1, 0);
    let port = face.page.take().unwrap().port;
    let none = Page::saying("404 Not Found", port);
    let app = start(&dir, Some(face.at()), None);
    until(&app, "said", |s| {
        assert!(page(s).is_none());
        matches!(&s.view, View::Say { heading, .. } if heading.replace(['\u{2068}', '\u{2069}'], "") == "Desk has no page")
    });
    drop(none);
    let _page = Page::serve_at(port);
    until(&app, "its page", |s| page(s).is_some());
}

#[test]
fn those_that_do_not_answer_are_let_go_of_together() {
    let dir = Folder::new("forget-lost");
    let (stays, one, two) = (
        Face::serve("Stays", 1, 0),
        Face::serve("One", 2, 0),
        Face::serve("Two", 3, 0),
    );
    let app = start(&dir, Some(one.at()), None);
    let named = |s: &Shown, n: usize| s.engines.iter().filter(|e| e.answers).count() == n;
    until(&app, "the first", |s| named(s, 1));
    app.choose_address(&two.at()).unwrap();
    until(&app, "the second", |s| named(s, 2));
    app.choose_address(&stays.at()).unwrap();
    until(&app, "all three", |s| named(s, 3));
    one.gone();
    two.gone();
    let s = until(&app, "two lost", |s| named(s, 1));
    assert_eq!(s.engines.len(), 3);
    assert!(s.engines.iter().all(|e| e.answers == e.ok));
    // One that is on the list but answers is kept.
    let ids: Vec<String> = s.engines.iter().map(|e| e.id.clone()).collect();
    app.forget_lost(&ids);
    let s = until(&app, "one left", |s| s.engines.len() == 1);
    assert!(s.engines[0].name == "Stays" && s.engines[0].answers);
}

/// "Each call returns at once, from any thread": a shell holds one app for all of its threads.
#[test]
fn the_app_is_held_by_any_thread() {
    fn held<T: Send + Sync>() {}
    held::<App>();
}

/// Quit and opened again at once, again and again (review n5): never called a second copy.
#[test]
fn one_started_again_at_once_is_no_second_copy() {
    let dir = Folder::new("again");
    for n in 0..200 {
        let app = start(&dir, None, None);
        assert_eq!(app.shown().trouble, None, "start {n}");
        app.stop();
    }
}

/// The disk hangs (a pipe nobody reads, where the list of devices is written; review n6): what is
/// watched is told in the normal time, a press is carried out, and it is said.
#[cfg(unix)]
#[test]
fn a_disk_that_hangs_keeps_no_loss_back() {
    let dir = Folder::new("hung");
    let (a, b) = (Face::serve("Desk", 1, 0), Face::serve("Lobby", 2, 0));
    let app = start(&dir, Some(a.at()), None);
    until(&app, "its page", |s| page(s).is_some());
    let part = dir
        .0
        .join(anyway_route_app::known::FILE)
        .with_extension("part");
    // The file of that name is there for a moment at each write.
    until(&app, "the pipe", |_| {
        let made = std::process::Command::new("mkfifo").arg(&part).output();
        made.unwrap().status.success()
    });
    app.choose_address(&b.at()).unwrap();
    until(&app, "the other", |s| {
        s.title == "Lobby" && page(s).is_some()
    });
    let went = Instant::now();
    a.gone();
    let mut told = Vec::new();
    until(&app, "told", |_| {
        told.extend(app.notices());
        !told.is_empty()
    });
    assert_eq!(told[0].title, "Desk does not answer");
    assert!(
        went.elapsed() < Duration::from_secs(6),
        "{:?}",
        went.elapsed()
    );
    let s = until(&app, "said", |s| s.trouble.is_some());
    assert!(s
        .trouble
        .unwrap()
        .contains(anyway_route_app::words::DISK_HANGS));
    let stop = Instant::now();
    app.stop();
    assert!(
        stop.elapsed() < Duration::from_millis(2_500),
        "{:?}",
        stop.elapsed()
    );
}

/// The app's own thread is held up for good, in the shell's own call: it ends all the same.
#[test]
fn an_app_that_is_held_up_ends_in_time() {
    let dir = Folder::new("held-up");
    let face = Face::serve("Desk", 1, 0);
    let (called, call) = std::sync::mpsc::channel();
    let (_open, never) = std::sync::mpsc::channel::<()>();
    let never = Mutex::new(never);
    let changed = move || {
        let _ = called.send(());
        let _ = never.lock().unwrap().recv();
    };
    let options = Options {
        search: false,
        own_port: None,
        ..Options::default()
    };
    let config = Config {
        state_dir: dir.0.clone(),
        engine: Some(face.at()),
        loopback: true,
    };
    let app = App::start_with(config, Arc::new(changed), options).unwrap();
    call.recv_timeout(Duration::from_secs(10)).unwrap();
    let (say, said) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        app.stop();
        let _ = say.send(());
    });
    let most = anyway_route_app::desktop::STOP_WAIT + Duration::from_secs(2);
    said.recv_timeout(most).expect("it ends in time");
}

/// The folder does not answer from the start (review n10): that is said, in time.
#[cfg(unix)]
#[test]
fn a_disk_that_hangs_at_the_start_is_said() {
    let dir = Folder::new("hung-start");
    let pipe = dir.0.join(anyway_route_app::history::OLD);
    let made = std::process::Command::new("mkfifo").arg(pipe).status();
    assert!(made.unwrap().success());
    let began = Instant::now();
    let config = Config {
        state_dir: dir.0.clone(),
        ..Config::default()
    };
    let why = App::start(config, Arc::new(|| {})).err().expect("said");
    assert!(why.contains(anyway_route_app::words::DISK_HANGS), "{why}");
    assert!(began.elapsed() < Duration::from_secs(12));
}

/// Real engines that stop and start at random, two of them with one ID (review n11): what is shown
/// is held against what runs. `ANYWAY_ROUNDS` for more.
#[test]
fn real_engines_at_random_are_shown_as_they_are() {
    let dir = Folder::new("real");
    let names = [("Desk", 1u8), ("Lobby", 1), ("Amp", 2)];
    let serve = |i: usize, port| Some(Face::serve(names[i].0, names[i].1, port));
    let mut faces: Vec<Option<Face>> = (0..3).map(|i| serve(i, 0)).collect();
    let at: Vec<String> = faces.iter().flatten().map(Face::at).collect();
    let ports: Vec<u16> = faces.iter().flatten().map(|f| f.port).collect();
    let app = start(&dir, None, None);
    for i in [2, 1, 0] {
        app.choose_address(&at[i]).unwrap();
        until(&app, "its page", |s| {
            s.title == names[i].0 && page(s).is_some()
        });
    }
    let rounds = std::env::var("ANYWAY_ROUNDS").ok();
    let rounds = rounds.and_then(|r| r.parse().ok()).unwrap_or(3);
    let mut dice = 0x9e37_79b9u32;
    for round in 0..rounds {
        for _ in 0..1 + round % 3 {
            dice ^= dice << 13;
            dice ^= dice >> 17;
            dice ^= dice << 5;
            let i = (dice % 3) as usize;
            faces[i] = match faces[i].take() {
                Some(face) => {
                    face.gone();
                    None
                }
                None => serve(i, ports[i]),
            };
        }
        // A try every 10 s at most.
        let url = faces[0].as_ref().map(Face::url);
        let s = until(&app, "as it is", |s| {
            assert_eq!(s.title, "Desk", "round {round}");
            let there = |i: usize| s.engines.iter().find(|e| e.name == names[i].0);
            let each = (0..3).all(|i| there(i).is_some_and(|e| e.answers == faces[i].is_some()));
            each && page(s).map(|p| p.0.to_string()) == url
        });
        assert_eq!(s.engines.len(), 3, "round {round}");
    }
}
