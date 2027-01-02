// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Several users on one Mac: the Anyway Card and the network ports are the user's at the screen.
//! An engine of another user waits, holding neither, and starts when its user is back. Also the
//! installer's question of which card driver Core Audio runs.

use super::*;

/// Says a line of these waits on the error output, and in the log.
pub(super) fn say_waiting(line: Line) {
    output::line(To::Err, line.to_string());
    journal::note(line);
}

/// How long this user is away from the Mac's screen before the engine leaves the network.
const LEAVE_AFTER_MS: u64 = 2_000;

/// Whether the engine should leave the network for the user at the Mac's screen.
#[derive(Default)]
pub(super) struct ConsoleWatch {
    away_since: Option<u64>,
}

impl ConsoleWatch {
    /// A look at `now_ms`: true once this user has been away for LEAVE_AFTER_MS.
    pub(super) fn look(&mut self, now_ms: u64, at_screen: Option<bool>) -> bool {
        if at_screen != Some(false) {
            self.away_since = None;
            return false;
        }
        let since = *self.away_since.get_or_insert(now_ms);
        now_ms.saturating_sub(since) >= LEAVE_AFTER_MS
    }
}

/// The launchd label of the package's agent (dist/launchd/audio.anyway.route.plist).
const AGENT_LABEL: &str = "audio.anyway.route";

/// Whether this run is the package's agent: asked to wait for ports, or run by launchd as
/// the agent's job (launchd sets XPC_SERVICE_NAME to the job's label), so that an agent an
/// older package wrote, without --wait-for-ports, behaves the same.
pub(super) fn as_the_agent(run: &Run, job: Option<&str>) -> bool {
    run.wait_for_ports || job == Some(AGENT_LABEL)
}

/// The address the next engine starts on: first the wait for the screen (`wait_screen`, false
/// when a stop was asked), then the address carried over, else one read (`read`) after the
/// wait. None: stopped.
pub(super) fn start_address<E>(
    address: Option<Ipv4Addr>,
    wait_screen: &mut dyn FnMut() -> bool,
    read: &mut dyn FnMut() -> Result<Option<Ipv4Addr>, E>,
) -> Result<Option<Ipv4Addr>, E> {
    if !wait_screen() {
        return Ok(None);
    }
    match address {
        Some(a) => Ok(Some(a)),
        None => read(),
    }
}

/// Where the engine starts again after a wait for this user to be back at the screen: a named
/// interface is read again (the address may have changed meanwhile); an address given stays.
pub(super) fn resume_address(interface: &InterfaceArg, at: Ipv4Addr) -> Option<Ipv4Addr> {
    match interface {
        InterfaceArg::Address(_) => Some(at),
        InterfaceArg::Name(_) | InterfaceArg::Auto => None,
    }
}

/// What is said as the engine starts to wait for this user to be back at the screen: nobody is
/// there (the login window), or another user is.
fn waiting_for_screen(nobody: bool) -> Line {
    Line::from(if nobody {
        "nobody is at the Mac's screen: this Anyway Route waits, without the network and without the Anyway Card, until this user is at the screen again"
    } else {
        "another user is at the Mac's screen: this Anyway Route waits, without the network and without the Anyway Card, until this user is at the screen again"
    })
    .at(Level::Warn)
}

/// What is said as a running engine gives everything up for the user now at the screen.
pub(super) fn leaving_for_screen(nobody: bool) -> Line {
    Line::from(if nobody {
        "nobody is at the Mac's screen: this Anyway Route stops, giving up its ports and the Anyway Card, and starts again when this user is back"
    } else {
        "another user is at the Mac's screen: this Anyway Route stops, giving up its ports and the Anyway Card, and starts again when this user is back"
    })
    .at(Level::Warn)
}

