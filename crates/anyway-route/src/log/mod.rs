// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The program's log: one for as long as it runs, whatever engines come and go in it. Whoever says
//! something puts it in a queue and goes on; a thread of the log's own writes it, at once, so
//! that it is in the file even if the program is killed the next moment. A disk that is full or
//! gone costs entries, which are counted, and never the engine its time: that thread alone
//! touches the log's files, and the program waits a second for it at its start and at its end. (A
//! thread that the system holds in a write to a disk that hangs holds the process too, until the
//! disk answers.)
//!
//! Beside it, [`mark`] tells the next start how this run ended, and `crash` what broke.

pub mod blank;
mod crash;
pub mod entry;
mod files;
mod flood;
pub mod granted;
pub mod mark;
pub mod report;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use anyway_route_core::entry as line_of;
use anyway_route_core::history::rfc3339;
use anyway_route_core::line::{other, path, Area, Built, Level, Line, Sink};
use anyway_route_core::read;

use entry::Stamp;
use files::Files;
use flood::Floods;
use mark::{How, Marks};

/// How often the two clocks are compared, and how far they may part in that time.
const COMPARE_MS: u64 = 10_000;
const JUMP_MS: u64 = 200;
/// The disk is made to keep what was written after an error, this often at most.
const SYNC_MS: u64 = 10_000;
/// After several starts in a row, the ordinary lines of a start are left out for so long.
const BRIEF_MS: u64 = 60_000;
/// How long the start waits for the log's files, and a line of it for room in the queue.
const START_WAITS: Duration = Duration::from_secs(1);

/// The clocks the log goes by.
pub trait Time: Send + Sync {
    /// Milliseconds by a clock nobody can set, and unix milliseconds by the computer's.
    fn now(&self) -> (u64, u64);
    /// How long the computer has slept, where the system tells it apart.
    fn slept_ms(&self) -> Option<u64> {
        None
    }
    /// Whether the computer's clock is synchronised, where the system says.
    fn synced(&self) -> Option<bool> {
        None
    }
    /// Whether the clock nobody can set stands still while the computer sleeps.
    fn sleep_stops_it(&self) -> bool {
        true
    }
}

pub struct Options {
    /// The log's folder; None: it is kept in memory alone.
    pub folder: Option<PathBuf>,
    /// The folder of the mark and the crash note; None: neither is written.
    pub state: Option<PathBuf>,
    /// What the files are named after: the patch file's name without its ending.
    pub stem: String,
    /// For a device with little memory.
    pub small: bool,
    pub version: &'static str,
    pub boot: Option<String>,
    pub time: Arc<dyn Time>,
    /// Told of each panic of a new place, on an ordinary thread.
    pub panics: fn(&Line),
}

/// The names of the files.
pub struct Names {
    pub log: PathBuf,
    pub old: PathBuf,
}

pub fn names(folder: &Path, stem: &str) -> Names {
    Names {
        log: folder.join(format!("{stem}.engine.log")),
        old: folder.join(format!("{stem}.engine.1.log")),
    }
}

pub fn mark_file(folder: &Path, stem: &str) -> PathBuf {
    folder.join(format!("{stem}.mark"))
}

pub fn crash_file(folder: &Path, stem: &str) -> PathBuf {
    folder.join(format!("{stem}.crash"))
}

struct Waiting {
    mono_ms: u64,
    wall_ms: u64,
    id: u32,
    line: Line,
}

/// What an entry takes beside its text.
const APART: usize = 128;

#[derive(Default)]
struct Queue {
    lines: VecDeque<Waiting>,
    bytes: usize,
    /// Left out for want of room, of each level.
    left_out: [u64; 3],
    floods: Floods,
    /// A line of the start waited in vain for room: until there is some, the next do not.
    waited: bool,
    /// The writer has taken lines and not done with them.
    writing: bool,
    /// The run ends, how and why.
    ends: Option<(How, Line)>,
    /// The run ended and the writer is gone, its file let go of.
    gone: bool,
}

