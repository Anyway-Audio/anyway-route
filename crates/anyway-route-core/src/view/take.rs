// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The lock's three modes and the edits that wait for TAKE: Locked, a press looks; Edit, a press
//! plans, and nothing changes at any device until TAKE carries all out at once and locks again;
//! Direct, each press switches at once. The words are the core's; the screens draw them.
//!
//! An edit remembers what its output played when it was planned. When that is no longer so,
//! somebody else changed it: the edit leaves the count and says so, and is never carried out
//! until it is planned anew. The engines need nothing new for a take: [`take_plan`] makes all of
//! one engine's edits into the fewest of the calls every engine has.

use super::lock::{cross, receive_words, Mode};
use super::matrix::{col_key, Matrix};
use super::trace::{input_step, rows_of, RowAt};
use super::{
    display_name, is_output, name_problem, new_subscription, ports_of, readable, subscriptions_of,
    to_output, Call, Device, OcaPortID, Plan, Sub, MAX_STREAM_CHANNEL,
};

/// After a TAKE the button takes no press for this long, so that a double press cannot unlock;
/// and after the count changed by another's doing, TAKE takes none.
pub const REST_MS: u64 = 800;
/// Direct ends by itself this long after the last press in the matrix, and says so before.
pub const DIRECT_MS: u64 = 5 * 60_000;
pub const DIRECT_SAYS_MS: u64 = 30_000;
/// How long TAKE waits for a device, or a send, that is not there (a link lost for a moment)
/// before its edits leave the count.
pub const LOST_MS: u64 = 10_000;

/// A stream's channel that an output plays, and whether its subscription is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plays {
    pub name: String,
    pub channel: u16,
    pub on: bool,
}

/// What `output` of `d` plays by its engine's subscriptions: more than one only while a change
/// is under way, or was cut short.
pub fn plays(d: &Device, output: u16) -> Vec<Plays> {
    let mut out = Vec::new();
    for s in subscriptions_of(d) {
        for (channel, p) in &s.map {
            if is_output(p) && p.index == output {
                out.push(Plays {
                    name: s.name.clone(),
                    channel: *channel,
                    on: s.on,
                });
            }
        }
    }
    out
}

/// What ends a field and an edit in what a reload keeps: taken out of the names.
const FIELD: char = '\u{6}';
const EDIT: char = '\u{7}';

/// One line of the list, under `heading` (a device, or how it went): `red` before `after`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListStep {
    pub heading: String,
    pub out: String,
    pub what: String,
    pub mark: &'static str,
    pub red: String,
    pub after: String,
    /// What a press on its mark does ("" when nothing): the edit is dropped.
    pub cancel: String,
}

/// The list of what waits for TAKE, or of what became of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    pub title: String,
    pub sub: String,
    /// Those not taken, to be planned again.
    pub again: String,
    pub steps: Vec<ListStep>,
}

/// One output of one engine, and what it is to play: a stream's channel, or nothing.
pub type Line = (u16, Option<(String, u16)>);

