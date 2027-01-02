// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The lock of an app's screen: Locked, a press looks; Edit, a press plans, and TAKE carries all
//! out at once and locks; Direct, each press switches at once. Its rules, its words and its marks
//! are the core's ([`anyway_route_core::view::take`]), the same the routing page follows: this
//! gives them the app's clocks and its view, and says them as JSON. A bad press changes nothing.
//!
//! The app's own lock keeps in a file what a reload of the page keeps ([`Take::saved`]): the system
//! closes an app when it likes, and what was planned is there at the next start. Nothing of it is
//! carried out by itself.
//!
//! At the very first start after an installation the app's lock stands on Direct, so that whoever
//! opens it sees at once what a press does (the owner, 2026-12-28), and does so at each start, with
//! no time limit, until the lock is pressed or held for the first time. From then on it opens Locked.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyway_control_face::wire::{TakeAnswerEntry, TakeEntry};
use anyway_route_core::view::listen::{Ear, ListenSource};
use anyway_route_core::view::lock::{self, Mode, Target};
use anyway_route_core::view::matrix::{col_key, LISTEN_DEVICE};
use anyway_route_core::view::sets::panel::Panel;
use anyway_route_core::view::take::{Fields, Take};
use anyway_route_core::view::{self, display_name, Device, Plan};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::api::CoreError;
use crate::files::Kept;
use crate::{awake, words, RouteView};

/// The file in the core's state directory.
#[cfg(feature = "listen")]
pub(crate) const FILE: &str = "planned.txt";

/// Beside it, there from the first start on: [`UNTOUCHED`] until the lock is touched.
#[cfg(feature = "listen")]
pub(crate) const FIRST_FILE: &str = "lock.txt";
#[cfg(feature = "listen")]
const UNTOUCHED: &str = "untouched";

/// The most of the file read: far more than a plan of every output of a large system.
#[cfg(feature = "listen")]
const READ_MOST: u64 = 16 * 1024 * 1024;

/// A press on a crossing drawn in another mode than the lock is in by then.
pub const TURNED: &str = "The lock changed as you pressed. Nothing changed; press again.";

/// The lock of one screen (see the module). Held by any thread.
#[derive(Default)]
pub struct Lock {
    take: Mutex<Take>,
    /// Of the view last given: whether any device is connected and answers. TAKE waits while
    /// none does.
    live: AtomicBool,
    silent: Mutex<Silent>,
    /// The lock of the device's page that is open, if one is.
    fields: Mutex<Option<Fields>>,
    /// Locked after `take`, never before it.
    ears: Mutex<Ears>,
    /// Likewise.
    moves: Mutex<Moves>,
    /// Somebody else was at what the last take changed, in the very instant that it did: too late
    /// to leave it out, so it is said, though all was taken.
    somebody: AtomicBool,
    /// And nobody has opened the list since.
    unseen: AtomicBool,
    kept: Option<Edits>,
    first: Option<First>,
}

/// An app whose lock nobody had touched when it started.
struct First {
    /// Nobody has yet.
    untouched: AtomicBool,
    file: Arc<Kept>,
}

/// The devices for which another may answer by now, one with the same ID at another address
/// (`crate::control::Control::moves`): what was planned on one before is not carried out until it
/// is planned again.
#[derive(Default)]
struct Moves {
    /// By device: the last such connection the edits were judged by.
    judged: BTreeMap<String, u64>,
    /// The same as TAKE was pressed: a later one is of a device that nobody planned on.
    taken: BTreeMap<String, u64>,
}

/// `devices`, where those with a move in `moves` that is not in `judged` are strangers: each says
/// another ID than it does. None where there is no such one.
fn strangers(
    devices: &[Device],
    moves: &BTreeMap<String, u64>,
    judged: &BTreeMap<String, u64>,
) -> Option<Vec<Device>> {
    let news = |d: &Device| {
        moves
            .get(&d.id)
            .is_some_and(|n| judged.get(&d.id) != Some(n))
    };
    devices.iter().any(news).then(|| {
        let mut devices = devices.to_vec();
        for d in devices.iter_mut().filter(|d| news(d)) {
            if let Some(info) = &mut d.info {
                info.aid = info.aid.map(|b| !b);
            }
        }
        devices
    })
}

