// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The engine as an NMOS node (`anyway-route run --nmos`; off unless asked): the IS-04 v1.3
//! Node API on its own port of the `--interface` address, registration with an IS-04
//! Registration API, and peer-to-peer advertisement when no registry is found. See
//! docs/nmos.md.
//!
//! The resources are the core's (`anyway_route::core::nmos`), computed from the patch at each
//! [`Node::apply_now`]; this module holds only what NMOS itself keeps: the resources' versions,
//! the registration state (`anyway_control_nmos::registration::Registrar`) and, from the
//! Connection API, the staged parameters.
//!
//! **The listener's rules** (design section 5):
//! - **Peers**: loopback and the local subnets (the rule of the metrics listener and
//!   anyway-control-net's), and the prefixes given to `--nmos-allow`. Any other peer's
//!   connection is closed unanswered.
//! - **Host**: an IP literal, `localhost`, a `.local` name, or the computer's name; another
//!   name is 403 (DNS rebinding).
//! - **Origin**: no `Origin` (a controller that is not a browser), or one listed with
//!   `--nmos-allow-origin` (`*` lets in every page: an explicit opt-in, said at start). A request
//!   from any other page is 403, whatever its method, so no page can change the engine with a
//!   request that needs no preflight.
//! - **Bounded**: one request per connection, its head at most [`MAX_HEAD_BYTES`] and its body
//!   at most [`MAX_BODY_BYTES`] (413), both within [`READ_TIMEOUT`]; at most
//!   [`MAX_CONNECTIONS`] at once; the answer written within [`WRITE_TIMEOUT`]. No chunked
//!   bodies (411). Every refused request is counted.
//!
//! **Not done** (said in docs/nmos.md and the README's Trust lines): no TLS (BCP-003-01), no
//! authorization (IS-10); registration is not authenticated either way.

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyway_control_net::device::IpPrefix;
use anyway_route::core::core::{lock, Core, Shared};
use anyway_route::core::nmos::connection::{snapshot, sync, Served, Snapshot, Synced};
use anyway_route::core::nmos::model::api::{
    Api, Applied, HttpResponse, Request, TransportFileAnswer,
};
pub use anyway_route::core::nmos::model::api::{Cors, Face};
use anyway_route::core::nmos::model::is05::{
    NmosError, ReceiverLeg, ReceiverStaged, SenderStaged, TransportFile,
};
use anyway_route::core::nmos::model::ncp::net::{
    Ncp, Options as NcpOptions, Pieces, UncheckedRequest,
};
use anyway_route::core::nmos::model::ncp::{Access, Config, Device, Direction, Host, NoLabels};
use anyway_route::core::nmos::model::registration::{
    Answer, Call, Event, Registrar, Registry, Skipped,
};
use anyway_route::core::nmos::model::{TaiTime, Uuid};
use anyway_route::core::nmos::{monitor, NodeSettings, Versions};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Semaphore};

use crate::metrics::{peer_allowed, Subnets};

pub const MAX_HEAD_BYTES: usize = 8192;
/// A bulk activation of every Receiver, each with a transport file of the patch's largest
/// (4096 bytes), fits.
pub const MAX_BODY_BYTES: usize = 192 * 1024;
pub const READ_TIMEOUT: Duration = Duration::from_secs(5);
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
pub const MAX_CONNECTIONS: usize = 8;
/// At most this many of them from one address, so one host cannot hold every place.
pub const MAX_PER_PEER: usize = 4;
/// How often the resources are computed again from the patch.
pub const REFRESH: Duration = Duration::from_millis(250);
/// The longest answer read from a registry (its status line is all that is used).
const MAX_ANSWER_BYTES: usize = 16 * 1024;

/// The TAI time now: the system clock on the PTP timescale (UTC plus 37 s).
pub fn tai_now() -> TaiTime {
    let ns = anyway_stream::net::system_tai_ns().max(0) as u64;
    TaiTime::from_duration(Duration::from_nanos(ns))
}

/// `--nmos-allow`: an address prefix, `a.b.c.d/len` (or one address).
pub fn parse_prefix(text: &str) -> Result<IpPrefix, String> {
    let (addr, len) = match text.split_once('/') {
        Some((a, l)) => (a, Some(l)),
        None => (text, None),
    };
    let addr: IpAddr = addr
        .parse()
        .map_err(|_| format!("{text:?} is not an address prefix (a.b.c.d/len)"))?;
    let max = if addr.is_ipv4() { 32 } else { 128 };
    let len = match len {
        Some(l) => l
            .parse::<u8>()
            .ok()
            .filter(|&l| l <= max)
            .ok_or_else(|| format!("{text:?}: the length must be 0 to {max}"))?,
        None => max,
    };
    IpPrefix::new(addr, len).ok_or_else(|| format!("{text:?} is not an address prefix"))
}

/// `--nmos-allow-origin`: `*`, or `scheme://host[:port]` with nothing after.
pub fn parse_origin(text: &str) -> Result<String, String> {
    if text == "*" {
        return Ok(text.into());
    }
    let ok = ["http://", "https://"].iter().any(|s| {
        text.strip_prefix(s)
            .is_some_and(|rest| !rest.is_empty() && !rest.contains(['/', '?', '#', ' ']))
    });
    if ok {
        Ok(text.to_ascii_lowercase())
    } else {
        Err(format!(
            "{text:?} is not an origin (http://host[:port], or * for every page)"
        ))
    }
}

/// `--nmos-registry`: `IP:PORT` or `http://IP:PORT`.
pub fn parse_registry(text: &str) -> Result<SocketAddr, String> {
    let t = text.strip_prefix("http://").unwrap_or(text);
    let t = t.strip_suffix('/').unwrap_or(t);
    t.parse()
        .map_err(|_| format!("{text:?} is not a registry address (IP:PORT or http://IP:PORT)"))
}

/// The listener's options.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Peers let in beyond loopback and the local subnets.
    pub allow: Vec<IpPrefix>,
    /// The browser pages that may use the API.
    pub cors: Cors,
    /// Host names the node answers to besides IP literals, `localhost` and `.local` names.
    pub names: Vec<String>,
}

impl Options {
    fn origin_allowed(&self, origin: &str) -> bool {
        match &self.cors {
            Cors::Any => true,
            cors => cors.allows_write(origin),
        }
    }
}

/// What NMOS keeps of the engine: the resources as last computed (with their versions), the
/// Connection API's staging, and the registration.
pub struct Node {
    pub api: Api,
    pub registrar: Registrar,
    pub settings: NodeSettings,
    /// The peer-to-peer `ver_` counters: self, sources, flows, devices, senders, receivers.
    pub ver: [u8; 6],
    /// The registries known: those given and those found, by name.
    pub registries: BTreeMap<String, (SocketAddr, u32)>,
    /// What [`Node::apply_now`] last told: lines for the history.
    pub said: Vec<String>,
    /// The Senders and Receivers on the Connection API.
    pub served: Served,
    /// Moves with each change the Connection API's face applies.
    pub edits: Arc<AtomicU64>,
    /// Wakes the refresh (after a request: an activation may be scheduled sooner).
    pub wake: Arc<tokio::sync::Notify>,
    /// The Query APIs found by DNS-SD (`_nmos-query._tcp`), by name.
    pub query_found: BTreeMap<String, SocketAddr>,
    /// The registry's Query APIs, for the face (see [`Node::update_query_apis`]).
    pub query_apis: QueryApis,
    /// The status monitors, when they are served.
    pub monitors: Option<Monitors>,
}

/// The status monitors (BCP-008-01 and BCP-008-02) and what they are read from.
pub struct Monitors {
    pub ncp: Ncp,
    core: Shared,
    reader: monitor::Reader,
    /// The interfaces as last read (see [`read_links`]).
    links: Vec<monitor::Link>,
    start: Instant,
}