/// The calls that make all of `lines` so on one engine: `route_plan`'s rules over all of them at
/// once, each subscription changed by one call. What an output is to play comes first, what it
/// played goes after.
pub fn take_plan(d: &Device, lines: &[Line]) -> Plan {
    /// A subscription as the take leaves it.
    struct Left<'a> {
        sub: Option<&'a Sub>,
        name: &'a str,
        map: Vec<(u16, OcaPortID)>,
        /// Its routes on outputs the card no longer has: the engine keeps them.
        kept: Vec<(u16, OcaPortID)>,
        grown: bool,
    }
    readable(d)?;
    let (outputs, _) = ports_of(d);
    let there = |i: u16| outputs.iter().any(|o| o.index == i);
    for (output, to) in lines {
        if !there(*output) {
            return Err("this engine has no such output".into());
        }
        if let Some((name, channel)) = to {
            if let Some(p) = name_problem(name) {
                return Err(p.to_string());
            }
            if !(1..=MAX_STREAM_CHANNEL).contains(channel) {
                return Err("no such channel".into());
            }
        }
    }
    let subs = subscriptions_of(d);
    let missing = |e: &(u16, OcaPortID)| is_output(&e.1) && !there(e.1.index);
    let mut left: Vec<Left> = Vec::new();
    for s in &subs {
        let (mut map, mut kept) = (Vec::new(), Vec::new());
        for e in &s.map {
            if missing(e) { &mut kept } else { &mut map }.push(e.clone());
        }
        left.push(Left {
            sub: Some(s),
            name: &s.name,
            map,
            kept,
            grown: false,
        });
    }
    for (output, to) in lines {
        // The subscription to that stream that has the output, else one turned on, else any.
        let mut target: Option<(u8, usize)> = None;
        for (i, l) in left.iter_mut().enumerate() {
            let had = l.map.len();
            l.map.retain(|e| !(is_output(&e.1) && e.1.index == *output));
            if to.as_ref().is_some_and(|t| t.0 == l.name) {
                let on = l.sub.is_none_or(|s| s.on);
                let rank = if l.map.len() < had {
                    0
                } else {
                    2 - u8::from(on)
                };
                if target.is_none_or(|t| rank < t.0) {
                    target = Some((rank, i));
                }
            }
        }
        let Some((name, channel)) = to else {
            continue;
        };
        let i = target.map_or(left.len(), |t| t.1);
        if i == left.len() {
            left.push(Left {
                sub: None,
                name,
                map: Vec::new(),
                kept: Vec::new(),
                grown: true,
            });
        }
        left[i].map.push(to_output(*channel, *output));
        left[i].grown = true;
    }
    // Each new subscription gets a redundant set of its own.
    let mut set = 0;
    let mut free = || {
        let used = |n: u16| {
            d.endpoints
                .iter()
                .flatten()
                .any(|e| e.redundant_set_id == n)
        };
        set += 1;
        while used(set) {
            set += 1;
        }
        set
    };
    let (mut first, mut then) = (Vec::new(), Vec::new());
    for l in left {
        let Some(s) = l.sub else {
            if !l.map.is_empty() {
                first.push(Call::Add {
                    endpoint: new_subscription(l.name, l.map, free()),
                });
            }
            continue;
        };
        let calls = if l.grown { &mut first } else { &mut then };
        let alike =
            l.map.len() + l.kept.len() == s.map.len() && l.map.iter().all(|e| s.map.contains(e));
        if !alike {
            calls.push(if l.map.is_empty() && l.kept.is_empty() {
                Call::Delete { id: s.id }
            } else {
                Call::SetMap {
                    id: s.id,
                    map: l.map,
                    kept: l.kept,
                }
            });
        }
        if l.grown && !s.on {
            calls.push(Call::Start { id: s.id });
        }
    }
    first.append(&mut then);
    Ok(first)
}

/// How an edit stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fit {
    Holds,
    /// Its device or its send is not there, or not read, for the moment.
    Waits,
    /// Its device or its send is gone.
    Gone,
    /// Its output no longer plays what it played when this was planned.
    Changed,
}

/// One planned change: what `output` of `device` is to play, or nothing (`on` false).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Edit {
    device: String,
    output: u16,
    /// The row pressed: what is to come on, or what is to go off.
    row: String,
    name: String,
    channel: u16,
    on: bool,
    was: Vec<Plays>,
    fit: Fit,
    lost_at: Option<u64>,
    /// Its words, kept for when the device or the send is no longer there to be asked.
    device_name: String,
    out: String,
    from: String,
    short: String,
    was_words: String,
    /// Why it waits, or is out: "Stagebox B Out 1 changed elsewhere".
    why: String,
}

impl Edit {
    fn line(&self) -> Line {
        (
            self.output,
            self.on.then(|| (self.name.clone(), self.channel)),
        )
    }

    /// Whether `now` is what this edit asks for.
    fn is(&self, now: &[Plays]) -> bool {
        match now {
            [] => !self.on,
            [p] => self.on && p.on && p.name == self.name && p.channel == self.channel,
            _ => false,
        }
    }

    /// It is not counted: changed elsewhere, or its device or send is gone.
    fn out_of_it(&self) -> bool {
        matches!(self.fit, Fit::Changed | Fit::Gone)
    }

    fn col(&self) -> String {
        col_key(&self.device, self.output)
    }

    fn receive(&self) -> String {
        format!("{} {}", self.device_name, self.out)
    }

