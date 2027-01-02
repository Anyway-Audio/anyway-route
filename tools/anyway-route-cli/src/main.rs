// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The anyway-route program.

// An output that is full or that nobody reads must neither end the engine nor hold it.
#![cfg_attr(not(test), deny(clippy::print_stdout, clippy::print_stderr))]

use std::collections::BTreeSet;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyway_control_net::device::ListenerKind;
#[cfg(test)]
use anyway_control_net::web::OriginPolicy;
use anyway_control_net::web::{
    OriginList, SdpSource, StreamRefused, StreamSource, Streamed, WebOptions,
};
use anyway_route::core::control;
use anyway_route::core::core::{lock, Core, NewPatch, Shared};
use anyway_route::core::entry;
use anyway_route::core::history::Event;
use anyway_route::core::line::Sink as _;
use anyway_route::core::line::{self, Area, Level, Line};
use anyway_route::core::patch::{CardKind, Patch};
use anyway_route::core::profile::Profile;
use anyway_route::core::resolve::RETRY_MS;
use anyway_route::core::send_state::{SendClock, SendRules};
use anyway_route::core::store::{
    adopt_legacy_patch, default_path, legacy_default_path, Loaded, Mode, Store,
};
use anyway_route::engine::{Clock, Engine, EngineOptions};
use anyway_route::levels::{LevelHub, LevelReader};
use anyway_route::log::{granted, mark::How};
use anyway_route::outputs::Outputs;
use anyway_route::runner::{PtpPolicy, Runner, SinkOpener};
use anyway_route::send_runner::SessionSends;
use anyway_route::sink::{DeviceSink, Sink};
use anyway_route::source::{DeviceSource, SoundSource, SourceOpener};
use anyway_stream::browse::Lookup;
use anyway_stream::ptp_unicast::{
    UnicastAddressError, UnicastClients, UnicastConfig, UnicastTable,
};
use anyway_stream_audio::InputProbe;
use clap::{Args, Parser, Subcommand};

mod claim;
mod console;
mod control_net;
mod dante;
mod dnssd;
#[cfg(target_os = "linux")]
mod firewall;
#[cfg(target_os = "linux")]
mod headless;
mod heads;
mod interface;
mod journal;
mod memory_lock;
mod metrics;
mod newer;
mod nmos;
mod output;
mod page;
mod pair;
mod report;
mod sound_ends;
mod sound_watch;
mod summary;
mod supervise;
mod versions;

use console::*;
use interface::InterfaceArg;
use output::{Lines, To};

/// Where this program's source is: AGPL-3.0-or-later section 13 asks that
/// users who control it over a network are offered the source of the version
/// they use. Anyway Route's control is AES70 only, so the offer is in the start lines
/// of `anyway-route run` and in `--help`. If you change Anyway Route and let others control
/// it, point this at the source of your changed version.
macro_rules! source_url {
    () => {
        "https://github.com/Anyway-Audio/anyway-route"
    };
}
mod allowed;
mod args;
mod names;
mod nmos_start;
mod paths;
mod places;
mod serve;
mod session;
mod sound;
mod start;
mod start_lines;

use allowed::*;
use args::*;
use names::*;
use nmos_start::*;
use paths::*;
use serve::*;
use session::*;
use sound::*;
use start::*;
use start_lines::*;

const SOURCE: &str = source_url!();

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

/// Prints what the core has said since `seen`, and returns the new last sequence number.
/// Polled, because the history is a list the core adds to and nothing calls back.
fn print_new(core: &Shared, seen: u64) -> u64 {
    let events: Vec<_> = {
        let core = lock(core);
        let history = core.history();
        let with = |e: Event| (history.is_urgent(e.seq), e);
        history.since(seen).into_iter().map(with).collect()
    };
    let logged = journal::is_written();
    let mut last = seen;
    for (urgent, e) in events {
        let line = format_line(e.unix_ms, e.subscription, &e.line);
        if e.subscription == 0 && e.line.starts_with(UNREADABLE) {
            output::line(To::Err, line);
        } else {
            output::history(line, !logged || urgent);
        }
        last = e.seq;
    }
    last
}

