// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What is kept of a panic. It may come on a thread that plays, which can wait for nothing: there
//! its words are copied into a place that is ready, and the log's writer makes the note. Only the
//! main thread, whose panic may end the program, waits for it, and leaves the way there too.

use std::io::Write;
use std::panic::PanicHookInfo;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, TryLockError};

use anyway_route_core::history::rfc3339;
use anyway_route_core::ident::write_whole;
use anyway_route_core::read;

/// The notes of one run: the first two, and the last.
const NOTES: usize = 3;
/// The first note of an earlier run stays until a run has lasted this long.
const KEEP_FIRST_MS: u64 = 600_000;
/// A file of notes, each with the way there, is no longer than this.
pub const MOST: u64 = 256 << 10;
/// Counts, and notes after the first two, are written this seldom.
const SELDOM_MS: u64 = 60_000;

/// Text of a bounded length, made with no allocation.
struct Short<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Short<N> {
    const EMPTY: Short<N> = Short {
        bytes: [0; N],
        len: 0,
    };

    fn text(&self) -> String {
        let text = String::from_utf8_lossy(&self.bytes[..self.len]);
        text.trim_end_matches('\u{FFFD}').to_string()
    }
}

impl<const N: usize> std::fmt::Write for Short<N> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let n = s.len().min(N - self.len);
        self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// The place where a thread leaves what it says.
pub struct Slot(Mutex<Left>, AtomicBool);

struct Left {
    times: u32,
    thread: Short<32>,
    place: Short<256>,
    message: Short<512>,
}

/// A panic, as it is told.
#[derive(Clone, Debug, PartialEq)]
pub struct Panic {
    pub times: u32,
    pub thread: String,
    /// The source file and line.
    pub place: String,
    pub message: String,
    pub trace: Option<String>,
}

impl Panic {
    fn is_at(&self, other: &Panic) -> bool {
        self.place == other.place && self.thread == other.thread
    }
}

fn message<'a>(info: &'a PanicHookInfo) -> &'a str {
    let given = info.payload();
    let text = given.downcast_ref::<&str>().copied();
    text.or(given.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("(no message)")
}

/// A source file without the building machine's own folders.
fn source(file: &str) -> &str {
    let after = |of: &str| file.rfind(of).map(|at| &file[at + of.len()..]);
    let library = after("/registry/src/").or(after("\\registry\\src\\"));
    let library = library.and_then(|f| f.split_once(['/', '\\']));
    library.map_or(file, |(_, f)| f)
}

impl Slot {
    pub const fn new() -> Slot {
        Slot(
            Mutex::new(Left {
                times: 0,
                thread: Short::EMPTY,
                place: Short::EMPTY,
                message: Short::EMPTY,
            }),
            AtomicBool::new(false),
        )
    }

    /// Something lies there, or was taken and is not told yet ([`Slot::told`]).
    pub fn waits(&self) -> bool {
        self.1.load(Ordering::Acquire)
    }

    pub fn told(&self) {
        self.1.store(false, Ordering::Release);
    }

    /// Leaves a panic: waits for nothing and allocates nothing. One that comes while another
    /// still lies there is counted with it.
    pub fn leave(&self, info: &PanicHookInfo) {
        use std::fmt::Write;
        let mut left = match self.0.try_lock() {
            Ok(left) => left,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        left.times = left.times.saturating_add(1);
        self.1.store(true, Ordering::Release);
        if left.times > 1 {
            return;
        }
        (left.thread.len, left.place.len, left.message.len) = (0, 0, 0);
        let thread = std::thread::current();
        let _ = left.thread.write_str(thread.name().unwrap_or("?"));
        if let Some(at) = info.location() {
            let _ = write!(left.place, "{}:{}", source(at.file()), at.line());
        }
        let _ = left.message.write_str(message(info));
    }

    pub fn take(&self) -> Option<Panic> {
        let mut left = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let times = std::mem::take(&mut left.times);
        (times > 0).then(|| Panic {
            times,
            thread: left.thread.text(),
            place: left.place.text(),
            message: left.message.text(),
            trace: None,
        })
    }
}

/// A panic on the main thread, with the way there.
pub fn whole(info: &PanicHookInfo) -> Panic {
    let at = info.location();
    Panic {
        times: 1,
        thread: "main".into(),
        place: at.map_or(String::new(), |a| {
            format!("{}:{}", source(a.file()), a.line())
        }),
        message: message(info).to_string(),
        trace: Some(std::backtrace::Backtrace::force_capture().to_string()),
    }
}

/// The crash file and the notes in it.
pub struct Notes {
    file: Option<PathBuf>,
    run: u32,
    /// The first note of an earlier run.
    first: String,
    notes: Vec<(u64, Panic)>,
    /// Something is not in the file yet.
    waits: bool,
    written_ms: Option<u64>,
}

/// What begins a note.
const HEAD: &str = "run ";

/// Whether a line of the file is a note's first, as [`Notes::write`] makes it.
pub fn is_head(line: &str) -> bool {
    let run = line.strip_prefix(HEAD).and_then(|l| l.split_once(", "));
    run.is_some_and(|(n, _)| n.parse::<u32>().is_ok())
        && line.contains(", thread ")
        && line.ends_with(" times")
}

/// Whether it is one of a backtrace: "  12: a::function" or "      at src/file.rs:12:5".
pub fn is_of_a_trace(line: &str) -> bool {
    let line = line.trim_start();
    let step = line.split_once(": ").map(|(n, _)| n);
    line.starts_with("at ") || step.is_some_and(|n| n.parse::<u32>().is_ok())
}

impl Notes {
    pub fn new(file: Option<PathBuf>, run: u32) -> Notes {
        let there = file.as_ref().and_then(|f| read::whole(f, MOST).ok());
        let there = String::from_utf8_lossy(&there.unwrap_or_default()).into_owned();
        // Up to the second note.
        let next = there.get(1..).and_then(|t| t.find(&format!("\n\n{HEAD}")));
        let first = next.map_or(there.as_str(), |n| &there[..n + 1]);
        Notes {
            file,
            run,
            first: first.trim_end().to_string(),
            notes: Vec::new(),
            waits: false,
            written_ms: None,
        }
    }

