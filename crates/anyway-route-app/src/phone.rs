// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The phone's one object, [`MobileCore`] (aes-coordination
//! `notes/mobile/2026-12-20-ios-core-api.md`); Swift sees it through anyway-route-mobile.
//!
//! - The routing model is anyway-route-core's `view` (shared with every controller): mirrors
//!   in, rows and picks out; a pick in, the AES70 calls the routing page makes out.
//! - [`control`]: the AES70 mirrors (OCP.1 over TCP) and the writes.
//! - [`listen`]: Route's engine playing Listen L and R, two independent mono receives (up to
//!   two streams, kept in step: `listen_timing`), into the phone's sound output,
//!   packet-timed.
//! - [`streams`]: SAP heard on the phone's interface.
//!
//! Reads come from memory and never wait on the network; writes wait for the engine, 3 s at
//! most for each answer. The core runs its own Tokio runtime. Dropping the object stops everything.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::api::*;
use crate::report::{ReportEngine, ReportFile};
use crate::route_view::RouteView;
use crate::take::Lock;
use crate::{
    control, known, listen, pairing, phone_send, route_view, search, stream_cache, streams, words,
};

use anyway_control_face::wire::{TakeEntry, FORMAT};
use anyway_route_core::ident::random_u64;
use anyway_route_core::view;
use anyway_route_core::view::lock;
use anyway_route_core::view::matrix::ListenOptions;
use serde_json::json;

/// A device as the person reads about it before they act on it: what they say yes to. Each act
/// (`forget`, `pair`) takes the one it was asked with, and is
/// refused with a line, nothing done, when another device or another address is there by then.
/// From `shown_device` (or `ask_engine`), and given back as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownDevice {
    /// The device's row.
    pub id: String,
    /// Where it answers, `address:port`; "" when that is not known.
    pub address: String,
    /// Its device ID, 32 hex digits; "" when it says none.
    pub device_id: String,
    /// Its name, to show in the question.
    pub name: String,
    /// The connection it was read on (0: none): an answer about one that says no device ID is of
    /// what is on that connection.
    pub connection: u64,
}

/// One of the person's own that does not answer now (`silent_devices`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SilentDevice {
    /// The device as it is saved.
    pub shown: ShownDevice,
    /// When it last answered, in seconds since 1970. Never later than now, also when the
    /// phone's clock was wrong: the app shows its day and need not compare it with its own
    /// clock. None: no answer was noted (`SilentDevices::noted_since`).
    pub last_answered: Option<u64>,
}

/// The person's own devices that do not answer now (`silent_devices`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SilentDevices {
    /// Tried from here without an answer, on a network the phone is on, while another of the
    /// person's own there answered, before the try and 45 s after it; the longest silent first. "Not answered since" and the day.
    pub silent: Vec<SilentDevice>,
    /// Likewise, but no answer of theirs was ever noted: added wrongly, or silent since before
    /// `noted_since`. "No answer noted since" and that day, or since it was added.
    pub not_noted: Vec<SilentDevice>,
    /// "Can't tell from here": on a network the phone is not on, not tried yet, none of
    /// the person's others there answers either, or known by a name, which may lead somewhere else today.
    pub cannot_tell: Vec<SilentDevice>,
    /// Since when answers are noted, in seconds since 1970.
    pub noted_since: u64,
}

impl From<control::Shown> for ShownDevice {
    fn from(s: control::Shown) -> ShownDevice {
        ShownDevice {
            id: s.id,
            address: s.at,
            device_id: s.aid.map_or_else(String::new, |aid| known::Who::hex(&aid)),
            name: s.name,
            connection: s.conn,
        }
    }
}

impl From<ShownDevice> for control::Shown {
    fn from(s: ShownDevice) -> control::Shown {
        let hex = |s: &str| {
            (s.len() == 32)
                .then(|| u128::from_str_radix(s, 16).ok())
                .flatten()
        };
        control::Shown {
            aid: hex(&s.device_id).map(u128::to_be_bytes),
            id: s.id,
            at: s.address,
            name: s.name,
            conn: s.connection,
        }
    }
}

/// What an app says of itself where the core gives no sentence with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppWords {
    /// `CoreError::Unreachable`.
    pub no_answer: String,
    /// `CoreError::NotFound`.
    pub gone: String,
    /// A question did not come on the screen: nothing was done.
    pub not_asked: String,
    /// What was scanned or opened is no engine's code.
    pub not_our_code: String,
}

/// The app's sentences.
pub fn app_words() -> AppWords {
    AppWords {
        no_answer: words::DID_NOT_ANSWER.to_string(),
        gone: words::GONE.to_string(),
        not_asked: words::NOT_ASKED.to_string(),
        not_our_code: words::NOT_OUR_CODE.to_string(),
    }
}

/// What the core is started with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreConfig {
    /// The app's Application Support folder: the export files and the listen history go there.
    pub state_dir: String,
    /// The interface SAP is heard and streams are received on, by its IPv4 address or its name
    /// (as the system lists it: `en0`); None: the phone's own choice (Wi-Fi when it is up, else
    /// the first up). One no interface has (or an IPv6 address) is the same as None, and why is
    /// said once. 127.0.0.1 is taken though no interface lists it, for tests.
    pub interface: Option<String>,
    /// Whether the app can receive multicast: on an iPhone, whether its build claims Apple's
    /// multicast entitlement (granted on request). False: a multicast stream not heard is said
    /// to be the app's lack of multicast access, not the Wi-Fi's. Streams an engine sends to
    /// the phone (unicast) are heard either way.
    pub multicast: bool,
    /// Whether SAP is heard at all. False: only the streams the engines list (debug builds of
    /// the app held to loopback, so that nothing of the network around is heard).
    pub sap: bool,
    /// Held to loopback (debug builds of the app on the Simulator, never a release): the
    /// interface is 127.0.0.1, SAP is not heard and nothing is searched for; Listen plays into
    /// no sound device (the Simulator's output is the Mac's); of what the
    /// engines list nothing is mirrored; the person may add only an address on loopback,
    /// pairing is refused, and no connection is made to anything but loopback. Nothing of
    /// the network around reaches the core.
    pub loopback_only: bool,
}

/// Told when anything the core shows may have changed: re-read. Called from a core thread, at
/// most 10 times a second, with no payload.
pub trait CoreObserver: Send + Sync {
    fn core_changed(&self);
}

/// What a core held to loopback (`CoreConfig::loopback_only`) says of an address it refuses.
pub const HELD_REFUSED: &str = "not added: this debug run is held to 127.0.0.1";

/// The fastest the observer is told: 10 times a second.
pub const OBSERVER_GAP: Duration = Duration::from_millis(100);

/// Coalesces changes: a thread tells the observer once for any number of changes, then waits
/// [`OBSERVER_GAP`].
struct Coalescer {
    state: Arc<(Mutex<Pending>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Pending {
    dirty: bool,
    stop: bool,
    observer: Option<Arc<dyn CoreObserver>>,
}

impl Coalescer {
    fn start() -> Coalescer {
        let state = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let shared = state.clone();
        let thread = std::thread::Builder::new()
            .name("mobile-observer".into())
            .spawn(move || {
                let (m, cv) = &*shared;
                loop {
                    let observer = {
                        let mut p = m.lock().unwrap_or_else(PoisonError::into_inner);
                        while !p.dirty && !p.stop {
                            p = cv.wait(p).unwrap_or_else(PoisonError::into_inner);
                        }
                        if p.stop {
                            return;
                        }
                        p.dirty = false;
                        p.observer.clone()
                    };
                    // Outside the lock: the observer may call back into the core.
                    if let Some(o) = observer {
                        o.core_changed();
                    }
                    std::thread::sleep(OBSERVER_GAP);
                }
            })
            .ok();
        Coalescer { state, thread }
    }

    fn poke(&self) {
        let (m, cv) = &*self.state;
        m.lock().unwrap_or_else(PoisonError::into_inner).dirty = true;
        cv.notify_one();
    }

    fn poker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let state = Arc::downgrade(&self.state);
        Arc::new(move || {
            if let Some(s) = state.upgrade() {
                let (m, cv) = &*s;
                m.lock().unwrap_or_else(PoisonError::into_inner).dirty = true;
                cv.notify_one();
            }
        })
    }

    fn set(&self, observer: Option<Box<dyn CoreObserver>>) {
        let (m, _) = &*self.state;
        m.lock().unwrap_or_else(PoisonError::into_inner).observer = observer.map(Arc::from);
        self.poke();
    }
}

impl Drop for Coalescer {
    fn drop(&mut self) {
        let (m, cv) = &*self.state;
        m.lock().unwrap_or_else(PoisonError::into_inner).stop = true;
        cv.notify_one();
        if let Some(t) = self.thread.take() {
            // The last hold on the core may be let go inside core_changed, on the observer's
            // own thread: it cannot wait for itself, and ends at its next look at `stop`.
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
    }
}

/// Options a Rust caller (a test) may give beyond [`CoreConfig`].
pub struct Options {
    /// The interface SAP is heard and streams are received on; None: the first one up that is
    /// not loopback (else loopback).
    pub interface: Option<Ipv4Addr>,
    /// The sound output (see [`listen::OpenAudio`]).
    pub audio: listen::OpenAudio,
    /// Whether to listen for SAP at all.
    pub sap: bool,
    /// Whether a pairing code may point at loopback (tests, whose engines listen there; never
    /// on a phone).
    pub pair_loopback: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            interface: None,
            audio: listen::system_output(),
            sap: true,
            pair_loopback: false,
        }
    }
}

