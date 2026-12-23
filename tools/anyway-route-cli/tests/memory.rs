// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the program takes with everything it holds at its limit, under each profile: every
//! stream played with its audio's memory all taken, every send sent, more streams and devices
//! announced than are held, the longest descriptions, and more controllers than are let in,
//! which ask and never read. Measured on the process as the system counts it (Linux), beside
//! what the engine's own tables say, and held to a budget.
//!
//! Ignored by `cargo test`: it floods the network it runs in, so it runs only in a network
//! namespace of its own, by `scripts/test-memory.sh`, in release.

#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyway_control_device::model::MethodId;
use anyway_control_device::ocp1::{encode_pdu, Command as Ask, Pdu};
use anyway_dns::wire::{Message, Name, Record, RecordData};
use anyway_stream::net;
use anyway_stream::proto::sap;

const LO: Ipv4Addr = Ipv4Addr::LOCALHOST;
const MB: f64 = 1_048_576.0;
const RATE: u32 = 48_000;

/// A profile's numbers here, and its budgets in MB.
struct Case {
    name: &'static str,
    streams: u16,
    sends: u16,
    /// What the received audio of the `streams` stereo streams takes, in MB. At 48 kHz, the rate
    /// the engine receives, on the 64 outputs a virtual card has at most, that is a quarter of
    /// the ordinary profile's (the rest is for a card with more outputs): what is not taken is
    /// added to what is measured.
    audio_mb: f64,
    announced: u32,
    devices: u32,
    sessions: usize,
    /// The process at its peak, as the system counts it (VmHWM): its own data, the parts of the
    /// program and of the system's libraries it uses.
    peak_mb: f64,
    /// Its own data alone (anonymous memory: heaps and stacks).
    data_mb: f64,
}

const SMALL: Case = Case {
    name: "small",
    streams: 8,
    sends: 4,
    audio_mb: 8.0,
    announced: 256,
    devices: 128,
    sessions: 6,
    peak_mb: 32.0,
    data_mb: 24.0,
};

const ORDINARY: Case = Case {
    name: "ordinary",
    streams: 32,
    sends: 16,
    audio_mb: 32.0,
    announced: 1024,
    devices: 1024,
    sessions: 16,
    peak_mb: 256.0,
    data_mb: 240.0,
};

fn group(n: u16) -> Ipv4Addr {
    Ipv4Addr::new(239, 70, (n >> 8) as u8, n as u8 + 1)
}

/// The description of stream `n`, padded to at least `long` bytes.
fn sdp(n: u16, long: usize) -> String {
    let mut text = format!(
        "v=0\r\no=- {} 1 IN IP4 127.0.0.1\r\ns=Flood {n}\r\nc=IN IP4 {}/32\r\nt=0 0\r\n",
        1000 + u32::from(n),
        group(n)
    );
    if text.len() < long {
        let _ = write!(text, "i={}\r\n", "x".repeat(long - text.len()));
    }
    let _ = write!(
        text,
        "m=audio 5104 RTP/AVP 97\r\na=rtpmap:97 L24/{RATE}/2\r\na=ptime:1\r\n\
         a=ts-refclk:localmac=02-00-00-00-00-01\r\na=mediaclk:direct=0\r\n"
    );
    text
}

/// A patch with every stream and send of the profile.
fn patch(case: &Case) -> String {
    let names = |kind: &str| -> String {
        let all: Vec<String> = (1..=64).map(|n| format!("\"{kind} {n}\"")).collect();
        all.join(", ")
    };
    let mut text = format!(
        "version = 4\nname = \"Memory\"\noutputs = [{}]\ninputs = [{}]\n\
         default_send_decided = true\nlast_id = {}\nsends_on_card = true\n\n\
         [card]\nkind = \"null\"\noutputs = 64\ninputs = 64\n",
        names("Out"),
        names("In"),
        case.streams + case.sends
    );
    for n in 0..case.streams {
        let id = n + 1;
        let _ = write!(
            text,
            "\n[[subscription]]\nid = {id}\nlabel = \"\"\nname = \"Flood {n}\"\nenabled = true\n\
             last_ptp = false\nredundant_set = 0\nmap = [{{ output = {}, channel = 1 }}, \
             {{ output = {}, channel = 2 }}]\npath = [{{ endpoint = {id}, sdp = {:?} }}]\n",
            2 * n + 1,
            2 * n + 2,
            sdp(n, 0)
        );
    }
    for n in 0..case.sends {
        let id = case.streams + n + 1;
        let _ = write!(
            text,
            "\n[[send]]\nid = {id}\nuid = \"{id:032x}\"\nsession_id = {}\nname = \"Send {n}\"\n\
             enabled = true\nsources = [1, 2, 3, 4, 5, 6, 7, 8]\ngroup = \"239.69.9.{}\"\n\
             port = 5004\n",
            7000 + n,
            n + 1
        );
        text.push_str(
            "[send.format]\nencoding = \"L24\"\nsample_rate = 48000\nframes_per_packet = 48\n",
        );
    }
    text
}

