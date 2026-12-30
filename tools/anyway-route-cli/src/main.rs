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
use anyway_control_net::web::{OriginList, SdpSource, WebOptions};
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
mod control_net;
mod dante;
mod dnssd;
#[cfg(target_os = "linux")]
mod firewall;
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
const SOURCE: &str = source_url!();

#[derive(Parser)]
#[command(
    name = "anyway-route",
    version,
    about = "Receives and sends AES67 streams as an AES70 controller patches them",
    after_help = concat!(
        "Anyway Route is part of Anyway Audio, and also runs as `anyway route ...` where the\n",
        "`anyway` command is installed.\n\n",
        "Anyway Route is free software under AGPL-3.0-or-later. Its source: ",
        source_url!()
    )
)]
struct Cli {
    /// None: `run` with every option at its default (the program started with no arguments).
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Runs the engine and its AES70 server until Ctrl-C (what the program does when given no
    /// command)
    Run(Box<Run>),
    /// Lists the output and input devices
    Devices,
    /// Prints the link a phone pairs with, and its QR code, for the Anyway app to scan: the
    /// engine's name and the addresses its AES70 listener is reached at (the routing page shows
    /// the same code)
    Pair(Pair),
    /// Makes one text file about a fault: the program's log, the patch, the computer, with codes in
    /// place of names and addresses. Works when no engine runs. Nothing is sent
    Report(report::Report),
    /// Says which version runs, and, when a newer one is installed and ready, the command that
    /// changes over to it
    Status,
}

#[derive(Args)]
struct Pair {
    /// The interface the engine runs on, as `run --interface` takes it (`auto`: the one the
    /// program would choose)
    #[arg(long, value_parser = interface::parse, default_value = "auto")]
    interface: InterfaceArg,
    /// The AES70 port, as `run --port` (49152 to 65535)
    #[arg(long, default_value_t = 65000, value_parser = clap::value_parser!(u16).range(49152..))]
    port: u16,
    /// The engine's name [default: the patch file's, else the program's model name]
    #[arg(long)]
    name: Option<String>,
    /// The patch file the name is read from, as `run --patch`
    #[arg(long, conflicts_with = "state_dir")]
    patch: Option<PathBuf>,
    /// The engine's state folder the name is read from, as `run --state-dir`
    #[arg(long, value_name = "DIR")]
    state_dir: Option<PathBuf>,
    /// Print only the link, no code
    #[arg(long)]
    link_only: bool,
    /// Draw the code for a terminal with a light ground (by default it is drawn for a dark one)
    #[arg(long)]
    invert: bool,
}

/// `--card`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum CardArg {
    Device,
    Virtual,
    Null,
}

/// `--discovery`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
enum DiscoveryArg {
    /// SAP and RAVENNA (multicast DNS), as always.
    #[default]
    All,
    /// SAP only; nothing on multicast DNS.
    Sap,
}

/// `--profile`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
enum ProfileArg {
    /// A computer: up to 32 streams played and 16 sent, 1,024 devices listed.
    #[default]
    Ordinary,
    /// A device with little memory: up to 8 streams played and 4 sent, 128 devices listed.
    Small,
}

impl ProfileArg {
    fn profile(self) -> Profile {
        match self {
            ProfileArg::Ordinary => Profile::Ordinary,
            ProfileArg::Small => Profile::Small,
        }
    }
}

/// `--kind`: what kind of engine this is for the Dante output blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
enum KindArg {
    /// An engine on a Pi or a small device.
    Node,
    /// An engine on a PC.
    Conductor,
}

/// The kind of engine: as `--kind` says, else a conductor on macOS and Windows, and on Linux on
/// x86_64 with the ordinary profile; a node otherwise (CALL).
fn engine_kind(
    given: Option<KindArg>,
    profile: ProfileArg,
) -> anyway_route::core::dante::document::Kind {
    use anyway_route::core::dante::document::Kind;
    match given {
        Some(KindArg::Node) => Kind::Node,
        Some(KindArg::Conductor) => Kind::Conductor,
        None if cfg!(any(target_os = "macos", target_os = "windows")) => Kind::Conductor,
        None if cfg!(all(target_os = "linux", target_arch = "x86_64"))
            && profile == ProfileArg::Ordinary =>
        {
            Kind::Conductor
        }
        None => Kind::Node,
    }
}

/// `--ptp`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
enum PtpArg {
    /// PTP where a stream or a send names it, with packet-timed fallback (`PtpPolicy::Auto`).
    #[default]
    Auto,
    /// No PTP at all (`PtpPolicy::Never`).
    Never,
}

impl CardArg {
    fn kind(self) -> Option<CardKind> {
        match self {
            CardArg::Device => None,
            CardArg::Virtual => Some(CardKind::Virtual),
            CardArg::Null => Some(CardKind::Null),
        }
    }
}

#[derive(Args)]
struct Run {
    /// The network interface that carries the audio, by its IPv4 address or its name (as the
    /// system lists it: `eth0`, `en0`, `Ethernet`); AES70 listens on it too. By name, the
    /// engine takes the interface's address and follows it when it changes (a DHCP renewal, a
    /// link-local fallback), starting again on the new one. `auto` (the default): the program
    /// chooses one at start (a wired one first, then the one the default route leaves by; one with
    /// only a link-local address last; never a container's, a VPN's or loopback), says which, and
    /// follows it by its name
    #[arg(long, value_parser = interface::parse, default_value = "auto")]
    interface: InterfaceArg,
    /// At start, wait this long for the --interface address to be there (a machine starting
    /// before its network), saying so once, instead of failing at once; then the program ends
    /// with an error, for a supervisor to start it again. Not given: wait with no end, looking
    /// at longer and longer intervals (up to 10 s), and start the moment the address is there.
    /// 0: do not wait
    #[arg(long, value_name = "SECONDS")]
    wait_interface: Option<u64>,
    /// For tests: the machine's interfaces are read from this file (a name and an IPv4 address
    /// on each line), read again at each look, in place of the system's list.
    #[arg(long, value_name = "FILE", hide = true)]
    interfaces_from: Option<PathBuf>,
    /// End the program (status 70) when the engine's pass, or the loop that serves AES70, has
    /// not gone round for this long, so that a supervisor starts it again. 0: no watchdog
    #[arg(long, value_name = "SECONDS", default_value_t = 30)]
    watchdog: u64,
    /// End the program (status 70) also when the sound card's thread has stood still for this long
    /// (5 at least), so that a supervisor starts it again. After 3 such ends it goes on without, and
    /// an alert says so, until the sound has gone well for 10 minutes. 0: never
    #[arg(long, value_name = "SECONDS", default_value_t = 0)]
    watchdog_sound: u64,
    /// The address of the network interface a subscription's second path (SMPTE ST 2022-7)
    /// comes in on, normally on a second network; the --interface address when not given. Not
    /// saved: only for this run
    #[arg(long)]
    second_interface: Option<Ipv4Addr>,
    /// Part of the sound device's name; the patch's device when not given, and saved to the
    /// patch when it differs (the default output when neither names one)
    #[arg(long)]
    device: Option<String>,
    /// Part of the sound input device's name, which the sends are fed from; the patch's input
    /// device when not given, and saved to the patch when it differs (the default input when
    /// neither names one)
    #[arg(long)]
    input_device: Option<String>,
    /// The sound card: `device` (the hardware device: --device and --input-device; its outputs
    /// and inputs are fixed), `virtual` (the system's virtual sound card, whose outputs and
    /// inputs are set on the routing page: PipeWire's on Linux, built with the feature
    /// `pipewire`), or `null` (a virtual card in the engine alone: nothing on the machine hears
    /// it and its inputs are silence; streams are still received and sent, for routing on a
    /// machine with no sound). The patch's when not given, and saved to the patch when it
    /// differs (`device` when neither says)
    #[arg(long, value_enum)]
    card: Option<CardArg>,
    /// Play on none of this computer's own sound outputs: the speakers and the others are not in
    /// the matrix, and what is routed to them stays routed, silent. Not saved: only for this run
    #[arg(long)]
    no_speakers: bool,
    /// Send on a network that is not wired (Wi-Fi, or a link whose kind is not known), on the
    /// engine's own clock, marked high latency. Not saved: only for this run
    #[arg(long)]
    send_on_wifi: bool,
    /// Time the sends by the engine's own clock, not by PTP; no PTP clock is served. Not
    /// saved: only for this run
    #[arg(long)]
    send_own_clock: bool,
    /// PTP domain: the sends are timed in it, and a received stream that names traceable time
    /// and no domain. Not saved: only for this run
    #[arg(long, visible_alias = "ptp-domain", default_value_t = 0)]
    domain: u8,
    /// Only follow PTP: never serve time, even when sending and no master is heard. Not
    /// saved: only for this run
    #[arg(long)]
    no_serve: bool,
    /// `auto`: PTP where a stream or a send names it, with packet-timed fallback, as always.
    /// `never`: no PTP at all: no PTP clock is started, so nothing is sent to UDP 319 or 320;
    /// every stream is timed by its own packets, and the sends by the engine's own clock (as
    /// --send-own-clock). For a phone, or a test beside a network whose clocks must not be
    /// touched. Not saved: only for this run
    #[arg(long, value_enum, default_value_t = PtpArg::Auto)]
    ptp: PtpArg,
    /// Opt-in step guard, in milliseconds (1 to 3600000): a step of the PTP leader's time
    /// beyond it, while the leader stays the same, is not followed; the engine keeps its old
    /// time and raises the step_held alert until the step is accepted (or the engine starts
    /// again). Off by default, since a real leader's step must be followed (SMPTE ER 1009
    /// 5.12). Not saved: only for this run
    #[arg(long, value_name = "MS", value_parser = clap::value_parser!(u32).range(1..=3_600_000))]
    ptp_max_step: Option<u32>,
    /// PTP by address, for a network that passes no multicast: follow the clock at this address, in
    /// the engine's domain (--domain); up to 8 times, for a choice of clocks. It must serve by
    /// address (IEEE 1588-2019 16.1), and UDP 319 and 320 be open to and from it. The engine then
    /// neither hears nor sends PTP multicast there and gives no time to others, whatever its clock
    /// role; no other PTP program may run on this machine. Not saved: only for this run
    #[arg(long, value_name = "ADDR", conflicts_with = "ptp_unicast_serve")]
    ptp_unicast_leader: Vec<IpAddr>,
    /// PTP by address: while the engine's clock leads, machines on its own subnet that ask by address
    /// get its time (up to 64), beside its multicast. Not saved: only for this run
    #[arg(long, conflicts_with = "no_serve")]
    ptp_unicast_serve: bool,
    /// With --ptp-unicast-serve: serve the machine at this address too, beyond the engine's own
    /// subnet; up to 32 times
    #[arg(long, value_name = "ADDR", requires = "ptp_unicast_serve")]
    ptp_unicast_client: Vec<IpAddr>,
    /// The patch file (the default place for this system when not given)
    #[arg(long, conflicts_with = "state_dir")]
    patch: Option<PathBuf>,
    /// The folder for the engine's state: the patch file (`patch.toml`), its previous copy and
    /// its lock. In place of --patch
    #[arg(long, value_name = "DIR")]
    state_dir: Option<PathBuf>,
    /// The folder for the program's log (`patch.engine.log`, named after the patch file), a RAM disk
    /// on a small device, say [default: beside the patch file; none with --read-only or --pinned]
    #[arg(long, value_name = "DIR")]
    log_dir: Option<PathBuf>,
    /// Write nothing beside the patch file: changes are made and used, but kept in memory only,
    /// and lost at a restart (said on the page as an alert)
    #[arg(long, conflicts_with = "pinned")]
    read_only: bool,
    /// The patch file decides: changes from controllers are refused (answered Locked), and
    /// nothing is written beside it. The file must be there
    #[arg(long)]
    pinned: bool,
    /// The AES70 port (OCP.1 over TCP; 49152 to 65535)
    #[arg(long, default_value_t = DEFAULT_PORT)]
    port: u16,
    /// Serve the routing page, and AES70 over WebSocket, on this port of the --interface
    /// address (to the local network only) [default: 8080; taken, the engine goes on without
    /// the page]
    #[arg(long, conflicts_with = "no_web")]
    web: Option<u16>,
    /// Serve no routing page, and no AES70 over WebSocket for the engines' own pages
    #[arg(long)]
    no_web: bool,
    /// Serve AES70 over WebSocket for every controller (the device core's listener, announced
    /// as `_ocaws._tcp`) on this port of the --interface address (to the local network only)
    /// [default: 65001; taken, the engine goes on without it; 49152 to 65535]
    #[arg(long, value_name = "PORT")]
    ws_port: Option<u16>,
    /// Serve the routing page's files from this folder (read once, at start), not the page
    /// built into the program
    #[arg(long, conflicts_with = "no_web")]
    page: Option<PathBuf>,
    /// Serve no routing page: the web port carries only AES70 over WebSocket, for the pages
    /// other engines serve (a small device: a bigger machine serves the page for it)
    #[arg(long, conflicts_with_all = ["no_web", "page"])]
    no_page: bool,
    /// The routing page is served by another machine, at this address (`http://host[:port]/`):
    /// this engine serves none (as with --no-page), answers its own address with a link
    /// there, and lets that page open its WebSocket. Not this engine's own address. Not saved:
    /// only for this run
    #[arg(long, value_name = "URL", value_parser = page_at_arg, conflicts_with_all = ["no_web", "page"])]
    page_at: Option<String>,
    /// Also let this page's origin (`http://host[:port]`) open the WebSocket, as an engine's
    /// page found by DNS-SD would: for a page DNS-SD does not find (on loopback, say, or with
    /// --no-announce). May be given more than once. Not saved: only for this run
    #[arg(long, value_name = "ORIGIN", value_parser = allowed_page, conflicts_with = "no_web")]
    allow_page: Vec<String>,
    /// Serve the engine's metrics in the Prometheus text format at /metrics on this port of the
    /// --interface address: read-only, to the local network only. Not served when not given
    #[arg(long, value_name = "PORT")]
    metrics: Option<u16>,
    /// Also give the stream names and the PTP leader's clock identity in the metrics (left out
    /// by default: they may carry private names and hardware addresses)
    #[arg(long, requires = "metrics")]
    metrics_names: bool,
    /// Serve the engine as an AMWA NMOS node on this port of the --interface address (3212
    /// when no port is given): the IS-04 v1.3 Node API, registration with an NMOS registry
    /// (found by multicast DNS, or given with --nmos-registry), peer-to-peer advertisement
    /// while none is found. Off unless given. No TLS and no authorization: to the local
    /// network only (see docs/nmos.md)
    #[arg(long, value_name = "PORT", num_args = 0..=1, default_missing_value = "3212")]
    nmos: Option<u16>,
    /// Let NMOS controllers and registries on this prefix (a.b.c.d/len) in, beyond loopback
    /// and the local subnets. May be given more than once
    #[arg(long, value_name = "PREFIX", requires = "nmos", value_parser = nmos::parse_prefix)]
    nmos_allow: Vec<anyway_control_net::device::IpPrefix>,
    /// Let the browser page of this origin (`http://host[:port]`) use the NMOS APIs; * lets
    /// every page in (warned at start). None by default: controllers that are not browsers are
    /// not affected. May be given more than once
    #[arg(long, value_name = "ORIGIN", requires = "nmos", value_parser = nmos::parse_origin)]
    nmos_allow_origin: Vec<String>,
    /// Register with the NMOS registry at this address (IP:PORT), before any found by DNS-SD.
    /// May be given more than once
    #[arg(long, value_name = "ADDRESS", requires = "nmos", value_parser = nmos::parse_registry)]
    nmos_registry: Vec<SocketAddr>,
    /// Also use NMOS registries that announce a development priority (pri 100 and over)
    #[arg(long, requires = "nmos")]
    nmos_dev: bool,
    /// Do not announce the engine by DNS-SD (multicast DNS), nor browse for the other AES70
    /// devices on the network (nor, with --nmos, for NMOS registries), and do not list its sends
    /// the RAVENNA way. Streams are still looked for, RAVENNA sessions included (see
    /// --discovery)
    #[arg(long)]
    no_announce: bool,
    /// How streams are looked for. `all`: SAP announcements, and RAVENNA sessions over multicast
    /// DNS. `sap`: SAP announcements only, and nothing on multicast DNS at all (UDP 5353 is
    /// never opened): no RAVENNA sessions found, no sends listed the RAVENNA way, no DNS-SD
    /// (as --no-announce), no NMOS registries looked for by DNS-SD. For a small or quiet
    /// network, and for tests. With --dns-server, which uses no multicast, it changes nothing
    /// but the DNS-SD and the listing
    #[arg(long, value_enum, default_value_t = DiscoveryArg::All)]
    discovery: DiscoveryArg,
    /// How much the engine holds. `small`, for a device with little memory: up to 8 streams
    /// played and 4 sent, 256 announcements and 128 devices, 6 controllers at once; what is
    /// past that is refused, with the number. Of a patch that has more, the first that fit
    /// run, and an alert names the others; the patch file is left as it is
    #[arg(long, value_enum, default_value_t = ProfileArg::Ordinary)]
    profile: ProfileArg,
    /// What kind of engine this is for the Dante output blocks: `node`, on a Pi or a small device,
    /// or `conductor`, on a PC [default: conductor on macOS, Windows and Linux on x86_64 with the
    /// ordinary profile; node otherwise]
    #[arg(long, value_enum)]
    kind: Option<KindArg>,
    /// The engine's name, for a new patch [default: the computer's name, as the default send's]
    #[arg(long)]
    name: Option<String>,
    /// Look for streams by asking this DNS server (ip:port), not with multicast
    #[arg(long, requires = "dns_domain")]
    dns_server: Option<SocketAddrV4>,
    /// The domain whose sessions the DNS server lists
    #[arg(long, requires = "dns_server")]
    dns_domain: Option<String>,
    /// The `--page` folder's files, once read.
    #[arg(skip)]
    page_loaded: std::cell::OnceCell<Result<page::Loaded, String>>,
    /// The page's files as served (with what the engine says of them, `/version.json`), once
    /// made.
    #[arg(skip)]
    page_served: std::cell::OnceCell<&'static [anyway_control_net::web::File]>,
}

/// Where the engine's routing page is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
enum Page {
    /// Served by this engine, on its web listener.
    #[default]
    Here,
    /// Nowhere this engine knows of (`--no-page`, or a program built without one): the web
    /// listener carries the WebSocket only.
    None,
    /// Served by another machine, at this address (`--page-at`).
    At(String),
}

/// The address given to --page-at, as [`page::page_at`] takes it (with a path).
fn page_at_arg(text: &str) -> Result<String, String> {
    page::page_at(text).map(|(url, _)| url)
}

/// An origin given to --allow-page, as the web listener's list takes it (`http://host[:port]`,
/// no path; anyway-control-net's `OriginList` rule).
fn allowed_page(text: &str) -> Result<String, String> {
    OriginList::new()
        .insert(text)
        .map(|_| text.to_string())
        .map_err(|e| format!("not an origin a page has (http://host[:port]): {e}"))
}

/// The host of an origin `--allow-page` took (`http://host[:port]`), as the device core's
/// listener allows a host: a name, an IPv4 literal, or an IPv6 literal in brackets.
fn origin_host(origin: &str) -> Option<String> {
    let rest = origin.strip_prefix("http://").unwrap_or(origin);
    let rest = rest.split('/').next()?;
    let host = if rest.starts_with('[') {
        &rest[..=rest.find(']')?]
    } else {
        rest.split(':').next()?
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// The lines said at start for the --allow-page origins: one each, with a warning when its
/// host is not of the local network by the web listener's `Host` rule.
fn allow_page_lines(allowed: &[String]) -> Vec<Line> {
    allowed
        .iter()
        .map(|o| {
            let o_marked = line::url(o);
            let line = entry!(
                Info,
                Control,
                "web: also letting in pages from {} (--allow-page)",
                o_marked
            );
            if dnssd::origin_host_is_local(o) {
                line
            } else {
                entry!(
                    Warn,
                    Control,
                    "{}; warning: its host is not on the local network, so a page served \
                     there (from the internet, say) can control this engine",
                    line
                )
            }
        })
        .collect()
}

/// The most origins of engine pages the web listener lets in: the known ones (`known_origins`,
/// three) and three forms (address, host, computer name) of each device the engine counts, so
/// that a page is not left out for want of room here.
const ORIGIN_LIMIT: usize = 3 + 3 * anyway_route::core::network::MAX_ENGINES_COUNTED;

/// The origins let in whatever DNS-SD finds, first in the list: `anyway.local` on port 8080
/// while it is `held` (by this engine, or by an engine found that announces itself as its
/// holder: the page under that name, served by that engine, opens this engine by address), and
/// this engine's own page by address and by the computer's name, on the port `web` is bound to.
fn known_origins(web: SocketAddr, host: Option<&str>, held: bool) -> Vec<String> {
    let mut known = Vec::new();
    if held {
        known.push(format!("http://{}:{}", claim::NAME, claim::PORT));
    }
    if !web.ip().is_unspecified() {
        known.push(format!("http://{web}"));
    }
    if let Some(host) = host {
        known.push(format!("http://{host}.local:{}", web.port()));
    }
    known
}

/// Sets the web listener's list of the pages let in: the known origins first, then those of the
/// engines found, in one `set_lossy`. Returns what is to be said: each origin left out, in
/// words (the list full, or not an origin), and each name skipped as not ASCII.
fn set_origins(list: &OriginList, known: &[String], found: &dnssd::Origins) -> Vec<Line> {
    let refused = list.set_lossy(known.iter().chain(&found.list));
    let mut said = Vec::new();
    let full: Vec<&str> = refused
        .iter()
        .filter(|r| r.list_full())
        .map(|r| r.text())
        .collect();
    if !full.is_empty() {
        said.push(entry!(
            Warn,
            Control,
            "web: the list of engine pages let in is full ({}); left out: {}",
            list.limit().unwrap_or(0),
            line::joined(full.iter().map(|o| line::url(*o)), ", ")
        ));
    }
    for r in refused.iter().filter(|r| !r.list_full()) {
        said.push(entry!(
            Warn,
            Control,
            "web: not an origin of a page, left out: \"{}\"",
            line::url(r.text())
        ));
    }
    for name in &found.skipped {
        said.push(entry!(
            Warn,
            Control,
            "web: a name that is not ASCII is left out (no IDNA conversion): {}",
            line::name(name)
        ));
    }
    for origin in &found.refused {
        said.push(entry!(
            Warn,
            Control,
            "{}{}",
            OFF_NETWORK,
            line::url(origin)
        ));
    }
    said
}

/// How a page found off the local network is said (then the origin, and whose).
const OFF_NETWORK: &str = "web: not on the local network, left out: ";

/// The web listener's list of the pages let in, kept from what it is built of: the port the
/// listener is bound to (set again when the server starts again), whether `anyway.local` is
/// held, and the origins DNS-SD found. Each change sets the list again (`set_origins`) and
/// returns what is to be said: a page off the local network once, the rest when it changes.
struct Admit {
    list: OriginList,
    host: Option<String>,
    web: Option<SocketAddr>,
    held: bool,
    /// The origins given to --allow-page, after the known ones.
    allowed: Vec<String>,
    found: dnssd::Origins,
    last: Vec<Line>,
    said_off_network: BTreeSet<String>,
}

impl Admit {
    fn new(list: OriginList, host: Option<String>, allowed: Vec<String>) -> Admit {
        Admit {
            list,
            host,
            allowed,
            web: None,
            held: false,
            found: dnssd::Origins::default(),
            last: Vec::new(),
            said_off_network: BTreeSet::new(),
        }
    }

    fn set_web(&mut self, web: Option<SocketAddr>) -> Vec<Line> {
        self.web = web;
        self.update()
    }

    fn set_anyway_local(&mut self, held: bool) -> Vec<Line> {
        self.held = held;
        self.update()
    }

    fn set_found(&mut self, found: dnssd::Origins) -> Vec<Line> {
        self.found = found;
        self.update()
    }

    fn update(&mut self) -> Vec<Line> {
        let mut known = self
            .web
            .map(|web| known_origins(web, self.host.as_deref(), self.held))
            .unwrap_or_default();
        known.extend(self.allowed.iter().cloned());
        let (off, rest): (Vec<Line>, Vec<Line>) = set_origins(&self.list, &known, &self.found)
            .into_iter()
            .partition(|l| l.starts_with(OFF_NETWORK));
        let mut said: Vec<Line> = off
            .into_iter()
            .filter(|l| self.said_off_network.insert(l.to_string()))
            .collect();
        if rest != self.last {
            said.splice(0..0, rest.iter().cloned());
            self.last = rest;
        }
        said
    }
}

fn lock_admit(admit: &Mutex<Admit>) -> std::sync::MutexGuard<'_, Admit> {
    admit.lock().unwrap_or_else(|p| p.into_inner())
}

/// The port the routing page is served on when `--web` does not say.
const DEFAULT_WEB_PORT: u16 = 8080;
/// The AES70 port `run` listens on when not told otherwise.
const DEFAULT_PORT: u16 = 65000;

/// Where the engine keeps its state, and what it may write there.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Storage {
    patch: PathBuf,
    /// Where the program's log goes, and beside it the count of ends for a silent sound
    /// (`patch.watchdog-sound`, with --log-dir whatever the patch file is called); None for none.
    log: Option<PathBuf>,
    mode: Mode,
}

