// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `anyway-route run` as a supervisor sees it: waiting for an address that is not there ends
//! with an error once the wait is over; a pinned engine needs its file; a damaged patch file is
//! read from its previous copy, said on stderr, and set aside; an interface whose address changes
//! is followed, and each engine let go (no thread or open file kept, where the system says).
//! Loopback and addresses of the documentation range only; no sound device is needed to get as
//! far as these.

use std::process::{Command, Output};

/// A listener on a free loopback port in 49152 to 65535, the range AES70-3-2024 8.4.3.1.1 and
/// 8.4.3.4.1 hold the engine's AES70 listeners to (the system's own pick may be below it).
/// No port given before in this process is given again: the tests here run at once, and one
/// lets its port go for its engine to take while another holds its own to be found taken. A
/// search that only looked for a free port gave both the same one, whenever the second looked
/// between the first's letting go and its engine's bind ("cannot listen on ...: Address
/// already in use" in the test that follows an address).
fn bind_dynamic() -> std::net::TcpListener {
    use std::sync::Mutex;
    static GIVEN: Mutex<Vec<u16>> = Mutex::new(Vec::new());
    let mut given = GIVEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let start = 49152 + (std::process::id() % 16000) as u16;
    let listener = (start..=65535)
        .chain(49152..start)
        .filter(|p| !given.contains(p))
        .find_map(|p| std::net::TcpListener::bind(("127.0.0.1", p)).ok())
        .expect("a free port in 49152 to 65535");
    given.push(listener.local_addr().expect("a bound port").port());
    listener
}

fn dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("anyway-route-sup-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_anyway-route"))
        .arg("run")
        .args(args)
        .output()
        .expect("the program runs")
}

#[test]
fn an_address_that_does_not_come_is_waited_for_then_an_error() {
    let d = dir("wait");
    let patch = d.join("patch.toml");
    // 192.0.2.1 (the documentation range) is on no machine.
    let out = run(&[
        "--interface",
        "192.0.2.1",
        "--wait-interface",
        "1",
        "--no-announce",
        "--discovery",
        "sap",
        "--patch",
        patch.to_str().unwrap(),
    ]);
    let (stdout, stderr) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert_eq!(out.status.code(), Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("waiting up to 1 s"), "{stdout}");
    assert!(stderr.contains("--wait-interface"), "{stderr}");
    assert!(!patch.exists(), "nothing was started");
    let _ = std::fs::remove_dir_all(&d);
}