impl Monitors {
    /// The monitors of the engine `core`, for sessions let in by `options`.
    /// `say` writes a line in the history: what a controller changed of one.
    pub fn new(
        core: Shared,
        settings: &NodeSettings,
        options: &Options,
        say: Arc<dyn Fn(String) + Send + Sync>,
    ) -> Monitors {
        let c = lock(&core);
        let device = Device::new(
            Config {
                manufacturer: anyway_route::core::nmos::MANUFACTURER.into(),
                website: Some("https://anyway.audio".into()),
                product: anyway_route::core::nmos::PRODUCT.into(),
                product_key: "anyway-route".into(),
                revision: env!("CARGO_PKG_VERSION").into(),
                serial: anyway_route::core::nmos::ids(&c).node().to_string(),
            },
            c.patch().name.clone(),
        );
        drop(c);
        let mut o = NcpOptions::default();
        o.cors = options.cors.clone();
        o.host_names = host_names(&options.names);
        Monitors {
            ncp: Ncp::new(device, Box::new(Record { say }), o),
            core,
            reader: monitor::Reader::default(),
            links: read_links(settings),
            start: Instant::now(),
        }
    }
}

/// What the monitors ask of the engine: a line in the history for what a controller changed (a
/// reset takes a fault's message from every controller). No label is kept: over AES70 that
/// needs an administrator, which an NMOS peer is not.
struct Record {
    say: Arc<dyn Fn(String) + Send + Sync>,
}

impl Host for Record {
    fn keep_label(&mut self, path: &[String], label: Option<&str>) -> Result<(), String> {
        NoLabels.keep_label(path, label)
    }

    fn note(&mut self, peer: IpAddr, what: &str) {
        (self.say)(format!("NMOS: {what}, by {peer}"));
    }
}

/// The names given and each as a `.local` name: the listener's own Host rule lets in both.
fn host_names(names: &[String]) -> Vec<String> {
    names
        .iter()
        .flat_map(|n| [n.clone(), format!("{n}.local")])
        .collect()
}

/// Whether each of the node's interfaces is up. On Linux the system says (`carrier`); elsewhere
/// only that an interface is gone, with its address, is known. Reads files: not for a thread
/// that must not wait.
pub fn read_links(settings: &NodeSettings) -> Vec<monitor::Link> {
    let addresses = [Some(settings.address), settings.second_address];
    settings
        .interfaces
        .iter()
        .zip(addresses.into_iter().flatten())
        .map(|(i, address)| {
            let there = anyway_stream::link::interface_present(address);
            monitor::Link {
                name: i.name.clone(),
                up: match there {
                    false => Some(false),
                    // This computer itself: no cable, no radio.
                    true if address.is_loopback() => Some(true),
                    true => carrier(&i.name),
                },
            }
        })
        .collect()
}

/// Linux's `carrier` of an interface; none where there is no such file. The file of an
/// interface that was turned off does not read: that is down.
fn carrier(name: &str) -> Option<bool> {
    if name.is_empty() || name.contains(['/', '.']) {
        return None;
    }
    let file = std::path::Path::new("/sys/class/net")
        .join(name)
        .join("carrier");
    if !file.exists() {
        return None;
    }
    Some(std::fs::read_to_string(file).is_ok_and(|t| t.trim() == "1"))
}

/// A number for what a Sender or Receiver was last activated with: the same for an activation
/// that changes nothing, however often it is made. `about` is its parameters.
fn activation_of(about: Option<impl std::fmt::Debug>) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let Some(about) = about else { return 0 };
    let mut h = DefaultHasher::new();
    format!("{about:?}").hash(&mut h);
    h.finish()
}

/// What of a Receiver's parameters makes another connection: all but the origin line of its
/// transport file, which its sender moves on each time it announces.
fn receiver_about(p: &ReceiverStaged) -> impl std::fmt::Debug + '_ {
    let file: Vec<&str> = (p.transport_file.data.as_deref().unwrap_or("").lines())
        .filter(|l| !l.starts_with("o="))
        .collect();
    (p.sender_id, p.master_enable, &p.transport_params, file)
}

/// How many snapshots in a row a refresh pass lets go as stale before it applies one anyway.
pub const STALE_TRIES: usize = 3;

/// Makes the Connection API's face for a request from a peer (none: a scheduled activation).
pub type FaceFn = Arc<dyn Fn(Option<SocketAddr>) -> Box<dyn Face + Send> + Send + Sync>;

/// The node, shared by the listener, the refresh and the registration.
pub type Shared_ = Arc<Mutex<Node>>;

pub fn lock_node(node: &Mutex<Node>) -> MutexGuard<'_, Node> {
    node.lock().unwrap_or_else(|p| p.into_inner())
}

fn kind_index(r: &anyway_route::core::nmos::model::is04::Registration) -> usize {
    use anyway_route::core::nmos::model::is04::Registration as R;
    match r {
        R::Node(_) => 0,
        R::Source(_) => 1,
        R::Flow(_) => 2,
        R::Device(_) => 3,
        R::Sender(_) => 4,
        R::Receiver(_) => 5,
    }
}

impl Node {
    /// The node of this engine as it is now, at TAI time `now`. `edits` moves with each change
    /// the Connection API's face applies (shared with the face).
    pub fn new(
        core: &Core,
        settings: NodeSettings,
        cors: Cors,
        now: TaiTime,
        edits: Arc<AtomicU64>,
    ) -> Node {
        let snap = snapshot(core, &settings);
        let mut resources = snap.resources.clone();
        let changes = Versions::carry(None, &mut resources, now);
        let mut registrar = Registrar::new(resources.node.clone());
        for r in changes.changed.into_iter().skip(1) {
            registrar.set(r);
        }
        let mut api = Api::new(resources, cors);
        let mut served = Served::default();
        // The same resources again: their versions stay; the Connection API is filled.
        let _ = sync(&mut api, &mut served, snap, now);
        let _ = api.take_changed();
        Node {
            api,
            registrar,
            settings,
            ver: [0; 6],
            registries: BTreeMap::new(),
            said: Vec::new(),
            served,
            edits,
            wake: Default::default(),
            query_found: BTreeMap::new(),
            query_apis: Default::default(),
            monitors: None,
        }
    }

    /// Reads the engine for the status monitors, and tells their sessions what changed. Takes
    /// the core's lock with the node's held: the listener's order.
    pub fn look(&mut self) {
        let Some(m) = self.monitors.as_mut() else {
            return;
        };
        let api = &self.api;
        let activation = |direction, id| match direction {
            Direction::Receiver => {
                activation_of(api.receiver_active(id).map(|a| receiver_about(&a.params)))
            }
            Direction::Sender => activation_of(api.sender_active(id).map(|a| &a.params)),
        };
        let (name, (works, details), seen) = {
            let c = lock(&m.core);
            let now = m.start.elapsed();
            (
                c.patch().name.clone(),
                monitor::operational_state(&c),
                m.reader
                    .read(&c, &self.settings, &m.links, now, &activation),
            )
        };
        let there = monitor::monitored(api.resources());
        m.ncp.with_device(|d, now| {
            d.set_name(&name);
            d.set_state(Some(works), details, now);
            d.set_monitors(&there);
            for (direction, id, o) in &seen {
                d.observe(*direction, *id, o, now);
            }
        });
    }

    /// Brings [`Node::query_apis`] in line with the registration: the Query APIs of the
    /// registry this node is registered with (see [`query_candidates`]), none while it is not.
    pub fn update_query_apis(&self) {
        let list = self
            .registrar
            .registry()
            .filter(|_| self.registrar.is_registered())
            .and_then(|r| self.registries.get(&r.name))
            .map(|(at, _)| query_candidates(*at, self.query_found.values().copied()))
            .unwrap_or_default();
        let mut apis = self.query_apis.lock().unwrap_or_else(|p| p.into_inner());
        if *apis != list {
            *apis = list;
        }
    }

    /// Computes the resources again from the engine at TAI time `now`: what changed gets a new
    /// version and is registered again, what is gone is unregistered. Returns whether anything
    /// changed.
    #[cfg(test)]
    pub fn refresh(&mut self, core: &Core, now: TaiTime) -> bool {
        let seen = self.edits.load(Ordering::SeqCst);
        let snap = snapshot(core, &self.settings);
        self.apply(snap, seen, now)
    }

