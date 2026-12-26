// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The lock of an app's screen: Locked, a press looks; Edit, a press plans, and TAKE carries all
//! out at once and locks; Direct, each press switches at once. Its rules, its words and its marks
//! are the core's ([`anyway_route_core::view::take`]), the same the routing page follows: this
//! gives them the app's clocks and its view, and says them as JSON. A bad press changes nothing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyway_route_core::view::lock::Mode;
use anyway_route_core::view::take::Take;
use anyway_route_core::view::{display_name, Device, Plan};
use serde_json::{json, Value};

use crate::api::CoreError;
use crate::{awake, words, RouteView};

/// A press on a crossing drawn in another mode than the lock is in by then.
pub const TURNED: &str = "The lock changed as you pressed. Nothing changed; press again.";

/// The lock of one screen (see the module). Held by any thread.
#[derive(Default)]
pub struct Lock {
    take: Mutex<Take>,
    /// Of the view last given: whether any device is connected and answers. TAKE waits while
    /// none does.
    live: AtomicBool,
}

/// Words of the lock with the names in them as the apps show a name: nothing in one can reorder
/// or fake the text around it.
fn shown(words: &str) -> String {
    match words {
        "" => String::new(),
        w => display_name(w),
    }
}

fn mode_word(mode: Mode) -> &'static str {
    match mode {
        Mode::Locked => "locked",
        Mode::Edit => "edit",
        Mode::Direct => "direct",
    }
}

/// When what happened `ago_ms` ago was, by the clock the lock goes by.
fn at(ago_ms: u64) -> u64 {
    awake::steady_ms().saturating_sub(ago_ms)
}

impl Lock {
    /// Locked, as every screen opens.
    pub fn new() -> Arc<Lock> {
        Arc::default()
    }

    fn take(&self) -> MutexGuard<'_, Take> {
        self.take.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// While it is locked nobody need give the [`Lock::beat`]: the time since the last one is no
    /// sleep then.
    fn wake(&self) {
        let mut take = self.take();
        if take.mode() == Mode::Locked {
            take.beat(awake::steady_ms(), awake::wall_ms());
        }
    }

    fn live(&self) -> bool {
        self.live.load(Ordering::Relaxed)
    }

    /// "locked", "edit" or "direct": what a press means now ([`RouteView::tap`]).
    pub fn mode(&self) -> String {
        mode_word(self.take().mode()).to_string()
    }

    /// The lock against `view`, for a draw: `mode`, the button's `word`, `bad` (to be said in red
    /// before anything else), `quiet` (said when nothing else is), `done` (what was found done
    /// already elsewhere: said once), `planned` (edits wait: the button is TAKE, and Cancel is
    /// there), `off` (TAKE takes no press), `failed` (part of the last take was not taken: the
    /// list says which), and `marks`, each marked crossing's `row`, `col`, `kind` ("coming",
    /// "going", "refused") and `words`. Asked for at each change of the devices, and once a second
    /// while it is not locked.
    pub fn state(&self, view: &RouteView) -> String {
        let (now, live) = (awake::steady_ms(), view.live);
        self.live.store(live, Ordering::Relaxed);
        let mut take = self.take();
        take.check(&view.matrix, &view.devices, now, live);
        let s = take.state(&view.matrix, now, live);
        let marks = s.marks.iter().map(
            |[row, col, kind, words]| json!({ "row": row, "col": col, "kind": kind, "words": shown(words) }),
        );
        json!({
            "mode": mode_word(s.mode),
            "word": s.word,
            "bad": shown(&s.bad),
            "quiet": shown(&s.quiet),
            "done": shown(&s.done),
            "planned": s.planned,
            "off": s.off,
            "failed": s.failed,
            "marks": marks.collect::<Vec<Value>>(),
        })
        .to_string()
    }

    /// The button pressed and let go: it said `word` as it went down, `down_ago_ms` ago. True: it
    /// is a TAKE, to be carried out ([`crate::MobileCore::take`]).
    pub fn press(&self, word: &str, down_ago_ms: u64) -> bool {
        let live = self.live();
        self.wake();
        self.take()
            .press(word, at(down_ago_ms), awake::steady_ms(), live)
    }