fn name(text: &str) -> Name {
    Name(text.split('.').map(str::to_string).collect())
}

fn record(name: Name, ttl: u32, data: RecordData) -> Record {
    Record {
        name,
        ttl,
        cache_flush: false,
        data,
    }
}

/// Device `n` tells of itself by multicast DNS, as an AES70 device, a Dante one and a RAVENNA
/// sender at once: a packet for each service. With a name nearly as long as one may be, and
/// 1 KB of text for each, near the most that is read (1,300 bytes): what takes the most.
fn device(n: u32) -> Vec<Vec<u8>> {
    let host = name(&format!("flood-{n}.local"));
    let packet = |records| {
        let message = Message {
            response: true,
            records,
            ..Message::default()
        };
        message.write().expect("it fits a packet")
    };
    let services = [
        ("_oca._tcp", 65_000, "txtvers=1", "protovers=1"),
        ("_ocaws._tcp", 8_080, "txtvers=1", "path=/"),
        ("_netaudio-arc._udp", 4_440, "mf=Example", "model=Flood"),
        ("_ravenna_session._sub._rtsp._tcp", 1, "a=1", "b=2"),
    ];
    let mut packets: Vec<Vec<u8>> = services
        .into_iter()
        .map(|(service, port, one, two)| {
            let of = service.trim_start_matches("_ravenna_session._sub.");
            let mut instance = name(&format!("{of}.local"));
            instance.0.insert(0, format!("Flood device {n:-<44}"));
            let mut txt = vec![one.to_string(), two.to_string()];
            txt.extend((0..4).map(|i| format!("x{i}={}", "t".repeat(240))));
            packet(vec![
                record(
                    name(&format!("{service}.local")),
                    4_500,
                    RecordData::Ptr(instance.clone()),
                ),
                record(
                    instance.clone(),
                    120,
                    RecordData::Srv {
                        priority: 0,
                        weight: 0,
                        port,
                        target: host.clone(),
                    },
                ),
                record(instance, 4_500, RecordData::Txt(txt)),
            ])
        })
        .collect();
    let at = Ipv4Addr::new(127, 1 + (n >> 8) as u8, 1, n as u8);
    packets.push(packet(vec![record(host.clone(), 120, RecordData::A(at))]));
    packets
}

/// The process, ended whatever happens.
struct Engine(Child);

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What waits in the sockets of `pid`, in MB, as ss(8) says; 0 where it does not.
fn in_sockets(pid: u32) -> f64 {
    let out = Command::new("ss")
        .args(["-H", "-t", "-u", "-a", "-n", "-m", "-p", "-O"])
        .output();
    let text = out
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let its_own = format!("pid={pid},");
    let mut bytes = 0.0;
    for l in text.lines().filter(|l| l.contains(&its_own)) {
        let memory = l.split("skmem:(").nth(1).and_then(|m| m.split(')').next());
        // Received and not read, queued to be sent, and set aside for either.
        for field in memory.unwrap_or_default().split(',') {
            let number = field
                .strip_prefix(['r', 'w', 'f'])
                .and_then(|n| n.parse::<f64>().ok());
            bytes += number.unwrap_or(0.0);
        }
    }
    bytes / MB
}