    /// The same, with the resources already described (so the core's lock is not held with
    /// the node's: the listener holds the node's lock while its face takes the core's, so the
    /// core's must never be held while the node's is taken).
    ///
    /// `seen` is `edits` as it was before the snapshot was taken: if the face changed the patch
    /// since, the snapshot may be older than what IS-05 set, and is let go (the next pass,
    /// [`REFRESH`] later, reads it again).
    #[cfg(test)]
    pub fn apply(&mut self, snap: Snapshot, seen: u64, now: TaiTime) -> bool {
        if self.is_stale(seen) {
            return false;
        }
        self.apply_now(snap, now)
    }

    /// Whether a snapshot taken when `edits` was `seen` may be older than what IS-05 set.
    pub fn is_stale(&self, seen: u64) -> bool {
        self.edits.load(Ordering::SeqCst) != seen
    }

    /// Brings the node in line with a snapshot of the core, whatever its age. A snapshot is
    /// taken under the core's lock alone (never the core's then the node's: the listener holds
    /// the node's lock while its face takes the core's), or, after [`STALE_TRIES`] - 1 stale
    /// ones in a row, under the node's lock then the core's, when it cannot be stale. Returns
    /// whether anything changed.
    pub fn apply_now(&mut self, snap: Snapshot, now: TaiTime) -> bool {
        let Synced { changes, queued } = sync(&mut self.api, &mut self.served, snap, now);
        let mut changed = !changes.is_empty();
        for id in changes.removed {
            self.registrar.remove(id);
            // A removed resource changes its kind's list; the ID tells no kind, so every
            // counter but the node's moves.
            for v in &mut self.ver[1..] {
                *v = v.wrapping_add(1);
            }
        }
        let from_is05 = queued.into_iter().chain(self.api.take_changed());
        for r in changes.changed.into_iter().chain(from_is05) {
            changed = true;
            let k = kind_index(&r);
            self.ver[k] = self.ver[k].wrapping_add(1);
            self.registrar.set(r);
        }
        changed
    }

    /// Registers again what the Connection API changed (an activation), without waiting for
    /// the next pass.
    pub fn take_activated(&mut self) {
        for r in self.api.take_changed() {
            let k = kind_index(&r);
            self.ver[k] = self.ver[k].wrapping_add(1);
            self.registrar.set(r);
        }
    }

    /// The TXT records of the peer-to-peer advertisement (`_nmos-node._tcp`).
    pub fn p2p_txt(&self) -> Vec<(&'static str, String)> {
        let keys = [
            "ver_slf", "ver_src", "ver_flw", "ver_dvc", "ver_snd", "ver_rcv",
        ];
        let mut txt = vec![
            ("api_proto", "http".to_string()),
            ("api_ver", "v1.3".to_string()),
            ("api_auth", "false".to_string()),
        ];
        txt.extend(keys.iter().zip(self.ver).map(|(k, v)| (*k, v.to_string())));
        txt
    }

    /// Sets the registries, in the order to try them at equal priority: those given first
    /// (priority 0), then those found. The registrar's sort by priority is stable, so a found
    /// registry that also announces priority 0 still comes after the given ones.
    pub fn set_registries(&mut self, registries: Vec<(String, (SocketAddr, u32))>) {
        let list = registries
            .iter()
            .map(|(name, (_, pri))| Registry {
                name: name.clone(),
                pri: *pri,
            })
            .collect();
        self.registries = registries.into_iter().collect();
        self.registrar.set_registries(list);
        self.update_query_apis();
    }

    /// The registration's events as history lines.
    pub fn take_lines(&mut self) -> Vec<String> {
        let mut lines = std::mem::take(&mut self.said);
        for e in self.registrar.take_events() {
            lines.push(match e {
                Event::Registered(r) => format!("NMOS: registered with the registry {r}"),
                Event::Rejected { id, status } => {
                    format!("NMOS: the registry refused resource {id} ({status}); it is tried again when it changes")
                }
                Event::StaleRecord(r) => format!(
                    "NMOS: the registry {r} still held this node from before: registering it again"
                ),
                Event::Forgotten(r) => {
                    format!("NMOS: the registry {r} forgot this node: registering everything again")
                }
                Event::Failed { registry, answer } => match answer {
                    Answer::Status(s) => {
                        format!("NMOS: the registry {registry} answered {s}: trying the next")
                    }
                    Answer::Failed => {
                        format!("NMOS: the registry {registry} did not answer: trying the next")
                    }
                },
                Event::AllFailed(wait) => format!(
                    "NMOS: no registry answered; trying again in {:.1} s",
                    wait.as_secs_f64()
                ),
                Event::NoRegistry => "NMOS: no registry known (peer-to-peer)".into(),
                Event::Stopped => "NMOS: unregistered".into(),
            });
        }
        lines
    }
}

/// The caller's side of the Connection API: in this version, no Sender or Receiver is served
/// on it, so nothing reaches the face.
#[cfg(test)]
pub struct NoConnections;

#[cfg(test)]
impl Face for NoConnections {
    fn read_transport_file(
        &mut self,
        _id: Uuid,
        _file: &TransportFile,
    ) -> Result<Vec<ReceiverLeg>, NmosError> {
        Err(NmosError::not_found("no such Receiver"))
    }
    fn activate_sender(
        &mut self,
        _id: Uuid,
        _params: &SenderStaged,
        _due: TaiTime,
    ) -> Result<Applied<SenderStaged>, NmosError> {
        Err(NmosError::not_found("no such Sender"))
    }
    fn activate_receiver(
        &mut self,
        _id: Uuid,
        _params: &ReceiverStaged,
        _due: TaiTime,
    ) -> Result<Applied<ReceiverStaged>, NmosError> {
        Err(NmosError::not_found("no such Receiver"))
    }
    fn sender_transport_file(&self, _id: Uuid) -> Option<TransportFileAnswer> {
        None
    }
}

/// A boxed face, as the handler takes one.
pub struct DynFace(pub Box<dyn Face + Send>);

impl Face for DynFace {
    fn check_sender(&mut self, id: Uuid, staged: &SenderStaged) -> Result<(), NmosError> {
        self.0.check_sender(id, staged)
    }
    fn check_receiver(&mut self, id: Uuid, staged: &ReceiverStaged) -> Result<(), NmosError> {
        self.0.check_receiver(id, staged)
    }
    fn read_transport_file(
        &mut self,
        id: Uuid,
        file: &TransportFile,
    ) -> Result<Vec<ReceiverLeg>, NmosError> {
        self.0.read_transport_file(id, file)
    }
    fn activate_sender(
        &mut self,
        id: Uuid,
        params: &SenderStaged,
        due: TaiTime,
    ) -> Result<Applied<SenderStaged>, NmosError> {
        self.0.activate_sender(id, params, due)
    }
    fn activate_receiver(
        &mut self,
        id: Uuid,
        params: &ReceiverStaged,
        due: TaiTime,
    ) -> Result<Applied<ReceiverStaged>, NmosError> {
        self.0.activate_receiver(id, params, due)
    }
    fn sender_transport_file(&self, id: Uuid) -> Option<TransportFileAnswer> {
        self.0.sender_transport_file(id)
    }
}

// ---- The listener. ----

#[cfg(test)]
pub use crate::heads::nmos_host_allowed as host_allowed;
pub use crate::heads::Head;

/// Reads a request head (without its final blank line) under the Host and Origin rules: the
/// request, or the status to refuse it with.
pub fn read_head(head: &str, options: &Options) -> Result<Head, u16> {
    crate::heads::read_nmos_head(head, &options.names, MAX_BODY_BYTES, &|o| {
        options.origin_allowed(o)
    })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        307 => "Temporary Redirect",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Content Too Large",
        423 => "Locked",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "",
    }
}

