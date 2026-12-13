// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The cielo program.

use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cielo::core::control;
use cielo::core::core::{lock, Core, Shared};
use cielo::core::resolve::RETRY_MS;
use cielo::core::store::{default_path, Loaded, Store};
use cielo::engine::{Clock, Engine, EngineOptions};
use cielo::runner::{Runner, SinkOpener};
use cielo::sink::{DeviceSink, Sink};
use clap::{Args, Parser, Subcommand};
use paradiso::browse::Lookup;

#[derive(Parser)]
#[command(
    name = "cielo",
    version,
    about = "Receives AES67 streams as an AES70 controller patches them"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Runs the engine and its AES70 server until Ctrl-C
    Run(Run),
    /// Lists the output devices
    Devices,
}

#[derive(Args)]
struct Run {
    /// The address of the network interface that carries the audio; AES70 listens on it too
    #[arg(long)]
    interface: Ipv4Addr,
    /// Part of the sound device's name; the patch's device when not given, and saved to the
    /// patch when it differs (the default output when neither names one)
    #[arg(long)]
    device: Option<String>,
    /// The patch file (the default place for this system when not given)
    #[arg(long)]
    patch: Option<PathBuf>,
    /// The AES70 port
    #[arg(long, default_value_t = 65000)]
    port: u16,
    /// The engine's name, for a new patch
    #[arg(long, default_value = "Cielo engine")]
    name: String,
    /// Look for streams by asking this DNS server (ip:port), not with multicast
    #[arg(long, requires = "dns_domain")]
    dns_server: Option<SocketAddrV4>,
    /// The domain whose sessions the DNS server lists
    #[arg(long, requires = "dns_server")]
    dns_domain: Option<String>,
}

impl Run {
    fn lookup(&self) -> Lookup {
        match (self.dns_server, &self.dns_domain) {
            (Some(server), Some(domain)) => Lookup::Dns {
                server,
                domain: domain.clone(),
            },
            _ => Lookup::Multicast,
        }
    }
}