struct Inner {
    queue: Mutex<Queue>,
    changed: Condvar,
    slot: crash::Slot,
    /// A panic on the main thread, whole.
    main_panic: Mutex<Option<crash::Panic>>,
    last_panic: Mutex<Option<Line>>,
    panics: fn(&Line),
    time: Arc<dyn Time>,
    began_ms: u64,
    most_bytes: usize,
    /// The entries go into a file, as of the last attempt.
    writes: AtomicBool,
    /// That they do not, or do again: the newest, until it is asked for.
    news: Mutex<Option<Line>>,
}

/// The log, as everybody holds it.
#[derive(Clone)]
pub struct Log(Arc<Inner>);

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|p| p.into_inner())
}

impl Log {
    /// Opens the log and says how the run before ended. The second value is what stands in the
    /// way of its file, if anything does: the log then goes on in memory, and tries again.
    pub fn open(o: Options) -> (Log, Option<Line>) {
        let (began_ms, wall_ms) = o.time.now();
        let log = Log(Arc::new(Inner {
            queue: Mutex::default(),
            changed: Condvar::new(),
            slot: crash::Slot::new(),
            main_panic: Mutex::new(None),
            last_panic: Mutex::new(None),
            panics: o.panics,
            time: o.time.clone(),
            began_ms,
            most_bytes: if o.small { 64 << 10 } else { 256 << 10 },
            writes: AtomicBool::new(false),
            news: Mutex::new(None),
        }));
        {
            let mut q = lock(&log.0.queue);
            q.floods.starts(began_ms);
            // The first entries are the writer's own.
            q.writing = true;
        }
        let (opened, answer) = sync_channel(1);
        let own = log.clone();
        let thread = std::thread::Builder::new()
            .name("route-log".into())
            .spawn(move || Writer::open(own, o, wall_ms, &opened).run());
        let trouble = match answer.recv_timeout(START_WAITS) {
            Ok(trouble) => trouble,
            Err(RecvTimeoutError::Timeout) => Some(line_of!(
                Warn,
                File,
                "the log's disk does not answer: the log is kept in memory until it does"
            )),
            Err(RecvTimeoutError::Disconnected) => {
                Some("there is no log: the system gives no thread for it".into())
            }
        };
        if thread.is_err() {
            // The engine runs without.
            lock(&log.0.queue).gone = true;
        }
        if trouble.is_some() {
            lock(&log.0.news).clone_from(&trouble);
        }
        (log, trouble)
    }

    /// An engine starts, the first or, on a new address, another.
    pub fn engine_starts(&self) {
        let (mono_ms, wall_ms) = self.0.time.now();
        let mut q = lock(&self.0.queue);
        let most = self.0.most_bytes;
        for over in q.floods.starts(mono_ms) {
            q.push_over(most, mono_ms, wall_ms, over);
        }
    }

    /// What is new of the log's own file: that it cannot be written, or can again. For the
    /// history, which people see.
    pub fn news(&self) -> Option<Line> {
        lock(&self.0.news).take()
    }

    /// Whether the entries go into a file now.
    pub fn is_written(&self) -> bool {
        self.0.writes.load(Ordering::Relaxed)
    }

    /// Says a line of the program's own.
    pub fn say(&self, line: impl Into<Line>) {
        self.put(0, line.into(), Duration::ZERO);
    }

    /// Says a line of the start, for which a moment is waited where there is no room. Not with
    /// anything held.
    pub fn start(&self, line: impl Into<Line>) {
        self.put(0, line.into(), START_WAITS);
    }