/// The interface `given` names among `interfaces` (name, address), by address or by name:
/// Ok(None) when none is given; Err(why) for one that is not there, to fall back from.
/// Loopback is taken by address though it is never listed (tests).
fn chosen_interface_in(
    given: Option<&str>,
    interfaces: &[(String, Ipv4Addr)],
) -> Result<Option<Ipv4Addr>, String> {
    let Some(given) = given.map(str::trim).filter(|g| !g.is_empty()) else {
        return Ok(None);
    };
    if let Ok(address) = given.parse::<Ipv4Addr>() {
        if address == Ipv4Addr::LOCALHOST || interfaces.iter().any(|(_, a)| *a == address) {
            return Ok(Some(address));
        }
        return Err(format!("no interface has the address {address}"));
    }
    if given.parse::<std::net::Ipv6Addr>().is_ok() {
        return Err(format!(
            "{given} is an IPv6 address; streams are received over IPv4"
        ));
    }
    interfaces
        .iter()
        .find(|(name, _)| name == given)
        .map(|(_, address)| Some(*address))
        .ok_or_else(|| format!("no interface is named {given}"))
}

/// [`chosen_interface_in`] the system's interfaces; one not there falls back, said once.
fn chosen_interface(given: Option<&str>) -> Option<Ipv4Addr> {
    match chosen_interface_in(given, &anyway_stream::net::interfaces()) {
        Ok(chosen) => chosen,
        Err(why) => {
            eprintln!("anyway-route-app: interface {why}: the phone's own choice is used");
            None
        }
    }
}

/// Where the phone is on the network now, read again at each use (a listen, a send asked for, a
/// search): the network can change under the core.
pub type Here = Arc<dyn Fn() -> Ipv4Addr + Send + Sync>;

/// The system's IPv4 interfaces now: name, address, netmask.
fn system_interfaces() -> Vec<(String, Ipv4Addr, Ipv4Addr)> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) => Some((i.name, v4.ip, v4.netmask)),
            if_addrs::IfAddr::V6(_) => None,
        })
        .collect()
}

/// What the phone may connect to now. From a pairing code: the local ranges, and a public
/// address only on a subnet of its Wi-Fi or wired interface as it stands
/// ([`search::own_subnets`]). From an engine's list of devices found: only those subnets, and
/// a link-local IPv6 zone only of those interfaces ([`search::own_zones`]). Loopback only for
/// tests.
fn reach_now(loopback: bool) -> pairing::Allow {
    let all = if_addrs::get_if_addrs().unwrap_or_default();
    let zones: Vec<(String, Option<u32>)> = all.iter().map(|i| (i.name.clone(), i.index)).collect();
    let interfaces: Vec<(String, std::net::IpAddr, std::net::IpAddr)> = all
        .into_iter()
        .map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) => (i.name, v4.ip.into(), v4.netmask.into()),
            if_addrs::IfAddr::V6(v6) => (i.name, v6.ip.into(), v6.netmask.into()),
        })
        .collect();
    pairing::Allow {
        loopback,
        own: search::own_subnets(&interfaces),
        zones: search::own_zones(&zones),
    }
}

/// The phone's address now: Wi-Fi, else a wired adapter ([`search::lan`]; never the cellular
/// link); loopback when neither is up.
fn phone_address() -> Ipv4Addr {
    search::lan(&system_interfaces()).map_or(Ipv4Addr::LOCALHOST, |(a, _)| a)
}

/// How long each address of a pairing code may take to connect, and then to answer as an
/// engine.
pub const PAIR_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Reads an engine's pairing code (what its QR code holds), for the app to say whose it is
/// before it pairs.
pub fn engine_code(text: String) -> Result<pairing::EngineCode, CoreError> {
    pairing::parse(&text)
}

/// The lines of the question before the phone connects to an engine's code: the name it
/// claims (`code_name`) and its `addresses` while nothing has answered; once `shown` answered
/// (`ask_engine`), its name and address, both names when the code claimed another, and the one
/// it would replace (`pair_replaces`).
pub fn connect_lines(
    code_name: String,
    addresses: Vec<String>,
    shown: Option<ShownDevice>,
    replaces: Option<ShownDevice>,
) -> Vec<String> {
    let shown = shown.map(control::Shown::from);
    let replaces = replaces.map(control::Shown::from);
    control::connect_lines(&code_name, &addresses, shown.as_ref(), replaces.as_ref())
}

/// What a question shows of a device as it answered (`shown_device`), a line each: its address,
/// then its name, or that it gives none.
pub fn shown_lines(shown: ShownDevice) -> Vec<String> {
    control::shown_lines(&shown.into())
}

/// The core.
pub struct MobileCore {
    /// The marks at the matrix's rows and columns.
    levels: crate::levels::Levels,
    // Dropped in this order: the listen engine, the SAP browse, the mirrors, the runtime, the
    // observer.
    listener: Arc<listen::Listener>,
    /// The sends to the phone the listening plays, one per stream, kept while it listens.
    phone_send: phone_send::Keeper,
    /// What the Listen columns were last patched to ([`MobileCore::set_listen`]).
    listen_patch: Mutex<ListenPatch>,
    /// One `set_listen` at a time (an `interrupt` does not wait for it).
    listen_turn: Mutex<()>,
    /// Joined again by [`MobileCore::network_changed`]; None when SAP is not heard at all.
    sap: Mutex<Option<streams::Sap>>,
    /// How many times SAP was joined again (for tests).
    sap_joins: std::sync::atomic::AtomicU64,
    control: control::Control,
    /// See [`MobileCore::report_progress`].
    report_said: Mutex<String>,
    runtime: Option<tokio::runtime::Runtime>,
    coalescer: Coalescer,
    /// Where the phone is now: whose subnet a search tries.
    here: Here,
    /// What a pairing code may point at beyond the phone's networks.
    pair_loopback: bool,
    /// Held to loopback (`CoreConfig::loopback_only`).
    loopback_only: bool,
    /// A search is under way (one at a time).
    searching: Arc<std::sync::atomic::AtomicBool>,
    /// The streams listed last.
    stream_cache: stream_cache::StreamCache,
    fading: stream_cache::Fading,
    /// The screen's lock, with what waits for TAKE.
    lock: Arc<Lock>,
    sets: crate::sets::Sets,
    changed: Arc<dyn Fn() + Send + Sync>,
}