    /// Whether it is of a new place.
    pub fn is_new(&self, panic: &Panic) -> bool {
        !self.notes.iter().any(|(_, n)| n.is_at(panic))
    }

    /// Takes a panic in.
    pub fn add(&mut self, unix_ms: u64, since_ms: u64, panic: Panic) {
        self.waits = true;
        if let Some((_, known)) = self.notes.iter_mut().find(|(_, n)| n.is_at(&panic)) {
            known.times = known.times.saturating_add(panic.times);
            return self.write(since_ms, false);
        }
        let soon = self.notes.len() + 1 < NOTES || panic.trace.is_some();
        self.notes.truncate(NOTES - 1);
        self.notes.push((unix_ms, panic));
        self.write(since_ms, soon);
    }

    /// Writes what waits, if it is time or `now`.
    pub fn write(&mut self, since_ms: u64, now: bool) {
        let due = self
            .written_ms
            .is_none_or(|t| since_ms.saturating_sub(t) >= SELDOM_MS);
        let Some(file) = self.file.as_ref().filter(|_| self.waits && (due || now)) else {
            return;
        };
        if since_ms >= KEEP_FIRST_MS {
            self.first.clear();
        }
        let mut text = Vec::new();
        if !self.first.is_empty() {
            let _ = write!(text, "{}\n\n", self.first);
        }
        for (unix_ms, p) in &self.notes {
            let _ = write!(
                text,
                "{HEAD}{}, {}, thread {}, {}, {} times\n{}\n{}\n\n",
                self.run,
                rfc3339(*unix_ms),
                p.thread,
                p.place,
                p.times,
                // One line, told from the head.
                p.message.replace('\n', " "),
                p.trace
                    .as_deref()
                    .unwrap_or("")
                    .replace("\n\n", "\n")
                    .trim_end()
            );
        }
        self.written_ms = Some(since_ms);
        self.waits = write_whole(file, &text).is_err();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panic(place: &str) -> Panic {
        Panic {
            times: 1,
            thread: "route-engine".into(),
            place: place.into(),
            message: "a fault".into(),
            trace: None,
        }
    }

    #[test]
    fn a_run_has_three_notes_and_the_first_of_all_stays_for_ten_minutes() {
        let d = std::env::temp_dir().join(format!("anyway-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("patch.crash");
        let text = || std::fs::read_to_string(&file).unwrap();
        let mut n = Notes::new(Some(file.clone()), 1);
        assert!(n.is_new(&panic("a.rs:1")));
        n.add(1_000, 10, panic("a.rs:1"));
        assert!(!n.is_new(&panic("a.rs:1")));
        for ms in 0..1_300 {
            n.add(1_000, 20 + ms * 50, panic("a.rs:1"));
        }
        assert_eq!(text().matches("run 1,").count(), 1);
        assert!(
            !text().contains(" 1 times"),
            "counted once a minute: {}",
            text()
        );
        for place in ["b.rs:2", "c.rs:3", "d.rs:4"] {
            n.add(2_000, 70_000, panic(place));
        }
        n.write(70_001, true);
        assert_eq!(text().matches("run 1,").count(), 3);
        assert!(text().contains("a.rs:1") && text().contains("d.rs:4") && !text().contains("c.rs"));
        // The next run, soon: the very first is still there, and its own.
        let mut n = Notes::new(Some(file.clone()), 2);
        n.add(3_000, 10, panic("e.rs:5"));
        assert!(text().starts_with("run 1,") && text().contains("a.rs:1"));
        assert!(text().contains("run 2,") && !text().contains("b.rs"));
        // After a run that lasted, only what is new.
        let mut n = Notes::new(Some(file.clone()), 3);
        n.add(4_000, KEEP_FIRST_MS, panic("f.rs:6"));
        assert!(text().starts_with("run 3,") && !text().contains("run 1,"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_source_file_has_no_home_folder() {
        let library = "/home/somebody/.cargo/registry/src/index.crates.io-1/cpal-0.18.2/src/lib.rs";
        assert_eq!(source(library), "cpal-0.18.2/src/lib.rs");
        assert_eq!(
            source("crates/anyway-route/src/engine.rs"),
            "crates/anyway-route/src/engine.rs"
        );
    }
}
