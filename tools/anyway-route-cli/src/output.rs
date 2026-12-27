// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What `anyway-route run` prints. A thread of its own writes it, from a queue that never makes
//! anybody wait: an output that is full or that nobody reads costs lines, and neither ends the
//! engine nor holds it. (`println!` ends the program when the output cannot be written, and
//! waits for ever when nobody reads it.)
//!
//! An output that is a regular file may be one nobody rotates (launchd's, on a Mac), so it gets
//! the start lines and the faults only (all lines while there is no history log), and from
//! [`FILE_LIMIT`] on the page's address and why the program ends.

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

/// What a line is, for an output that is a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// An event that the history log has: not for a file.
    Event,
    /// The program's own, or a fault.
    Own,
    /// Why the program ends: also for a file that is full.
    Last,
}

type Waiting = (To, Class, String);

#[derive(Default)]
struct Queue {
    lines: VecDeque<Waiting>,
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
pub struct Output {
    shared: Arc<Shared>,
    /// The thread runs.
    runs: bool,
}

impl Output {
    /// Starts the thread, which hands each line to `write`. With no thread to be had, only the
    /// last words are written ([`last`]).
    fn start(mut write: impl FnMut(To, Class, &str) + Send + 'static) -> Output {
        let shared = Arc::new(Shared {
            queue: Mutex::default(),
            changed: Condvar::new(),
        });
        let mut output = Output { shared, runs: true };
        let own = output.clone();
        let thread = std::thread::Builder::new()
            .name("route-print".into())
            .spawn(move || loop {
                let (lines, left_out) = own.take();
                for (to, class, line) in lines {
                    write(to, class, &line);
                }
                if left_out > 0 {
                    let line = format!("{left_out} lines of output were left out here");
                    write(To::Out, Class::Own, &line);
                }
            });
        output.runs = thread.is_ok();
        output
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.shared.queue.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Waits for lines, and takes them all.
    fn take(&self) -> (VecDeque<Waiting>, u64) {
        let mut q = self.lock();
        q.writing = false;
        self.shared.changed.notify_all();
        let mut q = self
            .shared
            .changed
            .wait_while(q, |q| q.lines.is_empty() && q.left_out == 0)
            .unwrap_or_else(|p| p.into_inner());
        q.writing = true;
        (
            std::mem::take(&mut q.lines),
            std::mem::take(&mut q.left_out),
        )
    }

    /// Queues a line; never waits.
    fn line(&self, to: To, class: Class, line: String) {
        let mut q = self.lock();
        if q.lines.len() >= WAITING {
            q.left_out += 1;
            return;
        }
        q.lines.push_back((to, class, line));
        drop(q);
        self.shared.changed.notify_all();
    }

    /// Waits until all is written, for `most` at most.
    fn finish(&self, most: Duration) {
        if !self.runs {
            return;
        }
        let q = self.lock();
        let _ = self.shared.changed.wait_timeout_while(q, most, |q| {
            q.writing || !q.lines.is_empty() || q.left_out > 0
        });
    }
}

/// A line that names where the page is: scripts/install.sh, packaging/macos/start-agent.sh and
/// packaging/windows/open-page.ps1 look for these.
fn names_the_page(line: &str) -> bool {
    line.starts_with("web: ") && line.contains("(the routing page")
}

/// Begins the line that ends a file.
const FULL: &str = "this file has 4 MB";

/// What is left of a line for an output that is a file `len` long; `said`: that it is full is
/// in it.
fn for_file(len: u64, class: Class, line: &str, log: &str, said: &mut bool) -> Option<String> {
    if len < FILE_LIMIT {
        *said = false;
        return (class != Class::Event).then(|| line.to_string());
    }
    let full = (!std::mem::replace(said, true)).then(|| {
        format!("{FULL}: from now on only the routing page's address and why the program ends are printed here; {log}")
    });
    let kept = (class == Class::Last || names_the_page(line)).then(|| line.to_string());
    let both: Vec<String> = full.into_iter().chain(kept).collect();
    (!both.is_empty()).then(|| both.join("\n"))
}

/// Whether a file that is full says so near its end already, from an earlier start. The output
/// is open for writing alone, so it is opened once more where the system tells its name.
fn says_full(to: To) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Some(mut file) = opened_again(to) else {
        return false;
    };
    let mut end = Vec::new();
    let from = file
        .metadata()
        .map_or(0, |m| m.len().saturating_sub(16 << 10));
    let read = file.seek(SeekFrom::Start(from));
    let read = read.and_then(|_| file.take(16 << 10).read_to_end(&mut end));
    read.is_ok() && String::from_utf8_lossy(&end).contains(FULL)
}

#[cfg(target_os = "linux")]
fn opened_again(to: To) -> Option<File> {
    File::open(format!("/proc/self/fd/{}", to as usize + 1)).ok()
}

#[cfg(target_os = "macos")]
fn opened_again(to: To) -> Option<File> {
    use std::os::unix::ffi::OsStrExt;
    let mut name = [0u8; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes a path of at most PATH_MAX bytes, its end included.
    let done = unsafe { libc::fcntl(to as i32 + 1, libc::F_GETPATH, name.as_mut_ptr()) };
    let len = name.iter().position(|b| *b == 0)?;
    (done == 0).then_some(())?;
    File::open(std::ffi::OsStr::from_bytes(&name[..len])).ok()
}

/// Windows' output is replaced at each start (packaging/windows/route-loop.ps1).
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn opened_again(_to: To) -> Option<File> {
    None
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

/// How long the file is that `f` is a handle on; None for what is no file.
fn file_len(f: &File) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_DISK};
        // Windows' metadata calls a pipe a file too.
        // SAFETY: asks about a handle that `f` holds open.
        if unsafe { GetFileType(f.as_raw_handle()) } != FILE_TYPE_DISK {
            return None;
        }
    }
    f.metadata().ok().filter(|m| m.is_file()).map(|m| m.len())
}