    /// The button held for 0.6 s, pressed `down_ago_ms` ago: Direct, or locked again out of it.
    /// Why not, in words; "" when it did.
    pub fn hold(&self, down_ago_ms: u64) -> String {
        self.wake();
        shown(&self.take().hold(at(down_ago_ms), awake::steady_ms()))
    }

    /// A press on the crossing of `row` and `col` in Edit: planned, dropped or planned anew. What
    /// it did, in words. Nothing changes at any device.
    pub fn edit(&self, view: &RouteView, row: &str, col: &str) -> String {
        let mut take = self.take();
        take.pressed(awake::steady_ms());
        shown(&take.edit(&view.matrix, &view.devices, row, col))
    }

    /// What was not taken, planned again: TAKE n. What to know of it, in words, or "".
    pub fn again(&self, view: &RouteView) -> String {
        let said = self.take().again(&view.matrix, &view.devices);
        shown(&said)
    }

    /// CANCEL: every edit dropped, and locked. What it did, in words.
    pub fn cancel(&self) -> String {
        self.take().cancel()
    }

    /// The `n`th line of the list pressed, from 0: that edit dropped. What it did, in words.
    pub fn drop_edit(&self, n: usize) -> String {
        shown(&self.take().drop_edit(n))
    }

    /// The list is open: what was wrong is seen.
    pub fn opened(&self) {
        self.take().opened();
    }

    /// A press in Direct, or a change to a device's field: it does not end by itself just then.
    pub fn pressed(&self) {
        self.take().pressed(awake::steady_ms());
    }

    /// The app is not on show any more: Direct ends.
    pub fn away(&self) {
        self.take().away();
    }

    /// Once a second while it is not locked, and before a press is heard: after a sleep, or five minutes with no press,
    /// what is unlocked with nothing planned is locked. Whether it was.
    pub fn beat(&self) -> bool {
        self.take().beat(awake::steady_ms(), awake::wall_ms())
    }

    /// What waits for TAKE, or how the last one went: `title`, `sub` (under it), `again` ("Plan 2
    /// again", or ""), and `steps`, each with its `heading`, `out`, `what`, `mark` ("coming",
    /// "going", "refused", "playing", "none"), `red` before `after`, `also` ("also starts: Out
    /// 2") and `cancel` (what a press on its mark does, or "").
    pub fn list(&self) -> String {
        let l = self.take().list();
        let steps = l.steps.iter().map(|s| {
            json!({
                "heading": shown(&s.heading),
                "out": shown(&s.out),
                "what": shown(&s.what),
                "mark": s.mark,
                "red": shown(&s.red),
                "after": shown(&s.after),
                "also": shown(&s.also),
                "cancel": shown(&s.cancel),
            })
        });
        json!({
            "title": l.title,
            "sub": l.sub,
            "again": l.again,
            "steps": steps.collect::<Vec<Value>>(),
        })
        .to_string()
    }

    /// The devices of the take under way that have not answered yet.
    pub fn devices(&self) -> Vec<String> {
        self.take().devices("")
    }

    /// The calls of the take under way on engine `id`, as `devices` are at this moment.
    pub fn plan(&self, devices: &[Device], id: &str) -> Plan {
        self.take().plan(devices, id)
    }

    /// What became of the take's part on engine `id`.
    pub fn answered(&self, id: &str, made: &Result<(), CoreError>) {
        let why = match made {
            Ok(()) => String::new(),
            Err(CoreError::Refused { reason }) => reason.clone(),
            // Nothing was sent (control's `asked`): what it plays is no news of now.
            Err(CoreError::Unreachable) => "no answer: nothing was sent".to_string(),
            Err(CoreError::NotFound) => "not reachable".to_string(),
        };
        let now = awake::wall_ms() / 1000;
        let clock: words::LocalClock = Arc::new(crate::local_time::system);
        self.take()
            .answered(id, &why, &words::time(&clock, now, now));
    }

    /// The take under way is carried out by nobody (a sample view, with no engines): each part of
    /// it is said not to be done.
    pub fn give_up(&self) {
        for id in self.devices() {
            self.answered(&id, &Ok(()));
        }
    }