/// The bytes of an answer.
pub fn write_answer(r: &HttpResponse) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {} {}\r\n", r.status, reason(r.status));
    for (k, v) in &r.headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        r.body.len()
    ));
    let mut out = out.into_bytes();
    if r.send_body {
        out.extend_from_slice(&r.body);
    }
    out
}

fn refusal(status: u16) -> HttpResponse {
    let body = serde_json::json!({"code": status, "error": reason(status), "debug": null});
    HttpResponse {
        status,
        headers: vec![("Content-Type", "application/json".into())],
        body: serde_json::to_vec(&body).unwrap_or_default(),
        send_body: true,
    }
}

async fn read_request(stream: &mut TcpStream, options: &Options) -> Result<(Head, Vec<u8>), u16> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > MAX_HEAD_BYTES {
            return Err(400);
        }
        let n = stream.read(&mut chunk).await.map_err(|_| 0u16)?;
        if n == 0 {
            return Err(0);
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let text = std::str::from_utf8(&buf[..end]).map_err(|_| 400u16)?;
    let head = read_head(text, options)?;
    let mut body = buf.split_off(end + 4);
    if body.len() > head.content_length {
        return Err(400);
    }
    while body.len() < head.content_length {
        let n = stream.read(&mut chunk).await.map_err(|_| 0u16)?;
        if n == 0 {
            return Err(0);
        }
        body.extend_from_slice(&chunk[..n]);
        if body.len() > head.content_length {
            return Err(400);
        }
    }
    Ok((head, body))
}

/// Requests refused by the listener's rules (peer, Host, Origin, bounds), counted.
pub static REFUSED: AtomicU64 = AtomicU64::new(0);

