// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine says when an audio thread stands still, while it does: one thread of a running
//! engine is held from outside, as a tracer holds it (ptrace(2), which a process may do to its
//! own child), and the others go on. A send whose thread is held goes on without it.
//!
//! Ignored by `cargo test`: it sends streams, so it runs in a network namespace of its own, by
//! `scripts/test-sound-watch.sh`.

#![cfg(target_os = "linux")]

#[path = "memory_lock.rs"]
#[allow(dead_code)]
mod engine;

use std::time::{Duration, Instant};

use engine::{Engine, Sender};

/// The thread of `e` whose name begins with `name`.
fn thread(e: &Engine, name: &str) -> libc::pid_t {
    let all = std::fs::read_dir(format!("/proc/{}/task", e.child.id())).unwrap();
    let of = |t: std::fs::DirEntry| {
        let comm = std::fs::read_to_string(t.path().join("comm")).ok()?;
        let id = t.file_name().to_str()?.parse().ok()?;
        comm.starts_with(name).then_some(id)
    };
    let found = all.filter_map(|t| of(t.ok()?)).next();
    found.unwrap_or_else(|| panic!("no thread {name}:\n{}", e.log()))
}

/// Holds one thread of the engine for `time`; the others go on.
fn hold(e: &Engine, name: &str, time: Duration) {
    let id = thread(e, name);
    let none = std::ptr::null_mut::<libc::c_void>();
    // SAFETY: ptrace(2) and waitpid(2) on a thread of this process's own child; nothing of its
    // memory is touched.
    unsafe {
        assert_eq!(libc::ptrace(libc::PTRACE_SEIZE, id, none, none), 0);
        assert_eq!(libc::ptrace(libc::PTRACE_INTERRUPT, id, none, none), 0);
        assert_eq!(libc::waitpid(id, std::ptr::null_mut(), libc::__WALL), id);
    }
    std::thread::sleep(time);
    // SAFETY: as above.
    let let_go = unsafe { libc::ptrace(libc::PTRACE_DETACH, id, none, none) };
    if let_go != 0 {
        // The engine was ended meanwhile, by its own watchdog; the thread is this tracer's to
        // take leave of, and the program is not gone before that.
        let why = std::io::Error::last_os_error();
        assert_eq!(why.raw_os_error(), Some(libc::ESRCH));
        // SAFETY: as above.
        unsafe { libc::waitpid(id, std::ptr::null_mut(), libc::__WALL) };
    }
}

/// Waits for a history line that holds `what`; the lines since `from` bytes of the log.
fn until_said(e: &Engine, from: usize, what: &str) -> String {
    let began = Instant::now();
    loop {
        let log = e.log();
        let since = log[from..].to_string();
        if since.contains(what) {
            return since;
        }
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "never said: {what}\n{log}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore]
fn a_thread_held_is_said_while_it_is_held() {
    let _sender = Sender::start();
    let e = engine::start_playing("watch");
    engine::until_it_sends(&e);
    until_said(&e, 0, "[8] receiving");
    // Longer than a stream just begun has to be heard first.
    std::thread::sleep(Duration::from_secs(6));
    assert!(!e.log().contains("stands still"), "{}", e.log());
    assert!(!e.log().contains("is played"), "{}", e.log());

    // The sound card's.
    let from = e.log().len();
    std::thread::scope(|s| {
        s.spawn(|| hold(&e, "anyway-null-car", Duration::from_secs(6)));
        until_said(
            &e,
            from,
            "the sound card has stopped taking sound: nothing was played for 2 s",
        );
        until_said(
            &e,
            from,
            "nothing of 8 streams is played, though their packets arrive",
        );
        assert!(!e.log()[from..].contains("again"), "{}", e.log());
    });
    until_said(&e, from, "the sound card takes sound again, after about ");
    until_said(&e, from, "all 8 streams are played again, after ");
}

#[test]
#[ignore]
fn a_send_whose_thread_is_held_goes_on_without_it() {
    let _sender = Sender::start();
    let e = engine::start_playing("stuck-send");
    engine::until_it_sends(&e);
    until_said(&e, 0, "[8] receiving");
    let from = e.log().len();
    let sends_again = std::thread::scope(|s| {
        s.spawn(|| hold(&e, "route-send-9", Duration::from_secs(12)));
        until_said(&e, from, "was left behind");
        let said = until_said(&e, from, "[9] sending again");
        assert!(!said.contains("has ended"), "still held: {said}");
        assert!(!said.contains("streams is played"), "{said}");
        e.log().len()
    });
    // Let go, the old one ends, and the new one goes on.
    let said = until_said(&e, from, "the thread left behind has ended, after ");
    assert_eq!(said.matches("[9] sending again").count(), 1, "{said}");
    std::thread::sleep(Duration::from_secs(3));
    let after = e.log()[sends_again..].to_string();
    assert!(!after.contains("[9] failed"), "{after}");
    assert!(!after.contains("stopped sending"), "{after}");
}

/// Ends of the engine some seconds ago, as it keeps them.
fn ended_before(times: u64) -> impl FnOnce(&std::path::Path) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = now.unwrap().as_millis() as u64;
    let all: Vec<String> = (1..=times)
        .map(|n| (now - n * 30_000).to_string())
        .collect();
    move |dir| {
        std::fs::write(
            dir.join("watchdog-sound"),
            format!("ends {}\n", all.join(" ")),
        )
        .unwrap()
    }
}

#[test]
#[ignore]
fn a_sound_that_stands_still_ends_the_program_when_asked_but_not_for_ever() {
    let _sender = Sender::start();
    let args = ["--watchdog-sound", "5"];
    // The third time within ten minutes: ended, for a supervisor to start it again.
    let mut e = engine::start_playing_with("ends", &args, ended_before(2));
    until_said(&e, 0, "[8] receiving");
    std::thread::sleep(Duration::from_secs(2));
    hold(&e, "anyway-null-car", Duration::from_secs(9));
    let status = e.child.wait().unwrap();
    assert_eq!(status.code(), Some(70), "{}", e.log());
    let why = "the sound card's thread has stood still for 5 s (3 of 3 in 10 minutes); ending";
    assert!(e.log().contains(why), "{}", e.log());
    drop(e);

    // The fourth: it goes on, and the alert says so.
    let mut e = engine::start_playing_with("goes-on", &args, ended_before(3));
    until_said(&e, 0, "[8] receiving");
    std::thread::sleep(Duration::from_secs(2));
    hold(&e, "anyway-null-car", Duration::from_secs(9));
    until_said(&e, 0, "alert: the sound keeps standing still");
    until_said(&e, 0, "the sound card takes sound again, after about");
    assert!(e.child.try_wait().unwrap().is_none(), "{}", e.log());
}
