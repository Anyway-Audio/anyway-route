// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The program's commands and options, and what `run`'s say.

use super::*;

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
pub(super) struct Cli {
    /// None: `run` with every option at its default (the program started with no arguments).
    #[command(subcommand)]
    pub(super) command: Option<Command>,
}

#[derive(Subcommand)]
pub(super) enum Command {
    /// Runs the engine and its AES70 server until Ctrl-C (what the program does when given no
    /// command)
    Run(Box<Run>),
    /// Lists the output and input devices
    Devices,
    /// Says which Anyway Card driver Core Audio runs now (its version, as the driver gives it)
    /// and whether it is the one this program is built for. Exit status 0: it is; 1: it is
    /// another; 2: it could not be read (not installed, or Core Audio did not answer within
    /// 3 s). The package's installer runs it after it restarts Core Audio.
    #[cfg(target_os = "macos")]
    CardVersion,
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
    /// Sets this computer up as a box nobody logs in to: the engine as the system service, from
    /// boot, with the patch of the service so far; a hardware watchdog, the system's log in
    /// memory, security updates by themselves. Needs root and the package. Safe to run again
    #[cfg(target_os = "linux")]
    Headless(Headless),
}

#[cfg(target_os = "linux")]
#[derive(Args)]
pub(super) struct Headless {
    /// The sound card, as `run --card` [default: null, none; on a second run, as it is]
    #[arg(long, value_enum, conflicts_with = "undo")]
    pub(super) card: Option<CardArg>,
    /// Puts back what was there before the first run
    #[arg(long)]
    pub(super) undo: bool,
}

#[derive(Args)]
pub(super) struct Pair {
    /// The interface the engine runs on, as `run --interface` takes it (`auto`: the one the
    /// program would choose)
    #[arg(long, value_parser = interface::parse, default_value = "auto")]
    pub(super) interface: InterfaceArg,
    /// The AES70 port, as `run --port` (49152 to 65535)
    #[arg(long, default_value_t = 65000, value_parser = clap::value_parser!(u16).range(49152..))]
    pub(super) port: u16,
    /// The engine's name [default: the patch file's, else the program's model name]
    #[arg(long)]
    pub(super) name: Option<String>,
    /// The patch file the name is read from, as `run --patch`
    #[arg(long, conflicts_with = "state_dir")]
    pub(super) patch: Option<PathBuf>,
    /// The engine's state folder the name is read from, as `run --state-dir`
    #[arg(long, value_name = "DIR")]
    pub(super) state_dir: Option<PathBuf>,
    /// Print only the link, no code
    #[arg(long)]
    pub(super) link_only: bool,
    /// Draw the code for a terminal with a light ground (by default it is drawn for a dark one)
    #[arg(long)]
    pub(super) invert: bool,
}

/// `--card`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(super) enum CardArg {
    Device,
    Virtual,
    Null,
}

/// `--discovery`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub(super) enum DiscoveryArg {
    /// SAP and RAVENNA (multicast DNS), as always.
    #[default]
    All,
    /// SAP only; nothing on multicast DNS.
    Sap,
}

/// `--profile`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub(super) enum ProfileArg {
    /// A computer: up to 32 streams played and 16 sent, 1,024 devices listed.
    #[default]
    Ordinary,
    /// A device with little memory: up to 8 streams played and 4 sent, 128 devices listed.
    Small,
}

impl ProfileArg {
    pub(super) fn profile(self) -> Profile {
        match self {
            ProfileArg::Ordinary => Profile::Ordinary,
            ProfileArg::Small => Profile::Small,
        }
    }
}

/// `--kind`: what kind of engine this is for the Dante output blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(super) enum KindArg {
    /// An engine on a Pi or a small device.
    Node,
    /// An engine on a PC.
    Conductor,
}