/// `anyway-route pair`: the link and its code, for the engine on `--interface` at `--port`.
#[allow(clippy::print_stdout, clippy::print_stderr)] // Not the engine.
fn pair_command(p: &Pair) -> ExitCode {
    let listing = anyway_stream::net::interfaces();
    let address = match &p.interface {
        InterfaceArg::Auto => interface::choose(
            &listing,
            |a| anyway_stream::net::link_kind(a) == anyway_stream::net::LinkKind::Wired,
            default_route_address(),
        )
        .map(|(_, a)| a),
        other => interface::resolve(other, &listing),
    };
    let Some(address) = address else {
        eprintln!(
            "anyway-route pair: --interface {}: no IPv4 address to pair with",
            p.interface
        );
        return ExitCode::FAILURE;
    };
    let name = p.name.clone().unwrap_or_else(|| {
        let path = match (&p.patch, &p.state_dir) {
            (Some(f), _) => f.clone(),
            (None, Some(d)) => d.join("patch.toml"),
            (None, None) => default_path(),
        };
        match Store::at(path).load() {
            Loaded::Patch(patch) | Loaded::Recovered(patch, _) if !patch.name.is_empty() => {
                patch.name
            }
            _ => control::MODEL.to_string(),
        }
    });
    let bound = SocketAddr::from((address, p.port));
    let addresses = pair::listener_addresses(bound, &pair::system_addresses());
    if addresses.is_empty() {
        eprintln!("anyway-route pair: {bound} is not reached from another machine (loopback)");
        return ExitCode::FAILURE;
    }
    let link = pair::link(&name, &addresses);
    if !p.link_only {
        match pair::code(&link) {
            Some(qr) => print!("{}", pair::terminal(&qr, p.invert)),
            None => eprintln!("anyway-route pair: the link is too long for a QR code"),
        }
    }
    println!("{link}");
    ExitCode::SUCCESS
}