/// Answers one request; or gives back a request for the status monitors' WebSocket, with its
/// connection, for a session that does not hold a place among the short requests.
async fn serve_one(
    mut stream: TcpStream,
    node: Shared_,
    options: Arc<Options>,
    face: FaceFn,
    peer: SocketAddr,
) -> Option<(TcpStream, Head)> {
    let answer = match tokio::time::timeout(READ_TIMEOUT, read_request(&mut stream, &options)).await
    {
        Ok(Ok((head, body))) if body.is_empty() && Ncp::is_for(&head.target) => {
            return Some((stream, head));
        }
        Ok(Ok((head, body))) => {
            // Off the runtime's threads: the face may save the patch (a file write).
            let node = node.clone();
            let work = tokio::task::spawn_blocking(move || {
                let mut req = Request::new(&head.method, &head.target).with_body(&body);
                req.host = Some(&head.host);
                req.origin = head.origin.as_deref();
                req.content_type = head.content_type.as_deref();
                req.request_headers = head.request_headers.as_deref();
                let mut face = DynFace(face(Some(peer)));
                let mut n = lock_node(&node);
                let answer = n.api.handle(&req, tai_now(), &mut face);
                n.take_activated();
                // An activation shows in its monitor at once.
                n.look();
                // A scheduled activation (202) may be due before the refresh's next pass.
                if answer.status == 202 {
                    n.wake.notify_one();
                }
                answer
            });
            match work.await {
                Ok(a) => a,
                Err(_) => refusal(500),
            }
        }
        // The connection closed or failed: nothing to answer, nothing refused.
        Ok(Err(0)) => return None,
        // Too slow: a bound.
        Err(_) => {
            REFUSED.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        Ok(Err(status)) => {
            REFUSED.fetch_add(1, Ordering::Relaxed);
            refusal(status)
        }
    };
    let bytes = write_answer(&answer);
    let _ = tokio::time::timeout(WRITE_TIMEOUT, async {
        stream.write_all(&bytes).await?;
        stream.shutdown().await
    })
    .await;
    None
}

/// Serves a session of the status monitors (IS-12) until either side ends it. Its own limits
/// hold it ([`Ncp`]). It may do what an NMOS peer may do by the engine's rule, which is what an
/// operator may (`CoreFace::source`): the settings of a monitor, not a label.
async fn monitor_session(stream: TcpStream, head: Head, node: &Shared_, peer: SocketAddr) {
    let ncp = lock_node(node).monitors.as_ref().map(|m| m.ncp.clone());
    let Some(ncp) = ncp else {
        let mut stream = stream;
        let bytes = write_answer(&refusal(404));
        let _ = tokio::time::timeout(WRITE_TIMEOUT, stream.write_all(&bytes)).await;
        return;
    };
    let stream = Pieces::new(stream);
    let request = UncheckedRequest {
        method: head.method,
        target: head.target,
        host: Some(head.host),
        origin: head.origin,
        websocket_key: head.websocket_key,
        ..UncheckedRequest::default()
    };
    ncp.upgrade(stream, &request, peer.ip(), Access::Operate)
        .await;
}

type PerPeer = Arc<Mutex<std::collections::HashMap<IpAddr, usize>>>;

fn leave(per_peer: &PerPeer, ip: IpAddr) {
    let mut c = per_peer.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(n) = c.get_mut(&ip) {
        *n -= 1;
        if *n == 0 {
            c.remove(&ip);
        }
    }
}

/// Serves the NMOS APIs on `listener` until the task is dropped. `face` gives the Connection
/// API's face for a request from a peer.
pub async fn serve(listener: TcpListener, node: Shared_, options: Options, face: FaceFn) {
    let places = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let per_peer: PerPeer = Arc::new(Mutex::new(std::collections::HashMap::new()));
    let subnets = Arc::new(Mutex::new(Subnets::new()));
    let options = Arc::new(options);
    loop {
        let Ok((stream, peer)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let Ok(local) = stream.local_addr() else {
            continue;
        };
        let allowed = options.allow.iter().any(|p| p.contains(peer.ip())) || {
            let mut s = subnets.lock().unwrap_or_else(|p| p.into_inner());
            peer_allowed(peer.ip(), local.ip(), s.get())
        };
        if !allowed {
            REFUSED.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        let from_peer = {
            let mut c = per_peer.lock().unwrap_or_else(|p| p.into_inner());
            let n = c.entry(peer.ip()).or_insert(0);
            *n += 1;
            *n
        };
        let place = places.clone().try_acquire_owned();
        let Ok(place) = place.map_err(|_| ()).and_then(|p| {
            if from_peer <= MAX_PER_PEER {
                Ok(p)
            } else {
                Err(())
            }
        }) else {
            // Full: a 503 if the socket takes it at once (never waited on), and closed.
            REFUSED.fetch_add(1, Ordering::Relaxed);
            let _ = stream.try_write(&write_answer(&refusal(503)));
            leave(&per_peer, peer.ip());
            continue;
        };
        let (node, options, face, per_peer) = (
            node.clone(),
            options.clone(),
            face.clone(),
            per_peer.clone(),
        );
        tokio::spawn(async move {
            let session = serve_one(stream, node.clone(), options, face, peer).await;
            drop(place);
            leave(&per_peer, peer.ip());
            if let Some((stream, head)) = session {
                monitor_session(stream, head, &node, peer).await;
            }
        });
    }
}

// ---- Registration. ----

/// A request's head, as the registration and the Query API send it: HTTP/1.1, one request
/// per connection, JSON asked for; a body's type is JSON.
fn request_head(method: &str, host: &str, path: &str, body: Option<&[u8]>) -> String {
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nAccept: application/json\r\nConnection: close\r\n"
    );
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
    }
    let len = body.map_or(0, <[u8]>::len);
    req.push_str(&format!("Content-Length: {len}\r\n\r\n"));
    req
}

/// The status of an answer's status line (`HTTP/1.x NNN ...`).
fn status_of(line: &str) -> Option<u16> {
    let mut parts = line.split(' ');
    if !parts.next()?.starts_with("HTTP/1.") {
        return None;
    }
    parts.next()?.parse::<u16>().ok()
}

/// Makes one registration call to the registry at `to`: its status, or `Failed`.
pub async fn call_registry(to: SocketAddr, call: &Call) -> Answer {
    let work = async {
        let mut s = TcpStream::connect(to).await.ok()?;
        let body = call.body.as_deref().unwrap_or(b"");
        let req = request_head(
            call.method,
            &to.to_string(),
            &call.path,
            call.body.as_deref(),
        );
        s.write_all(req.as_bytes()).await.ok()?;
        s.write_all(body).await.ok()?;
        let mut buf = Vec::with_capacity(256);
        let mut chunk = [0u8; 1024];
        // The status line is all that is used.
        while !buf.windows(2).any(|w| w == b"\r\n") {
            let n = s.read(&mut chunk).await.ok()?;
            if n == 0 || buf.len() > MAX_ANSWER_BYTES {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        status_of(std::str::from_utf8(&buf).ok()?.lines().next()?)
    };
    match tokio::time::timeout(call.timeout, work).await {
        Ok(Some(status)) => Answer::Status(status),
        _ => Answer::Failed,
    }
}

/// Drives the registration: makes each call the registrar asks for, and waits until its next
/// wake or a short while. Lines for the history go to `say`. Runs until the task is dropped,
/// or, once the registrar is shut down, until it has unregistered.
pub async fn register(
    node: Shared_,
    start: Instant,
    say: Arc<dyn Fn(String) + Send + Sync>,
    stop: watch::Receiver<bool>,
) {
    loop {
        let call = {
            let mut n = lock_node(&node);
            let now = start.elapsed();
            n.registrar
                .poll(now)
                .map(|c| (n.registries.get(&c.registry).map(|r| r.0), c))
        };
        match call {
            Some((to, call)) => {
                let answer = match to {
                    Some(to) => call_stopping(to, call, stop.clone()).await,
                    None => Answer::Failed,
                };
                let lines = {
                    let mut n = lock_node(&node);
                    n.registrar.answer(start.elapsed(), answer);
                    n.update_query_apis();
                    n.take_lines()
                };
                for l in lines {
                    say(l);
                }
            }
            None => {
                let (wait, stopped, lines) = {
                    let mut n = lock_node(&node);
                    let now = start.elapsed();
                    let wait = n
                        .registrar
                        .wake_at()
                        .map_or(REFRESH, |at| at.saturating_sub(now).min(REFRESH));
                    (wait, n.registrar.is_stopped(), n.take_lines())
                };
                for l in lines {
                    say(l);
                }
                if stopped {
                    return;
                }
                tokio::time::sleep(wait.max(Duration::from_millis(10))).await;
            }
        }
    }
}

/// The longest one call may take once the node is stopping: the unregistration must fit in
/// [`UNREGISTER_WAIT`], and what it does not reach the registry's garbage collection removes.
pub const STOPPING_CALL: Duration = Duration::from_millis(400);

/// Makes a call, cut to [`STOPPING_CALL`] once `stop` is set (also while it is in flight).
async fn call_stopping(to: SocketAddr, mut call: Call, mut stop: watch::Receiver<bool>) -> Answer {
    if *stop.borrow() {
        call.timeout = call.timeout.min(STOPPING_CALL);
        return call_registry(to, &call).await;
    }
    let cut = async {
        let _ = stop.wait_for(|s| *s).await;
        tokio::time::sleep(STOPPING_CALL).await;
    };
    tokio::select! {
        a = call_registry(to, &call) => a,
        _ = cut => Answer::Failed,
    }
}

// ---- The Query API: a Sender's transport file, for a Receiver given none. ----

/// The Query API's service type (IS-04 v1.3: `_nmos-query._tcp`).
pub const QUERY_TYPE: &str = "_nmos-query._tcp";
/// The longest a Sender's transport file is looked for: the Query API and the Sender's
/// `manifest_href` together. The NMOS node's lock is held meanwhile (see
/// `anyway_route::core::nmos::connection::FindTransportFile`).
pub const QUERY_WAIT: Duration = Duration::from_secs(2);
/// The longest one connection is waited for, within [`QUERY_WAIT`].
pub const CONNECT_WAIT: Duration = Duration::from_millis(500);
/// The longest answer read from the Query API or a `manifest_href`, head and body.
pub const MAX_QUERY_ANSWER: usize = 64 * 1024;

/// The Query APIs of the registry this node is registered with, in the order they are tried
/// (see [`query_candidates`]); empty while not registered. Kept up to date by the node, read
/// by the face: its own lock, since the face's caller holds the node's.
pub type QueryApis = Arc<Mutex<Vec<SocketAddr>>>;

/// Where the registry at `registry` (its Registration API) serves its Query API: each one
/// DNS-SD found (`_nmos-query._tcp`) on the same host, then the registry's own address (many
/// registries serve every API on one port; IS-04 lets them be apart).
pub fn query_candidates(
    registry: SocketAddr,
    found: impl Iterator<Item = SocketAddr>,
) -> Vec<SocketAddr> {
    let mut v: Vec<SocketAddr> = found
        .filter(|q| q.ip() == registry.ip() && *q != registry)
        .collect();
    v.sort();
    v.dedup();
    v.push(registry);
    v
}

/// The face's way to the registry: [`query_sender_sdp`] on the Query APIs known now, within
/// `wait`.
pub struct RegistryFinder {
    pub apis: QueryApis,
    pub wait: Duration,
}

impl anyway_route::core::nmos::connection::FindTransportFile for RegistryFinder {
    fn sender_sdp(&self, sender: Uuid) -> Result<String, String> {
        let apis = self.apis.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if apis.is_empty() {
            return Err("not registered with a registry, so not looked up there".into());
        }
        query_sender_sdp(&apis, sender, Instant::now() + self.wait)
    }
}

/// The transport file of Sender `sender`: read from the first of `apis` (Query APIs) that
/// answers for it (`/x-nmos/query/v1.3/senders/{id}`), then fetched from its `manifest_href`;
/// all of it by `until`. Blocking: the face runs off the runtime's threads.
pub fn query_sender_sdp(
    apis: &[SocketAddr],
    sender: Uuid,
    until: Instant,
) -> Result<String, String> {
    let path = format!("/x-nmos/query/v1.3/senders/{sender}");
    let mut why = Vec::new();
    let found = apis
        .iter()
        .find_map(|api| match http_get(*api, &api.to_string(), &path, until) {
            Ok((200, body)) => Some((*api, body)),
            Ok((status, _)) => {
                why.push(format!("the Query API at {api} answered {status}"));
                None
            }
            Err(e) => {
                why.push(format!("the Query API at {api}: {e}"));
                None
            }
        });
    let (api, body) = found.ok_or_else(|| why.join("; "))?;
    let json: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| "the registry's answer for the Sender is not JSON".to_string())?;
    if !json["transport"]
        .as_str()
        .is_some_and(|t| t.starts_with("urn:x-nmos:transport:rtp"))
    {
        return Err("the registry's Sender is not an RTP Sender".into());
    }
    let href = json["manifest_href"]
        .as_str()
        .ok_or("the registry's Sender has no manifest_href")?;
    let (to, host, path) = read_href(href, api)?;
    match http_get(to, &host, &path, until)? {
        (200, body) => {
            String::from_utf8(body).map_err(|_| format!("its manifest_href {href} is not text"))
        }
        (status, _) => Err(format!("its manifest_href {href} answered {status}")),
    }
}

/// An `http://` URL's address, Host and path. The URL comes from the registry (a Sender's
/// `manifest_href`), so it is held to what a transport file is fetched from: an IP literal (no
/// name is looked up), with no control character, space, credentials or fragment (nothing can
/// be written into the request but its path), and not a loopback, link-local, multicast,
/// broadcast or unspecified address, unless the Query API (`api`) is itself on loopback (a
/// registry on this computer).
fn read_href(href: &str, api: SocketAddr) -> Result<(SocketAddr, String, String), String> {
    let bad = || format!("its manifest_href {href:?} is not an http:// URL with an IP address");
    if href.bytes().any(|b| b <= b' ' || b == 0x7f || b == b'#') {
        return Err(bad());
    }
    let rest = href.strip_prefix("http://").ok_or_else(bad)?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let to = host
        .parse::<SocketAddr>()
        .or_else(|_| format!("{host}:80").parse::<SocketAddr>())
        .or_else(|_| format!("[{host}]:80").parse::<SocketAddr>())
        .map_err(|_| bad())?;
    // An IPv4-mapped IPv6 address is judged as the IPv4 address it reaches.
    let refused = match to.ip().to_canonical() {
        IpAddr::V4(a) => {
            a.is_loopback()
                || a.is_link_local()
                || a.is_multicast()
                || a.is_broadcast()
                || a.is_unspecified()
        }
        IpAddr::V6(a) => {
            a.is_loopback() || a.is_multicast() || a.is_unspecified() || a.is_unicast_link_local()
        }
    };
    if refused && !(api.ip().is_loopback() && to.ip().to_canonical().is_loopback()) {
        return Err(format!(
            "its manifest_href {href:?} is at an address a transport file is not fetched from"
        ));
    }
    Ok((to, host.into(), path.into()))
}

/// One GET to `to`, by `until`: its status and body (by Content-Length, chunked, or to the
/// end), at most [`MAX_QUERY_ANSWER`] bytes in all.
fn http_get(
    to: SocketAddr,
    host: &str,
    path: &str,
    until: Instant,
) -> Result<(u16, Vec<u8>), String> {
    use std::io::{Read, Write};
    let late = || "no answer in time".to_string();
    let left = || {
        until
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
    };
    // One address that does not answer (Windows tries a refused connection again for about
    // 2 s) must not take the whole wait from the next.
    let connect = left().ok_or_else(late)?.min(CONNECT_WAIT);
    let mut s = std::net::TcpStream::connect_timeout(&to, connect)
        .map_err(|e| format!("no connection ({e})"))?;
    s.set_write_timeout(Some(left().ok_or_else(late)?))
        .map_err(|e| e.to_string())?;
    s.write_all(request_head("GET", host, path, None).as_bytes())
        .map_err(|e| format!("not sent ({e})"))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(done) = whole_answer(&buf)? {
            return Ok(done);
        }
        s.set_read_timeout(Some(left().ok_or_else(late)?))
            .map_err(|e| e.to_string())?;
        match s.read(&mut chunk) {
            Ok(0) => return whole_answer_at_end(&buf),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Err(late())
            }
            Err(e) => return Err(format!("the answer was cut ({e})")),
        }
        if buf.len() > MAX_QUERY_ANSWER {
            return Err(format!(
                "the answer is longer than {MAX_QUERY_ANSWER} bytes"
            ));
        }
    }
}