/// What the system says of the process, in MB.
#[derive(Debug, Clone, Copy, Default)]
struct Memory {
    peak: f64,
    resident: f64,
    /// Heaps and stacks: nothing else can use these.
    data: f64,
    /// Parts of the program's own file, which the system reads again when it needs the room.
    program: f64,
    /// Parts of the system's libraries, which other programs share.
    libraries: f64,
    /// What the kernel keeps for it, which is not the process's: page tables, a stack of 16 KB for
    /// each thread, and what waits in its sockets.
    tables: f64,
    stacks: f64,
    sockets: f64,
    threads: f64,
}

impl Memory {
    fn of(pid: u32) -> Memory {
        let read = |file: &str| std::fs::read_to_string(format!("/proc/{pid}/{file}")).unwrap();
        let status = read("status");
        let line = |key: &str| -> f64 {
            let found = status.lines().find(|l| l.starts_with(key)).unwrap();
            found.split_whitespace().nth(1).unwrap().parse().unwrap()
        };
        let mut m = Memory {
            peak: line("VmHWM:") / 1024.0,
            resident: line("VmRSS:") / 1024.0,
            tables: line("VmPTE:") / 1024.0,
            threads: line("Threads:"),
            stacks: line("Threads:") * 16.0 / 1024.0,
            sockets: in_sockets(pid),
            ..Memory::default()
        };
        let mut file = String::new();
        let mut resident = 0.0;
        for l in read("smaps").lines() {
            let mut words = l.split_whitespace();
            let first = words.next().unwrap_or_default();
            if first.contains('-') && !first.ends_with(':') {
                file = words.nth(4).unwrap_or_default().to_string();
            } else if let Some(kb) = words.next().and_then(|w| w.parse::<f64>().ok()) {
                match first {
                    "Rss:" => resident = kb / 1024.0,
                    "Anonymous:" => {
                        m.data += kb / 1024.0;
                        let of_file = resident - kb / 1024.0;
                        if file.ends_with("anyway-route") {
                            m.program += of_file;
                        } else {
                            m.libraries += of_file;
                        }
                    }
                    _ => {}
                }
            }
        }
        m
    }
}

