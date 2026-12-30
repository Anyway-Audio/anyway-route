// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Three made-up engines, the second of which is lost and comes back every 20 s, to try a window,
//! a tray and notifications on. **Only with the feature `sample`, and never in a release build**
//! (which does not compile with it).

use super::{Engine, Notice, Shown, View};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

pub(super) struct Fake(Mutex<State>);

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
                    listed: crate::words::listed(name, n == 1, None),
                    state: if off { "does not answer" } else { "ok" }.into(),
                    ok: !off,
                    answers: !off,
                    own: n < 3,
                    here: n == 1,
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
            answered: None,
            trouble: None,
            brief: None,
            clocks: None,
        }
    }
}