/// An answer's head: its status, how its body is framed, and where the body starts.
struct AnswerHead {
    status: u16,
    length: Option<usize>,
    chunked: bool,
    start: usize,
}

/// The head of an answer read so far, once all of it is read.
fn answer_head(buf: &[u8]) -> Result<Option<AnswerHead>, String> {
    let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Ok(None);
    };
    let head = std::str::from_utf8(&buf[..end]).map_err(|_| "an unreadable answer")?;
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(status_of)
        .ok_or("an unreadable answer")?;
    let (mut length, mut chunked) = (None, false);
    for l in lines {
        let Some((k, v)) = l.split_once(':') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        if k.eq_ignore_ascii_case("content-length") {
            length = Some(
                v.parse::<usize>()
                    .map_err(|_| "an unreadable Content-Length")?,
            );
        } else if k.eq_ignore_ascii_case("transfer-encoding") {
            chunked |= v.to_ascii_lowercase().contains("chunked");
        }
    }
    Ok(Some(AnswerHead {
        status,
        length,
        chunked,
        start: end + 4,
    }))
}

/// The answer, once all of it is read (framed by Content-Length or chunks).
fn whole_answer(buf: &[u8]) -> Result<Option<(u16, Vec<u8>)>, String> {
    let Some(AnswerHead {
        status,
        length,
        chunked,
        start,
    }) = answer_head(buf)?
    else {
        return Ok(None);
    };
    let body = &buf[start..];
    if chunked {
        return Ok(dechunk(body)?.map(|b| (status, b)));
    }
    Ok(length
        .filter(|&n| body.len() >= n)
        .map(|n| (status, body[..n].to_vec())))
}

/// The answer at the connection's end: framed, or (no framing) all that came.
fn whole_answer_at_end(buf: &[u8]) -> Result<(u16, Vec<u8>), String> {
    match answer_head(buf)? {
        Some(AnswerHead {
            status,
            length: None,
            chunked: false,
            start,
        }) => Ok((status, buf[start..].to_vec())),
        Some(_) => whole_answer(buf)?.ok_or_else(|| "the answer was cut".into()),
        None => Err("the answer was cut".into()),
    }
}

/// A chunked body, once its last chunk is read.
fn dechunk(mut body: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let mut out = Vec::new();
    loop {
        let Some(eol) = body.windows(2).position(|w| w == b"\r\n") else {
            return Ok(None);
        };
        let size = std::str::from_utf8(&body[..eol])
            .ok()
            .map(|l| l.split(';').next().unwrap_or("").trim())
            .filter(|h| !h.is_empty() && h.len() <= 8 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|h| usize::from_str_radix(h, 16).ok())
            .filter(|&n| n <= MAX_QUERY_ANSWER)
            .ok_or("an unreadable chunk")?;
        let rest = &body[eol + 2..];
        if size == 0 {
            return Ok(Some(out));
        }
        let Some(next) = rest.get(size + 2..) else {
            return Ok(None);
        };
        out.extend_from_slice(&rest[..size]);
        body = next;
    }
}

// ---- DNS-SD: registries found, and the peer-to-peer advertisement. ----

use anyway_control_discovery::net::anyway_dns::browser::BrowseEvent;
pub use anyway_control_discovery::net::anyway_dns::driver::Mdns;
use anyway_control_discovery::net::anyway_dns::driver::{BrowseHandle, Registration as Advert};
use anyway_control_discovery::net::anyway_dns::responder::ServiceSpec;
use anyway_control_discovery::net::anyway_dns::sd::ServiceType;
use anyway_control_discovery::net::anyway_dns::Txt;

/// The Registration API's service type (IS-04 v1.3: `_nmos-register._tcp`).
pub const REGISTER_TYPE: &str = "_nmos-register._tcp";
/// The peer-to-peer Node API's service type.
pub const NODE_TYPE: &str = "_nmos-node._tcp";
/// At most this many registries found are held (any more are not listed, and said).
pub const MAX_FOUND: usize = 16;

