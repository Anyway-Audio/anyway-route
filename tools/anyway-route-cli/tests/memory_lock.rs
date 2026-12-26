// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The program's memory stays in place, on Linux: locked where the system sets no limit to it,
//! and otherwise said once, and gone on.
//!
//! The first test runs anywhere. The others are ignored by `cargo test`: they need a control
//! group whose memory they may set, and the right to lock without a limit, which
//! `scripts/test-memory-lock.sh` sees to.

#![cfg(target_os = "linux")]

use std::fmt::Write as _;
use std::io::Write as _;
use std::net::Ipv4Addr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyway_stream::net;

const LO: Ipv4Addr = Ipv4Addr::LOCALHOST;
const STREAMS: u8 = 8;
const SENDS: u8 = 4;
/// What the engine says at its start when its memory is not locked.
const NOT_LOCKED: &str = "memory: not locked";

/// An engine on loopback with a card of no hardware, that receives [`STREAMS`] streams and
/// sends [`SENDS`]; ended whatever happens.
pub struct Engine {
    pub child: Child,
    dir: PathBuf,
    /// Its own copy of the program, if it has one.
    copy: Option<PathBuf>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
        if let Some(copy) = &self.copy {
            let _ = std::fs::remove_file(copy);
        }
    }
}

fn patch() -> String {
    let names = |kind: &str| -> String {
        let all: Vec<String> = (1..=16).map(|n| format!("\"{kind} {n}\"")).collect();
        all.join(", ")
    };
    let mut text = format!(
        "version = 4\nname = \"Memory\"\noutputs = [{}]\ninputs = [{}]\n\
         default_send_decided = true\nlast_id = {}\nsends_on_card = true\n\n\
         [card]\nkind = \"null\"\noutputs = 16\ninputs = 16\n",
        names("Out"),
        names("In"),
        STREAMS + SENDS
    );
    for n in 0..STREAMS {
        let sdp = format!(
            "v=0\r\no=- {} 1 IN IP4 127.0.0.1\r\ns=In {n}\r\nc=IN IP4 239.70.0.{}/32\r\nt=0 0\r\n\
             m=audio 5104 RTP/AVP 97\r\na=rtpmap:97 L24/48000/2\r\na=ptime:1\r\n\
             a=ts-refclk:localmac=02-00-00-00-00-01\r\na=mediaclk:direct=0\r\n",
            1000 + u32::from(n),
            n + 1
        );
        let id = n + 1;
        let _ = write!(
            text,
            "\n[[subscription]]\nid = {id}\nlabel = \"\"\nname = \"In {n}\"\nenabled = true\n\
             last_ptp = false\nredundant_set = 0\nmap = [{{ output = {}, channel = 1 }}, \
             {{ output = {}, channel = 2 }}]\npath = [{{ endpoint = {id}, sdp = {sdp:?} }}]\n",
            2 * n + 1,
            2 * n + 2
        );
    }
    for n in 0..SENDS {
        let id = STREAMS + n + 1;
        let _ = write!(
            text,
            "\n[[send]]\nid = {id}\nuid = \"{id:032x}\"\nsession_id = {}\nname = \"Send {n}\"\n\
             enabled = true\nsources = [1, 2]\ngroup = \"239.69.9.{}\"\nport = 5004\n\
             [send.format]\nencoding = \"L24\"\nsample_rate = 48000\nframes_per_packet = 48\n",
            7000 + u32::from(n),
            n + 1
        );
    }
    text
}

/// A free port of loopback in the range the engine takes (AES70-3-2024 8.4.3.1.1).
fn free_port() -> u16 {
    let start = 49_152 + (std::process::id() % 16_000) as u16;
    let mut all = (start..=65_535).chain(49_152..start);
    let free = all.find(|p| std::net::TcpListener::bind((LO, *p)).is_ok());
    free.expect("a free port")
}