/// Whether nobody is at the Mac's screen (the login window: the console is root's).
pub(super) fn nobody_at_screen() -> bool {
    #[cfg(target_os = "macos")]
    {
        anyway_route::mac_card::nobody_at_screen()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Waits while another user (or nobody) is at the Mac's screen. False when a stop is asked
/// meanwhile.
pub(super) fn wait_for_console(
    at_screen: &dyn Fn() -> Option<bool>,
    nobody: &dyn Fn() -> bool,
    stop: &AtomicBool,
    say: &mut dyn FnMut(Line),
    resting: &dyn Fn(),
) -> bool {
    let mut said = false;
    while at_screen() == Some(false) {
        if !said {
            resting();
            say(waiting_for_screen(nobody()));
            said = true;
        }
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if said {
        say("this user is at the Mac's screen again: starting".into());
    }
    true
}

/// Whether this run follows the Mac's screen: on macOS, as the package's agent
/// ([`as_the_agent`]), on the Anyway Card (asked for, or the patch's).
pub(super) fn follows_console(run: &Run, patch: &Path, agent: bool) -> bool {
    cfg!(target_os = "macos")
        && agent
        && run.card.map_or(stored_card(patch), CardArg::kind) == Some(CardKind::Virtual)
}

/// Whether this program's user is at the Mac's screen (macOS; None elsewhere).
pub(super) fn at_screen() -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        anyway_route::mac_card::at_screen()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// The first and the longest wait between two looks at a port the engine needs that another
/// program holds.
pub(super) const PORT_WAIT: (Duration, Duration) =
    (Duration::from_secs(1), Duration::from_secs(30));

/// The ports on `address` the engine cannot go without: its AES70 port, and the web and
/// WebSocket ports when they were asked for (one not asked for that is taken is done without,
/// as `bind_and_report` does).
pub(super) fn needed_ports(run: &Run, address: Ipv4Addr) -> Vec<SocketAddr> {
    let mut ports = vec![SocketAddr::from((address, run.port))];
    ports.extend(
        run.web_port()
            .filter(|_| !run.web_is_default())
            .map(|p| SocketAddr::from((address, p))),
    );
    ports.extend(run.ws_port.map(|p| SocketAddr::from((address, p))));
    ports
}

/// The first of `ports` that another program holds now (a bind says it is in use). Port 0
/// is never held.
pub(super) fn taken_port(ports: &[SocketAddr]) -> Option<SocketAddr> {
    ports.iter().copied().filter(|a| a.port() != 0).find(|a| {
        matches!(std::net::TcpListener::bind(a), Err(e) if e.kind() == std::io::ErrorKind::AddrInUse)
    })
}

/// The wait after `wait`: twice it, to the longest.
pub(super) fn next_port_wait(wait: Duration) -> Duration {
    (wait * 2).min(PORT_WAIT.1)
}

/// Waits while another program holds a port the engine needs (another Anyway Route, of another
/// user of this Mac, say), rather than ending: under launchd an engine that ended would be
/// started again every 2 s, its start written to the log each time. Said once when the port is
/// taken and once when it is free; looked at again after 1 s, then after waits doubling to
/// 30 s. False when a stop is asked meanwhile.
///
/// `at_screen` (macOS: whether this user is at the Mac's screen) makes the next look come at
/// once, and the waits start over, when this user comes back to the screen: the engine that
/// held the port (another user's, now in the background) lets it go then. `resting` is told
/// when the wait starts (the watchdog judges nothing meanwhile).
pub(super) fn wait_for_ports(
    ports: &[SocketAddr],
    stop: &AtomicBool,
    say: &mut dyn FnMut(Line),
    at_screen: &dyn Fn() -> Option<bool>,
    resting: &dyn Fn(),
) -> bool {
    let mut wait = PORT_WAIT.0;
    let mut said = None;
    let mut seen = at_screen();
    while let Some(at) = taken_port(ports) {
        if said.is_none() {
            resting();
        }
        if said != Some(at) {
            say(entry!(
                Warn,
                Network,
                "{} is in use by another program (another Anyway Route, perhaps of another user of this Mac): waiting for it, and looking again every 30 s at most",
                at
            ));
            said = Some(at);
        }
        let until = std::time::Instant::now() + wait;
        let mut back = false;
        while std::time::Instant::now() < until && !back {
            if stop.load(Ordering::SeqCst) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
            let now = at_screen();
            back = now == Some(true) && seen != Some(true);
            seen = now;
        }
        wait = if back {
            PORT_WAIT.0
        } else {
            next_port_wait(wait)
        };
    }
    if let Some(at) = said {
        say(entry!(Info, Network, "{} is free: starting", at));
    }
    true
}

/// `anyway-route card-version`: the driver's version, read on a thread of its own so that a
/// Core Audio that does not answer (restarting) cannot hold the installer up.
#[cfg(target_os = "macos")]
#[allow(clippy::print_stdout)] // Not the engine.
pub(super) fn card_version() -> ExitCode {
    use anyway_route::mac_card::{driver, Driver, LAYOUT};
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("anyway-card-version".into())
        .spawn(move || {
            let _ = tx.send(driver());
        });
    match rx.recv_timeout(Duration::from_secs(3)) {
        Ok(Driver::Serves(words)) => {
            println!(
                "Anyway Card driver: {words}: the one this program is built for (layout {LAYOUT})"
            );
            ExitCode::SUCCESS
        }
        Ok(Driver::Other(words)) => {
            println!("Anyway Card driver: {words}: not the one this program is built for (layout {LAYOUT}): {}", anyway_route::mac_card::driver_advice(&words));
            ExitCode::from(1)
        }
        Ok(Driver::Unread(why)) => {
            println!("Anyway Card driver: not read: {why}");
            ExitCode::from(2)
        }
        Err(_) => {
            println!("Anyway Card driver: not read: Core Audio did not answer within 3 s");
            ExitCode::from(2)
        }
    }
}