/// What is planned for the phone's own ears. The rules know how many wait
/// ([`Take::set_ears`]); what they are is kept here, and with the rest over a restart.
#[derive(Default)]
struct Ears {
    planned: BTreeMap<Ear, EarEdit>,
    /// Until when TAKE waits for a stream not seen yet: for a while after a restart that kept one.
    wait_until: u64,
    /// It waits now, as of the last [`Lock::state`].
    waits: bool,
    /// Of the TAKE pressed: for the app to carry out ([`Lock::ears_taken`]).
    taken: Vec<EarEdit>,
}

impl Ears {
    /// What a restart keeps, after [`Take::saved`]: records which that passes over.
    fn saved(&self) -> String {
        let each = self.planned.values().filter_map(|e| {
            let e = serde_json::to_string(e).ok()?;
            Some(format!("{EAR}{e}{END}"))
        });
        each.collect()
    }

    #[cfg(feature = "listen")]
    fn restored(saved: &str) -> Ears {
        let each = saved.split(END).filter_map(|one| one.strip_prefix(EAR));
        let each = each.filter_map(|e| serde_json::from_str::<EarEdit>(e).ok());
        Ears {
            planned: each.map(|e| (e.ear, e)).collect(),
            wait_until: awake::steady_ms() + anyway_route_core::view::take::LOST_MS,
            ..Ears::default()
        }
    }
}

/// How the record of an ear begins in the file, and what ends a record ([`Take::saved`]'s). JSON
/// holds neither character.
const EAR: &str = "ear\u{6}";
const END: char = '\u{7}';

/// One ear, to play `source` (`on`) or to stop playing it.
#[derive(Serialize, Deserialize)]
struct EarEdit {
    ear: Ear,
    source: ListenSource,
    on: bool,
    row: String,
    /// The crossing in words.
    said: String,
}

/// The devices that gave no answer to a take, for [`Lock::heard`].
#[derive(Default)]
struct Silent {
    /// By id: when that was, by the steady clock.
    since: BTreeMap<String, u64>,
    /// Those that have answered since: what they play is news of now, from the next look on.
    again: BTreeSet<String>,
}

/// The file the edits are kept in, and what is in it.
struct Edits {
    file: Arc<Kept>,
    last: Mutex<(u64, String)>,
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

/// `devices` for what is planned on `id`: a change of the app's own to another device, still under
/// way, makes no news of what that one sends (it changes what that one receives), and does not hold
/// up those it sends to.
fn asked_for<'a>(devices: &'a [Device], id: &str) -> Cow<'a, [Device]> {
    let changing = |d: &Device| d.endpoints_stale && d.id != id;
    if !devices.iter().any(changing) {
        return Cow::Borrowed(devices);
    }
    let mut devices = devices.to_vec();
    for d in devices.iter_mut().filter(|d| changing(d)) {
        d.endpoints_stale = false;
    }
    Cow::Owned(devices)
}

