// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The program's log: one for as long as it runs, whatever engines come and go in it. Whoever says
//! something puts it in a queue and goes on; a thread of the log's own writes it, at once, so
//! that it is in the file even if the program is killed the next moment. A disk that is full or
//! gone costs entries, which are counted, and never the engine its time.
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
mod tests;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use anyway_route_core::entry as line_of;
use anyway_route_core::history::rfc3339;
use anyway_route_core::line::{other, path, Built, Level, Line, Sink};

use entry::Stamp;
use files::Files;
use flood::Floods;
use mark::{How, Marks};

/// How often the two clocks are compared, and how far they may part in that time.
const COMPARE_MS: u64 = 10_000;
const JUMP_MS: u64 = 200;
/// The disk is made to keep what was written after an error, this often at most.
const SYNC_MS: u64 = 10_000;
/// As long the program is taken to be starting, for [`Floods`].
const STARTING_MS: u64 = 30_000;
/// After several starts in a row, the ordinary lines of a start are left out for so long.
const BRIEF_MS: u64 = 60_000;
/// How long a line of the start waits for room in the queue.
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
    /// Ordinary lines left out of a brief start.
    brief: u64,
    /// The writer has taken lines and not done with them.
    writing: bool,
    ends: bool,
    /// The run ended and the writer is gone, its file let go of.
    gone: bool,
}

