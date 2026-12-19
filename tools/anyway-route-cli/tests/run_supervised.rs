// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `anyway-route run` as a supervisor sees it: waiting for an address that is not there ends
//! with an error once the wait is over; a pinned engine needs its file; a damaged patch file is
//! read from its previous copy, said on stderr, and set aside. Loopback and addresses of the
//! documentation range only; no sound device is needed to get as far as these.

use std::process::{Command, Output};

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
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let out = run(&[
        "--interface",
        "127.0.0.1",
        "--no-announce",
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