impl MobileCore {
    /// Starts the core with `options`.
    pub fn with_options(config: CoreConfig, options: Options) -> Arc<MobileCore> {
        let coalescer = Coalescer::start();
        let changed = coalescer.poker();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("mobile-core")
            .enable_all()
            .build()
            .expect("the core's runtime starts");
        let held = config.loopback_only;
        let here: Here = match options
            .interface
            .or_else(|| chosen_interface(config.interface.as_deref()))
        {
            _ if held => Arc::new(|| Ipv4Addr::LOCALHOST),
            Some(fixed) => Arc::new(move || fixed),
            None => Arc::new(phone_address),
        };
        let interface = here();
        let state_dir = PathBuf::from(&config.state_dir);
        // What the core keeps there is written as it goes: the directory must be there.
        // Not there yet: this is the first start since the app was installed. An app that was
        // here before has it, whatever is in it: who makes it before the core takes that away.
        let first = std::fs::symlink_metadata(&state_dir)
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        let _ = std::fs::create_dir_all(&state_dir);
        let stream_cache = stream_cache::StreamCache::load(state_dir.join(stream_cache::FILE));
        let pair_loopback = options.pair_loopback;
        let control = control::Control::remembering(
            runtime.handle().clone(),
            changed.clone(),
            known::Known::load(state_dir.join(known::FILE)),
            // Held to loopback: nothing an engine lists, or the browser hears, is taken.
            Arc::new(move || {
                if held {
                    pairing::Allow::default()
                } else {
                    reach_now(pair_loopback)
                }
            }),
        );
        if held {
            control.hold_to_loopback();
        }
        // SAP is heard only when both the options and the config say so.
        let sap = (options.sap && config.sap && !held)
            .then(|| streams::Sap::start(interface, changed.clone()));
        // Held to loopback (the Simulator), Listen plays into no sound device: the system's
        // output there is the Mac's.
        let audio: listen::OpenAudio = if held {
            Arc::new(|| {
                Ok(Box::new(anyway_route::card::NullSink::new(2))
                    as Box<dyn anyway_route::sink::Sink>)
            })
        } else {
            options.audio
        };
        let disk = runtime.handle().clone();
        let lock = Lock::kept_in(&state_dir, first, move |file, n, text| {
            disk.spawn_blocking(move || file.write(n, &text));
        });
        let listener = Arc::new(listen::Listener::new(
            state_dir,
            here.clone(),
            audio,
            changed.clone(),
        ));
        listener.set_can_multicast(config.multicast);
        let phone_send = phone_send::Keeper::new(control.clone(), listener.clone(), here.clone());
        let ears = Arc::downgrade(&listener);
        let own: crate::levels::OwnLevels =
            Arc::new(move |on| ears.upgrade().map_or([None; 2], |l| l.levels(on)));
        let levels = crate::levels::Levels::start(control.clone(), Some(own));
        Arc::new(MobileCore {
            levels,
            listener,
            phone_send,
            listen_patch: Mutex::new(ListenPatch::default()),
            listen_turn: Mutex::new(()),
            sap: Mutex::new(sap),
            sap_joins: std::sync::atomic::AtomicU64::new(0),
            control,
            report_said: Mutex::new(String::new()),
            runtime: Some(runtime),
            coalescer,
            here,
            pair_loopback: options.pair_loopback,
            loopback_only: held,
            searching: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            changed,
            stream_cache,
            fading: stream_cache::Fading::default(),
            lock,
            sets: Default::default(),
        })
    }

    /// How many times SAP was joined again by [`MobileCore::network_changed`] (for tests).
    #[doc(hidden)]
    pub fn sap_joins(&self) -> u64 {
        self.sap_joins.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// One device as the mirror holds it (for tests: not in the bindings, where the device page
    /// is `RouteView.devicePage` and a patch is `act`).
    #[doc(hidden)]
    pub fn device(&self, id: String) -> Option<DeviceDetail> {
        let d = view::detail(&self.control.snapshot(), &id)?;
        Some(DeviceDetail {
            row: DeviceRow::of(d.row, self.old_lines().remove(&id)),
            outputs: d.outputs,
            sends: d.sends,
            alerts: d.alerts,
        })
    }

    /// Looks for engines at `hosts` on `port` (a search's sweep, for tests).
    #[doc(hidden)]
    pub fn sweep_hosts(&self, hosts: Vec<Ipv4Addr>, port: u16) {
        let control = self.control.clone();
        if let Some(rt) = &self.runtime {
            rt.spawn(search::find(control, hosts, port));
        }
    }

    /// Starts the receive of `stream` playing `map`: from a send to the phone when an engine
    /// sends it, else by multicast. Played only if no stop or interrupt landed since its
    /// restart (see [`phone_send::Keeper::play`]).
    fn receive(
        &self,
        devices: &[view::Device],
        stream: String,
        info: &anyway_stream::proto::sdp::StreamInfo,
        map: Vec<anyway_route_core::patch::MapEntry>,
    ) -> Result<(), CoreError> {
        let generation = self.phone_send.restart_stream(&stream);
        let started = self.start(devices, stream.clone(), info, map, generation);
        self.phone_send.started(&stream);
        started
    }

    /// `receive` from its generation on.
    fn start(
        &self,
        devices: &[view::Device],
        stream: String,
        info: &anyway_stream::proto::sdp::StreamInfo,
        map: Vec<anyway_route_core::patch::MapEntry>,
        generation: u64,
    ) -> Result<(), CoreError> {
        let source = phone_send::source_of(devices, &stream);
        let asked = match &source {
            Some((engine, inputs)) => self.phone_send.ask(engine, &stream, inputs)?,
            None => None,
        };
        match (&source, &asked) {
            (Some((engine, inputs)), Some(a)) => self.phone_send.play(
                stream,
                &a.info,
                map,
                Some((engine.clone(), inputs.clone(), a)),
                generation,
            ),
            _ => self.phone_send.play(stream, info, map, None, generation),
        }
    }

    /// The one turn at changing what the ears play.
    fn listen_turn(&self) -> MutexGuard<'_, ()> {
        self.listen_turn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// [`MobileCore::set_listen`] by a caller that holds the turn (`_turn`), so that what it
    /// read of the patch to make `patch` is still so when `patch` is applied.
    fn set_listen_locked(
        &self,
        _turn: &MutexGuard<'_, ()>,
        patch: ListenPatch,
    ) -> Result<(), CoreError> {
        let devices = self.control.mirrors();
        let heard = self.heard();
        // A stream held whose description is gone (no longer announced) is known by the one
        // it plays from; one with neither is refused by ear in the check.
        let mut infos = std::collections::BTreeMap::new();
        for s in [&patch.left, &patch.right].into_iter().flatten() {
            let info = view::streams::description(&devices, &heard, &s.stream)
                .or_else(|| self.listener.info_of(&s.stream));
            if let Some(info) = info {
                infos.insert(s.stream.clone(), info);
            }
        }
        patch
            .check(|id| infos.get(id).map(|i| i.channels))
            .map_err(|(ear, why)| CoreError::refused(format!("Listen {}: {why}", ear.name())))?;
        let receives = patch.receives();
        for held in self.listener.streams() {
            if !receives.iter().any(|r| r.stream == held) {
                self.phone_send.end_stream(&held);
            }
        }
        let mut kept = patch.clone();
        let mut first = None;
        for r in receives {
            let info = &infos[&r.stream];
            let ears = [Ear::Left, Ear::Right]
                .into_iter()
                .filter(|e| r.map.iter().any(|m| m.output == e.output()))
                .collect::<Vec<_>>();
            let held = self.listener.streams().contains(&r.stream);
            let stream = r.stream.clone();
            let said = if held {
                self.phone_send.set_map(&r.stream, r.map)
            } else {
                self.receive(&devices, r.stream, info, r.map)
            };
            if let Err(e) = said {
                // Its ears are cleared: what it played stops with them (a map that could not be
                // changed plays on as it was), so the patch and the audio agree.
                if held {
                    self.phone_send.end_stream(&stream);
                }
                for &ear in &ears {
                    kept = kept.set(ear, None);
                }
                if first.is_none() {
                    let names: Vec<&str> = ears.iter().map(|e| e.name()).collect();
                    let why = match e {
                        CoreError::Refused { reason } => reason,
                        other => other.to_string(),
                    };
                    first = Some(CoreError::refused(format!(
                        "Listen {}: {why}",
                        names.join(" and ")
                    )));
                }
            }
        }
        // What is listened to is used from now on: nothing else ever plays in its place unasked.
        let heard = [&kept.left, &kept.right].into_iter().flatten();
        let from = |s: &ListenSource| phone_send::source_of(&devices, &s.stream).map(|f| f.0);
        let from: Vec<String> = heard.filter_map(from).collect();
        self.control.use_all(from.iter().map(String::as_str));
        *self
            .listen_patch
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = kept;
        (self.changed)();
        first.map_or(Ok(()), Err)
    }

    /// The phone's two ears as the matrix draws them: what each plays and its state, and the
    /// streams the phone hears that may be listened to.
    fn listen_options(&self) -> ListenOptions {
        let report = self.listen_report();
        let status = |e: Option<&ListenEarReport>| e.map(route_view::listen_status);
        ListenOptions {
            columns: self.listen_columns(),
            left: status(report.as_ref().and_then(|r| r.left.as_ref())),
            right: status(report.as_ref().and_then(|r| r.right.as_ref())),
            heard: self
                .streams()
                .into_iter()
                .filter(|s| !s.stale && !s.off)
                .collect(),
        }
    }

    /// `made`, of a change to `device`: a device that took one is used from now on.
    fn used(&self, device: &str, made: Result<(), CoreError>) -> Result<(), CoreError> {
        if made.is_ok() {
            self.control.use_all([device]);
        }
        made
    }

    fn heard(&self) -> std::collections::BTreeMap<String, anyway_stream::proto::sdp::StreamInfo> {
        self.sap
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|s| s.heard())
            .unwrap_or_default()
    }
}