/// An address that is not there yet is waited for with no end, said once, and taken the moment
/// the machine holds it: the program does not exit, as it did after a fixed wait. The machine's
/// interfaces are a file the test writes (`--interfaces-from`); no network is changed.
#[test]
fn an_address_that_comes_late_is_waited_for_without_an_end_and_said_once() {
    use std::io::BufRead;
    use std::time::{Duration, Instant};
    let d = dir("late");
    let list = d.join("interfaces");
    std::fs::write(&list, "").unwrap();
    let state = d.join("state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("patch.toml"),
        b"version = 2\nname = \"Example Engine\"\noutputs = [\"Out 1\"]\n",
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_anyway-route"))
        .arg("run")
        .args(["--interface", "late0", "--interfaces-from"])
        .arg(&list)
        .args([
            "--no-announce",
            "--discovery",
            "sap",
            "--no-web",
            "--state-dir",
        ])
        .arg(&state)
        .stdout(std::process::Stdio::piped())
        .stderr(std::fs::File::create(d.join("stderr")).unwrap())
        .spawn()
        .expect("the program runs");
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let stdout = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
        {
            let _ = tx.send(line);
        }
    });
    let mut seen: Vec<String> = Vec::new();
    // Well past the old 60 s default is too long for a test; past several backoff steps is
    // enough to show it does not end on a short bound: 6 s, with nothing said again.
    let until = Instant::now() + Duration::from_secs(6);
    while Instant::now() < until {
        if let Ok(line) = rx.recv_timeout(Duration::from_millis(200)) {
            seen.push(line);
        }
    }
    assert!(
        child.try_wait().unwrap().is_none(),
        "still waiting: {seen:?}"
    );
    let waiting = seen.iter().filter(|l| l.contains("waiting")).count();
    assert_eq!(waiting, 1, "said once: {seen:?}");
    // The address comes: taken within one pause (at most 10 s).
    std::fs::write(&list, "late0 127.0.0.1\n").unwrap();
    let until = Instant::now() + Duration::from_secs(30);
    let mut came = false;
    while Instant::now() < until && !came {
        if let Ok(line) = rx.recv_timeout(Duration::from_millis(200)) {
            came = line.contains("127.0.0.1 is there");
            seen.push(line);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(came, "{seen:?}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn an_interface_name_with_no_address_is_waited_for_then_an_error() {
    let d = dir("name");
    let patch = d.join("patch.toml");
    let out = run(&[
        "--interface",
        "no-such-interface-here",
        "--wait-interface",
        "1",
        "--no-announce",
        "--discovery",
        "sap",
        "--patch",
        patch.to_str().unwrap(),
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("the interface no-such-interface-here has no IPv4 address"),
        "{stderr}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_pinned_engine_needs_its_patch_file() {
    let d = dir("pinned");
    let out = run(&[
        "--interface",
        "127.0.0.1",
        "--no-announce",
        "--discovery",
        "sap",
        "--pinned",
        "--state-dir",
        d.to_str().unwrap(),
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("--pinned: there is no patch file"),
        "{stderr}"
    );
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0, "nothing written");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_damaged_patch_file_is_read_from_its_previous_copy_and_said_on_stderr() {
    let d = dir("recover");
    let patch = d.join("patch.toml");
    std::fs::write(&patch, b"version = 2\n[[damaged").unwrap();
    std::fs::write(
        d.join("patch.toml.previous"),
        b"version = 2\nname = \"Example Engine\"\noutputs = [\"Out 1\"]\n",
    )
    .unwrap();
    // A taken port ends the run right after the start lines.
    let taken = bind_dynamic();
    let port = taken.local_addr().unwrap().port().to_string();
    let out = run(&[
        "--interface",
        "127.0.0.1",
        "--no-announce",
        "--discovery",
        "sap",
        "--no-web",
        "--port",
        &port,
        "--state-dir",
        d.to_str().unwrap(),
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    let said = stderr
        .lines()
        .find(|l| l.contains("the patch file could not be read"))
        .unwrap_or_else(|| panic!("not said: {stderr}"));
    assert!(said.contains("patch.toml.previous"), "{said}");
    assert_eq!(
        std::fs::read(d.join("patch.toml.damaged")).unwrap(),
        b"version = 2\n[[damaged"
    );
    let saved = std::fs::read_to_string(&patch).unwrap();
    assert!(saved.contains("Example Engine"), "{saved}");
    let _ = std::fs::remove_dir_all(&d);
}

/// How many threads and open files the process `pid` has, where the system says (Linux).
#[cfg(target_os = "linux")]
fn held(pid: u32) -> Option<(usize, usize)> {
    // A read that fails fails the test: a check for leaks that is skipped finds none.
    let count = |what: &str| {
        let path = format!("/proc/{pid}/{what}");
        std::fs::read_dir(&path)
            .unwrap_or_else(|e| panic!("{path} cannot be read: {e}"))
            .count()
    };
    Some((count("task"), count("fd")))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn held(_pid: u32) -> Option<(usize, usize)> {
    None
}

/// What the process holds once it has settled: the same count read for a second and a half
/// on end (the new engine's threads are up, the old one's are gone, and whatever a start
/// runs for a moment is over), waited for up to 30 s. A fixed sleep read one engine in the
/// middle of its start and another after it on a loaded machine, and the two were compared.
#[cfg(not(target_os = "macos"))]
fn settled(pid: u32) -> Option<(usize, usize)> {
    use std::time::{Duration, Instant};
    let until = Instant::now() + Duration::from_secs(30);
    let Some(mut last) = held(pid) else {
        // Nothing to read here (Windows): the engine is given the time it was always given.
        std::thread::sleep(Duration::from_millis(1_500));
        return None;
    };
    let mut since = Instant::now();
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
        let now = held(pid)?;
        if now != last {
            (last, since) = (now, Instant::now());
        } else if since.elapsed() >= Duration::from_millis(1_500) {
            return Some(last);
        }
    }
    panic!("the engine's threads and open files never settled: last {last:?}");
}

// macOS holds only 127.0.0.1 on its loopback, so there is no second address to move to.
#[cfg(not(target_os = "macos"))]
#[test]
fn an_interface_whose_address_changes_is_followed_and_each_engine_is_let_go() {
    use std::io::BufRead;
    use std::time::{Duration, Instant};
    let d = dir("readdress");
    let list = d.join("interfaces");
    let state = d.join("state");
    std::fs::write(&list, "test0 127.0.0.1\n").unwrap();
    // A patch that names its outputs: a new one needs a sound device to learn them from.
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("patch.toml"),
        b"version = 2\nname = \"Example Engine\"\noutputs = [\"Out 1\"]\n",
    )
    .unwrap();
    let port = bind_dynamic().local_addr().unwrap().port().to_string();
    let mut child = Command::new(env!("CARGO_BIN_EXE_anyway-route"))
        .arg("run")
        .args(["--interface", "test0", "--interfaces-from"])
        .arg(&list)
        .args([
            "--no-announce",
            "--discovery",
            "sap",
            "--no-web",
            "--port",
            &port,
            "--state-dir",
        ])
        .arg(&state)
        .stdout(std::process::Stdio::piped())
        .stderr(std::fs::File::create(d.join("stderr")).unwrap())
        .spawn()
        .expect("the program runs");
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let stdout = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
        {
            let _ = tx.send(line);
        }
    });
    let mut seen = Vec::new();
    let mut wait_for = |want: &str| {
        let until = Instant::now() + Duration::from_secs(30);
        while Instant::now() < until {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(line) => {
                    let found = line.starts_with(want);
                    seen.push(line);
                    if found {
                        return;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break,
            }
        }
        let stderr = std::fs::read_to_string(d.join("stderr")).unwrap_or_default();
        panic!("not said: {want}\n{}\nstderr:\n{stderr}", seen.join("\n"));
    };
    wait_for("AES70: 127.0.0.1");
    let mut counts = Vec::new();
    for (n, to) in ["127.0.0.2", "127.0.0.1", "127.0.0.2", "127.0.0.1"]
        .iter()
        .enumerate()
    {
        std::fs::write(&list, format!("test0 {to}\n")).unwrap();
        wait_for(&format!("AES70: {to}"));
        counts.push((n, settled(child.id())));
    }
    let _ = child.kill();
    let _ = child.wait();
    // On Linux the counts are always there: the check below is never passed over.
    #[cfg(target_os = "linux")]
    assert!(counts.iter().all(|(_, c)| c.is_some()), "{counts:?}");
    // The second and the fourth engine run on the same address: the fourth holds no more.
    if let ((_, Some((threads_2, files_2))), (_, Some((threads_4, files_4)))) =
        (counts[1], counts[3])
    {
        assert!(
            threads_4 <= threads_2 && files_4 <= files_2,
            "threads {threads_2} then {threads_4}, open files {files_2} then {files_4}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}