    /// "Keys R → Console Out 2", "Main R → Laptop Out 2 · off".
    fn said(&self) -> String {
        let off = if self.on { "" } else { " · off" };
        format!("{} → {}{off}", self.short, self.receive())
    }
}

/// What a draw needs of the lock ([`Take::state`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub mode: Mode,
    /// The button's word.
    pub word: String,
    /// Edits wait: the button is TAKE, and CANCEL is there.
    pub planned: bool,
    /// TAKE takes no press.
    pub off: bool,
    /// What is wrong, to be said in red before anything else.
    pub bad: String,
    /// What is said when nothing else is.
    pub quiet: String,
    /// Part of the last take was not taken: the list says which.
    pub failed: bool,
    /// Each marked crossing: its row, its column, the mark's kind and its words.
    pub marks: Vec<[String; 4]>,
}

/// One edit of a take: whether it is so now, or why not.
#[derive(Clone, Debug)]
struct Taken {
    edit: Edit,
    /// Its device has answered, or not ("": it did not say why).
    answered: bool,
    error: String,
    /// It gave no answer in time: what was last read of it may not be so any more.
    silent: bool,
    taken: bool,
    /// What its output plays now, in words; none while its device cannot be asked.
    now: Option<(Vec<Plays>, String)>,
}

/// The lock of one screen: its mode, the edits that wait, and how the last take went.
#[derive(Clone, Debug)]
pub struct Take {
    mode: Mode,
    edits: Vec<Edit>,
    /// The button takes no press before this.
    rest_until: u64,
    /// When the count last changed by another's doing.
    count_at: Option<u64>,
    /// The last press in the matrix in Direct.
    pressed_at: u64,
    /// The fault said is seen: the list was opened.
    seen: bool,
    last: Vec<Taken>,
    ended: Option<String>,
}

impl Default for Take {
    fn default() -> Take {
        Take {
            mode: Mode::Locked,
            edits: Vec::new(),
            rest_until: 0,
            count_at: None,
            pressed_at: 0,
            seen: false,
            last: Vec::new(),
            ended: None,
        }
    }
}

/// A send's channel in words, whole ("Stage 1-8 · 1 Kick") and short ("Kick").
pub(super) fn row_words(devices: &[Device], r: &RowAt) -> (String, String) {
    let send = display_name(&r.name);
    let n = r.channel;
    let mut long = format!("{send} · {n}");
    let mut short = format!("{send} {n}");
    if let Some(s) = input_step(devices, r) {
        long.push(' ');
        long.push_str(&s.label);
        // An input nobody named says nothing by itself.
        if s.label != format!("In {}", s.index) {
            short = s.label;
        }
    }
    (long, short)
}

/// What `now` is in words: "off", or the sends' channels.
fn plays_words(rows: &[RowAt], devices: &[Device], now: &[Plays]) -> String {
    if now.is_empty() {
        return "off".to_string();
    }
    let mut out = String::new();
    for p in now {
        if !out.is_empty() {
            out.push_str(", ");
        }
        let row = rows
            .iter()
            .find(|r| r.name == p.name && r.channel == p.channel);
        out.push_str(&match row {
            Some(r) => row_words(devices, r).0,
            None => format!("{} · {}", display_name(&p.name), p.channel),
        });
    }
    out
}

fn find<'a>(devices: &'a [Device], id: &str) -> Option<&'a Device> {
    devices.iter().find(|d| d.id == id)
}

/// A device that can be asked what it plays.
fn asked<'a>(devices: &'a [Device], id: &str) -> Option<&'a Device> {
    find(devices, id).filter(|d| d.reachable && d.ports.is_some() && readable(d).is_ok())
}

impl Take {
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The edits TAKE would carry out, those it waits for among them.
    pub fn count(&self) -> usize {
        self.edits
            .iter()
            .filter(|e| matches!(e.fit, Fit::Holds | Fit::Waits))
            .count()
    }

    /// The button's word.
    pub fn word(&self) -> String {
        match self.mode {
            Mode::Locked => "Locked".into(),
            Mode::Direct => "Direct".into(),
            Mode::Edit if self.edits.is_empty() => "Edit".into(),
            Mode::Edit => format!("Take {}", self.count()),
        }
    }

