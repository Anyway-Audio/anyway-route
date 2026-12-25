// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the desktop app has in its folder, read and written by **one thread that does nothing
//! else**: no thread that watches, answers the shell or talks to an engine waits for a disk, so
//! one that hangs keeps no alert back and no window from closing.
//!
//! What is to be written waits in memory, the newest of each state (the list of devices, the
//! engine chosen, the mark) in place of the one before it, and up to [`WAITING`] records of the
//! history. What could not be written is tried again every [`AGAIN`], and that it is not kept is
//! said ([`Disk::trouble`]).
//!
//! One running app writes in a folder. A second copy, which finds the folder's lock held for
//! longer than [`LOCK_WAIT`] (an app that is just ending lets go of it by then), reads, watches
//! and tells as the first does, keeps nothing, and says so.

use std::collections::VecDeque;
use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{lock, CHOSEN};
use crate::awake::{steady_ms, wall_ms, Gap, Marker};
use crate::files::{private, Kept};
use crate::history::{Event, EventKind, Held, History};
use crate::known::Known;
use crate::words;

/// The file one running app holds a lock on.
const LOCK: &str = "app.lock";
/// How long the lock is tried for.
const LOCK_WAIT: Duration = Duration::from_secs(3);
/// How long the start waits for the folder to be read, at most.
const START_WAIT: Duration = Duration::from_secs(10);
/// The most records of the history that wait to be written.
const WAITING: usize = 1_000;
/// How often what the disk did not take is tried again.
const AGAIN: Duration = Duration::from_secs(5);
/// A write under way for longer than this is a disk that does not answer.
const HUNG_MS: u64 = 10_000;
/// How long the end waits for what is still to be written.
const END: Duration = Duration::from_secs(1);

/// What is to be written.
#[derive(Default)]
struct Waiting {
    events: VecDeque<Event>,
    /// Records that are in no file and will not be.
    missed: usize,
    mark: Option<u64>,
    chosen: Option<String>,
    /// The list of devices, and its number.
    known: Option<(u64, String)>,
    /// The app ends: once all is written.
    end: bool,
}

impl Waiting {
    fn any(&self) -> bool {
        !self.events.is_empty()
            || self.mark.is_some()
            || self.chosen.is_some()
            || self.known.is_some()
    }
}

/// Where the app leaves what is to be written.
#[derive(Default)]
struct Mail {
    waiting: Mutex<Waiting>,
    there: Condvar,
    /// Why what was written last is not on the disk.
    trouble: Mutex<Option<String>>,
    /// When the write under way began ([`steady_ms`]); 0: none.
    began: AtomicU64,
}

impl Mail {
    fn leave(&self, what: impl FnOnce(&mut Waiting)) {
        what(&mut lock(&self.waiting));
        self.there.notify_one();
    }
}

pub(super) struct Disk {
    mail: Arc<Mail>,
    held: Held,
    /// Whether this is a second copy: nothing is written.
    pub(super) second: bool,
    /// Hung up once the thread has written all and let go of the folder.
    ended: Option<Receiver<()>>,
}

/// What was in the folder at the start.
pub(super) struct Found {
    pub(super) disk: Disk,
    pub(super) gap: Option<Gap>,
    pub(super) chosen: Option<Vec<u8>>,
    pub(super) known: Known,
}

/// Takes the folder's lock: None when another holds it. A file system that knows no locks counts
/// as one with no other app.
fn take(dir: &Path) -> Option<Option<File>> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    let Ok(file) = private(&mut options).open(dir.join(LOCK)) else {
        return Some(None);
    };
    let began = Instant::now();
    loop {
        match file.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) if began.elapsed() < LOCK_WAIT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(std::fs::TryLockError::WouldBlock) => return None,
            _ => return Some(Some(file)),
        }
    }
}

/// The thread that writes.
struct Writer {
    mail: Arc<Mail>,
    history: History,
    marker: Marker,
    chosen: Kept,
    known: Arc<Kept>,
}