    fn put(&self, id: u32, line: Line, wait: Duration) {
        let inner = &*self.0;
        let (mono_ms, wall_ms) = inner.time.now();
        let bytes = line.len() + APART;
        // An error finds room where others do not.
        let most = match line.level {
            Level::Error => inner.most_bytes / 4 * 5,
            _ => inner.most_bytes,
        };
        let mut q = lock(&inner.queue);
        if q.gone {
            return;
        }
        for over in q.floods.over(mono_ms, false) {
            q.push_over(inner.most_bytes, mono_ms, wall_ms, over);
        }
        if !q.floods.keeps(&line) {
            return;
        }
        if q.bytes + bytes > most && !wait.is_zero() && !q.waited {
            let full = |q: &mut Queue| q.bytes + bytes > most;
            q = match inner.changed.wait_timeout_while(q, wait, full) {
                Ok((q, _)) => q,
                Err(p) => p.into_inner().0,
            };
            q.waited = q.bytes + bytes > most;
        }
        if q.bytes + bytes > most {
            q.left_out[line.level as usize] += 1;
        } else {
            q.push(mono_ms, wall_ms, id, line);
        }
        drop(q);
        inner.changed.notify_all();
    }

    /// Waits until all that was said is written, for `most` at most.
    pub fn flush(&self, most: Duration) {
        let q = lock(&self.0.queue);
        self.0.changed.notify_all();
        let _ = self.0.changed.wait_timeout_while(q, most, |q| {
            !q.gone
                && (q.writing
                    || self.0.slot.waits()
                    || lock(&self.0.main_panic).is_some()
                    || q.ends.is_some()
                    || !q.lines.is_empty()
                    || q.left_out != [0; 3])
        });
    }

    /// The run ends: says how, leaves the mark for the next start, and has all of it on the disk
    /// within `most`, or goes without.
    pub fn end(&self, how: How, why: Line, most: Duration) {
        // The watchdog's own line, and a panic's, are there already.
        let line = match how {
            How::Watchdog | How::Panic => None,
            How::Stopped => Some(line_of!(Info, Engine, "the program ends, as it was told")),

            How::AtOnce => Some(line_of!(
                Info,
                Engine,
                "the program ends at once: a second Ctrl-C"
            )),

            How::Error => Some(line_of!(Error, Engine, "the program ends: {}", why)),
        };
        if let Some(line) = line {
            self.say(line.of_work());
        }
        // The first word stands.
        lock(&self.0.queue).ends.get_or_insert((how, why));
        self.0.changed.notify_all();
        self.flush(most);
    }

    /// For the panic hook. A panic on the main thread may end the program: it is noted with the
    /// way there, and waited for, if not for long. On any other nothing is waited for.
    pub fn panicked(&self, info: &std::panic::PanicHookInfo) {
        if std::thread::current().name() != Some("main") {
            self.0.slot.leave(info);
            self.0.changed.notify_all();
            return;
        }
        let whole = crash::whole(info);
        *lock(&self.0.last_panic) = Some(told(&whole));
        *lock(&self.0.main_panic) = Some(whole);
        self.flush(START_WAITS);
    }

    /// What the last panic on the main thread said.
    pub fn last_panic(&self) -> Line {
        lock(&self.0.last_panic).clone().unwrap_or("".into())
    }
}

impl Sink for Log {
    fn line(&self, id: u32, line: Line) {
        self.put(id, line, Duration::ZERO);
    }
}

fn told(p: &crash::Panic) -> Line {
    let (thread, place) = (Built(&p.thread), Built(&p.place));
    line_of!(
        Error,
        Engine,
        "a panic in thread {}, at {}: {}",
        thread,
        place,
        other(&p.message)
    )
    .of_work()
}

/// What stands in the way of the log's file.
fn cannot(at: &Path, e: &std::io::Error) -> Line {
    let (at, why) = (path(at), other(e));
    match files::is_held(e) {
        true => line_of!(
            Warn,
            File,
            "another program writes the log {}: this run's is kept in memory until that ends",
            at
        ),
        false => line_of!(
            Warn,
            File,
            "the log {} cannot be written ({}): it is kept in memory, and tried again every minute",
            at,
            why
        ),
    }
}