    /// Whether TAKE takes a press: every device of the plan read, and something to take.
    fn ready(&self, live: bool) -> bool {
        live && self.count() > 0 && self.edits.iter().all(|e| e.fit != Fit::Waits)
    }

    /// Every edit against what the devices say now. `live`: the page's own link.
    pub fn check(&mut self, m: &Matrix, devices: &[Device], now: u64, live: bool) {
        if self.mode == Mode::Direct && now.saturating_sub(self.pressed_at) >= DIRECT_MS {
            self.mode = Mode::Locked;
        }
        if self.edits.is_empty() && self.last.is_empty() {
            return;
        }
        let rows = rows_of(m);
        let before = self.count();
        if live {
            self.edits.retain_mut(|e| {
                fit(e, &rows, devices, now);
                // Done elsewhere already: nothing is left to take.
                e.fit != Fit::Changed
                    || !asked(devices, &e.device).is_some_and(|d| e.is(&plays(d, e.output)))
            });
        }
        if self.count() != before {
            self.count_at = Some(now);
        }
        for t in &mut self.last {
            let Some(d) = asked(devices, &t.edit.device) else {
                // Read again when it is back.
                t.now = None;
                t.silent = false;
                continue;
            };
            if t.answered && !t.taken {
                let p = plays(d, t.edit.output);
                t.taken = t.edit.is(&p);
                let words = plays_words(&rows, devices, &p);
                t.now = Some((p, words)).filter(|_| !t.silent);
            }
        }
    }

    /// A press in the matrix in Direct: its time.
    pub fn pressed(&mut self, now: u64) {
        self.pressed_at = now;
    }

    /// A press on the button that said `said` when it went down, at `down`. Whether it is a TAKE:
    /// [`Take::devices`] and [`Take::plan`] then say what to call.
    pub fn press(&mut self, said: &str, down: u64, now: u64, live: bool) -> bool {
        if down < self.rest_until || said != self.word() {
            return false;
        }
        match self.mode {
            Mode::Locked => {
                self.mode = Mode::Edit;
                self.forget();
            }
            Mode::Edit if !self.edits.is_empty() => {
                // One take at a time: the one before has not been answered yet.
                let busy = self.last.iter().any(|t| !t.answered);
                if busy || !self.ready(live) || self.count_at.is_some_and(|at| down < at + REST_MS)
                {
                    return false;
                }
                self.last.clear();
                for edit in std::mem::take(&mut self.edits) {
                    self.last.push(Taken {
                        answered: edit.out_of_it(),
                        error: edit.why.clone(),
                        edit,
                        silent: false,
                        taken: false,
                        now: None,
                    });
                }
                self.ended = None;
                self.mode = Mode::Locked;
                self.rest_until = now + REST_MS;
                return true;
            }
            _ => self.mode = Mode::Locked,
        }
        false
    }

    /// The last take's result goes, once it is over: something else begins.
    fn forget(&mut self) {
        if self.ended.is_some() {
            self.last.clear();
            self.ended = None;
        }
    }

    /// The button held for 0.6 s, pressed at `down`: Direct, or why not.
    pub fn hold(&mut self, down: u64, now: u64) -> String {
        if down < self.rest_until {
            return String::new();
        }
        if !self.edits.is_empty() {
            return format!("{} wait: TAKE or CANCEL first", self.edits.len());
        }
        self.mode = match self.mode {
            Mode::Direct => Mode::Locked,
            _ => Mode::Direct,
        };
        self.forget();
        self.pressed_at = now;
        String::new()
    }

    /// The screen went off or the page was left: Direct ends.
    pub fn away(&mut self) {
        if self.mode == Mode::Direct {
            self.mode = Mode::Locked;
        }
    }

    /// CANCEL: every edit dropped, and locked.
    pub fn cancel(&mut self) -> String {
        let n = self.edits.len();
        self.edits.clear();
        self.mode = Mode::Locked;
        format!("{n} cancelled")
    }

    /// The list is open: what was wrong is seen.
    pub fn opened(&mut self) {
        self.seen = true;
    }

    /// The `n`th edit of the list, dropped.
    pub fn drop_edit(&mut self, n: usize) -> String {
        if n >= self.edits.len() {
            return String::new();
        }
        format!("{} · let go", self.edits.remove(n).said())
    }

