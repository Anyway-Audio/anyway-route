// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The desktop app's one object, [`App`] (feature `desktop`): which engines there are, the one
//! chosen, what its window shows, the notifications due, and the history. The shell (a window,
//! a tray icon, the system's notifications) draws what [`App::shown`] says and hands presses
//! back. It holds no rule and no text of its own.
//!
//! **Any runtime, or none.** `App` has threads of its own and is no `Future`: each call returns
//! at once, from any thread, inside an async runtime or not. `changed` is called from one of
//! its threads, at most ten times a second: post it to the UI thread, then read
//! [`App::shown`] and [`App::notices`] again there.

use std::path::PathBuf;
use std::sync::Arc;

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
}

/// What the window holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    /// The chosen engine's own page. Only while its AES70 connection is up and what answers
    /// there is the engine chosen.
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

/// One notification, to be shown as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

/// The app's core. Dropped, or stopped, it lets go of every engine; their sound goes on.
pub struct App {
    fake: Arc<fake::Fake>,
}

impl App {
    /// Starts it. Err: why it cannot, in a sentence (its folder cannot be written, say).
    pub fn start(config: Config, changed: Arc<dyn Fn() + Send + Sync>) -> Result<App, String> {
        std::fs::create_dir_all(&config.state_dir)
            .map_err(|e| format!("The app's folder cannot be made: {e}"))?;
        Ok(App {
            fake: fake::Fake::start(changed),
        })
    }

    /// What to show now, from memory.
    pub fn shown(&self) -> Shown {
        self.fake.shown()
    }

    /// The window goes to engine `id`: one of [`Shown::engines`], or the one a [`View::Say`]
    /// offers ("yes, take this other device"). Remembered. Nothing for one not there any more.
    pub fn choose(&self, id: &str) {
        self.fake.choose(id);
    }

    /// The window goes to the engine at `text`, as a person typed it: an address or a name, with
    /// a port or without. Err: the sentence to show, nothing done.
    pub fn choose_address(&self, text: &str) -> Result<(), String> {
        if text.trim().is_empty() {
            return Err("Type an address, for example 192.0.2.10".into());
        }
        Ok(())
    }

    /// The notifications due now, each handed over once. Grouping, engines that come and go, and
    /// quiet after the computer woke are settled here: show what comes.
    pub fn notices(&self) -> Vec<Notice> {
        self.fake.notices()
    }

    /// Ends it: what is watched is written down, and every connection closed.
    pub fn stop(self) {}
}

/// Stands in until the inside is there: three engines, the second of which is lost and comes back
/// every 20 s.
mod fake {
    use super::{Engine, Notice, Shown, View};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::Duration;

    pub struct Fake(Mutex<State>);

    struct State {
        chosen: String,
        lost: bool,
        visit: u64,
        notices: Vec<Notice>,
    }

    impl Fake {
        pub fn start(changed: Arc<dyn Fn() + Send + Sync>) -> Arc<Fake> {
            let fake = Arc::new(Fake(Mutex::new(State {
                chosen: "sample-1".into(),
                lost: false,
                visit: 1,
                notices: Vec::new(),
            })));
            let weak = Arc::downgrade(&fake);
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(10));
                let Some(fake) = weak.upgrade() else { return };
                {
                    let mut s = fake.lock();
                    s.lost = !s.lost;
                    s.visit += u64::from(!s.lost);
                    let word = if s.lost { "does not answer" } else { "is back" };
                    s.notices.push(Notice {
                        title: format!("Console {word}"),
                        body: "This is a sample.".into(),
                    });
                }
                changed();
            });
            fake
        }

        fn lock(&self) -> MutexGuard<'_, State> {
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }

        pub fn choose(&self, id: &str) {
            self.lock().chosen = id.to_string();
        }

        pub fn notices(&self) -> Vec<Notice> {
            std::mem::take(&mut self.lock().notices)
        }

        pub fn shown(&self) -> Shown {
            let s = self.lock();
            let names = ["Stagebox A", "Console", "Lobby"];
            let engines: Vec<Engine> = (1..)
                .zip(names)
                .map(|(n, name)| {
                    let id = format!("sample-{n}");
                    let off = s.lost && n == 2;
                    Engine {
                        chosen: id == s.chosen,
                        id,
                        name: name.into(),
                        state: if off { "does not answer" } else { "ok" }.into(),
                        ok: !off,
                        own: n < 3,
                    }
                })
                .collect();
            let chosen = engines.iter().find(|e| e.chosen);
            let view = match chosen {
                Some(e) if e.ok => View::Page {
                    engine: e.id.clone(),
                    url: "http://127.0.0.1:8080/".into(),
                    visit: s.visit,
                },
                Some(e) => View::Say {
                    heading: format!("{} does not answer", e.name),
                    lines: vec!["It is tried again by itself.".into()],
                    offer: None,
                },
                None => View::Say {
                    heading: "Choose an engine".into(),
                    lines: Vec::new(),
                    offer: Some(("sample-1".into(), "Use Stagebox A".into())),
                },
            };
            Shown {
                title: chosen.map_or("Anyway".into(), |e| e.name.clone()),
                summary: if s.lost {
                    "3 engines, 1 does not answer"
                } else {
                    "3 engines, all well"
                }
                .into(),
                problem: s.lost,
                engines,
                view,
                gap: None,
            }
        }
    }
}