/// The last run that the log's files tell of; 0 for none.
fn last_run(names: &Names) -> u32 {
    [&names.log, &names.old]
        .iter()
        .find_map(|f| {
            let end = read::tail(f, 64 << 10).ok()?;
            end.lines()
                .rev()
                .find_map(|l| entry::read(l).map(|e| e.run))
        })
        .unwrap_or(0)
}

impl Queue {
    /// A line that says how many of a kind were not kept. While the writer cannot get on, these
    /// would pile up a minute at a time without end: with no room they are counted into the one
    /// line that says how many entries were left out.
    fn push_over(&mut self, most: usize, mono_ms: u64, wall_ms: u64, line: Line) {
        let most = match line.level {
            Level::Error => most / 4 * 5,
            _ => most,
        };
        if self.bytes + line.len() + APART > most {
            self.left_out[line.level as usize] += 1;
        } else {
            self.push(mono_ms, wall_ms, 0, line);
        }
    }

    fn push(&mut self, mono_ms: u64, wall_ms: u64, id: u32, line: Line) {
        self.bytes += line.len() + APART;
        self.lines.push_back(Waiting {
            mono_ms,
            wall_ms,
            id,
            line,
        });
    }
}

/// The file cannot be written.
struct Failing {
    /// For people, once.
    told: Line,
    why: Line,
    from_ms: u64,
    again_ms: u64,
    /// Entries that memory had no room for.
    missing: u64,
}

impl Failing {
    fn new(at: &Path, e: &std::io::Error, mono_ms: u64, wall_ms: u64) -> Failing {
        Failing {
            told: cannot(at, e),
            why: line_of!(Warn, File, "{}", other(e)),
            from_ms: wall_ms,
            again_ms: mono_ms + files::RETRY.as_millis() as u64,
            missing: 0,
        }
    }
}

/// The log's thread.
struct Writer {
    log: Log,
    run: u32,
    number: u64,
    /// None: in memory alone.
    files: Option<Files>,
    failing: Option<Failing>,
    /// Entries as they are written, that are not in the file; the newest.
    kept: VecDeque<String>,
    kept_bytes: usize,
    synced: Option<bool>,
    /// The clocks at the last comparison.
    compared: (u64, u64, Option<u64>),
    /// An error was written and the disk was not made to keep it yet.
    sync_waits: bool,
    sync_at_ms: u64,
    marks: Option<Marks>,
    notes: crash::Notes,
    /// Several starts in a row: of this one the ordinary lines are left out, so many so far.
    brief: Option<u64>,
    /// Whether the file is written, as was told.
    told_written: bool,
}

