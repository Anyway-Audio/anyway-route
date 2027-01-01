// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a test of the Dante output blocks needs beside the engine, each a command of its own, so
//! that each can run on another computer, or in another network namespace
//! (scripts/test-dante-lines.py):
//!
//! - `clock`: a PTP grandmaster.
//! - `source`: streams timed by PTP whose every sample says which stream, channel and moment it is of.
//! - `document`: the lines' file and the device ID for one computer or several, and the plan that the
//!   receiver goes by.
//! - `receive`: a receiver as strict as a Dante device in AES67 mode is taken to be. It is subscribed to
//!   fixed groups, takes one SSRC, plays each frame 2 ms after its timestamp and has nothing to put in
//!   the place of one that is not there by then. It checks every packet by the rules of the lines
//!   (docs/dante-lines-file.md) and every sample against what the source sent.
//! - `networks`: orders an engine to join two networks, and reads what it knows of them
//!   (scripts/test-join-networks.py).
//!
//! Never on a network whose clocks matter: `clock` serves PTP.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::net::{Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::exit;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyway_control_client::generated::calls;
use anyway_control_client::model::{
    OcaActionObjectSearchResultFlags, OcaClassID, OcaLongBlob, OcaStringComparisonType,
};
use anyway_control_client::ocp1::Params;
use anyway_control_client::{Call, Caller, Limits};
use anyway_control_device::model::MethodId;
use anyway_control_face::numbers::{engine as en, objects};
use anyway_control_net::controller::{connect_stream, Client};
use anyway_route_core::dante::document::{
    Avoid, Computer, Document, Id, Most, Rank, Source, DANTE_AES67_LATENCY_MS,
};
use anyway_route_core::dante::store::DanteStore;
use anyway_route_core::store::Mode;
use anyway_stream::clock::{ClockModel, MediaClock};
use anyway_stream::net::{self, local_now_ns};
use anyway_stream::ptp_service::{PtpConfig, PtpService};
use anyway_stream::realtime::promote_current_thread;
use anyway_stream::send_session::{PacketSource, SendConfig, SendSession};

const FRAMES: i64 = 48;
const RATE: u32 = 48_000;

type Failed = Box<dyn std::error::Error>;

/// The options of a command: `--name value`, some more than once.
struct Options(Vec<(String, String)>);

impl Options {
    fn read(args: impl Iterator<Item = String>) -> Result<Options, Failed> {
        let mut out = Vec::new();
        let mut args = args.peekable();
        while let Some(name) = args.next() {
            let name = name.strip_prefix("--").ok_or("options begin with --")?;
            let value = args.next().ok_or(format!("--{name} needs a value"))?;
            out.push((name.to_string(), value));
        }
        Ok(Options(out))
    }
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        let its = self.0.iter().filter(move |(n, _)| n == name);
        its.map(|(_, v)| v.as_str())
    }
    fn get<T: std::str::FromStr>(&self, name: &str, or: Option<T>) -> Result<T, Failed> {
        match self.all(name).last() {
            Some(v) => v
                .parse()
                .map_err(|_| format!("--{name} {v} does not read").into()),
            None => or.ok_or_else(|| format!("--{name} is needed").into()),
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_default();
    let done = Options::read(args).and_then(|o| match command.as_str() {
        "clock" => clock(&o),
        "source" => source(&o),
        "document" => document(&o),
        "receive" => receive(&o),
        "press" => press(&o),
        "networks" => networks(&o),
        _ => Err(
            "lines-lab clock | source | document | receive | press | networks, each with --options"
                .into(),
        ),
    });
    if let Err(e) = done {
        eprintln!("lines-lab {command}: {e}");
        exit(2);
    }
}

/// What stream `stream` (from 1) has on channel `channel` (from 1) at the frame of RTP timestamp `at`:
/// 24-bit values, never zero, that no other stream, channel or moment nearby has.
fn sample(stream: u32, channel: u16, at: u32) -> i32 {
    let mut x = (u64::from(stream) << 48) ^ (u64::from(channel) << 32) ^ u64::from(at);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) % 8_388_606) as i32 + 1
}

