//! The cielo program.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cielo::core::control;
use cielo::core::core::{lock, Core, Shared};
use cielo::core::store::{default_path, Store};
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
    /// Part of the sound device's name (the default output when not given)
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
    Ok(Arc::new(Mutex::new(Core::open(
        store,
        None,
        &run.name,
        run.device.as_deref(),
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

/// Asks for a stop at the first Ctrl-C; a second one, while stopping, ends the program at once.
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

/// How a stop ends: cleanly when asked to, an error when the control face went away by itself.
fn exit_status(server_stopped: bool) -> Result<(), String> {
    if server_stopped {
        Err("the AES70 server stopped".to_string())
    } else {
        Ok(())
    }
}

fn run(run: Run) -> Result<(), String> {
    let path = run.patch.clone().unwrap_or_else(default_path);
    let clock = Clock::new();
    let (sound, device_line) = probe(run.device.as_deref());
    let core = open_core(&run, Store::at(path.clone()), &sound, clock)?;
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
        let face = control::build(core.clone(), Arc::new(move || clock.now()));
        let addr = SocketAddr::from((run.interface, run.port));
        let (server, notify) = control::serve(face, core.clone(), addr)
            .await
            .map_err(|e| format!("cannot listen on {addr}: {e}"))?;
        describe(&core, &path, server.local_addr());
        let server = tokio::spawn(server.run());
        let first = sound.ok();
        let engine = Engine::start(
            core.clone(),
            Runner::new(run.interface, opener(first, run.device.clone())),
            EngineOptions {
                interface: run.interface,
                lookup: run.lookup(),
                tick_ms: 50,
                clock,
            },
            notify,
        )
        .map_err(|e| format!("cannot start the engine: {e}"))?;
        while !stop.load(Ordering::SeqCst) && !server.is_finished() {
            seen = print_new(&core, seen);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let server_stopped = server.is_finished();
        println!("stopping");
        // The engine first: it fades the sound out, even when the server is what went wrong.
        engine.stop();
        print_new(&core, seen);
        server.abort();
        exit_status(server_stopped)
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
    fn a_server_that_stopped_is_a_failure() {
        assert_eq!(exit_status(false), Ok(()));
        assert!(exit_status(true)
            .unwrap_err()
            .contains("AES70 server stopped"));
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