impl MobileCore {
    /// Starts the core: no devices yet (`add_address` adds them), SAP heard on the phone's
    /// interface (unless `config.sap` is false).
    pub fn new(config: CoreConfig) -> Arc<MobileCore> {
        MobileCore::with_options(config, Options::default())
    }

    /// Every device known, by name.
    pub fn devices(&self) -> Vec<DeviceRow> {
        let mut old = self.old_lines();
        let rows = view::rows(&self.control.snapshot()).into_iter();
        let mut rows: Vec<DeviceRow> = rows
            .map(|r| {
                let old = old.remove(&r.id);
                DeviceRow::of(r, old)
            })
            .collect();
        // A Dante device is known by what the engines say.
        let dante = |r: &DeviceRow| r.kind == DeviceKind::Dante;
        if !rows.iter().any(|r| r.answers && !dante(r)) {
            rows.iter_mut().for_each(|r| r.answers = false);
        }
        rows
    }

    /// The line for the foot of the device list when devices were found that are not in it: how
    /// many, and why (they have not answered, or wait for their turn to be tried: at most 64
    /// at once, four at one address). A found device is listed once it has answered.
    /// Then, a line each: devices that say they are the same as one listed, how many the person
    /// added are not saved (256 are kept), and that the list could not be written. None when
    /// there is nothing to say.
    pub fn devices_note(&self) -> Option<String> {
        self.control.found_note()
    }

    /// Whose each device is, and why one is not connected when the rule keeps it away: for the
    /// Live panel (a device of no row here, a Dante one, is not the phone's to judge).
    pub fn trust(&self) -> Vec<DeviceTrust> {
        let all = self.control.trust().into_iter();
        all.map(|(id, own, kept)| DeviceTrust {
            id: id.clone(),
            own,
            reason: kept.then(|| words::OTHER_NETWORK.to_string()),
            address: self.control.place_of(&id),
        })
        .collect()
    }

    /// Engine `device` named `name`. Waits for the engine: call it off the main thread.
    pub fn set_name(&self, device: String, name: String) -> Result<(), CoreError> {
        self.used(&device, self.control.rename(&device, &name))
    }

    /// Engine `device` placed at location `text`. Waits for the engine: call it off the main
    /// thread.
    pub fn set_location(&self, device: String, text: String) -> Result<(), CoreError> {
        self.used(&device, self.control.set_location(&device, &text))
    }

    /// Output (`output` true) or input `index`, from 1, of engine `device` named `name`. Waits
    /// for the engine: call it off the main thread.
    pub fn set_port_name(
        &self,
        device: String,
        output: bool,
        index: u16,
        name: String,
    ) -> Result<(), CoreError> {
        let made = self.control.name_port(&device, output, index, &name);
        self.used(&device, made)
    }

    /// The delay of receive `receive` of engine `device`, in µs; 0: automatic. Waits for the
    /// engine: call it off the main thread.
    pub fn set_delay(&self, device: String, receive: u32, us: u32) -> Result<(), CoreError> {
        let made = self.control.set_delay(&device, receive, us);
        self.used(&device, made)
    }

    /// Send `send` of engine `device` sends to `address`, "a.b.c.d:port" as it was typed. Waits
    /// for the engine: call it off the main thread.
    pub fn set_send_address(
        &self,
        device: String,
        send: u32,
        address: String,
    ) -> Result<(), CoreError> {
        let at: SocketAddrV4 = address.trim().parse().map_err(|_| CoreError::Refused {
            reason: "a.b.c.d:port".to_string(),
        })?;
        let made = self
            .control
            .set_send_address(&device, send, *at.ip(), at.port());
        self.used(&device, made)
    }

    /// Another computer has engine `device`'s place, which is silent for it: the address of its
    /// web page, or "" ([`Control::place_taken`]).
    pub fn place_taken(&self, device: String) -> Option<String> {
        self.control.place_taken(&device)
    }

    /// How engine `device` shows which computer it is ("Screen", "Tone", "Nothing to show");
    /// an error where it cannot be asked to. Waits for the engine: call it off the main thread.
    pub fn identify_by(&self, device: String) -> Result<String, CoreError> {
        self.control.identify_by(&device)
    }

    /// Engine `device` shows which computer it is, for 10 s. Waits for the engine: call it off
    /// the main thread.
    pub fn identify(&self, device: String) -> Result<(), CoreError> {
        let made = self.control.identify_now(&device);
        self.used(&device, made)
    }

    /// The engines "Report" offers ([`Control::report_engines`]).
    pub fn report_engines(&self) -> Vec<ReportEngine> {
        self.control.report_engines()
    }

    /// "Report" ([`Control::report`]) of the engines `ids`, by the phone's clock. Waits for
    /// every engine: call it off the main thread.
    pub fn report(&self, ids: Vec<String>) -> ReportFile {
        let progress = |done: usize, of: usize| {
            let said = format!(
                "{done} of {of} engine{} answered",
                if of == 1 { "" } else { "s" }
            );
            *self.report_said() = said;
        };
        progress(0, ids.len());
        let file = self.control.report(&ids, &progress, "phone");
        self.report_said().clear();
        file
    }

    /// How far the report being made has come; "" when none is.
    pub fn report_progress(&self) -> String {
        self.report_said().clone()
    }

    fn report_said(&self) -> MutexGuard<'_, String> {
        self.report_said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// "Ready check" ([`Control::ready`]), with what waits for TAKE and the set of ID `set`,
    /// the one opened last ("" for none). Waits for every engine: call it off the main thread.
    pub fn ready_check(&self, set: String) -> String {
        let set = self.sets.set(&set);
        self.control.ready(self.lock.waiting(), set.as_ref())
    }

    /// Mirrors the AES70 device at `host`:`port`, which **the person chose** (typed it, say):
    /// `host` an IPv4 or IPv6 address or a name, which is looked up again at each connection.
    /// It is theirs from then on: saved at once, whether or not it answers, as they typed it,
    /// and connected to on any network, until `forget`. Never for a device the app only heard
    /// of or searched for: that is `found_nearby`. Whoever answers there first is the one meant.
    /// Why it was not added; None: it was.
    pub fn add_address(&self, host: String, port: u16) -> Option<String> {
        if self.loopback_only {
            let at = anyway_route_core::reach::literal(&format!("{}:{port}", host.trim()));
            if !at.is_some_and(|at| at.ip().is_loopback()) {
                return Some(HELD_REFUSED.to_string());
            }
        }
        self.control.add_address(&host, port);
        None
    }

    /// Whether the app offers Forget for device `device` (its id): any that stays listed though
    /// it is silent. One only found leaves the list by itself.
    pub fn can_forget(&self, device: String) -> bool {
        self.control.can_forget(&device)
    }