struct Inner {
    queue: Mutex<Queue>,
    changed: Condvar,
    slot: crash::Slot,
    notes: Mutex<crash::Notes>,
    marks: Mutex<Option<Marks>>,
    last_panic: Mutex<Option<Line>>,
    panics: fn(&Line),
    time: Arc<dyn Time>,
    began_ms: u64,
    most_bytes: usize,
    /// Several starts in a row: one short line of each.
    brief: bool,
    /// The entries go into a file, as of the last attempt.
    writes: AtomicBool,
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
        let time = o.time;
        let (began_ms, wall_ms) = time.now();
        let (limit, memory) = if o.small {
            (1 << 20, 64 << 10)
        } else {
            (4 << 20, 256 << 10)
        };
        let mut files = o.folder.as_deref().map(|f| {
            let n = names(f, &o.stem);
            Files::new(n.log, n.old, limit)
        });
        let opened = files.as_mut().map(|f| (f.open(), f.path().to_path_buf()));
        let trouble = opened.and_then(|(done, at)| {
            done.err().map(|e| {
                let (at, why) = (path(&at), other(&e));
                let line = match files::is_held(&e) {
                    true => line_of!(Warn, File, "another program writes the log {}: this run's is kept in memory until that ends", at),
                    false => line_of!(Warn, File, "the log {} cannot be written ({}): it is kept in memory, and tried again every minute", at, why),
                };
                (line, reason(&e))
            })
        });
        let (trouble, reason) = trouble.unzip();
        let last = o
            .folder
            .as_deref()
            .map_or(0, |f| last_run(&names(f, &o.stem)));
        let marks = o.state.as_ref().map(|state| {
            let mut places = vec![mark_file(state, &o.stem)];
            let beside = o.folder.as_deref().map(|f| mark_file(f, &o.stem));
            places.extend(beside.filter(|b| *b != places[0]));
            Marks::begin(places, last, o.version, o.boot, wall_ms)
        });
        let run = marks.as_ref().map_or(last + 1, Marks::run);
        let in_a_row = marks.as_ref().and_then(Marks::starts_in_a_row);
        let before = marks.as_ref().and_then(Marks::before);
        let crash = o.state.as_deref().map(|s| crash_file(s, &o.stem));
        let log = Log(Arc::new(Inner {
            queue: Mutex::default(),
            changed: Condvar::new(),
            slot: crash::Slot::new(),
            notes: Mutex::new(crash::Notes::new(crash, run)),
            marks: Mutex::new(marks),
            last_panic: Mutex::new(None),
            panics: o.panics,
            time: time.clone(),
            began_ms,
            most_bytes: memory,
            brief: in_a_row.is_some(),
            writes: AtomicBool::new(files.is_some() && trouble.is_none()),
        }));
        let failed = reason.map(|why| Failing {
            why,
            from_ms: wall_ms,
            again_ms: began_ms + files::RETRY.as_millis() as u64,
            missing: 0,
        });
        let writer = Writer {
            log: log.clone(),
            run,
            number: 0,
            files,
            failing: failed,
            kept: VecDeque::new(),
            kept_bytes: 0,
            synced: time.synced(),
            compared: (began_ms, wall_ms, time.slept_ms()),
            sync_waits: false,
            sync_at_ms: 0,
        };
        // With no thread to be had there is no log, and the engine runs.
        let thread = std::thread::Builder::new().name("route-log".into());
        if thread.spawn(move || writer.run()).is_err() {
            lock(&log.0.queue).gone = true;
            log.0.writes.store(false, Ordering::Relaxed);
        }
        let version = Built(o.version);
        match in_a_row {
            Some(n) => log.start(line_of!(
                Error,
                Engine,
                "started again, {} times in 10 minutes: version {}, its start is not told again",
                n,
                version
            )),
            None => {
                let pid = std::process::id();
                log.start(line_of!(
                    Info,
                    Engine,
                    "the program starts: version {}, process {}",
                    version,
                    pid
                ));
            }
        }
        if let Some(before) = before {
            log.start(before);
        }
        if let Some(t) = &trouble {
            log.start(t.clone());
        }
        (log, trouble)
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
        let since_ms = mono_ms.saturating_sub(inner.began_ms);
        let starting = since_ms < STARTING_MS;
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
        if inner.brief && since_ms < BRIEF_MS && line.level != Level::Error {
            q.brief += 1;
            return;
        }
        for over in q.floods.minute_over(mono_ms) {
            q.push(mono_ms, wall_ms, 0, over);
        }
        if !q.floods.keeps(&line, starting) {
            return;
        }
        if q.bytes + bytes > most && !wait.is_zero() {
            let room = |q: &mut Queue| q.bytes + bytes > most;
            q = match inner.changed.wait_timeout_while(q, wait, room) {
                Ok((q, _)) => q,
                Err(p) => p.into_inner().0,
            };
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
        let _ = self.0.changed.wait_timeout_while(q, most, |q| {
            !q.gone
                && (q.writing
                    || self.0.slot.waits()
                    || q.ends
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
            self.say(line);
        }
        lock(&self.0.queue).ends = true;
        self.0.changed.notify_all();
        let (_, wall_ms) = self.0.time.now();
        if let Some(marks) = lock(&self.0.marks).as_mut() {
            marks.end(how, why, wall_ms);
        }
        self.flush(most);
    }

    /// For the panic hook. On the main thread the note is written at once, since its panic may
    /// end the program; on any other nothing is waited for, and the writer makes it.
    pub fn panicked(&self, info: &std::panic::PanicHookInfo) {
        if std::thread::current().name() != Some("main") {
            self.0.slot.leave(info);
            self.0.changed.notify_all();
            return;
        }
        let whole = crash::whole(info);
        let line = told(&whole);
        *lock(&self.0.last_panic) = Some(line.clone());
        let (mono_ms, wall_ms) = self.0.time.now();
        let since_ms = mono_ms.saturating_sub(self.0.began_ms);
        let new = lock(&self.0.notes).add(wall_ms, since_ms, whole);
        if new {
            (self.0.panics)(&line);
            self.say(line);
        }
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

fn reason(e: &std::io::Error) -> Line {
    line_of!(Warn, File, "{}", other(e))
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
}

/// The last run that the log's files tell of; 0 for none.
fn last_run(names: &Names) -> u32 {
    [&names.log, &names.old]
        .iter()
        .find_map(|f| {
            let end = tail(f, 64 << 10)?;
            end.lines()
                .rev()
                .find_map(|l| entry::read(l).map(|e| e.run))
        })
        .unwrap_or(0)
}

/// The last `most` bytes of a file, as text.
pub fn tail(file: &Path, most: u64) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(file).ok()?;
    let len = f.seek(SeekFrom::End(0)).ok()?;
    f.seek(SeekFrom::Start(len.saturating_sub(most))).ok()?;
    let mut bytes = Vec::new();
    f.take(most).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

impl Queue {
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
    why: Line,
    from_ms: u64,
    again_ms: u64,
    /// Entries that memory had no room for.
    missing: u64,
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
}

impl Writer {
    fn run(mut self) {
        loop {
            let (lines, left_out, ends) = self.take();
            let inner = self.log.0.clone();
            let (mono_ms, wall_ms) = inner.time.now();
            self.compare(mono_ms, wall_ms);
            let mut urgent = false;
            for w in lines {
                urgent |= w.line.level == Level::Error;
                self.add(w.mono_ms, w.wall_ms, w.id, &w.line);
            }
            if left_out != [0; 3] {
                let [e, w, i] = left_out;
                let line = line_of!(Warn, Engine, "{} entries were left out here, for want of room: {} errors, {} warnings, {} others", e + w + i, e, w, i);
                self.add(mono_ms, wall_ms, 0, &line);
            }
            urgent |= self.panics(mono_ms, wall_ms);
            self.write(mono_ms, wall_ms);
            let writes = self.files.is_some() && self.failing.is_none();
            inner.writes.store(writes, Ordering::Relaxed);
            self.sync_waits |= urgent;
            if ends || (self.sync_waits && mono_ms >= self.sync_at_ms) {
                self.sync_waits = false;
                self.sync_at_ms = mono_ms + SYNC_MS;
                if let Some(f) = &self.files {
                    f.sync();
                }
            }
            if ends {
                self.files = None;
                lock(&inner.queue).gone = true;
                inner.changed.notify_all();
                return;
            }
        }
    }

    /// Waits for something to write, or until the clocks are to be compared.
    fn take(&mut self) -> (VecDeque<Waiting>, [u64; 3], bool) {
        let inner = &self.log.0;
        let mut q = lock(&inner.queue);
        q.writing = false;
        inner.changed.notify_all();
        if q.lines.is_empty() && q.left_out == [0; 3] && !q.ends {
            let wait = Duration::from_millis(COMPARE_MS);
            q = match inner.changed.wait_timeout(q, wait) {
                Ok((q, _)) => q,
                Err(p) => p.into_inner().0,
            };
        }
        let (mono_ms, wall_ms) = inner.time.now();
        let since_ms = mono_ms.saturating_sub(inner.began_ms);
        for over in q.floods.minute_over(mono_ms) {
            q.push(mono_ms, wall_ms, 0, over);
        }
        if inner.brief && since_ms >= BRIEF_MS && q.brief > 0 {
            let n = std::mem::take(&mut q.brief);
            let line = line_of!(
                Info,
                Engine,
                "this start goes on: {} entries of it were left out",
                n
            );
            q.push(mono_ms, wall_ms, 0, line);
        }
        q.writing = true;
        q.bytes = 0;
        let ends = std::mem::take(&mut q.ends);
        let taken = std::mem::take(&mut q.lines);
        let left_out = std::mem::take(&mut q.left_out);
        drop(q);
        // There is room again.
        inner.changed.notify_all();
        (taken, left_out, ends)
    }

    /// Says when the computer's clock was set, or the computer slept: the times before and after
    /// do not fit together.
    fn compare(&mut self, mono_ms: u64, wall_ms: u64) {
        let (mono_was, wall_was, slept_was) = self.compared;
        let passed = mono_ms.saturating_sub(mono_was);
        if passed < COMPARE_MS {
            return;
        }
        let time = self.log.0.time.clone();
        let slept = time.slept_ms();
        self.synced = time.synced();
        self.compared = (mono_ms, wall_ms, slept);
        let told_apart = slept.zip(slept_was).map(|(is, was)| is.saturating_sub(was));
        let mut moved = wall_ms as i64 - wall_was as i64 - passed as i64;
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
        if moved.unsigned_abs() > JUMP_MS {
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

    /// Notes of the panics that threads left.
    fn panics(&mut self, mono_ms: u64, wall_ms: u64) -> bool {
        let since_ms = mono_ms.saturating_sub(self.log.0.began_ms);
        let left = self.log.0.slot.take();
        let inner = self.log.0.clone();
        let mut notes = lock(&inner.notes);
        let Some(p) = left else {
            notes.write(since_ms, false);
            return false;
        };
        let line = told(&p);
        let new = notes.add(wall_ms, since_ms, p);
        drop(notes);
        inner.slot.told();
        if new {
            (inner.panics)(&line);
            self.add(mono_ms, wall_ms, 0, &line);
        }
        new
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

    fn write(&mut self, mono_ms: u64, wall_ms: u64) {
        let ready = self.failing.as_ref().is_none_or(|f| mono_ms >= f.again_ms);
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
            self.failing = Some(Failing {
                why: reason(&e),
                from_ms: wall_ms,
                again_ms: mono_ms + files::RETRY.as_millis() as u64,
                missing: 0,
            });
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