static OUTPUT: OnceLock<Output> = OnceLock::new();
static LOG: OnceLock<PathBuf> = OnceLock::new();

/// The program's own output, its thread started at the first line.
fn output() -> &'static Output {
    OUTPUT.get_or_init(|| {
        let mut files: Option<[Option<File>; 2]> = None;
        // Whether a full file says so: not looked yet.
        let mut said: [Option<bool>; 2] = [None; 2];
        Output::start(move |to, class, line| {
            // Asked for on this thread: the question too may wait for a pipe.
            let files = files.get_or_insert_with(|| [To::Out, To::Err].map(handle));
            let file = files[to as usize].as_ref();
            let len = file.and_then(file_len);
            let line = match len {
                None => Some(line.to_string()),
                Some(len) => {
                    let log = LOG.get().map_or("no history log is written".into(), |l| {
                        format!("the history log is {}", l.display())
                    });
                    let said = &mut said[to as usize];
                    let said = said.get_or_insert_with(|| len >= FILE_LIMIT && says_full(to));
                    for_file(len, class, line, &log, said)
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
    output().line(to, Class::Own, line.into());
}

/// Prints a line of the history; `in_file`: also where the output is a file, as one that tells
/// of a fault, or that is in no log.
pub fn history(line: String, in_file: bool) {
    let class = if in_file { Class::Own } else { Class::Event };
    output().line(To::Out, class, line);
}

/// Prints why the program ends.
pub fn last(line: String) {
    let output = output();
    if output.runs {
        return output.line(To::Err, Class::Last, line);
    }
    // No thread was to be had. The program's end may not wait for a reader either.
    if takes_a_line() {
        let _ = std::io::stderr().write_all(format!("{line}\n").as_bytes());
    }
}

/// Whether stderr takes a line without a wait, within [`LAST`]: a pipe does with a page free.
#[cfg(unix)]
fn takes_a_line() -> bool {
    let mut stderr = libc::pollfd {
        fd: libc::STDERR_FILENO,
        events: libc::POLLOUT,
        revents: 0,
    };
    // SAFETY: poll(2) on one pollfd of this function's own.
    let ready = unsafe { libc::poll(&mut stderr, 1, LAST.as_millis() as libc::c_int) };
    ready > 0 && stderr.revents & libc::POLLOUT != 0
}

#[cfg(not(unix))]
fn takes_a_line() -> bool {
    true
}

/// Waits until all is written, for `most` at most: before the program ends.
pub fn finish(most: Duration) {
    if let Some(output) = OUTPUT.get() {
        output.finish(most);
    }
}

/// How long the program waits for its last lines to be written as it ends.
pub const LAST: Duration = Duration::from_millis(500);

/// How long a thread that is about to end the program by a panic waits for its words.
const ABORTS: Duration = Duration::from_millis(50);

/// Has a panic printed like the rest: the usual hook writes to stderr itself, on the thread that
/// panicked, and would hold it (the engine's own survives its faults). No thread waits, but for
/// one whose panic cannot be caught: the program ends as soon as the hook is done.
pub fn catch_panics() {
    std::panic::set_hook(Box::new(|info| {
        if let Some(log) = crate::journal::log() {
            // The log's thread prints it: this one may be one that plays.
            log.panicked(info);
            if aborts(info) {
                log.flush(ABORTS);
                finish(ABORTS);
            }
            return;
        }
        let name = std::thread::current().name().unwrap_or("?").to_string();
        last(format!("thread '{name}' {info}"));
        if aborts(info) {
            finish(ABORTS);
        }
    }));
}

/// The standard library's own panic for one that may not go on: out of a function of C, or out of
/// a destructor while another goes on. The panic before it has its line by then.
fn aborts(info: &std::panic::PanicHookInfo) -> bool {
    let given = info.payload();
    let text = given.downcast_ref::<&str>().copied();
    let text = text.or(given.downcast_ref::<String>().map(String::as_str));
    text.is_some_and(|t| {
        t.starts_with("panic in a function that cannot unwind")
            || t.starts_with("panic in a destructor during cleanup")
    })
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
        out.line(To::Out, Class::Own, "first".into());
        // Until the thread has it, and waits.
        while !out.lock().writing {
            std::thread::yield_now();
        }
        let began = Instant::now();
        for n in 0..WAITING + 40 {
            out.line(To::Out, Class::Own, format!("{n}"));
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
        let mut put = |len, class, line| for_file(len, class, line, "LOG", &mut said);
        assert_eq!(
            put(0, Class::Own, "patch file: x").unwrap(),
            "patch file: x"
        );
        assert_eq!(put(0, Class::Event, "12:00:00 [1] receiving"), None);
        let first = put(FILE_LIMIT, Class::Own, "patch file: x").unwrap();
        assert!(first.contains("LOG") && !first.contains("patch file"));
        assert_eq!(put(FILE_LIMIT, Class::Own, "patch file: x"), None);
        assert_eq!(put(FILE_LIMIT, Class::Own, page).unwrap(), page);
        assert_eq!(put(FILE_LIMIT, Class::Last, "why").unwrap(), "why");
        // Emptied by somebody, and full again.
        assert!(put(0, Class::Own, "x").is_some());
        let both = put(FILE_LIMIT, Class::Own, page).unwrap();
        assert!(both.contains("LOG") && both.ends_with(&format!("\n{page}")));
    }

    /// The program that the next test runs.
    #[test]
    #[ignore]
    fn a_panic_that_aborts() {
        extern "C" fn of_c() {
            panic!("the reason");
        }
        catch_panics();
        of_c();
    }

    #[test]
    fn a_panic_that_ends_the_program_is_printed_first() {
        for _ in 0..20 {
            let name = "output::tests::a_panic_that_aborts";
            let program = std::env::current_exe().unwrap();
            let mut run = std::process::Command::new(program);
            let out = run
                .args(["--ignored", "--exact", name, "--nocapture"])
                .output();
            let said = String::from_utf8_lossy(&out.unwrap().stderr).into_owned();
            assert!(
                said.contains("the reason") && said.contains("cannot unwind"),
                "{said}"
            );
        }
    }
}
