// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The listeners: AES70, the page, and what DNS-SD announces of them.

use super::*;

/// A running AES70 server.
pub(super) type Running = Pin<Box<dyn Future<Output = std::io::Result<()>> + Send>>;

/// Keeps the AES70 server up: when it ends by itself the audio goes on, a line says so, and it
/// is served again every `retry` on the same address until it listens, which is said too. Ends
/// when `stop` is set; its caller aborts it at shutdown.
pub(super) async fn keep_serving<F, Fut>(
    mut running: Running,
    mut start: F,
    say: impl Fn(Line),
    stop: Arc<AtomicBool>,
    addr: String,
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
            Ok(()) => "".into(),
            Err(e) => entry!(Error, Control, ": {}", line::other(e)),
        };
        say(entry!(
            Error,
            Control,
            "the AES70 server stopped{}; the audio goes on; serving again every {} s",
            why,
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
                    say(entry!(
                        Info,
                        Control,
                        "the AES70 server is back on {}",
                        line::name(&addr)
                    ));
                    break r;
                }
                Err(e) if !failure_said => {
                    failure_said = true;
                    say(entry!(
                        Error,
                        Control,
                        "the AES70 server cannot listen on {} yet: {}",
                        line::name(&addr),
                        line::other(e)
                    ));
                }
                Err(_) => {}
            }
        };
    }
}

/// Where the AES70 server listens: OCP.1 over TCP, and the web listener unless `--no-web`.
#[derive(Clone)]
pub(super) struct Listening {
    pub(super) tcp: SocketAddr,
    pub(super) web: Option<(SocketAddr, WebOptions)>,
    /// The web port was not asked for (`--web`): when it cannot be bound, the engine goes on
    /// without it.
    pub(super) web_optional: bool,
    /// The device core's WebSocket listener (`--ws-port`).
    pub(super) core_web: Option<SocketAddr>,
    /// Its port was not asked for: when it cannot be bound, the engine goes on without it.
    pub(super) core_web_optional: bool,
    /// The hosts of the --allow-page origins: its stateless rule lets in any page of the local
    /// network, and these too.
    pub(super) core_web_hosts: Vec<String>,
    /// Where the routing page is: on the web listener, nowhere, or on another machine.
    pub(super) page: Page,
    /// The engine's levels, which each server started serves in turn.
    pub(super) levels: Arc<LevelHub>,
}

impl Listening {
    /// What `cannot listen on` names.
    pub(super) fn shown(&self) -> String {
        let mut all = vec![self.tcp.to_string()];
        all.extend(self.web.as_ref().map(|(web, _)| web.to_string()));
        all.extend(self.core_web.map(|a| a.to_string()));
        match all.len() {
            1 => all.remove(0),
            _ => {
                let last = all.pop().unwrap_or_default();
                format!("{} and {last}", all.join(", "))
            }
        }
    }
}

/// The addresses the server got (a port 0 asked for is the system's choice).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Bound {
    pub(super) tcp: SocketAddr,
    pub(super) web: Option<SocketAddr>,
    /// The device core's WebSocket listener.
    pub(super) core_web: Option<SocketAddr>,
    /// The web listener serves the routing page (not with `--no-page` or `--page-at`).
    pub(super) page_here: bool,
}

/// The page's address for the web listener bound at `web`: the address and the port it is
/// bound to (with `--web 0`, the port the system gave). Empty for none, and when it is bound
/// to every interface (`--interface 0.0.0.0`): which address reaches it is not known.
pub(super) fn page_url(web: Option<SocketAddr>) -> String {
    web.filter(|w| !w.ip().is_unspecified())
        .map(|w| format!("http://{w}/"))
        .unwrap_or_default()
}

/// The addresses the web listener bound on `address` answers on: that one, or with
/// `--interface 0.0.0.0` the unspecified address (which [`page::page_at_is_here`] reads as
/// every interface, all of loopback included) and each of the machine's own.
pub(super) fn web_addresses(address: Ipv4Addr) -> Vec<IpAddr> {
    if !address.is_unspecified() {
        return vec![IpAddr::V4(address)];
    }
    [
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V4(Ipv4Addr::LOCALHOST),
    ]
    .into_iter()
    .chain(
        anyway_stream::net::interfaces()
            .into_iter()
            .map(|(_, a)| IpAddr::V4(a)),
    )
    .collect()
}

/// Why `--page-at <url>` is refused when it names this engine's own web listener
/// ([`page::page_at_is_here`]): the page there would be the one that sends the browser there.
pub(super) fn page_at_here(url: &str) -> String {
    format!(
        "--page-at {url} is this engine's own address: the page there would only send the \
         browser to itself, for ever. Name the machine that serves the page, or leave \
         --page-at out (this engine then serves its own; --no-page serves none)"
    )
}

