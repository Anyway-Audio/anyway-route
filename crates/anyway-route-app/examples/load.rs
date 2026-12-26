// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What watching a large site costs: `desktop::App` against simulated engines, each of which lists
//! the devices around it, on loopback. The engines run in a process of their own; what is
//! printed is of this one alone: processor and memory (Linux, from `/proc/self`).
//!
//! `cargo run --release -p anyway-route-app --features desktop --example load -- [ENGINES]
//! [DEVICES] [SECONDS]` (20, 1000 and 30 without). The devices do not answer: that is the
//! dearest case for the app, which tries those it may again and again. Half of them are Dante
//! devices, which it only lists. In three parts: nothing changes; every engine's list changes
//! each second; and all engines are gone.

use std::io::{BufRead, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyway_route_app::desktop::{App, Config, Options};
use anyway_route_core::control::{self, Clock, Listen};
use anyway_route_core::core::{lock, Core, Identity, NewPatch, Shared};
use anyway_route_core::network::{FoundEngine, CAP_DANTE_FOUND};
use anyway_route_core::send_state::SendRules;
use anyway_route_core::store::{Mode, Store};

/// How many devices one engine lists at most (anyway-route-core's profile).
const LISTED: usize = 256;

fn device(n: usize) -> FoundEngine {
    let ip = Ipv4Addr::from(0x7f01_0000 + n as u32 + 1);
    let dante = n.is_multiple_of(2);
    let mut aid = [0; 16];
    if n % 8 == 1 {
        aid[..8].copy_from_slice(&(n as u64).to_be_bytes());
        aid[15] = 1;
    }
    FoundEngine {
        addresses: Vec::new(),
        name: format!("Device {n:04} in the rack behind the stage"),
        ws_url: String::new(),
        address: if dante {
            ip.to_string()
        } else {
            format!("{ip}:65000")
        },
        aid,
        caps: if dante { CAP_DANTE_FOUND } else { 0 },
    }
}

/// The devices engine `e` of `engines` lists: together all of them.
fn listed(e: usize, engines: usize, devices: usize) -> Vec<FoundEngine> {
    let first = e * devices / engines;
    let most = devices.min(LISTED - 1);
    (0..most).map(|i| device((first + i) % devices)).collect()
}

/// The engines' process: says each one's port, then changes a list a second for each once a line
/// comes, and ends with its input.
fn serve(engines: usize, devices: usize) {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut faces: Vec<Shared> = Vec::new();
    for e in 0..engines {
        let name = format!("Engine {e:02}");
        // Read-only would be an alert of its own. The folder is gone with the app's.
        let file = format!("anyway-load-{}/engine-{e}.toml", parent());
        let store = Store::at(std::env::temp_dir().join(file));
        let core = Arc::new(Mutex::new(Core::open_with(
            store.with_mode(Mode::Normal),
            None,
            NewPatch {
                card: None,
                name: name.clone(),
                device: None,
                outputs: (1..=16).map(|n| format!("Out {n}")).collect(),
                input_device: None,
                inputs: (1..=16).map(|n| format!("In {n}")).collect(),
                send_name: name,
            },
            SendRules::default(),
            true,
            0,
            1_000,
        )));
        let start = Instant::now();
        let clock: Clock = Arc::new(move || {
            let ms = start.elapsed().as_millis() as u64;
            (ms, 1_000 + ms)
        });
        let listen = Listen {
            tcp: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            web: None,
            core_web: None,
        };
        let face = control::build(core.clone(), clock);
        let served = rt.block_on(control::serve_on(face, listen)).unwrap();
        let mut aid = [0xee; 16];
        aid[15] = e as u8;
        lock(&core).set_identity(Identity { aid, caps: 0 });
        lock(&core).set_engines(1_000, listed(e, engines, devices));
        println!("{}", served.server.bound()[0].addr.port());
        rt.spawn(served.server.run());
        let notify = served.notify;
        std::thread::spawn(move || loop {
            notify();
            std::thread::sleep(Duration::from_millis(50));
        });
        faces.push(core);
    }
    std::io::stdout().flush().unwrap();
    let changing = Arc::new(AtomicU64::new(0));
    let on = changing.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        let round = on.load(Ordering::Relaxed) as usize;
        if round > 0 {
            on.fetch_add(1, Ordering::Relaxed);
            for (e, core) in faces.iter().enumerate() {
                let mut list = listed(e, engines, devices);
                list.remove(round % LISTED.min(devices).saturating_sub(1).max(1));
                lock(core).set_engines(1_000, list);
            }
        }
    });
    for _ in std::io::stdin().lock().lines() {
        changing.store(1, Ordering::Relaxed);
    }
}

