// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Stands in for the app core in the shell's own tests (feature `fake-core`, never in a release): it
//! shows what the file named by `ANYWAY_FAKE_CORE` says, read again when it changes, and prints
//! what it is asked for.
#![allow(clippy::print_stderr, clippy::print_stdout)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::core::{Changed, Core, Engine, Notice, Shown, View, nothing, words};

/// The file, as JSON.
#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct Script {
    title: String,
    summary: String,
    problem: bool,
    engines: Vec<ScriptEngine>,
    /// An engine's page and its visit; None: `say`.
    page: Option<(String, u64)>,
    /// The heading, then the lines.
    say: Vec<String>,
    offer: Option<(String, String)>,
    gap: Option<String>,
    answered: Option<String>,
    trouble: Option<String>,
    brief: Option<String>,
    clocks: Option<anyway_route_app::desktop::ClockPage>,
    /// Title and body, sent once each time the file is read.
    notices: Vec<(String, String)>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct ScriptEngine {
    id: String,
    name: String,
    state: String,
    ok: bool,
    answers: bool,
    chosen: bool,
    own: bool,
    here: bool,
}

impl Script {
    fn shown(self) -> Shown {
        let engine = |e: ScriptEngine| Engine {
            id: e.id,
            listed: words::listed(&e.name, e.here, None),
            name: e.name,
            state: e.state,
            ok: e.ok,
            answers: e.answers,
            chosen: e.chosen,
            own: e.own,
            here: e.here,
        };
        let engines: Vec<Engine> = self.engines.into_iter().map(engine).collect();
        let chosen = engines.iter().find(|e| e.chosen);
        let view = match self.page {
            Some((url, visit)) => View::Page {
                engine: chosen.map(|e| e.id.clone()).unwrap_or_default(),
                url,
                visit,
            },
            None => View::Say {
                heading: self.say.first().cloned().unwrap_or_default(),
                lines: self.say.into_iter().skip(1).collect(),
                offer: self.offer,
            },
        };
        Shown {
            title: self.title,
            summary: self.summary,
            problem: self.problem,
            engines,
            view,
            gap: self.gap,
            answered: self.answered,
            trouble: self.trouble,
            brief: self.brief.map(|b| &*b.leak()),
            clocks: self.clocks,
        }
    }
}

pub struct Fake {
    state: Arc<Mutex<(Shown, Vec<Notice>)>>,
    changed: Changed,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Fake {
    /// `ANYWAY_FAKE_START`: the seconds it takes, and how often it fails first ("3 1").
    pub fn start(engine: Option<String>, changed: Changed) -> Result<Fake, String> {
        static FAILED: AtomicU32 = AtomicU32::new(0);
        let how = std::env::var("ANYWAY_FAKE_START").unwrap_or_default();
        let mut how = how.split(' ').map(|n| n.parse().unwrap_or(0));
        let (takes, fails) = (how.next().unwrap_or(0), how.next().unwrap_or(0));
        std::thread::sleep(Duration::from_secs(takes.into()));
        if FAILED.fetch_add(1, Ordering::SeqCst) < fails {
            return Err("The app cannot start: the disk does not answer".into());
        }
        let fake = Fake {
            state: Arc::new(Mutex::new((nothing(), Vec::new()))),
            changed,
        };
        if let Some(address) = engine {
            let _ = fake.choose_address(&address);
        }
        if let Some(path) = std::env::var_os("ANYWAY_FAKE_CORE") {
            fake.follow(path.into());
        }
        Ok(fake)
    }

    fn follow(&self, path: PathBuf) {
        let (state, changed) = (self.state.clone(), self.changed.clone());
        std::thread::spawn(move || {
            let mut last = String::new();
            loop {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                if text != last {
                    match serde_json::from_str::<Script>(&text) {
                        Ok(mut s) => {
                            let due = std::mem::take(&mut s.notices);
                            let due = due.into_iter().map(|(title, body)| Notice { title, body });
                            let mut state = lock(&state);
                            state.1.extend(due);
                            state.0 = s.shown();
                            drop(state);
                            changed();
                        }
                        Err(e) => eprintln!("{}: {e}", path.display()),
                    }
                    last = text;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
    }
}

impl Core for Fake {
    fn shown(&self) -> Shown {
        lock(&self.state).0.clone()
    }

    fn choose(&self, id: &str) {
        println!("fake core: choose {id}");
        for e in &mut lock(&self.state).0.engines {
            e.chosen = e.id == id;
        }
        (self.changed)();
    }

    fn choose_address(&self, address: &str) -> Result<(), String> {
        println!("fake core: address {address}");
        if address.parse::<std::net::SocketAddr>().is_err() {
            return Err("That is no address.".into());
        }
        lock(&self.state).0.view = View::Page {
            engine: address.into(),
            url: format!("http://{address}/"),
            visit: 0,
        };
        (self.changed)();
        Ok(())
    }

    fn forget(&self, id: &str) {
        println!("fake core: forget {id}");
    }

    fn forget_lost(&self, ids: &[String]) {
        println!("fake core: forget {}", ids.join(" "));
    }

    fn show_clocks(&self, show: bool) {
        println!("fake core: clocks {show}");
    }

    fn notices(&self) -> Vec<Notice> {
        std::mem::take(&mut lock(&self.state).1)
    }
}