/// A copy of `program` beside it that is on the disk only. The kernel charges a file's pages to
/// the group that reads them first: of a program that was built or run just before, the
/// engine's group would hold nothing, and could be short of nothing.
fn unread_copy(program: &Path, tag: &str) -> PathBuf {
    use std::os::fd::AsRawFd;
    let copy = program.with_file_name(format!("anyway-route-{}-{tag}", std::process::id()));
    std::fs::copy(program, &copy).unwrap();
    let file = std::fs::File::options().write(true).open(&copy).unwrap();
    file.sync_all().unwrap();
    // SAFETY: an open file, and numbers.
    let r = unsafe { libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    assert_eq!(r, 0, "its pages are let go of");
    copy
}

/// Starts the engine: in the control group `group` with all its streams, or with none, on this
/// machine's own loopback. `may_lock`: with this test's own rights; else under a limit of 1 MB,
/// and without the right to pass it.
fn start(tag: &str, group: Option<&Path>, may_lock: bool) -> Engine {
    start_with(tag, group, may_lock, group.is_some(), &[], |_| ())
}

/// Starts the engine with all its streams, in no control group.
pub fn start_playing(tag: &str) -> Engine {
    start_with(tag, None, true, true, &[], |_| ())
}

/// The same with these arguments more, in a folder that `prepare` has filled before.
pub fn start_playing_with(tag: &str, args: &[&str], prepare: impl FnOnce(&Path)) -> Engine {
    start_with(tag, None, true, true, args, prepare)
}

fn start_with(
    tag: &str,
    group: Option<&Path>,
    may_lock: bool,
    streams: bool,
    args: &[&str],
    prepare: impl FnOnce(&Path),
) -> Engine {
    let dir = std::env::temp_dir().join(format!("anyway-route-lock-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("patch.toml");
    if streams {
        std::fs::write(&file, patch()).unwrap();
    }
    prepare(&dir);
    // Through a pipe: a file as its output does not get the history.
    let mut log = std::fs::File::create(dir.join("log")).unwrap();
    let (mut said, out) = std::io::pipe().unwrap();
    std::thread::spawn(move || std::io::copy(&mut said, &mut log));
    // Another program than cargo's, on another machine.
    let program = std::env::var("ANYWAY_ROUTE_BIN")
        .unwrap_or_else(|_| env!("CARGO_BIN_EXE_anyway-route").to_string());
    let copy = group.map(|_| unread_copy(Path::new(&program), tag));
    let mut c = Command::new(copy.as_deref().unwrap_or(Path::new(&program)));
    c.args(["run", "--interface", "127.0.0.1", "--card", "null"])
        .args(["--ptp", "never", "--send-own-clock", "--send-on-wifi"])
        .args(["--no-announce", "--discovery", "sap", "--no-web"])
        .args(["--port", &free_port().to_string()])
        .args(["--patch", file.to_str().unwrap()])
        .args(args)
        .stdout(Stdio::from(out.try_clone().unwrap()))
        .stderr(Stdio::from(out));
    let procs = group.map(|g| g.join("cgroup.procs"));
    let procs = procs.map(|p| std::fs::File::options().write(true).open(p).unwrap());
    // SAFETY: between fork and exec only system calls are made, on what is ready before.
    unsafe {
        c.pre_exec(move || {
            if let Some(mut p) = procs.as_ref() {
                p.write_all(b"0")?;
            }
            if !may_lock {
                give_up_locking()?;
            }
            Ok(())
        });
    }
    Engine {
        child: c.spawn().unwrap(),
        dir,
        copy,
    }
}

/// A limit of 1 MB for this process, and no right to pass it (root has that right).
fn give_up_locking() -> std::io::Result<()> {
    const PR_CAPBSET_DROP: libc::c_int = 24;
    const CAP_IPC_LOCK: libc::c_ulong = 14;
    let limit = libc::rlimit {
        rlim_cur: 1 << 20,
        rlim_max: 1 << 20,
    };
    // SAFETY: setrlimit reads the one structure; prctl takes numbers. Dropping it from the
    // bounding set is for root, whose exec would give it back; another is refused, and has none.
    unsafe {
        if libc::setrlimit(libc::RLIMIT_MEMLOCK, &limit) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        libc::prctl(PR_CAPBSET_DROP, CAP_IPC_LOCK, 0, 0, 0);
    }
    Ok(())
}

impl Engine {
    pub fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("log")).unwrap_or_default()
    }

    /// A line of its `/proc/.../status` in MB.
    fn mb(&self, key: &str) -> f64 {
        let file = format!("/proc/{}/status", self.child.id());
        let status = std::fs::read_to_string(file).unwrap_or_default();
        let line = status.lines().find_map(|l| l.strip_prefix(key));
        let kb = line.and_then(|l| l.split_whitespace().next()?.parse::<f64>().ok());
        kb.unwrap_or_else(|| panic!("no {key} in the status; the engine said:\n{}", self.log()))
            / 1024.0
    }
}

/// Sends the streams the engine receives, a packet of 1 ms each millisecond, until dropped.
pub struct Sender {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Sender {
    pub fn start() -> Sender {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let thread = std::thread::spawn(move || {
            let socket = net::open_sender(LO, 0, 0).unwrap();
            let mut packet = vec![0x10u8; 12 + 48 * 6];
            packet[..2].copy_from_slice(&[0x80, 97]);
            let began = Instant::now();
            let mut sent = 0u32;
            while !s.load(Ordering::Relaxed) {
                while u128::from(sent) < began.elapsed().as_millis() {
                    packet[2..4].copy_from_slice(&(sent as u16).to_be_bytes());
                    packet[4..8].copy_from_slice(&sent.wrapping_mul(48).to_be_bytes());
                    for n in 0..STREAMS {
                        packet[8..12].copy_from_slice(&(u32::from(n) + 7).to_be_bytes());
                        let to = (Ipv4Addr::new(239, 70, 0, n + 1), 5104);
                        let _ = socket.send_to(&packet, to);
                    }
                    sent += 1;
                }
                std::thread::sleep(Duration::from_micros(500));
            }
        });
        Sender {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Listens to every send of the engine for `time`: the longest each was silent, in seconds.
fn longest_silences(time: Duration) -> Vec<f64> {
    let listen = |n: u8| {
        let socket = std::net::UdpSocket::bind((Ipv4Addr::new(239, 69, 9, n + 1), 5004)).unwrap();
        let group = Ipv4Addr::new(239, 69, 9, n + 1);
        socket.join_multicast_v4(&group, &LO).unwrap();
        let slice = Duration::from_millis(200);
        socket.set_read_timeout(Some(slice)).unwrap();
        std::thread::spawn(move || {
            let (began, mut last, mut longest) = (Instant::now(), Instant::now(), 0.0f64);
            let mut packet = [0u8; 2_000];
            while began.elapsed() < time {
                let got = socket.recv(&mut packet).is_ok();
                longest = longest.max(last.elapsed().as_secs_f64());
                if got {
                    last = Instant::now();
                }
            }
            longest
        })
    };
    let all: Vec<_> = (0..SENDS).map(listen).collect();
    all.into_iter().map(|t| t.join().unwrap()).collect()
}

/// Waits until the engine sends on all its groups.
pub fn until_it_sends(e: &Engine) {
    let began = Instant::now();
    while longest_silences(Duration::from_secs(1))
        .iter()
        .any(|s| *s > 0.5)
    {
        let said = e.log();
        assert!(
            began.elapsed() < Duration::from_secs(30),
            "it does not send:\n{said}"
        );
    }
}

#[test]
fn under_a_limit_it_says_once_that_its_memory_is_not_locked_and_runs() {
    let e = start("limit", None, false);
    let began = Instant::now();
    while !e.log().contains(NOT_LOCKED) {
        assert!(began.elapsed() < Duration::from_secs(20), "{}", e.log());
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_secs(1));
    let log = e.log();
    assert_eq!(log.matches(NOT_LOCKED).count(), 1, "{log}");
    assert_eq!(e.mb("VmLck:"), 0.0);
}

/// The control group the script made for the engine.
fn group() -> PathBuf {
    PathBuf::from(std::env::var("ANYWAY_ROUTE_CGROUP").expect("run scripts/test-memory-lock.sh"))
}

fn set(file: &str, value: &str) -> std::io::Result<()> {
    std::fs::write(group().join(file), value)
}

/// Whether this test may lock without a limit; said when not (the script asked for what can be
/// shown without it).
fn may_lock_here() -> bool {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let caps = status.lines().find_map(|l| l.strip_prefix("CapEff:"));
    let caps = u64::from_str_radix(caps.unwrap().trim(), 16).unwrap();
    let limits = std::fs::read_to_string("/proc/self/limits").unwrap();
    let limit = limits.lines().find(|l| l.starts_with("Max locked memory"));
    // The hard one, which the engine raises its own to. In a user namespace of the script's
    // making root is not the system's root, whose rights alone pass the limit (as the engine
    // sees it).
    let unlimited = limit.unwrap().split_whitespace().nth(4) == Some("unlimited");
    let real_root = std::fs::read_link("/proc/self/ns/user")
        .is_ok_and(|n| n.as_os_str() == "user:[4026531837]");
    let may = unlimited || (real_root && caps >> 14 & 1 == 1);
    if !may {
        println!("NOT RUN with the lock: this user may not lock without a limit");
    }
    may
}

/// The kernel is asked for all of the engine's memory: what is locked it cannot take, and
/// everything the engine uses is locked. Without the lock it takes the program's own code.
#[test]
#[ignore]
fn the_kernel_cannot_take_back_what_the_engine_uses() {
    let _sender = Sender::start();
    let taken = |may_lock: bool| {
        let e = start(
            if may_lock { "locked" } else { "unlocked" },
            Some(&group()),
            may_lock,
        );
        until_it_sends(&e);
        assert_eq!(e.log().contains(NOT_LOCKED), !may_lock, "{}", e.log());
        let (before, all) = (e.mb("RssFile:"), e.mb("VmRSS:"));
        // Less than asked for is there to take, which it answers as an error.
        let _ = set("memory.reclaim", "512M");
        let after = e.mb("RssFile:");
        println!(
            "may lock: {may_lock}; in use {all:.1} MB, of it files {before:.1}, then {after:.1}"
        );
        before - after
    };
    let unlocked = taken(false);
    assert!(
        unlocked > 2.0,
        "the kernel takes nothing back here, so this shows nothing: {unlocked:.1} MB"
    );
    if !may_lock_here() {
        return;
    }
    let locked = taken(true);
    assert!(locked < 0.2, "{locked:.1} MB of what it uses was taken");
}

/// The case found on 2026-12-23: held (`memory.high`, systemd's `MemoryHigh=`) a little under
/// what it uses, an engine that is not locked waits for its own code from the disk while packets
/// pile up in its sockets, against the same limit, and sends nothing any more. Slow, and on a
/// fast disk the unlocked one may get by: what it did is printed, and only the locked one judged.
#[test]
#[ignore]
fn held_a_little_short_of_memory_it_still_sends() {
    let _sender = Sender::start();
    let time = std::env::var("ANYWAY_ROUTE_SECONDS").ok();
    let time = Duration::from_secs(time.and_then(|t| t.parse().ok()).unwrap_or(40));
    let silence = |may_lock: bool| {
        let e = start(
            if may_lock { "held-locked" } else { "held" },
            Some(&group()),
            may_lock,
        );
        until_it_sends(&e);
        let _ = set("memory.reclaim", "4M");
        let used = e.mb("VmRSS:");
        set(
            "memory.high",
            &format!("{}", ((used - 2.0) * 1_048_576.0) as u64),
        )
        .unwrap();
        let longest = longest_silences(time);
        let _ = set("memory.high", "max");
        println!("may lock: {may_lock}; uses {used:.1} MB, held at 2 less; longest silence of each send: {longest:.2?} s");
        longest.into_iter().fold(0.0, f64::max)
    };
    let without = silence(false);
    if without < 2.0 {
        println!("NOT SHOWN: here the engine gets by without the lock too");
    }
    if !may_lock_here() {
        return;
    }
    let with = silence(true);
    assert!(with < 2.0, "locked, it was silent for {with:.1} s");
}
