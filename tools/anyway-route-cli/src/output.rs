// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What `anyway-route run` prints. A thread of its own writes it, from a queue that never makes
//! anybody wait: an output that is full or that nobody reads costs lines, and neither ends the
//! engine nor holds it. (`println!` ends the program when the output cannot be written, and
//! waits for ever when nobody reads it.)
//!
//! An output that is a regular file may be one nobody rotates (launchd's, on a Mac), so it gets
//! the start lines and the faults only, and from [`FILE_LIMIT`] on the page's address only.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

/// The lines that wait to be written; more are left out, and counted.
const WAITING: usize = 256;
/// How long a file the program prints into may get.
const FILE_LIMIT: u64 = 4 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Out,
    Err,
}

#[derive(Default)]
struct Queue {
    lines: VecDeque<(To, bool, String)>,
    left_out: u64,
    /// Lines taken from the queue are being written.
    writing: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    /// Something was queued, or all of it was written.
    changed: Condvar,
}

#[derive(Clone)]
pub struct Output(Arc<Shared>);

impl Output {
    /// Starts the thread, which hands each line to `write` (where to, whether it goes into a
    /// file too, the line). With no thread to be had, nothing is written.
    fn start(mut write: impl FnMut(To, bool, &str) + Send + 'static) -> Output {
        let shared = Arc::new(Shared {
            queue: Mutex::default(),
            changed: Condvar::new(),
        });
        let output = Output(shared);
        let own = output.clone();
        let _ = std::thread::Builder::new()
            .name("route-print".into())
            .spawn(move || loop {
                let (lines, left_out) = own.take();
                for (to, in_file, line) in lines {
                    write(to, in_file, &line);
                }
                if left_out > 0 {
                    let line = format!("{left_out} lines of output were left out here");
                    write(To::Out, true, &line);
                }
            });
        output
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.0.queue.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Waits for lines, and takes them all.
    fn take(&self) -> (VecDeque<(To, bool, String)>, u64) {
        let mut q = self.lock();
        q.writing = false;
        self.0.changed.notify_all();
        let mut q = self
            .0
            .changed
            .wait_while(q, |q| q.lines.is_empty() && q.left_out == 0)
            .unwrap_or_else(|p| p.into_inner());
        q.writing = true;
        (
            std::mem::take(&mut q.lines),
            std::mem::take(&mut q.left_out),
        )
    }

    /// Queues a line; never waits. `in_file`: also where the output is a file.
    fn line(&self, to: To, in_file: bool, line: String) {
        let mut q = self.lock();
        if q.lines.len() >= WAITING {
            q.left_out += 1;
            return;
        }
        q.lines.push_back((to, in_file, line));
        drop(q);
        self.0.changed.notify_all();
    }

    /// Waits until all is written, for `most` at most.
    fn finish(&self, most: Duration) {
        let q = self.lock();
        let _ = self.0.changed.wait_timeout_while(q, most, |q| {
            q.writing || !q.lines.is_empty() || q.left_out > 0
        });
    }
}

/// A line that names where the page is: scripts/install.sh, packaging/macos/start-agent.sh and
/// packaging/windows/open-page.ps1 look for these.
fn names_the_page(line: &str) -> bool {
    line.starts_with("web: ") && line.contains("(the routing page")
}

/// What is left of a line for an output that is a file `len` long; `said`: its limit was said.
fn for_file(len: u64, in_file: bool, line: &str, log: &str, said: &mut bool) -> Option<String> {
    if len < FILE_LIMIT {
        return in_file.then(|| line.to_string());
    }
    let limit = (!std::mem::replace(said, true)).then(|| {
        format!(
            "this file has {} MB: only the routing page's address is printed here from now on; {log}",
            FILE_LIMIT >> 20
        )
    });
    let page = names_the_page(line).then(|| line.to_string());
    let both: Vec<String> = limit.into_iter().chain(page).collect();
    (!both.is_empty()).then(|| both.join("\n"))
}

/// A handle on where `to` goes, to ask what it is and how long. None where the system gives none.
fn handle(to: To) -> Option<File> {
    #[cfg(unix)]
    let owned = {
        use std::os::fd::AsFd;
        match to {
            To::Out => std::io::stdout().as_fd().try_clone_to_owned(),
            To::Err => std::io::stderr().as_fd().try_clone_to_owned(),
        }
    };
    #[cfg(windows)]
    let owned = {
        use std::os::windows::io::AsHandle;
        match to {
            To::Out => std::io::stdout().as_handle().try_clone_to_owned(),
            To::Err => std::io::stderr().as_handle().try_clone_to_owned(),
        }
    };
    owned.ok().map(File::from)
}

static OUTPUT: OnceLock<Output> = OnceLock::new();
static LOG: OnceLock<PathBuf> = OnceLock::new();

/// The program's own output, its thread started at the first line.
fn output() -> &'static Output {
    OUTPUT.get_or_init(|| {
        let mut files: Option<[Option<File>; 2]> = None;
        let mut said = false;
        Output::start(move |to, in_file, line| {
            // Asked for on this thread: the question too may wait for a pipe.
            let files = files.get_or_insert_with(|| [To::Out, To::Err].map(handle));
            let file = files[to as usize].as_ref();
            let len = file
                .and_then(|f| f.metadata().ok())
                .filter(|m| m.is_file())
                .map(|m| m.len());
            let line = match len {
                None => Some(line.to_string()),
                Some(len) => {
                    let log = LOG.get().map_or("no history log is written".into(), |l| {
                        format!("the history log is {}", l.display())
                    });
                    for_file(len, in_file, line, &log, &mut said)
                }
            };
            let Some(mut line) = line else { return };
            line.push('\n');
            // One write for the whole line, and what fails is let go: there is nobody to tell.
            let _ = match to {
                To::Out => std::io::stdout().write_all(line.as_bytes()),
                To::Err => std::io::stderr().write_all(line.as_bytes()),
            };
        })
    })
}