    /// A press on the crossing of `row` and `col` in Edit: planned, dropped or, when it had
    /// changed elsewhere, planned anew. What it did, in words.
    pub fn edit(&mut self, m: &Matrix, devices: &[Device], row: &str, col: &str) -> String {
        let rows = rows_of(m);
        let (Some(c), Some(r)) = (
            cross(m, devices, row, col),
            rows.iter().find(|r| r.key == row),
        ) else {
            return "no such crossing".into();
        };
        if self.mode != Mode::Edit {
            return String::new();
        }
        let at = self.edits.iter().position(|e| e.col() == col);
        let anew =
            at.is_some_and(|i| self.edits[i].fit == Fit::Changed && self.edits[i].row == row);
        if let Some(i) = at.filter(|&i| !anew && (self.edits[i].row == row || c.on)) {
            return self.drop_edit(i);
        }
        let (from, short) = row_words(devices, r);
        let to = receive_words(devices, &c.device, c.output);
        let Some(d) = asked(devices, &c.device) else {
            let away = find(devices, &c.device).is_none_or(|d| !d.reachable);
            let why = if away {
                "not reachable"
            } else {
                "being read; try again in a moment"
            };
            return format!("{short} → {to}: {why}");
        };
        let was = plays(d, c.output);
        let edit = Edit {
            on: !c.on,
            out: to[d.name.len()..].trim_start().to_string(),
            device_name: d.name.clone(),
            was_words: plays_words(&rows, devices, &was),
            device: c.device,
            output: c.output,
            row: row.to_string(),
            name: c.name,
            channel: c.channel,
            was,
            fit: Fit::Holds,
            lost_at: None,
            from,
            short,
            why: String::new(),
        };
        if let Err(why) = take_plan(d, &[edit.line()]) {
            return format!("{}: {why}", edit.said());
        }
        if let Some(i) = at {
            self.edits.remove(i);
        }
        let said = edit.said();
        self.plan_edit(edit);
        said
    }

    /// Kept in the list's order: by device, then by output.
    fn plan_edit(&mut self, e: Edit) {
        let key = |e: &Edit| (e.device_name.clone(), e.device.clone(), e.output);
        let at = self.edits.partition_point(|x| key(x) < key(&e));
        self.edits.insert(at, e);
        self.seen = false;
    }

    /// What was not taken, planned again from what plays now: TAKE n.
    pub fn again(&mut self, m: &Matrix, devices: &[Device]) {
        let rows = rows_of(m);
        for t in std::mem::take(&mut self.last) {
            if t.taken {
                continue;
            }
            let mut e = t.edit;
            if let Some(d) = asked(devices, &e.device) {
                e.was = plays(d, e.output);
                e.was_words = plays_words(&rows, devices, &e.was);
                e.fit = Fit::Holds;
            }
            e.lost_at = None;
            if !self.edits.iter().any(|x| x.col() == e.col()) {
                self.plan_edit(e);
            }
        }
        self.mode = Mode::Edit;
    }

    /// The devices of the take under way.
    pub fn devices(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for t in &self.last {
            if !t.answered && !out.contains(&t.edit.device) {
                out.push(t.edit.device.clone());
            }
        }
        out
    }

    /// The calls of the take under way on `d`, as `d` is at this moment: a line whose output has
    /// changed since the press is not carried out.
    pub fn plan(&mut self, d: &Device) -> Plan {
        readable(d)?;
        let mut lines = Vec::new();
        for t in &mut self.last {
            if t.edit.device != d.id || t.answered {
                continue;
            }
            if plays(d, t.edit.output) == t.edit.was {
                lines.push(t.edit.line());
            } else {
                t.answered = true;
                t.error = format!("{} changed elsewhere", t.edit.receive());
            }
        }
        take_plan(d, &lines)
    }

    /// Engine `id` has answered the take, or `error` says why not. `clock`: the time now, as the
    /// screen says it.
    pub fn answered(&mut self, id: &str, error: &str, clock: &str) {
        for t in &mut self.last {
            if t.edit.device == id && !t.answered {
                t.answered = true;
                t.silent = error.starts_with("no answer");
                t.error = if t.silent {
                    "the device did not answer".into()
                } else {
                    error.to_string()
                };
            }
        }
        if self.last.iter().all(|t| t.answered) {
            self.ended = Some(clock.to_string());
            self.seen = false;
        }
    }