/// The kind of engine: as `--kind` says, else a conductor on macOS and Windows, and on Linux on
/// x86_64 with the ordinary profile; a node otherwise (CALL).
pub(super) fn engine_kind(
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
pub(super) enum PtpArg {
    /// PTP where a stream or a send names it, with packet-timed fallback (`PtpPolicy::Auto`).
    #[default]
    Auto,
    /// No PTP at all (`PtpPolicy::Never`).
    Never,
}

impl CardArg {
    pub(super) fn kind(self) -> Option<CardKind> {
        match self {
            CardArg::Device => None,
            CardArg::Virtual => Some(CardKind::Virtual),
            CardArg::Null => Some(CardKind::Null),
        }
    }
}

#[derive(Args)]
pub(super) struct Run {
    /// The network interface that carries the audio, by its IPv4 address or its name (as the
    /// system lists it: `eth0`, `en0`, `Ethernet`); AES70 listens on it too. By name, the
    /// engine takes the interface's address and follows it when it changes (a DHCP renewal, a
    /// link-local fallback), starting again on the new one. `auto` (the default): the program
    /// chooses one at start (a wired one first, then the one the default route leaves by; one with
    /// only a link-local address last; never a container's, a VPN's or loopback), says which, and
    /// follows it by its name
    #[arg(long, value_parser = interface::parse, default_value = "auto")]
    pub(super) interface: InterfaceArg,
    /// At start, wait this long for the --interface address to be there (a machine starting
    /// before its network), saying so once, instead of failing at once; then the program ends
    /// with an error, for a supervisor to start it again. Not given: wait with no end, looking
    /// at longer and longer intervals (up to 10 s), and start the moment the address is there.
    /// 0: do not wait
    #[arg(long, value_name = "SECONDS")]
    pub(super) wait_interface: Option<u64>,
    /// For tests: the machine's interfaces are read from this file (a name and an IPv4 address
    /// on each line), read again at each look, in place of the system's list.
    #[arg(long, value_name = "FILE", hide = true)]
    pub(super) interfaces_from: Option<PathBuf>,
    /// End the program (status 70) when the engine's pass, or the loop that serves AES70, has
    /// not gone round for this long, so that a supervisor starts it again. 0: no watchdog
    #[arg(long, value_name = "SECONDS", default_value_t = 30)]
    pub(super) watchdog: u64,
    /// End the program (status 70) also when the sound card's thread has stood still for this long
    /// (5 at least), so that a supervisor starts it again. After 3 such ends it goes on without, and
    /// an alert says so, until the sound has gone well for 10 minutes. 0: never
    #[arg(long, value_name = "SECONDS", default_value_t = 0)]
    pub(super) watchdog_sound: u64,
    /// The address of the network interface a subscription's second path (SMPTE ST 2022-7)
    /// comes in on, normally on a second network; the --interface address when not given. Not
    /// saved: only for this run
    #[arg(long)]
    pub(super) second_interface: Option<Ipv4Addr>,
    /// Part of the sound device's name; the patch's device when not given, and saved to the
    /// patch when it differs (the default output when neither names one)
    #[arg(long)]
    pub(super) device: Option<String>,
    /// Part of the sound input device's name, which the sends are fed from; the patch's input
    /// device when not given, and saved to the patch when it differs (the default input when
    /// neither names one)
    #[arg(long)]
    pub(super) input_device: Option<String>,
    /// The sound card: `device` (the hardware device: --device and --input-device; its outputs
    /// and inputs are fixed), `virtual` (the system's virtual sound card, whose outputs and
    /// inputs are set on the routing page: PipeWire's on Linux, built with the feature
    /// `pipewire`), or `null` (a virtual card in the engine alone: nothing on the machine hears
    /// it and its inputs are silence; streams are still received and sent, for routing on a
    /// machine with no sound). The patch's when not given, and saved to the patch when it
    /// differs (`device` when neither says)
    #[arg(long, value_enum)]
    pub(super) card: Option<CardArg>,
    /// Play on none of this computer's own sound outputs: the speakers and the others are not in
    /// the matrix, and what is routed to them stays routed, silent. Not saved: only for this run
    #[arg(long)]
    pub(super) no_speakers: bool,
    /// Send on a network that is not wired (Wi-Fi, or a link whose kind is not known), on the
    /// engine's own clock, marked high latency. Not saved: only for this run
    #[arg(long)]
    pub(super) send_on_wifi: bool,
    /// Time the sends by the engine's own clock, not by PTP; no PTP clock is served. Not
    /// saved: only for this run
    #[arg(long)]
    pub(super) send_own_clock: bool,
    /// Send a sound card's inputs no sooner than any other input: 25 ms after their capture. Without
    /// it a USB card opened directly on Linux (an ALSA `hw:` device) is sent after 12 ms, so that two
    /// microphones, one on such a card and one on another computer, are 13 ms apart. Not saved: only
    /// for this run
    #[arg(long)]
    pub(super) inputs_in_step: bool,
    /// PTP domain: the sends are timed in it, and a received stream that names traceable time
    /// and no domain. Not saved: only for this run
    #[arg(long, visible_alias = "ptp-domain", default_value_t = 0)]
    pub(super) domain: u8,
    /// Only follow PTP: never serve time, even when sending and no leader is heard. Not
    /// saved: only for this run
    #[arg(long)]
    pub(super) no_serve: bool,
    /// `auto`: PTP where a stream or a send names it, with packet-timed fallback, as always.
    /// `never`: no PTP at all: no PTP clock is started, so nothing is sent to UDP 319 or 320;
    /// every stream is timed by its own packets, and the sends by the engine's own clock (as
    /// --send-own-clock). For a phone, or a test beside a network whose clocks must not be
    /// touched. Not saved: only for this run
    #[arg(long, value_enum, default_value_t = PtpArg::Auto)]
    pub(super) ptp: PtpArg,
    /// Opt-in step guard, in milliseconds (1 to 3600000): a step of the PTP leader's time
    /// beyond it, while the leader stays the same, is not followed; the engine keeps its old
    /// time and raises the step_held alert until the step is accepted (or the engine starts
    /// again). Off by default, since a real leader's step must be followed (SMPTE ER 1009
    /// 5.12). Not saved: only for this run
    #[arg(long, value_name = "MS", value_parser = clap::value_parser!(u32).range(1..=3_600_000))]
    pub(super) ptp_max_step: Option<u32>,
    /// PTP by address, for a network that passes no multicast: follow the clock at this address, in
    /// the engine's domain (--domain); up to 8 times, for a choice of clocks. It must serve by
    /// address (IEEE 1588-2019 16.1), and UDP 319 and 320 be open to and from it. The engine then
    /// neither hears nor sends PTP multicast there and gives no time to others, whatever its clock
    /// role; no other PTP program may run on this machine. Not saved: only for this run
    #[arg(long, value_name = "ADDR", conflicts_with = "ptp_unicast_serve")]
    pub(super) ptp_unicast_leader: Vec<IpAddr>,
    /// PTP by address: while the engine's clock leads, machines on its own subnet that ask by address
    /// get its time (up to 64), beside its multicast. Not saved: only for this run
    #[arg(long, conflicts_with = "no_serve")]
    pub(super) ptp_unicast_serve: bool,
    /// With --ptp-unicast-serve: serve the machine at this address too, beyond the engine's own
    /// subnet; up to 32 times
    #[arg(long, value_name = "ADDR", requires = "ptp_unicast_serve")]
    pub(super) ptp_unicast_client: Vec<IpAddr>,
    /// The patch file (the default place for this system when not given)
    #[arg(long, conflicts_with = "state_dir")]
    pub(super) patch: Option<PathBuf>,
    /// The folder for the engine's state: the patch file (`patch.toml`), its previous copy and
    /// its lock. In place of --patch
    #[arg(long, value_name = "DIR")]
    pub(super) state_dir: Option<PathBuf>,
    /// The folder for the program's log (`patch.engine.log`, named after the patch file), a RAM disk
    /// on a small device, say [default: beside the patch file; none with --read-only or --pinned]
    #[arg(long, value_name = "DIR")]
    pub(super) log_dir: Option<PathBuf>,
    /// Write nothing beside the patch file: changes are made and used, but kept in memory only,
    /// and lost at a restart (said on the page as an alert)
    #[arg(long, conflicts_with = "pinned")]
    pub(super) read_only: bool,
    /// The patch file decides: changes from controllers are refused (answered Locked), and
    /// nothing is written beside it. The file must be there
    #[arg(long)]
    pub(super) pinned: bool,
    /// The AES70 port (OCP.1 over TCP; 49152 to 65535)
    #[arg(long, default_value_t = DEFAULT_PORT)]
    pub(super) port: u16,
    /// Serve the routing page, and AES70 over WebSocket, on this port of the --interface
    /// address (to the local network only) [default: 8080; taken, the engine goes on without
    /// the page]
    #[arg(long, conflicts_with = "no_web")]
    pub(super) web: Option<u16>,
    /// Serve no routing page, and no AES70 over WebSocket for the engines' own pages
    #[arg(long)]
    pub(super) no_web: bool,
    /// Serve AES70 over WebSocket for every controller (the device core's listener, announced
    /// as `_ocaws._tcp`) on this port of the --interface address (to the local network only)
    /// [default: 65001; taken, the engine goes on without it; 49152 to 65535]
    #[arg(long, value_name = "PORT")]
    pub(super) ws_port: Option<u16>,
    /// Serve the routing page's files from this folder (read once, at start), not the page
    /// built into the program
    #[arg(long, conflicts_with = "no_web")]
    pub(super) page: Option<PathBuf>,
    /// Serve no routing page: the web port carries only AES70 over WebSocket, for the pages
    /// other engines serve (a small device: a bigger machine serves the page for it)
    #[arg(long, conflicts_with_all = ["no_web", "page"])]
    pub(super) no_page: bool,
    /// The routing page is served by another machine, at this address (`http://host[:port]/`):
    /// this engine serves none (as with --no-page), answers its own address with a link
    /// there, and lets that page open its WebSocket. Not this engine's own address. Not saved:
    /// only for this run
    #[arg(long, value_name = "URL", value_parser = page_at_arg, conflicts_with_all = ["no_web", "page"])]
    pub(super) page_at: Option<String>,
    /// Also let this page's origin (`http://host[:port]`) open the WebSocket, as an engine's
    /// page found by DNS-SD would: for a page DNS-SD does not find (on loopback, say, or with
    /// --no-announce). May be given more than once. Not saved: only for this run
    #[arg(long, value_name = "ORIGIN", value_parser = allowed_page, conflicts_with = "no_web")]
    pub(super) allow_page: Vec<String>,
    /// Serve the engine's metrics in the Prometheus text format at /metrics on this port of the
    /// --interface address: read-only, to the local network only. Not served when not given
    #[arg(long, value_name = "PORT")]
    pub(super) metrics: Option<u16>,
    /// Also give the stream names and the PTP leader's clock identity in the metrics (left out
    /// by default: they may carry private names and hardware addresses)
    #[arg(long, requires = "metrics")]
    pub(super) metrics_names: bool,
    /// Serve the engine as an AMWA NMOS node on this port of the --interface address (3212
    /// when no port is given): the IS-04 v1.3 Node API, registration with an NMOS registry
    /// (found by multicast DNS, or given with --nmos-registry), peer-to-peer advertisement
    /// while none is found. Off unless given. No TLS and no authorization: to the local
    /// network only (see docs/nmos.md)
    #[arg(long, value_name = "PORT", num_args = 0..=1, default_missing_value = "3212")]
    pub(super) nmos: Option<u16>,
    /// Let NMOS controllers and registries on this prefix (a.b.c.d/len) in, beyond loopback
    /// and the local subnets. May be given more than once
    #[arg(long, value_name = "PREFIX", requires = "nmos", value_parser = nmos::parse_prefix)]
    pub(super) nmos_allow: Vec<anyway_control_net::device::IpPrefix>,
    /// Let the browser page of this origin (`http://host[:port]`) use the NMOS APIs; * lets
    /// every page in (warned at start). None by default: controllers that are not browsers are
    /// not affected. May be given more than once
    #[arg(long, value_name = "ORIGIN", requires = "nmos", value_parser = nmos::parse_origin)]
    pub(super) nmos_allow_origin: Vec<String>,
    /// Register with the NMOS registry at this address (IP:PORT), before any found by DNS-SD.
    /// May be given more than once
    #[arg(long, value_name = "ADDRESS", requires = "nmos", value_parser = nmos::parse_registry)]
    pub(super) nmos_registry: Vec<SocketAddr>,
    /// Also use NMOS registries that announce a development priority (pri 100 and over)
    #[arg(long, requires = "nmos")]
    pub(super) nmos_dev: bool,
    /// Do not announce the engine by DNS-SD (multicast DNS), nor browse for the other AES70
    /// devices on the network (nor, with --nmos, for NMOS registries), and do not list its sends
    /// the RAVENNA way. Streams are still looked for, RAVENNA sessions included (see
    /// --discovery)
    #[arg(long)]
    pub(super) no_announce: bool,
    /// When a port the engine cannot go without (its AES70 port, or the web or WebSocket port
    /// asked for) is in use by another program, wait for it, saying so once, rather than end.
    /// For a supervisor that starts the program again whenever it ends (launchd's agent has it):
    /// another user's Anyway Route on the same Mac then does not make it start again in a loop
    #[arg(long)]
    pub(super) wait_for_ports: bool,
    /// Never ask anyway.audio for the newest version from this computer, whatever the switch on
    /// the page says. (Otherwise one engine of a system asks once a day, with curl. It sends
    /// nothing about you, and nothing is downloaded or installed)
    #[arg(long)]
    pub(super) no_version_check: bool,
    /// How streams are looked for. `all`: SAP announcements, and RAVENNA sessions over multicast
    /// DNS. `sap`: SAP announcements only, and nothing on multicast DNS at all (UDP 5353 is
    /// never opened): no RAVENNA sessions found, no sends listed the RAVENNA way, no DNS-SD
    /// (as --no-announce), no NMOS registries looked for by DNS-SD. For a small or quiet
    /// network, and for tests. With --dns-server, which uses no multicast, it changes nothing
    /// but the DNS-SD and the listing
    #[arg(long, value_enum, default_value_t = DiscoveryArg::All)]
    pub(super) discovery: DiscoveryArg,
    /// How much the engine holds. `small`, for a device with little memory: up to 8 streams
    /// played and 4 sent, 256 announcements and 128 devices, 6 controllers at once; what is
    /// past that is refused, with the number. Of a patch that has more, the first that fit
    /// run, and an alert names the others; the patch file is left as it is
    #[arg(long, value_enum, default_value_t = ProfileArg::Ordinary)]
    pub(super) profile: ProfileArg,
    /// What kind of engine this is for the Dante output blocks: `node`, on a Pi or a small device,
    /// or `conductor`, on a PC [default: conductor on macOS, Windows and Linux on x86_64 with the
    /// ordinary profile; node otherwise]
    #[arg(long, value_enum)]
    pub(super) kind: Option<KindArg>,
    /// The engine's name, for a new patch [default: the computer's name, as the default send's]
    #[arg(long)]
    pub(super) name: Option<String>,
    /// Look for streams by asking this DNS server (ip:port), not with multicast
    #[arg(long, requires = "dns_domain")]
    pub(super) dns_server: Option<SocketAddrV4>,
    /// The domain whose sessions the DNS server lists
    #[arg(long, requires = "dns_server")]
    pub(super) dns_domain: Option<String>,
    /// The `--page` folder's files, once read.
    #[arg(skip)]
    pub(super) page_loaded: std::cell::OnceCell<Result<page::Loaded, String>>,
    /// The page's files as served (with what the engine says of them, `/version.json`), once
    /// made.
    #[arg(skip)]
    pub(super) page_served: std::cell::OnceCell<&'static [anyway_control_net::web::File]>,
}

/// Where the engine's routing page is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(super) enum Page {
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
pub(super) fn page_at_arg(text: &str) -> Result<String, String> {
    page::page_at(text).map(|(url, _)| url)
}

/// An origin given to --allow-page, as the web listener's list takes it (`http://host[:port]`,
/// no path; anyway-control-net's `OriginList` rule).
pub(super) fn allowed_page(text: &str) -> Result<String, String> {
    OriginList::new()
        .insert(text)
        .map(|_| text.to_string())
        .map_err(|e| format!("not an origin a page has (http://host[:port]): {e}"))
}

/// The port the routing page is served on when `--web` does not say.
pub(super) const DEFAULT_WEB_PORT: u16 = 8080;

/// The AES70 port `run` listens on when not told otherwise.
pub(super) const DEFAULT_PORT: u16 = 65000;

/// Where the engine keeps its state, and what it may write there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Storage {
    pub(super) patch: PathBuf,
    /// Where the program's log goes, and beside it the count of ends for a silent sound
    /// (`patch.watchdog-sound`, with --log-dir whatever the patch file is called); None for none.
    pub(super) log: Option<PathBuf>,
    pub(super) mode: Mode,
}