impl Writer {
    /// Opens the files, answers what stands in their way, and begins the log.
    fn open(log: Log, o: Options, wall_ms: u64, opened: &SyncSender<Option<Line>>) -> Writer {
        let began_ms = log.0.began_ms;
        let folder = o.folder.as_deref();
        let mut files = folder.map(|f| {
            let n = names(f, &o.stem);
            Files::new(n.log, n.old, if o.small { 1 << 20 } else { 4 << 20 })
        });
        let failing = files.as_mut().and_then(|f| {
            let e = f.open().err()?;
            Some(Failing::new(f.path(), &e, began_ms, wall_ms))
        });
        let last = folder.map_or(0, |f| last_run(&names(f, &o.stem)));
        // Beside the log only by whoever writes it.
        let beside = folder.filter(|_| failing.is_none());
        let state = o.state.as_deref();
        let marks = state
            .map(|s| Marks::begin(s, beside, &o.stem, last, o.version, o.boot.clone(), wall_ms));
        let run = marks.as_ref().map_or(last + 1, Marks::run);
        let in_a_row = marks.as_ref().and_then(Marks::starts_in_a_row);
        let before = marks.as_ref().and_then(Marks::before);
        let crash = state.map(|s| crash_file(s, &o.stem));
        let mut writer = Writer {
            run,
            number: 0,
            files,
            failing,
            kept: VecDeque::new(),
            kept_bytes: 0,
            synced: o.time.synced(),
            compared: (began_ms, wall_ms, o.time.slept_ms()),
            sync_waits: false,
            sync_at_ms: 0,
            marks,
            notes: crash::Notes::new(crash, run),
            brief: in_a_row.map(|_| 0),
            told_written: true,
            log,
        };
        let version = Built(o.version);
        let first = match in_a_row {
            Some(n) => line_of!(Error, Engine, "started again, {} times in 10 minutes: version {}; the ordinary lines of the first minute are left out", n, version),
            None => {
                let pid = std::process::id();
                line_of!(Info, Engine, "the program starts: version {}, process {}", version, pid)
            }
        };
        for line in std::iter::once(first).chain(before) {
            writer.add(began_ms, wall_ms, 0, &line);
        }
        writer
            .log
            .0
            .writes
            .store(writer.writes(), Ordering::Relaxed);
        let trouble = writer.failing.as_ref().map(|f| f.told.clone());
        let fine = trouble.is_none();
        // Nobody listens any more: that the disk does not answer was told.
        let late = opened.send(trouble).is_err();
        writer.told_written = fine && !late;
        writer.write(began_ms, wall_ms, false);
        writer.tell();
        if let Some(marks) = &mut writer.marks {
            marks.write(wall_ms);
        }
        writer
    }

    fn run(mut self) {
        loop {
            let (lines, left_out, ends) = self.take();
            let inner = self.log.0.clone();
            let (mono_ms, wall_ms) = inner.time.now();
            let since_ms = mono_ms.saturating_sub(inner.began_ms);
            self.compare(mono_ms, wall_ms);
            let mut urgent = false;
            for w in lines {
                if let Some(brief) = &mut self.brief {
                    if w.line.level == Level::Info && !w.line.is_of_work() {
                        *brief += 1;
                        continue;
                    }
                }
                urgent |= w.line.level == Level::Error;
                self.add(w.mono_ms, w.wall_ms, w.id, &w.line);
            }
            if left_out != [0; 3] {
                let [e, w, i] = left_out;
                let line = line_of!(Warn, Engine, "{} entries were left out here, for want of room: {} errors, {} warnings, {} others", e + w + i, e, w, i);
                self.add(mono_ms, wall_ms, 0, &line);
            }
            urgent |= self.panics(mono_ms, wall_ms);
            if ends.is_some() || since_ms >= BRIEF_MS {
                if let Some(n) = self.brief.take().filter(|n| *n > 0) {
                    let line = line_of!(Info, Engine, "{} entries of this start were left out", n);
                    self.add(mono_ms, wall_ms, 0, &line);
                }
            }
            self.write(mono_ms, wall_ms, ends.is_some());
            self.tell();
            let is_last = ends.is_some();
            if let Some(marks) = &mut self.marks {
                match ends {
                    Some((how, why)) => marks.end(how, why, wall_ms),
                    None => marks.goes_on(since_ms, wall_ms),
                }
            }
            self.sync_waits |= urgent;
            if is_last || (self.sync_waits && mono_ms >= self.sync_at_ms) {
                self.sync_waits = false;
                self.sync_at_ms = mono_ms + SYNC_MS;
                if let Some(f) = &self.files {
                    f.sync();
                }
            }
            if is_last {
                self.files = None;
                lock(&inner.queue).gone = true;
                inner.changed.notify_all();
                return;
            }
        }
    }