fn clock_now() -> String {
    let now = awake::wall_ms() / 1000;
    let clock: words::LocalClock = Arc::new(crate::local_time::system);
    words::time(&clock, now, now)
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

    fn take(&self) -> Held<'_> {
        Held {
            take: self.take.lock().unwrap_or_else(PoisonError::into_inner),
            ears: &self.ears,
            kept: self.kept.as_ref(),
        }
    }

    fn ears(&self) -> MutexGuard<'_, Ears> {
        self.ears.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A press in Edit on the crossing of `row` and `col` where that is one of the phone's ears:
    /// planned, or dropped where it was planned. What it did, in words, or as
    /// [`Lock::edit_unless`] (`ask`: about the one that sends it); none for any other crossing.
    fn edit_ear(
        &self,
        view: &RouteView,
        row: &str,
        col: &str,
        ask: bool,
    ) -> Option<Result<String, Option<String>>> {
        let target = Target::Cell {
            row: row.to_string(),
            col: col.to_string(),
        };
        // What the press would do in Direct: which ear, and what it is to play.
        let is = lock::tap(&view.matrix, &view.devices, Mode::Direct, &target);
        let lock::Tap::Listen { ear, source } = is else {
            return None;
        };
        let words = lock::crossing(&view.matrix, &view.devices, Mode::Edit, row, col);
        let mut take = self.take();
        if take.mode() != Mode::Edit {
            return Some(Ok(String::new()));
        }
        take.pressed(awake::steady_ms());
        let mut ears = self.ears();
        let on = view.matrix.route(row, col).is_none();
        let drops = ears.planned.get(&ear).is_some_and(|e| e.row == row);
        // To stop listening nothing is asked.
        if ask && on && !drops {
            return Some(Err(None));
        }
        let was = ears.planned.remove(&ear);
        let said = match was.filter(|e| e.row == row) {
            Some(e) => format!("{} · dropped", e.said),
            None => {
                let off = if on { "" } else { " · off" };
                let said = format!("{}{off}", words.map(|w| w.short).unwrap_or_default());
                let e = EarEdit {
                    ear,
                    source,
                    on,
                    row: row.to_string(),
                    said: said.clone(),
                };
                ears.planned.insert(ear, e);
                said
            }
        };
        take.set_ears(ears.planned.len());
        Some(Ok(said))
    }

    /// What the TAKE pressed last has for the phone's ears, given once: a list of `ear`, `source`,
    /// `on` and the `row` it was planned on. The app's to carry out, for it has the audio session: each ear is set as it says
    /// ([`crate::MobileCore::set_listen`]).
    pub fn ears_taken(&self) -> String {
        let taken = std::mem::take(&mut self.ears().taken);
        let each = taken
            .iter()
            .map(|e| json!({ "ear": e.ear, "source": e.source, "on": e.on, "row": e.row }));
        Value::Array(each.collect()).to_string()
    }

    fn moves(&self) -> MutexGuard<'_, Moves> {
        self.moves.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Judges the edits by the devices of `view` that another may answer for since the last time:
    /// those on them leave the count, and say so, until they are planned again.
    fn meet(&self, take: &mut Take, view: &RouteView) {
        let mut moves = self.moves();
        // Once it is read who answers there now: until then the edits wait for it.
        let read = |id: &str| {
            let mut all = view.asked.iter();
            all.any(|d| d.id == id && d.reachable && d.info.is_some())
        };
        let news = view.moves.iter().filter(|(id, _)| read(id));
        let news: BTreeMap<String, u64> = news.map(|(id, n)| (id.clone(), *n)).collect();
        if let Some(devices) = strangers(&view.asked, &news, &moves.judged) {
            take.check(&view.matrix, &devices, awake::steady_ms(), true);
        }
        moves.judged.extend(news);
    }

    fn silent(&self) -> MutexGuard<'_, Silent> {
        self.silent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it stands on Direct since the installation.
    fn untouched(&self) -> bool {
        let first = self.first.as_ref();
        first.is_some_and(|f| f.untouched.load(Ordering::SeqCst))
    }

    /// The button did something: from now on the app opens Locked.
    fn touched(&self) {
        if let Some(f) = &self.first {
            if f.untouched.swap(false, Ordering::SeqCst) {
                f.file.keep(f.file.number(), String::new());
            }
        }
    }

    /// While it is locked nobody need give the [`Lock::beat`]: the time since the last one is no
    /// sleep then.
    fn wake(&self) {
        let mut take = self.take();
        if take.mode() == Mode::Locked {
            take.beat(awake::steady_ms(), awake::wall_ms());
        }
    }

    fn fields<T>(&self, f: impl FnOnce(&mut Fields, u64) -> T) -> Option<T> {
        let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
        fields.as_mut().map(|x| f(x, awake::steady_ms()))
    }

    /// A device's page is opened: from Edit or Direct one can write there at once. The matrix's
    /// own lock stays as it is, and is that again when the page is left.
    pub fn page_opened(&self) {
        let mode = self.take().mode();
        let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
        fields.get_or_insert_with(|| Fields::of(mode, awake::steady_ms()));
    }

    /// The last device's page is left.
    pub fn page_left(&self) {
        *self.fields.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The lock on a device's page: the button's `word` ("Locked" or "Edit", never "Direct": there
    /// is nothing to take there), whether its fields are `open`, and the `hint` for a field that is
    /// touched while they are not. Closed while no page is.
    pub fn page_state(&self) -> String {
        let of = |f: &Fields| json!({ "word": f.word(), "open": f.open(), "hint": f.hint() });
        let closed = Fields::of(Mode::Locked, 0);
        let state = self.fields(|f, _| of(f));
        state.unwrap_or_else(|| of(&closed)).to_string()
    }

    /// The button pressed on a device's page: it said `word` as it went down.
    pub fn page_press(&self, word: &str) {
        self.fields(|f, now| f.press(word, now));
    }

    fn live(&self) -> bool {
        self.live.load(Ordering::Relaxed)
    }

    /// "locked", "edit" or "direct": what a press means now ([`RouteView::tap`]).
    pub fn mode(&self) -> String {
        mode_word(self.take().mode()).to_string()
    }

    /// The lock against `view`, for a draw: `mode`, the button's `word`, `bad` (to be said in red
    /// before anything else), `quiet` (said when nothing else is), `hint` (how to begin, where
    /// there is nothing at all to say), `done` (what was found done
    /// already elsewhere: said once), `planned` (edits wait: the button is TAKE, and Cancel is
    /// there), `off` (TAKE takes no press), `failed` (part of the last take was not taken: the
    /// list says which), `undo` (the last take can be undone), and `marks`, each marked crossing's `row`, `col`, `kind` ("coming",
    /// "going", "refused") and `words`. Asked for at each change of the devices, and once a second
    /// while it is not locked.
    pub fn state(&self, view: &RouteView) -> String {
        let (now, live) = (awake::steady_ms(), view.live);
        self.live.store(live, Ordering::Relaxed);
        let mut take = self.take();
        if self.untouched() {
            take.pressed(now);
        }
        let again = std::mem::take(&mut self.silent().again);
        if !again.is_empty() {
            // Looked at once as if it were away, as a device is that the page connects to anew:
            // what is read of it from then on counts again. Not live: no edit is judged by it.
            let mut away = view.asked.to_vec();
            for d in away.iter_mut().filter(|d| again.contains(&d.id)) {
                d.reachable = false;
            }
            take.check(&view.matrix, &away, now, false);
        }
        self.meet(&mut take, view);
        take.check(&view.matrix, &view.asked, now, live);
        let s = take.state(&view.matrix, now, live);
        let marks = s.marks.iter().map(
            |[row, col, kind, words]| json!({ "row": row, "col": col, "kind": kind, "words": shown(words) }),
        );
        let mut ears = self.ears();
        let mut unread = ears.planned.values().filter(|e| {
            let col = col_key(LISTEN_DEVICE, e.ear.output());
            let is = lock::crossing(&view.matrix, &view.devices, Mode::Edit, &e.row, &col);
            e.on && is.is_none() && now < ears.wait_until
        });
        let unread = unread.next().map(|e| {
            let name = view::stream_name(&e.source.stream).unwrap_or_default();
            format!("{} is being read", display_name(&name))
        });
        ears.waits = unread.is_some();
        let of_ears = ears.planned.values().flat_map(|e| {
            let col = col_key(LISTEN_DEVICE, e.ear.output());
            // What it plays now stops, as an output's does.
            let now = view
                .matrix
                .routes
                .iter()
                .filter(|(_, on)| on.contains_key(&col));
            let ends = now
                .map(|(row, _)| row)
                .filter(|row| !(e.on && **row == e.row));
            let ends = ends.map(|row| (row.clone(), "going", "planned off"));
            let begins = e.on.then(|| (e.row.clone(), "coming", "planned on"));
            let all = ends.chain(begins).map(|(row, kind, words)| {
                json!({ "row": row, "col": col, "kind": kind, "words": words })
            });
            all.collect::<Vec<Value>>()
        });
        let marks = marks.chain(of_ears);
        let bad = unread.clone().unwrap_or_else(|| shown(&s.bad));
        let somebody = self.unseen.load(Ordering::SeqCst) && s.mode == Mode::Locked;
        let bad = match bad.is_empty() && somebody {
            true => words::SOMEBODY.to_string(),
            false => bad,
        };
        json!({
            "mode": mode_word(s.mode),
            "word": s.word,
            "bad": bad,
            "quiet": shown(&s.quiet),
            "hint": s.hint,
            "done": shown(&s.done),
            "planned": s.planned,
            "off": s.off || unread.is_some(),
            "failed": s.failed,
            "undo": !take.undo().is_empty() && !s.planned,
            "marks": marks.collect::<Vec<Value>>(),
        })
        .to_string()
    }

    /// The button pressed and let go: it said `word` as it went down, `down_ago_ms` ago. True: it
    /// is a TAKE, to be carried out ([`crate::MobileCore::take`]).
    pub fn press(&self, word: &str, down_ago_ms: u64) -> bool {
        let live = self.live();
        self.wake();
        let mut take = self.take();
        if self.ears().waits {
            return false;
        }
        let is = take.press(word, at(down_ago_ms), awake::steady_ms(), live);
        if is {
            let mut moves = self.moves();
            moves.taken = moves.judged.clone();
            drop(moves);
            self.somebody.store(false, Ordering::SeqCst);
            self.unseen.store(false, Ordering::SeqCst);
            let mut ears = self.ears();
            ears.taken = std::mem::take(&mut ears.planned).into_values().collect();
        }
        if take.mode() != Mode::Direct {
            self.touched();
        }
        is
    }

    /// The button held (how long is the screen's to say), pressed `down_ago_ms` ago: Direct, or locked again out of it.
    /// Why not, in words; "" when it did.
    pub fn hold(&self, down_ago_ms: u64) -> String {
        self.wake();
        let mut take = self.take();
        let said = take.hold(at(down_ago_ms), awake::steady_ms());
        if take.mode() != Mode::Direct {
            self.touched();
        }
        shown(&said)
    }

    /// A press on the crossing of `row` and `col` in Edit: planned, dropped or planned anew. What
    /// it did, in words. Nothing changes at any device.
    pub fn edit(&self, view: &RouteView, row: &str, col: &str) -> String {
        match self.edit_unless(view, row, col, false) {
            Ok(said) => said,
            Err(why) => why.unwrap_or_default(),
        }
    }

    /// [`Lock::edit`]: Ok(what it did), or Err(why nothing was planned, said at the press and not
    /// after TAKE). `ask`: something is to be asked of the person before anything is planned
    /// there: then only an edit that is there is dropped, and else it is Err(None).
    pub(crate) fn edit_unless(
        &self,
        view: &RouteView,
        row: &str,
        col: &str,
        ask: bool,
    ) -> Result<String, Option<String>> {
        if let Some(said) = self.edit_ear(view, row, col, ask) {
            return said;
        }
        // A column's key: "o", the device and the output.
        let device = col.split('\u{1}').nth(1).unwrap_or_default();
        let devices = asked_for(&view.asked, device);
        let mut take = self.take();
        self.meet(&mut take, view);
        take.pressed(awake::steady_ms());
        let mut then = take.clone();
        let said = then.edit(&view.matrix, &devices, row, col);
        let dropped = then.list().steps.len() < take.list().steps.len();
        if ask && !dropped && take.mode() == Mode::Edit {
            return Err(None);
        }
        let done = dropped || then.saved() != take.saved();
        *take = then;
        match done {
            true => Ok(shown(&said)),
            false => Err(Some(shown(&said))),
        }
    }

    /// What was not taken, planned again: TAKE n. What to know of it, in words, or "".
    pub fn again(&self, view: &RouteView) -> String {
        let mut take = self.take();
        self.meet(&mut take, view);
        let said = take.again(&view.matrix, &view.asked);
        shown(&said)
    }

    /// CANCEL: every edit dropped, and locked. What it did, in words.
    pub fn cancel(&self) -> String {
        if self.untouched() {
            return String::new();
        }
        let mut take = self.take();
        *self.ears() = Ears::default();
        take.cancel()
    }

    /// The `n`th line of the list pressed, from 0: that edit dropped. What it did, in words.
    pub fn drop_edit(&self, n: usize) -> String {
        let mut take = self.take();
        let mut ears = self.ears();
        // The ears are listed after the engines' ([`Lock::list`]).
        let edits = take.waiting() - ears.planned.len();
        let ear = n
            .checked_sub(edits)
            .and_then(|i| ears.planned.keys().nth(i));
        if let Some(ear) = ear.copied() {
            let e = ears.planned.remove(&ear);
            take.set_ears(ears.planned.len());
            return e.map_or(String::new(), |e| format!("{} · dropped", e.said));
        }
        shown(&take.drop_edit(n))
    }

    /// The list is open: what was wrong is seen.
    pub fn opened(&self) {
        self.unseen.store(false, Ordering::SeqCst);
        self.take().opened();
    }

    /// A press in Direct, or a change to a device's field: it does not end by itself just then.
    pub fn pressed(&self) {
        self.take().pressed(awake::steady_ms());
        self.fields(Fields::pressed);
    }

    /// The app is not on show any more: Direct ends.
    pub fn away(&self) {
        if !self.untouched() {
            self.take().away();
        }
    }

    /// Once a second while it is not locked, and before a press is heard: after a sleep, or five minutes with no press,
    /// what is unlocked with nothing planned is locked. Whether it was.
    pub fn beat(&self) -> bool {
        let page = self.fields(Fields::beat).unwrap_or_default();
        let own = !self.untouched() && self.take().beat(awake::steady_ms(), awake::wall_ms());
        own || page
    }

    /// What waits for TAKE, or how the last one went: `title`, `sub` (under it), `again` ("Plan 2
    /// again", or ""), and `steps`, each with its `heading`, `out`, `what`, `mark` ("coming",
    /// "going", "refused", "playing", "none"), `red` before `after`, `also` ("also starts: Out
    /// 2") and `cancel` (what a press on its mark does, or "").
    pub fn list(&self) -> String {
        let take = self.take();
        let ears = self.ears();
        let l = take.list();
        let edits = take.waiting() - ears.planned.len();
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
        let mut steps: Vec<Value> = steps.collect();
        let of_ears = ears.planned.values().map(|e| {
            json!({
                "heading": "This phone",
                "out": "",
                "what": e.said,
                "mark": if e.on { "coming" } else { "going" },
                "red": "",
                "after": "",
                "also": "",
                "cancel": format!("Drop: {}", e.said),
            })
        });
        steps.splice(edits..edits, of_ears);
        json!({
            "title": l.title,
            "sub": match l.sub.is_empty() && self.somebody.load(Ordering::SeqCst) {
                true => words::SOMEBODY,
                false => &l.sub,
            },
            "again": l.again,
            "steps": steps,
        })
        .to_string()
    }

    /// How many changes wait for TAKE.
    #[cfg(feature = "listen")]
    pub(crate) fn waiting(&self) -> usize {
        self.take().planned().len()
    }

    /// The devices of the take under way that have not answered yet.
    pub fn devices(&self) -> Vec<String> {
        self.take().devices("")
    }

    /// The calls of the take under way on engine `id`, as `devices` are at this moment, and
    /// `moves` (`crate::control::Control::moves`): none for a device that another may answer for
    /// since TAKE was pressed.
    pub fn plan(&self, devices: &[Device], moves: &BTreeMap<String, u64>, id: &str) -> Plan {
        let mut take = self.take();
        let strange = strangers(devices, moves, &self.moves().taken);
        let devices = strange.as_deref().unwrap_or(devices);
        take.plan(&asked_for(devices, id), id)
    }

    /// The same as one call (AnywayRoutes Take), `number` the take's own; none where it goes by
    /// [`Lock::plan`]'s calls, or not at all.
    pub fn whole(
        &self,
        devices: &[Device],
        moves: &BTreeMap<String, u64>,
        id: &str,
        number: [u8; 8],
    ) -> Option<TakeEntry> {
        let mut take = self.take();
        let strange = strangers(devices, moves, &self.moves().taken);
        let devices = asked_for(strange.as_deref().unwrap_or(devices), id);
        let m = crate::route_view::drawn(&devices, None);
        take.one_call(&m, &devices, id, number).ok().flatten()
    }

    /// Engine `id`'s answer to [`Lock::whole`].
    pub fn answered_whole(&self, id: &str, answer: &TakeAnswerEntry) {
        self.take().answered_all(id, answer, &clock_now());
    }

    /// Whether the last take can be undone, on the engines that made it in one call.
    pub fn can_undo(&self) -> bool {
        !self.take().undo().is_empty()
    }

    /// The Undo is asked for: each engine, and the ID of what it is to undo.
    pub fn undoing(&self) -> Vec<(String, [u8; 16])> {
        self.take().undoing()
    }

    /// A verb of the saved sets' panel ([`crate::sets`]): a recall plans here, in Edit, and what is
    /// planned here can be saved.
    pub(crate) fn sets(
        &self,
        panel: &mut Panel,
        view: &RouteView,
        what: &str,
        arg: &str,
    ) -> String {
        let mut take = self.take();
        if what == "recall" {
            take.pressed(awake::steady_ms());
        }
        let m = crate::route_view::drawn(&view.asked, None);
        panel.say(what, &mut take, Ok((&m, &view.asked)), arg)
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
        if why == words::SOMEBODY {
            self.somebody.store(true, Ordering::SeqCst);
            self.unseen.store(true, Ordering::SeqCst);
        }
        self.take().answered(id, &why, &clock_now());
        if matches!(made, Err(CoreError::Unreachable)) {
            // After the rules know of it: heard of before, it would count as silent for good.
            let mut silent = self.silent();
            silent.again.remove(id);
            silent.since.insert(id.to_string(), awake::steady_ms());
        }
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

/// The app's own lock ([`crate::MobileCore`]).
#[cfg(feature = "listen")]
impl Lock {
    /// The app's own, kept in the folder `dir`: locked, or with what the last start left planned; on
    /// Direct at the first start of all (`first`) and until it is touched. `write`: see
    /// [`Kept::by`].
    pub(crate) fn kept_in(
        dir: &std::path::Path,
        first: bool,
        write: impl Fn(Arc<Kept>, u64, String) + Send + Sync + 'static,
    ) -> Arc<Lock> {
        let write = Arc::new(write);
        let to = |file: &Arc<Kept>| {
            let (of, write) = (Arc::downgrade(file), write.clone());
            file.by(move |number, text| {
                if let Some(file) = of.upgrade() {
                    write(file, number, text);
                }
            });
        };
        let path = dir.join(FIRST_FILE);
        let untouched = first || std::fs::read(&path).is_ok_and(|b| b == UNTOUCHED.as_bytes());
        let first = untouched.then(|| {
            let file = Arc::new(Kept::new(path));
            // Not to be written: the next start finds the folder without it, and is no first one.
            file.write(file.number(), UNTOUCHED);
            to(&file);
            First {
                untouched: AtomicBool::new(true),
                file,
            }
        });
        let path = dir.join(FILE);
        let mut bytes = Vec::new();
        // Not there, or not to be read: nothing is planned.
        if let Ok(f) = std::fs::File::open(&path) {
            let _ = std::io::Read::read_to_end(&mut std::io::Read::take(f, READ_MOST), &mut bytes);
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let file = Arc::new(Kept::new(path));
        to(&file);
        let mut take = Take::restored(&text, &clock_now());
        let ears = Ears::restored(&text);
        take.set_ears(ears.planned.len());
        if first.is_some() {
            take.hold(0, awake::steady_ms());
        }
        Arc::new(Lock {
            take: Mutex::new(take),
            ears: Mutex::new(ears),
            first,
            kept: Some(Edits {
                file,
                last: Mutex::new((0, text)),
            }),
            ..Lock::default()
        })
    }

    /// What is to be in the file is in it when this returns.
    pub(crate) fn settle(&self) {
        if let Some(kept) = &self.kept {
            let last = kept.last.lock().unwrap_or_else(PoisonError::into_inner);
            if last.0 > 0 {
                kept.file.write(last.0, &last.1);
            }
        }
        if let Some(f) = self.first.as_ref().filter(|_| !self.untouched()) {
            f.file.write(f.file.number(), "");
        }
    }

    /// Asked before a view is made: of each device that gave no answer to a take, `good` says when
    /// what is shown of it was good last, by the steady clock (none: it is not connected).
    pub(crate) fn heard(&self, good: impl Fn(&str) -> Option<u64>) {
        let mut silent = self.silent();
        let Silent { since, again } = &mut *silent;
        since.retain(|id, at| {
            let answers = good(id).is_some_and(|good| good > *at);
            if answers {
                again.insert(id.clone());
            }
            !answers
        });
    }
}

/// The lock's rules, held. Let go, what a restart keeps of them is on its way to the file.
struct Held<'a> {
    take: MutexGuard<'a, Take>,
    ears: &'a Mutex<Ears>,
    kept: Option<&'a Edits>,
}

impl std::ops::Deref for Held<'_> {
    type Target = Take;

    fn deref(&self) -> &Take {
        &self.take
    }
}

impl std::ops::DerefMut for Held<'_> {
    fn deref_mut(&mut self) -> &mut Take {
        &mut self.take
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let Some(kept) = self.kept else { return };
        let ears = self.ears.lock().unwrap_or_else(PoisonError::into_inner);
        let text = self.take.saved() + &ears.saved();
        drop(ears);
        let mut last = kept.last.lock().unwrap_or_else(PoisonError::into_inner);
        if last.1 != text {
            *last = (kept.file.number(), text);
            kept.file.keep(last.0, last.1.clone());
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
        assert_eq!(value(&lock.list())["again"], "Plan again");
        lock.again(&view);
        assert_eq!(value(&lock.state(&view))["word"], "Take 1");
    }

    /// The phone's ears wait for TAKE by themselves too, with no engine there to answer; a double
    /// press does not unlock again.
    #[test]
    fn an_ear_alone_is_taken_dropped_and_cancelled() {
        let (lock, view) = (Lock::new(), RouteView::sample());
        let row = cell(&view).0;
        let col = col_key(LISTEN_DEVICE, 2);
        let word = || value(&lock.state(&view))["word"].clone();
        lock.press("Locked", 0);
        let said = lock.edit(&view, &row, &col);
        assert!(!said.is_empty() && word() == "Take 1", "{said}");
        assert_eq!(lock.drop_edit(0), format!("{said} · dropped"));
        assert_eq!(word(), "Edit");
        lock.edit(&view, &row, &col);
        assert_eq!(lock.cancel(), "1 cancelled");
        assert_eq!((lock.mode(), word()), ("locked".into(), "Locked".into()));
        lock.press("Locked", 0);
        lock.edit(&view, &row, &col);
        lock.live.store(false, Ordering::Relaxed);
        assert!(lock.press("Take 1", 0));
        assert!(!lock.press("Locked", 0) && lock.mode() == "locked");
        assert_eq!(lock.devices(), Vec::<String>::new());
        assert_eq!(value(&lock.ears_taken())[0]["ear"], "right");
    }

    /// Another device answers there by now, and the person is to be asked: what is planned there
    /// can still be dropped, and nothing is planned before the answer.
    #[test]
    fn an_edit_is_dropped_though_its_device_is_asked_about() {
        let (lock, view) = (Lock::new(), RouteView::sample());
        let (row, col) = cell(&view);
        let press = |ask: bool| lock.edit_unless(&view, &row, &col, ask);
        lock.press("Locked", 0);
        assert_eq!(press(false), Ok("Play L → Console In 7".into()));
        assert_eq!(press(true), Ok("Play L → Console In 7 · dropped".into()));
        assert_eq!(press(true), Err(None));
        assert_eq!(value(&lock.state(&view))["word"], "Edit");
    }

    /// Somebody comes to a device's page with Direct on: it says Edit there, and Direct again in the
    /// matrix. Locked and unlocked there, the matrix is not.
    #[test]
    fn a_devices_page_says_edit_and_leaves_the_matrix_as_it_was() {
        let lock = Lock::new();
        let page = || {
            let s = value(&lock.page_state());
            (s["word"].as_str().unwrap().to_string(), s["open"] == true)
        };
        lock.hold(600);
        lock.page_opened();
        assert_eq!(page(), ("Edit".into(), true));
        assert_eq!(lock.mode(), "direct");
        lock.page_press("Edit");
        assert_eq!(page(), ("Locked".into(), false));
        assert_eq!(value(&lock.page_state())["hint"], "Press LOCKED to edit");
        lock.page_left();
        assert_eq!(lock.mode(), "direct");
        lock.hold(600);
        lock.page_opened();
        lock.page_press("Locked");
        // A second page on top of it is the same lock.
        lock.page_opened();
        assert_eq!(page(), ("Edit".into(), true));
        lock.page_left();
        assert_eq!(
            (page(), lock.mode()),
            (("Locked".into(), false), "locked".into())
        );
    }

    /// A device whose own change is under way is still not planned on: what it receives is not
    /// known. What it sends is.
    #[test]
    fn a_change_under_way_holds_up_only_its_own_device() {
        let device = |id: &str| Device {
            id: id.into(),
            endpoints_stale: true,
            ..Device::default()
        };
        let all = [device("a"), device("b")];
        let stale = asked_for(&all, "a")
            .iter()
            .map(|d| d.endpoints_stale)
            .collect::<Vec<_>>();
        assert_eq!(stale, [true, false]);
    }

    /// A name cannot turn the words around it, or fake a line.
    #[test]
    fn names_in_the_locks_words_are_cleaned() {
        assert_eq!(shown("Amp\u{202e}\n → X"), "Amp\u{fffd}\u{fffd} → X");
        assert_eq!(shown(""), "");
    }
}