fn stream_name(n: u32) -> String {
    format!("Lab Box {n:02} : 1")
}

/// Where a source sends: no address that a line may be given (239.69).
fn source_group(interface: Ipv4Addr, stream: u32) -> Ipv4Addr {
    Ipv4Addr::new(239, 70, interface.octets()[3], stream as u8)
}

/// Waits until a clock has a time.
fn locked(service: &PtpService) -> ClockModel {
    loop {
        if let Some(model) = service.clock() {
            return model;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn clock(o: &Options) -> Result<(), Failed> {
    let interface: Ipv4Addr = o.get("interface", None)?;
    let priority: u8 = o.get("priority", Some(100))?;
    let config = PtpConfig::prefer(o.get("domain", None)?, priority);
    let service = PtpService::start_with(interface, config)?;
    println!("clock at {interface}");
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let _ = service.status();
    }
}

struct Pattern {
    stream: u32,
    channels: usize,
}

impl PacketSource for Pattern {
    fn fill(&mut self, frame: i64, _: &ClockModel, media: &MediaClock, out: &mut [f32]) -> i64 {
        for (n, frame_) in out.chunks_mut(self.channels).enumerate() {
            let at = media.timestamp(frame + n as i64);
            for (c, s) in (1u16..).zip(frame_) {
                *s = sample(self.stream, c, at) as f32 / 8_388_608.0;
            }
        }
        frame
    }
}

/// `--streams` of them from `--first`, each on a thread of its own, until it is ended.
fn source(o: &Options) -> Result<(), Failed> {
    let interface: Ipv4Addr = o.get("interface", None)?;
    let domain: u8 = o.get("domain", None)?;
    let channels: u16 = o.get("channels", Some(2))?;
    let first: u32 = o.get("first", Some(1))?;
    let service = Arc::new(PtpService::start_with(
        interface,
        PtpConfig::follow(domain),
    )?);
    locked(&service);
    let mut threads = Vec::new();
    for stream in first..first + o.get("streams", Some(1u32))? {
        // Another network may have a stream of the same name, group and numbers, with other audio.
        let named = stream - first + o.get("named", Some(first))?;
        let mut config = SendConfig::new(stream_name(named), channels);
        config.session_id = o.get("session", Some(0u64)).map(|n| (n > 0).then_some(n))?;
        config.domain = domain;
        config.destination = Some(source_group(interface, named));
        let model = locked(&service);
        let mut session = SendSession::open(interface, config, Some(service.clone()), model)?;
        println!(
            "{} at {}",
            stream_name(stream),
            session.stream().destination
        );
        threads.push(std::thread::spawn(move || {
            promote_current_thread(1_000_000, 100_000);
            let mut pattern = Pattern {
                stream,
                channels: channels.into(),
            };
            loop {
                session.send_next(&mut pattern);
            }
        }));
    }
    for t in threads {
        let _ = t.join();
    }
    Err("a source ended".into())
}

/// One line, as the receiver is to find it: `group port ssrc channels shift stream.channel ...`.
struct Planned {
    group: Ipv4Addr,
    port: u16,
    ssrc: u32,
    shift: u32,
    /// By channel: the stream and its channel; (0, 0): silence.
    from: Vec<(u32, u16)>,
}

/// `--dir` for each computer, first to last in the chain; `--address` of the first; `--lines`,
/// `--channels`, `--streams` and `--wide` (the channels of a stream) say what is routed: channel after
/// channel, stream after stream. `--stream NAME` once or more names real streams instead.
/// The blocks' document and each engine's own ID, in the directories given: the engines of the chain, first
/// to last. `--home N`, more than once: the engine (from 1) that is a block's home, in turn; the first
/// without it. `--primary N`: the engine of that rank.
fn document(o: &Options) -> Result<(), Failed> {
    let origin: Ipv4Addr = o.get("address", None)?;
    let (lines, channels): (u16, u16) = (o.get("lines", Some(1))?, o.get("channels", Some(2))?);
    let (streams, wide): (u32, u16) = (o.get("streams", Some(1))?, o.get("wide", Some(2))?);
    let named: Vec<&str> = o.all("stream").collect();
    let delay: u16 = o.get("delay", Some(5))?;
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos() as u64;
    let mut random = move || {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let x = (seed ^ (seed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x ^ (x >> 27)
    };
    let dirs: Vec<PathBuf> = o.all("dir").map(PathBuf::from).collect();
    let ids: Vec<Id> = dirs.iter().map(|_| Id::random(&mut random)).collect();
    let own = *ids.first().ok_or("--dir is needed")?;
    let mut doc = Document::new(own, "Lab 1", &mut random);
    doc.chain.computers = (1..)
        .zip(&ids)
        .map(|(n, id)| Computer {
            id: *id,
            name: format!("Lab {n}"),
            rank: match o.all("primary").any(|p| p == n.to_string()) {
                true => Rank::Primary,
                false => Rank::None,
            },
            ..Computer::default()
        })
        .collect();
    let homes: Vec<usize> = o.all("home").map(str::parse).collect::<Result<_, _>>()?;
    let mut plan = String::new();
    let mut next = 0u32;
    for n in 1..=lines {
        let avoid = Avoid {
            groups: Default::default(),
            sessions: Vec::new(),
            name: &|_| None,
        };
        let most = Most {
            audio: u64::MAX,
            sources: usize::MAX,
            lines: usize::from(lines),
            bytes: usize::MAX,
            blocks: usize::from(lines),
            channels: usize::from(lines) * 8,
        };
        let home = homes.get((usize::from(n) - 1) % homes.len().max(1));
        let home = home.map_or(0, |h| h - 1);
        let home = doc.chain.computers.get(home).ok_or("no such home")?.clone();
        let name = format!("Lab Amp {n}");
        let uid = doc.add_block(
            own,
            origin,
            &name,
            channels,
            &home,
            most,
            &avoid,
            &mut random,
        );
        let uid = uid.map_err(|e| e.to_string())?;
        doc.set_block_delay(own, uid, delay)
            .map_err(|e| e.to_string())?;
        let mut from = Vec::new();
        for channel in 1..=channels {
            let count = match named.is_empty() {
                true => streams,
                false => named.len() as u32,
            };
            let (stream, c) = (next / u32::from(wide) % count + 1, next % u32::from(wide));
            let c = c as u16 + 1;
            next += 1;
            let name = named.get(stream as usize - 1).map(|n| n.to_string());
            let source = Source {
                stream: name.unwrap_or_else(|| stream_name(stream)),
                from: c,
                sdp: None,
            };
            let routed = doc.set_route(own, uid, channel, Some(source), usize::MAX);
            routed.map_err(|e| e.to_string())?;
            from.push((stream, c));
        }
        let line = doc.line(uid).ok_or("no line")?;
        let shift = u32::from(delay - DANTE_AES67_LATENCY_MS) * 48;
        write!(
            plan,
            "{} {} {} {channels} {shift}",
            line.group,
            line.port,
            line.ssrc()
        )?;
        for (stream, c) in from {
            write!(plan, " {stream}.{c}")?;
        }
        plan.push('\n');
    }
    for (dir, id) in dirs.iter().zip(&ids) {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("device-id"), format!("{id}\n"))?;
        doc.own_id = Some(*id);
        DanteStore::beside(&dir.join("patch.toml"), Mode::Normal).save(&doc)?;
    }
    print!("{plan}");
    Ok(())
}

/// One call to an engine's AES70 face that answers nothing.
async fn told<P: Params>(c: &Client, method: MethodId, params: &P) -> Result<(), Failed> {
    let call = Call::new(
        objects::ENGINE,
        method,
        params,
        <() as Params>::decode_params,
    );
    Ok(c.call(call).await?)
}

/// What a person presses on the routing page, given to the engine `--to`: `--take-over DEVICE-ID`,
/// `--rebalance yes`, or `--order 3,1,2` (the blocks by their numbers in the lab, top first), with
/// `--over yes` where the dragged block is to take another's place. Then the order that engine holds, by
/// the same numbers.
fn press(o: &Options) -> Result<(), Failed> {
    let to: std::net::SocketAddr = o.get("to", None)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let all = async {
        let c = connect_stream(tokio::net::TcpStream::connect(to).await?, Limits::default());
        for id in o.all("take-over") {
            let id = Id::parse(id).ok_or("--take-over needs a device ID")?;
            told(&c, en::TAKE_OVER_DANTE_BLOCKS, &(id.0,)).await?;
        }
        if o.all("rebalance").any(|w| w == "yes") {
            told(&c, en::REBALANCE_DANTE_BLOCKS, &()).await?;
        }
        let read = || async {
            let call = Call::new(objects::ENGINE, en::GET_DANTE_DOCUMENT, &(), |n, bytes| {
                <(OcaLongBlob,) as Params>::decode_params(n, bytes).map(|(b,)| b)
            });
            let OcaLongBlob(bytes) = c.call(call).await?;
            let doc = Document::parse(&String::from_utf8(bytes)?);
            Ok::<_, Failed>(doc.map_err(|e| format!("{e:?}"))?)
        };
        for order in o.all("order") {
            let doc = read().await?;
            let named = |n: &str| {
                let name = format!("Lab Amp {n}");
                doc.lines.iter().find(|b| b.name == name).map(|b| b.uid.0)
            };
            let uids: Option<Vec<[u8; 16]>> = order.split(',').map(named).collect();
            let uids = uids.ok_or("--order names a block that is not there")?;
            let over = o.all("over").any(|w| w == "yes");
            told(&c, en::SET_DANTE_BLOCK_ORDER, &(uids, over)).await?;
        }
        let doc = read().await?;
        let numbers = doc.block_order().into_iter().filter_map(|b| {
            let name = &doc.line(b)?.name;
            Some(name.trim_start_matches("Lab Amp ").to_string())
        });
        println!("{}", numbers.collect::<Vec<_>>().join(","));
        Ok::<_, Failed>(())
    };
    let wait = Duration::from_secs(5);
    runtime.block_on(async { tokio::time::timeout(wait, all).await })?
}

/// Gives the engine `--to` an order for joining two networks (`--order JSON`; none: only reads), waits for
/// its answer, and prints the facts that it then has.
fn networks(o: &Options) -> Result<(), Failed> {
    let to: std::net::SocketAddr = o.get("to", None)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let all = async {
        let c = connect_stream(tokio::net::TcpStream::connect(to).await?, Limits::default());
        let (c, mut at) = (&c, [0; 2]);
        for (at, role) in at.iter_mut().zip(["Networks", "Networks Order"]) {
            let found = calls::oca_block::find_action_objects_by_role(
                100,
                role.into(),
                OcaStringComparisonType::Exact,
                OcaClassID(vec![1, 1]),
                OcaActionObjectSearchResultFlags(1),
            );
            *at = c
                .call(found)
                .await?
                .first()
                .ok_or("no such object")?
                .identification
                .o_no;
        }
        let read = || async move { c.call(calls::oca_string_sensor::get_reading(at[0])).await };
        let number = std::process::id();
        if let Some(order) = o.all("order").next() {
            let order = order.replacen('{', &format!("{{\"n\":{number},"), 1);
            c.call(calls::oca_string_actuator::set_setting(at[1], order))
                .await?;
            let answer = format!("\"said\":{{\"n\":{number},");
            while !read().await?.contains(&answer) {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        println!("{}", read().await?);
        Ok::<_, Failed>(())
    };
    let wait = Duration::from_secs(8);
    runtime.block_on(async { tokio::time::timeout(wait, all).await })?
}

fn read_plan(path: &Path) -> Result<Vec<Planned>, Failed> {
    let mut out = Vec::new();
    for line in std::fs::read_to_string(path)?.lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let [group, port, ssrc, _, shift, from @ ..] = &words[..] else {
            return Err("the plan does not read".into());
        };
        let from = from.iter().map(|f| {
            let (stream, channel) = f.split_once('.').ok_or("no channel")?;
            Ok::<_, Failed>((stream.parse()?, channel.parse()?))
        });
        out.push(Planned {
            group: group.parse()?,
            port: port.parse()?,
            ssrc: ssrc.parse()?,
            shift: shift.parse()?,
            from: from.collect::<Result<_, _>>()?,
        });
    }
    Ok(out)
}

/// What a channel's 1 ms is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Heard {
    /// Every sample as the source sent it, at its time.
    Right,
    Silent,
    /// Neither: the 1 ms in which audio begins or ends, or another's audio.
    Other,
}

#[derive(Default)]
struct Tally {
    packets: u64,
    by_sender: BTreeMap<Ipv4Addr, u64>,
    /// Packets that came twice, and of those the ones that differ.
    twice: u64,
    differ: u64,
    foreign: u64,
    /// Packets not made by the rules: format, number.
    broken: u64,
    /// Later than the receiver plays them (`--deadline-ms`, 2), and the latest, in microseconds after their first
    /// frame's time.
    late: u64,
    latest_us: i64,
    /// By 50 microseconds, up to 10 ms.
    lateness: Vec<u64>,
    /// Milliseconds with no packet in time, the holes, and the longest.
    missing_ms: u64,
    holes: u64,
    longest_ms: u64,
    right: Vec<u64>,
    silent: Vec<u64>,
    other: Vec<u64>,
    /// The longest run of "other", in ms.
    other_run: Vec<u64>,
    /// Of "other", those in which another stream's or channel's audio is.
    wrong: Vec<u64>,
    /// When it changed, in ms since the start: for the first channel.
    log: Vec<(u64, String)>,
}

fn expect(bytes: &[u8], c: usize, channels: usize, from: (u32, u16), first: u32) -> Heard {
    let (mut right, mut silent) = (true, true);
    for n in 0..FRAMES as usize {
        let at = (n * channels + c) * 3;
        let got = i32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], 0]) >> 8;
        silent &= got == 0;
        right &= from.0 != 0 && got == sample(from.0, from.1, first.wrapping_add(n as u32));
    }
    match (right, silent) {
        (true, _) => Heard::Right,
        (_, true) => Heard::Silent,
        _ => Heard::Other,
    }
}