    /// The take is over and part of it was not taken.
    fn failed(&self) -> bool {
        self.ended.is_some() && self.last.iter().any(|t| !t.taken)
    }

    /// "4 taken", "3 of 4 taken"; nothing while it is under way.
    fn result(&self) -> String {
        if self.ended.is_none() {
            return String::new();
        }
        let all = self.last.len();
        let n = self.last.iter().filter(|t| t.taken).count();
        if n == all {
            format!("{all} taken")
        } else {
            format!("{n} of {all} taken")
        }
    }

    /// What a draw needs: the button, the line under the tabs, and each crossing's mark.
    pub fn state(&self, m: &Matrix, now: u64, live: bool) -> State {
        let planned = self.mode == Mode::Edit && !self.edits.is_empty();
        let first = |f: Fit| self.edits.iter().find(|e| e.fit == f);
        let failed = self.failed();
        let mut result = self.result();
        if let Some(clock) = &self.ended {
            result.push(' ');
            result.push_str(clock);
        }
        let mut bad = String::new();
        if let Some(e) = first(Fit::Changed)
            .or_else(|| first(Fit::Gone))
            .filter(|_| !self.seen)
        {
            bad.clone_from(&e.why);
        } else if failed && !(planned && self.seen) {
            bad.clone_from(&result);
        }
        let quiet = match self.mode {
            Mode::Locked => result,
            Mode::Edit => match first(Fit::Waits) {
                Some(e) if live => e.why.clone(),
                _ => "Edits wait for TAKE".into(),
            },
            Mode::Direct if now.saturating_sub(self.pressed_at) + DIRECT_SAYS_MS >= DIRECT_MS => {
                "Locks in 30 s".into()
            }
            Mode::Direct => "Each press switches at once".into(),
        };
        State {
            mode: self.mode,
            word: self.word(),
            planned,
            off: planned && !self.ready(live),
            bad,
            quiet,
            failed,
            marks: self.marks(m),
        }
    }

    fn marks(&self, m: &Matrix) -> Vec<[String; 4]> {
        let mut out = Vec::new();
        let mut mark = |row: &str, col: &str, kind: &str, words: &str| {
            out.push([row, col, kind, words].map(String::from));
        };
        let under_way = self.last.iter().filter(|t| !t.answered).map(|t| &t.edit);
        for e in self.edits.iter().chain(under_way) {
            let col = e.col();
            if e.out_of_it() {
                mark(&e.row, &col, "refused", &e.why);
                continue;
            }
            for (row, on) in &m.routes {
                if on.contains_key(&col) && !(e.on && *row == e.row) {
                    mark(row, &col, "going", "planned off");
                }
            }
            if e.on {
                mark(&e.row, &col, "coming", "planned on");
            }
        }
        out
    }

    /// The list: what waits, by device, then how the last take went.
    pub fn list(&self) -> List {
        let mut l = List::default();
        for e in &self.edits {
            let mark = match (e.out_of_it(), e.on) {
                (true, _) => "refused",
                (_, true) => "coming",
                _ => "going",
            };
            let after = match e.out_of_it() {
                true => String::new(),
                _ => format!("was {}", e.was_words),
            };
            l.steps.push(ListStep {
                heading: e.device_name.clone(),
                out: e.out.clone(),
                what: if e.on { e.from.clone() } else { "off".into() },
                mark,
                red: if e.out_of_it() {
                    e.why.clone()
                } else {
                    String::new()
                },
                after,
                cancel: format!("Cancel: {}", e.said()),
            });
        }
        if self.edits.is_empty() {
            l.title = self.result();
        } else {
            l.title = format!("{} planned", self.count());
            l.sub = "Nothing changes until TAKE.".into();
        }
        if self.ended.is_none() {
            return l;
        }
        for taken in [false, true] {
            let n = self.last.iter().filter(|t| t.taken == taken).count();
            if !taken && n > 0 {
                l.again = format!("Plan {n} again");
            }
            for t in self.last.iter().filter(|t| t.taken == taken) {
                let e = &t.edit;
                let (mark, red, after) = if taken {
                    let mark = if e.on { "playing" } else { "none" };
                    (mark, String::new(), format!("was {}", e.was_words))
                } else {
                    let why = if t.error.is_empty() {
                        "not done"
                    } else {
                        &t.error
                    };
                    let after = t.now.as_ref().map_or_else(String::new, |(p, w)| {
                        let plays = if p.is_empty() { "Off" } else { "Plays " };
                        let what = if p.is_empty() { "" } else { w };
                        let same = if *p == e.was { " as before" } else { "" };
                        format!(". {plays}{what}{same}")
                    });
                    ("refused", why.to_string(), after)
                };
                l.steps.push(ListStep {
                    heading: if taken {
                        format!("Taken {n}")
                    } else {
                        "Not taken".into()
                    },
                    out: e.out.clone(),
                    what: if e.on {
                        format!("{} ← {}", e.device_name, e.from)
                    } else {
                        format!("{} · off", e.device_name)
                    },
                    mark,
                    red,
                    after,
                    cancel: String::new(),
                });
            }
        }
        l
    }

