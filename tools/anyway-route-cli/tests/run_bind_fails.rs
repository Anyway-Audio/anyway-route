// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `anyway-route run` on a taken AES70 port, with a patch file that cannot be read: the program, not a
//! helper of it, must say that the patch could not be read before it says it cannot listen.
//! Loopback only; the patch file exists, so no sound device is needed to get as far as the bind.

use std::process::Command;

/// A listener on a free loopback port in 49152 to 65535, the range AES70-3-2024 8.4.3.1.1 and
/// 8.4.3.4.1 hold the engine's AES70 listeners to (the system's own pick may be below it).
fn bind_dynamic() -> std::net::TcpListener {
    let start = 49152 + (std::process::id() % 16000) as u16;
    (start..=65535)
        .chain(49152..start)
        .find_map(|p| std::net::TcpListener::bind(("127.0.0.1", p)).ok())
        .expect("a free port in 49152 to 65535")
}

#[test]
fn run_says_the_unreadable_patch_before_it_fails_to_listen() {
    let dir = std::env::temp_dir().join(format!("anyway-route-run-bind-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let patch = dir.join("patch.toml");
    std::fs::write(&patch, b"not a patch \xff\xfe").unwrap();
    let taken = bind_dynamic();
    let port = taken.local_addr().unwrap().port();

    let out = Command::new(env!("CARGO_BIN_EXE_anyway-route"))
        .args([
            "run",
            "--interface",
            "127.0.0.1",
            "--no-announce",
            "--discovery",
            "sap",
            "--port",
        ])
        .arg(port.to_string())
        .arg("--patch")
        .arg(&patch)
        .output()
        .expect("the program runs");
    let _ = std::fs::remove_dir_all(&dir);

    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    let said = err
        .find("the patch file could not be read")
        .unwrap_or_else(|| panic!("the unreadable patch is not said: {err}"));
    let failed = err
        .find("cannot listen on")
        .unwrap_or_else(|| panic!("the bind failure is not said: {err}"));
    assert!(said < failed, "{err}");
}

#[test]
fn run_with_web_on_a_taken_port_says_every_address_it_cannot_listen_on() {
    let dir = std::env::temp_dir().join(format!("anyway-route-run-web-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let patch = dir.join("patch.toml");
    std::fs::write(&patch, b"not a patch \xff\xfe").unwrap();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let web = taken.local_addr().unwrap().port();
    let free = bind_dynamic();
    let port = free.local_addr().unwrap().port();
    let free_ws = bind_dynamic();
    let ws = free_ws.local_addr().unwrap().port();
    drop(free);
    drop(free_ws);

    let out = Command::new(env!("CARGO_BIN_EXE_anyway-route"))
        .args([
            "run",
            "--interface",
            "127.0.0.1",
            "--no-announce",
            "--discovery",
            "sap",
            "--port",
        ])
        .arg(port.to_string())
        .arg("--web")
        .arg(web.to_string())
        .arg("--ws-port")
        .arg(ws.to_string())
        .arg("--patch")
        .arg(&patch)
        .output()
        .expect("the program runs");
    let _ = std::fs::remove_dir_all(&dir);

    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    let want = format!("cannot listen on 127.0.0.1:{port}, 127.0.0.1:{web} and 127.0.0.1:{ws}");
    assert!(err.contains(&want), "{err}");
}

#[test]
fn run_waiting_for_ports_does_not_end_on_a_taken_port_and_says_so_once() {
    let dir = std::env::temp_dir().join(format!("anyway-route-run-wait-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let patch = dir.join("patch.toml");
    let taken = bind_dynamic();
    let port = taken.local_addr().unwrap().port();

    let child = Command::new(env!("CARGO_BIN_EXE_anyway-route"))
        .args([
            "run",
            "--interface",
            "127.0.0.1",
            "--no-announce",
            "--discovery",
            "sap",
            "--wait-for-ports",
            "--port",
        ])
        .arg(port.to_string())
        .arg("--patch")
        .arg(&patch)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the program runs");
    let mut child = child;
    // Three looks at least (1 s, then 2 s): still running, said once.
    std::thread::sleep(std::time::Duration::from_millis(3_500));
    let running = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    let out = child.wait_with_output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    drop(taken);

    let err = String::from_utf8_lossy(&out.stderr);
    assert!(running, "the program ended: {err}");
    assert_eq!(err.matches("in use by another program").count(), 1, "{err}");
    assert!(!err.contains("cannot listen on"), "{err}");
}

/// `--page-at` naming the engine's own web listener is refused before anything listens: the
/// page there would be the one that sends the browser there.
#[test]
fn run_refuses_a_page_at_its_own_address() {
    for (n, host) in ["127.0.0.1", "localhost"].into_iter().enumerate() {
        let dir = std::env::temp_dir().join(format!(
            "anyway-route-run-page-at-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let patch = dir.join("patch.toml");
        std::fs::write(&patch, b"not a patch \xff\xfe").unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_anyway-route"))
            .args([
                "run",
                "--interface",
                "127.0.0.1",
                "--no-announce",
                "--discovery",
                "sap",
                "--web",
                "18099",
                "--page-at",
            ])
            .arg(format!("http://{host}:18099/?engine=a"))
            .arg("--patch")
            .arg(&patch)
            .output()
            .expect("the program runs");
        let _ = std::fs::remove_dir_all(&dir);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{err}");
        assert!(
            err.contains(&format!(
                "--page-at http://{host}:18099/?engine=a is this engine's own address"
            )),
            "{err}"
        );
        assert!(!err.contains("cannot listen on"), "nothing listened: {err}");
    }
}
