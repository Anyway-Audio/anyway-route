// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The saved sets in an app. What the screen says and does is the core's
//! ([`anyway_route_core::view::sets::panel`]), the same as on the routing page; this reads the
//! engines' lists and sets, and writes a change to all that keep them.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use anyway_control_face::wire::SetEntry;
use anyway_route_core::ident::{hex, random_u64};
use anyway_route_core::view::sets::panel::Panel;
use serde_json::Value;

use crate::api::CoreError;
use crate::control::Control;
use crate::take::Lock;
use crate::{awake, RouteView};

/// The most of a file of sets: sixty-four of the largest size there is.
pub const FILE_MOST: usize = 16 * 1024 * 1024;

/// How often the lists are read again in one go, where they change meanwhile.
const ROUNDS: usize = 4;

/// What was read of one engine: on which connection, and at which of its news.
#[derive(Clone, Copy, PartialEq)]
struct ReadAt {
    conn: u64,
    news: u64,
}

/// The sets of one app.
#[derive(Default)]
pub struct Sets {
    panel: Mutex<Panel>,
    read: Mutex<BTreeMap<String, ReadAt>>,
    /// Those that keep none, by the connection they said so on.
    without: Mutex<BTreeMap<String, u64>>,
    /// One reading or writing at a time. Taken before the others.
    turn: Mutex<()>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Sets {
    fn keepers(&self, control: &Control) -> Vec<(String, ReadAt)> {
        let without = held(&self.without);
        let all = control.set_keepers().into_iter();
        let all = all.filter(|(id, conn, _)| without.get(id) != Some(conn));
        all.map(|(id, conn, news)| (id, ReadAt { conn, news }))
            .collect()
    }

    /// The set of ID `hex`, where it was read.
    pub fn set(&self, hex: &str) -> Option<SetEntry> {
        held(&self.panel).set(hex).cloned()
    }

    /// What the screen draws, or a recall: the panel's `list`, `one`, `making`, `loading` and
    /// `recall`, with its arguments. Nothing is asked of any engine.
    pub fn say(
        &self,
        control: &Control,
        lock: &Lock,
        view: &RouteView,
        what: &str,
        arg: &str,
    ) -> String {
        let there = self.keepers(control);
        let mut panel = held(&self.panel);
        let there: Vec<String> = there.into_iter().map(|k| k.0).collect();
        panel.book().only(&there);
        lock.sets(&mut panel, view, what, arg)
    }

    /// Reads what is new of the engines' sets; with `sync`, has every engine keep all of them.
    /// Waits for the engines. Whether anything was read.
    pub fn read(&self, control: &Control, lock: &Lock, view: &RouteView, sync: bool) -> bool {
        let _turn = held(&self.turn);
        self.read_in_turn(control, lock, view, sync)
    }

    fn read_in_turn(&self, control: &Control, lock: &Lock, view: &RouteView, sync: bool) -> bool {
        let mut any = false;
        for _ in 0..ROUNDS {
            let there = self.keepers(control);
            held(&self.read).retain(|id, _| there.iter().any(|k| k.0 == *id));
            let due = |k: &&(String, ReadAt)| held(&self.read).get(&k.0) != Some(&k.1);
            let due: Vec<_> = there.iter().filter(due).collect();
            // One that did not answer is no news: the screen reads again at each change, and would
            // ask it without end.
            any |= std::thread::scope(|s| {
                let ask = |(id, at): &(String, ReadAt)| match control.sets_of(id) {
                    Ok(Some(heads)) => {
                        held(&self.panel).book().listed(id, heads);
                        held(&self.read).insert(id.clone(), *at);
                        true
                    }
                    Ok(None) => {
                        held(&self.without).insert(id.clone(), at.conn);
                        true
                    }
                    Err(_) => false,
                };
                let all: Vec<_> = due.into_iter().map(|d| s.spawn(move || ask(d))).collect();
                let answered = |t: std::thread::ScopedJoinHandle<bool>| t.join().unwrap_or(false);
                all.into_iter().map(answered).fold(false, |a, b| a | b)
            });
            loop {
                let next = held(&self.panel).book().wants();
                let Some((engine, id, edit)) = next else {
                    break;
                };
                let set = control.set_of(&engine, id);
                held(&self.panel).book().read(&engine, edit, set);
                any = true;
            }
            let there = self.keepers(control);
            let read = held(&self.read).clone();
            if !sync || !there.iter().all(|(id, at)| read.get(id) == Some(at)) {
                break;
            }
            let said = self.say(control, lock, view, "sync", &drawn("{}"));
            if engines(&said) == 0 || self.write(control).is_some() {
                break;
            }
            any = true;
        }
        any
    }

    /// Writes what the panel has made ready. Why not, where an engine refused.
    fn write(&self, control: &Control) -> Option<String> {
        let puts = held(&self.panel).puts().to_vec();
        let all = control.snapshot();
        let name = |id: &str| {
            let d = all.iter().find(|d| d.id == id);
            d.map_or(id.to_string(), |d| d.name.clone())
        };
        let one = |p: &anyway_route_core::view::sets::book::Put| {
            let made = control.put_set(&p.engine, &p.set);
            // Read again, whatever it said.
            held(&self.read).remove(&p.engine);
            let why = match made {
                Ok(()) => return None,
                Err(CoreError::Refused { reason }) => reason,
                Err(_) => "not reachable".to_string(),
            };
            Some([&name(&p.engine), ": ", &why].concat())
        };
        let one = &one;
        let mut why: Vec<String> = std::thread::scope(|s| {
            let all: Vec<_> = puts.iter().map(|p| s.spawn(move || one(p))).collect();
            let all = all.into_iter().filter_map(|t| t.join().ok());
            all.flatten().collect()
        });
        why.sort();
        why.dedup();
        (!why.is_empty()).then(|| why.join(" · "))
    }

    /// Changes the sets: the panel's `save`, `over`, `rename`, `protect`, `delete`, `undo` and
    /// `load`, written to every engine that keeps sets. As JSON: `said`, for the line, and `id`, the
    /// set's; `ask`, a question to say yes to (`over` in the arguments); or `error`. Waits for the
    /// engines.
    pub fn change(
        &self,
        control: &Control,
        lock: &Lock,
        view: &RouteView,
        what: &str,
        arg: &str,
    ) -> String {
        let _turn = held(&self.turn);
        let answer = self.say(control, lock, view, what, &drawn(arg));
        let mut said: Value = serde_json::from_str(&answer).unwrap_or(Value::Null);
        if said["engines"].is_null() {
            return answer;
        }
        if let (Some(why), Some(done)) = (self.write(control), said["said"].as_str()) {
            said["said"] = [done, " · ", &why].concat().into();
        }
        self.read_in_turn(control, lock, view, false);
        said.to_string()
    }

    /// All sets, as a file.
    pub fn file(&self) -> Vec<u8> {
        held(&self.panel).bytes("file", "", &[])
    }

    /// Opens a file of sets, to be looked at (`loading`) and loaded; false: it is none.
    pub fn open(&self, bytes: &[u8]) -> bool {
        bytes.len() <= FILE_MOST && held(&self.panel).bytes("open", "", bytes) == [1]
    }
}

/// `arg`, with the time and the ID that a change needs.
fn drawn(arg: &str) -> String {
    let mut v: Value = serde_json::from_str(arg).unwrap_or(Value::Null);
    if !v.is_object() {
        v = Value::Object(Default::default());
    }
    let seed = u128::from(random_u64()) << 64 | u128::from(random_u64());
    v["seed"] = hex(&seed.to_be_bytes()).into();
    v["at"] = awake::wall_ms().into();
    v.to_string()
}

fn engines(said: &str) -> usize {
    let v: Value = serde_json::from_str(said).unwrap_or(Value::Null);
    v["engines"].as_array().map_or(0, Vec::len)
}