/// The extension's WebURL: where this engine's page is. Its own address as bound
/// ([`page_url`]) when it serves the page; the address given when another machine does
/// (`--page-at`); empty when it has none (`--no-page`).
pub(super) fn web_url(web: Option<SocketAddr>, page: &Page) -> String {
    match page {
        Page::Here => page_url(web),
        Page::None => String::new(),
        Page::At(url) => url.clone(),
    }
}

/// The listing of the sends the RAVENNA way, or why there is none (a line to say once). None
/// with `--no-announce`, which announces nothing on multicast DNS, and with `--discovery sap`,
/// which keeps the engine off multicast DNS altogether. On `shared`, the engine's own
/// multicast DNS; on loopback, which that one leaves out, on one of its own on loopback only.
/// None on every interface (`--interface 0.0.0.0`): the describe server listens on one address,
/// and a listing on every interface would point at it from interfaces it does not serve.
pub(super) fn listing_for(
    no_announce: bool,
    discovery: DiscoveryArg,
    address: Ipv4Addr,
    shared: Option<nmos::Mdns>,
) -> Result<anyway_route::listing::Listing, Line> {
    use anyway_route::listing::Listing;
    const SAP_ONLY: &str = "sends are announced over SAP only, not listed the RAVENNA way";
    if no_announce {
        return Err(entry!(Info, Discovery, "{} (--no-announce)", SAP_ONLY));
    }
    if discovery == DiscoveryArg::Sap {
        return Err(entry!(Info, Discovery, "{} (--discovery sap)", SAP_ONLY));
    }
    if address.is_unspecified() {
        return Err(entry!(
            Info,
            Discovery,
            "{}: the engine is on every interface (--interface 0.0.0.0), and a description \
             is served from one address; give the interface to list them",
            SAP_ONLY
        ));
    }
    let listing = if address.is_loopback() {
        Listing::start(address)
    } else {
        match shared {
            Some(mdns) => Listing::start_with(address, mdns),
            None => {
                return Err(entry!(
                    Warn,
                    Discovery,
                    "{}: multicast DNS did not start",
                    SAP_ONLY
                ))
            }
        }
    };
    listing.map_err(|e| entry!(Warn, Discovery, "{}: {}", SAP_ONLY, line::other(e)))
}

/// The device core's TXT keys of this engine: its device ID and capability bits as
/// GetDeviceInfo gives them, its state bits, its firmware version (`major.minor.build`) and the number of its place.
pub(super) fn anyway_keys(core: &anyway_route::core::core::Core) -> dnssd::AnywayKeys {
    let identity = core.identity();
    let (caps, state) = (identity.caps, core.state_bits());
    let mut keys = dnssd::AnywayKeys::new(identity.aid, caps, state, control::firmware());
    // Not written while it is 0: a computer whose place nobody took announces what it did before.
    // A silent one has no place on the network: another has it.
    if !core.is_silent_place() {
        keys.place = core.place().number;
    }
    keys
}

/// How often the interface the engine serves on is read again for the control network object
/// (its link and its speed can change while the address stays).
pub(super) const CONTROL_INTERFACE_MS: u64 = 10_000;

/// The interface the OCP.1 listener at `tcp` is bound to, for the control network object, read
/// from the system now (`control_net::read`); none for a listener on an IPv6 address.
pub(super) fn control_interfaces(
    tcp: SocketAddr,
) -> Vec<anyway_route::core::control::face::SystemInterface> {
    match tcp.ip().to_canonical() {
        std::net::IpAddr::V4(address) => control_net::read(address, host_name().as_deref()),
        std::net::IpAddr::V6(_) => Vec::new(),
    }
}

/// `GET /listen/<origin>/<session>?channels=1,2` on the page's listener: one of the engine's own
/// sends as a WAV without an end, for the page's `<audio>` (anyway-route's `listen`).
///
/// And `GET /listen/system.anyway`, the system file ([`places::system_file`]): the listener has one
/// source of answers made when they are asked for. Its page alone may read it (no other origin is let
/// in), and it holds nothing that a controller cannot read over AES70.
pub(super) fn listen_source(
    listen: Arc<anyway_route::listen::Listen>,
    (core, clock, places): (Shared, Clock, Option<PathBuf>),
) -> StreamSource {
    use anyway_route::listen::{Refused, LISTEN_EVERY};
    StreamSource::new("/listen/", move |rest| {
        if rest == places::SYSTEM_FILE {
            return places::system_file(&core, clock, places.as_deref())
                .ok_or(StreamRefused::NotFound);
        }
        match listen.open(rest) {
            Ok(mut ear) => Ok(Streamed::new("audio/wav", LISTEN_EVERY, move |out| {
                ear.fill(out)
            })),
            Err(Refused::NotHere) => Err(StreamRefused::NotFound),
            Err(why @ Refused::Busy) => Err(StreamRefused::Busy(why.said())),
            Err(why @ Refused::NoRoom) => Err(StreamRefused::NoRoom(why.said())),
        }
    })
}