    /// Waits for something to write, or until the clocks are to be compared.
    fn take(&mut self) -> (VecDeque<Waiting>, [u64; 3], Option<(How, Line)>) {
        let inner = &self.log.0;
        let mut q = lock(&inner.queue);
        q.writing = false;
        inner.changed.notify_all();
        let panicked = inner.slot.waits() || lock(&inner.main_panic).is_some();
        if q.lines.is_empty() && q.left_out == [0; 3] && q.ends.is_none() && !panicked {
            let wait = Duration::from_millis(COMPARE_MS);
            q = match inner.changed.wait_timeout(q, wait) {
                Ok((q, _)) => q,
                Err(p) => p.into_inner().0,
            };
        }
        let (mono_ms, wall_ms) = inner.time.now();
        let ends = q.ends.take();
        for over in q.floods.over(mono_ms, ends.is_some()) {
            q.push_over(inner.most_bytes, mono_ms, wall_ms, over);
        }
        q.writing = true;
        q.bytes = 0;
        q.waited = false;
        let taken = std::mem::take(&mut q.lines);
        let left_out = std::mem::take(&mut q.left_out);
        drop(q);
        // There is room again.
        inner.changed.notify_all();
        (taken, left_out, ends)
    }

    /// Says when the computer's clock was set, or the computer slept: the times before and after
    /// do not fit together.
    fn compare(&mut self, mut mono_ms: u64, mut wall_ms: u64) {
        let time = self.log.0.time.clone();
        let (mono_was, wall_was, slept_was) = self.compared;
        let apart = |mono_ms: u64, wall_ms: u64| {
            wall_ms as i64 - wall_was as i64 - mono_ms.saturating_sub(mono_was) as i64
        };
        let is_far = |by: i64| by.unsigned_abs() > JUMP_MS;
        if is_far(apart(mono_ms, wall_ms)) {
            // The two are read one after the other, and a busy computer may have stopped this
            // thread between.
            (mono_ms, wall_ms) = time.now();
        }
        let mut moved = apart(mono_ms, wall_ms);
        let due = mono_ms.saturating_sub(mono_was) >= COMPARE_MS;
        if !due && !is_far(moved) {
            return;
        }
        if due && self.files.as_mut().is_some_and(Files::is_gone) {
            let line =
                "the log's file was deleted or moved away while the program ran: this is a new one";
            self.add(
                mono_ms,
                wall_ms,
                0,
                &Line::from(line).at(Level::Warn).of(Area::File),
            );
        }
        let slept = time.slept_ms();
        self.synced = time.synced();
        self.compared = (mono_ms, wall_ms, slept);
        let told_apart = slept.zip(slept_was).map(|(is, was)| is.saturating_sub(was));
        if let Some(slept) = told_apart.filter(|s| *s > JUMP_MS) {
            moved -= slept as i64;
            let line = line_of!(
                Info,
                Clock,
                "the computer slept for {}",
                Built(length(slept))
            );
            self.add(mono_ms, wall_ms, 0, &line);
        }
        if is_far(moved) {
            let sign = if moved < 0 { "-" } else { "+" };
            let by = Built(length(moved.unsigned_abs()));
            let or_slept = moved > 0 && told_apart.is_none() && time.sleep_stops_it();
            let why = if or_slept {
                " (set, or the computer slept)"
            } else {
                " (it was set)"
            };
            let line = line_of!(
                Warn,
                Clock,
                "the computer's clock moved by {}{}{}",
                sign,
                by,
                why
            );
            self.add(mono_ms, wall_ms, 0, &line);
        }
    }

    /// Tells and notes the panics that threads left.
    fn panics(&mut self, mono_ms: u64, wall_ms: u64) -> bool {
        let inner = self.log.0.clone();
        let since_ms = mono_ms.saturating_sub(inner.began_ms);
        let mut any = false;
        for p in [lock(&inner.main_panic).take(), inner.slot.take()] {
            let Some(p) = p else { continue };
            if self.notes.is_new(&p) {
                any = true;
                let line = told(&p);
                (inner.panics)(&line);
                self.add(mono_ms, wall_ms, 0, &line);
            }
            self.notes.add(wall_ms, since_ms, p);
        }
        inner.slot.told();
        self.notes.write(since_ms, false);
        any
    }