/// Registries found by multicast DNS, and this node's peer-to-peer advertisement while no
/// registry holds it.
pub struct Discovery {
    browse: Option<BrowseHandle>,
    advert: Option<(Advert, Vec<(&'static str, String)>)>,
    found: BTreeMap<String, (SocketAddr, u32)>,
    given: BTreeMap<String, (SocketAddr, u32)>,
    development: bool,
    instance: String,
    skipped_said: std::collections::BTreeSet<String>,
    last: Option<Vec<(String, (SocketAddr, u32))>>,
}

impl Discovery {
    /// With the registries given (`--nmos-registry`, priority 0: before any found) and, if
    /// `mdns`, a browse for others. `instance` names the peer-to-peer advertisement.
    pub fn new(given: &[SocketAddr], development: bool, instance: &str) -> Discovery {
        Discovery {
            browse: None,
            advert: None,
            found: BTreeMap::new(),
            given: given
                .iter()
                .map(|a| (format!("http://{a}"), (*a, 0)))
                .collect(),
            development,
            instance: instance_name(instance),
            skipped_said: Default::default(),
            last: None,
        }
    }

    /// One pass: reads what the browse found, gives the node its registries, and advertises
    /// the node peer-to-peer while it is not registered (withdrawn once it is). Returns lines
    /// for the history.
    pub fn step(&mut self, node: &mut Node, mdns: Option<&Mdns>) -> Vec<String> {
        let mut said = Vec::new();
        if let Some(mdns) = mdns {
            if self.browse.is_none() {
                match ServiceType::new(REGISTER_TYPE, "local")
                    .and_then(|r| Ok(vec![r, ServiceType::new(QUERY_TYPE, "local")?]))
                    .map_err(|e| e.to_string())
                    .and_then(|t| mdns.browse(t).map_err(|e| e.to_string()))
                {
                    Ok(b) => self.browse = Some(b),
                    Err(e) => said.push(format!("NMOS: cannot browse for registries: {e}")),
                }
            }
            let query = ServiceType::new(QUERY_TYPE, "local").ok();
            let mut query_found = node.query_found.clone();
            while let Some(e) = self.browse.as_ref().and_then(|b| b.next_event()) {
                match e {
                    // A Query API: kept by name; used only on the host of the registry this
                    // node is registered with (see `query_candidates`).
                    BrowseEvent::Found(info) | BrowseEvent::Updated(info)
                        if Some(&info.service) == query.as_ref() =>
                    {
                        let get = |k: &str| {
                            info.txt
                                .get(k)
                                .flatten()
                                .and_then(|v| std::str::from_utf8(v).ok())
                        };
                        let keys = ["pri", "api_ver", "api_proto", "api_auth"];
                        let txt: Vec<(&str, &str)> =
                            keys.iter().filter_map(|k| Some((*k, get(k)?))).collect();
                        let addr = info.addresses.iter().find(|a| a.is_ipv4()).copied();
                        match (Registry::from_txt(&info.instance, txt, true), addr) {
                            (Ok(_), Some(a))
                                if query_found.len() < MAX_FOUND
                                    || query_found.contains_key(&info.instance) =>
                            {
                                query_found
                                    .insert(info.instance.clone(), SocketAddr::new(a, info.port));
                            }
                            _ => {
                                query_found.remove(&info.instance);
                            }
                        }
                    }
                    BrowseEvent::Lost {
                        instance, service, ..
                    } if Some(&service) == query.as_ref() => {
                        query_found.remove(&instance);
                    }
                    BrowseEvent::Found(info) | BrowseEvent::Updated(info) => {
                        let get = |k: &str| {
                            info.txt
                                .get(k)
                                .flatten()
                                .and_then(|v| std::str::from_utf8(v).ok())
                        };
                        let keys = ["pri", "api_ver", "api_proto", "api_auth"];
                        let txt: Vec<(&str, &str)> =
                            keys.iter().filter_map(|k| Some((*k, get(k)?))).collect();
                        let addr = info.addresses.iter().find(|a| a.is_ipv4()).copied();
                        match (
                            Registry::from_txt(&info.instance, txt, self.development),
                            addr,
                        ) {
                            (Ok(r), Some(a))
                                if self.found.len() < MAX_FOUND
                                    || self.found.contains_key(&info.instance) =>
                            {
                                self.found.insert(
                                    info.instance.clone(),
                                    (SocketAddr::new(a, info.port), r.pri),
                                );
                            }
                            (Ok(_), Some(_)) => said.push(format!(
                                "NMOS: registry {} found but not listed: {MAX_FOUND} are held",
                                info.instance
                            )),
                            (Ok(_), None) => {}
                            (Err(why), _) => {
                                self.found.remove(&info.instance);
                                if self.skipped_said.insert(info.instance.clone()) {
                                    said.push(format!(
                                        "NMOS: registry {} not used: {}",
                                        info.instance,
                                        skipped(&why)
                                    ));
                                }
                            }
                        }
                    }
                    BrowseEvent::Lost { instance, .. } => {
                        self.found.remove(&instance);
                    }
                    _ => {}
                }
            }
            if query_found != node.query_found {
                node.query_found = query_found;
                node.update_query_apis();
            }
        }
        let mut all: Vec<_> = self.given.clone().into_iter().collect();
        all.extend(
            self.found
                .iter()
                .filter(|(name, _)| !self.given.contains_key(*name))
                .map(|(n, r)| (n.clone(), *r)),
        );
        if self.last.as_ref() != Some(&all) {
            node.set_registries(all.clone());
            self.last = Some(all);
        }
        // Peer-to-peer: advertised while no registry holds the node (IS-04 v1.3: the ver_
        // records MUST go once registered, and the advertisement SHOULD).
        match (mdns, node.registrar.is_registered()) {
            (Some(mdns), false) => {
                let txt = node.p2p_txt();
                let stale = self.advert.as_ref().map(|(_, t)| t != &txt);
                match stale {
                    None => match advertise(mdns, &self.instance, node.settings.port, &txt) {
                        Ok(a) => {
                            said.push(format!(
                                "NMOS: advertised peer-to-peer as {} ({NODE_TYPE})",
                                self.instance
                            ));
                            self.advert = Some((a, txt));
                        }
                        Err(e) => said.push(format!("NMOS: cannot advertise peer-to-peer: {e}")),
                    },
                    Some(true) => {
                        // Kept as told only once told: a failed update is tried again next pass.
                        if let Some((a, t)) = self.advert.as_mut() {
                            if let Ok(record) = txt_record(&txt) {
                                if a.update(Some(record), None).is_ok() {
                                    *t = txt;
                                }
                            }
                        }
                    }
                    Some(false) => {}
                }
            }
            _ => {
                if let Some((a, _)) = self.advert.take() {
                    a.unregister();
                    said.push("NMOS: peer-to-peer advertisement withdrawn (registered)".into());
                }
            }
        }
        said
    }
}

impl Discovery {
    /// Withdraws the peer-to-peer advertisement, if it is up (at stop).
    pub fn withdraw(&mut self) -> Option<String> {
        let (a, _) = self.advert.take()?;
        a.unregister();
        Some("NMOS: peer-to-peer advertisement withdrawn (stopping)".into())
    }
}

fn skipped(why: &Skipped) -> String {
    match why {
        Skipped::BadTxt(k) => format!("its TXT record {k} is missing or unreadable"),
        Skipped::NoVersion => "it does not offer IS-04 v1.3".into(),
        Skipped::NotHttp => "it asks for HTTPS (not supported yet)".into(),
        Skipped::NeedsAuthorization => {
            "it asks for authorization (IS-10, not supported yet)".into()
        }
        Skipped::Development => {
            "its priority is 100 or more (development only; --nmos-dev lets it in)".into()
        }
    }
}

/// An instance name of 1 to 63 bytes, cut at a character boundary.
fn instance_name(name: &str) -> String {
    let base = if name.trim().is_empty() {
        "Anyway Route engine"
    } else {
        name.trim()
    };
    let mut out = String::new();
    for c in base.chars() {
        if out.len() + c.len_utf8() > 63 {
            break;
        }
        out.push(c);
    }
    out
}

fn txt_record(txt: &[(&'static str, String)]) -> Result<Txt, String> {
    Txt::new(txt.iter().map(|(k, v)| format!("{k}={v}"))).map_err(|e| e.to_string())
}

fn advertise(
    mdns: &Mdns,
    instance: &str,
    port: u16,
    txt: &[(&'static str, String)],
) -> Result<Advert, String> {
    let service = ServiceType::new(NODE_TYPE, "local").map_err(|e| e.to_string())?;
    let mut spec = ServiceSpec::new(instance, service, port);
    spec.txt = txt_record(txt)?;
    mdns.register(spec).map_err(|e| e.to_string())
}

/// Multicast DNS on the interface holding `address` only (loopback when it is loopback).
pub fn start_mdns(address: std::net::Ipv4Addr) -> std::io::Result<Mdns> {
    use anyway_control_discovery::net::anyway_dns::driver::{InterfaceChoice, MdnsConfig};
    let mut config = MdnsConfig::default();
    config.interfaces = InterfaceChoice::Addresses(vec![address]);
    Mdns::start(config)
}

/// Computes the resources again every [`REFRESH`] from the core, and runs DNS-SD, until the
/// task is dropped.
pub async fn refresh(
    node: Shared_,
    core: Shared,
    mut discovery: Discovery,
    mdns: Option<Mdns>,
    say: Arc<dyn Fn(String) + Send + Sync>,
    mut stop: watch::Receiver<bool>,
    face: FaceFn,
) {
    let (settings, edits, wake) = {
        let n = lock_node(&node);
        (n.settings.clone(), n.edits.clone(), n.wake.clone())
    };
    while !*stop.borrow() {
        // Scheduled activations that are due (the face takes the core's lock: node, then
        // core, as the listener does). Off the runtime's thread, as the listener's are: the
        // face may save the patch, and waits for a send it reopened (`REOPEN_WAIT`).
        let due = {
            let (node, face) = (node.clone(), face.clone());
            tokio::task::spawn_blocking(move || {
                let mut n = lock_node(&node);
                let now = tai_now();
                let mut scheduled = DynFace(face(None));
                let lines: Vec<String> = n
                    .api
                    .poll(now, &mut scheduled)
                    .into_iter()
                    .filter_map(|a| {
                        a.result.err().map(|e| {
                            format!(
                                "NMOS: the scheduled activation of {} failed: {}",
                                a.id, e.error
                            )
                        })
                    })
                    .collect();
                n.take_activated();
                let settings = n.monitors.is_some().then(|| n.settings.clone());
                drop(n);
                // Files are read with no lock held.
                if let Some(links) = settings.map(|s| read_links(&s)) {
                    if let Some(m) = lock_node(&node).monitors.as_mut() {
                        m.links = links;
                    }
                }
                lines
            })
        };
        let mut lines = due.await.unwrap_or_default();
        // The core's lock alone, then the node's (see `Node::apply`); a snapshot taken across
        // an activation is taken again, up to STALE_TRIES times.
        for tries in 1..=STALE_TRIES {
            let mut n = if tries < STALE_TRIES {
                let seen = edits.load(Ordering::SeqCst);
                let snap = snapshot(&lock(&core), &settings);
                let mut n = lock_node(&node);
                if n.is_stale(seen) {
                    continue;
                }
                n.apply_now(snap, tai_now());
                n
            } else {
                // The last try: the node's lock, then the core's (the listener's order), so no
                // activation can come between the snapshot and its use.
                let mut n = lock_node(&node);
                let snap = snapshot(&lock(&core), &settings);
                n.apply_now(snap, tai_now());
                n
            };
            n.look();
            lines.extend(discovery.step(&mut n, mdns.as_ref()));
            break;
        }
        for l in lines {
            say(l);
        }
        // Until the next pass, or a scheduled activation due sooner.
        let wait = {
            let n = lock_node(&node);
            n.api.next_deadline().map_or(REFRESH, |d| {
                // Past already: at once.
                d.checked_sub(tai_now())
                    .map_or(Duration::ZERO, |d| d.as_duration())
                    .min(REFRESH)
            })
        };
        tokio::select! {
            _ = tokio::time::sleep(wait.max(Duration::from_millis(1))) => {}
            _ = wake.notified() => {}
            _ = stop.changed() => {}
        }
    }
    if let Some(l) = discovery.withdraw() {
        say(l);
    }
}

// ---- Start and stop. ----

/// What `--nmos` and its flags ask for.
#[derive(Clone, Debug)]
pub struct Start {
    pub settings: NodeSettings,
    /// Shared with the Connection API's face: moves with each change it applies.
    pub edits: Arc<AtomicU64>,
    pub options: Options,
    pub registries: Vec<SocketAddr>,
    pub development: bool,
    /// Shared with the face's [`RegistryFinder`]: the registry's Query APIs.
    pub query_apis: QueryApis,
}

/// A node being served: its tasks.
pub struct Running {
    pub node: Shared_,
    pub at: SocketAddr,
    stop: watch::Sender<bool>,
    serving: Option<tokio::task::JoinHandle<()>>,
    refreshing: Option<tokio::task::JoinHandle<()>>,
    registering: Option<tokio::task::JoinHandle<()>>,
}

/// Dropped without [`Running::stop`] (an early return): every task is ended at once, so the
/// port is let go and nothing goes on heartbeating; nothing is unregistered.
impl Drop for Running {
    fn drop(&mut self) {
        self.close_sessions();
        for t in [
            &mut self.serving,
            &mut self.refreshing,
            &mut self.registering,
        ] {
            if let Some(t) = t.take() {
                t.abort();
            }
        }
    }
}

/// The longest a stop waits to unregister.
pub const UNREGISTER_WAIT: Duration = Duration::from_secs(2);

/// Binds the NMOS port and starts serving, refreshing and registering. Must be called in a
/// tokio runtime. `mdns`: the multicast DNS engine to browse and advertise with (none with
/// `--no-announce`: only the registries given are used).
pub async fn start(
    core: &Shared,
    start: Start,
    mdns: Option<Mdns>,
    face: FaceFn,
    say: Arc<dyn Fn(String) + Send + Sync>,
) -> std::io::Result<Running> {
    let mut settings = start.settings;
    let listener = TcpListener::bind((settings.address, settings.port)).await?;
    let at = listener.local_addr()?;
    settings.port = at.port();
    let name = lock(core).patch().name.clone();
    let mut n = Node::new(
        &lock(core),
        settings,
        start.options.cors.clone(),
        tai_now(),
        start.edits.clone(),
    );
    n.query_apis = start.query_apis.clone();
    n.api.set_host_names(host_names(&start.options.names));
    if n.settings.ncp {
        n.monitors = Some(Monitors::new(
            core.clone(),
            &n.settings,
            &start.options,
            say.clone(),
        ));
        n.look();
    }
    let node = Arc::new(Mutex::new(n));
    let discovery = Discovery::new(&start.registries, start.development, &name);
    let (stop, stopping) = watch::channel(false);
    let serving = tokio::spawn(serve(listener, node.clone(), start.options, face.clone()));
    let refreshing = tokio::spawn(refresh(
        node.clone(),
        core.clone(),
        discovery,
        mdns,
        say.clone(),
        stopping.clone(),
        face.clone(),
    ));
    let registering = tokio::spawn(register(node.clone(), Instant::now(), say, stopping));
    Ok(Running {
        node,
        at,
        stop,
        serving: Some(serving),
        refreshing: Some(refreshing),
        registering: Some(registering),
    })
}

impl Running {
    /// Ends the status monitors' sessions: once the refresh stops, what they show is old.
    fn close_sessions(&self) {
        if let Some(m) = &lock_node(&self.node).monitors {
            m.ncp.close();
        }
    }

    /// Unregisters (children first, the node last; at most [`UNREGISTER_WAIT`]), withdraws
    /// the advertisement and stops serving.
    pub async fn stop(mut self) {
        let _ = self.stop.send(true);
        self.close_sessions();
        // The refresh ends its pass and withdraws the advertisement.
        if let Some(mut t) = self.refreshing.take() {
            if tokio::time::timeout(STOPPING_CALL, &mut t).await.is_err() {
                t.abort();
            }
        }
        lock_node(&self.node).registrar.shutdown();
        if let Some(mut t) = self.registering.take() {
            if tokio::time::timeout(UNREGISTER_WAIT, &mut t).await.is_err() {
                t.abort();
                let _ = t.await;
            }
        }
        if let Some(t) = self.serving.take() {
            t.abort();
            let _ = t.await;
        }
    }
}

/// The hardware address of interface `name`, where the system shows it (Linux's
/// `/sys/class/net`); `None` elsewhere.
pub fn mac_of(name: &str) -> Option<[u8; 6]> {
    if name.is_empty() || name.contains(['/', '.']) {
        return None;
    }
    let text = std::fs::read_to_string(format!("/sys/class/net/{name}/address")).ok()?;
    let mut out = [0u8; 6];
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    for (o, p) in out.iter_mut().zip(parts) {
        *o = u8::from_str_radix(p, 16).ok()?;
    }
    (out != [0; 6]).then_some(out)
}

#[cfg(test)]
mod tests;
