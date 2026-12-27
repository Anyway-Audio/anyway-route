// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The program's log over whole runs: how each run ended is told by the next, two engines never
//! share a file, a second copy changes nothing, and `anyway-route report` reads it all with no
//! engine running.
//! Loopback only, with a sound card of no hardware.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const SOON: Duration = Duration::from_secs(20);

fn free_port() -> u16 {
    use std::sync::{LazyLock, Mutex};
    // All tried before the first program starts: on a Mac one that starts at that moment may
    // inherit the socket that tries a port, and hold the port for as long as it runs.
    static FREE: LazyLock<Mutex<Vec<u16>>> = LazyLock::new(|| {
        let start = 50_000 + (std::process::id() % 12_000) as u16;
        let free = |port: &u16| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok();
        Mutex::new((start..).filter(free).take(64).collect())
    });
    let port = FREE.lock().unwrap().pop();
    port.expect("no test program starts so many")
}

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("anyway-route-log-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.file(name)).unwrap_or_default()
    }

    fn until(&self, name: &str, what: &str, times: usize) {
        let began = Instant::now();
        while self.text(name).matches(what).count() < times {
            assert!(
                began.elapsed() < SOON,
                "never said: {what}\n{}",
                self.text(name)
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn command(patch: &Path, more: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_anyway-route"));
    c.args(["run", "--card", "null", "--ptp", "never", "--no-announce"])
        .args([
            "--discovery",
            "sap",
            "--no-web",
            "--port",
            &free_port().to_string(),
        ])
        .args(["--ws-port", &free_port().to_string(), "--patch"])
        .arg(patch)
        .args(more)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

struct Engine(Child);

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const HERE: [&str; 2] = ["--interface", "127.0.0.1"];
const LOG: &str = "patch.engine.log";
/// The last line of a start.
const UP: &str = "ptp: never";

fn start(patch: &Path, more: &[&str]) -> Engine {
    let more = [&HERE, more].concat();
    Engine(command(patch, &more).spawn().unwrap())
}

fn report(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_anyway-route"))
        .arg("report")
        .args(args)
        .output()
        .unwrap()
}

#[cfg(unix)]
fn signal(e: &Engine, signal: libc::c_int) {
    // SAFETY: kill(2) on this test's own child.
    assert_eq!(unsafe { libc::kill(e.0.id() as libc::pid_t, signal) }, 0);
}

#[cfg(unix)]
#[test]
fn each_run_says_how_the_one_before_ended() {
    let d = Dir::new("ends");
    let patch = d.file("patch.toml");
    let mut e = start(&patch, &[]);
    d.until(LOG, UP, 1);
    signal(&e, libc::SIGTERM);
    assert_eq!(e.0.wait().unwrap().code(), Some(0));
    assert!(d.text(LOG).contains("the program ends, as it was told"));

    let mut e = start(&patch, &[]);
    d.until(LOG, "the run before (1, version ", 1);
    d.until(LOG, UP, 2);
    // Two at once: the second ends it at once, or finds it gone.
    signal(&e, libc::SIGTERM);
    signal(&e, libc::SIGINT);
    e.0.wait().unwrap();

    let e = start(&patch, &[]);
    d.until(LOG, UP, 3);
    drop(e);

    // The port is taken.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let mut fails = command(&patch, &[&HERE[..], &["--metrics", &port]].concat());
    assert_eq!(fails.status().unwrap().code(), Some(1));
    let text = d.text(LOG);
    let cause = |cause: &str| assert!(text.contains(cause), "{cause}\n{text}");
    cause(") was stopped");
    #[cfg(target_os = "linux")]
    cause("(3, version ");
    #[cfg(target_os = "linux")]
    cause("did not end in order; the computer has not been started since");
    cause("the program ends: cannot serve the metrics on 127.0.0.1:");
    // A fifth start would be one line alone.
    let mark = d.text("patch.mark");
    let ended = mark.lines().last().unwrap();
    assert!(
        ended.starts_with("ended error addr:") && ended.contains("cannot serve"),
        "{mark}"
    );
    // Entries that hold an address say where it stands.
    assert!(d.text(LOG).contains("\taddr:"));
}

#[test]
fn a_second_copy_changes_neither_the_log_nor_the_mark() {
    let d = Dir::new("copy");
    let patch = d.file("patch.toml");
    let _e = start(&patch, &[]);
    d.until(LOG, UP, 1);
    std::thread::sleep(Duration::from_secs(1));
    let mark = d.text("patch.mark");
    assert!(mark.starts_with("run 1\n"));
    let mut second = command(&patch, &HERE);
    assert_eq!(second.status().unwrap().code(), Some(1));
    assert_eq!(mark, d.text("patch.mark"));
    // The first may go on saying something of its own.
    let log = d.text(LOG);
    assert!(log.lines().all(|l| l.starts_with("1.")), "{log}");
    assert_eq!(log.matches("the program starts").count(), 1, "{log}");
}

#[test]
fn two_engines_never_write_one_file() {
    let d = Dir::new("two");
    let one = start(&d.file("a.toml"), &[]);
    let two = start(&d.file("b.toml"), &[]);
    d.until("a.engine.log", UP, 1);
    d.until("b.engine.log", UP, 1);
    assert_ne!(d.text("a.engine.log"), d.text("b.engine.log"));
    drop((one, two));

    // Of the same name in one folder of logs: the second keeps its own in memory.
    let logs = d.file("logs");
    let logs_there = ["--log-dir", logs.to_str().unwrap()];
    let _one = start(&d.file("x/patch.toml"), &logs_there);
    d.until("logs/patch.engine.log", UP, 1);
    let mut second = command(&d.file("y/patch.toml"), &[&HERE[..], &logs_there].concat());
    let mut second = Engine(second.stderr(Stdio::piped()).spawn().unwrap());
    std::thread::sleep(Duration::from_secs(3));
    let _ = second.0.kill();
    let mut said = String::new();
    std::io::Read::read_to_string(&mut second.0.stderr.take().unwrap(), &mut said).unwrap();
    assert!(said.contains("another program writes the log"), "{said}");
    let text = d.text("logs/patch.engine.log");
    assert_eq!(text.matches("the program starts").count(), 1, "{text}");
}

#[test]
fn an_address_that_changes_is_one_entry_within_one_run() {
    let d = Dir::new("address");
    let list = d.file("interfaces");
    std::fs::write(&list, "lo9 127.0.0.1\n").unwrap();
    let from = list.to_str().unwrap();
    let more = ["--interface", "lo9", "--interfaces-from", from];
    let _e = Engine(command(&d.file("patch.toml"), &more).spawn().unwrap());
    d.until(LOG, UP, 1);
    // Any address of this machine: its loopback has a whole network, but not on every system.
    let to = if cfg!(target_os = "macos") {
        return;
    } else {
        "127.0.0.2"
    };
    std::fs::write(&list, format!("lo9 {to}\n")).unwrap();
    d.until(LOG, UP, 2);
    let text = d.text(LOG);
    let told = "the address changed from 127.0.0.1 to 127.0.0.2";
    assert_eq!(text.matches(told).count(), 1, "{text}");
    assert!(text.lines().all(|l| l.starts_with("1.")), "{text}");
}

#[test]
fn a_run_that_writes_nothing_writes_no_log_either() {
    let d = Dir::new("read-only");
    let patch = d.file("patch.toml");
    std::fs::write(&patch, "version = 3\nname = \"x\"\noutputs = [\"Out 1\"]\n").unwrap();
    for mode in ["--read-only", "--pinned"] {
        let e = start(&patch, &[mode]);
        std::thread::sleep(Duration::from_secs(3));
        drop(e);
        let there: Vec<_> = std::fs::read_dir(&d.0)
            .unwrap()
            .map(|f| f.unwrap().file_name())
            .collect();
        assert_eq!(there, ["patch.toml"], "{mode}");
        // Told where, it writes the log and no mark.
        let logs = d.file("logs");
        let e = start(&patch, &[mode, "--log-dir", logs.to_str().unwrap()]);
        d.until("logs/patch.engine.log", UP, 1);
        drop(e);
        assert_eq!(std::fs::read_dir(&logs).unwrap().count(), 1);
        std::fs::remove_dir_all(&logs).unwrap();
    }
}

#[test]
fn a_report_is_made_with_an_engine_running_and_with_none() {
    let d = Dir::new("report");
    let patch = d.file("patch.toml");
    let e = start(&patch, &["--name", "Anna's Rack"]);
    d.until(LOG, UP, 1);
    let of = ["--patch", patch.to_str().unwrap(), "--out"];
    let make = |name: &str, more: &[&str]| {
        let out = d.file(name);
        let done = report(&[&of[..], &[out.to_str().unwrap()], more].concat());
        let said = String::from_utf8_lossy(&done.stdout).into_owned();
        assert!(
            done.status.success(),
            "{}",
            String::from_utf8_lossy(&done.stderr)
        );
        assert!(said.contains(name), "{said}");
        d.text(name)
    };
    let text = make("one.txt", &[]);
    assert!(text.contains("an engine runs: version "), "{text}");
    assert!(text.contains("it has not ended"), "{text}");
    drop(e);
    let text = make("two.txt", &[]);
    assert!(text.contains("no engine runs on this patch file"), "{text}");
    assert!(text.contains("did not end in order"), "{text}");
    assert!(
        text.contains(UP) && text.contains("options: --card null"),
        "{text}"
    );
    assert!(!text.contains("Anna"), "{text}");
    let list = d.text("two-names-KEEP-PRIVATE.txt");
    assert!(list.starts_with("Never send this file") && list.contains("Anna's Rack"));
    assert!(make("three.txt", &["--names"]).contains("Anna's Rack"));
    assert!(!d.file("three-names-KEEP-PRIVATE.txt").exists());
    // One that is there stays as it is.
    let again = report(&[&of[..], &[d.file("two.txt").to_str().unwrap()]].concat());
    assert_eq!(again.status.code(), Some(1));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for f in ["two.txt", "two-names-KEEP-PRIVATE.txt"] {
            let mode = std::fs::metadata(d.file(f)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{f}");
        }
    }
}

/// The report never opens what is no file of the engine's own.
#[cfg(unix)]
#[test]
fn a_report_reads_no_link_and_waits_for_no_pipe() {
    let d = Dir::new("links");
    let patch = d.file("patch.toml");
    let e = start(&patch, &[]);
    d.until(LOG, UP, 1);
    drop(e);
    let secret = d.file("secret");
    std::fs::write(&secret, "root:TOPSECRET1:1\nx\nanna:TOPSECRET2:1\n").unwrap();
    let all = [
        "patch.crash",
        "patch.mark",
        "patch.toml",
        "patch.toml.previous",
        "patch.toml.lock",
        LOG,
        "patch.engine.1.log",
        "patch.log",
    ];
    let make = |out: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_anyway-route"))
            .args([
                "report",
                "--names",
                "--patch",
                patch.to_str().unwrap(),
                "--out",
            ])
            .arg(d.file(out))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let began = Instant::now();
        while child.try_wait().unwrap().is_none() {
            if began.elapsed() > SOON {
                let _ = child.kill();
                panic!("{out}: the report hangs");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        d.text(out)
    };
    for name in all {
        let _ = std::fs::remove_file(d.file(name));
        std::os::unix::fs::symlink(&secret, d.file(name)).unwrap();
    }
    let text = make("of-links.txt");
    assert!(!text.contains("TOPSECRET"), "{text}");
    assert!(text.contains("not read: patch.crash"), "{text}");
    for name in all {
        std::fs::remove_file(d.file(name)).unwrap();
        let path = std::ffi::CString::new(d.file(name).to_str().unwrap()).unwrap();
        // SAFETY: mkfifo(3) on a path that ends with a null.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    }
    let text = make("of-pipes.txt");
    assert!(text.contains("not read: patch.crash"), "{text}");
}

#[test]
fn no_control_character_reaches_a_report() {
    let d = Dir::new("escapes");
    let patch = d.file("patch.toml");
    let bad = "\u{1b}]0;PWNED\u{7}\u{1b}[2J";
    std::fs::write(
        d.file("patch.mark"),
        format!("run 9\nversion 1{bad}\npid 1\nstarts 1\nwritten 1\n"),
    )
    .unwrap();
    std::fs::write(
        d.file("patch.crash"),
        format!("run 1, 2026{bad}, thread main, x.rs:1, 1 times\nx{bad}\n 0: {bad} frame\n\n"),
    )
    .unwrap();
    std::fs::write(d.file("patch.log"), format!("old {bad}\n")).unwrap();
    for more in [&[][..], &["--names"]] {
        let out = d.file(&format!("r{}.txt", more.len()));
        let of = [
            "--patch",
            patch.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ];
        assert!(report(&[&of[..], more].concat()).status.success());
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(
            text.chars().all(|c| c == '\n' || !c.is_control()),
            "{text:?}"
        );
    }
}

#[test]
fn a_list_of_names_left_from_before_costs_no_half_report() {
    let d = Dir::new("old-list");
    let patch = d.file("patch.toml");
    std::fs::write(d.file("r-names-KEEP-PRIVATE.txt"), "old").unwrap();
    let out = d.file("r.txt");
    let of = [
        "--patch",
        patch.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ];
    let done = report(&of);
    assert_eq!(done.status.code(), Some(1));
    assert!(!out.exists(), "a report with no list of its own");
    assert_eq!(d.text("r-names-KEEP-PRIVATE.txt"), "old");
}

#[cfg(unix)]
#[test]
fn a_killed_engine_is_told_as_killed_though_another_shares_its_folder_of_logs() {
    let d = Dir::new("shared");
    let logs = d.file("logs");
    let there = ["--log-dir", logs.to_str().unwrap()];
    let log = "logs/patch.engine.log";
    let one = start(&d.file("a/patch.toml"), &there);
    d.until(log, UP, 1);
    let mut two = start(&d.file("b/patch.toml"), &there);
    std::thread::sleep(Duration::from_secs(3));
    signal(&two, libc::SIGTERM);
    assert_eq!(two.0.wait().unwrap().code(), Some(0));
    // Killed.
    drop(one);
    let _one = start(&d.file("a/patch.toml"), &there);
    d.until(log, "the run before (", 1);
    let text = d.text(log);
    assert!(!text.contains("was stopped"), "{text}");
    assert!(text.contains(") did not end in order"), "{text}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_log_that_cannot_be_written_is_told_in_the_history() {
    let d = Dir::new("told");
    // A folder where the file goes: it can never be written.
    std::fs::create_dir_all(d.file("logs/patch.engine.log")).unwrap();
    let logs = d.file("logs");
    let more = [&HERE[..], &["--log-dir", logs.to_str().unwrap()]].concat();
    let out = std::fs::File::create(d.file("out")).unwrap();
    let mut c = command(&d.file("patch.toml"), &more);
    let _e = Engine(c.stdout(out).spawn().unwrap());
    // The history's own form.
    d.until("out", "[engine] the log ", 1);
    assert!(d.text("out").contains("cannot be written"));
}