/// `anyway-route headless`, and its `--undo`.
#[cfg(target_os = "linux")]
#[allow(clippy::print_stdout, clippy::print_stderr)] // Not the engine.
fn headless_command(h: &args::Headless) -> ExitCode {
    use clap::ValueEnum as _;
    let card = h.card.and_then(|c| c.to_possible_value());
    match headless::command(card.as_ref().map(|c| c.get_name()), h.undo) {
        Ok(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("anyway-route headless: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The routing page's files with the pairing code added at [`pair::SVG_PATH`], for an engine
/// named `name` whose AES70 listener is bound to `bound`. Made once for each start of the engine
/// (on a new address, say) and kept for the program's life: a few kilobytes each time. None
/// when no other machine reaches the listener (on loopback), or the link does not fit a code.
/// With the files, the link.
fn with_pairing(
    files: &'static [anyway_control_net::web::File],
    name: &str,
    bound: SocketAddr,
) -> Option<(&'static [anyway_control_net::web::File], String)> {
    let addresses = pair::listener_addresses(bound, &pair::system_addresses());
    if addresses.is_empty() {
        return None;
    }
    let link = pair::link(name, &addresses);
    let svg: &'static str = Box::leak(pair::svg(&pair::code(&link)?).into_boxed_str());
    let mut all: Vec<anyway_control_net::web::File> = files
        .iter()
        .filter(|f| f.path != pair::SVG_PATH)
        .cloned()
        .collect();
    all.push(anyway_control_net::web::File::new(
        pair::SVG_PATH,
        "image/svg+xml",
        svg.as_bytes(),
    ));
    Some((Box::leak(all.into_boxed_slice()), link))
}

#[allow(clippy::print_stderr)] // Not the engine.
fn devices() -> ExitCode {
    // Rust ignores SIGPIPE, so a closed pipe (`anyway-route devices | head`) would make the listing's
    // println! panic. A listing ends quietly there, as any command-line tool does.
    #[cfg(unix)]
    // SAFETY: signal(2) with SIG_DFL, called once before any other thread is started.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    match anyway_stream_audio::list_devices() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("anyway-route: cannot list the devices: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Asks for a stop at the first Ctrl-C, or when the terminal closes or the program is told to
/// end (SIGTERM, SIGHUP); a second one, while stopping, ends the program at once.
fn on_ctrl_c() -> Result<Arc<AtomicBool>, ctrlc::Error> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    ctrlc::set_handler(move || {
        if flag.swap(true, Ordering::SeqCst) {
            journal::end(How::AtOnce, "".into(), Duration::from_millis(200));
            std::process::exit(130);
        }
    })?;
    Ok(stop)
}

/// How one engine's run ended.
enum Ended {
    /// Asked to stop (Ctrl-C, SIGTERM).
    Stopped,
    /// The named interface's address changed to this: the engine is started again on it. In
    /// read-only mode, with the patch it held, which no file keeps.
    Readdressed(Ipv4Addr, Option<Box<Patch>>),
    /// The place of this computer changed: the engine is started again, in it or silent.
    Replaced,
    /// This user left the Mac's screen (macOS, on the Anyway Card, as the package's agent): the
    /// engine stopped, and the next waits for this user to be back before it binds anything. In
    /// read-only mode, with the patch it held.
    Away(Option<Box<Patch>>),
}

/// What carries from one engine's run to the next, within one program.
struct Program {
    storage: Storage,
    clock: Clock,
    stop: Arc<AtomicBool>,
    watchdog: supervise::Watchdog,
    notify: supervise::Notify,
    /// A newer program put in this one's place.
    newer: newer::Newer,
    /// The start lines said once, for the first engine only (bringing the old file forward).
    first_lines: Vec<Line>,
    /// The store's lock, held by the program from before anything of the store is read,
    /// copied or written until it ends: every engine it starts shares it, so no other copy
    /// can take the store between one engine and the next. None when it could not be taken
    /// for a reason other than another engine holding it; each session tries again.
    store_held: Option<Arc<anyway_route::core::store::StoreLock>>,
    /// `--interfaces-from`, for tests.
    interfaces_from: Option<PathBuf>,
    /// `--interface auto`: the interface was chosen by the program, which may choose again.
    auto: bool,
    /// Chosen again by the session that ended (auto): the interface to follow from now on.
    rechosen: Option<String>,
    /// The place of this computer, and who else has it.
    here: places::Here,
}

impl Program {
    /// The machine's interfaces and their IPv4 addresses.
    fn interfaces(&self) -> Vec<(String, Ipv4Addr)> {
        interfaces_listed(self.interfaces_from.as_deref())
    }
}

fn run(mut run: Run) -> Result<(), Line> {
    // Refused before anything is read or locked.
    run.ptp_unicast()?;
    let storage = run.storage(default_path);
    // The store's lock first, before the patch is read, an old patch file brought forward, a
    // sound device probed or anything saved: a second copy on a store another engine holds
    // stops here, having changed nothing of it. Held until the program ends.
    let store_held = hold_store(&storage.patch, storage.mode)?;
    if let Some(held) = store_held.as_ref().filter(|_| storage.mode == Mode::Normal) {
        held.note(newer::VERSION);
    }
    // The log from here on. The mark, only where nobody else can write it.
    let folder = storage.log.as_deref().and_then(Path::parent);
    let stem = report::stem(&storage.patch);
    let state = store_held.as_ref().filter(|_| storage.mode == Mode::Normal);
    let state = state.and(storage.patch.parent());
    let small = run.profile == ProfileArg::Small;
    let no_log = journal::open(folder, state, &stem, small);
    output::set_log(
        folder
            .map(|f| anyway_route::log::names(f, &stem).log)
            .as_deref(),
    );
    // Without --patch or --state-dir, a patch file kept where Cielo kept it (this program's old
    // name) is copied to the new place once, and the old file is left alone. Said in the start
    // lines. Not in a mode that writes nothing.
    let legacy_note =
        if run.patch.is_none() && run.state_dir.is_none() && storage.mode == Mode::Normal {
            legacy_patch_note(
                store_held.is_some(),
                &storage.patch,
                legacy_default_path().as_deref(),
            )
        } else {
            None
        };
    if storage.mode == Mode::Pinned && !storage.patch.exists() {
        let mut previous = storage.patch.as_os_str().to_owned();
        previous.push(".previous");
        if !Path::new(&previous).exists() {
            return Err(entry!(
                Error,
                File,
                "--pinned: there is no patch file at {} to pin",
                line::path(&storage.patch)
            ));
        }
    }
    let mut first_lines: Vec<Line> = legacy_note.into_iter().collect();
    if let Some(why) = no_log {
        output::line(To::Err, why.to_string());
    }
    #[cfg(target_os = "macos")]
    first_lines
        .extend(std::env::var_os("HOME").and_then(|home| two_services_line(Path::new(&home))));
    match storage.mode {
        Mode::Normal => {}
        Mode::ReadOnly => first_lines.push(
            "read-only (--read-only): nothing is written beside the patch file; changes are kept in memory only".into(),
        ),
        Mode::Pinned => first_lines.push(
            "pinned (--pinned): the patch file decides; changes from controllers are refused, and nothing is written beside it".into(),
        ),
    }
    // Before any thread starts, the watchdog's among them.
    match memory_lock::in_place() {
        Some(not) => first_lines.push(Line::from(not).of(Area::Sound).at(Level::Warn)),
        None if cfg!(target_os = "linux") => journal::note(entry!(Info, Sound, "memory: locked")),
        None => {}
    }
    let clock = Clock::new();
    let stop = on_ctrl_c()
        .map_err(|e| entry!(Error, Engine, "cannot catch Ctrl-C: {}", line::other(e)))?;
    let notify = supervise::Notify::from_env();
    // Counted beside the history log: where that may be written, this may.
    let for_sound = run
        .sound_limit()
        .map(|limit| (limit, sound_ends::Ends::read(storage.log.as_deref())));
    let watchdog =
        supervise::Watchdog::start(run.watchdog_limit(), for_sound, notify.clone(), clock)
            .map_err(|e| {
                entry!(
                    Error,
                    Engine,
                    "cannot start the watchdog: {}",
                    line::other(e)
                )
            })?;
    let mut program = Program {
        storage,
        clock,
        stop,
        watchdog,
        notify,
        newer: newer::Newer::watch(),
        first_lines,
        store_held,
        interfaces_from: run.interfaces_from.clone(),
        auto: run.interface == InterfaceArg::Auto,
        rechosen: None,
        here: places::Here::default(),
    };
    if run.interface == InterfaceArg::Auto {
        match choose_interface(run.wait_interface, &program)? {
            Some(name) => run.interface = InterfaceArg::Name(name),
            None => return Ok(()),
        }
    }
    let mut address = None;
    let mut carried = None;
    let agent = as_the_agent(&run, std::env::var("XPC_SERVICE_NAME").ok().as_deref());
    loop {
        // On the Anyway Card under launchd: the network and the card are the screen's user's,
        // so an engine whose user is not at the screen waits before it binds anything; the
        // address is read after that wait, so a change meanwhile is seen.
        let at = match start_address(
            address.take(),
            &mut || {
                !follows_console(&run, &program.storage.patch, agent)
                    || wait_for_console(
                        &at_screen,
                        &nobody_at_screen,
                        &program.stop,
                        &mut say_waiting,
                        &|| program.watchdog.rest(),
                    )
            },
            &mut || wait_for_address(&run.interface, run.wait_interface, &program),
        )? {
            Some(a) => a,
            None => return Ok(()),
        };
        places::before_start(&run, &mut program, at);
        match session(&run, &mut program, at, carried.take())? {
            Ended::Stopped => return Ok(()),
            Ended::Away(patch) => {
                address = resume_address(&run.interface, at);
                carried = patch.map(|p| *p);
            }
            Ended::Replaced => {
                output::line(
                    To::Out,
                    "the place of this computer changed; starting the engine again",
                );
                program.notify.status("starting again: its place changed");
                address = Some(at);
            }
            Ended::Readdressed(to, patch) => {
                if let Some(name) = program.rechosen.take() {
                    run.interface = InterfaceArg::Name(name);
                }
                // The history has it, and so the log.
                output::line(To::Out, format!(
                    "interface {}: its address changed from {at} to {to}; starting the engine again on it",
                    run.interface
                ));
                program.notify.status(&format!("starting again on {to}"));
                address = Some(to);
                carried = patch.map(|p| *p);
            }
        }
    }
}

fn main() -> ExitCode {
    let _ = metrics::started();
    let command = Cli::parse().command.unwrap_or_else(default_command);
    match command {
        Command::Devices => devices(),
        #[cfg(target_os = "macos")]
        Command::CardVersion => card_version(),
        Command::Status => {
            newer::status(&default_path());
            ExitCode::SUCCESS
        }
        Command::Report(r) => report::command(&r, host_name()),
        Command::Pair(p) => pair_command(&p),
        #[cfg(target_os = "linux")]
        Command::Headless(h) => headless_command(&h),
        Command::Run(r) => {
            output::catch_panics();
            let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(*r)));
            match &ended {
                Ok(Ok(())) => journal::end_in_order(How::Stopped, "".into()),
                Ok(Err(e)) => {
                    output::last(format!("anyway-route: {e}"));
                    journal::end_in_order(How::Error, e.clone());
                }
                Err(_) => journal::end_in_order(How::Panic, journal::last_panic()),
            }
            output::finish(output::LAST);
            match ended {
                Ok(Ok(())) => ExitCode::SUCCESS,
                Ok(Err(_)) => ExitCode::FAILURE,
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
    }
}

#[cfg(test)]
mod tests;
