// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `anyway-route run --ptp never`, as the Mac's loopback tests and a phone's core use it: the
//! engine's default send opens on its own clock, nothing about PTP is tried, and (where the
//! system lists them: Linux) the program never holds a socket on UDP 319 or 320, the ports a
//! PTP clock sends from. Loopback only, no privilege, and a PTP domain (123) no clock on a test
//! network serves, should the policy ever be ignored.

use std::io::BufRead;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A listener on a free loopback port in 49152 to 65535 (the engine's AES70 range), let go
/// for the engine to take.
fn free_port(not: u16) -> u16 {
    let start = 49152 + (std::process::id() % 16000) as u16;
    (start..=65535)
        .chain(49152..start)
        .filter(|p| *p != not)
        .find(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok())
        .expect("a free port in 49152 to 65535")
}

/// The local UDP ports of process `pid`'s sockets, from `/proc/<pid>/fd` and `/proc/net/udp`
/// (and `udp6`), which a process may read for its own child.
#[cfg(target_os = "linux")]
fn udp_ports_of(pid: u32) -> Vec<u16> {
    let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return Vec::new();
    };
    let inodes: Vec<String> = fds
        .filter_map(|entry| std::fs::read_link(entry.ok()?.path()).ok())
        .filter_map(|link| {
            let link = link.to_string_lossy().into_owned();
            Some(
                link.strip_prefix("socket:[")?
                    .strip_suffix(']')?
                    .to_string(),
            )
        })
        .collect();
    let mut ports = Vec::new();
    for table in ["/proc/net/udp", "/proc/net/udp6"] {
        let Ok(text) = std::fs::read_to_string(table) else {
            continue;
        };
        for line in text.lines().skip(1) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (Some(local), Some(inode)) = (fields.get(1), fields.get(9)) else {
                continue;
            };
            if inodes.iter().any(|i| i == inode) {
                if let Some(port) = local
                    .rsplit(':')
                    .next()
                    .and_then(|hex| u16::from_str_radix(hex, 16).ok())
                {
                    ports.push(port);
                }
            }
        }
    }
    ports
}

#[test]
fn ptp_never_opens_the_send_on_its_own_clock_and_holds_no_ptp_socket() {
    let state = std::env::temp_dir().join(format!("anyway-route-ptp-never-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&state);
    std::fs::create_dir_all(&state).unwrap();
    let port = free_port(0);
    let ws_port = free_port(port);
    let mut child = Command::new(env!("CARGO_BIN_EXE_anyway-route"))
        .arg("run")
        .args(["--interface", "127.0.0.1", "--no-announce", "--no-web"])
        .args(["--card", "null", "--ptp", "never", "--domain", "123"])
        .args([
            "--port",
            &port.to_string(),
            "--ws-port",
            &ws_port.to_string(),
        ])
        .arg("--state-dir")
        .arg(&state)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program runs");
    let (tx, rx) = mpsc::channel::<String>();
    for out in [
        Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>,
        Box::new(child.stderr.take().unwrap()),
    ] {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
    }
    let mut seen: Vec<String> = Vec::new();
    // Read on Linux only (from /proc); elsewhere it stays empty.
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut held: Vec<u16> = Vec::new();
    let began = Instant::now();
    // Until the default send has opened (on loopback it sends where the system lets multicast
    // out of loopback; Windows does not), and a moment more (several engine passes).
    let mut sending_at = None;
    while began.elapsed() < Duration::from_secs(20) {
        if let Ok(line) = rx.recv_timeout(Duration::from_millis(50)) {
            if line.contains("timed by its own clock") && sending_at.is_none() {
                sending_at = Some(Instant::now());
            }
            seen.push(line);
        }
        #[cfg(target_os = "linux")]
        held.extend(
            udp_ports_of(child.id())
                .into_iter()
                .filter(|p| *p == 319 || *p == 320),
        );
        if sending_at.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) {
            break;
        }
        if child.try_wait().unwrap().is_some() {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    while let Ok(line) = rx.try_recv() {
        seen.push(line);
    }
    let _ = std::fs::remove_dir_all(&state);
    let all = seen.join("\n");
    assert!(
        sending_at.is_some(),
        "the default send never opened:\n{all}"
    );
    assert!(all.contains("ptp: never (--ptp never)"), "{all}");
    assert!(all.contains("timed by its own clock"), "{all}");
    assert!(!all.contains("PTP in domain"), "PTP was tried:\n{all}");
    assert!(!all.contains("waiting for a PTP clock"), "{all}");
    assert!(held.is_empty(), "a PTP socket was open: {held:?}\n{all}");
}