impl Run {
    /// What the store may write: `--read-only`, `--pinned`, or everything.
    fn mode(&self) -> Mode {
        if self.pinned {
            Mode::Pinned
        } else if self.read_only {
            Mode::ReadOnly
        } else {
            Mode::Normal
        }
    }

    /// The patch file and the history log: `--patch`, else `--state-dir`'s `patch.toml`, else
    /// `default`; the log in `--log-dir`, else beside the patch file, except in a mode that
    /// writes nothing.
    fn storage(&self, default: impl FnOnce() -> PathBuf) -> Storage {
        let patch = match (&self.patch, &self.state_dir) {
            (Some(p), _) => p.clone(),
            (None, Some(d)) => d.join("patch.toml"),
            (None, None) => default(),
        };
        let mode = self.mode();
        let log = match &self.log_dir {
            Some(d) => Some(d.join("patch.log")),
            None if mode == Mode::Normal => Some(log_path(&patch)),
            None => None,
        };
        Storage { patch, log, mode }
    }

    /// How long the sound may stand still; None for `--watchdog-sound 0`.
    fn sound_limit(&self) -> Option<Duration> {
        (self.watchdog_sound > 0).then(|| Duration::from_secs(self.watchdog_sound.max(5)))
    }

    /// The watchdog's limit; None for `--watchdog 0`.
    fn watchdog_limit(&self) -> Option<Duration> {
        (self.watchdog > 0).then(|| Duration::from_secs(self.watchdog))
    }

    /// The web listener's port: `--web`, else [`DEFAULT_WEB_PORT`]; none with `--no-web`.
    fn web_port(&self) -> Option<u16> {
        (!self.no_web).then(|| self.web.unwrap_or(DEFAULT_WEB_PORT))
    }

    /// The port was not asked for: when it is taken, the engine goes on without the page.
    fn web_is_default(&self) -> bool {
        self.web.is_none()
    }

    /// Where this engine's page is: here unless `--no-page` or `--page-at` says otherwise, or
    /// the program has none built in and `--page` names none.
    fn page_where(&self) -> Page {
        match &self.page_at {
            Some(url) => Page::At(url.clone()),
            None if self.no_page || (self.page.is_none() && page::EMBEDDED.is_empty()) => {
                Page::None
            }
            None => Page::Here,
        }
    }

    /// The engine serves the routing page (its capability bit PAGE_HOST): the web listener is
    /// on and the page is here.
    fn serves_page(&self) -> bool {
        self.web_port().is_some() && self.page_where() == Page::Here
    }

    /// The origins let in beside those DNS-SD finds: each `--allow-page`, and the page's own
    /// when another machine serves it (`--page-at`).
    fn allowed_pages(&self) -> Vec<String> {
        let mut all = self.allow_page.clone();
        if let Some((_, origin)) = self.page_at.as_deref().and_then(|u| page::page_at(u).ok()) {
            if !all.contains(&origin) {
                all.push(origin);
            }
        }
        all
    }

    /// The device core's WebSocket port: `--ws-port`, else 65001.
    fn ws_port(&self) -> u16 {
        self.ws_port.unwrap_or(control::CORE_WEB_PORT)
    }

    /// The sends are timed by the engine's own clock: --send-own-clock, or --ptp never.
    fn own_clock(&self) -> bool {
        self.send_own_clock || self.ptp == PtpArg::Never
    }

    /// The step guard, in nanoseconds (`--ptp-max-step`); None when off.
    fn ptp_max_step_ns(&self) -> Option<i64> {
        self.ptp_max_step.map(|ms| i64::from(ms) * 1_000_000)
    }

    /// The line said at start for `--ptp-max-step`: what it holds, or that it has no effect
    /// with `--ptp never`.
    fn ptp_max_step_note(&self) -> Option<String> {
        let ms = self.ptp_max_step?;
        Some(match self.ptp {
            PtpArg::Auto => format!(
                "ptp: a step of the leader's time beyond {ms} ms is held until accepted (--ptp-max-step)"
            ),
            PtpArg::Never => {
                String::from("ptp: --ptp-max-step has no effect with --ptp never: no PTP clock runs")
            }
        })
    }

    /// The runner's PTP policy (--ptp).
    fn ptp_policy(&self) -> PtpPolicy {
        match self.ptp {
            PtpArg::Auto => PtpPolicy::Auto,
            PtpArg::Never => PtpPolicy::Never,
        }
    }

    /// Whether a clock may serve: not with --no-serve, nor with --ptp never.
    fn may_serve(&self) -> bool {
        !self.no_serve && self.ptp == PtpArg::Auto && self.ptp_unicast_leader.is_empty()
    }

    /// PTP by address (--ptp-unicast-leader, --ptp-unicast-serve, --ptp-unicast-client); why not, for
    /// an address that is not one machine's, or too many.
    fn ptp_unicast(&self) -> Result<UnicastConfig, String> {
        let why = |option: &str, e: UnicastAddressError| format!("{option}: {e}");
        let mut by_address = UnicastConfig::default();
        by_address.leaders = UnicastTable::new(&self.ptp_unicast_leader)
            .map_err(|e| why("--ptp-unicast-leader", e))?;
        by_address.clients = UnicastClients::new(&self.ptp_unicast_client)
            .map_err(|e| why("--ptp-unicast-client", e))?;
        by_address.serve = self.ptp_unicast_serve;
        Ok(by_address)
    }

    /// The line said at start for it.
    fn ptp_unicast_note(&self) -> Option<String> {
        let (leaders, serves) = (&self.ptp_unicast_leader, self.ptp_unicast_serve);
        if leaders.is_empty() && !serves {
            return None;
        }
        if self.ptp == PtpArg::Never {
            return Some(
                "ptp: following and serving by address have no effect with --ptp never".into(),
            );
        }
        let domain = self.domain;
        let all: Vec<String> = leaders.iter().map(IpAddr::to_string).collect();
        Some(match serves {
            true => format!("ptp: while the clock of domain {domain} leads, it serves by address too (--ptp-unicast-serve)"),
            false => format!("ptp: the clock of domain {domain} follows by address, {}, and gives no time to others (--ptp-unicast-leader)", all.join(", ")),
        })
    }

    /// The send machine's start options.
    fn send_rules(&self) -> SendRules {
        SendRules {
            allow_wifi: self.send_on_wifi,
            clock: if self.own_clock() {
                SendClock::Own
            } else {
                SendClock::Ptp {
                    domain: self.domain,
                }
            },
        }
    }

    /// The web listener's options for `files`: anyway-control-net's rules, and for the pages
    /// that may open the WebSocket, this engine's own and those whose origins are in `list`
    /// (`OriginPolicy::Listed`): the pages of the engines found by DNS-SD, kept up to date as
    /// they come and go (`set_origins`). Private (`WebOptions::private`): the page's own channel,
    /// not an AES70 transport, so it may keep port 8080 (outside AES70-3-2024 8.4.3.4.1's
    /// range) and is never announced; the device core's AES70 WebSocket is the 65001 listener.
    /// See docs/aes70.md, "Connecting".
    fn web_options(
        files: &'static [anyway_control_net::web::File],
        list: &OriginList,
    ) -> WebOptions {
        WebOptions::new(files).listed(list.clone()).private()
    }

    /// The page's files and the start lines that say what they are: the page built into the
    /// program, or with `--page` the folder's; nothing with `--no-web`. With `pairing` (the
    /// engine's name and its AES70 listener's address), the pairing code is served beside them
    /// at /pair.svg, and its link said.
    fn page(
        &self,
        list: &OriginList,
        pairing: Option<(&str, SocketAddr)>,
    ) -> Result<(Option<WebOptions>, Vec<Line>), String> {
        let (options, mut lines) = self.page_files()?;
        let Some(files) = options else {
            return Ok((None, lines));
        };
        // The pairing code is the page's: none beside a page that is not here.
        let paired = pairing
            .filter(|_| self.page_where() == Page::Here)
            .and_then(|(name, bound)| with_pairing(files, name, bound));
        let files = match paired {
            Some((with, link)) => {
                lines.push(entry!(
                    Info,
                    Control,
                    "pair: {} (its QR code on the routing page, and from `anyway-route pair`)",
                    line::url(&link)
                ));
                with
            }
            None => files,
        };
        Ok((Some(Run::web_options(files, list)), lines))
    }