    /// The edits as a reload of the page keeps them (and a take under way, whose answers the
    /// reload loses: what became of it is read from the devices).
    pub fn saved(&self) -> String {
        let mut out = String::new();
        let mut one = |e: &Edit, taking: bool| {
            let mut put = |t: &str| {
                out.extend(t.chars().filter(|c| ![FIELD, EDIT].contains(c)));
                out.push(FIELD);
            };
            for t in [
                &e.device,
                &e.row,
                &e.name,
                &e.device_name,
                &e.out,
                &e.from,
                &e.short,
                &e.was_words,
                &e.why,
            ] {
                put(t);
            }
            for n in [
                e.output,
                e.channel,
                u16::from(e.on),
                u16::from(e.fit == Fit::Changed),
                u16::from(taking),
            ] {
                put(&n.to_string());
            }
            for p in &e.was {
                put(&p.name);
                put(&p.channel.to_string());
                put(if p.on { "1" } else { "0" });
            }
            out.push(EDIT);
        };
        for e in &self.edits {
            one(e, false);
        }
        for t in self.last.iter().filter(|t| !t.answered) {
            one(&t.edit, true);
        }
        out
    }

    /// The lock as a page opens: locked, or the edits a reload kept.
    pub fn restored(saved: &str, clock: &str) -> Take {
        let mut t = Take::default();
        for one in saved.split(EDIT) {
            let f: Vec<&str> = one.split(FIELD).collect();
            // Its fields, three for each channel played, and what follows the last mark: "".
            if f.len() < 15 || !f.len().is_multiple_of(3) {
                continue;
            }
            let text = |i: usize| f[i].to_string();
            let num = |i: usize| f[i].parse::<u16>().unwrap_or(0);
            let mut was = Vec::new();
            for i in (14..f.len() - 1).step_by(3) {
                was.push(Plays {
                    name: text(i),
                    channel: num(i + 1),
                    on: num(i + 2) == 1,
                });
            }
            let e = Edit {
                device: text(0),
                row: text(1),
                name: text(2),
                device_name: text(3),
                out: text(4),
                from: text(5),
                short: text(6),
                was_words: text(7),
                why: text(8),
                output: num(9),
                channel: num(10),
                on: num(11) == 1,
                fit: if num(12) == 1 {
                    Fit::Changed
                } else {
                    Fit::Waits
                },
                was,
                lost_at: None,
            };
            if num(13) == 1 {
                t.ended = Some(clock.to_string());
                t.last.push(Taken {
                    edit: e,
                    answered: true,
                    error: String::new(),
                    silent: false,
                    taken: false,
                    now: None,
                });
            } else {
                t.mode = Mode::Edit;
                t.plan_edit(e);
            }
        }
        t
    }
}