/// Whether samples of another stream or channel are among these: a ramp has none of anybody's.
fn is_anothers(bytes: &[u8], c: usize, channels: usize, from: (u32, u16), first: u32) -> bool {
    let of = |stream: u32, channel: u16| {
        let got = (0..FRAMES as usize).filter(|n| {
            let at = (n * channels + c) * 3;
            let got = i32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], 0]) >> 8;
            got == sample(stream, channel, first.wrapping_add(*n as u32))
        });
        got.count() >= 2
    };
    let all = (1..=32).flat_map(|s| (1..=8).map(move |c| (s, c)));
    all.filter(|o| *o != from).any(|(s, c)| of(s, c))
}

/// Hears one line until `stop`.
fn hear(
    p: &Planned,
    socket: &UdpSocket,
    clock: &PtpService,
    stop: &AtomicBool,
    out: &Mutex<Tally>,
    began: Instant,
    deadline_ns: i64,
) {
    promote_current_thread(1_000_000, 200_000);
    let channels = p.from.len();
    let size = 12 + FRAMES as usize * channels * 3;
    let media = MediaClock {
        sample_rate: RATE,
        offset: 0,
    };
    let mut model = locked(clock);
    let mut buffer = [0u8; 2048];
    // The next packet to come, by its place since the epoch, and the last ones' bytes.
    let mut next: Option<i64> = None;
    let mut kept: Vec<(i64, u64)> = vec![(-1, 0); 1024];
    let mut run = vec![0u64; channels];
    let mut last: Option<(Heard, Ipv4Addr)> = None;
    {
        let mut t = out.lock().expect("one thread");
        t.lateness = vec![0; 201];
        t.right = vec![0; channels];
        t.silent = vec![0; channels];
        t.other = vec![0; channels];
        t.other_run = vec![0; channels];
        t.wrong = vec![0; channels];
    }
    while !stop.load(Ordering::Relaxed) {
        let got = socket.recv_from(&mut buffer);
        let now = local_now_ns();
        let Ok((length, std::net::SocketAddr::V4(sender))) = got else {
            continue;
        };
        model = clock.clock().unwrap_or(model);
        let now_ptp = model.ptp_ns(now);
        let mut t = out.lock().expect("one thread");
        let at_ms = began.elapsed().as_millis() as u64;
        let packet = &buffer[..length];
        let word = |at: usize| {
            u32::from_be_bytes([packet[at], packet[at + 1], packet[at + 2], packet[at + 3]])
        };
        // SSRC 0 in the plan: any stream, which is not numbered as a line is.
        let any = p.ssrc == 0;
        if length < 12 || (word(8) != p.ssrc && !any) {
            t.foreign += 1;
            continue;
        }
        t.packets += 1;
        *t.by_sender.entry(*sender.ip()).or_default() += 1;
        let (number, stamp) = (word(0) as u16, word(4));
        // The full count of frames nearest to now that has this timestamp.
        let near = media.frame(now_ptp);
        let first = near + i64::from(stamp.wrapping_sub(near as u32) as i32);
        let place = first.div_euclid(FRAMES);
        let ruled = any || number == place as u16 && packet[1] & 0x7f == 97;
        if length != size || packet[0] != 0x80 || first.rem_euclid(FRAMES) != 0 || !ruled {
            t.broken += 1;
            continue;
        }
        let bytes = &packet[12..];
        let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
        });
        let slot = &mut kept[place.rem_euclid(1024) as usize];
        if slot.0 == place {
            t.twice += 1;
            t.differ += u64::from(slot.1 != hash);
            continue;
        }
        *slot = (place, hash);
        let after_ns = now_ptp - media.ptp_ns(first);
        t.latest_us = t.latest_us.max(after_ns / 1_000);
        let bin = (after_ns / 50_000).clamp(0, 200) as usize;
        t.lateness[bin] += 1;
        if after_ns > deadline_ns {
            // Its place has been played, with nothing in it.
            t.late += 1;
            continue;
        }
        let gap = next.map_or(0, |n| place - n);
        if gap < 0 {
            continue;
        }
        if gap > 0 {
            t.missing_ms += gap as u64;
            t.holes += 1;
            t.longest_ms = t.longest_ms.max(gap as u64);
            t.log.push((at_ms, format!("a hole of {gap} ms")));
        }
        next = Some(place + 1);
        let source_at = (first as u32).wrapping_sub(p.shift);
        for (c, from) in p.from.iter().enumerate() {
            let heard = expect(bytes, c, channels, *from, source_at);
            match heard {
                Heard::Right => t.right[c] += 1,
                Heard::Silent => t.silent[c] += 1,
                Heard::Other => {
                    t.other[c] += 1;
                    t.wrong[c] += u64::from(is_anothers(bytes, c, channels, *from, source_at));
                }
            }
            run[c] = if heard == Heard::Other { run[c] + 1 } else { 0 };
            t.other_run[c] = t.other_run[c].max(run[c]);
            if c == 0 && heard != Heard::Other && last != Some((heard, *sender.ip())) {
                last = Some((heard, *sender.ip()));
                t.log
                    .push((at_ms, format!("{heard:?} from {}", sender.ip())));
            }
        }
    }
}