/// Builds the control face and serves it; the engine's notices go to it through `slot`. With
/// `dnssd`, the server's listeners are announced while it runs.
pub(super) async fn start_server(
    core: &Shared,
    clock: Clock,
    listening: &Listening,
    slot: &NotifySlot,
    dnssd: Option<&dnssd::Dnssd>,
) -> std::io::Result<(Running, Bound)> {
    // Identify shows the name on a screen where the engine serves its page (lane C).
    lock(core).set_shows_screen(listening.web.is_some());
    let face = control::build(core.clone(), Arc::new(move || clock.now()))
        .with_levels(Box::new(LevelReader::new(listening.levels.clone())))
        .with_refused(|said| {
            let line = Line::from(format!("AES70: {said}"))
                .of(Area::Control)
                .at(Level::Warn);
            output::line(To::Err, line.to_string());
            if let Some(log) = journal::log() {
                log.say(line);
            }
        });
    let sdp_core = core.clone();
    let sdp = SdpSource::new(move |endpoint| control::send_sdp(&sdp_core, endpoint));
    let listen = control::Listen {
        tcp: listening.tcp,
        web: listening.web.clone(),
        core_web: listening.core_web.map(|addr| {
            let options = WebOptions::device_core().with_sdp(sdp);
            let options = listening
                .core_web_hosts
                .iter()
                .fold(options, |o, host| o.allow_host(host));
            (addr, options)
        }),
    };
    let served = control::serve_on(face, listen).await?;
    // The web listeners in the order given: the page's, then the device core's.
    let mut webs = served
        .server
        .bound()
        .iter()
        .filter(|b| b.kind == ListenerKind::WebSocket)
        .map(|b| b.addr);
    let web = listening.web.as_ref().and_then(|_| webs.next());
    let core_web = listening.core_web.and_then(|_| webs.next());
    let bound = Bound {
        tcp: served.server.local_addr(),
        web,
        core_web,
        page_here: listening.page == Page::Here,
    };
    // The extension's WebURL: the page's address as bound. Set again at each start: a server
    // started again after it stopped may be bound to another port (--web 0), and the sessions
    // that could have been told of it ended with the server that stopped.
    // The control network object's: the OCP.1 port as bound and the interface it is on (read
    // here, outside the core's lock, and again every CONTROL_INTERFACE_MS while the engine
    // runs); its service name comes once the engine is announced.
    let interfaces = control_interfaces(bound.tcp);
    {
        let mut core = lock(core);
        core.set_web_url(web_url(bound.web, &listening.page));
        core.set_control_port(bound.tcp.port());
        core.set_control_interfaces(interfaces);
    }
    *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(served.notify);
    // The OCP.1 TCP listener and the device core's WebSocket listener; the page's WebSocket is
    // for the engines' own pages and is not announced.
    let listeners: Vec<dnssd::Listener> = std::iter::once(dnssd::Listener::tcp(bound.tcp))
        .chain(bound.core_web.map(|a| dnssd::Listener::websocket(a, None)))
        .collect();
    let names_core = core.clone();
    let keys_core = core.clone();
    let refused_core = core.clone();
    let named_core = core.clone();
    let announcement = dnssd.map(|d| {
        d.announce(
            &listeners,
            move || {
                let name = lock(&names_core).patch().name.clone();
                (name, control::MODEL.to_string())
            },
            move || anyway_keys(&lock(&keys_core)),
            move |why| lock(&refused_core).keys_refused(clock.now().1, why),
            // The control network object's service name: the name announced, as renamed.
            move |name| lock(&named_core).set_control_service_name(name),
        )
    });
    let run = served.server.run();
    Ok((
        Box::pin(async move {
            let ended = run.await;
            // Withdrawn when the server stops, or when this is dropped at shutdown.
            drop(announcement);
            ended
        }),
        bound,
    ))
}