    /// The page's files, as [`Run::page`] says them, without the pairing code.
    fn page_files(
        &self,
    ) -> Result<(Option<&'static [anyway_control_net::web::File]>, Vec<Line>), String> {
        if self.web_port().is_none() {
            let said = "web: off (--no-web): no routing page";
            return Ok((None, vec![said.into()]));
        }
        match self.page_where() {
            Page::Here => {}
            Page::At(url) => {
                let mut said = entry!(
                    Info,
                    Control,
                    "page: served by another machine, at {} (--page-at): this engine serves \
                     only AES70 over WebSocket on its web port, and lets that page in",
                    line::url(&url)
                );
                let origin = page::page_at(&url).map(|(_, o)| o).unwrap_or_default();
                if !dnssd::origin_host_is_local(&origin) {
                    said = said.at(Level::Warn).followed_by(
                        "; warning: its host is not on the local network, so a page served \
                         there (from the internet, say) can control this engine"
                            .into(),
                    );
                }
                return Ok((Some(page::pointer(&url)), vec![said]));
            }
            Page::None => {
                let said = if self.no_page {
                    "page: none (--no-page): this engine serves only AES70 over WebSocket on its web port, for the pages other engines serve"
                } else {
                    "page: none is built into this program (--page <dir> serves one): only AES70 over WebSocket on its web port, for the pages other engines serve"
                };
                return Ok((Some(&[]), vec![said.into()]));
            }
        }
        let Some(dir) = &self.page else {
            let said = "page: the routing page built into this program";
            let files = *self
                .page_served
                .get_or_init(|| page::with_version(page::EMBEDDED));
            return Ok((Some(files), vec![said.into()]));
        };
        // Read once for the program: an engine started again on a new address serves the
        // same files, and the folder's bytes (kept for the program's life) are not read again.
        let loaded = self
            .page_loaded
            .get_or_init(|| page::load(dir))
            .as_ref()
            .map_err(|e| format!("--page: {e}"))?;
        let mut lines = vec![entry!(
            Info,
            Control,
            "page: {} files from {}",
            loaded.files.len(),
            line::path(dir)
        )];
        lines.extend(
            loaded
                .left_out
                .iter()
                .map(|l| entry!(Warn, Control, "page: left out {}", line::other(l))),
        );
        let files = *self
            .page_served
            .get_or_init(|| page::with_version(loaded.files));
        Ok((Some(files), lines))
    }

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

/// Opens the sound device, to learn its outputs. The sink is handed on to the runner's first
/// open, so the device is not opened twice.
fn probe(device: Option<&str>) -> (Result<DeviceSink, String>, Option<Line>) {
    match DeviceSink::open(device) {
        Ok(sink) => {
            let said = entry!(
                Info,
                Sound,
                "device: {}",
                line::sound_card(sink.description())
            );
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

/// Reads the input device's inputs without opening it (`Input::probe`): its input stays off
/// until a send takes it, when the sends' opener opens it.
fn probe_input(device: Option<&str>) -> Result<InputProbe, String> {
    DeviceSource::probe(device)
}

/// The sends' way of opening the input device: a fresh open each time a send needs it.
fn source_opener(device: Option<String>) -> SourceOpener {
    Box::new(move || {
        DeviceSource::open(device.as_deref()).map(|s| Box::new(s) as Box<dyn SoundSource>)
    })
}

/// The name of the default send: the computer's name. On macOS the name the user gave it
/// (`scutil --get ComputerName`), whole; on Linux the host name, up to its first dot;
/// otherwise, or when neither says, "Anyway Route".
fn send_name() -> String {
    #[cfg(target_os = "macos")]
    let name = std::process::Command::new("scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok());
    #[cfg(target_os = "macos")]
    let kind = NameKind::Computer;
    #[cfg(target_os = "linux")]
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
    #[cfg(not(target_os = "macos"))]
    let kind = NameKind::Host;
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let name: Option<String> = None;
    computer_name(name.as_deref(), kind)
}

/// The name of the default send of an engine named `given` (`--name`) with its AES70 server on
/// `port`: that name, else the computer's. Two engines on one computer (a second is on a port of
/// its own) must not send under one name, or a subscription to one of them could take the
/// other's: with no name given, a port other than the default is in the send's name.
fn default_send_name(given: Option<&str>, computer: &str, port: u16) -> String {
    match given.map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => name.to_string(),
        None if port == DEFAULT_PORT => computer.to_string(),
        None => format!("{computer} ({port})"),
    }
}

/// The system's host name, as the system's own multicast DNS responder (Avahi, mDNSResponder,
/// Windows) answers for it in `.local`: on Linux the kernel's host name, on macOS its local
/// host name (`scutil --get LocalHostName`), on Windows its own DNS host name
/// (`GetComputerNameExW` with `ComputerNamePhysicalDnsHostname`; `COMPUTERNAME` is the NetBIOS
/// name, cut to 15 characters and in upper case).
fn host_name() -> Option<String> {
    #[cfg(target_os = "linux")]
    return std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
    #[cfg(target_os = "macos")]
    return std::process::Command::new("scutil")
        .args(["--get", "LocalHostName"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok());
    #[cfg(windows)]
    return windows_dns_host_name();
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    None
}

/// The computer's own DNS host name (its first label, without the domain; on a cluster node
/// the node's, not the cluster virtual server's), by
/// `GetComputerNameExW(ComputerNamePhysicalDnsHostname, ..)`: asked once with no buffer for the
/// size (which counts the terminating null), then into a buffer of that size (the size is then
/// the characters copied, without the null).
#[cfg(windows)]
fn windows_dns_host_name() -> Option<String> {
    use windows_sys::Win32::System::SystemInformation::{
        ComputerNamePhysicalDnsHostname, GetComputerNameExW,
    };
    let mut size: u32 = 0;
    // SAFETY: a null buffer with a size of 0 is how the size needed is asked for; `size` is a
    // valid u32 for the call to write.
    unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if size == 0 {
        return None;
    }
    let mut buffer = vec![0u16; size as usize];
    // SAFETY: `buffer` holds `size` u16s, the size the call is told.
    let ok = unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            buffer.as_mut_ptr(),
            &mut size,
        )
    };
    if ok == 0 {
        return None;
    }
    buffer.truncate(size as usize);
    String::from_utf16(&buffer).ok()
}

/// The first label of a host name, in lower case, when it can be a `.local` name as written
/// (letters, digits and inner hyphens, at most 63 bytes); None otherwise, and the page's link
/// is given by address only.
fn local_name(raw: Option<&str>) -> Option<String> {
    let label = raw?.trim().split('.').next()?.to_ascii_lowercase();
    let plain = label
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let ok = !label.is_empty()
        && label.len() <= 63
        && plain
        && !label.starts_with('-')
        && !label.ends_with('-');
    ok.then_some(label)
}

/// What a system calls the computer. Each system's build makes one of the two.
#[derive(Clone, Copy)]
#[cfg_attr(not(test), allow(dead_code))]
enum NameKind {
    /// A name a person gave it, which may hold dots ("Studio 2.0"): kept whole.
    Computer,
    /// A host name, perhaps with its domain: cut at the first dot.
    Host,
}

/// The computer's name as a send's name, trimmed (a host name up to its first dot); "Anyway Route"
/// when empty.
fn computer_name(said: Option<&str>, kind: NameKind) -> String {
    let said = said.unwrap_or("").trim();
    let name = match kind {
        NameKind::Computer => said,
        NameKind::Host => said.split('.').next().unwrap_or("").trim(),
    };
    if name.is_empty() {
        "Anyway Route".to_string()
    } else {
        name.to_string()
    }
}

/// "In 1" to "In n": the inputs of a new patch.
fn input_names(channels: usize) -> Vec<String> {
    (1..=channels).map(|n| format!("In {n}")).collect()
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

/// The core, opened on the patch file: a new patch names its outputs from the device and its
/// inputs from the input device, and gets the default send.
fn open_core(
    run: &Run,
    (device, input_device): (Option<&str>, Option<&str>),
    store: Store,
    (sound, input): (&Result<DeviceSink, String>, &Result<InputProbe, String>),
    clock: Clock,
) -> Result<Shared, String> {
    // With no sound device a new patch has no outputs, and the engine runs headless (the page and
    // control work, nothing is played): the first device opened later gives it its outputs
    // (`Core::set_outputs`). A patch file that exists is read as it is.
    let outputs = match sound {
        Ok(sink) => (1..=sink.channels()).map(|n| format!("Out {n}")).collect(),
        Err(_) => Vec::new(),
    };
    let (now_ms, unix_ms) = clock.now();
    let new = NewPatch {
        card: None,
        // Two engines installed with no options are told apart by their computers' names.
        name: run.name.clone().unwrap_or_else(send_name),
        device: device.map(str::to_string),
        outputs,
        input_device: input_device.map(str::to_string),
        inputs: input
            .as_ref()
            .map_or(Vec::new(), |i| input_names(i.channels)),
        send_name: default_send_name(run.name.as_deref(), &send_name(), run.port),
    };
    Ok(Arc::new(Mutex::new(Core::open_with(
        store.with_profile(run.profile.profile()),
        journal::sink(),
        new,
        run.send_rules(),
        sound.is_ok(),
        now_ms,
        unix_ms,
    ))))
}

/// The lines that say where the patch is, what the AES70 address is and what is stored; the
/// page's link by `host`'s `.local` name first, when it is known, then by address.
fn describe_lines(
    core: &Shared,
    path: &std::path::Path,
    bound: Bound,
    host: Option<&str>,
) -> Vec<Line> {
    let mut lines = vec![
        entry!(Info, File, "patch file: {}", line::path(path)),
        // Said plainly at every start: nobody is asked who they are (secure control, which
        // Anyway Control 0.1.0-beta.8 brings, is not turned on here yet).
        entry!(
            Info, Control,
            "AES70: {} (control is open to everyone on this network: any controller that reaches the engine can change it)",
            bound.tcp
        ),
        entry!(Info, Engine, "source (AGPL-3.0-or-later): {}", SOURCE),
    ];
    if let Some(ws) = bound.core_web {
        lines.push(entry!(
            Info,
            Control,
            "AES70 over WebSocket: ws://{}/ (the device core's, for every controller)",
            ws
        ));
    }
    if let Some(web) = bound.web.filter(|_| !bound.page_here) {
        if web.ip().is_unspecified() {
            lines.push(entry!(
                Info,
                Control,
                "web: AES70 over WebSocket on port {} of every interface (no routing page here)",
                web.port()
            ));
        } else {
            lines.push(entry!(
                Info,
                Control,
                "web: AES70 over WebSocket at ws://{}/ (no routing page here)",
                web
            ));
        }
    }
    if let Some(web) = bound.web.filter(|_| bound.page_here) {
        let port = web.port();
        if let Some(host) = host {
            lines.push(entry!(
                Info,
                Control,
                "web: http://{}.local:{}/ (the routing page, by this computer's name)",
                line::name(host),
                port
            ));
        }
        if web.ip().is_unspecified() {
            lines.push(entry!(
                Info,
                Control,
                "web: on port {} of every interface (AES70 over WebSocket there too)",
                port
            ));
        } else {
            lines.push(entry!(
                Info,
                Control,
                "web: http://{}/ (the routing page by address; AES70 over WebSocket at ws://{}/)",
                web,
                web
            ));
        }
    }
    let core = lock(core);
    for s in &core.patch().subscriptions {
        let map: Vec<Line> = s
            .map
            .iter()
            .map(|m| entry!(Info, Stream, "{}:{}", m.channel, m.output))
            .collect();
        let map = match map.is_empty() {
            true => "no outputs".into(),
            false => entry!(Info, Stream, "channel:output {}", line::joined(&map, " ")),
        };
        lines.push(entry!(
            Info,
            Stream,
            "subscription [{}] \"{}\" \"{}\" {}{}",
            s.id,
            line::name(&s.label),
            line::name(&s.name),
            map,
            if s.enabled { "" } else { " (disabled)" }
        ));
    }
    for s in &core.patch().sends {
        lines.push(entry!(
            Info,
            Stream,
            "send [{}] \"{}\" inputs [{}] to {}:{}{}",
            s.id,
            line::name(&s.name),
            line::joined(&s.sources, ", "),
            s.group,
            s.port,
            if s.enabled { "" } else { " (disabled)" }
        ));
    }
    lines
}

/// What the program says at start: the device lines and `describe_lines` first, then the history
/// the core has made so far (what opening the patch and adopting the devices said). A patch that
/// could not be read is said at once, on stderr, before anything else.
struct StartReport {
    stderr: Vec<String>,
    stdout: Vec<String>,
    /// The last history sequence number covered.
    seen: u64,
}

fn start_report(core: &Shared, described: Vec<Line>) -> StartReport {
    // The history's own are in the log already.
    if let Some(log) = journal::log() {
        described.iter().for_each(|l| log.start(l.clone()));
    }
    let events = lock(core).history().since(0);
    let mut report = StartReport {
        stderr: Vec::new(),
        stdout: described.into_iter().map(String::from).collect(),
        seen: 0,
    };
    for e in events {
        let line = format_line(e.unix_ms, e.subscription, &e.line);
        if e.subscription == 0 && e.line.starts_with(UNREADABLE) {
            report.stderr.push(line);
        } else {
            report.stdout.push(line);
        }
        report.seen = e.seq;
    }
    report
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

/// The history log: the patch path with the extension log.
fn log_path(patch: &Path) -> PathBuf {
    patch.with_extension("log")
}

/// The device the patch file names, if it can be read and names one.
fn stored_device(patch: &Path) -> Option<String> {
    match Store::at(patch.to_path_buf()).load() {
        Loaded::Patch(p) | Loaded::Recovered(p, _) => p.device,
        Loaded::Absent | Loaded::Unreadable(_) => None,
    }
}

/// The input device the patch file names, if it can be read and names one.
fn stored_input_device(patch: &Path) -> Option<String> {
    match Store::at(patch.to_path_buf()).load() {
        Loaded::Patch(p) | Loaded::Recovered(p, _) => p.input_device,
        Loaded::Absent | Loaded::Unreadable(_) => None,
    }
}

/// The sound card the patch file names: a virtual card's kind, or None (the hardware device).
fn stored_card(patch: &Path) -> Option<CardKind> {
    match Store::at(patch.to_path_buf()).load() {
        Loaded::Patch(p) | Loaded::Recovered(p, _) => p.card.map(|c| c.kind),
        Loaded::Absent | Loaded::Unreadable(_) => None,
    }
}

/// A card given that is not the patch's is saved to it, with a history line (a pinned patch
/// keeps its own, and that is said).
fn adopt_card(core: &Shared, given: Option<CardArg>, (now_ms, unix_ms): (u64, u64)) {
    let Some(given) = given else { return };
    let mut core = lock(core);
    if let Err(e) = core.set_card(now_ms, unix_ms, given.kind()) {
        core.say(
            unix_ms,
            0,
            entry!(
                Error,
                Sound,
                "the sound card asked for could not be saved, so the patch's is used: {}",
                line::other(e)
            ),
        );
    }
}

/// How many outputs (or inputs) the patch's virtual card has now: read at each open of it.
fn card_count(core: &Shared, outputs: bool) -> anyway_route::card::Count {
    let core = core.clone();
    Arc::new(move || {
        let core = lock(&core);
        let p = core.patch();
        if outputs {
            p.active_outputs().len()
        } else {
            p.active_inputs().len()
        }
    })
}

/// The openers of a virtual card's outputs and inputs, with the counts the patch has at each
/// open. The system's card where this build has it; else the null card, and that is said.
fn card_openers(core: &Shared, kind: CardKind) -> (SinkOpener, SourceOpener) {
    let (outputs, inputs) = (card_count(core, true), card_count(core, false));
    if kind == CardKind::Virtual {
        if let Some(openers) = system_card_openers(core, outputs.clone(), inputs.clone()) {
            return openers;
        }
        let mut core = lock(core);
        let unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        core.say(unix_ms, 0, SYSTEM_CARD_MISSING);
    }
    (
        anyway_route::card::null_sink_opener(outputs),
        anyway_route::card::null_source_opener(inputs),
    )
}

/// Said when the system's virtual card is asked for and this build has none.
const SYSTEM_CARD_MISSING: &str = "the system's virtual sound card is not in this build (on Linux it needs the feature pipewire; on Windows it is not written yet): the null card runs in its place, heard by nothing";

/// The system's own virtual card, where this build has one: on Linux with the feature
/// `pipewire`, two PipeWire nodes named after the engine (see anyway_route::pipewire_card).
#[cfg(all(target_os = "linux", feature = "pipewire"))]
fn system_card_openers(
    core: &Shared,
    outputs: anyway_route::card::Count,
    inputs: anyway_route::card::Count,
) -> Option<(SinkOpener, SourceOpener)> {
    use anyway_route::pipewire_card as pw;
    let named = core.clone();
    let name: pw::Name = Arc::new(move || pw::card_name(&lock(&named).patch().name));
    Some((
        pw::sink_opener(name.clone(), outputs),
        pw::source_opener(name, inputs),
    ))
}

/// The system's own virtual card, where this build has one: on macOS the Anyway Card (Anyway
/// Stream's Core Audio plug-in, installed with the package; see anyway_route::mac_card).
#[cfg(target_os = "macos")]
fn system_card_openers(
    _core: &Shared,
    outputs: anyway_route::card::Count,
    inputs: anyway_route::card::Count,
) -> Option<(SinkOpener, SourceOpener)> {
    Some(anyway_route::mac_card::openers(outputs, inputs))
}

/// The system's own virtual card, where this build has one: none in this one (on Windows the
/// card is a driver of its own, not built here yet).
#[cfg(not(any(all(target_os = "linux", feature = "pipewire"), target_os = "macos")))]
fn system_card_openers(
    _core: &Shared,
    _outputs: anyway_route::card::Count,
    _inputs: anyway_route::card::Count,
) -> Option<(SinkOpener, SourceOpener)> {
    None
}

/// This computer's own sound outputs, which streams are routed to beside the card, where this
/// build can play on them; None with the null card, which is for a machine with no sound.
/// `true` with them: the card's first two outputs were heard on the speakers until 0.1.0-beta.6,
/// so what is routed there is routed to the Speakers too, once.
#[cfg_attr(
    not(all(target_os = "linux", feature = "pipewire")),
    allow(unused_variables)
)]
fn own_outputs(core: &Shared, card: Option<CardKind>) -> Option<Outputs> {
    if card == Some(CardKind::Null) {
        return None;
    }
    #[cfg(all(target_os = "linux", feature = "pipewire"))]
    {
        use anyway_route::{pipewire_card as pw, pipewire_outputs::PwOutputs};
        let named = core.clone();
        let name: pw::Name = Arc::new(move || pw::card_name(&lock(&named).patch().name));
        let system = PwOutputs::new(name);
        return Some(Outputs::new(Box::new(system), card.is_some()));
    }
    #[cfg(any(target_os = "macos", windows))]
    {
        let system = anyway_route::device_outputs::DeviceOutputs::new();
        return Some(Outputs::new(Box::new(system), false));
    }
    #[allow(unreachable_code)]
    None
}

/// Whether this build plays on the computer's own sound outputs beside a card.
const OWN_OUTPUTS: bool = cfg!(any(
    all(target_os = "linux", feature = "pipewire"),
    target_os = "macos",
    windows
));

/// Why a device was not probed: a virtual card was asked for (the patch gives its outputs and
/// inputs), so none was opened at start.
const NOT_PROBED: &str = "not opened at start";

/// What is said at start of the sound: the card in force, or the devices as probed. With a
/// card nothing is said of the devices, which are not opened; a device not probed because the
/// card asked for was refused (a pinned patch keeps the device) is opened as the engine starts.
fn sound_lines<S, I: DescribedSource>(
    card: Option<CardKind>,
    (sound, device_line): (&Result<S, String>, Option<&Line>),
    input: &Result<I, String>,
    speakers: bool,
) -> Vec<Line> {
    if let Some(kind) = card {
        let mut more = "";
        if kind == CardKind::Virtual && OWN_OUTPUTS {
            more = if speakers {
                "; the speakers and this computer's other sound outputs are beside it in the matrix (--no-speakers: not)"
            } else {
                "; this computer's own sound outputs are not offered (--no-speakers)"
            };
        }
        return vec![entry!(Info, Sound, "sound card: {}{}", kind.words(), more)];
    }
    let mut lines = Vec::new();
    match (sound, device_line) {
        (Ok(_), Some(line)) => lines.push(line.clone()),
        (Err(e), _) if e == NOT_PROBED => lines.push("device: opened as the engine starts".into()),
        (Err(e), _) => lines.push(entry!(
            Error,
            Sound,
            "device: not available ({}); trying again",
            line::other(e)
        )),
        _ => {}
    }
    match input {
        Ok(source) => lines.push(entry!(
            Info,
            Sound,
            "input device: {}",
            line::sound_card(source.described())
        )),
        Err(e) if e == NOT_PROBED => lines.push("input device: opened as the engine starts".into()),
        Err(e) => lines.push(entry!(
            Warn,
            Sound,
            "input device: not available ({}); trying again",
            line::other(e)
        )),
    }
    lines
}

/// A sound input that says what it is (the device's description).
trait DescribedSource {
    fn described(&self) -> String;
}

impl DescribedSource for InputProbe {
    fn described(&self) -> String {
        self.description.clone()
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
                entry!(
                    Error,
                    Sound,
                    "the sound device \"{}\" is used but could not be saved: {}",
                    line::sound_card(given),
                    line::other(format!("{e:?}"))
                ),
            );
        }
    }
}

/// An input device given that is not the patch's is saved to it, with a history line.
fn adopt_input_device(core: &Shared, given: Option<&str>, unix_ms: u64) {
    let Some(given) = given else { return };
    let mut core = lock(core);
    if core.patch().input_device.as_deref() != Some(given) {
        if let Err(e) = core.set_input_device(unix_ms, Some(given.to_string())) {
            core.say(
                unix_ms,
                0,
                entry!(
                    Error,
                    Sound,
                    "the sound input device \"{}\" is used but could not be saved: {}",
                    line::sound_card(given),
                    line::other(format!("{e:?}"))
                ),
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
struct Listening {
    tcp: SocketAddr,
    web: Option<(SocketAddr, WebOptions)>,
    /// The web port was not asked for (`--web`): when it cannot be bound, the engine goes on
    /// without it.
    web_optional: bool,
    /// The device core's WebSocket listener (`--ws-port`).
    core_web: Option<SocketAddr>,
    /// Its port was not asked for: when it cannot be bound, the engine goes on without it.
    core_web_optional: bool,
    /// The hosts of the --allow-page origins: its stateless rule lets in any page of the local
    /// network, and these too.
    core_web_hosts: Vec<String>,
    /// Where the routing page is: on the web listener, nowhere, or on another machine.
    page: Page,
    /// The engine's levels, which each server started serves in turn.
    levels: Arc<LevelHub>,
}

impl Listening {
    /// What `cannot listen on` names.
    fn shown(&self) -> String {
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
struct Bound {
    tcp: SocketAddr,
    web: Option<SocketAddr>,
    /// The device core's WebSocket listener.
    core_web: Option<SocketAddr>,
    /// The web listener serves the routing page (not with `--no-page` or `--page-at`).
    page_here: bool,
}

/// The page's address for the web listener bound at `web`: the address and the port it is
/// bound to (with `--web 0`, the port the system gave). Empty for none, and when it is bound
/// to every interface (`--interface 0.0.0.0`): which address reaches it is not known.
fn page_url(web: Option<SocketAddr>) -> String {
    web.filter(|w| !w.ip().is_unspecified())
        .map(|w| format!("http://{w}/"))
        .unwrap_or_default()
}

/// The addresses the web listener bound on `address` answers on: that one, or with
/// `--interface 0.0.0.0` the unspecified address (which [`page::page_at_is_here`] reads as
/// every interface, all of loopback included) and each of the machine's own.
fn web_addresses(address: Ipv4Addr) -> Vec<IpAddr> {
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
fn page_at_here(url: &str) -> String {
    format!(
        "--page-at {url} is this engine's own address: the page there would only send the \
         browser to itself, for ever. Name the machine that serves the page, or leave \
         --page-at out (this engine then serves its own; --no-page serves none)"
    )
}

/// The extension's WebURL: where this engine's page is. Its own address as bound
/// ([`page_url`]) when it serves the page; the address given when another machine does
/// (`--page-at`); empty when it has none (`--no-page`).
fn web_url(web: Option<SocketAddr>, page: &Page) -> String {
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
fn listing_for(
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
/// GetDeviceInfo gives them, its state bits, and its firmware version (`major.minor.build`).
fn anyway_keys(core: &anyway_route::core::core::Core) -> dnssd::AnywayKeys {
    let identity = core.identity();
    dnssd::AnywayKeys::new(
        identity.aid,
        identity.caps,
        core.state_bits(),
        control::firmware(),
    )
}

/// The lock of the store at `patch`, taken before anything of it is read or written. Err when
/// another engine holds it: this copy stops. None when it cannot be taken for another reason
/// (no lock file in a mode that writes none, a folder that cannot be written): the engine
/// tries again as it starts, and says why. In the mode that writes, the store's folder is made
/// first, as the first save would make it: the lock file lives there.
fn hold_store(
    patch: &Path,
    mode: Mode,
) -> Result<Option<Arc<anyway_route::core::store::StoreLock>>, String> {
    use anyway_route::core::store::LockError;
    if mode == Mode::Normal {
        if let Some(dir) = patch.parent().filter(|d| !d.as_os_str().is_empty()) {
            let _ = std::fs::create_dir_all(dir);
        }
    }
    match anyway_route::engine::claim_store(patch, mode) {
        Ok(held) => Ok(Some(Arc::new(held))),
        Err(e @ LockError::Held(_)) => Err(e.to_string()),
        Err(_) => Ok(None),
    }
}

/// How often the interface the engine serves on is read again for the control network object
/// (its link and its speed can change while the address stays).
const CONTROL_INTERFACE_MS: u64 = 10_000;

/// The interface the OCP.1 listener at `tcp` is bound to, for the control network object, read
/// from the system now (`control_net::read`); none for a listener on an IPv6 address.
fn control_interfaces(tcp: SocketAddr) -> Vec<anyway_route::core::control::face::SystemInterface> {
    match tcp.ip().to_canonical() {
        std::net::IpAddr::V4(address) => control_net::read(address, host_name().as_deref()),
        std::net::IpAddr::V6(_) => Vec::new(),
    }
}

/// Builds the control face and serves it; the engine's notices go to it through `slot`. With
/// `dnssd`, the server's listeners are announced while it runs.
async fn start_server(
    core: &Shared,
    clock: Clock,
    listening: &Listening,
    slot: &NotifySlot,
    dnssd: Option<&dnssd::Dnssd>,
) -> std::io::Result<(Running, Bound)> {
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
fn stand_for_anyway_local(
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
type NotifySlot = Arc<Mutex<Option<Box<dyn Fn() + Send>>>>;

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
async fn bind_and_report(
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

/// Copies the patch file from `old` (where it was kept under the name Cielo) to `new` when only
/// `old` has one, and says so in a line for the start report; None when there was nothing to do.
fn bring_legacy_patch_forward(
    new: &std::path::Path,
    old: Option<&std::path::Path>,
) -> Option<Line> {
    let old = old?;
    match adopt_legacy_patch(new, old) {
        Ok(true) => Some(entry!(
            Info, File,
            "patch file: copied from {} (where it was kept when this program was called Cielo); the old file is left in place",
            line::path(old)
        )),
        Ok(false) => None,
        Err(e) => Some(entry!(
            Error, File,
            "patch file: could not copy {} (where it was kept when this program was called Cielo): {}; starting without it",
            line::path(old), line::other(e)
        )),
    }
}

/// The old patch file brought forward (`bring_legacy_patch_forward`) only when this copy holds
/// the store's lock (`held`). Without it nothing is written to the store: the lock that could
/// not be taken for another reason than "held" proves nothing about another engine. Then, when
/// only `old` has a patch file, the line says it was left where it is.
fn legacy_patch_note(held: bool, new: &Path, old: Option<&Path>) -> Option<Line> {
    if held {
        return bring_legacy_patch_forward(new, old);
    }
    let old = old?;
    (old.is_file() && new.symlink_metadata().is_err()).then(|| {
        entry!(
            Warn, File,
            "patch file: not copied from {} (where it was kept when this program was called Cielo): the store at {} could not be locked, so nothing is written to it yet; starting without it",
            line::path(old),
            line::path(new)
        )
    })
}

/// On a Mac with both the package's (or install.sh's) launchd agent and Homebrew's service
/// set to run for the user whose home is `home`: the line that says so. Each has a label of
/// its own, so neither replaces the other; the second engine stops at once (one engine to a
/// patch file) and launchd starts it again every few seconds, for good.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn two_services_line(home: &Path) -> Option<Line> {
    let agents = home.join("Library/LaunchAgents");
    let (ours, brews) = (
        agents.join("audio.anyway.route.plist"),
        agents.join("homebrew.mxcl.anyway-route.plist"),
    );
    (ours.exists() && brews.exists()).then(|| {
        entry!(
            Warn, Engine,
            "service: both the Anyway Route agent ({}) and Homebrew's service ({}) are set to run at login; two engines cannot share one patch file, so the second stops and is started again every few seconds. Keep one: brew services stop anyway-route, or launchctl bootout gui/$(id -u)/audio.anyway.route and remove its file",
            line::path(&ours),
            line::path(&brews)
        )
    })
}

/// The file beside the patch file that keeps which interfaces the first and the second paths
/// were received on: a name and an address a line.
const PATH_INTERFACES_FILE: &str = "path-interfaces";

/// The line for the history when the engine starts with other interfaces than the last time and
/// the patch holds subscriptions with two paths (`paired`, their names): each path was saved
/// for one network, and is joined on the interface it is given now (`--interface` and
/// `--second-interface` swapped, say). The interfaces are kept for the next start, if `keep`.
fn paths_moved_line(
    dir: &Path,
    keep: bool,
    listed: &[(String, Ipv4Addr)],
    interfaces: [Ipv4Addr; 2],
    paired: &[String],
) -> Option<Line> {
    let file = dir.join(PATH_INTERFACES_FILE);
    let now = interfaces.map(|a| {
        let name = listed.iter().find(|(_, i)| *i == a);
        (name.map_or("-", |(n, _)| n.as_str()).to_string(), a)
    });
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let was: Vec<(String, Ipv4Addr)> = text
        .lines()
        .filter_map(|l| {
            let (name, addr) = l.rsplit_once(' ')?;
            Some((name.to_string(), addr.parse().ok()?))
        })
        .collect();
    // The same interface may have another address now, and an address may have moved.
    let same = |a: &(String, Ipv4Addr), b: &(String, Ipv4Addr)| {
        if a.0 == "-" || b.0 == "-" {
            a.1 == b.1
        } else {
            a.0 == b.0
        }
    };
    let moved: Vec<Line> = ["first", "second"]
        .iter()
        .zip(was.iter().zip(&now))
        .filter(|(_, (w, n))| !same(w, n))
        .map(|(which, (w, n))| {
            entry!(
                Info,
                Network,
                "the {} path on {} ({}), last time on {} ({})",
                which,
                line::interface(&n.0),
                n.1,
                line::interface(&w.0),
                w.1
            )
        })
        .collect();
    let next = now.map(|(n, a)| format!("{n} {a}\n")).concat();
    if keep && next != text {
        // Best effort: without it, the next start has nothing to compare with.
        let _ = anyway_route::core::ident::write_whole(&file, next.as_bytes());
    }
    (!moved.is_empty() && !paired.is_empty()).then(|| {
        entry!(
            Warn,
            Network,
            "the interfaces changed since the last start: {}. Each subscription with two paths ({}) is now received so; if its networks did not change with them, swap --interface and --second-interface",
            line::joined(&moved, "; "),
            line::joined(paired.iter().map(line::name), ", ")
        )
    })
}

/// The start line for `--second-interface`, or why it is refused: 0.0.0.0 and the
/// `--interface` address are refused; an address this machine does not have now is taken (the
/// second network's interface may get its address later; second paths are tried again until
/// it has), and said.
fn second_interface_line(
    second: Option<Ipv4Addr>,
    first: Ipv4Addr,
    local: &[Ipv4Addr],
) -> Result<Line, Line> {
    let Some(second) = second else {
        return Ok(entry!(
            Info,
            Network,
            "second paths: on {} (no --second-interface)",
            first
        ));
    };
    if second.is_unspecified() || second.is_broadcast() || second.is_multicast() {
        return Err(entry!(
            Error,
            Network,
            "--second-interface {}: give the address of the second network's interface",
            second
        ));
    }
    if second == first {
        return Err(entry!(Error, Network, "--second-interface {} is the --interface address: leave it out to receive both paths there", second));
    }
    if local.contains(&second) {
        Ok(entry!(Info, Network, "second paths: on {}", second))
    } else {
        Ok(entry!(Warn, Network, "second paths: on {}, which is not an address of this machine now; each second path is tried again until it is", second))
    }
}

/// The start line for another interface of this computer on the engine's own network (wired and
/// Wi-Fi on one network, say), or None: the engine serves its address only, and answers
/// multicast DNS on its interface only ([`dnssd::mdns_config`]), so the other engines find it
/// there; but the computer's own name (`<computer>.local`), which the system's responder
/// answers, may give the other interface's address, where nothing of the engine's listens.
/// `listing` is each interface's name and its addresses with their netmasks.
fn same_network_line(
    address: Ipv4Addr,
    listing: &[(String, Vec<(Ipv4Addr, Ipv4Addr)>)],
) -> Option<Line> {
    let on = |a: Ipv4Addr, mask: Ipv4Addr| u32::from(a) & u32::from(mask);
    // The engine's own interface and its network.
    let (own, mask) = listing.iter().find_map(|(name, addresses)| {
        addresses
            .iter()
            .find(|(a, _)| *a == address)
            .map(|(_, mask)| (name, *mask))
    })?;
    if address.is_loopback() || mask == Ipv4Addr::BROADCAST {
        return None;
    }
    let others: Vec<Line> = listing
        .iter()
        .filter(|(name, _)| name != own)
        .flat_map(|(name, addresses)| {
            addresses
                .iter()
                .filter(|(a, _)| on(*a, mask) == on(address, mask))
                .map(move |(a, _)| entry!(Info, Network, "{} ({})", line::interface(name), *a))
        })
        .collect();
    if others.is_empty() {
        return None;
    }
    Some(entry!(Warn, Network, "interface: {} on the same network as {} ({}): the engine serves {} only, and is announced there only; this computer's own name may give the other address", line::joined(&others, ", "), line::interface(own), address, address
    ))
}

/// How one engine's run ended.
enum Ended {
    /// Asked to stop (Ctrl-C, SIGTERM).
    Stopped,
    /// The named interface's address changed to this: the engine is started again on it. In
    /// read-only mode, with the patch it held, which no file keeps.
    Readdressed(Ipv4Addr, Option<Box<Patch>>),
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
}

impl Program {
    /// The machine's interfaces and their IPv4 addresses.
    fn interfaces(&self) -> Vec<(String, Ipv4Addr)> {
        interfaces_listed(self.interfaces_from.as_deref())
    }
}

/// The system's interfaces, or those listed in `from` (see `--interfaces-from`): a name and an
/// address on each line; a line that does not read is skipped.
fn interfaces_listed(from: Option<&Path>) -> Vec<(String, Ipv4Addr)> {
    let Some(file) = from else {
        return anyway_stream::net::interfaces();
    };
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (name, addr) = l.trim().split_once(' ')?;
            Some((name.to_string(), addr.trim().parse().ok()?))
        })
        .collect()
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
    };
    if run.interface == InterfaceArg::Auto {
        match choose_interface(run.wait_interface, &program)? {
            Some(name) => run.interface = InterfaceArg::Name(name),
            None => return Ok(()),
        }
    }
    let mut address = None;
    let mut carried = None;
    loop {
        let at = match address.take() {
            Some(a) => a,
            None => match wait_for_address(&run.interface, run.wait_interface, &program)? {
                Some(a) => a,
                None => return Ok(()),
            },
        };
        match session(&run, &mut program, at, carried.take())? {
            Ended::Stopped => return Ok(()),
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

/// The address the machine's default route would send from, if it has one: a UDP socket
/// connected to an address of the documentation range (192.0.2.0/24) sends nothing, and the
/// system gives it the source address of the route there. None with no default route.
fn default_route_address() -> Option<Ipv4Addr> {
    let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()? {
        SocketAddr::V4(a) if !a.ip().is_unspecified() => Some(*a.ip()),
        _ => None,
    }
}

/// `--interface auto`: the name of the interface to use ([`interface::choose`]), said once;
/// waited for as an address is (up to `wait_s` seconds, said once) when the machine has none
/// yet. None if a stop is asked while waiting; an error once the wait is over.
fn choose_interface(wait_s: Option<u64>, program: &Program) -> Result<Option<String>, Line> {
    let look = || {
        interface::choose(
            &program.interfaces(),
            |a| anyway_stream::net::link_kind(a) == anyway_stream::net::LinkKind::Wired,
            default_route_address(),
        )
    };
    let chosen = |(name, address): (String, Ipv4Addr)| {
        journal::tell(entry!(
            Info,
            Network,
            "interface: {} ({}), chosen by the program; --interface <name or address> chooses another",
            line::interface(&name),
            address
        ));
        Some(name)
    };
    if let Some(c) = look() {
        return Ok(chosen(c));
    }
    let what = "no network interface the program would choose has an IPv4 address";
    if wait_s == Some(0) {
        return Err(entry!(
            Error,
            Network,
            "--interface auto: {}; give --interface",
            what
        ));
    }
    match wait_s {
        Some(s) => journal::tell(entry!(
            Warn,
            Network,
            "interface: {} yet; waiting up to {} s for one",
            what,
            s
        )),
        None => journal::tell(entry!(
            Warn,
            Network,
            "interface: {} yet; waiting for one, however long it takes",
            what
        )),
    }
    program
        .notify
        .status("waiting for a network interface with an address");
    let began = program.clock.now_ms();
    let mut backoff = interface::Backoff::new();
    loop {
        let mut left = backoff.pause_ms();
        while left > 0 && !program.stop.load(Ordering::SeqCst) {
            let slice = left.min(250);
            std::thread::sleep(Duration::from_millis(slice));
            left -= slice;
        }
        if program.stop.load(Ordering::SeqCst) {
            return Ok(None);
        }
        if let Some(c) = look() {
            return Ok(chosen(c));
        }
        if let Some(s) = wait_s.filter(|s| program.clock.now_ms() - began >= s * 1000) {
            return Err(entry!(Error, Network, "--interface auto: {} after {} s of waiting (--wait-interface); ending, for a supervisor to start the program again", what, s));
        }
    }
}

/// The address to start on: the `--interface` address when the machine holds it, or the named
/// interface's address; waited for up to `wait_s` seconds, said once. None if a stop is asked
/// while waiting; an error once the wait is over.
fn wait_for_address(
    arg: &InterfaceArg,
    wait_s: Option<u64>,
    program: &Program,
) -> Result<Option<Ipv4Addr>, Line> {
    let listing = || program.interfaces();
    if let Some(a) = interface::resolve(arg, &listing()) {
        return Ok(Some(a));
    }
    let what = match arg {
        InterfaceArg::Auto => "no interface was chosen".into(),
        InterfaceArg::Address(a) => {
            entry!(Warn, Network, "the address {} is not on this machine", *a)
        }
        InterfaceArg::Name(n) => entry!(
            Warn,
            Network,
            "the interface {} has no IPv4 address",
            line::interface(n)
        ),
    };
    if wait_s == Some(0) {
        // As before the wait: an address is tried as given (binding it then fails, and says
        // so); a name with no address has nothing to try.
        return match arg {
            InterfaceArg::Address(a) => Ok(Some(*a)),
            InterfaceArg::Name(_) | InterfaceArg::Auto => {
                Err(entry!(Error, Network, "--interface: {}", what))
            }
        };
    }
    match wait_s {
        Some(s) => journal::tell(entry!(
            Warn,
            Network,
            "interface: {} yet; waiting up to {} s for it",
            what,
            s
        )),
        None => journal::tell(entry!(
            Warn,
            Network,
            "interface: {} yet; waiting for it, however long it takes",
            what
        )),
    }
    program
        .notify
        .status(&format!("waiting for an address on {arg}"));
    let began = program.clock.now_ms();
    let mut backoff = interface::Backoff::new();
    loop {
        // In slices, so that a stop is heard within a quarter second however long the pause.
        let mut left = backoff.pause_ms();
        while left > 0 && !program.stop.load(Ordering::SeqCst) {
            let slice = left.min(250);
            std::thread::sleep(Duration::from_millis(slice));
            left -= slice;
        }
        if program.stop.load(Ordering::SeqCst) {
            return Ok(None);
        }
        if let Some(a) = interface::resolve(arg, &listing()) {
            journal::tell(entry!(
                Info,
                Network,
                "interface {}: {} is there after {} s",
                line::interface(&arg.to_string()),
                a,
                (program.clock.now_ms() - began) / 1000
            ));
            return Ok(Some(a));
        }
        if let Some(s) = wait_s.filter(|s| program.clock.now_ms() - began >= s * 1000) {
            return Err(entry!(
                Error, Network,
                "--interface: {} after {} s of waiting (--wait-interface); ending, for a supervisor to start the program again",
                what, s
            ));
        }
    }
}

/// Starts the NMOS node (`--nmos`) on `port` of `address`; says what it serves.
async fn start_nmos(
    run: &Run,
    core: &Shared,
    clock: Clock,
    address: Ipv4Addr,
    port: u16,
    bound: &Bound,
    shared_mdns: Option<nmos::Mdns>,
) -> Result<nmos::Running, String> {
    use anyway_route::core::nmos::{stand_in_mac, NodeInterface, NodeSettings};
    let say: Arc<dyn Fn(String) + Send + Sync> = {
        let core = core.clone();
        Arc::new(move |line: String| lock(&core).say(clock.now().1, 0, line))
    };
    let aid = lock(core).identity().aid;
    let listed = interfaces_listed(None);
    let mut lines: Vec<Line> = Vec::new();
    let mut index = 0u8;
    let mut interface = |addr: Ipv4Addr| {
        let name = listed
            .iter()
            .find(|(_, a)| *a == addr)
            .map_or_else(|| addr.to_string(), |(n, _)| n.clone());
        let mac = nmos::mac_of(&name).unwrap_or_else(|| {
            lines.push(entry!(
                Warn,
                Control,
                "NMOS: the hardware address of {} cannot be read here: a stand-in, locally administered address is listed",
                line::interface(&name)
            ));
            // The interface's index in the last byte: two stand-ins never share a port_id.
            let mut mac = stand_in_mac(&aid);
            mac[5] ^= index;
            mac
        });
        index += 1;
        NodeInterface { name, mac }
    };
    let mut interfaces = vec![interface(address)];
    if let Some(second) = run.second_interface.filter(|s| *s != address) {
        interfaces.push(interface(second));
    }
    let hostname = host_name()
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty());
    let settings = NodeSettings {
        address,
        port,
        hostname: hostname.clone(),
        interfaces,
        own_clock: run.own_clock(),
        aes70_tcp: Some(bound.tcp.port()),
        aes70_ws: bound.core_web.map(|a| a.port()),
        connection_api: true,
        ncp: true,
        second_address: run.second_interface.filter(|s| *s != address),
    };
    let cors = if run.nmos_allow_origin.iter().any(|o| o == "*") {
        lines.push("NMOS: every browser page may use the NMOS APIs (--nmos-allow-origin '*'): not for production".into());
        nmos::Cors::Any
    } else {
        nmos::Cors::Listed(run.nmos_allow_origin.clone())
    };
    for p in &run.nmos_allow {
        lines.push(entry!(
            Info,
            Control,
            "NMOS: peers on {} let in (--nmos-allow)",
            line::name(p)
        ));
    }
    let options = nmos::Options {
        allow: run.nmos_allow.clone(),
        cors,
        names: hostname.into_iter().collect(),
        host_name: Some(host_name),
    };
    let edits = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let query_apis = nmos::QueryApis::default();
    let activated = anyway_route::core::nmos::connection::Activated::default();
    // The streams the channel map shows, and whose changes have had their lines.
    let known = anyway_route::core::nmos::mapping::SharedKnown::default();
    let face: nmos::FaceFn = {
        let (core, known, settings, edits, activated) = (
            core.clone(),
            known.clone(),
            settings.clone(),
            edits.clone(),
            activated.clone(),
        );
        // A Receiver given only transport parameters: its Sender's file from the registry.
        let find: Arc<dyn anyway_route::core::nmos::connection::FindTransportFile> =
            Arc::new(nmos::RegistryFinder {
                apis: query_apis.clone(),
                wait: nmos::QUERY_WAIT,
            });
        Arc::new(move |peer| {
            Box::new(anyway_route::core::nmos::connection::CoreFace {
                core: core.clone(),
                settings: settings.clone(),
                now: Arc::new(move || clock.now()),
                tai: Arc::new(nmos::tai_now),
                edits: edits.clone(),
                known: known.clone(),
                activated: activated.clone(),
                who: anyway_route::core::nmos::connection::CoreFace::source(peer),
                find: Some(find.clone()),
            })
        })
    };
    // The Channel Mapping API's way to the engine, with the streams it shows.
    let map: nmos::MapFn = {
        let (core, known, edits) = (core.clone(), known.clone(), edits.clone());
        Arc::new(move |peer| anyway_route::core::nmos::mapping::CoreMap {
            core: core.clone(),
            known: known.clone(),
            now: Arc::new(move || clock.now()),
            tai: Arc::new(nmos::tai_now),
            edits: edits.clone(),
            who: anyway_route::core::nmos::connection::CoreFace::source(peer),
        })
    };
    let system_file = {
        let c = lock(core);
        // Beside the patch file, and only when the store may write there (as the device ID).
        let keeps = c.store_mode() == Mode::Normal;
        let dir = c.store_path().parent().map(std::path::Path::to_path_buf);
        dir.filter(|_| keeps)
            .map(|d| d.join(nmos::system::SYSTEM_FILE))
    };
    let start = nmos::Start {
        edits,
        activated,
        settings,
        options,
        registries: run.nmos_registry.clone(),
        development: run.nmos_dev,
        query_apis,
        map: Some((map, known)),
        ours: Some(nmos::system::Ours {
            domain: (!run.own_clock()).then_some(run.domain),
            file: system_file,
        }),
    };
    // Multicast DNS for NMOS: the engine's own (the AES70 announcements'), so one responder
    // runs; on loopback, which that one leaves out, or when it did not start, one of its own on
    // the --interface only.
    let mdns = if run.no_announce || run.discovery == DiscoveryArg::Sap {
        let why = if run.no_announce {
            "--no-announce"
        } else {
            "--discovery sap"
        };
        lines.push(entry!(
            Info,
            Control,
            "NMOS: registries not looked for by DNS-SD, no peer-to-peer advertisement ({})",
            why
        ));
        None
    } else if let Some(m) = shared_mdns.filter(|_| !address.is_loopback()) {
        Some(m)
    } else {
        nmos::start_mdns(address)
            .map_err(|e| lines.push(entry!(Error, Control, "NMOS: cannot start multicast DNS on {}: {}; only the registries given are used", address, line::other(e))))
            .ok()
    };
    let running = nmos::start(core, start, mdns, face, say.clone())
        .await
        .map_err(|e| format!("cannot serve NMOS on {address}:{port}: {e}"))?;
    lines.insert(
        0,
        entry!(
            Info,
            Control,
            "NMOS: node {} at http://{}/x-nmos/node/v1.3/ (IS-04 v1.3; no TLS, no authorization; to the local network only)",
            line::id(lock_node_id(&running)),
            running.at
        ),
    );
    for l in lines {
        lock(core).say(clock.now().1, 0, l);
    }
    Ok(running)
}

fn lock_node_id(r: &nmos::Running) -> String {
    nmos::lock_node(&r.node)
        .api
        .resources()
        .node
        .core
        .id
        .to_string()
}

/// One engine's run on `address`, until a stop is asked or the named interface's address
/// changes.
fn session(
    run: &Run,
    program: &mut Program,
    address: Ipv4Addr,
    carried: Option<Patch>,
) -> Result<Ended, Line> {
    let listed = program.interfaces();
    let local: Vec<Ipv4Addr> = listed.iter().map(|(_, a)| *a).collect();
    // The engine's interface's name, for the firewall's zone.
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    let own_interface = listed
        .iter()
        .find(|(_, a)| *a == address)
        .map(|(n, _)| n.clone());
    let second_line = second_interface_line(run.second_interface, address, &local)?;
    let same_network = {
        use anyway_control_discovery::net::anyway_dns::driver::list_interfaces;
        let listing: Vec<(String, Vec<(Ipv4Addr, Ipv4Addr)>)> = list_interfaces()
            .unwrap_or_default()
            .into_iter()
            .filter(|i| i.up)
            .map(|i| (i.name, i.addresses))
            .collect();
        same_network_line(address, &listing)
    };
    let path = program.storage.patch.clone();
    let clock = program.clock;
    let stop = program.stop.clone();
    let legacy_note = std::mem::take(&mut program.first_lines);
    let mode = program.storage.mode;
    // The program's hold on the store (taken before anything else, in `run`), shared with
    // this session's engine; where it could not be taken then, tried again now.
    if program.store_held.is_none() {
        program.store_held = hold_store(&path, mode)?;
    }
    let store_held = program.store_held.clone();
    // The devices the patch names: the carried patch's, else the file's.
    let (stored_output, stored_input) = match &carried {
        Some(p) => (p.device.clone(), p.input_device.clone()),
        None => (stored_device(&path), stored_input_device(&path)),
    };
    let stored_card = match &carried {
        Some(p) => p.card.map(|c| c.kind),
        None => stored_card(&path),
    };
    // A virtual card is not a device to probe: the patch gives its outputs and inputs.
    let mut card = run.card.map_or(stored_card, CardArg::kind);
    let device = device_to_open(run.device.as_deref(), stored_output.as_deref());
    let input_device = device_to_open(run.input_device.as_deref(), stored_input.as_deref());
    let ((sound, device_line), input) = match card {
        None => (
            probe(device.as_deref()),
            probe_input(input_device.as_deref()),
        ),
        Some(_) => ((Err(NOT_PROBED.into()), None), Err(NOT_PROBED.into())),
    };
    let mut store = Store::at(path.clone()).with_mode(mode);
    if let Some(p) = carried {
        store = store.with_patch(p);
    }
    let core = open_core(
        run,
        (device.as_deref(), input_device.as_deref()),
        store,
        (&sound, &input),
        clock,
    )?;
    adopt_card(&core, run.card, clock.now());
    // A card the patch refused (a pinned patch keeps its own): the patch's is the one run, so
    // the engine's count checks and the openers agree.
    let in_force = lock(&core).patch().card.map(|c| c.kind);
    if in_force != card {
        card = in_force;
    }
    // With a virtual card the devices named are not opened, nor kept: those the patch names
    // stay for a return to the device (`--card device`).
    if card.is_none() {
        adopt_device(&core, run.device.as_deref(), clock.now().1);
        adopt_input_device(&core, run.input_device.as_deref(), clock.now().1);
    }
    // The device ID, beside the patch file (written only when the store may write there).
    let dir = path.parent().unwrap_or(std::path::Path::new("."));
    let (aid, id_line) = anyway_route::core::ident::device_id(dir, mode == Mode::Normal);
    let page_host = if run.serves_page() {
        1 << control::face::numbers::caps::PAGE_HOST
    } else {
        0
    };
    let identity = anyway_route::core::core::Identity {
        aid,
        caps: control::ENGINE_CAPS | page_host,
    };
    // With no lines beside the patch file (dante.toml) nothing comes of it.
    let (now, unix) = clock.now();
    lock(&core).set_engine_kind(engine_kind(run.kind, run.profile));
    lock(&core).carry_lines(now, unix, identity, address);
    lock(&core).set_instance(anyway_route::core::ident::instance());
    // What is said at start waits until the AES70 address is known, so that the lines naming
    // the devices, the patch file and the address come before the history lines.
    let mut described = Vec::new();
    described.extend(id_line);
    described.extend(legacy_note);
    described.push(second_line);
    described.extend({
        let c = lock(&core);
        let two = c
            .patch()
            .subscriptions
            .iter()
            .filter(|s| s.paths.len() == 2);
        let paired: Vec<String> = two.map(|s| s.name.clone()).collect();
        let interfaces = [address, run.second_interface.unwrap_or(address)];
        paths_moved_line(dir, mode == Mode::Normal, &listed, interfaces, &paired)
    });
    described.extend(same_network);
    described.extend(sound_lines(
        card,
        (&sound, device_line.as_ref()),
        &input,
        !run.no_speakers,
    ));
    let origin_list = OriginList::with_limit(ORIGIN_LIMIT);
    let engine_name = lock(&core).patch().name.clone();
    if let (Page::At(url), Some(port)) = (run.page_where(), run.web_port()) {
        if page::page_at_is_here(
            &url,
            port,
            &web_addresses(address),
            &host_name().iter().map(String::as_str).collect::<Vec<_>>(),
        ) {
            return Err(page_at_here(&url).into());
        }
    }
    let (web, page_lines) = run.page(
        &origin_list,
        Some((&engine_name, SocketAddr::from((address, run.port)))),
    )?;
    described.extend(page_lines.into_iter().map(|l| l.of(Area::Control)));
    // Said in the history, so printed at start (with the history made so far) and kept.
    if web.is_some() {
        let mut c = lock(&core);
        for line in allow_page_lines(&run.allow_page) {
            c.say(clock.now().1, 0, line);
        }
    }
    // Declared before the runtime, so dropped after it, on every way out of `run`.
    let dnssd = if run.no_announce || run.discovery == DiscoveryArg::Sap {
        let why = if run.no_announce {
            "--no-announce"
        } else {
            "--discovery sap"
        };
        described.push(entry!(
            Info,
            Discovery,
            "DNS-SD: not announced, not browsing ({})",
            why
        ));
        None
    } else {
        let say: dnssd::Say = {
            let core = core.clone();
            Arc::new(move |line: String| lock(&core).say(clock.now().1, 0, line))
        };
        match dnssd::Dnssd::start(address, run.profile.profile(), say) {
            Ok(d) => Some(Arc::new(d)),
            Err(e) => {
                described.push(entry!(
                    Error,
                    Discovery,
                    "DNS-SD: not announced, not browsing: cannot start multicast DNS: {}",
                    line::other(e)
                ));
                None
            }
        }
    };
    // The anyway.local election: stopped (its goodbye sent) after the runtime, before the
    // Dnssd, whose multicast DNS it announces its candidacy on.
    let mut claimer: Option<claim::net::Claimer> = None;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| Line::from(e.to_string()))?;
    let watchdog = program.watchdog.clone();
    let sd = program.notify.clone();
    let newer = program.newer.clone();
    let from = program.interfaces_from.clone();
    let interfaces = move || interfaces_listed(from.as_deref());
    let auto = program.auto;
    let mut rechosen: Option<String> = None;
    let ended = rt.block_on(async {
        let addr = SocketAddr::from((address, run.port));
        let mut listening = Listening {
            tcp: addr,
            web: web.map(|options| {
                let port = run.web_port().unwrap_or(DEFAULT_WEB_PORT);
                (SocketAddr::from((address, port)), options)
            }),
            web_optional: run.web_is_default(),
            core_web: Some(SocketAddr::from((address, run.ws_port()))),
            core_web_optional: run.ws_port.is_none(),
            core_web_hosts: run
                .allowed_pages()
                .iter()
                .filter_map(|o| origin_host(o))
                .collect(),
            page: run.page_where(),
            levels: Arc::default(),
        };
        let slot: NotifySlot = Arc::new(Mutex::new(None));
        let host = local_name(host_name().as_deref());
        let (server, mut seen, bound) = bind_and_report(
            &core,
            clock,
            &mut listening,
            &path,
            described,
            (&slot, dnssd.as_deref()),
            host.as_deref(),
            (&mut Lines::to(To::Out), &mut Lines::to(To::Err)),
        )
        .await?;
        // What the firewall (firewalld, ufw, nftables) drops of what the engine needs, said
        // once it is known (firewall-cmd takes about 0.2 s a query).
        #[cfg(target_os = "linux")]
        if !address.is_loopback() && !address.is_unspecified() {
            let tcp: Vec<u16> = [Some(bound.tcp), bound.web, bound.core_web]
                .into_iter()
                .flatten()
                .map(|a| a.port())
                .collect();
            let (core, interface) = (core.clone(), own_interface.clone());
            // Where a line that cannot be settled is kept, so that it is said once: beside
            // the patch file, in the mode that writes there.
            let noted = (mode == Mode::Normal)
                .then(|| path.parent().map(Path::to_path_buf))
                .flatten();
            std::thread::spawn(move || {
                if let Some(said) = firewall::check(interface.as_deref(), &tcp) {
                    if said.certain || firewall::first_time(noted.as_deref(), &said.text) {
                        lock(&core).say(clock.now().1, 0, said.text);
                    }
                }
            });
        }
        // The pages let in: this engine's own (on the port bound), anyway.local's while it is
        // held, and the engines' as DNS-SD finds them.
        let admit = Arc::new(Mutex::new(Admit::new(
            origin_list.clone(),
            host.clone(),
            run.allowed_pages(),
        )));
        let say_all: Arc<dyn Fn(Vec<Line>) + Send + Sync> = {
            let core = core.clone();
            Arc::new(move |said: Vec<Line>| {
                let mut c = lock(&core);
                for line in said {
                    c.say(clock.now().1, 0, line);
                }
            })
        };
        let said = lock_admit(&admit).set_web(bound.web);
        say_all(said);
        let metrics = match run.metrics {
            Some(port) => {
                let at = SocketAddr::from((address, port));
                let listener = metrics::bind(at)
                    .await
                    .map_err(|e| entry!(Error, Control, "cannot serve the metrics on {}: {}", at, line::other(e)))?;
                let at = listener.local_addr().unwrap_or(at);
                // AnywayEngine's MetricsURL, for a page's link: only an address a browser can
                // reach.
                if !at.ip().is_unspecified() {
                    lock(&core).set_metrics_url(format!("http://{at}{}", metrics::PATH));
                }
                lock(&core).say(
                    clock.now().1,
                    0,
                    entry!(Info, Control, "metrics: http://{}{} (Prometheus text format; read-only, to the local network only)", at, metrics::PATH),
                );
                let options = anyway_route::core::metrics::Options {
                    names: run.metrics_names,
                };
                Some(tokio::spawn(metrics::serve(listener, core.clone(), options)))
            }
            None => None,
        };
        let nmos = match run.nmos {
            Some(port) => {
                let shared = dnssd.as_ref().map(|d| d.engine.mdns().clone());
                Some(start_nmos(run, &core, clock, address, port, &bound, shared).await?)
            }
            None => None,
        };
        let held = {
            let (admit, say_all) = (admit.clone(), say_all.clone());
            Box::new(move |held: bool| {
                let said = lock_admit(&admit).set_anyway_local(held);
                say_all(said);
            })
        };
        claimer = stand_for_anyway_local(&core, clock, dnssd.as_deref(), &listening, held);
        // The devices found, for AnywayEngine's GetDevicesFound; the engine's pass tells
        // controllers.
        let browsing = dnssd.as_ref().map(|d| {
            let core = core.clone();
            let (admit, say_all) = (admit.clone(), say_all.clone());
            d.browse(move |found, origins| {
                lock(&core).set_engines(clock.now().1, found);
                let said = lock_admit(&admit).set_found(origins);
                say_all(said);
            })
        });
        let notify = {
            let slot = slot.clone();
            Box::new(move || {
                if let Some(f) = slot.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
                    f();
                }
            })
        };
        let level_hub = listening.levels.clone();
        let serving = {
            let (core, slot) = (core.clone(), slot.clone());
            let say = {
                let core = core.clone();
                move |line: Line| lock(&core).say(clock.now().1, 0, line)
            };
            let shown = listening.shown();
            let dnssd = dnssd.clone();
            tokio::spawn(keep_serving(
                server,
                move || {
                    let (core, slot, listening) = (core.clone(), slot.clone(), listening.clone());
                    let dnssd = dnssd.clone();
                    let (admit, say_all) = (admit.clone(), say_all.clone());
                    async move {
                        let (running, bound) =
                            start_server(&core, clock, &listening, &slot, dnssd.as_deref()).await?;
                        // Started again, perhaps on another port (--web 0).
                        let said = lock_admit(&admit).set_web(bound.web);
                        say_all(said);
                        Ok(running)
                    }
                },
                say,
                stop.clone(),
                shown,
                Duration::from_millis(RETRY_MS),
            ))
        };
        let first = sound.ok();
        let (sink_open, source_open) = match card {
            None => (
                opener(first, device.clone()),
                source_opener(input_device),
            ),
            Some(kind) => card_openers(&core, kind),
        };
        let mut sends = SessionSends::new(address, source_open);
        // The input device's inputs, read at start without opening it: the engine opens it only
        // when a send takes it. A virtual card is opened as before.
        if card.is_none() {
            sends.set_known_inputs(input.as_ref().ok().map(|p| p.channels));
        }
        sends.set_domain(run.domain);
        // Each send is listed the RAVENNA way too, so that a receiver that asks finds it at once,
        // not at its next SAP announcement (up to 30 s on). On the engine's own multicast DNS
        // (the AES70 announcements'), so one responder runs, as for NMOS.
        let shared = dnssd.as_ref().map(|d| d.engine.mdns().clone());
        match listing_for(run.no_announce, run.discovery, address, shared) {
            Ok(listing) => sends.set_listing(listing),
            Err(why) => {
                lock(&core).say(clock.now().1, 0, why);
            }
        }
        let mut runner = Runner::new(address, sink_open);
        runner.set_domain(run.domain);
        runner.set_may_serve(run.may_serve());
        runner.set_ptp_policy(run.ptp_policy());
        runner.set_ptp_max_step(run.ptp_max_step_ns());
        if let Some(note) = run.ptp_max_step_note() {
            lock(&core).say(clock.now().1, 0, note);
        }
        runner.set_ptp_unicast(run.ptp_unicast().unwrap_or_default());
        if let Some(note) = run.ptp_unicast_note() {
            lock(&core).say(clock.now().1, 0, note);
        }
        if run.ptp == PtpArg::Never {
            lock(&core).say(
                clock.now().1,
                0,
                "ptp: never (--ptp never): no PTP clock is started and nothing is sent to UDP 319 or 320; streams are timed by their own packets, sends by the engine's own clock",
            );
        }
        // A pinned clock role is refused when no clock may serve.
        lock(&core).set_clock_servable(run.may_serve() && !run.own_clock());
        runner.set_second_interface(run.second_interface);
        runner.set_level_hub(level_hub.clone());
        if run.no_speakers {
            // Left out later, what plays on App is not all of a sudden loud on the speakers.
            lock(&core).app_not_heard(clock.now().1);
        }
        if let Some(outputs) = (!run.no_speakers).then(|| own_outputs(&core, card)).flatten() {
            runner.set_outputs(outputs);
        }
        let engine = Engine::start_holding(
            core.clone(),
            runner,
            Box::new(sends),
            EngineOptions {
                interface: address,
                lookup: run.lookup(),
                // --discovery sap: nothing on multicast DNS, so SAP alone (no RAVENNA browse).
                discovery: (run.discovery == DiscoveryArg::Sap
                    && matches!(run.lookup(), Lookup::Multicast))
                .then(anyway_route::discover::SapOnly::starter),
                tick_ms: 50,
                clock,
                sends: run.send_rules(),
            },
            notify,
            store_held,
        )
        .map_err(|e| entry!(Error, Engine, "cannot start the engine: {}", line::other(e)))?;
        watchdog.arm(engine.heartbeat(), core.clone(), level_hub);
        sd.status(&format!("running on {address}"));
        sd.send("READY=1");
        // A named interface is followed; an address given is not.
        let mut follow = match &run.interface {
            InterfaceArg::Name(n) => Some((n.clone(), interface::Follow::new(address))),
            // Auto was made a name before the first engine.
            InterfaceArg::Address(_) | InterfaceArg::Auto => None,
        };
        let mut look_at = clock.now_ms() + interface::CHECK_MS;
        let mut moved = None;
        let mut rechoose = interface::Rechoose::new();
        let wired = |a: Ipv4Addr| {
            anyway_stream::net::link_kind(a) == anyway_stream::net::LinkKind::Wired
        };
        let mut control_at = clock.now_ms() + CONTROL_INTERFACE_MS;
        let mut sum_up = summary::Due::new(clock.now_ms());
        while !stop.load(Ordering::SeqCst) {
            seen = print_new(&core, seen);
            watchdog.beat();
            if let Some(log) = journal::log() {
                let lines = {
                    let core = lock(&core);
                    let due = sum_up.is_now(clock.now_ms(), core.health());
                    if due { summary::lines(&core) } else { Vec::new() }
                };
                lines.into_iter().for_each(|(id, line)| log.line(id, line));
                granted::lines().for_each(|line| log.say(line));
                if let Some(line) = log.news() {
                    lock(&core).say(clock.now().1, 0, line);
                }
            }
            if let Some((line, ready)) = newer.take() {
                let line = entry!(Info, Engine, "{}", line::Built(line));
                lock(&core).say(clock.now().1, 0, line);
                sd.ready(ready);
            }
            // The control network object's interface, as it is now (its link, its speed).
            if clock.now_ms() >= control_at {
                control_at = clock.now_ms() + CONTROL_INTERFACE_MS;
                let read = control_net::read(address, host_name().as_deref());
                lock(&core).set_control_interfaces(read);
            }
            if let Some((name, f)) = follow.as_mut().filter(|_| clock.now_ms() >= look_at) {
                look_at = clock.now_ms() + interface::CHECK_MS;
                let listing = interfaces();
                if auto {
                    let held = interface::pick(Some(address), &interface::addresses_of(name, &listing));
                    let best = interface::choose(&listing, wired, default_route_address());
                    let best_wired = best.as_ref().is_some_and(|(_, a)| wired(*a));
                    if let Some((to_name, to)) = rechoose.look(
                        clock.now_ms(),
                        name,
                        held.map(|a| (a, wired(a))),
                        best,
                        best_wired,
                    ) {
                        lock(&core).say(
                            clock.now().1,
                            0,
                            entry!(Info, Network, "interface: {} ({}) is a better choice than {}; the engine starts again on it", line::interface(&to_name), to, line::interface(name)),
                        );
                        rechosen = Some(to_name);
                        moved = Some(to);
                        break;
                    }
                }
                if let Some(to) = f.look(name, &listing) {
                    lock(&core).say(
                        clock.now().1,
                        0,
                        entry!(Warn, Network, "interface {}: the address changed from {} to {}; the engine starts again on it", line::interface(name), address, to),
                    );
                    moved = Some(to);
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        watchdog.disarm();
        if moved.is_none() {
            journal::tell("stopping".into());
            sd.send("STOPPING=1");
        }
        // The engine first: it withdraws the sends and fades the sound out.
        engine.stop();
        print_new(&core, seen);
        // The announcement is withdrawn as the server's future is dropped. Both tasks are
        // awaited once aborted, so that their futures, and the clones of the multicast DNS
        // engine they hold (the Dnssd, the announcement, the browser), are dropped now.
        serving.abort();
        let _ = serving.await;
        if let Some(metrics) = metrics {
            metrics.abort();
            let _ = metrics.await;
        }
        if let Some(nmos) = nmos {
            nmos.stop().await;
        }
        if let Some(browsing) = browsing {
            browsing.abort();
            let _ = browsing.await;
        }
        Ok::<Option<Ipv4Addr>, Line>(moved)
    })?;
    program.rechosen = rechosen;
    if let Some(c) = claimer.take() {
        c.stop();
    }
    // The last handle of the Dnssd: dropped, it stops multicast DNS for every handle and sends
    // the goodbyes (at most 1.5 s), here, off the runtime. On an early return (an error after
    // DNS-SD started), the same happens as `run`'s locals are dropped: the runtime, declared
    // after it, first, with every task's handle.
    drop(dnssd);
    Ok(match ended {
        None => Ended::Stopped,
        // Only a read-only engine's patch is carried: any other is in its file, or (a file
        // that could not be read) must be read again, never saved over.
        Some(to) => Ended::Readdressed(
            to,
            (mode == Mode::ReadOnly).then(|| Box::new(lock(&core).patch().clone())),
        ),
    })
}

/// The program started with no command: `run` with every option at its default.
fn default_command() -> Command {
    Cli::try_parse_from(["anyway-route", "run"])
        .ok()
        .and_then(|c| c.command)
        .expect("`run` with no options parses")
}

fn main() -> ExitCode {
    let _ = metrics::started();
    let command = Cli::parse().command.unwrap_or_else(default_command);
    match command {
        Command::Devices => devices(),
        Command::Status => {
            newer::status(&default_path());
            ExitCode::SUCCESS
        }
        Command::Report(r) => report::command(&r, host_name()),
        Command::Pair(p) => pair_command(&p),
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
mod tests {
    use super::*;

    #[test]
    fn sends_are_listed_only_when_announcing_and_on_one_address() {
        let all = DiscoveryArg::All;
        // --no-announce alone: nothing listed (streams are still looked for).
        let no = listing_for(true, all, Ipv4Addr::LOCALHOST, None)
            .err()
            .unwrap();
        assert_eq!(
            no,
            "sends are announced over SAP only, not listed the RAVENNA way (--no-announce)"
        );
        let sap = listing_for(false, DiscoveryArg::Sap, Ipv4Addr::LOCALHOST, None)
            .err()
            .unwrap();
        assert_eq!(
            sap,
            "sends are announced over SAP only, not listed the RAVENNA way (--discovery sap)"
        );
        let every = listing_for(false, all, Ipv4Addr::UNSPECIFIED, None)
            .err()
            .unwrap();
        assert!(
            every.contains("every interface (--interface 0.0.0.0)"),
            "{every}"
        );
        // A real interface with no engine multicast DNS: none started for the listing alone.
        let none = listing_for(false, all, Ipv4Addr::new(192, 0, 2, 1), None)
            .err()
            .unwrap();
        assert!(none.ends_with("multicast DNS did not start"), "{none}");
    }

    #[test]
    fn discovery_is_all_unless_sap_is_asked_for() {
        let Some(Command::Run(run)) = parse(&["run"]).unwrap().command else {
            panic!("not run");
        };
        assert_eq!(run.discovery, DiscoveryArg::All);
        assert!(!run.no_announce);
        let Some(Command::Run(sap)) = parse(&["run", "--discovery", "sap"]).unwrap().command else {
            panic!("not run");
        };
        assert_eq!(sap.discovery, DiscoveryArg::Sap);
        assert!(parse(&["run", "--discovery", "none"]).is_err());
    }

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("anyway-route").chain(args.iter().copied()))
    }

    #[test]
    fn a_patch_file_kept_under_the_old_name_is_copied_once_and_said() {
        let d = std::env::temp_dir().join(format!("anyway-route-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("old")).unwrap();
        let (new, old) = (d.join("new/patch.toml"), d.join("old/patch.toml"));
        assert_eq!(bring_legacy_patch_forward(&new, Some(&old)), None);
        std::fs::write(&old, b"version = 2\n").unwrap();
        let said = bring_legacy_patch_forward(&new, Some(&old)).expect("said");
        assert!(said.starts_with("patch file: copied from "), "{said}");
        assert_eq!(std::fs::read(&new).unwrap(), b"version = 2\n");
        assert!(old.exists(), "the old file stays");
        assert_eq!(
            bring_legacy_patch_forward(&new, Some(&old)),
            None,
            "said once"
        );
        assert_eq!(bring_legacy_patch_forward(&new, None), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Without the store's lock nothing is copied into the store: another engine may hold it
    /// by a lock this copy could not even ask for. The line says the file was left.
    #[test]
    fn an_old_patch_file_is_not_brought_into_a_store_that_is_not_locked() {
        let d = std::env::temp_dir().join(format!("anyway-route-legacy-nl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("old")).unwrap();
        let (new, old) = (d.join("new/patch.toml"), d.join("old/patch.toml"));
        assert_eq!(
            legacy_patch_note(false, &new, Some(&old)),
            None,
            "nothing to say"
        );
        std::fs::write(&old, b"version = 2\n").unwrap();
        let said = legacy_patch_note(false, &new, Some(&old)).expect("said");
        assert!(said.starts_with("patch file: not copied from "), "{said}");
        assert!(said.contains("could not be locked"), "{said}");
        assert!(!new.exists(), "nothing was written to the store");
        // With the lock it is copied, as before; with a patch file there, nothing is said.
        let said = legacy_patch_note(true, &new, Some(&old)).expect("said");
        assert!(said.starts_with("patch file: copied from "), "{said}");
        assert_eq!(legacy_patch_note(false, &new, Some(&old)), None);
        assert_eq!(legacy_patch_note(false, &new, None), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn two_services_set_to_run_on_a_mac_are_said() {
        let home = std::env::temp_dir().join(format!("anyway-route-two-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let agents = home.join("Library/LaunchAgents");
        std::fs::create_dir_all(&agents).unwrap();
        assert_eq!(two_services_line(&home), None);
        std::fs::write(agents.join("audio.anyway.route.plist"), "").unwrap();
        assert_eq!(two_services_line(&home), None, "one is as it should be");
        std::fs::write(agents.join("homebrew.mxcl.anyway-route.plist"), "").unwrap();
        let line = two_services_line(&home).expect("said");
        assert!(line.contains("brew services stop anyway-route"), "{line}");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_new_patch_with_no_sound_device_starts_headless_and_keeps_its_file() {
        let d = dir("headless");
        let Some(Command::Run(run)) = parse(&["run", "--interface", "192.0.2.10"])
            .unwrap()
            .command
        else {
            panic!("not run")
        };
        let gone: Result<DeviceSink, String> = Err("no sound card".into());
        let no_input: Result<InputProbe, String> = Err("no capture card".into());
        let path = d.0.join("patch.toml");
        let core = open_core(
            &run,
            (None, None),
            Store::at(path.clone()),
            (&gone, &no_input),
            Clock::new(),
        )
        .expect("a new patch starts with no sound device");
        {
            let c = lock(&core);
            assert!(c.patch().outputs.is_empty());
            assert!(c.patch().inputs.is_empty());
            assert!(c.patch().sends.is_empty());
        }
        drop(core);
        // The file is a real v3 patch, and is read the same on the next start.
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("version = 3"), "{text}");
        let again = open_core(
            &run,
            (None, None),
            Store::at(path.clone()),
            (&gone, &no_input),
            Clock::new(),
        )
        .expect("starts again");
        assert!(lock(&again).patch().outputs.is_empty());
    }

    #[test]
    fn a_probed_input_device_names_the_inputs_and_gets_no_default_send() {
        let d = dir("probed-input");
        let Some(Command::Run(run)) = parse(&["run", "--interface", "192.0.2.10"])
            .unwrap()
            .command
        else {
            panic!("not run")
        };
        let gone: Result<DeviceSink, String> = Err("no sound card".into());
        let probed: Result<InputProbe, String> = Ok(InputProbe {
            channels: 2,
            description: "\"Example Mic\" at 48000 Hz, 2 channels, f32 samples".into(),
        });
        let core = open_core(
            &run,
            (None, Some("Example Mic")),
            Store::at(d.0.join("patch.toml")),
            (&gone, &probed),
            Clock::new(),
        )
        .expect("starts");
        let c = lock(&core);
        assert_eq!(c.patch().inputs, input_names(2));
        assert!(
            c.patch().sends.is_empty(),
            "a device's inputs get no default send"
        );
        drop(c);
        assert_eq!(
            sound_lines(None, (&gone, None), &probed, true)[1],
            "input device: \"Example Mic\" at 48000 Hz, 2 channels, f32 samples"
        );
    }

    #[test]
    fn the_input_probe_fails_as_the_open_does_for_a_device_not_there() {
        let name = "no input device is named this 7f3c";
        let probed = probe_input(Some(name)).expect_err("no such device");
        let opened = DeviceSource::open(Some(name))
            .err()
            .expect("no such device");
        assert_eq!(probed, opened);
    }

    #[test]
    fn no_command_and_no_interface_mean_run_on_an_interface_chosen() {
        assert!(parse(&[]).unwrap().command.is_none());
        let Command::Run(run) = default_command() else {
            panic!("not run")
        };
        assert_eq!(run.interface, InterfaceArg::Auto);
        let Some(Command::Run(run)) = parse(&["run"]).unwrap().command else {
            panic!("not run")
        };
        assert_eq!(run.interface, InterfaceArg::Auto);
    }

    #[test]
    fn run_takes_an_interface() {
        let cli = parse(&["run", "--interface", "192.0.2.10"]).unwrap();
        let Some(Command::Run(run)) = cli.command else {
            panic!("not run")
        };
        assert_eq!(
            run.interface,
            InterfaceArg::Address(Ipv4Addr::new(192, 0, 2, 10))
        );
        assert_eq!((run.wait_interface, run.watchdog), (None, 30));
        assert_eq!(run.watchdog_limit(), Some(Duration::from_secs(30)));
        assert_eq!(run.mode(), Mode::Normal);
        assert_eq!(run.second_interface, None);
        assert_eq!(run.port, 65000);
        assert_eq!(run.name, None);
        assert!(run.patch.is_none() && run.device.is_none());
        assert!(run.input_device.is_none());
        assert_eq!(run.send_rules(), SendRules::default());
        assert!(!run.no_announce, "announced unless asked not to");
        let Some(Command::Run(quiet)) =
            parse(&["run", "--interface", "192.0.2.10", "--no-announce"])
                .unwrap()
                .command
        else {
            panic!("not run")
        };
        assert!(quiet.no_announce);
    }

    #[test]
    fn the_interface_may_be_named() {
        let Some(Command::Run(run)) = parse(&["run", "--interface", "eth0", "--watchdog", "0"])
            .unwrap()
            .command
        else {
            panic!("not run")
        };
        assert_eq!(run.interface, InterfaceArg::Name("eth0".into()));
        assert_eq!(run.watchdog_limit(), None);
        assert!(parse(&["run", "--interface", ""]).is_err());
    }

    /// A unit's `Environment=` lines as systemd reads them (systemd.exec(5)): space-separated
    /// assignments, each quoted whole or not at all.
    fn unit_environment(unit: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for line in unit.lines() {
            let Some(rest) = line.strip_prefix("Environment=") else {
                continue;
            };
            let mut words = Vec::new();
            let mut rest = rest.trim();
            while !rest.is_empty() {
                if let Some(quoted) = rest.strip_prefix('"') {
                    let end = quoted.find('"').expect("a closing quote");
                    words.push(&quoted[..end]);
                    rest = quoted[end + 1..].trim_start();
                } else {
                    let end = rest.find(' ').unwrap_or(rest.len());
                    words.push(&rest[..end]);
                    rest = rest[end..].trim_start();
                }
            }
            // A word that is no assignment is dropped (systemd logs it as invalid).
            for w in words {
                if let Some((k, v)) = w.split_once('=') {
                    out.push((k.to_string(), v.to_string()));
                }
            }
        }
        out
    }

    /// The program's arguments a unit's `ExecStart=` gives, with its default environment (no
    /// EnvironmentFile): `$NAME` split at spaces, as systemd does.
    fn unit_argv(unit: &str) -> Vec<String> {
        let env = unit_environment(unit);
        let exec = unit
            .lines()
            .find_map(|l| l.strip_prefix("ExecStart="))
            .expect("an ExecStart line");
        let mut argv = Vec::new();
        for word in exec.split_whitespace() {
            if let Some(name) = word.strip_prefix('$') {
                let value = env
                    .iter()
                    .rev()
                    .find(|(k, _)| k == name)
                    .map(|(_, v)| v.as_str())
                    .unwrap_or("");
                argv.extend(value.split_whitespace().map(str::to_string));
            } else {
                argv.push(word.to_string());
            }
        }
        argv
    }

    #[test]
    fn each_service_unit_starts_the_program_with_the_arguments_meant() {
        // The system unit names eth0 (a Raspberry Pi's); the user unit, which install.sh puts
        // in place, leaves the choice to the program.
        for (unit, interface) in [
            (
                include_str!("../../../dist/systemd/anyway-route.service"),
                InterfaceArg::Name("eth0".into()),
            ),
            (
                include_str!("../../../dist/systemd/user/anyway-route.service"),
                InterfaceArg::Auto,
            ),
        ] {
            let argv = unit_argv(unit);
            assert!(argv[0].ends_with("/anyway-route"), "{argv:?}");
            let cli = Cli::try_parse_from(argv.iter().map(String::as_str))
                .unwrap_or_else(|e| panic!("{argv:?}: {e}"));
            let Some(Command::Run(run)) = cli.command else {
                panic!("not run: {argv:?}");
            };
            assert_eq!(run.interface, interface, "{argv:?}");
        }
        // The reader is systemd's: unquoted, the value would end at the space.
        assert_eq!(
            unit_environment("Environment=A=--interface eth0\n"),
            [("A".to_string(), "--interface".to_string())]
        );
    }

    fn run_of(args: &[&str]) -> Box<Run> {
        let mut all = vec!["run", "--interface", "192.0.2.10"];
        all.extend_from_slice(args);
        match parse(&all).unwrap().command {
            Some(Command::Run(run)) => run,
            _ => panic!("not run"),
        }
    }

    #[test]
    fn the_state_and_log_folders_and_the_modes_say_where_the_files_are() {
        let default = || PathBuf::from("/default/patch.toml");
        let plain = run_of(&[]).storage(default);
        assert_eq!(plain.patch, PathBuf::from("/default/patch.toml"));
        assert_eq!(plain.log, Some(PathBuf::from("/default/patch.log")));
        assert_eq!(plain.mode, Mode::Normal);

        let state = run_of(&["--state-dir", "/state"]).storage(default);
        assert_eq!(state.patch, PathBuf::from("/state/patch.toml"));
        assert_eq!(state.log, Some(PathBuf::from("/state/patch.log")));

        let logged = run_of(&["--state-dir", "/state", "--log-dir", "/ram"]).storage(default);
        assert_eq!(logged.log, Some(PathBuf::from("/ram/patch.log")));

        // A mode that writes nothing keeps no log beside the patch file, only one asked for.
        let ro = run_of(&["--patch", "/image/patch.toml", "--read-only"]).storage(default);
        assert_eq!(
            (ro.patch.clone(), ro.log.clone(), ro.mode),
            (PathBuf::from("/image/patch.toml"), None, Mode::ReadOnly)
        );
        let pinned = run_of(&["--pinned", "--log-dir", "/ram"]).storage(default);
        assert_eq!(pinned.mode, Mode::Pinned);
        assert_eq!(pinned.log, Some(PathBuf::from("/ram/patch.log")));

        let base = ["run", "--interface", "192.0.2.10"];
        let with = |extra: &[&str]| {
            let mut all = base.to_vec();
            all.extend_from_slice(extra);
            parse(&all)
        };
        assert!(with(&["--read-only", "--pinned"]).is_err());
        assert!(with(&["--patch", "/p.toml", "--state-dir", "/s"]).is_err());
    }

    #[test]
    fn run_takes_the_three_options() {
        let cli = parse(&[
            "run",
            "--interface",
            "192.0.2.10",
            "--input-device",
            "Example Mic",
            "--send-on-wifi",
            "--send-own-clock",
        ])
        .unwrap();
        let Some(Command::Run(run)) = cli.command else {
            panic!("not run")
        };
        assert_eq!(run.input_device.as_deref(), Some("Example Mic"));
        assert_eq!(
            run.send_rules(),
            SendRules {
                allow_wifi: true,
                clock: SendClock::Own
            }
        );
        let wifi_only = parse(&["run", "--interface", "192.0.2.10", "--send-on-wifi"]).unwrap();
        let Some(Command::Run(run)) = wifi_only.command else {
            panic!("not run")
        };
        assert_eq!(
            run.send_rules(),
            SendRules {
                allow_wifi: true,
                clock: SendClock::Ptp { domain: 0 }
            }
        );
    }

    #[test]
    fn another_interface_on_the_engines_network_is_said() {
        let a = |s: &str| s.parse::<Ipv4Addr>().unwrap();
        let mask = a("255.255.255.128");
        let listing = vec![
            ("lo".to_string(), vec![(a("127.0.0.1"), a("255.0.0.0"))]),
            ("eth0".to_string(), vec![(a("192.0.2.10"), mask)]),
            ("wlan0".to_string(), vec![(a("192.0.2.11"), mask)]),
            // Another network: not said.
            (
                "eth1".to_string(),
                vec![(a("198.51.100.10"), a("255.255.255.0"))],
            ),
        ];
        assert_eq!(
            same_network_line(a("192.0.2.10"), &listing).unwrap(),
            "interface: wlan0 (192.0.2.11) on the same network as eth0 (192.0.2.10): the engine serves 192.0.2.10 only, and is announced there only; this computer's own name may give the other address"
        );
        // Outside the /25: another network.
        let mut apart = listing.clone();
        apart[2].1 = vec![(a("192.0.2.200"), mask)];
        assert_eq!(same_network_line(a("192.0.2.10"), &apart), None);
        // One interface, the second network's, loopback, an address not listed: nothing said.
        assert_eq!(same_network_line(a("198.51.100.10"), &listing), None);
        assert_eq!(same_network_line(a("127.0.0.1"), &listing), None);
        assert_eq!(same_network_line(a("203.0.113.1"), &listing), None);
    }

    #[test]
    fn a_second_interface_is_checked_and_said() {
        let first = Ipv4Addr::new(192, 0, 2, 10);
        let second = Ipv4Addr::new(198, 51, 100, 10);
        let local = [first, second];
        assert_eq!(
            second_interface_line(None, first, &local).unwrap(),
            "second paths: on 192.0.2.10 (no --second-interface)"
        );
        assert_eq!(
            second_interface_line(Some(second), first, &local).unwrap(),
            "second paths: on 198.51.100.10"
        );
        assert!(second_interface_line(Some(second), first, &[first])
            .unwrap()
            .contains("not an address of this machine now"));
        for refused in [Ipv4Addr::UNSPECIFIED, first, Ipv4Addr::new(239, 1, 2, 3)] {
            assert!(
                second_interface_line(Some(refused), first, &local).is_err(),
                "{refused}"
            );
        }
    }

    #[test]
    fn paths_saved_on_other_interfaces_are_said_at_start() {
        let dir = std::env::temp_dir().join(format!("anyway-route-paths-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ip = |n: u8| Ipv4Addr::new(192, 0, 2, n);
        let listed = [("eth0".to_string(), ip(1)), ("eth1".to_string(), ip(2))];
        let paired = ["\"Desk\"".to_string()];
        let at = |a: u8, b: u8, paired: &[String]| {
            paths_moved_line(&dir, true, &listed, [ip(a), ip(b)], paired)
        };
        assert_eq!(at(1, 2, &paired), None, "the first start");
        assert_eq!(at(1, 2, &paired), None);
        // Swapped: said, once.
        let line = at(2, 1, &paired).unwrap();
        assert!(line.contains("the first path on eth1 (192.0.2.2), last time on eth0"));
        assert!(line.contains("the second path on eth0") && line.contains("Desk"));
        assert_eq!(at(2, 1, &paired), None);
        // No subscription has two paths: nothing to say. One interface for both: said.
        assert_eq!(at(1, 2, &[]), None);
        let line = at(1, 1, &paired).unwrap();
        assert!(line.contains("second path on eth0") && !line.contains("first path on"));
        // The same interface at another address is the same network.
        let listed = [("eth0".to_string(), ip(9))];
        assert_eq!(
            paths_moved_line(&dir, true, &listed, [ip(9), ip(9)], &paired),
            None
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_second_interface_is_taken_for_second_paths() {
        let cli = parse(&[
            "run",
            "--interface",
            "192.0.2.10",
            "--second-interface",
            "198.51.100.10",
        ])
        .unwrap();
        let Some(Command::Run(run)) = cli.command else {
            panic!("not run")
        };
        assert_eq!(run.second_interface, Some(Ipv4Addr::new(198, 51, 100, 10)));
        assert!(parse(&[
            "run",
            "--interface",
            "192.0.2.10",
            "--second-interface",
            "x"
        ])
        .is_err());
    }

    #[test]
    fn the_ptp_domain_and_no_serve_are_taken_as_paradiso_takes_them() {
        let default = parse(&["run", "--interface", "192.0.2.10"]).unwrap();
        let Some(Command::Run(run)) = default.command else {
            panic!("not run")
        };
        assert_eq!((run.domain, run.no_serve), (0, false));
        for flag in ["--domain", "--ptp-domain"] {
            let cli =
                parse(&["run", "--interface", "192.0.2.10", flag, "7", "--no-serve"]).unwrap();
            let Some(Command::Run(run)) = cli.command else {
                panic!("not run")
            };
            assert_eq!((run.domain, run.no_serve), (7, true));
            assert_eq!(
                run.send_rules(),
                SendRules {
                    allow_wifi: false,
                    clock: SendClock::Ptp { domain: 7 }
                }
            );
        }
        // A domain is 0 to 255, as Paradiso's own --domain.
        assert!(parse(&["run", "--interface", "192.0.2.10", "--domain", "256"]).is_err());
        assert!(parse(&["run", "--interface", "192.0.2.10", "--domain", "255"]).is_ok());
    }

    // F66: the opt-in step guard, in milliseconds; off by default.
    #[test]
    fn ptp_max_step_is_off_by_default_and_taken_in_milliseconds() {
        let run_of = |args: &[&str]| {
            let Some(Command::Run(run)) = parse(args).unwrap().command else {
                panic!("not run")
            };
            run
        };
        assert_eq!(
            run_of(&["run", "--interface", "192.0.2.10"]).ptp_max_step_ns(),
            None
        );
        let on = run_of(&["run", "--interface", "192.0.2.10", "--ptp-max-step", "50"]);
        assert_eq!(on.ptp_max_step_ns(), Some(50_000_000));
        // Stream slews anything within 1 ms: a smaller guard would hold slews' steps too; 0 or
        // less, or past an hour, is refused.
        for bad in ["0", "-5", "3600001", "x"] {
            assert!(
                parse(&["run", "--interface", "192.0.2.10", "--ptp-max-step", bad]).is_err(),
                "{bad}"
            );
        }
        assert!(parse(&["run", "--interface", "192.0.2.10", "--ptp-max-step", "1"]).is_ok());
        // Said at start, or that it has no effect with --ptp never.
        assert_eq!(
            run_of(&["run", "--interface", "192.0.2.10"]).ptp_max_step_note(),
            None
        );
        assert!(on
            .ptp_max_step_note()
            .unwrap()
            .contains("beyond 50 ms is held"));
        let never = run_of(&[
            "run",
            "--interface",
            "192.0.2.10",
            "--ptp",
            "never",
            "--ptp-max-step",
            "50",
        ]);
        assert!(never.ptp_max_step_note().unwrap().contains("no effect"));
    }

    #[test]
    fn ptp_by_address_is_off_by_default_and_follows_or_serves() {
        let run_of = |more: &[&str]| {
            let args = [&["run", "--interface", "192.0.2.10"], more].concat();
            match parse(&args).map(|c| c.command) {
                Ok(Some(Command::Run(run))) => Some(run),
                _ => None,
            }
        };
        let off = run_of(&[]).unwrap();
        assert_eq!(off.ptp_unicast(), Ok(UnicastConfig::default()));
        assert!(off.may_serve() && off.ptp_unicast_note().is_none());
        let leader = "--ptp-unicast-leader";
        let two = run_of(&[leader, "192.0.2.1", leader, "198.51.100.7"]).unwrap();
        let all: Vec<IpAddr> = two
            .ptp_unicast()
            .unwrap()
            .leaders
            .iter()
            .map(|a| a.ip())
            .collect();
        assert_eq!(all.len(), 2);
        assert!(!two.may_serve(), "it follows only");
        let note = two.ptp_unicast_note().unwrap();
        assert!(
            note.contains("follows by address, 192.0.2.1, 198.51.100.7"),
            "{note}"
        );
        let serve = "--ptp-unicast-serve";
        let serves = run_of(&[serve, "--ptp-unicast-client", "198.51.100.8"]).unwrap();
        let by_address = serves.ptp_unicast().unwrap();
        assert!(by_address.serve && serves.may_serve());
        assert!(by_address.clients.contains("198.51.100.8".parse().unwrap()));
        for bad in [
            &[serve, leader, "192.0.2.1"][..],
            &[serve, "--no-serve"],
            &["--ptp-unicast-client", "192.0.2.1"],
            &[leader, "clock.example"],
        ] {
            assert!(run_of(bad).is_none(), "{bad:?}");
        }
        // Not one machine's address, and too many.
        assert!(run_of(&[leader, "224.0.1.129"])
            .unwrap()
            .ptp_unicast()
            .is_err());
        let nine: Vec<String> = (1..=9).map(|n| format!("192.0.2.{n}")).collect();
        let nine: Vec<&str> = nine.iter().flat_map(|a| [leader, a]).collect();
        assert!(run_of(&nine).unwrap().ptp_unicast().is_err());
        let never = run_of(&[serve, "--ptp", "never"]).unwrap();
        assert!(never.ptp_unicast_note().unwrap().contains("no effect"));
    }

    #[test]
    fn ptp_never_is_no_ptp_and_sends_on_the_engines_own_clock() {
        let run_of = |args: &[&str]| {
            let Some(Command::Run(run)) = parse(args).unwrap().command else {
                panic!("not run")
            };
            run
        };
        let default = run_of(&["run", "--interface", "192.0.2.10"]);
        assert_eq!(default.ptp, PtpArg::Auto);
        assert_eq!(default.ptp_policy(), PtpPolicy::Auto);
        assert!(default.may_serve() && !default.own_clock());
        let auto = run_of(&["run", "--interface", "192.0.2.10", "--ptp", "auto"]);
        assert_eq!(auto.ptp_policy(), PtpPolicy::Auto);
        let never = run_of(&[
            "run",
            "--interface",
            "192.0.2.10",
            "--ptp",
            "never",
            "--domain",
            "7",
        ]);
        assert_eq!(never.ptp_policy(), PtpPolicy::Never);
        assert!(!never.may_serve() && never.own_clock());
        assert_eq!(
            never.send_rules(),
            SendRules {
                allow_wifi: false,
                clock: SendClock::Own
            }
        );
        assert!(parse(&["run", "--interface", "192.0.2.10", "--ptp", "sometimes"]).is_err());
        // --ptp-domain is still the domain, not --ptp.
        assert_eq!(
            run_of(&["run", "--interface", "192.0.2.10", "--ptp-domain", "9"]).domain,
            9
        );
    }

    #[test]
    fn two_engines_on_one_computer_do_not_share_a_default_send_name() {
        let first = default_send_name(None, "desk", DEFAULT_PORT);
        let second = default_send_name(None, "desk", 65_010);
        assert_eq!(first, "desk");
        assert_eq!(second, "desk (65010)");
        assert_eq!(default_send_name(Some("Stage"), "desk", 65_010), "Stage");
        assert_eq!(default_send_name(Some(" "), "desk", DEFAULT_PORT), "desk");
    }

    #[test]
    fn the_send_name_is_the_computers_and_a_host_name_up_to_its_first_dot() {
        let host = NameKind::Host;
        let computer = NameKind::Computer;
        assert_eq!(
            computer_name(Some("example-host.example.com\n"), host),
            "example-host"
        );
        // A name a person gave a Mac keeps its dots.
        assert_eq!(computer_name(Some("Studio 2.0\n"), computer), "Studio 2.0");
        assert_eq!(
            computer_name(Some("Example Studio Mac\n"), computer),
            "Example Studio Mac"
        );
        assert_eq!(computer_name(Some("  \n"), computer), "Anyway Route");
        assert_eq!(computer_name(Some(".example.com"), host), "Anyway Route");
        assert_eq!(computer_name(None, host), "Anyway Route");
        assert!(!send_name().is_empty());
        assert_eq!(input_names(2), ["In 1", "In 2"]);
    }

    #[test]
    fn an_input_device_given_that_differs_from_the_patch_is_saved_with_a_line() {
        let d = dir("input-device");
        let path = d.0.join("patch.toml");
        let core: Shared = Arc::new(Mutex::new(Core::open(
            Store::at(path.clone()),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )));
        assert_eq!(stored_input_device(&path), None);
        adopt_input_device(&core, None, 2_000);
        assert_eq!(
            stored_input_device(&path),
            None,
            "nothing given, nothing saved"
        );
        adopt_input_device(&core, Some("Example Mic"), 2_000);
        assert_eq!(stored_input_device(&path).as_deref(), Some("Example Mic"));
        let newest = lock(&core).history().newest(1);
        assert!(newest[0].line.contains("Example Mic"), "{newest:?}");
    }

    struct Mic;
    impl DescribedSource for Mic {
        fn described(&self) -> String {
            "\"Example Mic\"".into()
        }
    }

    #[test]
    fn a_card_says_the_card_and_nothing_of_a_device_not_available() {
        let (sound, input) = (
            Err::<(), _>(NOT_PROBED.to_string()),
            Err::<Mic, _>(NOT_PROBED.to_string()),
        );
        for kind in [CardKind::Virtual, CardKind::Null] {
            for speakers in [true, false] {
                let lines = sound_lines(Some(kind), (&sound, None), &input, speakers);
                assert_eq!(lines.len(), 1, "{lines:?}");
                assert!(
                    lines[0].starts_with(&format!("sound card: {}", kind.words())),
                    "{lines:?}"
                );
                assert!(
                    !lines[0].contains("not available") && !lines[0].contains("trying again"),
                    "{lines:?}"
                );
            }
        }
        let null = sound_lines(Some(CardKind::Null), (&sound, None), &input, true);
        assert!(!null[0].contains("speakers"), "{null:?}");
        if OWN_OUTPUTS {
            let on = sound_lines(Some(CardKind::Virtual), (&sound, None), &input, true);
            assert!(
                on[0].ends_with("beside it in the matrix (--no-speakers: not)"),
                "{on:?}"
            );
            let off = sound_lines(Some(CardKind::Virtual), (&sound, None), &input, false);
            assert!(
                off[0].ends_with("are not offered (--no-speakers)"),
                "{off:?}"
            );
        }
    }

    #[test]
    fn a_device_says_what_it_opened_or_why_not() {
        let opened = sound_lines(
            None,
            (&Ok::<(), String>(()), Some(&"device: \"Example\"".into())),
            &Ok::<Mic, String>(Mic),
            true,
        );
        assert_eq!(
            opened,
            ["device: \"Example\"", "input device: \"Example Mic\""]
        );
        let missing = sound_lines(
            None,
            (&Err::<(), _>("no such device".to_string()), None),
            &Err::<Mic, _>("none".to_string()),
            true,
        );
        assert_eq!(
            missing,
            [
                "device: not available (no such device); trying again",
                "input device: not available (none); trying again"
            ]
        );
        // A card asked for and refused (a pinned patch keeps the device): not probed, opened as
        // the engine starts.
        let refused = sound_lines(
            None,
            (&Err::<(), _>(NOT_PROBED.to_string()), None),
            &Err::<Mic, _>(NOT_PROBED.to_string()),
            true,
        );
        assert_eq!(
            refused,
            [
                "device: opened as the engine starts",
                "input device: opened as the engine starts"
            ]
        );
    }

    #[test]
    fn the_lines_naming_device_patch_and_address_come_before_the_history() {
        let d = dir("start-order");
        let path = d.0.join("patch.toml");
        let core: Shared = Arc::new(Mutex::new(Core::open(
            Store::at(path.clone()),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )));
        adopt_input_device(&core, Some("Example Mic"), 2_000);
        let history_len = lock(&core).history().since(0).len();
        assert!(history_len > 0, "the test needs history made before start");
        let addr: SocketAddr = "127.0.0.1:65000".parse().unwrap();
        let mut described: Vec<Line> = vec!["device: \"Example\" at 48000 Hz".into()];
        described.extend(describe_lines(
            &core,
            &path,
            Bound {
                tcp: addr,
                web: None,
                core_web: None,
                page_here: true,
            },
            None,
        ));
        let report = start_report(&core, described);
        assert!(report.stderr.is_empty(), "{:?}", report.stderr);
        let at = |needle: &str| {
            report
                .stdout
                .iter()
                .position(|l| l.contains(needle))
                .unwrap_or_else(|| panic!("no line with {needle:?}: {:?}", report.stdout))
        };
        let (device, file, aes70) = (at("device:"), at("patch file:"), at("AES70: 127.0.0.1"));
        assert_eq!(
            report.stdout[aes70 + 1],
            format!("source (AGPL-3.0-or-later): {SOURCE}")
        );
        let first_history = at("Example Mic");
        assert!(
            device < file && file < aes70 && aes70 < first_history,
            "{:?}",
            report.stdout
        );
        assert_eq!(report.stdout.len() - first_history, history_len);
        assert_eq!(report.seen, lock(&core).history().newest(1)[0].seq);
    }

    #[test]
    fn an_unreadable_patch_is_said_on_stderr_not_among_the_start_lines() {
        let d = dir("start-unreadable");
        let path = d.0.join("patch.toml");
        std::fs::write(&path, b"not a patch \xff\xfe").unwrap();
        let core: Shared = Arc::new(Mutex::new(Core::open(
            Store::at(path),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )));
        let report = start_report(&core, vec!["AES70: x".into()]);
        assert!(
            report.stderr.iter().any(|l| l.contains(UNREADABLE)),
            "{:?}",
            report.stderr
        );
        assert!(report.stdout.iter().all(|l| !l.contains(UNREADABLE)));
        assert_eq!(report.stdout[0], "AES70: x");
    }

    #[test]
    fn a_bind_that_fails_still_says_the_unreadable_patch_and_the_history_first() {
        let d = dir("bind-fails");
        let path = d.0.join("patch.toml");
        std::fs::write(&path, b"not a patch \xff\xfe").unwrap();
        let core: Shared = Arc::new(Mutex::new(Core::open(
            Store::at(path.clone()),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )));
        lock(&core).say(2_000, 0, "an example history line".to_string());
        // A port that is taken, on loopback.
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = taken.local_addr().unwrap();
        let slot: NotifySlot = Arc::new(Mutex::new(None));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let failed = rt.block_on(async {
            bind_and_report(
                &core,
                Clock::new(),
                &mut Listening {
                    tcp: addr,
                    web: None,
                    web_optional: false,
                    core_web: None,
                    core_web_optional: false,
                    core_web_hosts: Vec::new(),
                    page: Page::Here,
                    levels: Arc::default(),
                },
                &path,
                vec!["device: \"Example\"".into()],
                (&slot, None),
                None,
                (&mut out, &mut err),
            )
            .await
            .err()
        });
        let failed = failed.expect("the bind fails");
        assert!(failed.contains("cannot listen on"), "{failed}");
        let (out, err) = (
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        );
        assert!(err.contains(UNREADABLE), "{err}");
        assert!(out.starts_with("device: \"Example\"\n"), "{out}");
        assert!(!out.contains("AES70:"), "no address to say: {out}");
        assert!(
            out.contains("an example history line"),
            "the history is said: {out}"
        );
    }

    /// The head of the answer to a WebSocket upgrade of `/` at `addr`, sent with `origin`.
    async fn upgrade(addr: SocketAddr, origin: &str) -> String {
        upgrade_as(addr, &addr.to_string(), origin).await
    }

    /// A WebSocket upgrade to `addr` naming `host` in its Host, from a page of `origin`: the
    /// answer's head.
    async fn upgrade_as(addr: SocketAddr, host: &str, origin: &str) -> String {
        let head = format!(
            "GET / HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\
             Origin: {origin}\r\n\r\n"
        );
        request(addr, &head).await
    }

    /// Sends `head` to `addr`; the answer's head.
    async fn request(addr: SocketAddr, head: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(head.as_bytes()).await.unwrap();
        let mut answer = Vec::new();
        let mut byte = [0u8; 1];
        while !answer.ends_with(b"\r\n\r\n") {
            if s.read(&mut byte).await.unwrap() == 0 {
                break;
            }
            answer.push(byte[0]);
        }
        String::from_utf8_lossy(&answer).into_owned()
    }

    #[test]
    fn the_metrics_are_served_read_only_on_their_own_port() {
        let d = dir("metrics");
        let core: Shared = Arc::new(Mutex::new(Core::open(
            Store::at(d.0.join("patch.toml")),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let listener = metrics::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
                .await
                .unwrap();
            let addr = listener.local_addr().unwrap();
            let task = tokio::spawn(metrics::serve(listener, core.clone(), Default::default()));
            let get = |extra: &str| format!("GET /metrics HTTP/1.1\r\nHost: {addr}\r\n{extra}\r\n");
            let answer = request_all(addr, &get("")).await;
            assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
            assert!(
                answer.contains("Content-Type: text/plain; version=0.0.4; charset=utf-8\r\n"),
                "{answer}"
            );
            assert!(
                answer.contains("\r\n\r\n# HELP anyway_route_info "),
                "{answer}"
            );
            assert!(answer.contains("anyway_route_clock_role{role=\"none\"} 1\n"));
            assert!(answer.contains("anyway_route_uptime_seconds "), "{answer}");
            assert!(
                !answer.contains("anyway_route_start_time_seconds 0\n"),
                "{answer}"
            );
            assert!(
                answer.contains("anyway_route_patch_state{state=\"ok\"} 1\n"),
                "{answer}"
            );
            let page = request_all(addr, &get("Origin: http://127.0.0.1:8080\r\n")).await;
            assert!(page.starts_with("HTTP/1.1 403 "), "{page}");
            let rebound = request_all(
                addr,
                "GET /metrics HTTP/1.1\r\nHost: metrics.example\r\n\r\n",
            )
            .await;
            assert!(rebound.starts_with("HTTP/1.1 403 "), "{rebound}");
            let other = request_all(addr, &format!("GET / HTTP/1.1\r\nHost: {addr}\r\n\r\n")).await;
            assert!(other.starts_with("HTTP/1.1 404 "), "{other}");
            let post = request_all(
                addr,
                &format!("POST /metrics HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
            )
            .await;
            assert!(post.starts_with("HTTP/1.1 405 "), "{post}");
            assert!(post.contains("Allow: GET, HEAD\r\n"), "{post}");
            let head = request_all(
                addr,
                &format!("HEAD /metrics HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
            )
            .await;
            assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
            assert!(head.ends_with("\r\n\r\n"), "no body: {head}");
            task.abort();
        });
    }

    /// Sends `head` to `addr`; the whole answer, to the close.
    async fn request_all(addr: SocketAddr, head: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(head.as_bytes()).await.unwrap();
        let mut answer = Vec::new();
        s.read_to_end(&mut answer).await.unwrap();
        String::from_utf8_lossy(&answer).into_owned()
    }

    #[test]
    fn metrics_names_needs_metrics() {
        let base = ["run", "--interface", "127.0.0.1"];
        assert!(parse(&[&base[..], &["--metrics-names"]].concat()).is_err());
        let Some(Command::Run(r)) =
            parse(&[&base[..], &["--metrics", "9100", "--metrics-names"]].concat())
                .unwrap()
                .command
        else {
            panic!("not run");
        };
        assert_eq!((r.metrics, r.metrics_names), (Some(9100), true));
        let Some(Command::Run(r)) = parse(&base).unwrap().command else {
            panic!("not run");
        };
        assert_eq!(r.metrics, None, "off unless asked for");
    }

    #[cfg(feature = "page")]
    #[test]
    fn the_page_is_served_and_its_websocket_opened_under_anyway_local() {
        let list = OriginList::with_limit(ORIGIN_LIMIT);
        let d = dir("anyway-local");
        let core: Shared = Arc::new(Mutex::new(Core::open(
            Store::at(d.0.join("patch.toml")),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )));
        let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
        let listening = Listening {
            tcp: loopback,
            web: Some((loopback, Run::web_options(page::EMBEDDED, &list))),
            web_optional: false,
            core_web: None,
            core_web_optional: false,
            core_web_hosts: Vec::new(),
            page: Page::Here,
            levels: Arc::default(),
        };
        let slot: NotifySlot = Arc::new(Mutex::new(None));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (running, bound) = start_server(&core, Clock::new(), &listening, &slot, None)
                .await
                .expect("binds on loopback");
            // The control network object is told the OCP.1 port as bound and the interface
            // it is on; with no announcement, no service name.
            {
                let core = lock(&core);
                let control = core.control_network();
                assert_eq!(control.port, bound.tcp.port());
                assert_ne!(control.port, 0);
                assert_eq!(control.interfaces.len(), 1, "{control:?}");
                assert_eq!(control.interfaces[0].address, "127.0.0.1");
                assert_eq!(control.service_name, None);
            }
            let web = bound.web.expect("a web listener");
            // Held (by this engine, or a holder found): the page under the name is let in.
            set_origins(
                &list,
                &known_origins(web, None, true),
                &dnssd::Origins::default(),
            );
            let serving = tokio::spawn(running);
            let patience = Duration::from_secs(20);
            let named = format!("{}:{}", claim::NAME, claim::PORT);
            // The page itself, asked for by the name.
            let get = format!("GET / HTTP/1.1\r\nHost: {named}\r\nConnection: close\r\n\r\n");
            let head = tokio::time::timeout(patience, request(web, &get))
                .await
                .unwrap();
            assert!(head.starts_with("HTTP/1.1 200"), "{head}");
            // Its WebSocket, from the page under the name (the same host), and another engine's,
            // reached by address from that page.
            let origin = format!("http://{named}");
            for host in [named.clone(), web.to_string()] {
                let head = tokio::time::timeout(patience, upgrade_as(web, &host, &origin))
                    .await
                    .unwrap();
                assert!(head.starts_with("HTTP/1.1 101"), "{host}: {head}");
            }
            // A name off the local network is still refused.
            let get =
                "GET / HTTP/1.1\r\nHost: anyway.example.com:8080\r\nConnection: close\r\n\r\n";
            let head = tokio::time::timeout(patience, request(web, get))
                .await
                .unwrap();
            assert!(head.starts_with("HTTP/1.1 4"), "{head}");
            serving.abort();
        });
    }

    /// F40: an engine that serves no page answers no file, opens its WebSocket to the pages let
    /// in as any engine does, and says no page of its own (WebURL empty); one that names where
    /// its page is answers its own address with the link there, and says that address.
    #[test]
    fn an_engine_without_the_page_serves_the_websocket_alone() {
        let d = dir("no-page");
        let core: Shared = Arc::new(Mutex::new(Core::open(
            Store::at(d.0.join("patch.toml")),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )));
        let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let patience = Duration::from_secs(20);
        let host = "http://169.254.2.20:8080";
        for (extra, status, url) in [
            (&["--no-page"][..], "HTTP/1.1 404", String::new()),
            (&["--page-at", host], "HTTP/1.1 200", format!("{host}/")),
        ] {
            let args = [&["run", "--interface", "127.0.0.1"][..], extra].concat();
            let Some(Command::Run(run)) = parse(&args).unwrap().command else {
                panic!("not run")
            };
            let list = OriginList::with_limit(ORIGIN_LIMIT);
            let (options, _) = run.page(&list, None).unwrap();
            let listening = Listening {
                tcp: loopback,
                web: Some((loopback, options.expect("a web listener"))),
                web_optional: false,
                core_web: None,
                core_web_optional: false,
                core_web_hosts: Vec::new(),
                page: run.page_where(),
                levels: Arc::default(),
            };
            let slot: NotifySlot = Arc::new(Mutex::new(None));
            rt.block_on(async {
                let (running, bound) = start_server(&core, Clock::new(), &listening, &slot, None)
                    .await
                    .expect("binds on loopback");
                let web = bound.web.expect("a web listener");
                assert!(!bound.page_here);
                assert_eq!(lock(&core).web_url(), url, "{extra:?}");
                let mut admit = Admit::new(list.clone(), None, run.allowed_pages());
                admit.set_web(Some(web));
                let serving = tokio::spawn(running);
                let get = format!(
                    "GET / HTTP/1.1\r\nHost: {web}\r\nAccept-Encoding: gzip\r\nConnection: close\r\n\r\n"
                );
                let answer = tokio::time::timeout(patience, request_all(web, &get))
                    .await
                    .unwrap();
                assert!(answer.starts_with(status), "{extra:?}: {answer}");
                assert_eq!(
                    answer.contains(&format!("href=\"{host}/\"")),
                    !url.is_empty(),
                    "{answer}"
                );
                for path in ["/page.mjs", "/anyway_control_web_bg.wasm", "/version.json"] {
                    let get = format!(
                        "GET {path} HTTP/1.1\r\nHost: {web}\r\nAccept-Encoding: gzip\r\nConnection: close\r\n\r\n"
                    );
                    let head = tokio::time::timeout(patience, request(web, &get))
                        .await
                        .unwrap();
                    assert!(head.starts_with("HTTP/1.1 404"), "{path}: {head}");
                }
                // The page of the machine named may open the WebSocket; with --no-page, only
                // the pages DNS-SD finds (none here), so that one is refused.
                let head = tokio::time::timeout(patience, upgrade(web, host))
                    .await
                    .unwrap();
                let want = if url.is_empty() { "HTTP/1.1 403" } else { "HTTP/1.1 101" };
                assert!(head.starts_with(want), "{extra:?}: {head}");
                // A controller that is no browser page (no Origin) is let in, as on any engine.
                let plain = format!(
                    "GET / HTTP/1.1\r\nHost: {web}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
                     Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
                );
                let head = tokio::time::timeout(patience, request(web, &plain))
                    .await
                    .unwrap();
                assert!(head.starts_with("HTTP/1.1 101"), "{extra:?}: {head}");
                serving.abort();
            });
        }
    }

    /// F40: the page built in is gzipped only, but for its index; with it, what the engine
    /// says it serves.
    #[cfg(feature = "page")]
    #[test]
    fn the_page_built_in_is_served_gzipped_with_the_engines_version() {
        let d = dir("gzip-only");
        let core: Shared = Arc::new(Mutex::new(Core::open(
            Store::at(d.0.join("patch.toml")),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )));
        let Some(Command::Run(run)) = parse(&["run", "--interface", "127.0.0.1"]).unwrap().command
        else {
            panic!("not run")
        };
        let list = OriginList::with_limit(ORIGIN_LIMIT);
        let (options, _) = run.page(&list, None).unwrap();
        let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
        let listening = Listening {
            tcp: loopback,
            web: Some((loopback, options.unwrap())),
            web_optional: false,
            core_web: None,
            core_web_optional: false,
            core_web_hosts: Vec::new(),
            page: run.page_where(),
            levels: Arc::default(),
        };
        let slot: NotifySlot = Arc::new(Mutex::new(None));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (running, bound) = start_server(&core, Clock::new(), &listening, &slot, None)
                .await
                .expect("binds on loopback");
            let web = bound.web.expect("a web listener");
            assert!(bound.page_here);
            let serving = tokio::spawn(running);
            let patience = Duration::from_secs(20);
            let get = |path: &str, gzip: bool| {
                let accept = if gzip {
                    "Accept-Encoding: gzip\r\n"
                } else {
                    ""
                };
                format!("GET {path} HTTP/1.1\r\nHost: {web}\r\n{accept}Connection: close\r\n\r\n")
            };
            for (path, gzip, status) in [
                ("/", true, "HTTP/1.1 200"),
                ("/", false, "HTTP/1.1 200"),
                ("/page.mjs", true, "HTTP/1.1 200"),
                ("/page.mjs", false, "HTTP/1.1 406"),
                ("/anyway_control_web_bg.wasm", true, "HTTP/1.1 200"),
                ("/anyway_control_web_rest.wasm", true, "HTTP/1.1 200"),
                ("/anyway_control_web_rest.wasm", false, "HTTP/1.1 406"),
                ("/version.json", false, "HTTP/1.1 200"),
            ] {
                let head = tokio::time::timeout(patience, request(web, &get(path, gzip)))
                    .await
                    .unwrap();
                assert!(head.starts_with(status), "{path} gzip {gzip}: {head}");
                if path.ends_with(".wasm") && gzip {
                    assert!(
                        head.contains("Content-Type: application/wasm\r\n"),
                        "{head}"
                    );
                    assert!(head.contains("Content-Encoding: gzip\r\n"), "{head}");
                }
            }
            let version =
                tokio::time::timeout(patience, request_all(web, &get("/version.json", false)))
                    .await
                    .unwrap();
            let body = version.split("\r\n\r\n").nth(1).unwrap_or_default();
            assert_eq!(
                body,
                format!(
                    "{{\"engine\":\"{}\",\"page\":\"{}\"}}\n",
                    env!("CARGO_PKG_VERSION"),
                    page::page_id(page::EMBEDDED).expect("the build's ID")
                )
            );
            serving.abort();
        });
    }

    #[test]
    fn the_engines_txt_keys_are_its_identity_state_and_firmware() {
        let d = dir("txt-keys");
        let mut core = Core::open(
            Store::at(d.0.join("patch.toml")),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        );
        core.set_identity(anyway_route::core::core::Identity {
            aid: [9; 16],
            caps: control::ENGINE_CAPS,
        });
        let keys = anyway_keys(&core);
        assert_eq!(keys.aid, [9; 16]);
        assert_eq!(keys.caps, control::ENGINE_CAPS);
        assert_eq!(keys.st, 0);
        // major.minor.build, build from ANYWAY_BUILD at build time (0 without it).
        assert_eq!(
            keys.fw,
            format!(
                "{}.{}.{}",
                env!("CARGO_PKG_VERSION_MAJOR"),
                env!("CARGO_PKG_VERSION_MINOR"),
                control::build_number()
            )
        );
        assert_eq!(keys.validate(), Ok(()));
        // Pinned: locked.
        let pinned = Core::open(
            Store::at(d.0.join("pinned.toml")).with_mode(anyway_route::core::store::Mode::Pinned),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        );
        assert_eq!(anyway_keys(&pinned).st, 1 << 1);
    }

    #[test]
    fn an_allowed_pages_host_is_taken_from_its_origin() {
        assert_eq!(
            origin_host("http://Studio.example:8080").as_deref(),
            Some("studio.example")
        );
        assert_eq!(
            origin_host("http://198.51.100.7").as_deref(),
            Some("198.51.100.7")
        );
        assert_eq!(
            origin_host("http://[2001:db8::7]:80").as_deref(),
            Some("[2001:db8::7]")
        );
        assert_eq!(
            origin_host("studio.local:65080").as_deref(),
            Some("studio.local")
        );
        assert_eq!(origin_host("http://"), None);
    }

    #[test]
    fn the_device_cores_listener_lets_in_local_pages_and_the_allowed_ones() {
        let d = dir("core-web-allow");
        let core: Shared = Arc::new(Mutex::new(Core::open(
            Store::at(d.0.join("patch.toml")),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )));
        let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
        let listening = Listening {
            tcp: loopback,
            web: None,
            web_optional: false,
            core_web: Some(loopback),
            core_web_optional: false,
            core_web_hosts: ["http://studio.example:8080"]
                .iter()
                .filter_map(|o| origin_host(o))
                .collect(),
            page: Page::Here,
            levels: Arc::default(),
        };
        let slot: NotifySlot = Arc::new(Mutex::new(None));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (running, bound) = start_server(&core, Clock::new(), &listening, &slot, None)
                .await
                .expect("binds on loopback");
            let ws = bound.core_web.expect("the device core's listener");
            let serving = tokio::spawn(running);
            let patience = Duration::from_secs(20);
            let host = ws.to_string();
            for (origin, let_in) in [
                ("http://studio.local:8080", true),
                ("http://studio.example:8080", true),
                ("http://elsewhere.example", false),
            ] {
                let head = tokio::time::timeout(patience, upgrade_as(ws, &host, origin))
                    .await
                    .unwrap();
                assert_eq!(head.starts_with("HTTP/1.1 101"), let_in, "{origin}: {head}");
            }
            serving.abort();
        });
    }

    #[test]
    fn the_web_listener_lets_in_the_pages_of_engines_found_and_no_other() {
        let d = dir("origins");
        let core: Shared = Arc::new(Mutex::new(Core::open(
            Store::at(d.0.join("patch.toml")),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )));
        let loopback = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
        let list = OriginList::with_limit(ORIGIN_LIMIT);
        let listening = Listening {
            tcp: loopback,
            web: Some((loopback, Run::web_options(page::EMBEDDED, &list))),
            web_optional: false,
            core_web: None,
            core_web_optional: false,
            core_web_hosts: Vec::new(),
            page: Page::Here,
            levels: Arc::default(),
        };
        let slot: NotifySlot = Arc::new(Mutex::new(None));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (running, bound) = start_server(&core, Clock::new(), &listening, &slot, None)
                .await
                .expect("binds on loopback");
            let web = bound.web.expect("a web listener");
            assert_eq!(lock(&core).web_url(), format!("http://{web}/"));
            let serving = tokio::spawn(running);
            let patience = Duration::from_secs(20);
            let answer = |origin: String| async move {
                tokio::time::timeout(patience, upgrade(web, &origin))
                    .await
                    .expect("in time")
            };
            // Another engine found by DNS-SD serves a page at 127.0.0.2:8080.
            let found = dnssd::Origins {
                list: vec!["http://127.0.0.2:8080".into()],
                ..Default::default()
            };
            let said = set_origins(&list, &known_origins(web, None, false), &found);
            assert!(said.is_empty(), "{said:?}");
            // This engine's own page, and the engine's found: let in.
            for origin in [format!("http://{web}"), "http://127.0.0.2:8080".into()] {
                let head = answer(origin.clone()).await;
                assert!(head.starts_with("HTTP/1.1 101"), "{origin}: {head}");
            }
            // A page of the local network that no engine announced (a router's), one from the
            // internet, one not over http: refused.
            for origin in [
                "http://192.168.1.1",
                "http://localhost:8080",
                "http://example.com",
                "https://localhost:8080",
                "null",
            ] {
                let head = answer(origin.into()).await;
                assert!(head.starts_with("HTTP/1.1 403"), "{origin}: {head}");
            }
            // The engine leaves: its page is refused from then on.
            set_origins(
                &list,
                &known_origins(web, None, false),
                &dnssd::Origins::default(),
            );
            let head = answer("http://127.0.0.2:8080".into()).await;
            assert!(head.starts_with("HTTP/1.1 403"), "{head}");
            serving.abort();
        });
    }

    #[test]
    fn the_known_origins_come_first_and_a_full_list_or_a_bad_entry_is_said() {
        let web: SocketAddr = "192.0.2.10:8080".parse().unwrap();
        assert_eq!(
            known_origins(web, Some("studio"), true),
            [
                "http://anyway.local:8080",
                "http://192.0.2.10:8080",
                "http://studio.local:8080"
            ]
        );
        assert_eq!(
            known_origins(web, Some("studio"), false),
            ["http://192.0.2.10:8080", "http://studio.local:8080"]
        );
        let list = OriginList::with_limit(4);
        let found = dnssd::Origins {
            list: vec![
                "http://192.0.2.20:8080".into(),
                "http://192.0.2.21:8080".into(),
                "http://bad name.local:8080".into(),
            ],
            skipped: vec!["ストゥディオ.local (of \"Wide\")".into()],
            refused: vec!["http://attacker.example:8080 (of \"Public\")".into()],
        };
        let said = set_origins(&list, &known_origins(web, Some("studio"), true), &found);
        assert!(
            list.contains("http://anyway.local:8080") && list.contains("http://192.0.2.20:8080")
        );
        assert_eq!(list.len(), 4);
        assert_eq!(
            said,
            [
                "web: the list of engine pages let in is full (4); left out: http://192.0.2.21:8080".to_string(),
                "web: not an origin of a page, left out: \"http://bad name.local:8080\"".to_string(),
                "web: a name that is not ASCII is left out (no IDNA conversion): ストゥディオ.local (of \"Wide\")".to_string(),
                "web: not on the local network, left out: http://attacker.example:8080 (of \"Public\")".to_string(),
            ]
        );
    }

    #[test]
    fn the_pages_let_in_follow_the_port_bound_and_anyway_local_only_while_it_is_held() {
        let list = OriginList::with_limit(ORIGIN_LIMIT);
        let mut admit = Admit::new(list.clone(), Some("studio".into()), Vec::new());
        // --web 0: the port the system gave, not 0.
        admit.set_web(Some("127.0.0.1:41234".parse().unwrap()));
        assert!(list.contains("http://127.0.0.1:41234"));
        assert!(list.contains("http://studio.local:41234"));
        assert!(!list.contains("http://127.0.0.1:0"));
        // Not held by this engine, no holder found: not let in.
        assert!(!list.contains("http://anyway.local:8080"));
        admit.set_anyway_local(true);
        assert!(list.contains("http://anyway.local:8080"));
        admit.set_anyway_local(false);
        assert!(!list.contains("http://anyway.local:8080"));
        // Started again on another port: the new one, not the old.
        admit.set_web(Some("127.0.0.1:41235".parse().unwrap()));
        assert!(list.contains("http://127.0.0.1:41235"));
        assert!(!list.contains("http://127.0.0.1:41234"));
    }

    #[test]
    fn a_page_found_off_the_local_network_is_said_once() {
        let list = OriginList::with_limit(ORIGIN_LIMIT);
        let mut admit = Admit::new(list.clone(), None, Vec::new());
        admit.set_web(Some("127.0.0.1:8080".parse().unwrap()));
        let public = dnssd::Origins {
            list: vec!["http://127.0.0.2:8080".into()],
            refused: vec!["http://attacker.example:8080 (of \"Public\")".into()],
            ..Default::default()
        };
        let line =
            "web: not on the local network, left out: http://attacker.example:8080 (of \"Public\")";
        assert_eq!(admit.set_found(public.clone()), [line]);
        assert!(!list.contains("http://attacker.example:8080"));
        // Found again, and other changes: not said again.
        assert!(admit.set_found(public.clone()).is_empty());
        assert!(admit.set_anyway_local(true).is_empty());
        let more = dnssd::Origins {
            list: vec!["http://127.0.0.3:8080".into()],
            ..public
        };
        assert!(admit.set_found(more).is_empty());
    }

    #[test]
    fn the_page_is_on_by_default_on_port_8080_and_web_and_no_web_change_it() {
        let base = ["run", "--interface", "192.0.2.10"];
        let with = |extra: &[&str]| parse(&[&base[..], extra].concat());
        let Some(Command::Run(plain)) = with(&[]).unwrap().command else {
            panic!("not run")
        };
        assert_eq!(plain.web_port(), Some(DEFAULT_WEB_PORT));
        assert_eq!(DEFAULT_WEB_PORT, 8080);
        assert!(plain.web_is_default());
        let (options, lines) = plain.page(&OriginList::new(), None).unwrap();
        let options = options.expect("a web listener");
        assert_eq!(options.origin_policy, OriginPolicy::Listed);
        if cfg!(feature = "page") {
            assert_eq!(
                options.files.len(),
                page::EMBEDDED.len() + 1,
                "the page built in, and what the engine says it serves"
            );
            assert_eq!(lines, ["page: the routing page built into this program"]);
        } else {
            // Built without a page: as with --no-page, and said so.
            assert_eq!(plain.page_where(), Page::None);
            assert!(options.files.is_empty());
            assert_eq!(
                lines,
                ["page: none is built into this program (--page <dir> serves one): only AES70 over WebSocket on its web port, for the pages other engines serve"]
            );
        }

        let Some(Command::Run(web)) = with(&["--web", "9000"]).unwrap().command else {
            panic!("not run")
        };
        assert_eq!((web.web_port(), web.web_is_default()), (Some(9000), false));

        let Some(Command::Run(off)) = with(&["--no-web"]).unwrap().command else {
            panic!("not run")
        };
        assert_eq!(off.web_port(), None);
        let (options, lines) = off.page(&OriginList::new(), None).unwrap();
        assert!(options.is_none(), "no web listener");
        assert_eq!(lines, ["web: off (--no-web): no routing page"]);
        assert!(with(&["--no-web", "--web", "9000"]).is_err());
        assert!(with(&["--no-web", "--page", "somewhere"]).is_err());

        let Some(Command::Run(missing)) = with(&["--page", "/no/such/page/dir"]).unwrap().command
        else {
            panic!("not run")
        };
        let e = missing.page(&OriginList::new(), None).expect_err("refused");
        assert!(e.starts_with("--page: cannot read "), "{e}");
    }

    #[cfg(feature = "page")]
    #[test]
    fn the_page_served_carries_what_the_engine_says_it_serves() {
        let Some(Command::Run(plain)) = parse(&["run", "--interface", "192.0.2.10"])
            .unwrap()
            .command
        else {
            panic!("not run")
        };
        assert_eq!(plain.page_where(), Page::Here);
        let (files, _) = plain.page_files().unwrap();
        let files = files.unwrap();
        assert_eq!(files.len(), page::EMBEDDED.len() + 1);
        let v = files
            .iter()
            .find(|f| f.path == page::VERSION_PATH)
            .expect("version.json");
        let text = std::str::from_utf8(v.bytes).unwrap();
        assert!(
            text.starts_with(&format!(
                "{{\"engine\":\"{}\",\"page\":\"",
                env!("CARGO_PKG_VERSION")
            )),
            "{text}"
        );
        // Made once: an engine started again serves the same table.
        let (again, _) = plain.page_files().unwrap();
        assert!(std::ptr::eq(files, again.unwrap()));
    }

    #[test]
    fn no_page_serves_the_websocket_alone_and_page_at_points_to_another_machine() {
        let base = ["run", "--interface", "192.0.2.10"];
        let with = |extra: &[&str]| parse(&[&base[..], extra].concat());
        let run = |extra: &[&str]| match with(extra).unwrap().command {
            Some(Command::Run(r)) => r,
            _ => panic!("not run"),
        };

        let none = run(&["--no-page"]);
        assert_eq!(none.page_where(), Page::None);
        assert!(!none.serves_page(), "not announced as a page host");
        assert_eq!(run(&[]).serves_page(), cfg!(feature = "page"));
        assert!(!run(&["--no-web"]).serves_page());
        assert_eq!(
            none.web_port(),
            Some(DEFAULT_WEB_PORT),
            "the listener stays"
        );
        let (options, lines) = none.page(&OriginList::new(), None).unwrap();
        let options = options.expect("a web listener, for the WebSocket");
        assert!(options.files.is_empty(), "no file is served");
        assert_eq!(options.origin_policy, OriginPolicy::Listed);
        assert_eq!(
            lines,
            ["page: none (--no-page): this engine serves only AES70 over WebSocket on its web port, for the pages other engines serve"]
        );
        assert!(none.allowed_pages().is_empty());

        let at = run(&[
            "--page-at",
            "http://169.254.2.20:8080",
            "--allow-page",
            "http://192.0.2.30:8080",
        ]);
        assert_eq!(
            at.page_where(),
            Page::At("http://169.254.2.20:8080/".into())
        );
        assert!(!at.serves_page());
        assert_eq!(
            at.allowed_pages(),
            ["http://192.0.2.30:8080", "http://169.254.2.20:8080"],
            "the page's origin is let in, after the ones given"
        );
        // No pairing code is added to a page that is not here.
        let pairing = Some(("Desk", "192.0.2.10:65000".parse().unwrap()));
        let (options, lines) = at.page(&OriginList::new(), pairing).unwrap();
        let files = options.expect("a web listener").files;
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "/index.html");
        assert!(std::str::from_utf8(files[0].bytes)
            .unwrap()
            .contains("href=\"http://169.254.2.20:8080/\""));
        assert_eq!(
            lines,
            ["page: served by another machine, at http://169.254.2.20:8080/ (--page-at): this engine serves only AES70 over WebSocket on its web port, and lets that page in"]
        );
        let (_, lines) = run(&["--page-at", "http://203.0.113.9/"])
            .page(&OriginList::new(), None)
            .unwrap();
        assert!(
            lines[0].ends_with("can control this engine"),
            "off the local network: warned: {lines:?}"
        );

        for bad in [
            &["--no-page", "--no-web"][..],
            &["--no-page", "--page", "somewhere"],
            &["--page-at", "http://192.0.2.20:8080", "--no-web"],
            &["--page-at", "http://192.0.2.20:8080", "--page", "somewhere"],
            &["--page-at", "https://192.0.2.20/"],
            &["--page-at", "192.0.2.20:8080"],
        ] {
            assert!(with(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_web_url_is_where_the_page_is() {
        let web = Some("192.0.2.10:8080".parse().unwrap());
        assert_eq!(web_url(web, &Page::Here), "http://192.0.2.10:8080/");
        assert_eq!(web_url(web, &Page::None), "");
        assert_eq!(
            web_url(web, &Page::At("http://192.0.2.20:8080/".into())),
            "http://192.0.2.20:8080/"
        );
        assert_eq!(web_url(None, &Page::Here), "");
    }

    #[test]
    fn allow_page_takes_well_formed_origins_and_may_be_repeated() {
        let base = ["run", "--interface", "127.0.0.1"];
        let with = |extra: &[&str]| parse(&[&base[..], extra].concat());
        let Some(Command::Run(two)) = with(&[
            "--allow-page",
            "http://127.0.0.1:41000",
            "--allow-page",
            "http://studio.local:8080",
        ])
        .unwrap()
        .command
        else {
            panic!("not run")
        };
        assert_eq!(
            two.allow_page,
            ["http://127.0.0.1:41000", "http://studio.local:8080"]
        );
        for bad in [
            "not an origin",
            "http://127.0.0.1:41000/page",
            "ftp://127.0.0.1",
        ] {
            assert!(with(&["--allow-page", bad]).is_err(), "{bad}");
        }
        assert!(with(&["--no-web", "--allow-page", "http://127.0.0.1:41000"]).is_err());
    }

    #[test]
    fn each_page_allowed_is_said_and_one_off_the_local_network_with_a_warning() {
        let allowed = [
            "http://127.0.0.1:41000".to_string(),
            "http://[::1]:41000".to_string(),
            "http://Studio.local:8080".to_string(),
            "http://169.254.2.20:8080".to_string(),
            "http://attacker.example:8080".to_string(),
            "http://203.0.113.9".to_string(),
        ];
        let lines = allow_page_lines(&allowed);
        assert_eq!(lines.len(), allowed.len());
        for (line, origin) in lines.iter().zip(&allowed) {
            assert!(
                line.starts_with(&format!(
                    "web: also letting in pages from {origin} (--allow-page)"
                )),
                "{line}"
            );
        }
        for line in &lines[..4] {
            assert!(!line.contains("warning"), "{line}");
        }
        for line in &lines[4..] {
            assert!(
                line.ends_with(
                    "; warning: its host is not on the local network, so a page served there \
                     (from the internet, say) can control this engine"
                ),
                "{line}"
            );
        }
    }

    #[test]
    fn the_pages_allowed_on_the_command_line_stay_listed_whatever_dns_sd_finds() {
        let list = OriginList::with_limit(ORIGIN_LIMIT);
        let allowed = vec!["http://127.0.0.1:41000".to_string()];
        let mut admit = Admit::new(list.clone(), None, allowed);
        admit.set_web(Some("127.0.0.1:41001".parse().unwrap()));
        assert!(list.contains("http://127.0.0.1:41000"));
        admit.set_found(dnssd::Origins {
            list: vec!["http://127.0.0.3:8080".into()],
            ..Default::default()
        });
        admit.set_anyway_local(true);
        admit.set_found(dnssd::Origins::default());
        admit.set_web(Some("127.0.0.1:41002".parse().unwrap()));
        assert!(list.contains("http://127.0.0.1:41000"));
        assert!(!list.contains("http://127.0.0.3:8080"));
    }

    #[test]
    fn the_web_url_is_the_page_address_as_bound() {
        assert_eq!(page_url(None), "");
        assert_eq!(
            page_url(Some("192.0.2.10:8080".parse().unwrap())),
            "http://192.0.2.10:8080/"
        );
        assert_eq!(
            page_url(Some("0.0.0.0:8080".parse().unwrap())),
            "",
            "bound to every interface: no one address to give"
        );
    }

    #[test]
    fn the_web_line_says_the_page_and_its_websocket() {
        let d = dir("web-line");
        let path = d.0.join("patch.toml");
        let core: Shared = Arc::new(Mutex::new(Core::open(
            Store::at(path.clone()),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )));
        let bound = Bound {
            tcp: "192.0.2.10:65000".parse().unwrap(),
            web: Some("192.0.2.10:8080".parse().unwrap()),
            core_web: None,
            page_here: true,
        };
        let lines = describe_lines(&core, &path, bound, Some("studio"));
        assert_eq!(
            lines[1],
            "AES70: 192.0.2.10:65000 (control is open to everyone on this network: any controller that reaches the engine can change it)"
        );
        assert_eq!(
            lines[3],
            "web: http://studio.local:8080/ (the routing page, by this computer's name)"
        );
        assert_eq!(
            lines[4],
            "web: http://192.0.2.10:8080/ (the routing page by address; AES70 over WebSocket at ws://192.0.2.10:8080/)"
        );
        // No name known: the address only. Bound to every interface: the name only.
        let lines = describe_lines(&core, &path, bound, None);
        assert!(
            lines[3].starts_with("web: http://192.0.2.10:8080/ "),
            "{lines:?}"
        );
        // No page here (--no-page, --page-at): the WebSocket alone is said.
        let bare = Bound {
            page_here: false,
            ..bound
        };
        let lines = describe_lines(&core, &path, bare, Some("studio"));
        assert_eq!(
            lines[3],
            "web: AES70 over WebSocket at ws://192.0.2.10:8080/ (no routing page here)"
        );
        assert!(
            !lines.iter().any(|l| l.contains("the routing page")),
            "{lines:?}"
        );
        let every = Bound {
            web: Some("0.0.0.0:8080".parse().unwrap()),
            ..bound
        };
        let lines = describe_lines(&core, &path, every, Some("studio"));
        assert_eq!(
            lines[3],
            "web: http://studio.local:8080/ (the routing page, by this computer's name)"
        );
        assert_eq!(
            lines[4],
            "web: on port 8080 of every interface (AES70 over WebSocket there too)"
        );
    }

    /// On Windows, the name is the DNS host name, as `hostname` prints it (not the NetBIOS
    /// `COMPUTERNAME`).
    #[cfg(windows)]
    #[test]
    fn the_windows_name_is_the_dns_host_name() {
        let printed = std::process::Command::new("hostname").output().unwrap();
        let printed = String::from_utf8(printed.stdout).unwrap();
        assert_eq!(host_name().as_deref(), Some(printed.trim()));
    }

    #[test]
    fn the_name_for_the_link_is_the_hosts_first_label_if_multicast_dns_can_carry_it() {
        assert_eq!(local_name(Some("studio\n")), Some("studio".into()));
        assert_eq!(
            local_name(Some("Studio-2.example.org")),
            Some("studio-2".into())
        );
        assert_eq!(local_name(Some("studio.local")), Some("studio".into()));
        for none in [
            None,
            Some(""),
            Some("  "),
            Some("my studio"),
            Some("-x"),
            Some("x_y"),
        ] {
            assert_eq!(local_name(none), None, "{none:?}");
        }
        assert_eq!(
            local_name(Some(&"a".repeat(64))),
            None,
            "longer than a label"
        );
    }

    #[test]
    fn a_taken_default_web_port_is_said_and_the_engine_goes_on_without_the_page() {
        let d = dir("web-taken");
        let path = d.0.join("patch.toml");
        let core: Shared = Arc::new(Mutex::new(Core::open(
            Store::at(path.clone()),
            None,
            "Anyway Route test",
            None,
            vec!["Out 1".into()],
            true,
            0,
            1_000,
        )));
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let web = taken.local_addr().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let mut listening = Listening {
                tcp: "127.0.0.1:0".parse().unwrap(),
                web: Some((web, Run::web_options(page::EMBEDDED, &OriginList::new()))),
                web_optional: true,
                core_web: None,
                core_web_optional: false,
            core_web_hosts: Vec::new(),
            page: Page::Here,
                levels: Arc::default(),
            };
            let slot: NotifySlot = Arc::new(Mutex::new(None));
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let started = bind_and_report(
                &core,
                Clock::new(),
                &mut listening,
                &path,
                Vec::new(),
                (&slot, None),
                None,
                (&mut out, &mut err),
            )
            .await;
            assert!(started.is_ok(), "goes on: {:?}", started.err());
            let out = String::from_utf8(out).unwrap();
            let want = format!(
                "web: port {} of 127.0.0.1 is taken, so the routing page is not served (--web <port> to choose another, --no-web to say none)",
                web.port()
            );
            assert!(out.contains(&want), "{out}");
            assert!(!out.contains("web: http://"), "{out}");
            assert!(listening.web.is_none(), "restarts go on without it");
            assert_eq!(lock(&core).web_url(), "");
        });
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
        let Some(Command::Run(run)) = cli.command else {
            panic!("not run")
        };
        assert!(matches!(run.lookup(), Lookup::Dns { .. }));
    }

    #[test]
    fn a_control_character_in_a_history_line_is_not_printed() {
        let mut history = anyway_route::core::history::History::new(None);
        let e = history
            .add(0, 1, "renamed to x\n00:00:00 [engine] forged\x1b[2J")
            .unwrap()
            .clone();
        let printed = format_line(e.time.epoch_ms(), e.endpoint, &e.line);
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
        let d = std::env::temp_dir().join(format!("anyway-route-cli-{}-{tag}", std::process::id()));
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
                "Anyway Route test",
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
            move |line: Line| said.lock().unwrap().push(line.to_string())
        };
        let addr = SocketAddr::from(([192, 0, 2, 10], 65000)).to_string();
        let serving = tokio::spawn(keep_serving(
            failed,
            start,
            say,
            stop.clone(),
            addr.clone(),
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
            move |line: Line| said.lock().unwrap().push(line.to_string())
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
    fn the_page_serves_the_pairing_code_beside_its_files_unless_on_loopback() {
        let at: SocketAddr = "192.0.2.10:65000".parse().unwrap();
        let (files, link) = with_pairing(page::EMBEDDED, "Desk", at).expect("a code");
        assert_eq!(link, "anyway://engine?v=1&name=Desk&a=192.0.2.10:65000");
        assert_eq!(files.len(), page::EMBEDDED.len() + 1);
        let svg = files
            .iter()
            .find(|f| f.path == pair::SVG_PATH)
            .expect("/pair.svg");
        assert_eq!(svg.content_type, "image/svg+xml");
        assert!(svg.bytes.starts_with(b"<svg "));
        // Made again (a new address): the old code is replaced, not served twice.
        let (again, _) = with_pairing(files, "Desk", at).unwrap();
        assert_eq!(again.len(), files.len());
        assert!(with_pairing(page::EMBEDDED, "Desk", "127.0.0.1:65000".parse().unwrap()).is_none());
    }

    #[test]
    fn pair_takes_the_runs_interface_and_port() {
        let cli = Cli::try_parse_from([
            "anyway-route",
            "pair",
            "--interface",
            "192.0.2.10",
            "--port",
            "65010",
            "--name",
            "Desk",
        ])
        .unwrap();
        let Some(Command::Pair(p)) = cli.command else {
            panic!("pair")
        };
        assert_eq!(
            p.interface,
            InterfaceArg::Address(Ipv4Addr::new(192, 0, 2, 10))
        );
        assert_eq!(
            (p.port, p.name.as_deref(), p.invert),
            (65010, Some("Desk"), false)
        );
    }

    #[test]
    fn pair_takes_only_a_dynamic_port() {
        let at = |port: &str| Cli::try_parse_from(["anyway-route", "pair", "--port", port]);
        assert!(at("49152").is_ok() && at("65535").is_ok());
        assert!(at("49151").is_err() && at("8080").is_err() && at("0").is_err());
    }

    #[test]
    fn devices_takes_nothing() {
        assert!(matches!(
            parse(&["devices"]).unwrap().command,
            Some(Command::Devices)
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