/// A plan (`--plan`), for `--seconds`; prints a table, or with `--json 1` one object a line.
fn receive(o: &Options) -> Result<(), Failed> {
    let interface: Ipv4Addr = o.get("interface", None)?;
    let clock = PtpService::start_with(interface, PtpConfig::follow(o.get("domain", None)?))?;
    let clock = Arc::new(clock);
    let plan = read_plan(&PathBuf::from(o.get::<String>("plan", None)?))?;
    let seconds: f64 = o.get("seconds", Some(10.0))?;
    let deadline: f64 = o.get("deadline-ms", Some(f64::from(DANTE_AES67_LATENCY_MS)))?;
    let deadline_ns = (deadline * 1e6) as i64;
    let waited = Instant::now();
    while clock.clock().is_none() {
        if waited.elapsed() > Duration::from_secs(30) {
            return Err("no PTP clock in 30 s".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let stop = Arc::new(AtomicBool::new(false));
    let began = Instant::now();
    println!("ready");
    let mut lines = Vec::new();
    for p in plan {
        let socket = net::open_receiver(p.group, p.port, interface, true)?;
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(Duration::from_millis(100)))?;
        let tally = Arc::new(Mutex::new(Tally::default()));
        let (clock, stop, out) = (clock.clone(), stop.clone(), tally.clone());
        let thread =
            std::thread::spawn(move || hear(&p, &socket, &clock, &stop, &out, began, deadline_ns));
        lines.push((thread, tally));
    }
    std::thread::sleep(Duration::from_secs_f64(seconds));
    stop.store(true, Ordering::Relaxed);
    for (n, (thread, tally)) in (1..).zip(lines) {
        thread.join().map_err(|_| "a receiver ended at a fault")?;
        let t = tally.lock().expect("ended");
        let all: u64 = t.lateness.iter().sum();
        let part = |of: f64| {
            let (mut sum, goal) = (0, (all as f64 * of).ceil() as u64);
            let bin = t.lateness.iter().position(|n| {
                sum += n;
                sum >= goal.max(1)
            });
            bin.map_or(0, |b| (b + 1) * 50)
        };
        let senders: Vec<String> = t
            .by_sender
            .iter()
            .map(|(a, n)| format!("\"{a}\":{n}"))
            .collect();
        let log: Vec<String> = t
            .log
            .iter()
            .map(|(at, what)| format!("[{at},\"{what}\"]"))
            .collect();
        println!(
            "{{\"line\":{n},\"packets\":{},\"senders\":{{{}}},\"twice\":{},\"differ\":{},\"foreign\":{},\"broken\":{},\"late\":{},\"half_us\":{},\"p999_us\":{},\"latest_us\":{},\"missing_ms\":{},\"holes\":{},\"longest_ms\":{},\"right\":{:?},\"silent\":{:?},\"other\":{:?},\"other_run\":{:?},\"wrong\":{:?},\"log\":[{}]}}",
            t.packets,
            senders.join(","),
            t.twice,
            t.differ,
            t.foreign,
            t.broken,
            t.late,
            part(0.5),
            part(0.999),
            t.latest_us,
            t.missing_ms,
            t.holes,
            t.longest_ms,
            t.right,
            t.silent,
            t.other,
            t.other_run,
            t.wrong,
            log.join(",")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line is given any address in 239.69: a source there may have a line's, which is then not sent, and
    /// the line that carries the source is silent. (Once in some 270 starts of 16 lines.)
    #[test]
    fn a_source_is_never_at_an_address_a_line_may_have() {
        let mut all = std::collections::BTreeSet::new();
        for host in [21, 22] {
            for stream in 1..=64 {
                let at = source_group(Ipv4Addr::new(192, 0, 2, host), stream);
                assert!(at.is_multicast() && at.octets()[..2] != [239, 69], "{at}");
                assert!(all.insert(at), "{at} twice");
            }
        }
    }

    #[test]
    fn a_sample_is_told_from_anothers_and_survives_a_float() {
        for at in 0..5_000u32 {
            let s = sample(3, 2, at);
            assert!((1..8_388_608).contains(&s));
            assert_eq!((s as f32 / 8_388_608.0 * 8_388_608.0) as i32, s);
            assert!(s != sample(3, 1, at) || s != sample(3, 1, at + 1));
        }
    }

    #[test]
    fn what_is_heard_is_told() {
        let mut bytes = Vec::new();
        for n in 0..48u32 {
            for c in 1..=2u16 {
                bytes.extend(&(sample(4, c, 1_000 + n) << 8).to_be_bytes()[..3]);
            }
        }
        let of = |c, from, first| expect(&bytes, c, 2, from, first);
        assert_eq!(of(0, (4, 1), 1_000), Heard::Right);
        assert_eq!(of(1, (4, 2), 1_000), Heard::Right);
        assert_eq!(of(1, (4, 1), 1_000), Heard::Other, "another channel");
        assert_eq!(of(0, (4, 1), 1_001), Heard::Other, "another time");
        assert_eq!(of(0, (5, 1), 1_000), Heard::Other, "another stream");
        bytes.fill(0);
        assert_eq!(expect(&bytes, 0, 2, (4, 1), 1_000), Heard::Silent);
    }
}