impl Writer {
    /// Writes what is left until the end.
    fn run(mut self) {
        loop {
            let (now, end) = {
                let mail = self.mail.clone();
                let waiting = lock(&mail.waiting);
                let idle = |w: &mut Waiting| !w.any() && !w.end;
                // With something not taken: again after a while, whatever comes.
                let mut waiting = if lock(&mail.trouble).is_some() {
                    let waited = mail.there.wait_timeout_while(waiting, AGAIN, |w| !w.end);
                    waited.unwrap_or_else(PoisonError::into_inner).0
                } else {
                    let waited = mail.there.wait_while(waiting, idle);
                    waited.unwrap_or_else(PoisonError::into_inner)
                };
                let end = waiting.end;
                (std::mem::take(&mut *waiting), end)
            };
            let trouble = self.write(now);
            *lock(&self.mail.trouble) = trouble;
            if end {
                return;
            }
        }
    }

    /// Runs one write, seen from outside while it lasts.
    fn timed<T>(&mut self, write: impl FnOnce(&mut Writer) -> T) -> T {
        self.mail.began.store(steady_ms().max(1), Ordering::SeqCst);
        let done = write(self);
        self.mail.began.store(0, Ordering::SeqCst);
        done
    }

    /// Writes all of `now`; what is not taken waits again, unless a newer one does. Why not, if
    /// so.
    fn write(&mut self, now: Waiting) -> Option<String> {
        let mut back = Waiting {
            missed: now.missed,
            ..Waiting::default()
        };
        // Tried again with no event too: what was missed is still to be said.
        if !now.events.is_empty() || now.missed > 0 || self.history.trouble().is_some() {
            let missed = (now.missed > 0).then(|| Event {
                at: now.events.front().map_or_else(wall_ms, |e| e.at),
                from: 0,
                kind: EventKind::LeftOut,
                engine: String::new(),
                name: String::new(),
                text: words::left_unwritten(now.missed),
            });
            let events: Vec<Event> = missed.into_iter().chain(now.events).collect();
            let new = events.len() - usize::from(now.missed > 0);
            self.timed(|w| w.history.write_out(&events));
            back.missed = match self.history.trouble() {
                Some(_) => now.missed + new,
                None => 0,
            };
        }
        let mut why = self.history.trouble().map(str::to_string);
        if let Some((number, text)) = now.known {
            self.timed(|w| w.known.write(number, &text));
            if let Some(not) = self.known.trouble() {
                why = why.or(Some(not));
                back.known = Some((number, text));
            }
        }
        if let Some(text) = now.chosen {
            self.timed(|w| w.chosen.write(w.chosen.number(), &text));
            if let Some(not) = self.chosen.trouble() {
                why = why.or(Some(not));
                back.chosen = Some(text);
            }
        }
        if let Some(wall) = now.mark {
            if let Err(not) = self.timed(|w| w.marker.mark(wall)) {
                why = why.or(Some(not.to_string()));
                back.mark = Some(wall);
            }
        }
        let mut waiting = lock(&self.mail.waiting);
        waiting.missed += back.missed;
        waiting.known = waiting.known.take().or(back.known);
        waiting.chosen = waiting.chosen.take().or(back.chosen);
        waiting.mark = waiting.mark.or(back.mark);
        why
    }
}