    /// Whether a press drawn in `mode` still means that: a look always does.
    #[cfg(feature = "listen")]
    pub(crate) fn stands(&self, mode: Mode) -> Result<(), CoreError> {
        if mode == Mode::Locked || mode == self.take().mode() {
            Ok(())
        } else {
            Err(CoreError::refused(TURNED))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_route_core::view;

    fn value(json: &str) -> Value {
        serde_json::from_str(json).unwrap()
    }

    /// A crossing of the sample system with no route on it: Laptop play 1 to Console's output 7.
    fn cell(view: &RouteView) -> (String, String) {
        let m = value(&view.matrix());
        let mut sends = m["sends"].as_array().unwrap().iter();
        let row = sends.find_map(|l| {
            let mut devices = l["devices"].as_array().unwrap().iter();
            let d = devices.find(|d| d["key"] == "l")?;
            Some(d["groups"][0]["channels"][0]["key"].as_str()?.to_string())
        });
        (row.unwrap(), view::matrix::col_key("c", 7))
    }
    #[test]
    fn a_press_goes_to_edit_and_a_hold_to_direct_and_both_back() {
        let (lock, view) = (Lock::new(), RouteView::sample());
        assert_eq!(value(&lock.state(&view))["word"], "Locked");
        // Drawn before: it says another word by now.
        assert!(!lock.press("Edit", 0));
        assert_eq!(lock.mode(), "locked");
        assert!(!lock.press("Locked", 0));
        assert_eq!(lock.mode(), "edit");
        assert!(!lock.press("Edit", 0));
        assert_eq!(lock.mode(), "locked");
        assert_eq!(lock.hold(600), "");
        assert_eq!(lock.mode(), "direct");
        lock.away();
        assert_eq!(lock.mode(), "locked");
    }

    #[test]
    fn an_edit_is_marked_listed_and_dropped() {
        let (lock, view) = (Lock::new(), RouteView::sample());
        let (row, col) = cell(&view);
        lock.press("Locked", 0);
        let said = lock.edit(&view, &row, &col);
        assert_eq!(said, "Play L → Console In 7");
        let s = value(&lock.state(&view));
        assert_eq!(
            (&s["word"], &s["planned"]),
            (&"Take 1".into(), &true.into())
        );
        let mark =
            serde_json::json!({ "row": row, "col": col, "kind": "coming", "words": "planned on" });
        assert_eq!(s["marks"], serde_json::json!([mark]));
        let l = value(&lock.list());
        assert_eq!(l["title"], "1 planned");
        assert_eq!(l["steps"][0]["heading"], "Console");
        // Direct is not to be had while edits wait.
        assert_eq!(lock.hold(600), "1 wait: TAKE or CANCEL first");
        assert_eq!(lock.drop_edit(0), "Play L → Console In 7 · dropped");
        assert_eq!(value(&lock.state(&view))["word"], "Edit");
    }

    #[test]
    fn a_take_nobody_carries_out_is_said_not_to_be_done() {
        let (lock, view) = (Lock::new(), RouteView::sample());
        let (row, col) = cell(&view);
        lock.press("Locked", 0);
        lock.edit(&view, &row, &col);
        lock.state(&view);
        // The list has just changed.
        std::thread::sleep(std::time::Duration::from_millis(900));
        assert_eq!(value(&lock.state(&view))["off"], false);
        assert!(lock.press("Take 1", 0));
        assert_eq!(lock.devices(), ["c"]);
        lock.give_up();
        let s = value(&lock.state(&view));
        assert_eq!((&s["mode"], &s["failed"]), (&"locked".into(), &true.into()));
        assert_eq!(value(&lock.list())["again"], "Plan 1 again");
        lock.again(&view);
        assert_eq!(value(&lock.state(&view))["word"], "Take 1");
    }

    /// A name cannot turn the words around it, or fake a line.
    #[test]
    fn names_in_the_locks_words_are_cleaned() {
        assert_eq!(shown("Amp\u{202e}\n → X"), "Amp\u{fffd}\u{fffd} → X");
        assert_eq!(shown(""), "");
    }
}