    /// Always None: pairing takes no other device's place. One saved at the same address stays
    /// listed beside the new one. (Kept for the app's Connect question.)
    pub fn pair_replaces(&self, _shown: ShownDevice) -> Option<ShownDevice> {
        None
    }

    /// What is to be said on a device's own row (`device`: its id), one a line: that it is not
    /// saved and why, or that another says it is the same device. None when there is nothing.
    pub fn device_note(&self, device: String) -> Option<String> {
        let old = self.old_lines().remove(&device).map(|(_, line)| line);
        let lines: Vec<String> = old
            .into_iter()
            .chain(self.control.note_of(&device))
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// Device `device` (its row's id) as it is now, to ask the person about before an act: its
    /// name and address are what the question shows. None when there is no such row.
    pub fn shown_device(&self, device: String) -> Option<ShownDevice> {
        self.control.shown_now(&device).map(ShownDevice::from)
    }

    /// Device `device` as it is saved, to ask the person about before `forget`. None when there
    /// is no such row.
    pub fn saved_device(&self, device: String) -> Option<ShownDevice> {
        self.control.saved_as(&device).map(ShownDevice::from)
    }

    /// Lets go of a device the person added or paired with, or of one kept from an earlier
    /// version: not saved, and not listed unless it is found on the network again. What a
    /// person mistyped stays listed, unreachable, until this. A paired device is forgotten
    /// whole: this version keeps no keys, and one that does forgets them here too. NotFound
    /// when there is no such device; refused, with the reason, for one only found, or when
    /// another is saved there than the one they read about (`saved_device`).
    pub fn forget(&self, shown: ShownDevice) -> Result<(), CoreError> {
        self.control.forget(&shown.into())
    }

    /// The person's own devices that do not answer now, to go through a list grown over the
    /// years, in three lists that the app keeps apart. Only those in `silent` may be picked
    /// together (`forget_silent`); the others are forgotten one by one, with `forget`.
    pub fn silent_devices(&self) -> SilentDevices {
        let s = self.control.silent();
        let list = |of: Vec<(control::Shown, Option<u64>)>| {
            let of = of.into_iter();
            of.map(|(shown, last_answered)| SilentDevice {
                shown: shown.into(),
                last_answered,
            })
            .collect()
        };
        SilentDevices {
            silent: list(s.silent),
            not_noted: list(s.not_noted),
            cannot_tell: list(s.cannot_tell),
            noted_since: s.noted_since,
        }
    }

    /// Lets go of the devices the person picked from `silent_devices().silent`, given back as
    /// they were read, as `forget` does of one. The app asks first, with their number and
    /// names. Each is judged again: one that has answered since it was read, is another by now,
    /// or of which it cannot be told from here any more, is kept: a line for each of those is
    /// given back, to be shown.
    pub fn forget_silent(&self, picked: Vec<SilentDevice>) -> Vec<String> {
        let picked: Vec<(control::Shown, Option<u64>)> = picked
            .into_iter()
            .map(|d| (d.shown.into(), d.last_answered))
            .collect();
        self.control.forget_silent(&picked)
    }

    /// The app's own browser (Bonjour) heard an AES70 device called `name` at `host`:`port`, an
    /// address written out. Nobody chose it, so it is held to the rule for what an engine
    /// lists: mirrored only on one of the phone's own subnets, at most 64 with those the
    /// engines list (four at one address), never saved, and never the person's own. It is
    /// dropped a minute after it was last heard, listed by an engine or answered: the app calls this again for
    /// what it still hears, at least every 30 s. The app resolves the service to its address
    /// by DNS-SD, not by connecting to it: a connection of its own would go round the rule.
    pub fn found_nearby(&self, host: String, port: u16, name: String) {
        if self.loopback_only {
            return;
        }
        self.control.found_nearby(&host, port, name);
    }

    /// Every stream: what the engines know, then what only SAP announces. Until an engine
    /// is read or SAP heard, the streams listed last run, each stale.
    pub fn streams(&self) -> Vec<StreamRow> {
        let devices = self.control.snapshot();
        let heard = self.heard();
        let seen = !heard.is_empty()
            || devices
                .iter()
                .any(|d| d.reachable && d.engine == Some(true));
        if !seen {
            return self.stream_cache.stale();
        }
        let rows = self.fading.pass(
            view::streams::rows(&devices, &heard),
            std::time::Instant::now(),
        );
        self.stream_cache.keep(&rows);
        rows
    }

    /// Plays `patch` in Listen L and R: two independent mono receives, each any send channel
    /// of any stream (one stream on both ears is one receive). What plays and is still patched
    /// plays on untouched; a stream moved within is re-mapped, nothing asked; a stream no
    /// longer patched is ended.
    ///
    /// A stream an Anyway engine sends is asked of that engine as a send to the phone (see
    /// [`phone_send`]), which a Wi-Fi that keeps multicast off the air does not stop; any
    /// other stream is heard by multicast.
    ///
    /// A stream with no description (and not held) and a channel the stream has not are
    /// refused naming the ear ("Listen R: ..."): either way nothing changes. An ear whose receive
    /// fails to start, or whose stream could not be re-mapped, is cleared and silent (that
    /// stream ended), the other plays on, and the first failure is refused by ear.
    pub fn set_listen(&self, patch: ListenPatch) -> Result<(), CoreError> {
        let turn = self.listen_turn();
        self.set_listen_locked(&turn, patch)
    }

    /// What plays now: the patch last set, less any ear whose stream is no longer received
    /// (its send to the phone gone and not to be had again, say).
    pub fn listen_patch(&self) -> ListenPatch {
        let held = self.listener.streams();
        let patch = self
            .listen_patch
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let keep = |s: Option<ListenSource>| s.filter(|s| held.contains(&s.stream));
        ListenPatch {
            left: keep(patch.left),
            right: keep(patch.right),
        }
    }

    /// While listening: each ear's counts (in cielo's names) and how the ears are timed; None
    /// when nothing is patched.
    pub fn listen_report(&self) -> Option<ListenReport> {
        let patch = self.listen_patch();
        if patch.is_empty() {
            return None;
        }
        let rows = view::streams::rows(&self.control.snapshot(), &self.heard());
        for id in self.listener.streams() {
            self.listener
                .set_sent(&id, view::streams::is_sent(&rows, &id));
        }
        let report = self.listener.report();
        let ear = |ear: Ear| {
            let source = patch.get(ear)?.clone();
            let stats = report
                .iter()
                .find(|(s, _)| *s == source.stream)
                .map(|(_, s)| s.clone())?;
            Some(ListenEarReport { ear, source, stats })
        };
        Some(ListenReport {
            left: ear(Ear::Left),
            right: ear(Ear::Right),
            timing: self.listener.timing(),
        })
    }

    /// The two Listen columns, L then R, with what each plays.
    pub fn listen_columns(&self) -> Vec<ListenColumn> {
        let rows = view::streams::rows(&self.control.snapshot(), &self.heard());
        view::listen_columns(&self.listen_patch(), &rows)
    }

    /// Cuts short a [`MobileCore::set_listen`] under way on another thread (an ear it was
    /// starting is refused, with the send it was being given deleted). Returns at once, with
    /// no call to an engine: the app calls it from the main thread when a newer pick replaces
    /// one still starting.
    pub fn interrupt(&self) {
        self.phone_send.cancel();
    }

    /// Stops listening (both ears silent); nothing when idle. A `set_listen` under way is cut
    /// short first, as by `interrupt`. Silent first: the listener stops before the engines'
    /// sends to the phone are deleted, which goes on in the background
    /// ([`phone_send::Keeper::stop`]).
    pub fn stop(&self) {
        self.phone_send.cancel();
        let _turn = self
            .listen_turn
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *self
            .listen_patch
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = ListenPatch::default();
        self.phone_send.stop();
    }

    /// The files to share (absolute paths): the counts as CSV and the listen history.
    pub fn export_files(&self) -> Vec<String> {
        self.listener.export_files()
    }

    /// Who is told of changes; None: no one.
    pub fn set_observer(&self, observer: Option<Box<dyn CoreObserver>>) {
        self.coalescer.set(observer);
    }

    /// Looks for engines with no Bonjour: `anyway.local`, then every other address of the
    /// phone's /24 on the AES70 port (see [`search`]). What answers as an engine is mirrored
    /// as `found_nearby` does it: on the phone's own subnets, **not saved**, and not the
    /// person's until they add it (`add_address`) or pair with it. After a restart the same
    /// engines are there once they are found anew on that network, by Bonjour, in an engine's
    /// list or by another search: the app calls this at start, on coming to the front and on a
    /// network change, while no engine answers.
    /// Nothing when a search is under way; the observer is told when it ends.
    pub fn search(&self) {
        use std::sync::atomic::Ordering;
        let Some(rt) = &self.runtime else {
            return;
        };
        if self.loopback_only {
            return;
        }
        if self.searching.swap(true, Ordering::SeqCst) {
            return;
        }
        let (control, searching, changed) = (
            self.control.clone(),
            self.searching.clone(),
            self.changed.clone(),
        );
        let phone = (self.here)();
        let hosts = system_interfaces()
            .into_iter()
            .find(|(_, a, _)| *a == phone)
            .map(|(_, a, mask)| search::targets(a, mask))
            .unwrap_or_default();
        (self.changed)();
        rt.spawn(async move {
            let port = control::DEFAULT_PORT;
            let named = search::well_known(port).await;
            search::find(control.clone(), named, port).await;
            search::find(control, hosts, port).await;
            searching.store(false, Ordering::SeqCst);
            changed();
        });
    }

    /// The engine a pairing code (see [`pairing`]) leads to, for the person to read about before
    /// they pair: the first of the code's addresses, in order, that answers as an Anyway engine,
    /// asked its name. Refused for a code that is not an engine's or when no address answers.
    /// Nothing is saved. Blocks while it asks: call it off the main thread.
    ///
    /// **It connects, so only at the person's word.** A code they scanned in the app is theirs. An
    /// `anyway://` link is not: any web page can open one, and would have the phone connect to
    /// addresses of its choice. For a link, show what the code itself says first
    /// (`engine_code`, which connects to nothing), and call this once they have agreed.
    pub fn ask_engine(&self, code: String) -> Result<ShownDevice, CoreError> {
        if self.loopback_only {
            return Err(CoreError::refused(HELD_REFUSED));
        }
        let c = pairing::parse_with(&code, &reach_now(self.pair_loopback))?;
        let rt = self.runtime.as_ref().ok_or(CoreError::Unreachable)?;
        let first = rt.block_on(async {
            for a in &c.addresses {
                if let Some(shown) = control::who_is_at(a, PAIR_WAIT).await {
                    return Some(shown);
                }
            }
            None
        });
        // The connection up now to it, if it is mirrored already: a yes to the question counts
        // for that one only if it is still the one when the person says Connect.
        let first = first.map(|shown| control::Shown {
            conn: self.control.conn_of(&shown.id).unwrap_or(0),
            ..shown
        });
        first
            .map(ShownDevice::from)
            .ok_or_else(|| CoreError::refused(words::code_silent(&c.name)))
    }

    /// Pairs with the engine the person read about (`ask_engine`): it is asked once more who it
    /// is, and is theirs from then on, saved with which device it is before this returns. Its
    /// id; Unreachable when it does not answer any more, refused when another does. Blocks while
    /// it asks: call it off the main thread.
    ///
    /// `_replaces` says nothing any more: see `pair_replaces`.
    pub fn pair(
        &self,
        shown: ShownDevice,
        _replaces: Option<ShownDevice>,
    ) -> Result<String, CoreError> {
        if self.loopback_only {
            return Err(CoreError::refused(HELD_REFUSED));
        }
        let shown = control::Shown::from(shown);
        let at = shown.at.parse::<std::net::SocketAddr>().ok();
        let may = at.is_some_and(|at| reach_now(self.pair_loopback).takes(at.ip()));
        if !may || shown.id != shown.at {
            return Err(CoreError::refused(words::PAIR_ELSEWHERE));
        }
        let rt = self.runtime.as_ref().ok_or(CoreError::Unreachable)?;
        let now = rt.block_on(control::who_is_at(&shown.at, PAIR_WAIT));
        self.control.pair_shown(&shown, now)
    }

    /// A search is under way.
    pub fn is_searching(&self) -> bool {
        self.searching.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The app went to the background (true), or is on show again (false). In the background no
    /// device is asked anything only to see whether it answers, and Direct ends; on the return
    /// each is asked, at once.
    /// Returns at once.
    pub fn set_background(&self, background: bool) {
        if background {
            self.lock.away();
        }
        self.levels.front(!background);
        self.control.set_background(background);
    }

    /// The clock page is on the screen, or not any more ([`control::Control::show_clocks`]).
    pub fn show_clocks(&self, show: bool) {
        self.control.show_clocks(show);
    }

    /// The levels at the matrix's rows and columns ([`crate::levels`]): which are on the
    /// screen, and who is told of their marks.
    pub fn levels(&self) -> &crate::levels::Levels {
        &self.levels
    }

    /// Of the devices that are connected and do not answer, by id: the line that says so, and
    /// of when what is shown is.
    fn old_lines(&self) -> std::collections::BTreeMap<String, (control::Old, String)> {
        let clock: words::LocalClock = Arc::new(crate::local_time::system);
        let now = crate::awake::wall_ms() / 1000;
        let steady = crate::awake::steady_ms();
        let line = |o: control::Old| words::old(&clock, o.at(steady, now), o.now_and_then, now);
        let old = self.control.old().into_iter();
        old.map(|(id, o)| (id, (o, line(o)))).collect()
    }

    /// The app's audio session is up (true) or down (an interruption).
    pub fn set_audio_active(&self, active: bool) {
        self.listener.set_audio_active(active);
    }

    /// The phone's network may have changed (the app came back to the foreground, where the
    /// system may have taken its sockets while it was suspended; a Wi-Fi joined or left): SAP
    /// is joined again on the interface the phone has now (what it heard is kept: see
    /// [`streams::Sap::rejoin`]), and the observer told. Nothing when
    /// SAP is not heard at all. Waits for the browse before to end (a poll, at most): call it
    /// off the main thread.
    pub fn network_changed(&self) {
        let sap = || self.sap.lock().unwrap_or_else(PoisonError::into_inner);
        // The browse before is told to end under the lock, and waited for outside it: what it
        // heard stays listed meanwhile, and reads (`heard`, from the main thread) never wait
        // on its socket.
        let Some((thread, kept)) = sap().as_mut().map(streams::Sap::end) else {
            return;
        };
        // It ends (and lets go of its socket) before the new one joins.
        if let Some(t) = thread {
            let _ = t.join();
        }
        let joined = streams::Sap::rejoin(kept, (self.here)(), self.changed.clone());
        *sap() = Some(joined);
        self.sap_joins
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        (self.changed)();
    }
}

impl MobileCore {
    /// [`MobileCore::act`], toggling (`on` None) or to the state wanted.
    fn act_with(
        &self,
        mode: String,
        target_json: String,
        on: Option<bool>,
    ) -> Result<String, CoreError> {
        let mode = route_view::mode_of(&mode).map_err(CoreError::refused)?;
        let target = route_view::target_of(&target_json).map_err(CoreError::refused)?;
        self.lock.stands(mode)?;
        let listen = self.listen_options();
        let v = RouteView::of_old(
            self.control.snapshot_and_twins(),
            listen.clone(),
            Default::default(),
            Default::default(),
        );
        let done = || match &target {
            lock::Target::Cell { row, col } => {
                lock::crossing(&v.matrix, &v.devices, mode, row, col)
                    .map(|c| format!("{} · done", c.short))
                    .unwrap_or_default()
            }
            _ => String::new(),
        };
        // The devices at both ends of a crossing that is to be changed.
        let ends = match &target {
            lock::Target::Cell { row, col } if mode != lock::Mode::Locked => {
                lock::between(&v.matrix, &v.devices, row, col)
            }
            _ => Vec::new(),
        };
        let tap = lock::tap(&v.matrix, &v.devices, mode, &target);
        // It takes no route from here, whoever presses: said now, not after TAKE.
        // Not of one that an ear listens to: that changes nothing there.
        let is = lock::tap(&v.matrix, &v.devices, lock::Mode::Direct, &target);
        let ear = matches!(is, lock::Tap::Listen { .. });
        let to = ends.first().filter(|_| !ear);
        let to = to.and_then(|id| v.devices.iter().find(|d| d.id == *id));
        let held = to.and_then(view::device_page::held_back);
        if let (Some(why), lock::Tap::Plan { .. }) = (&held, &tap) {
            return Err(CoreError::refused(why));
        }
        let (said, open) = match tap {
            lock::Tap::Plan { device, .. } => {
                self.lock.pressed();
                let starts = std::cell::RefCell::new(String::new());
                // Planned from what the engine holds by its turn, for this crossing alone: a
                // toggle is away from what the phone showed, not from what somebody has set since.
                self.control.write(&device, |seen, now| {
                    let on = on.unwrap_or_else(|| {
                        let m = route_view::drawn(seen, Some(listen.clone()));
                        !matches!(&target, lock::Target::Cell { row, col } if m.route(row, col).is_some())
                    });
                    let m = route_view::drawn(now, Some(listen.clone()));
                    match lock::tap_to(&m, now, mode, &target, on) {
                        lock::Tap::Plan { plan, also, .. } => {
                            let _ = starts.replace(also);
                            Ok(plan)
                        }
                        // The stream is gone, and its routes with it.
                        _ if !on => Ok(Ok(Vec::new())),
                        _ => Err(CoreError::refused(words::NO_SQUARE)),
                    }
                })?;
                let starts = starts.into_inner();
                let said = match starts.as_str() {
                    "" => done(),
                    also => format!("{}, also starts {}", done(), view::display_name(also)),
                };
                (said, None)
            }
            lock::Tap::Edit => match &target {
                lock::Target::Cell { row, col } => {
                    match self.lock.edit_unless(&v, row, col, held.is_some()) {
                        Ok(said) => (said, None),
                        Err(why) => {
                            let why = why.or(held).unwrap_or_default();
                            return Err(CoreError::refused(why));
                        }
                    }
                }
                _ => (String::new(), None),
            },
            lock::Tap::Listen { ear, source } => {
                // Read, changed and applied in one turn: a tap on the other ear still
                // starting is waited for, not written over.
                let turn = self.listen_turn();
                let now = self.listen_patch();
                let patch = match on {
                    Some(on) => now.want(ear, source, on),
                    None => now.toggle(ear, source),
                };
                self.set_listen_locked(&turn, patch)?;
                (done(), None)
            }
            lock::Tap::Open { open } => (String::new(), Some(open)),
            lock::Tap::Nothing { .. } => return Err(CoreError::refused(words::NO_SQUARE)),
        };
        // What was planned, changed or listened to is used from now on.
        self.control.use_all(ends.iter().map(String::as_str));
        Ok(json!({ "said": said, "open": open }).to_string())
    }
}

/// The screens (see [`route_view`]).
impl MobileCore {
    /// The view of the devices as they stand, with the phone's two ears as Listen columns.
    pub fn route_view(&self) -> Arc<RouteView> {
        let old = self.old_lines().into_iter();
        let old = old.map(|(id, (_, line))| (id, line)).collect();
        // Before the devices are read: what the lock learns of is in them.
        self.lock.heard(|id| self.control.good(id));
        let snapshot = self.control.snapshot_and_twins();
        let at = snapshot.0.iter().map(|d| d.id.clone());
        let at = at.map(|id| (id.clone(), self.control.place_of(&id)));
        let at = at.collect();
        RouteView::of_old(snapshot, self.listen_options(), old, at)
    }

    /// Does what a tap on `target_json` (a `Target`) means in `mode`, as the core says it now:
    /// patches an engine (Direct), plans for TAKE (Edit), toggles an ear, or hands back the view to
    /// open. Refused where the lock is not in `mode` any more, unless it is a look.
    /// `{"said": "… · done" | "", "open": Open | null}`. Waits for an engine: call it off the
    /// main thread.
    pub fn act(&self, mode: String, target_json: String) -> Result<String, CoreError> {
        self.act_with(mode, target_json, None)
    }

    /// As [`MobileCore::act`], with the state the person wants a crossing in (`on`), as they
    /// saw it when they tapped: an engine's crossing is planned to stand so, and an ear is set
    /// so, not toggled; nothing is done when it already stands so. A second tap made before
    /// the first is done, or a change from another controller, never turns it the other way.
    /// Any other target is as `act`.
    pub fn act_to(&self, mode: String, target_json: String, on: bool) -> Result<String, CoreError> {
        self.act_with(mode, target_json, Some(on))
    }

    /// The screen's lock ([`Lock`]): its button, its marks and what waits for TAKE.
    pub fn lock(&self) -> Arc<Lock> {
        self.lock.clone()
    }

    /// Carries out the take under way ([`Lock::press`] said that the press was one): every engine
    /// at once, each asked first whether it answers and planned in its turn, from what it and
    /// those that send to it say then. What became of each is in the lock's list. Waits for all of
    /// them: call it off the main thread.
    pub fn take(&self) {
        let number = random_u64().to_be_bytes();
        std::thread::scope(|s| {
            for id in self.lock.devices() {
                s.spawn(move || {
                    let entry = |now: &[view::Device]| {
                        self.lock.whole(now, &self.control.moves(), &id, number)
                    };
                    // (One that does not answer, or refuses, says so again below.)
                    if let Ok(Some(answer)) = self.control.take_whole(&id, entry) {
                        self.lock.answered_whole(&id, &answer);
                        return (self.changed)();
                    }
                    // (The moves after the devices: none of these is missed.)
                    let plan = |_: &[view::Device], now: &[view::Device]| {
                        Ok(self.lock.plan(now, &self.control.moves(), &id))
                    };
                    let made = self.control.write(&id, plan);
                    self.lock.answered(&id, &made);
                    (self.changed)();
                });
            }
        });
    }

    /// What the screen of saved sets draws, or a recall ([`crate::sets::Sets::say`]).
    pub fn sets(&self, what: &str, arg: &str) -> String {
        let view = self.route_view();
        self.sets.say(&self.control, &self.lock, &view, what, arg)
    }

    /// Reads what is new of the engines' sets, and unless the lock is locked has every engine keep
    /// all of them. While the screen shows them: as it opens and at each change. Waits for the
    /// engines: call it off the main thread.
    pub fn read_sets(&self) {
        let view = self.route_view();
        let sync = self.lock.mode() != "locked";
        if self.sets.read(&self.control, &self.lock, &view, sync) {
            (self.changed)();
        }
    }

    /// Changes the sets on every engine that keeps them ([`crate::sets::Sets::change`]). Waits for
    /// the engines: call it off the main thread.
    pub fn change_sets(&self, what: &str, arg: &str) -> String {
        if self.lock.mode() == "locked" {
            return json!({ "error": "Locked: unlock to edit" }).to_string();
        }
        let view = self.route_view();
        let sets = &self.sets;
        let said = sets.change(&self.control, &self.lock, &view, what, arg);
        (self.changed)();
        said
    }

    /// All sets, as a file ("anyway-sets-2026-12-31.sets").
    pub fn sets_file(&self) -> Vec<u8> {
        self.sets.file()
    }

    /// Opens a file of sets, to be looked at (`loading`) and loaded; false: it is none.
    pub fn open_sets(&self, bytes: &[u8]) -> bool {
        self.sets.open(bytes)
    }

    /// Puts back what the last take changed ([`Lock::can_undo`]), on every engine at once: only
    /// where nobody has changed it since. What became of it, in words. Waits for all of them: call
    /// it off the main thread.
    pub fn undo(&self) -> String {
        let number = random_u64().to_be_bytes();
        let one = |(id, set): (String, [u8; 16])| {
            let entry = TakeEntry {
                format: FORMAT,
                number,
                set,
                ..TakeEntry::default()
            };
            let made = self.control.take_whole(&id, |_| Some(entry.clone()));
            let name = || {
                let all = self.control.snapshot();
                let d = all.into_iter().find(|d| d.id == id);
                d.map_or(id.clone(), |d| d.name)
            };
            let made = made.map_err(|e| match e {
                CoreError::Refused { reason } => [&name(), ": ", &reason].concat(),
                _ => [&name(), ": not reachable"].concat(),
            });
            (self.changed)();
            made
        };
        let made = std::thread::scope(|s| {
            let all = self.lock.undoing().into_iter();
            let all: Vec<_> = all.map(|u| s.spawn(|| one(u))).collect();
            let done = all.into_iter().filter_map(|t| t.join().ok());
            done.collect::<Vec<_>>()
        });
        view::take::undone_words(&made)
    }

    /// The phone's link: "Live" while any device is reachable and answers, "No answer" while
    /// those reachable do not, "Searching" while a search is
    /// under way with none, else "No devices".
    pub fn link_word(&self) -> String {
        let rows = self.devices();
        let connected = rows.iter().any(|r| r.reachable);
        if connected && !rows.iter().any(|r| r.answers) {
            return words::NO_ANSWER.to_string();
        }
        route_view::link_word(connected, self.is_searching()).to_string()
    }

    /// How the two ears are timed, in a sentence; "" with fewer than two.
    pub fn listen_note(&self) -> String {
        let Some(report) = self.listen_report() else {
            return String::new();
        };
        let devices = self.control.snapshot();
        let rows = view::streams::rows(&devices, &self.heard());
        let stream = |id: &str| {
            rows.iter()
                .find(|r| r.id == id)
                .map(|r| r.display_name.clone())
                .or_else(|| view::stream_name(id).map(|n| view::display_name(&n)))
                .unwrap_or_default()
        };
        let label = |s: &ListenSource| route_view::heard_label(&devices, &stream(&s.stream), s);
        route_view::listen_note(&report, label, stream)
    }
}

impl Drop for MobileCore {
    fn drop(&mut self) {
        // The next start reads what was listed last.
        self.stream_cache.settle();
        // And what waits for TAKE.
        self.lock.settle();
        self.phone_send.stop();
        self.control.shutdown();
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_background();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    struct Counting(Arc<AtomicUsize>);

    impl CoreObserver for Counting {
        fn core_changed(&self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn the_observer_is_told_at_most_ten_times_a_second() {
        let c = Coalescer::start();
        let told = Arc::new(AtomicUsize::new(0));
        c.set(Some(Box::new(Counting(told.clone()))));
        let poke = c.poker();
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(1) {
            poke();
            std::thread::sleep(Duration::from_micros(200));
        }
        std::thread::sleep(OBSERVER_GAP * 2);
        let n = told.load(Ordering::Relaxed);
        // One for the set, then one per gap at most, the last change included.
        assert!((5..=12).contains(&n), "told {n} times");
        // None: no one is told.
        c.set(None);
        std::thread::sleep(OBSERVER_GAP * 2);
        let n = told.load(Ordering::Relaxed);
        poke();
        std::thread::sleep(OBSERVER_GAP * 2);
        assert_eq!(told.load(Ordering::Relaxed), n);
    }

    #[test]
    fn a_change_after_quiet_is_told_at_once() {
        let c = Coalescer::start();
        let told = Arc::new(AtomicUsize::new(0));
        c.set(Some(Box::new(Counting(told.clone()))));
        std::thread::sleep(OBSERVER_GAP * 2);
        let n = told.load(Ordering::Relaxed);
        let began = Instant::now();
        (c.poker())();
        while told.load(Ordering::Relaxed) == n {
            assert!(began.elapsed() < Duration::from_secs(1));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(began.elapsed() < Duration::from_millis(50));
    }

    /// The app says whether it can receive multicast (its multicast entitlement): the
    /// listener, which words what is not heard, is told.
    #[test]
    fn the_apps_multicast_access_reaches_the_listener() {
        for multicast in [true, false] {
            let dir = std::env::temp_dir().join(format!(
                "anyway-route-mobile-multicast-{}-{multicast}",
                std::process::id()
            ));
            let core = MobileCore::with_options(
                CoreConfig {
                    state_dir: dir.to_string_lossy().into_owned(),
                    interface: None,
                    multicast,
                    sap: true,
                    loopback_only: false,
                },
                Options {
                    interface: Some(Ipv4Addr::LOCALHOST),
                    audio: Arc::new(|| Err("no output in this test".into())),
                    sap: false,
                    pair_loopback: false,
                },
            );
            assert_eq!(core.listener.can_multicast(), multicast);
            drop(core);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// With `sap` off (the app's debug builds held to loopback), SAP is never heard: no browse
    /// starts, and a network change joins none.
    #[test]
    fn a_core_with_sap_off_hears_no_sap() {
        let dir =
            std::env::temp_dir().join(format!("anyway-route-mobile-no-sap-{}", std::process::id()));
        let core = MobileCore::new(CoreConfig {
            state_dir: dir.to_string_lossy().into_owned(),
            interface: Some("127.0.0.1".into()),
            multicast: true,
            sap: false,
            loopback_only: false,
        });
        assert!(core.sap.lock().unwrap().is_none());
        core.network_changed();
        assert_eq!(core.sap_joins(), 0);
        assert!(core.heard().is_empty());
        drop(core);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Holds the core, and lets it go inside the callback: the last hold released on the
    /// observer's own thread, as Swift may.
    struct LastHold(Mutex<Option<Arc<MobileCore>>>, Arc<AtomicUsize>);

    impl CoreObserver for LastHold {
        fn core_changed(&self) {
            let core = self.0.lock().unwrap().take();
            if core.is_some() {
                drop(core);
                self.1.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    #[test]
    fn the_core_let_go_inside_the_callback_stops_without_waiting_for_itself() {
        let dir =
            std::env::temp_dir().join(format!("anyway-route-mobile-last-{}", std::process::id()));
        let core = MobileCore::with_options(
            CoreConfig {
                state_dir: dir.to_string_lossy().into_owned(),
                interface: None,
                multicast: true,
                sap: true,
                loopback_only: false,
            },
            Options {
                interface: Some(Ipv4Addr::LOCALHOST),
                audio: Arc::new(|| Err("no output in this test".into())),
                sap: false,
                pair_loopback: false,
            },
        );
        let done = Arc::new(AtomicUsize::new(0));
        core.set_observer(Some(Box::new(LastHold(
            Mutex::new(Some(core.clone())),
            done.clone(),
        ))));
        drop(core);
        let began = Instant::now();
        while done.load(Ordering::Relaxed) == 0 {
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "the core was not let go inside the callback"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod interface_tests {
    use super::*;

    fn list() -> Vec<(String, Ipv4Addr)> {
        vec![
            ("en0".into(), Ipv4Addr::new(192, 0, 2, 5)),
            ("en7".into(), Ipv4Addr::new(198, 51, 100, 7)),
        ]
    }

    #[test]
    fn an_interface_is_given_by_the_address_or_the_name_of_one_there() {
        assert_eq!(chosen_interface_in(None, &list()), Ok(None));
        // An empty one is none given.
        assert_eq!(chosen_interface_in(Some(""), &list()), Ok(None));
        assert_eq!(chosen_interface_in(Some("  "), &list()), Ok(None));
        assert_eq!(
            chosen_interface_in(Some("192.0.2.5"), &list()),
            Ok(Some(Ipv4Addr::new(192, 0, 2, 5)))
        );
        assert_eq!(
            chosen_interface_in(Some(" en7 "), &list()),
            Ok(Some(Ipv4Addr::new(198, 51, 100, 7)))
        );
        // Loopback, for tests, though it is never listed.
        assert_eq!(
            chosen_interface_in(Some("127.0.0.1"), &list()),
            Ok(Some(Ipv4Addr::LOCALHOST))
        );
    }

    #[test]
    fn an_interface_not_there_falls_back_and_says_why() {
        let why = chosen_interface_in(Some("192.0.2.99"), &list()).unwrap_err();
        assert!(
            why.contains("192.0.2.99") && why.contains("no interface"),
            "{why}"
        );
        let why = chosen_interface_in(Some("wlan9"), &list()).unwrap_err();
        assert!(why.contains("wlan9"), "{why}");
        let why = chosen_interface_in(Some("2001:db8::1"), &list()).unwrap_err();
        assert!(why.contains("IPv6"), "{why}");
    }
}