/// Names the history log, for the last line of a file that is full.
pub fn set_log(log: Option<&std::path::Path>) {
    if let Some(log) = log {
        let _ = LOG.set(log.to_path_buf());
    }
}

/// Prints a line that belongs in a file too: the program's own, and a fault.
pub fn line(to: To, line: impl Into<String>) {
    output().line(to, true, line.into());
}

/// Prints a line of the history, which has a log of its own: in a file only alerts and faults.
pub fn history(line: String, fault: bool) {
    output().line(To::Out, fault, line);
}

/// Waits until all is written, for `most` at most: before the program ends.
pub fn finish(most: Duration) {
    if let Some(output) = OUTPUT.get() {
        output.finish(most);
    }
}

/// How long the program waits for its last lines to be written as it ends.
pub const LAST: Duration = Duration::from_millis(500);

/// Has a panic printed like the rest: the usual hook writes to stderr itself, on the thread that
/// panicked, and would hold it (the engine's own survives its faults).
pub fn catch_panics() {
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("<unnamed>");
        let trace = std::backtrace::Backtrace::capture();
        let trace = match trace.status() {
            std::backtrace::BacktraceStatus::Captured => format!("\n{trace}"),
            _ => String::new(),
        };
        line(To::Err, format!("thread '{name}' {info}{trace}"));
        if name == "main" {
            finish(LAST);
        }
    }));
}

/// Collects what is written into it and prints it line by line.
pub struct Lines(To, Vec<u8>);

impl Lines {
    pub fn to(to: To) -> Lines {
        Lines(to, Vec::new())
    }
}

impl Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.1.extend_from_slice(bytes);
        while let Some(end) = self.1.iter().position(|b| *b == b'\n') {
            let rest = self.1.split_off(end + 1);
            let whole = std::mem::replace(&mut self.1, rest);
            line(self.0, String::from_utf8_lossy(&whole[..end]));
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Instant;

    #[test]
    fn a_stuck_output_holds_nobody_and_says_what_was_left_out() {
        let (go, wait) = mpsc::channel::<()>();
        let written = Arc::new(Mutex::new(Vec::new()));
        let w = written.clone();
        let mut held = true;
        let out = Output::start(move |_, _, line| {
            if std::mem::take(&mut held) {
                wait.recv().unwrap();
            }
            w.lock().unwrap().push(line.to_string());
        });
        out.line(To::Out, true, "first".into());
        // Until the thread has it, and waits.
        while !out.lock().writing {
            std::thread::yield_now();
        }
        let began = Instant::now();
        for n in 0..WAITING + 40 {
            out.line(To::Out, true, format!("{n}"));
        }
        out.finish(Duration::from_millis(50));
        assert!(began.elapsed() < Duration::from_secs(2));
        go.send(()).unwrap();
        out.finish(Duration::from_secs(10));
        let written = written.lock().unwrap();
        assert_eq!(written.len(), 1 + WAITING + 1);
        assert_eq!(written[1], "0");
        assert_eq!(
            written.last().unwrap(),
            "40 lines of output were left out here"
        );
    }

    #[test]
    fn a_file_gets_no_history_and_past_its_limit_the_page_alone() {
        let page = "web: http://192.0.2.10:8080/ (the routing page by address; ...)";
        let mut said = false;
        let mut put = |len, in_file, line| for_file(len, in_file, line, "LOG", &mut said);
        assert_eq!(put(0, true, "patch file: x").unwrap(), "patch file: x");
        assert_eq!(put(0, false, "12:00:00 [1] receiving"), None);
        let first = put(FILE_LIMIT, true, "patch file: x").unwrap();
        assert!(first.contains("LOG") && !first.contains("patch file"));
        assert_eq!(put(FILE_LIMIT, true, "patch file: x"), None);
        assert_eq!(put(FILE_LIMIT, true, page).unwrap(), page);
        let mut said = false;
        let both = for_file(FILE_LIMIT, true, page, "LOG", &mut said).unwrap();
        assert!(both.contains("LOG") && both.ends_with(&format!("\n{page}")));
    }
}