/// How `e` stands against what the devices say now.
fn fit(e: &mut Edit, rows: &[RowAt], devices: &[Device], now: u64) {
    if e.fit == Fit::Changed {
        return;
    }
    let d = find(devices, &e.device);
    let (away, why) = match d {
        Some(d) if d.reachable => {
            if asked(devices, &e.device).is_none() {
                (false, format!("{} is being read", e.device_name))
            } else if !ports_of(d).0.iter().any(|p| p.index == e.output) {
                (true, format!("{} not seen", e.receive()))
            } else if plays(d, e.output) != e.was {
                e.fit = Fit::Changed;
                e.why = format!("{} changed elsewhere", e.receive());
                return;
            } else if e.on && !rows.iter().any(|r| r.key == e.row) {
                (true, format!("{} not seen", e.short))
            } else {
                e.fit = Fit::Holds;
                e.lost_at = None;
                e.why.clear();
                return;
            }
        }
        _ => (true, format!("{} is not reachable", e.device_name)),
    };
    e.why = why;
    let since = *e.lost_at.get_or_insert(now);
    e.fit = if away && now.saturating_sub(since) >= LOST_MS {
        Fit::Gone
    } else {
        Fit::Waits
    };
}

/// What each device is called over its columns in the phone's short header: `names` with the
/// width each has (px), measured by `px`. The first that fits, and that no other device could be
/// read as: the whole name; its first words; cut at the end; later words; cut in the middle. A
/// device with one output: its initials.
pub fn short_names(names: &[(String, f64)], px: &dyn Fn(char) -> f64) -> Vec<String> {
    let wide = |t: &str| t.chars().map(px).sum::<f64>();
    let low: Vec<String> = names.iter().map(|n| n.0.to_lowercase()).collect();
    let one = |i: usize| -> String {
        let (name, room) = (&names[i].0, names[i].1);
        let others = || {
            low.iter()
                .enumerate()
                .filter(move |(k, _)| *k != i)
                .map(|(_, m)| m)
        };
        let fits = |t: &str| wide(t) <= room;
        let words: Vec<&str> = name.split_whitespace().collect();
        let has = |t: &str| {
            let t = format!(" {} ", t.to_lowercase());
            others().any(|m| format!(" {m} ").contains(&t))
        };
        // As much of `t` as fits before `end`.
        let cut = |t: &str, end: &str| {
            let mut t = t.trim_end().to_string();
            while !t.is_empty() && !fits(&format!("{t}{end}")) {
                t.pop();
                t.truncate(t.trim_end().len());
            }
            t
        };
        if fits(name) {
            return name.clone();
        }
        if room < 36.0 {
            let first: String = words.iter().filter_map(|w| w.chars().next()).collect();
            return if words.len() > 1 {
                cut(&first.to_ascii_uppercase(), "")
            } else {
                cut(name, "")
            };
        }
        let good = |a: usize, b: usize| {
            let t = words[a..b].join(" ");
            (fits(&t) && !has(&t)).then_some(t)
        };
        if let Some(t) = (1..words.len()).rev().find_map(|k| good(0, k)) {
            return t;
        }
        let t = cut(name, "…");
        if !others().any(|m| m.starts_with(&t.to_lowercase())) {
            return format!("{t}…");
        }
        for a in 1..words.len() {
            for b in (a + 1..=words.len()).rev() {
                if let Some(t) = good(a, b).filter(|t| t.chars().count() > 2) {
                    return t;
                }
            }
        }
        let last: Vec<char> = words.last().map_or(Vec::new(), |w| w.chars().collect());
        let end: String = last[last.len().saturating_sub(3)..].iter().collect();
        format!("{}…{end}", cut(name, &format!("…{end}")))
    };
    (0..names.len()).map(one).collect()
}

/// The column touched last, in words: its device and output, then its kind and its place.
pub fn column_words(m: &Matrix, col: &str) -> Option<(String, String)> {
    for d in m.receives.iter().flat_map(|l| &l.devices) {
        for b in &d.blocks {
            if let Some(c) = b.channels.iter().find(|c| c.key == col) {
                let mut rest = String::new();
                let kind = match b.name.as_str() {
                    "JACK" => "Jack",
                    "APP" => "App",
                    _ => "",
                };
                let place = if d.located == super::location::NO_LOCATION {
                    ""
                } else {
                    d.located.as_str()
                };
                for t in [kind, place] {
                    if !t.is_empty() {
                        rest.push_str(" · ");
                        rest.push_str(t);
                    }
                }
                return Some((format!("{} · {}", d.name, c.label), rest));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