/// The anyway.local election (see `claim`), when this engine announces itself by DNS-SD and
/// serves the page: it stands when it serves the page on port 8080 of one address, and watches
/// only otherwise (an engine that serves no page, `--no-page` or `--page-at`, never stands: the
/// name is a page's). `held` is told whether the name is held by an engine (this one, or a holder
/// found) each time that changes. None without DNS-SD or the page.
pub(super) fn stand_for_anyway_local(
    core: &Shared,
    clock: Clock,
    dnssd: Option<&dnssd::Dnssd>,
    listening: &Listening,
    held: Box<dyn Fn(bool) + Send>,
) -> Option<claim::net::Claimer> {
    use anyway_control_discovery::net::anyway_dns::driver::{InterfaceChoice, Mdns, MdnsConfig};
    use anyway_control_discovery::net::anyway_dns::Name;
    let dnssd = dnssd?;
    let (web, _) = listening.web.as_ref()?;
    // Standing needs port 8080 of one IPv4 address; otherwise the thread only watches for a
    // holder (whose page may open this engine).
    let address = match web.ip() {
        std::net::IpAddr::V4(a)
            if web.port() == claim::PORT && !a.is_unspecified() && listening.page == Page::Here =>
        {
            Some(a)
        }
        _ => None,
    };
    let name_core = core.clone();
    let say_core = core.clone();
    Some(claim::net::start(claim::net::Setup {
        main: dnssd.engine.mdns().clone(),
        stand: address.is_some(),
        start_claim: Box::new(move || {
            let address = address.ok_or_else(|| std::io::Error::other("not standing"))?;
            let mut config = MdnsConfig::default();
            config.host = Some(Name::new(claim::NAME).map_err(std::io::Error::other)?);
            config.interfaces = InterfaceChoice::Addresses(vec![address]);
            Mdns::start(config)
        }),
        name: Box::new(move || lock(&name_core).patch().name.clone()),
        say: Box::new(move |line| lock(&say_core).say(clock.now().1, 0, line)),
        held,
        port: claim::PORT,
    }))
}

/// Where the engine's "notices wait" goes: the AES70 server serving now.
pub(super) type NotifySlot = Arc<Mutex<Option<Box<dyn Fn() + Send>>>>;

/// Binds the AES70 server and says what is said at start, to `out` and `err`: the device
/// lines, then (once the address is known) the patch file and address lines, then the history
/// made so far; a patch that could not be read goes to `err` first. When the bind fails, the
/// same is said without the address lines, and then the failure is returned: the history is
/// never lost to it. Returns the server, the last history sequence number said, and the
/// addresses bound.
///
/// A web port not asked for (`listening.web_optional`) that cannot be bound is said, and the
/// server is bound without it; `listening` is left so, for the restarts.
#[allow(clippy::too_many_arguments)]
pub(super) async fn bind_and_report(
    core: &Shared,
    clock: Clock,
    listening: &mut Listening,
    path: &std::path::Path,
    mut described: Vec<Line>,
    (slot, dnssd): (&NotifySlot, Option<&dnssd::Dnssd>),
    host: Option<&str>,
    (out, err): (&mut dyn std::io::Write, &mut dyn std::io::Write),
) -> Result<(Running, u64, Bound), Line> {
    let mut bound = start_server(core, clock, listening, slot, dnssd).await;
    if bound.is_err() && listening.core_web_optional {
        if let Some(core_web) = listening.core_web {
            let without = Listening {
                core_web: None,
                ..listening.clone()
            };
            let again = start_server(core, clock, &without, slot, dnssd).await;
            if again.is_ok() {
                // Without it, the rest binds: its port was the one in the way.
                described.push(entry!(
                    Warn, Control,
                    "AES70 over WebSocket: port {} of {} is taken, so the device core's WebSocket is not served (--ws-port <port> to choose another)",
                    core_web.port(),
                    core_web.ip()
                ));
                *listening = without;
                bound = again;
            }
        }
    }
    if bound.is_err() && listening.web_optional {
        if let Some((web, _)) = listening.web.clone() {
            let without = Listening {
                web: None,
                ..listening.clone()
            };
            let again = start_server(core, clock, &without, slot, dnssd).await;
            if again.is_ok() {
                // TCP alone binds: the web port was the one in the way.
                described.push(entry!(
                    Warn, Control,
                    "web: port {} of {} is taken, so the routing page is not served (--web <port> to choose another, --no-web to say none)",
                    web.port(),
                    web.ip()
                ));
                *listening = without;
                bound = again;
            }
        }
    }
    if let Ok((_, local)) = &bound {
        described.extend(describe_lines(core, path, *local, host));
    }
    let report = start_report(core, described);
    for line in &report.stderr {
        let _ = writeln!(err, "{line}");
    }
    for line in &report.stdout {
        let _ = writeln!(out, "{line}");
    }
    match bound {
        Ok((server, local)) => Ok((server, report.seen, local)),
        Err(e) => {
            let (shown, e) = (line::name(listening.shown()), line::other(e));
            Err(entry!(Error, Control, "cannot listen on {}: {}", shown, e))
        }
    }
}