/// The numbers of /metrics that have no label, or their sum over the labels.
fn metrics(port: u16) -> BTreeMap<String, f64> {
    let mut s = TcpStream::connect((LO, port)).unwrap();
    s.write_all(b"GET /metrics HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut text = String::new();
    let _ = s.read_to_string(&mut text);
    let mut all = BTreeMap::new();
    for l in text.lines().filter(|l| l.starts_with("anyway_route_")) {
        let (key, value) = l.rsplit_once(' ').unwrap();
        let key = match key.split_once('{') {
            Some((k, labels)) if k.ends_with("_state") => {
                let state = labels.split("state=\"").nth(1).unwrap_or_default();
                format!("{k}/{}", state.split('"').next().unwrap())
            }
            Some((k, _)) => k.to_string(),
            None => key.to_string(),
        };
        *all.entry(key).or_insert(0.0) += value.parse::<f64>().unwrap_or(0.0);
    }
    all
}

/// Sends every stream, a packet of 1 ms each millisecond, until told to stop.
fn send_streams(case: &Case, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    let (streams, frames) = (case.streams, RATE / 1000);
    std::thread::spawn(move || {
        let socket = net::open_sender(LO, 0, 0).unwrap();
        let mut packet = vec![0x10u8; 12 + frames as usize * 6];
        packet[..2].copy_from_slice(&[0x80, 97]);
        let began = Instant::now();
        let mut sent = 0u32;
        while !stop.load(Ordering::Relaxed) {
            while u128::from(sent) < began.elapsed().as_millis() {
                packet[2..4].copy_from_slice(&(sent as u16).to_be_bytes());
                packet[4..8].copy_from_slice(&(sent.wrapping_mul(frames)).to_be_bytes());
                for n in 0..streams {
                    packet[8..12].copy_from_slice(&(u32::from(n) + 7).to_be_bytes());
                    let _ = socket.send_to(&packet, (group(n), 5104));
                }
                sent += 1;
            }
            std::thread::sleep(Duration::from_micros(500));
        }
    })
}

/// Controllers that ask for the longest answers and never read one, more of them than are let
/// in; one whose session the engine ended comes again.
fn ask_and_never_read(port: u16, sessions: usize, stop: &AtomicBool, until: Instant) -> usize {
    // AnywayDevice GetHistory, everything; AnywayEngine GetStreamsSeen is asked in pages.
    let method = MethodId { level: 3, index: 8 };
    let mut pdu = Vec::new();
    for handle in 1..=8 {
        let mut params = Vec::new();
        let ask = Ask::with_params(handle, 4097, method, &(u16::MAX,), &mut params).unwrap();
        encode_pdu(
            &Pdu::Commands {
                response_required: true,
                messages: vec![ask],
            },
            &mut pdu,
        )
        .unwrap();
    }
    let mut open: Vec<TcpStream> = Vec::new();
    let mut ended = 0;
    while Instant::now() < until && !stop.load(Ordering::Relaxed) {
        while open.len() < sessions + 2 {
            let Ok(s) = TcpStream::connect((LO, port)) else {
                break;
            };
            s.set_nonblocking(true).unwrap();
            open.push(s);
        }
        open.retain_mut(|s| match s.write(&pdu) {
            Ok(_) => true,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => true,
            Err(_) => {
                ended += 1;
                false
            }
        });
        std::thread::sleep(Duration::from_millis(5));
    }
    ended
}

fn check(case: &Case) {
    let dir = std::env::temp_dir().join(format!(
        "anyway-route-memory-{}-{}",
        std::process::id(),
        case.name
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("patch.toml");
    std::fs::write(&file, patch(case)).unwrap();
    let log = std::fs::File::create(dir.join("log")).unwrap();
    let (port, web, asked, nmos) = (49_300, 49_301, 49_302, 49_303);
    let engine = Engine(
        // Beside this test on another machine, where cargo did not put it.
        Command::new(
            std::env::var("ANYWAY_ROUTE_BIN")
                .unwrap_or_else(|_| env!("CARGO_BIN_EXE_anyway-route").to_string()),
        )
        .args(["run", "--interface", "127.0.0.1", "--card", "null"])
        .args(["--ptp", "never", "--send-own-clock", "--send-on-wifi"])
        .args(["--profile", case.name, "--patch", file.to_str().unwrap()])
        .args(["--port", &port.to_string(), "--web", &web.to_string()])
        .args(["--metrics", &asked.to_string(), "--nmos", &nmos.to_string()])
        .stdout(Stdio::from(log.try_clone().unwrap()))
        .stderr(Stdio::from(log))
        .spawn()
        .unwrap(),
    );
    let pid = engine.0.id();
    let said = || std::fs::read_to_string(dir.join("log")).unwrap_or_default();
    let up = Instant::now();
    while TcpStream::connect((LO, asked)).is_err() {
        assert!(up.elapsed() < Duration::from_secs(20), "{}", said());
        std::thread::sleep(Duration::from_millis(100));
    }
    let stop = Arc::new(AtomicBool::new(false));
    let sender = send_streams(case, stop.clone());
    std::thread::sleep(Duration::from_secs(8));
    let playing = Memory::of(pid);

    // Half as many again as are held, of each. The engine keeps up at this pace.
    let announcer = net::open_sender(LO, 0, 0).unwrap();
    // Answers are taken only from the port multicast DNS has (RFC 6762 6).
    let dns = net::open_receiver(Ipv4Addr::new(224, 0, 0, 251), 5353, LO, false).unwrap();
    dns.set_multicast_ttl_v4(255).unwrap();
    for _ in 0..3 {
        for n in 0..case.announced * 3 / 2 {
            // Descriptions as long as the engine holds of so many.
            let text = sdp(
                n as u16,
                if n < u32::from(case.streams) {
                    0
                } else {
                    3_500
                },
            );
            let packet = sap::write(false, sap::id_hash(&text), LO, &text);
            announcer
                .send_to(&packet, ("239.255.255.255", 9875))
                .unwrap();
            if n < case.devices * 3 / 2 {
                for packet in device(n) {
                    dns.send_to(&packet, ("224.0.0.251", 5353)).unwrap();
                }
            }
            if n % 4 == 3 {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    let known = Memory::of(pid);
    let until = Instant::now() + Duration::from_secs(20);
    let (ended, most_waiting) = std::thread::scope(|s| {
        let asking = s.spawn(|| ask_and_never_read(port, case.sessions, &stop, until));
        let mut most = 0.0f64;
        while !asking.is_finished() {
            most = most.max(in_sockets(pid));
            std::thread::sleep(Duration::from_millis(500));
        }
        (asking.join().unwrap(), most)
    });
    let full = Memory {
        sockets: most_waiting,
        ..Memory::of(pid)
    };
    let told = metrics(asked);
    stop.store(true, Ordering::Relaxed);
    sender.join().unwrap();

    let told = |key: &str| {
        told.get(&format!("anyway_route_{key}"))
            .copied()
            .unwrap_or(-1.0)
    };
    println!("MEMORY {}: MB", case.name);
    println!(
        "  {:28} {:>6} {:>9} {:>6} {:>8} {:>10} {:>12} {:>8}",
        "", "peak", "resident", "data", "program", "libraries", "page tables", "threads"
    );
    for (what, m) in [
        ("playing and sending all", playing),
        ("and all that is announced", known),
        ("and controllers not reading", full),
    ] {
        println!(
            "  {what:28} {:6.1} {:9.1} {:6.1} {:8.1} {:10.1} {:12.2} {:8}",
            m.peak, m.resident, m.data, m.program, m.libraries, m.tables, m.threads
        );
    }
    println!(
        "  its tables: received audio {:.1} of {:.0} MB, {} of {} streams announced, {} of {} devices; {} receiving, {} sending; {ended} controllers ended",
        told("received_audio_bytes") / MB,
        told("received_audio_limit_bytes") / MB,
        told("announced_streams"),
        told("announced_streams_limit"),
        told("devices_found"),
        told("devices_found_limit"),
        told("subscription_state/receiving"),
        told("send_sending"),
    );
    println!("  whose it is, in MB, with everything full:");
    let kernel = full.tables + full.stacks + full.sockets;
    for (what, mb) in [
        ("ours: data (heaps, stacks)", full.data),
        ("  of it received audio", told("received_audio_bytes") / MB),
        ("ours: the program's file", full.program),
        ("the system's libraries", full.libraries),
        ("the kernel, for it", kernel),
        ("  of it waiting in sockets", full.sockets),
        (
            "all together",
            full.data + full.program + full.libraries + kernel,
        ),
    ] {
        println!("    {what:28} {mb:6.1}");
    }
    // Every table is full, or the figure says nothing.
    assert_eq!(
        told("subscription_state/receiving"),
        f64::from(case.streams),
        "{}",
        said()
    );
    assert_eq!(told("send_sending"), f64::from(case.sends));
    assert_eq!(told("received_audio_bytes"), case.audio_mb * MB);
    assert_eq!(told("announced_streams"), f64::from(case.announced));
    assert_eq!(told("devices_found"), f64::from(case.devices));
    assert!(ended > 0, "no controller was ended for not reading");
    let _ = std::fs::remove_dir_all(&dir);
    let rest = told("received_audio_limit_bytes") / MB - case.audio_mb;
    let (peak, data) = (full.peak + rest, full.data + rest);
    println!(
        "  with all of its received audio: peak {peak:.1} of {:.0} MB, data {data:.1} of {:.0} MB",
        case.peak_mb, case.data_mb
    );
    assert!(peak <= case.peak_mb, "{full:?}");
    assert!(data <= case.data_mb, "{full:?}");
}

#[test]
#[ignore = "floods the network it runs in: run by scripts/test-memory.sh, in a namespace"]
fn with_everything_full_the_program_keeps_to_its_budget() {
    assert_eq!(
        std::env::var("ANYWAY_ROUTE_MEMORY").as_deref(),
        Ok("1"),
        "run scripts/test-memory.sh"
    );
    let machine = Command::new("uname").arg("-srm").output();
    let machine = machine.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    println!("\nmachine: {}", machine.unwrap_or_default().trim());
    let only = std::env::var("ANYWAY_ROUTE_MEMORY_PROFILE").ok();
    for case in [SMALL, ORDINARY] {
        if only.as_deref().is_none_or(|o| o == case.name) {
            check(&case);
        }
    }
}