/// The app's process: this one's parent.
fn parent() -> u32 {
    #[cfg(unix)]
    return std::os::unix::process::parent_id();
    #[cfg(not(unix))]
    std::process::id()
}

/// Processor seconds used so far, and memory in MB: now, and the most there was.
fn used() -> (f64, f64, f64) {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let after = stat.rsplit(')').next().unwrap_or_default();
    let field = |n: usize| -> f64 {
        let f = after.split_whitespace().nth(n);
        f.and_then(|f| f.parse().ok()).unwrap_or(0.0)
    };
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mb = |key: &str| -> f64 {
        let line = status.lines().find_map(|l| l.strip_prefix(key));
        let kb = line.and_then(|l| l.split_whitespace().next()?.parse::<f64>().ok());
        kb.unwrap_or(0.0) / 1024.0
    };
    // utime and stime, in ticks of 10 ms.
    ((field(11) + field(12)) / 100.0, mb("VmRSS:"), mb("VmHWM:"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize, or: usize| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    if args.first().is_some_and(|a| a == "serve") {
        return serve(n(1, 20), n(2, 1_000));
    }
    let (engines, devices, seconds) = (n(0, 20), n(1, 1_000), n(2, 30) as u64);
    let dir = std::env::temp_dir().join(format!("anyway-load-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["serve", &engines.to_string(), &devices.to_string()])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let out = std::io::BufReader::new(child.stdout.take().unwrap());
    let ports: Vec<String> = out.lines().take(engines).map_while(Result::ok).collect();
    let calls = Arc::new(AtomicU64::new(0));
    let counted = calls.clone();
    println!("{engines} engines, {devices} devices, {seconds} s each part");
    let app = App::start_with(
        Config {
            state_dir: dir.clone(),
            engine: None,
            loopback: true,
        },
        Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        }),
        Options {
            search: false,
            own_port: None,
            ..Options::default()
        },
    )
    .unwrap();
    let began = Instant::now();
    for p in &ports {
        app.choose_address(&format!("127.0.0.1:{p}")).unwrap();
    }
    let up = || app.shown().engines.iter().filter(|e| e.ok).count();
    while up() < engines && began.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(20));
    }
    println!(
        "all {} watched after {:.1} s: {}",
        up(),
        began.elapsed().as_secs_f64(),
        app.shown().summary
    );
    std::thread::sleep(Duration::from_secs(5));
    let part = |what: &str| {
        let (cpu, began, told) = (used().0, Instant::now(), calls.load(Ordering::Relaxed));
        let mut slowest = Duration::ZERO;
        while began.elapsed() < Duration::from_secs(seconds) {
            let at = Instant::now();
            let _ = app.shown();
            slowest = slowest.max(at.elapsed());
            std::thread::sleep(Duration::from_millis(50));
        }
        let took = began.elapsed().as_secs_f64();
        let (now, rss, most) = used();
        println!(
            "{what}: {:.2} % of one core, {rss:.1} MB ({most:.1} MB at most), told to draw {} times, shown() {:.2} ms at worst",
            (now - cpu) / took * 100.0,
            calls.load(Ordering::Relaxed) - told,
            slowest.as_secs_f64() * 1000.0
        );
    };
    part("nothing changes");
    let mut to = child.stdin.take().unwrap();
    writeln!(to, "go").unwrap();
    part("each list changes every second");
    child.kill().unwrap();
    let _ = child.wait();
    let gone = Instant::now();
    while up() > 0 && gone.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(5));
    }
    println!(
        "all seen to be lost after {:.2} s",
        gone.elapsed().as_secs_f64()
    );
    part("all engines gone");
    for n in app.notices() {
        println!("told: {}: {}", n.title, n.body);
    }
    app.stop();
    let _ = std::fs::remove_dir_all(dir);
}
