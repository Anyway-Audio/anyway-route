// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the desktop app writes in its folder, on a thread of its own: a disk that hangs keeps no
//! alert back and no window from closing. One running app writes in a folder; a second copy
//! reads, watches and tells as the first does, keeps nothing, and says so.

use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{lock, CHOSEN};
use crate::awake::{steady_ms, Gap, Marker};
use crate::files::{private, Kept};
use crate::history::{Event, Held, History};
use crate::words;

/// The file one running app holds a lock on.
const LOCK: &str = "app.lock";
/// What may wait to be written.
const WAITING: usize = 256;
/// A write under way for longer than this is a disk that does not answer.
const HUNG_MS: u64 = 10_000;
/// How long the end waits for what is still to be written.
const END: Duration = Duration::from_secs(1);

enum Job {
    Events(Vec<Event>),
    Mark(u64),
    Chosen(String),
    /// Told once all before it is written.
    End(SyncSender<()>),
}

#[derive(Default)]
struct State {
    /// Why what was written last is not on the disk.
    trouble: Mutex<Option<String>>,
    /// When the write under way began ([`steady_ms`]); 0: none.
    began: AtomicU64,
}

pub(super) struct Disk {
    /// None for a second copy: nothing is written.
    to: Option<SyncSender<Job>>,
    state: Arc<State>,
    held: Held,
    /// Whether this is a second copy.
    pub(super) second: bool,
}

/// What was in the folder at the start.
pub(super) struct Found {
    pub(super) disk: Disk,
    pub(super) gap: Option<Gap>,
    pub(super) chosen: Option<Vec<u8>>,
}

/// Takes the folder's lock: None when another holds it. A file system that knows no locks counts
/// as one with no other app.
fn take(dir: &Path) -> Option<Option<File>> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    let Ok(file) = private(&mut options).open(dir.join(LOCK)) else {
        return Some(None);
    };
    match file.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => None,
        _ => Some(Some(file)),
    }
}

impl Disk {
    /// Reads what the folder `dir` holds, at `wall` (ms since 1970), and starts to write there.
    pub(super) fn open(dir: &Path, wall: u64) -> Found {
        let held_lock = take(dir);
        let mut history = History::open(dir, crate::history::LIMIT);
        let (held, state) = (history.held(), Arc::new(State::default()));
        let marker = Marker::new(dir);
        let gap = marker.gap(wall);
        let path = dir.join(CHOSEN);
        let chosen = std::fs::read(&path).ok();
        let second = held_lock.is_none();
        let mut to = None;
        if let Some(lock_file) = held_lock {
            let (sender, jobs) = sync_channel::<Job>(WAITING);
            let kept = Kept::new(path);
            let shared = state.clone();
            let started = std::thread::Builder::new()
                .name("anyway-disk".into())
                .spawn(move || {
                    // Held for as long as this thread writes.
                    let _lock_file = lock_file;
                    for job in jobs {
                        shared.began.store(steady_ms().max(1), Ordering::SeqCst);
                        match job {
                            Job::Events(events) => history.write_out(&events),
                            Job::Mark(wall) => marker.mark(wall),
                            Job::Chosen(text) => kept.write(kept.number(), &text),
                            Job::End(done) => {
                                drop(done);
                                return;
                            }
                        }
                        let why = history.trouble().map(str::to_string);
                        *lock(&shared.trouble) = why.or_else(|| kept.trouble());
                        shared.began.store(0, Ordering::SeqCst);
                    }
                });
            to = started.is_ok().then_some(sender);
        }
        let disk = Disk {
            to,
            state,
            held,
            second,
        };
        Found { disk, gap, chosen }
    }

    fn send(&self, job: Job) {
        let Some(to) = &self.to else { return };
        if let Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) = to.try_send(job) {
            *lock(&self.state.trouble) = Some(words::DISK_HANGS.to_string());
        }
    }

    pub(super) fn events(&self, events: Vec<Event>) {
        if events.is_empty() {
            return;
        }
        let events: Vec<Event> = events.into_iter().map(Event::cut).collect();
        events.iter().for_each(|e| self.held.add(e.clone()));
        self.send(Job::Events(events));
    }

    pub(super) fn mark(&self, wall: u64) {
        self.send(Job::Mark(wall));
    }

    pub(super) fn chosen(&self, text: String) {
        self.send(Job::Chosen(text));
    }

    pub(super) fn held(&self) -> Held {
        self.held.clone()
    }

    /// What is not kept, in a sentence; None when all is.
    pub(super) fn trouble(&self) -> Option<String> {
        if self.second {
            return Some(words::SECOND.to_string());
        }
        let began = self.state.began.load(Ordering::SeqCst);
        if began != 0 && steady_ms().saturating_sub(began) > HUNG_MS {
            return Some(words::not_kept(words::DISK_HANGS));
        }
        let why = lock(&self.state.trouble).clone();
        why.map(|why| words::not_kept(&why))
    }

    /// Waits until all is written, for [`END`] at most.
    pub(super) fn end(&mut self) {
        let Some(to) = self.to.take() else { return };
        let (done, ended) = sync_channel(0);
        if to.try_send(Job::End(done)).is_ok() {
            let _ = ended.recv_timeout(END);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// A disk that hangs: nothing waits for it, not even the end, and it is said.
    #[test]
    fn a_disk_that_hangs_holds_nothing_up_and_is_said() {
        let (to, _never_read) = sync_channel(4);
        let mut disk = Disk {
            to: Some(to),
            state: Arc::default(),
            held: Held::default(),
            second: false,
        };
        assert_eq!(disk.trouble(), None);
        let start = Instant::now();
        for n in 0..100 {
            disk.mark(n);
        }
        assert!(start.elapsed() < Duration::from_millis(100));
        assert!(disk.trouble().unwrap().contains(words::DISK_HANGS));
        *lock(&disk.state.trouble) = None;
        let long = steady_ms().saturating_sub(HUNG_MS + 1).max(1);
        disk.state.began.store(long, Ordering::SeqCst);
        assert!(disk.trouble().unwrap().contains(words::DISK_HANGS));
        disk.end();
        assert!(start.elapsed() < END + Duration::from_secs(1));
    }
}