impl Run {
    /// What the store may write: `--read-only`, `--pinned`, or everything.
    pub(super) fn mode(&self) -> Mode {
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
    pub(super) fn storage(&self, default: impl FnOnce() -> PathBuf) -> Storage {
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
    pub(super) fn sound_limit(&self) -> Option<Duration> {
        (self.watchdog_sound > 0).then(|| Duration::from_secs(self.watchdog_sound.max(5)))
    }

    /// The watchdog's limit; None for `--watchdog 0`.
    pub(super) fn watchdog_limit(&self) -> Option<Duration> {
        (self.watchdog > 0).then(|| Duration::from_secs(self.watchdog))
    }

    /// The web listener's port: `--web`, else [`DEFAULT_WEB_PORT`]; none with `--no-web`.
    pub(super) fn web_port(&self) -> Option<u16> {
        (!self.no_web).then(|| self.web.unwrap_or(DEFAULT_WEB_PORT))
    }

    /// The port was not asked for: when it is taken, the engine goes on without the page.
    pub(super) fn web_is_default(&self) -> bool {
        self.web.is_none()
    }

    /// Where this engine's page is: here unless `--no-page` or `--page-at` says otherwise, or
    /// the program has none built in and `--page` names none.
    pub(super) fn page_where(&self) -> Page {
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
    pub(super) fn serves_page(&self) -> bool {
        self.web_port().is_some() && self.page_where() == Page::Here
    }

    /// The origins let in beside those DNS-SD finds: each `--allow-page`, and the page's own
    /// when another machine serves it (`--page-at`).
    pub(super) fn allowed_pages(&self) -> Vec<String> {
        let mut all = self.allow_page.clone();
        if let Some((_, origin)) = self.page_at.as_deref().and_then(|u| page::page_at(u).ok()) {
            if !all.contains(&origin) {
                all.push(origin);
            }
        }
        all
    }

    /// The device core's WebSocket port: `--ws-port`, else 65001.
    pub(super) fn ws_port(&self) -> u16 {
        self.ws_port.unwrap_or(control::CORE_WEB_PORT)
    }

    /// The sends are timed by the engine's own clock: --send-own-clock, or --ptp never.
    pub(super) fn own_clock(&self) -> bool {
        self.send_own_clock || self.ptp == PtpArg::Never
    }

    /// The step guard, in nanoseconds (`--ptp-max-step`); None when off.
    pub(super) fn ptp_max_step_ns(&self) -> Option<i64> {
        self.ptp_max_step.map(|ms| i64::from(ms) * 1_000_000)
    }

    /// The line said at start for `--ptp-max-step`: what it holds, or that it has no effect
    /// with `--ptp never`.
    pub(super) fn ptp_max_step_note(&self) -> Option<String> {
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
    pub(super) fn ptp_policy(&self) -> PtpPolicy {
        match self.ptp {
            PtpArg::Auto => PtpPolicy::Auto,
            PtpArg::Never => PtpPolicy::Never,
        }
    }

    /// Whether a clock may serve: not with --no-serve, nor with --ptp never.
    pub(super) fn may_serve(&self) -> bool {
        !self.no_serve && self.ptp == PtpArg::Auto && self.ptp_unicast_leader.is_empty()
    }

    /// PTP by address (--ptp-unicast-leader, --ptp-unicast-serve, --ptp-unicast-client); why not, for
    /// an address that is not one machine's, or too many.
    pub(super) fn ptp_unicast(&self) -> Result<UnicastConfig, String> {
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
    pub(super) fn ptp_unicast_note(&self) -> Option<String> {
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
    pub(super) fn send_rules(&self) -> SendRules {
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
    pub(super) fn web_options(
        files: &'static [anyway_control_net::web::File],
        list: &OriginList,
    ) -> WebOptions {
        WebOptions::new(files).listed(list.clone()).private()
    }

    /// The page's files and the start lines that say what they are: the page built into the
    /// program, or with `--page` the folder's; nothing with `--no-web`. With `pairing` (the
    /// engine's name and its AES70 listener's address), the pairing code is served beside them
    /// at /pair.svg, and its link said.
    pub(super) fn page(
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
    pub(super) fn page_files(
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

    pub(super) fn lookup(&self) -> Lookup {
        match (self.dns_server, &self.dns_domain) {
            (Some(server), Some(domain)) => Lookup::Dns {
                server,
                domain: domain.clone(),
            },
            _ => Lookup::Multicast,
        }
    }
}

/// The program started with no command: `run` with every option at its default.
pub(super) fn default_command() -> Command {
    Cli::try_parse_from(["anyway-route", "run"])
        .ok()
        .and_then(|c| c.command)
        .expect("`run` with no options parses")
}
