// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine does not depend on its output: with nowhere to write it (a full disk) or nobody
//! who reads it (a full pipe) it runs on, and one that hangs is still ended by its watchdog. An
//! output that is a file, which nobody may ever rotate, stays small.
//! Loopback only, with a sound card of no hardware.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A free loopback port in the range the engine takes (AES70-3-2024 8.4.3.1.1), given once.
fn free_port() -> u16 {
    use std::sync::{LazyLock, Mutex};
    // All tried before the first program starts: on a Mac one that starts at that moment may
    // inherit the socket that tries a port, and hold the port for as long as it runs.
    static FREE: LazyLock<Mutex<Vec<u16>>> = LazyLock::new(|| {
        let start = 51_000 + (std::process::id() % 12_000) as u16;
        let free = |port: &u16| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok();
        Mutex::new((start..).filter(free).take(64).collect())
    });
    let port = FREE.lock().unwrap().pop();
    port.expect("no test program starts so many")
}

struct Engine {
    child: Child,
    dir: PathBuf,
    port: u16,
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn folder(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("anyway-route-out-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// An engine whose output goes to `out` and `err`, with a watchdog of 2 s.
fn start(dir: PathBuf, out: Stdio, err: Stdio, more: &[&str]) -> Engine {
    let more = [&["--interface", "127.0.0.1"], more].concat();
    start_on(dir, out, err, &more)
}

fn start_on(dir: PathBuf, out: Stdio, err: Stdio, more: &[&str]) -> Engine {
    let port = free_port();
    let child = Command::new(env!("CARGO_BIN_EXE_anyway-route"))
        .args(["run", "--card", "null"])
        .args(["--ptp", "never", "--no-announce", "--discovery", "sap"])
        .args(["--watchdog", "2", "--port", &port.to_string()])
        .args(["--ws-port", &free_port().to_string(), "--state-dir"])
        .arg(&dir)
        .args(more)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .expect("the program runs");
    Engine { child, dir, port }
}

impl Engine {
    /// What its history says, in the log beside the patch.
    fn history(&self) -> String {
        std::fs::read_to_string(self.dir.join("patch.engine.log")).unwrap_or_default()
    }

    /// Waits until it runs: it has said its last line of the start, and is reached.
    fn until_up(&mut self) {
        let began = Instant::now();
        while !self.history().contains("ptp: never")
            || std::net::TcpStream::connect(("127.0.0.1", self.port)).is_err()
        {
            let ended = self.child.try_wait().unwrap();
            assert!(ended.is_none(), "it ended: {ended:?}\n{}", self.history());
            assert!(
                began.elapsed() < Duration::from_secs(20),
                "it never ran:\n{}",
                self.history()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// It comes up and is there three watchdogs later: its pass and its main loop went round.
    fn runs_on(&mut self) {
        self.until_up();
        std::thread::sleep(Duration::from_secs(6));
        let ended = self.child.try_wait().unwrap();
        assert!(ended.is_none(), "it ended: {ended:?}\n{}", self.history());
        assert!(!self.history().contains("watchdog:"), "{}", self.history());
    }

    /// Holds a thread of the engine, as a tracer does (ptrace(2) on this test's own child).
    #[cfg(target_os = "linux")]
    fn hold(&self, name: &str) -> libc::pid_t {
        let tasks = std::fs::read_dir(format!("/proc/{}/task", self.child.id())).unwrap();
        let id: libc::pid_t = tasks
            .filter_map(|t| {
                let t = t.ok()?;
                let comm = std::fs::read_to_string(t.path().join("comm")).ok()?;
                (comm.trim() == name).then(|| t.file_name().to_str()?.parse().ok())?
            })
            .next()
            .expect("the thread");
        let none = std::ptr::null_mut::<libc::c_void>();
        // SAFETY: ptrace(2) and waitpid(2) on a thread of this process's own child; nothing of
        // its memory is touched.
        unsafe {
            assert_eq!(libc::ptrace(libc::PTRACE_SEIZE, id, none, none), 0);
            assert_eq!(libc::ptrace(libc::PTRACE_INTERRUPT, id, none, none), 0);
            assert_eq!(libc::waitpid(id, std::ptr::null_mut(), libc::__WALL), id);
        }
        id
    }

    /// Holds the engine's thread for good, and waits for the program to end: how, and how long
    /// after.
    #[cfg(target_os = "linux")]
    fn hang(&mut self) -> (std::process::ExitStatus, Duration) {
        let id = self.hold("route-engine");
        let began = Instant::now();
        let mut thread_gone = false;
        loop {
            // The thread held is this tracer's to take leave of; the program is gone after it.
            // SAFETY: as above.
            thread_gone = thread_gone
                || unsafe {
                    libc::waitpid(id, std::ptr::null_mut(), libc::__WALL | libc::WNOHANG) != 0
                };
            if thread_gone {
                if let Some(status) = self.child.try_wait().unwrap() {
                    return (status, began.elapsed());
                }
            }
            if began.elapsed() > Duration::from_secs(15) {
                let _ = self.child.kill();
                // SAFETY: as above.
                unsafe { libc::waitpid(id, std::ptr::null_mut(), libc::__WALL) };
                panic!("hung for good, and never ended:\n{}", self.history());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Hung, it is ended with status 70 within a second of the verdict: the limit of 2 s, and
    /// the next look of the watchdog, once a second.
    #[cfg(target_os = "linux")]
    fn is_ended_when_it_hangs(&mut self) {
        let (status, after) = self.hang();
        assert_eq!(status.code(), Some(70), "{}", self.history());
        // The log has why, once, and so has the mark, for the next start.
        assert_eq!(self.history().matches("watchdog: the engine").count(), 1);
        let mark = std::fs::read_to_string(self.dir.join("patch.mark")).unwrap();
        assert!(mark.contains("\nended watchdog \twatchdog: "), "{mark}");
        assert!(after < Duration::from_millis(4_100), "after {after:?}");
    }
}

/// A pipe that is full, and the end nobody reads (kept, or the writer would be told).
fn full_pipe() -> (std::io::PipeReader, Stdio) {
    use std::io::Write;
    let (reader, mut writer) = std::io::pipe().unwrap();
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let fd = writer.as_raw_fd();
        // SAFETY: fcntl with numbers, on a pipe this test owns.
        unsafe { libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK) };
        for size in [4096, 1] {
            while writer.write(&vec![b'.'; size]).is_ok() {}
        }
        // SAFETY: as above; the engine's writes wait.
        unsafe { libc::fcntl(fd, libc::F_SETFL, 0) };
    }
    // What a pipe of the system's own size holds there.
    #[cfg(windows)]
    writer.write_all(&[b'.'; 4096]).unwrap();
    (reader, Stdio::from(writer))
}

#[cfg(target_os = "linux")]
fn dev_full() -> Stdio {
    Stdio::from(
        std::fs::File::options()
            .write(true)
            .open("/dev/full")
            .unwrap(),
    )
}

#[cfg(target_os = "linux")]
#[test]
fn with_its_output_on_a_full_disk_it_runs_on_and_a_hang_still_ends_it() {
    let mut e = start(folder("full"), dev_full(), dev_full(), &[]);
    e.runs_on();
    e.is_ended_when_it_hangs();
}

#[test]
fn with_its_output_in_a_pipe_nobody_reads_it_runs_on_and_a_hang_still_ends_it() {
    let ((_out, out), (_err, err)) = (full_pipe(), full_pipe());
    let mut e = start(folder("pipe"), out, err, &[]);
    e.runs_on();
    #[cfg(target_os = "linux")]
    e.is_ended_when_it_hangs();
}

/// A disk that hangs: the log's thread stands still, and nobody waits for it.
#[cfg(target_os = "linux")]
#[test]
fn with_its_log_stuck_the_engine_runs_on() {
    let mut e = start(folder("log"), Stdio::null(), Stdio::null(), &[]);
    e.until_up();
    std::thread::sleep(Duration::from_millis(500));
    let id = e.hold("route-log");
    std::thread::sleep(Duration::from_secs(10));
    assert!(e.child.try_wait().unwrap().is_none(), "{}", e.history());
    let none = std::ptr::null_mut::<libc::c_void>();
    // SAFETY: ptrace(2) lets go of the thread held above.
    assert_eq!(
        unsafe { libc::ptrace(libc::PTRACE_DETACH, id, none, none) },
        0
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(!e.history().contains("watchdog:"), "{}", e.history());
    // Not one thread waited: the watchdog of 2 s would have ended it, and what was said is there.
    let still = std::net::TcpStream::connect(("127.0.0.1", e.port));
    assert!(still.is_ok());
}

/// The watchdog alone, whatever the main loop does: only stderr is stuck.
#[cfg(target_os = "linux")]
#[test]
fn with_only_stderr_stuck_a_hang_still_ends_it() {
    let (_err, err) = full_pipe();
    let mut e = start(folder("stderr"), Stdio::null(), err, &[]);
    e.until_up();
    e.is_ended_when_it_hangs();
    let mut e = start(folder("stderr-full"), Stdio::null(), dev_full(), &[]);
    e.until_up();
    e.is_ended_when_it_hangs();
}

fn append(file: &Path) -> (Stdio, Stdio) {
    let mut options = std::fs::File::options();
    let f = options.create(true).append(true).open(file).unwrap();
    (Stdio::from(f.try_clone().unwrap()), Stdio::from(f))
}

/// How scripts/install.sh and packaging/windows/open-page.ps1 find the page.
fn page_line(text: &str) -> Option<&str> {
    let by_address =
        |l: &&str| l.starts_with("web: http://") && l.contains("/ (the routing page by address");
    text.lines().rev().find(by_address)
}

#[test]
fn a_file_gets_the_start_lines_and_not_the_history() {
    let dir = folder("file");
    let file = dir.join("output.log");
    let (out, err) = append(&file);
    let mut e = start(dir, out, err, &["--web", "0"]);
    e.until_up();
    std::thread::sleep(Duration::from_millis(500));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(page_line(&text).is_some(), "{text}");
    assert!(text.contains("patch file: "), "{text}");
    assert!(!text.contains("ptp: never"), "{text}");
}

#[test]
fn a_file_that_is_full_gets_the_page_and_the_logs_name_alone() {
    let dir = folder("limit");
    let file = dir.join("output.log");
    // As long as an engine before this one left it.
    let before = 5 * 1024 * 1024;
    std::fs::write(&file, vec![b'\n'; before]).unwrap();
    let (out, err) = append(&file);
    let mut e = start(dir.clone(), out, err, &["--web", "0"]);
    e.until_up();
    std::thread::sleep(Duration::from_millis(500));
    let all = std::fs::read(&file).unwrap();
    let text = String::from_utf8_lossy(&all[before..]).into_owned();
    assert!(page_line(&text).is_some(), "{text}");
    let log = dir.join("patch.engine.log").display().to_string();
    assert_eq!(text.matches(&log).count(), 1, "{text}");
    assert!(!text.contains("patch file: "), "{text}");
    assert!(text.len() < 1024, "{text}");

    // A second copy, which cannot start: why, and not again that the file is full.
    let len = all.len();
    let (out, err) = append(&file);
    let mut second = start(dir, out, err, &[]);
    let status = second.child.wait().unwrap();
    assert_eq!(status.code(), Some(1));
    let text = String::from_utf8_lossy(&std::fs::read(&file).unwrap()[len..]).into_owned();
    assert!(text.contains("already running"), "{text}");
    #[cfg(unix)]
    assert_eq!(text.lines().count(), 1, "{text}");
}

#[test]
fn a_file_gets_the_history_where_no_log_is_written() {
    let dir = folder("no-log");
    let file = dir.join("output.log");
    let (out, err) = append(&file);
    let mut e = start(dir, out, err, &["--read-only"]);
    let began = Instant::now();
    let text = || std::fs::read_to_string(&file).unwrap();
    while !text().contains("ptp: never") {
        let ended = e.child.try_wait().unwrap();
        assert!(ended.is_none(), "it ended: {ended:?}\n{}", text());
        assert!(began.elapsed() < Duration::from_secs(20), "{}", text());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A pipe is no file (Windows says of both that they are "a file"): whoever reads it gets every event.
#[test]
fn a_pipe_gets_the_history() {
    let mut e = start(folder("read-pipe"), Stdio::piped(), Stdio::null(), &[]);
    let out = std::io::BufReader::new(e.child.stdout.take().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufRead::lines(out).map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let began = Instant::now();
    let mut seen = String::new();
    while !seen.contains("ptp: never") {
        let ended = e.child.try_wait().unwrap();
        assert!(ended.is_none(), "it ended: {ended:?}\n{seen}");
        assert!(began.elapsed() < Duration::from_secs(20), "{seen}");
        if let Ok(line) = rx.recv_timeout(Duration::from_millis(50)) {
            seen += &format!("{line}\n");
        }
    }
}

/// Needs a computer on another network: scripts/test-refused.sh.
#[cfg(target_os = "linux")]
#[test]
#[ignore]
fn a_connection_refused_neither_ends_control_nor_the_engine() {
    let afar = std::env::var("ANYWAY_TEST_AFAR").unwrap();
    let (_unread, stuck) = full_pipe();
    for (tag, err) in [("refused-full", dev_full()), ("refused-pipe", stuck)] {
        let more = ["--interface", "192.0.2.10"];
        let mut e = start_on(folder(tag), Stdio::null(), err, &more);
        let up = |e: &Engine| std::net::TcpStream::connect(("192.0.2.10", e.port)).is_ok();
        let began = Instant::now();
        while !up(&e) {
            assert!(began.elapsed() < Duration::from_secs(20), "{}", e.history());
            std::thread::sleep(Duration::from_millis(50));
        }
        let knock = format!("exec 3<>/dev/tcp/192.0.2.10/{}; sleep 0.2", e.port);
        let knocked = Command::new("nsenter")
            .args(["-t", &afar, "-n", "bash", "-c", &knock])
            .status();
        assert!(knocked.unwrap().success(), "it was reached");
        std::thread::sleep(Duration::from_secs(5));
        assert!(e.child.try_wait().unwrap().is_none(), "{}", e.history());
        assert!(up(&e), "control is still there");
    }
}