/// `HH:MM:SS [id] line`, in UTC; the engine's own lines (id 0) are `[engine]`.
fn format_line(unix_ms: u64, id: u32, line: &str) -> String {
    let s = unix_ms / 1000 % 86_400;
    let who = if id == 0 {
        "engine".to_string()
    } else {
        id.to_string()
    };
    format!(
        "{:02}:{:02}:{:02} [{who}] {line}",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

/// The line the program prints when the patch file could not be read, which goes to stderr.
const UNREADABLE: &str = "the patch file could not be read";

/// Prints what the core has said since `seen`, and returns the new last sequence number.
/// Polled, because the history is a list the core adds to and nothing calls back.
fn print_new(core: &Shared, seen: u64) -> u64 {
    let events = lock(core).history().since(seen);
    let mut last = seen;
    for e in events {
        let line = format_line(e.unix_ms, e.subscription, &e.line);
        if e.subscription == 0 && e.line.starts_with(UNREADABLE) {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
        last = e.seq;
    }
    last
}

/// Opens the sound device, to learn its outputs. The sink is handed on to the runner's first
/// open, so the device is not opened twice.
fn probe(device: Option<&str>) -> (Result<DeviceSink, String>, Option<String>) {
    match DeviceSink::open(device) {
        Ok(sink) => {
            let said = format!("device: {}", sink.description());
            (Ok(sink), Some(said))
        }
        Err(e) => (Err(e), None),
    }
}

/// The runner's way of opening the sound device: the probed one first, then fresh opens.
fn opener(first: Option<DeviceSink>, device: Option<String>) -> SinkOpener {
    let mut first = first;
    Box::new(move || match first.take() {
        Some(sink) => Ok(Box::new(sink) as Box<dyn Sink>),
        None => DeviceSink::open(device.as_deref()).map(|s| Box::new(s) as Box<dyn Sink>),
    })
}

fn devices() -> ExitCode {
    match paradiso_audio::list_devices() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cielo: cannot list the devices: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The core, opened on the patch file: a new patch names its outputs from the device.
fn open_core(
    run: &Run,
    device: Option<&str>,
    store: Store,
    sound: &Result<DeviceSink, String>,
    clock: Clock,
) -> Result<Shared, String> {
    let exists = store.path().exists();
    let outputs = match sound {
        Ok(sink) => (1..=sink.channels()).map(|n| format!("Out {n}")).collect(),
        Err(e) if !exists => {
            return Err(format!(
            "the sound device cannot be opened ({e}), and a new patch needs it to know the outputs"
        ))
        }
        Err(_) => Vec::new(),
    };
    let (now_ms, unix_ms) = clock.now();
    let log = log_path(store.path());
    Ok(Arc::new(Mutex::new(Core::open(
        store,
        Some(&log),
        &run.name,
        device,
        outputs,
        sound.is_ok(),
        now_ms,
        unix_ms,
    ))))
}

/// Says where the patch is, what the AES70 address is and what is stored.
fn describe(core: &Shared, path: &std::path::Path, addr: SocketAddr) {
    println!("patch file: {}", path.display());
    println!("AES70: {addr}");
    let core = lock(core);
    for s in &core.patch().subscriptions {
        let map: Vec<String> = s
            .map
            .iter()
            .map(|m| format!("{}:{}", m.channel, m.output))
            .collect();
        println!(
            "subscription [{}] {:?} \"{}\" {}{}",
            s.id,
            s.label,
            s.name,
            if map.is_empty() {
                "no outputs".to_string()
            } else {
                format!("channel:output {}", map.join(" "))
            },
            if s.enabled { "" } else { " (disabled)" }
        );
    }
}

/// Asks for a stop at the first Ctrl-C, or when the terminal closes or the program is told to
/// end (SIGTERM, SIGHUP); a second one, while stopping, ends the program at once.
fn on_ctrl_c() -> Result<Arc<AtomicBool>, ctrlc::Error> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    ctrlc::set_handler(move || {
        if flag.swap(true, Ordering::SeqCst) {
            std::process::exit(130);
        }
    })?;
    Ok(stop)
}

/// The history log: the patch path with the extension log.
fn log_path(patch: &Path) -> PathBuf {
    patch.with_extension("log")
}

/// The device the patch file names, if it can be read and names one.
fn stored_device(patch: &Path) -> Option<String> {
    match Store::at(patch.to_path_buf()).load() {
        Loaded::Patch(p) => p.device,
        Loaded::Absent | Loaded::Unreadable(_) => None,
    }
}

/// The device to open: the one given, else the one the patch names.
fn device_to_open(given: Option<&str>, stored: Option<&str>) -> Option<String> {
    given.or(stored).map(str::to_string)
}

/// A device given that is not the patch's is saved to it, with a history line.
fn adopt_device(core: &Shared, given: Option<&str>, unix_ms: u64) {
    let Some(given) = given else { return };
    let mut core = lock(core);
    if core.patch().device.as_deref() != Some(given) {
        if let Err(e) = core.set_device(unix_ms, Some(given.to_string())) {
            core.say(
                unix_ms,
                0,
                format!("the sound device \"{given}\" is used but could not be saved: {e:?}"),
            );
        }
    }
}

/// A running AES70 server.
type Running = Pin<Box<dyn Future<Output = std::io::Result<()>> + Send>>;

/// Keeps the AES70 server up: when it ends by itself the audio goes on, a line says so, and it
/// is served again every `retry` on the same address until it listens, which is said too. Ends
/// when `stop` is set; its caller aborts it at shutdown.
async fn keep_serving<F, Fut>(
    mut running: Running,
    mut start: F,
    say: impl Fn(String),
    stop: Arc<AtomicBool>,
    addr: SocketAddr,
    retry: Duration,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = std::io::Result<Running>>,
{
    loop {
        let ended = running.await;
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let why = match ended {
            Ok(()) => String::new(),
            Err(e) => format!(": {e}"),
        };
        say(format!(
            "the AES70 server stopped{why}; the audio goes on; serving again every {} s",
            retry.as_secs()
        ));
        let mut failure_said = false;
        running = loop {
            tokio::time::sleep(retry).await;
            if stop.load(Ordering::SeqCst) {
                return;
            }
            match start().await {
                Ok(r) => {
                    say(format!("the AES70 server is back on {addr}"));
                    break r;
                }
                Err(e) if !failure_said => {
                    failure_said = true;
                    say(format!("the AES70 server cannot listen on {addr} yet: {e}"));
                }
                Err(_) => {}
            }
        };
    }
}

/// Builds the control face and serves it; the engine's notices go to it through `slot`.
async fn start_server(
    core: &Shared,
    clock: Clock,
    addr: SocketAddr,
    slot: &NotifySlot,
) -> std::io::Result<(Running, SocketAddr)> {
    let face = control::build(core.clone(), Arc::new(move || clock.now()));
    let (server, notify) = control::serve(face, core.clone(), addr).await?;
    let local = server.local_addr();
    *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(notify);
    Ok((Box::pin(server.run()), local))
}

/// Where the engine's "notices wait" goes: the AES70 server serving now.
type NotifySlot = Arc<Mutex<Option<Box<dyn Fn() + Send>>>>;

fn run(run: Run) -> Result<(), String> {
    let path = run.patch.clone().unwrap_or_else(default_path);
    let clock = Clock::new();
    let device = device_to_open(run.device.as_deref(), stored_device(&path).as_deref());
    let (sound, device_line) = probe(device.as_deref());
    let core = open_core(
        &run,
        device.as_deref(),
        Store::at(path.clone()),
        &sound,
        clock,
    )?;
    adopt_device(&core, run.device.as_deref(), clock.now().1);
    // A patch that could not be read is said first, on stderr.
    let mut seen = print_new(&core, 0);
    match (&sound, &device_line) {
        (Ok(_), Some(line)) => println!("{line}"),
        (Err(e), _) => println!("device: not available ({e}); trying again"),
        _ => {}
    }
    let stop = on_ctrl_c().map_err(|e| format!("cannot catch Ctrl-C: {e}"))?;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        let addr = SocketAddr::from((run.interface, run.port));
        let slot: NotifySlot = Arc::new(Mutex::new(None));
        let (server, local) = start_server(&core, clock, addr, &slot)
            .await
            .map_err(|e| format!("cannot listen on {addr}: {e}"))?;
        describe(&core, &path, local);
        let notify = {
            let slot = slot.clone();
            Box::new(move || {
                if let Some(f) = slot.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
                    f();
                }
            })
        };
        let serving = {
            let (core, slot) = (core.clone(), slot.clone());
            let say = {
                let core = core.clone();
                move |line: String| lock(&core).say(clock.now().1, 0, line)
            };
            tokio::spawn(keep_serving(
                server,
                move || {
                    let (core, slot) = (core.clone(), slot.clone());
                    async move { Ok(start_server(&core, clock, addr, &slot).await?.0) }
                },
                say,
                stop.clone(),
                addr,
                Duration::from_millis(RETRY_MS),
            ))
        };
        let first = sound.ok();
        let engine = Engine::start(
            core.clone(),
            Runner::new(run.interface, opener(first, device.clone())),
            EngineOptions {
                interface: run.interface,
                lookup: run.lookup(),
                tick_ms: 50,
                clock,
            },
            notify,
        )
        .map_err(|e| format!("cannot start the engine: {e}"))?;
        while !stop.load(Ordering::SeqCst) {
            seen = print_new(&core, seen);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        println!("stopping");
        // The engine first: it fades the sound out.
        engine.stop();
        print_new(&core, seen);
        serving.abort();
        Ok(())
    })
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Devices => devices(),
        Command::Run(r) => match run(r) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("cielo: {e}");
                ExitCode::FAILURE
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("cielo").chain(args.iter().copied()))
    }

    #[test]
    fn run_needs_an_interface() {
        assert!(parse(&["run"]).is_err());
        let cli = parse(&["run", "--interface", "192.0.2.10"]).unwrap();
        let Command::Run(run) = cli.command else {
            panic!("not run")
        };
        assert_eq!(run.interface, Ipv4Addr::new(192, 0, 2, 10));
        assert_eq!(run.port, 65000);
        assert_eq!(run.name, "Cielo engine");
        assert!(run.patch.is_none() && run.device.is_none());
    }

    #[test]
    fn dns_server_needs_a_domain() {
        let base = ["run", "--interface", "192.0.2.10"];
        let with = |extra: &[&str]| parse(&[&base[..], extra].concat());
        assert!(with(&["--dns-server", "192.0.2.1:53"]).is_err());
        assert!(with(&["--dns-domain", "example.test"]).is_err());
        let cli = with(&[
            "--dns-server",
            "192.0.2.1:53",
            "--dns-domain",
            "example.test",
        ])
        .unwrap();
        let Command::Run(run) = cli.command else {
            panic!("not run")
        };
        assert!(matches!(run.lookup(), Lookup::Dns { .. }));
    }

    #[test]
    fn a_control_character_in_a_history_line_is_not_printed() {
        let mut history = cielo::core::history::History::new(None);
        let e = history
            .add(0, 1, "renamed to x\n00:00:00 [engine] forged\x1b[2J")
            .unwrap()
            .clone();
        let printed = format_line(e.unix_ms, e.subscription, &e.line);
        assert!(!printed.chars().any(char::is_control), "{printed:?}");
    }

    #[test]
    fn the_device_is_the_one_given_else_the_one_the_patch_names() {
        assert_eq!(device_to_open(None, None), None);
        assert_eq!(
            device_to_open(None, Some("Stored")).as_deref(),
            Some("Stored")
        );
        assert_eq!(
            device_to_open(Some("Given"), Some("Stored")).as_deref(),
            Some("Given")
        );
        assert_eq!(
            device_to_open(Some("Given"), None).as_deref(),
            Some("Given")
        );
    }

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn dir(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("cielo-cli-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    #[test]
    fn a_device_given_that_differs_from_the_patch_is_saved_with_a_line() {
        let d = dir("device");
        let path = d.0.join("patch.toml");
        let open = |device: Option<&str>| -> Shared {
            Arc::new(Mutex::new(Core::open(
                Store::at(path.clone()),
                None,
                "Cielo test",
                device,
                vec!["Out 1".into()],
                true,
                0,
                1_000,
            )))
        };
        let core = open(Some("Stored"));
        drop(core);
        assert_eq!(stored_device(&path).as_deref(), Some("Stored"));
        let core = open(None);
        adopt_device(&core, None, 2_000);
        assert_eq!(
            lock(&core).patch().device.as_deref(),
            Some("Stored"),
            "kept"
        );
        adopt_device(&core, Some("Given"), 2_000);
        assert_eq!(stored_device(&path).as_deref(), Some("Given"));
        let newest = lock(&core).history().newest(1);
        assert!(newest[0].line.contains("Given"), "{newest:?}");
    }

    #[test]
    fn the_log_is_beside_the_patch() {
        assert_eq!(
            log_path(std::path::Path::new("/x/studio.toml")),
            PathBuf::from("/x/studio.log")
        );
    }

    #[tokio::test]
    async fn a_server_that_stops_is_said_and_served_again_until_it_listens() {
        let said = Arc::new(Mutex::new(Vec::<String>::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let failed: Running = Box::pin(async { Err(std::io::Error::other("the listener failed")) });
        let start = {
            let tries = tries.clone();
            move || {
                let n = tries.fetch_add(1, Ordering::SeqCst);
                async move {
                    if n < 2 {
                        Err(std::io::Error::other("address in use"))
                    } else {
                        Ok(Box::pin(std::future::pending()) as Running)
                    }
                }
            }
        };
        let say = {
            let said = said.clone();
            move |line: String| said.lock().unwrap().push(line)
        };
        let addr = SocketAddr::from(([192, 0, 2, 10], 65000));
        let serving = tokio::spawn(keep_serving(
            failed,
            start,
            say,
            stop.clone(),
            addr,
            Duration::from_millis(10),
        ));
        tokio::time::sleep(Duration::from_millis(300)).await;
        let lines = said.lock().unwrap().clone();
        assert_eq!(tries.load(Ordering::SeqCst), 3, "{lines:?}");
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(
            lines[0].contains("AES70 server stopped") && lines[0].contains("the listener failed")
        );
        assert!(lines[1].contains("address in use"));
        assert!(lines[2].contains("back") && lines[2].contains("192.0.2.10:65000"));
        assert!(!serving.is_finished(), "serving on");
        serving.abort();

        // Asked to stop, it ends at once and says nothing more.
        let said = Arc::new(Mutex::new(Vec::<String>::new()));
        stop.store(true, Ordering::SeqCst);
        let ended: Running = Box::pin(async { Ok(()) });
        let say = {
            let said = said.clone();
            move |line: String| said.lock().unwrap().push(line)
        };
        keep_serving(
            ended,
            || async { Ok(Box::pin(std::future::pending()) as Running) },
            say,
            stop,
            addr,
            Duration::from_millis(10),
        )
        .await;
        assert!(said.lock().unwrap().is_empty());
    }

    #[test]
    fn devices_takes_nothing() {
        assert!(matches!(
            parse(&["devices"]).unwrap().command,
            Command::Devices
        ));
    }

    #[test]
    fn a_history_line_is_time_id_and_text() {
        // 2026-12-13 05:16:03.386 UTC
        let ms = 1_797_138_963_386;
        assert_eq!(format_line(ms, 1, "receiving"), "05:16:03 [1] receiving");
        assert_eq!(format_line(ms, 0, "started"), "05:16:03 [engine] started");
        assert_eq!(format_line(0, 12, "x"), "00:00:00 [12] x");
    }
}