    fn writes(&self) -> bool {
        self.files.is_some() && self.failing.is_none()
    }

    /// For the history: that the file is not written any more, or is again.
    fn tell(&mut self) {
        let writes = self.writes();
        self.log.0.writes.store(writes, Ordering::Relaxed);
        let Some(files) = &self.files else { return };
        if writes != self.told_written {
            self.told_written = writes;
            let line = match &self.failing {
                Some(f) => f.told.clone(),
                None => line_of!(
                    Info,
                    File,
                    "the log {} is written again",
                    path(files.path())
                ),
            };
            *lock(&self.log.0.news) = Some(line);
        }
    }

    /// Makes an entry of a line, to be written.
    fn add(&mut self, mono_ms: u64, wall_ms: u64, id: u32, line: &Line) {
        self.number += 1;
        let at = Stamp {
            run: self.run,
            number: self.number,
            wall_ms,
            since_ms: mono_ms.saturating_sub(self.log.0.began_ms),
            synced: self.synced,
        };
        let text = entry::write(&at, id, line);
        self.kept_bytes += text.len();
        self.kept.push_back(text);
        // Only what cannot be written stays, and of that the newest.
        if self.failing.is_some() || self.files.is_none() {
            while self.kept_bytes > self.log.0.most_bytes {
                let Some(gone) = self.kept.pop_front() else {
                    break;
                };
                self.kept_bytes -= gone.len();
                if let Some(f) = &mut self.failing {
                    f.missing += 1;
                }
            }
        }
    }

    /// `is_last`: the run ends, and there is no other time to try.
    fn write(&mut self, mono_ms: u64, wall_ms: u64, is_last: bool) {
        let ready = self.failing.as_ref().is_none_or(|f| mono_ms >= f.again_ms) || is_last;
        if self.files.is_none() || !ready || (self.kept.is_empty() && self.failing.is_none()) {
            return;
        }
        if let Some(f) = self.failing.take() {
            // Told after what was kept, whose first number shows where the gap is.
            let (from, to) = (Built(rfc3339(f.from_ms)), Built(rfc3339(wall_ms)));
            let line = line_of!(Warn, File, "the log could not be written from {} to {}: {} entries are missing before the {} above ({})", from, to, f.missing, self.kept.len(), f.why);
            self.add(mono_ms, wall_ms, 0, &line);
            let done = self.put(mono_ms);
            if done.is_err() {
                // The next attempt tells it anew.
                if let Some(told) = self.kept.pop_back() {
                    self.kept_bytes -= told.len();
                }
                let again_ms = mono_ms + files::RETRY.as_millis() as u64;
                self.failing = Some(Failing { again_ms, ..f });
            }
            return;
        }
        if let Err(e) = self.put(mono_ms) {
            let at = self.files.as_ref().map_or(Path::new(""), Files::path);
            self.failing = Some(Failing::new(at, &e, mono_ms, wall_ms));
        }
    }

    /// Writes all that is kept, whole or not at all.
    fn put(&mut self, mono_ms: u64) -> std::io::Result<()> {
        let Some(files) = &mut self.files else {
            return Ok(());
        };
        let all: Vec<&str> = self.kept.iter().map(String::as_str).collect();
        files.write(all.concat().as_bytes(), mono_ms)?;
        self.kept.clear();
        self.kept_bytes = 0;
        Ok(())
    }
}

/// "3 h 12 min 4 s", "1.2 s".
fn length(ms: u64) -> String {
    let s = ms / 1000;
    match (s / 3600, s / 60 % 60) {
        (0, 0) => format!("{:.1} s", ms as f64 / 1000.0),
        (0, min) => format!("{min} min {} s", s % 60),
        (h, min) => format!("{h} h {min} min {} s", s % 60),
    }
}