/// Reads the folder, says what was in it, and writes there until the end.
fn serve(dir: &Path, wall: u64, found: Sender<Result<Found, String>>) {
    if let Err(e) = super::make(dir) {
        let said = format!("The app's folder cannot be made ({e}): {}", dir.display());
        let _ = found.send(Err(said));
        return;
    }
    // Before anything is read: the one before may still be writing.
    let lock_file = take(dir);
    let second = lock_file.is_none();
    let history = History::open(dir, crate::history::LIMIT);
    let marker = Marker::new(dir);
    let path = dir.join(CHOSEN);
    let known = Known::load(dir.join(crate::known::FILE));
    let known = if second { known.only_read() } else { known };
    let mail = Arc::new(Mail::default());
    let (open, ended) = channel();
    if !second {
        let mail = mail.clone();
        let hand = move |number, text| {
            mail.leave(|w| {
                if w.known.as_ref().is_none_or(|(n, _)| *n < number) {
                    w.known = Some((number, text));
                }
            });
        };
        known.file().by(hand);
    }
    let writer = Writer {
        mail: mail.clone(),
        history,
        marker,
        chosen: Kept::new(path.clone()),
        known: known.file(),
    };
    let answer = Found {
        disk: Disk {
            mail,
            held: writer.history.held(),
            second,
            ended: (!second).then_some(ended),
        },
        gap: writer.marker.gap(wall),
        chosen: std::fs::read(&path).ok(),
        known,
    };
    // Nobody waits any more: the start gave up.
    if found.send(Ok(answer)).is_err() || second {
        return;
    }
    writer.run();
    drop(lock_file);
    drop(open);
}

impl Disk {
    /// Reads what the folder `dir` holds, at `wall` (ms since 1970), and starts to write there. Err:
    /// why the app cannot start, in a sentence.
    pub(super) fn open(dir: &Path, wall: u64) -> Result<Found, String> {
        let (say, found) = channel();
        let folder = dir.to_path_buf();
        std::thread::Builder::new()
            .name("anyway-disk".into())
            .spawn(move || serve(&folder, wall, say))
            .map_err(|e| format!("The app cannot start: {e}"))?;
        found.recv_timeout(START_WAIT).unwrap_or_else(|why| {
            Err(match why {
                RecvTimeoutError::Timeout => words::folder_hangs(&dir.display().to_string()),
                RecvTimeoutError::Disconnected => "The app cannot start.".to_string(),
            })
        })
    }

    fn leave(&self, what: impl FnOnce(&mut Waiting)) {
        if self.ended.is_some() {
            self.mail.leave(what);
        }
    }

    pub(super) fn events(&self, events: Vec<Event>) {
        if events.is_empty() {
            return;
        }
        let events: Vec<Event> = events.into_iter().map(Event::cut).collect();
        events.iter().for_each(|e| self.held.add(e.clone()));
        self.leave(|w| {
            w.events.extend(events);
            let over = w.events.len().saturating_sub(WAITING);
            w.events.drain(..over);
            w.missed += over;
        });
    }

    pub(super) fn mark(&self, wall: u64) {
        self.leave(|w| w.mark = Some(wall));
    }

    pub(super) fn chosen(&self, text: String) {
        self.leave(|w| w.chosen = Some(text));
    }

    pub(super) fn held(&self) -> Held {
        self.held.clone()
    }

    /// What is not kept, in a sentence; None when all is.
    pub(super) fn trouble(&self) -> Option<String> {
        if self.second {
            return Some(words::SECOND.to_string());
        }
        let began = self.mail.began.load(Ordering::SeqCst);
        if began != 0 && steady_ms().saturating_sub(began) > HUNG_MS {
            return Some(words::not_kept(words::DISK_HANGS));
        }
        let why = lock(&self.mail.trouble).clone();
        why.map(|why| words::not_kept(&why))
    }

    /// [`Disk::trouble`] in a few words.
    pub(super) fn brief(&self) -> Option<&'static str> {
        self.trouble().map(|_| match self.second {
            true => words::SECOND_BRIEF,
            false => words::NOT_KEPT_BRIEF,
        })
    }

    /// Waits until all is written, for [`END`] at most.
    pub(super) fn end(&mut self) {
        let Some(ended) = self.ended.take() else {
            return;
        };
        self.mail.leave(|w| w.end = true);
        let _ = ended.recv_timeout(END);
    }
}

#[cfg(test)]
impl Disk {
    /// One that hangs from the start: its thread never comes back, as long as what is given back
    /// with it is held.
    pub(super) fn hung() -> (Disk, Sender<()>) {
        let (open, ended) = channel();
        let disk = Disk {
            mail: Arc::default(),
            held: Held::default(),
            second: false,
            ended: Some(ended),
        };
        (disk, open)
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
mod tests;
