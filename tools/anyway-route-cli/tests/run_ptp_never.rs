// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `anyway-route run --ptp never`, as the Mac's loopback tests and a phone's core use it. Two
//! runs of the real program on loopback, in a PTP domain (123) no clock on a test network
//! serves, should the policy ever be ignored:
//!
//! - its default send opens on its own clock, and nothing about PTP is tried;
//! - it joins a subscription whose description names a PTP clock, as an AES67 stream's does,
//!   and asks for no PTP clock. This is the run that shows `--ptp never` reaches the runner:
//!   the send side is on its own clock with or without the runner's policy, but a join of a
//!   stream that names PTP asks the runner for a clock unless the runner is told Never.
//!
//! What shows a clock was asked for is the program's own lines: a clock that cannot start says
//! "PTP in domain 123 could not start" (as it does where the program may not bind UDP 319, an
//! ordinary user on Linux or macOS), and one that starts leaves the join waiting for its lock.
//! Where the program may bind 319 (as root, as in the Linux CI container) a started clock also
//! holds a socket on UDP 319 and 320, which the run looks for on Linux (`/proc`); as an
//! ordinary user that look finds nothing either way and proves nothing, the lines do. No
//! privilege is needed.

use std::io::BufRead;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A free loopback port in 49152 to 65535 (the engine's AES70 range), let go for the engine to
/// take: none given before in this process is given again, so tests running at once, and one
/// run's two ports, do not pick the same. (Skipping a few past the last one given is not
/// enough: Windows keeps runs of ports in this range for itself, and every search that starts
/// in such a run lands on the first port after it.)
fn free_port() -> u16 {
    use std::sync::Mutex;
    static GIVEN: Mutex<Vec<u16>> = Mutex::new(Vec::new());
    let mut given = GIVEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let start = 49152 + (std::process::id() % 8000) as u16;
    let port = (start..=65535)
        .chain(49152..start)
        .filter(|p| !given.contains(p))
        .find(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok())
        .expect("a free port in 49152 to 65535");
    given.push(port);
    port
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

/// The engine ended at start on a port another program took first: "Address already in use"
/// on Linux and macOS, WSAEADDRINUSE on Windows ("Only one usage of each socket address").
fn port_taken(lines: &str) -> bool {
    lines.contains("Address already in use") || lines.contains("os error 10048")
}

/// What a run of `anyway-route run` said and the PTP ports it was seen holding (Linux only).
struct Ran {
    lines: String,
    held: Vec<u16>,
    /// The line `until` waited for came.
    came: bool,
}

/// Runs the engine on 127.0.0.1 with `--card null --domain 123` and `args`, its state in a
/// folder of its own (written first by `prepare`), until a line `until` takes has come and two
/// seconds more (several engine passes), or 20 s at most.
///
/// The AES70 ports are free when picked but let go for the engine to take, so another test (or
/// program) may take one first: the engine then ends at start ([`port_taken`]), and the run is
/// made again on two other ports, up to five times.
fn run(tag: &str, args: &[&str], prepare: impl Fn(&std::path::Path), until: &str) -> Ran {
    let mut ran = None;
    for attempt in 1..=5 {
        let state = std::env::temp_dir().join(format!(
            "anyway-route-ptp-never-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&state);
        std::fs::create_dir_all(&state).unwrap();
        prepare(&state);
        let this = run_once(&state, args, until);
        let _ = std::fs::remove_dir_all(&state);
        let taken = port_taken(&this.lines);
        if taken {
            eprintln!("run {attempt}: a port was taken first; again on others");
        }
        ran = Some(this);
        if !taken {
            break;
        }
    }
    ran.expect("at least one run")
}

/// One run of [`run`], its state in `state`.
fn run_once(state: &std::path::Path, args: &[&str], until: &str) -> Ran {
    let port = free_port();
    let ws_port = free_port();
    let mut child = Command::new(env!("CARGO_BIN_EXE_anyway-route"))
        .arg("run")
        .args([
            "--interface",
            "127.0.0.1",
            "--no-announce",
            "--discovery",
            "sap",
            "--no-web",
        ])
        .args(["--card", "null", "--domain", "123"])
        .args(args)
        .args([
            "--port",
            &port.to_string(),
            "--ws-port",
            &ws_port.to_string(),
        ])
        .arg("--state-dir")
        .arg(state)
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
    let mut came_at = None;
    while began.elapsed() < Duration::from_secs(20) {
        if let Ok(line) = rx.recv_timeout(Duration::from_millis(50)) {
            if line.contains(until) && came_at.is_none() {
                came_at = Some(Instant::now());
            }
            seen.push(line);
        }
        #[cfg(target_os = "linux")]
        held.extend(
            udp_ports_of(child.id())
                .into_iter()
                .filter(|p| *p == 319 || *p == 320),
        );
        if came_at.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) {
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
    Ran {
        lines: seen.join("\n"),
        held,
        came: came_at.is_some(),
    }
}

/// Nothing of PTP was tried: no clock asked for (its lines), none held (its ports, where they
/// can be seen and bound).
fn no_ptp(ran: &Ran) {
    let all = &ran.lines;
    assert!(all.contains("ptp: never (--ptp never)"), "{all}");
    assert!(
        !all.contains("PTP in domain"),
        "a PTP clock was asked for:\n{all}"
    );
    assert!(!all.contains("waiting for a PTP clock"), "{all}");
    assert!(
        ran.held.is_empty(),
        "a PTP socket was open: {:?}\n{all}",
        ran.held
    );
}

#[test]
fn ptp_never_opens_the_send_on_its_own_clock() {
    let ran = run(
        "send",
        &["--ptp", "never"],
        |_| {},
        "timed by its own clock",
    );
    // On loopback the send sends where the system lets multicast out of loopback (Windows
    // does not); it opens everywhere.
    assert!(ran.came, "the default send never opened:\n{}", ran.lines);
    no_ptp(&ran);
}

/// A patch with no default send and one subscription to a stream whose description names a
/// PTP clock in domain 123 (nobody sends it: the join is what is looked at).
fn ptp_named_patch(state: &std::path::Path) {
    let sdp = "v=0\r\no=- 1 1 IN IP4 127.0.0.1\r\ns=PTP-named test stream\r\nc=IN IP4 239.69.251.210/32\r\nt=0 0\r\nm=audio 5192 RTP/AVP 97\r\na=rtpmap:97 L24/48000/2\r\na=ptime:1\r\na=ts-refclk:ptp=IEEE1588-2008:02-00-00-FF-FE-00-00-01:123\r\na=mediaclk:direct=0\r\n";
    let patch = format!(
        "version = 2\nname = \"PTP never test\"\noutputs = [\"Out 1\", \"Out 2\"]\n\
         default_send_decided = true\nlast_id = 1\n\n\
         [[subscription]]\nid = 1\nlabel = \"PTP named\"\nname = \"PTP-named test stream\"\n\
         enabled = true\nlast_ptp = true\nredundant_set = 0\n\n\
         [[subscription.map]]\noutput = 1\nchannel = 1\n\n\
         [[subscription.path]]\nendpoint = 1\nsdp = \"\"\"\n{sdp}\"\"\"\n"
    );
    std::fs::write(state.join("patch.toml"), patch).unwrap();
}

/// The proof that `--ptp never` reaches the engine's runner: a join of a stream that names PTP
/// asks for no clock. Without the policy (main.rs's `set_ptp_policy` call removed, or `--ptp
/// auto`) the same run says "PTP in domain 123 could not start" as an ordinary user, or holds
/// 319 and 320 and waits for a lock as root, and fails.
#[test]
fn ptp_never_joins_a_stream_that_names_ptp_and_asks_for_no_clock() {
    let ran = run("join", &["--ptp", "never"], ptp_named_patch, "[1] joining");
    assert!(
        ran.came,
        "the subscription was never joined:\n{}",
        ran.lines
    );
    no_ptp(&ran);
}
