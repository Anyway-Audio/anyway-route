// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The AES70 side: one live mirror per device over OCP.1 on TCP (anyway-control-client over
//! anyway-control-net), read as the routing page reads it, and the picks carried out as the
//! routing model plans them.
//!
//! Each device has a task of its own: it connects (3 s at most), reads the members the page
//! reads, subscribes to their objects' property changes and reads an object again when it
//! says it changed, with a keep-alive every 10 s; when the connection is lost the device is
//! unreachable and the task connects again after a wait that doubles from 1 s to 30 s. Every
//! engine's DevicesFound adds the AES70 devices it lists (Dante devices are listed from it as
//! they are, without a connection).
//!
//! A write waits for the device's writes before it (one plan at a time per device, as the page
//! queues them), plans from the mirror, makes the calls, and reads the engine's endpoints again
//! before it ends, so the next plan starts from what the engine now holds. All of it within
//! [`WRITE_WAIT`]; past it the device is unreachable. Every read of a device's endpoints (the
//! task's, a write's read back, a dropped write's) takes a ticket when it is asked for, and its
//! endpoints are kept only if no read asked for later has been kept already and no write began
//! after it was asked for: a slow read never puts older endpoints over newer ones.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyway_control_client::generated::calls::oca_device_manager;
use anyway_control_client::generated::events::oca_root::PROPERTY_CHANGED;
use anyway_control_client::generated::OcaMediaTransportApplicationProxy;
use anyway_control_client::model::{
    OcaMediaStreamEndpointCommand, OcaMediaStreamEndpointState, OcaMultiMap,
};
use anyway_control_client::ocp1::{Decode, Encode, Params};
use anyway_control_client::{generic, Call, Caller, Error, Limits};
use anyway_control_face::numbers::{device as dv, engine as en, objects, roles};
use anyway_control_face::wire::{
    AlertEntry, DeviceClockEntry, DeviceInfoEntry, DeviceStateEntry, FoundDeviceEntry, HealthEntry,
    SendStateEntry, StateEntry, StreamSeenEntry,
};
use anyway_control_net::controller::{connect_tcp, Client};
use tokio::runtime::Handle;
use tokio::sync::mpsc;

use crate::api::CoreError;
use anyway_route::core::reach::Reach;
use anyway_route::core::view::{self as model, Device};

/// The keep-alive interval: a device silent for three of them is lost.
pub const KEEP_ALIVE_MS: u32 = 10_000;

/// How long a write may take, all of it: past it the device is unreachable.
pub const WRITE_WAIT: Duration = Duration::from_secs(3);

/// How long one attempt to connect may take.
pub const CONNECT_WAIT: Duration = Duration::from_secs(3);

/// The wait after the first failed attempt or loss; it doubles up to [`RETRY_MOST`].
pub const RETRY_FIRST: Duration = Duration::from_secs(1);
pub const RETRY_MOST: Duration = Duration::from_secs(30);

/// How often an object whose changes are not heard is read again.
pub const POLL: Duration = Duration::from_secs(5);

/// The most items a page of StreamsSeen or DevicesFound asks for, and the most pages read.
const PAGE_ITEMS: u16 = 64;
const PAGES_MOST: u32 = 32;

/// The default AES70 port.
pub const DEFAULT_PORT: u16 = 65000;

/// The most devices mirrored because an engine found them (as many as are remembered,
/// `known::MOST`): each is a connection the phone keeps, or keeps trying. One past it is not
/// mirrored until one of them is dropped; the devices the person added do not count.
pub const FOUND_MOST: usize = crate::known::MOST;

/// The most of them at one address, on whatever ports, of what the engines list and the phone
/// hears together: one host cannot take every place, nor aim that many connections at another.
/// One past it waits for a place ([`FOUND_TRY`]) and is counted meanwhile
/// ([`Control::found_note`]).
pub const FOUND_AT_ONE: usize = 4;

/// How long a found device that has never answered keeps its place when another waits for it
/// (time for two attempts to connect at least). One that has answered keeps it for
/// [`FOUND_KEEP`] from when it last did.
pub const FOUND_TRY: Duration = Duration::from_secs(10);

/// How often the phone's network is looked at, for the found devices a change of it refuses.
pub const NETWORK_LOOK: Duration = Duration::from_secs(2);

/// How long a device mirrored because an engine found it is kept once no engine lists it,
/// from when it last answered. One that answers stays for as long as it does.
pub const FOUND_KEEP: Duration = Duration::from_secs(60);

/// The most addresses kept of what the phone's own browser heard ([`Control::found_nearby`]),
/// mirrored or not: past it the one unheard for longest is forgotten.
pub const HEARD_MOST: usize = 4 * FOUND_MOST;

/// The most of those kept at one address.
pub const HEARD_AT_ONE: usize = 4 * FOUND_AT_ONE;

/// How often the engines' lists of devices found are looked at when none of them changed.
pub const FOUND_LOOK: Duration = Duration::from_secs(10);

/// What the phone may connect to now (its subnets change with its network).
pub type ReachNow = Arc<dyn Fn() -> Reach + Send + Sync>;

/// The found devices to start mirroring (id and name), and the ids to drop.
type Judged = (Vec<(String, String)>, Vec<String>);

/// A found device's place among the mirrored ones.
struct Place {
    /// Mirrored since.
    since: Instant,
    /// Last listed by an engine, or heard.
    heard: Instant,
    /// Last seen to answer.
    answered: Option<Instant>,
}

impl Place {
    fn new(since: Instant, heard: Instant) -> Place {
        Place {
            since,
            heard,
            answered: None,
        }
    }

    /// Whether it gives its place to one that waits, at `now`.
    fn yields(&self, now: Instant) -> bool {
        let past = |at, most| now.saturating_duration_since(at) >= most;
        self.answered
            .map_or(past(self.since, FOUND_TRY), |at| past(at, FOUND_KEEP))
    }
}

/// The devices mirrored because an engine listed them (DevicesFound) or the phone's own
/// browser heard them (Bonjour), by id, with when each was last listed or heard. That is
/// whatever announced itself on a network, and nobody chose it, so it
/// is held to a rule narrower than the pairing code's (`anyway_route::core::reach`,
/// `Reach::takes_found`): only an address written out (a name would be resolved through DNS,
/// which may answer anything), only one on a subnet the phone itself is on, at most
/// [`FOUND_MOST`] and at most [`FOUND_AT_ONE`] at one address (one that does not answer gives
/// its place to one that waits: a place is not whose is named first), and dropped again when no engine lists it. The rule is asked again at every
/// look and before every connection ([`Control::may_connect`]), since the phone's network
/// changes: what it refuses now is dropped, connected or not. None of these is saved.
///
/// Whose a device is, is said by [`Found::own`] alone: what is not in it is held to the rule,
/// whether it is found, was dropped a moment ago, or was never heard of.
#[derive(Default)]
struct Found {
    places: BTreeMap<String, Place>,
    /// What the phone's own browser heard in the last [`FOUND_KEEP`], by id: the name and when.
    /// Judged as an engine's list is, at each look.
    nearby: BTreeMap<String, (String, Instant)>,
    /// The person's own, by id: what they added ([`Control::add_address`]) and what a saved
    /// list says is theirs, nothing else. A device of a saved list that did not say
    /// ([`crate::known`]) is in neither this nor `places`: mirrored and never dropped, so
    /// that none of the person's is lost, but connected to only where a found device may be,
    /// until the person adds it again.
    own: BTreeSet<String>,
    /// The devices named now whose place went to another, and when: of those that wait, the one
    /// never tried is first, then the one that waits longest.
    gave_way: BTreeMap<String, Instant>,
    /// How many devices named at the last look the rule takes and are not mirrored for want
    /// of room among [`FOUND_MOST`]: said, not dropped in silence ([`Control::found_note`]).
    passed_over: usize,
    /// As `passed_over`, for want of room at their address ([`FOUND_AT_ONE`]).
    crowded: usize,
    /// The phone's network as the last look that asked had it: another now, and it is time
    /// for a look ([`watch_network`]).
    judged_by: Option<Reach>,
    /// When the engines' lists were last looked at ([`Found::due`]).
    looked_at: Option<Instant>,
}

impl Found {
    /// The phone's own browser heard a device at `at`.
    fn hear(&mut self, at: SocketAddr, name: String, now: Instant) {
        self.nearby.insert(at.to_string(), (name, now));
        let here = |id: &&String| ip_of(id) == Some(at.ip().to_canonical());
        let over = if self.nearby.keys().filter(here).count() > HEARD_AT_ONE {
            self.unheard_longest(here)
        } else if self.nearby.len() > HEARD_MOST {
            self.unheard_longest(|_| true)
        } else {
            None
        };
        if let Some(id) = over {
            self.nearby.remove(&id);
        }
    }

    /// Of what the browser heard and `among` takes, the one unheard for longest.
    fn unheard_longest(&self, among: impl Fn(&&String) -> bool) -> Option<String> {
        let heard = self.nearby.iter().filter(|(id, _)| among(id));
        heard
            .min_by_key(|(_, (_, at))| *at)
            .map(|(id, _)| id.clone())
    }

    /// Given what the engines list now and the mirrors there are: the devices to start
    /// mirroring (id and name), and the ids to drop: those the rule refuses now, and those no
    /// engine lists any more. While the phone is on no network at all, none is refused (it
    /// would be mirrored again the moment the network is back; nothing is connected to
    /// meanwhile). `reach` is asked only when there is an address to judge.
    fn judge(
        &mut self,
        listed: &[(String, String)],
        mirrors: &[Device],
        reach: &dyn Fn() -> Reach,
        now: Instant,
    ) -> Judged {
        let mut rule: Option<Reach> = None;
        self.looked_at = Some(now);
        let mut drop = Vec::new();
        if !self.places.is_empty() {
            let rule = rule.get_or_insert_with(reach);
            if rule.loopback || !rule.own.is_empty() {
                let refused = |id: &String| !takes_found(rule, id);
                drop.extend(self.places.keys().filter(|id| refused(id)).cloned());
            }
            for id in &drop {
                self.places.remove(id);
            }
        }
        self.nearby
            .retain(|_, (_, heard)| now.saturating_duration_since(*heard) <= FOUND_KEEP);
        // Each device named, once, and those of them that wait for a place: id, name, heard.
        let mut named = BTreeSet::new();
        let mut waiting: Vec<(String, String, Instant)> = Vec::new();
        let listed = listed.iter().map(|(address, name)| (address, name, now));
        let nearby = self.nearby.iter().map(|(id, (name, at))| (id, name, *at));
        for (address, name, heard) in listed.chain(nearby) {
            let Some(at) = anyway_route::core::reach::literal(address) else {
                continue;
            };
            let id = at.to_string();
            if let Some(place) = self.places.get_mut(&id) {
                place.heard = heard.max(place.heard);
                named.insert(id);
                continue;
            }
            // Mirrored already for another reason (the person's own, one remembered): theirs.
            if mirrors.iter().any(|d| d.id == id) {
                continue;
            }
            let taken = rule.get_or_insert_with(reach).takes_found(at);
            if taken && named.insert(id.clone()) {
                waiting.push((id, name.clone(), heard));
            }
        }
        for d in mirrors.iter().filter(|d| d.reachable) {
            if let Some(place) = self.places.get_mut(&d.id) {
                place.answered = Some(now);
            }
        }
        // A minute from when it was last named or last answered.
        let gone = |p: &Place| {
            let last = p.answered.map_or(p.heard, |at| at.max(p.heard));
            now.saturating_duration_since(last) > FOUND_KEEP
        };
        let unlisted = self.places.iter().filter(|(_, p)| gone(p));
        let unlisted: Vec<String> = unlisted.map(|(id, _)| id.clone()).collect();
        for id in &unlisted {
            self.places.remove(id);
        }
        drop.extend(unlisted);
        let add = self.give_places(waiting, &named, &mut drop, now);
        self.judged_by = rule.or(self.judged_by.take());
        (add, drop)
    }

    /// Gives the devices that wait a place where there is room, or that of one that yields it
    /// (which is then in `drop`), and counts those left without. Those given one.
    fn give_places(
        &mut self,
        mut waiting: Vec<(String, String, Instant)>,
        named: &BTreeSet<String>,
        drop: &mut Vec<String>,
        now: Instant,
    ) -> Vec<(String, String)> {
        (self.passed_over, self.crowded) = (0, 0);
        self.gave_way.retain(|id, _| named.contains(id));
        waiting.sort_by_key(|(id, ..)| self.gave_way.get(id).copied());
        let mut add = Vec::new();
        for (id, name, heard) in waiting {
            let ip = ip_of(&id);
            let here = self.places.keys().filter(|p| ip_of(p) == ip).count() >= FOUND_AT_ONE;
            if here || self.places.len() >= FOUND_MOST {
                let out = self.yielding(ip.filter(|_| here), now);
                // One is left without: the one that gave way if it is still named, else the
                // one that waits.
                if out.as_ref().is_none_or(|out| named.contains(out)) {
                    *(if here {
                        &mut self.crowded
                    } else {
                        &mut self.passed_over
                    }) += 1;
                }
                let Some(out) = out else { continue };
                self.places.remove(&out);
                self.gave_way.insert(out.clone(), now);
                drop.push(out);
            }
            self.gave_way.remove(&id);
            self.places.insert(id.clone(), Place::new(now, heard));
            add.push((id, name));
        }
        add
    }

    /// The device that gives its place to another: at `ip`, or anywhere (None); one that never
    /// answered first, then the one silent longest.
    fn yielding(&self, ip: Option<std::net::IpAddr>, now: Instant) -> Option<String> {
        let places = self.places.iter().filter(|(_, p)| p.yields(now));
        places
            .filter(|(id, _)| ip.is_none() || ip_of(id) == ip)
            .min_by_key(|(_, p)| (p.answered.is_some(), p.answered.unwrap_or(p.since)))
            .map(|(id, _)| id.clone())
    }

    /// Whether the engines' lists are to be looked at again now: when one of them changed,
    /// and otherwise every [`FOUND_LOOK`], which keeps what is still listed from being
    /// dropped ([`FOUND_KEEP`] is several of them). Every other update of a mirror (a level,
    /// a counter, many a second) leaves the lists alone.
    fn due(&self, list_changed: bool, now: Instant) -> bool {
        list_changed
            || self
                .looked_at
                .is_none_or(|at| now.saturating_duration_since(at) >= FOUND_LOOK)
    }

    /// Whether device `id` is the person's own.
    fn is_own(&self, id: &str) -> bool {
        self.own.contains(id)
    }

    /// Device `id` is the person's own from now on (they added it): never dropped here. Whether
    /// it was not before.
    fn taken_over(&mut self, id: &str) -> bool {
        self.places.remove(id);
        self.own.insert(id.to_string())
    }
}

/// The line for `n` devices left out for want of room at their address ([`FOUND_AT_ONE`]).
fn crowded_line(n: usize) -> String {
    let more = if n == 1 {
        "1 more device found is".to_string()
    } else {
        format!("{n} more devices found are")
    };
    format!(
        "{more} not shown (this app follows at most {FOUND_AT_ONE} found devices at one address)"
    )
}

/// Judges the found devices again when the phone's network changes, and when a look is due
/// though no mirror said anything ([`Found::due`]).
async fn watch_network(control: Control) {
    loop {
        tokio::time::sleep(NETWORK_LOOK).await;
        let reach = control.reach();
        let moved = {
            let mut inner = lock(&control.inner);
            let now = Instant::now();
            let was = &inner.found.judged_by;
            let changed = was.as_ref().is_some_and(|was| *was != reach);
            inner.found.due(changed, now) && control.look(&mut inner, now)
        };
        if moved {
            (control.changed)();
        }
    }
}

/// What the engines reachable now list. The list held of one that is not (the phone left its
/// network, say) is what it said then.
fn listed_now(devices: &[Device]) -> Vec<(String, String)> {
    let in_reach: Vec<Device> = devices.iter().filter(|d| d.reachable).cloned().collect();
    model::aes70_found(&in_reach)
}

/// The address of `id` (`address:port`), of any form of it.
fn ip_of(id: &str) -> Option<std::net::IpAddr> {
    let at = anyway_route::core::reach::literal(id)?;
    Some(at.ip().to_canonical())
}

/// Whether `rule` lets the phone connect to `id` (`address:port`), a device nobody chose.
fn takes_found(rule: &Reach, id: &str) -> bool {
    anyway_route::core::reach::literal(id).is_some_and(|at| rule.takes_found(at))
}

/// What the mirrors hold, shared with the tasks.
#[derive(Default)]
struct Inner {
    /// By id (`host:port`), in the order added.
    devices: Vec<Device>,
    clients: BTreeMap<String, Client>,
    /// One write at a time per device.
    writing: BTreeMap<String, Arc<tokio::sync::Mutex<()>>>,
    /// By device: the tickets of its endpoint reads (see the module).
    reads: BTreeMap<String, Reads>,
    /// By device: its task, and the task's number.
    tasks: BTreeMap<String, (u64, tokio::task::JoinHandle<()>)>,
    /// The last number given to a task.
    task_number: u64,
    /// The person's devices reached, kept for the next start; None: not kept.
    known: Option<crate::known::Known>,
    /// The mirrors made because an engine listed them.
    found: Found,
    /// What the phone may connect to of what the person did not choose; None: nothing.
    reach: Option<ReachNow>,
    /// Looks at the phone's network ([`NETWORK_LOOK`]).
    watch: Option<tokio::task::JoinHandle<()>>,
}

impl Inner {
    /// Whether task `number` is still device `id`'s: false once its mirror is dropped, or
    /// another task has taken its place. An aborted task runs on to its next wait.
    fn is_task(&self, id: &str, number: u64) -> bool {
        self.tasks.get(id).is_some_and(|(n, _)| *n == number)
    }

    /// Ends device `id`'s task and its connection.
    fn stop(&mut self, id: &str) {
        if let Some((_, task)) = self.tasks.remove(id) {
            task.abort();
        }
        if let Some(client) = self.clients.remove(id) {
            client.close();
        }
    }

    /// Stops mirroring device `id`: its task, its connection and what was held of it.
    fn drop_mirror(&mut self, id: &str) {
        self.stop(id);
        self.writing.remove(id);
        self.reads.remove(id);
        self.devices.retain(|d| d.id != id);
    }

    /// The list to write now that task `number` of device `id` has reached it: only the
    /// person's own is saved, and only while its mirror is there. None: nothing to write.
    fn reached(&mut self, id: &str, number: u64) -> Option<crate::known::Note> {
        if !self.is_task(id, number) || !self.found.is_own(id) {
            return None;
        }
        self.known.as_mut().and_then(|k| k.note(id))
    }
}

/// The mirrors of every device the phone knows.
#[derive(Clone)]
pub struct Control {
    inner: Arc<Mutex<Inner>>,
    rt: Handle,
    changed: Arc<dyn Fn() + Send + Sync>,
}

fn lock(m: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A device's key from what the app gives: `host:port`.
pub fn key(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

impl Control {
    /// No devices yet; `changed` is called after anything a mirror holds changes.
    pub fn new(rt: Handle, changed: Arc<dyn Fn() + Send + Sync>) -> Control {
        Control {
            inner: Arc::new(Mutex::new(Inner::default())),
            rt,
            changed,
        }
    }

    /// As [`Control::new`], keeping each device of the person's own that is reached in `known`,
    /// and mirroring at once every device it holds from before. `reach` is what the phone may
    /// connect to among the devices it was not told of by the person, asked as each is judged.
    pub fn remembering(
        rt: Handle,
        changed: Arc<dyn Fn() + Send + Sync>,
        known: crate::known::Known,
        reach: ReachNow,
    ) -> Control {
        let entries = known.entries().to_vec();
        let control = Control::new(rt, changed);
        {
            let mut inner = lock(&control.inner);
            inner.known = Some(known);
            inner.reach = Some(reach);
            let own = entries.iter().filter(|e| e.own);
            inner.found.own = own.map(|e| e.id.clone()).collect();
            for e in entries {
                control.mirror(&mut inner, e.id, String::new());
            }
            inner.watch = Some(control.rt.spawn(watch_network(control.clone())));
        }
        (control.changed)();
        control
    }

    /// Every device's mirror, as it stands.
    pub fn snapshot(&self) -> Vec<Device> {
        lock(&self.inner).devices.clone()
    }

    /// The line to show when more devices were found than are followed: at once
    /// (`view::found_not_shown_line`), or at one address. None when all that may be followed
    /// are.
    pub fn found_note(&self) -> Option<String> {
        let (over, crowded) = {
            let inner = lock(&self.inner);
            (inner.found.passed_over, inner.found.crowded)
        };
        let line = model::found_not_shown_line(over, FOUND_MOST);
        let at_one = (crowded > 0).then(|| crowded_line(crowded));
        match (line, at_one) {
            (Some(line), Some(at_one)) => Some(format!("{line}. {at_one}")),
            (line, at_one) => line.or(at_one),
        }
    }

    /// Whether the phone may connect to device `id` now: the person's own always, any other
    /// (found, dropped a moment ago, never heard of) only by the rule for found devices, on
    /// the network the phone is on now.
    fn may_connect(&self, id: &str) -> bool {
        lock(&self.inner).found.is_own(id) || takes_found(&self.reach(), id)
    }

    /// What the phone may connect to now of what the person did not choose.
    pub fn reach(&self) -> Reach {
        let reach = lock(&self.inner).reach.clone();
        reach.map_or_else(Reach::default, |r| r())
    }

    /// The phone's own browser heard a device at `host:port` calling itself `name`, or its
    /// search found an engine there. Nobody
    /// chose it: it is judged as what an engine lists is, one limit for both, and
    /// is neither saved nor the person's own. Nothing for a host name, or for a device
    /// mirrored for another reason.
    pub fn found_nearby(&self, host: &str, port: u16, name: String) {
        let Some(at) = anyway_route::core::reach::literal(&key(host, port)) else {
            return;
        };
        let moved = {
            let mut inner = lock(&self.inner);
            let now = Instant::now();
            inner.found.hear(at, name, now);
            self.look(&mut inner, now)
        };
        if moved {
            (self.changed)();
        }
    }

    /// Judges what the engines list and the phone hears now ([`Found::judge`]), and drops and
    /// starts mirrors as judged, all in the caller's hold of the lock: no mirror is ever there
    /// whose entry is gone, nor the other way round. Whether any was dropped or started.
    fn look(&self, inner: &mut Inner, now: Instant) -> bool {
        let listed = listed_now(&inner.devices);
        let reach = inner.reach.clone();
        let reach = || reach.as_ref().map_or_else(Reach::default, |r| r());
        let (add, drop) = inner.found.judge(&listed, &inner.devices, &reach, now);
        let moved = !add.is_empty() || !drop.is_empty();
        for id in drop {
            inner.drop_mirror(&id);
        }
        for (address, name) in add {
            self.mirror(inner, address, name);
        }
        moved
    }

    /// Starts mirroring `host:port`, a device the person chose (typed; never
    /// one only heard, listed or searched for: [`Control::found_nearby`]). It is their own from
    /// now on: kept whether or not an engine lists it, and saved once reached. One mirrored
    /// already that was not theirs is saved now if it is reached, else tried again at once.
    pub fn add_address(&self, host: &str, port: u16) {
        self.choose(key(host, port), false);
    }

    /// As [`Control::add_address`], for a device that has just answered (the person paired
    /// with it): saved before this returns.
    pub fn add_answered(&self, host: &str, port: u16) {
        self.choose(key(host, port), true);
    }

    fn choose(&self, id: String, answered: bool) {
        let note = {
            let mut guard = lock(&self.inner);
            let inner = &mut *guard;
            let not_theirs = inner.found.taken_over(&id);
            let reachable = match inner.devices.iter().find(|d| d.id == id) {
                None => {
                    self.mirror(inner, id.clone(), String::new());
                    false
                }
                Some(d) if !d.reachable && not_theirs => {
                    inner.stop(&id);
                    self.start_task(inner, id.clone());
                    false
                }
                Some(d) => d.reachable && not_theirs,
            };
            let known = inner.known.as_mut().filter(|_| answered || reachable);
            known.and_then(|k| k.note(&id))
        };
        if let Some(note) = note {
            note.write();
        }
        (self.changed)();
    }

    /// Starts mirroring device `id`, in the caller's hold of the lock; nothing when it is.
    fn mirror(&self, inner: &mut Inner, id: String, found_name: String) {
        if inner.devices.iter().any(|d| d.id == id) {
            return;
        }
        inner.devices.push(Device {
            id: id.clone(),
            found_name,
            ..Device::default()
        });
        let turn = Arc::new(tokio::sync::Mutex::new(()));
        inner.writing.insert(id.clone(), turn);
        self.start_task(inner, id);
    }

    fn start_task(&self, inner: &mut Inner, id: String) {
        inner.task_number += 1;
        let number = inner.task_number;
        let task = self.rt.spawn(run(self.clone(), id.clone(), number));
        inner.tasks.insert(id, (number, task));
    }

    /// Changes what device `id`'s mirror holds, and says so.
    fn update(&self, id: &str, f: impl FnOnce(&mut Device)) {
        self.update_with_reads(id, |d, _| f(d));
    }

    /// A ticket for a read of device `id`'s endpoints about to be asked for.
    fn ticket(&self, id: &str) -> u64 {
        lock(&self.inner)
            .reads
            .entry(id.to_string())
            .or_default()
            .ticket()
    }

    /// A write to device `id` begins: reads asked for before now are older than it.
    fn write_begins(&self, id: &str, f: impl FnOnce(&mut Device)) {
        self.update_with_reads(id, |d, reads| {
            reads.write_begins();
            f(d);
        });
    }

    /// What a read with `ticket` found: its endpoints are kept only if newer than the mirror's
    /// (see the module); the rest of it, and `then`, always.
    fn apply_read(&self, id: &str, ticket: u64, mut read: Read, then: impl FnOnce(&mut Device)) {
        self.update_with_reads(id, |d, reads| {
            if !reads.keep(ticket) {
                read.transport = None;
            }
            read.apply(d);
            then(d);
        });
    }

    /// [`Control::update`], given the device's read tickets too, in the same lock.
    fn update_with_reads(&self, id: &str, f: impl FnOnce(&mut Device, &mut Reads)) {
        {
            let mut guard = lock(&self.inner);
            let inner = &mut *guard;
            let Some(d) = inner.devices.iter_mut().find(|d| d.id == id) else {
                return;
            };
            let before = d.devices_found.clone();
            f(d, inner.reads.entry(id.to_string()).or_default());
            let list_changed = d.devices_found != before;
            let now = Instant::now();
            if inner.found.due(list_changed, now) {
                self.look(inner, now);
            }
        }
        (self.changed)();
    }

    /// Stops every task and closes every connection.
    pub fn shutdown(&self) {
        let mut inner = lock(&self.inner);
        if let Some(watch) = inner.watch.take() {
            watch.abort();
        }
        for (_, (_, t)) in std::mem::take(&mut inner.tasks) {
            t.abort();
        }
        for (_, c) in std::mem::take(&mut inner.clients) {
            c.close();
        }
    }

    /// Runs `fut` on the core's runtime, waiting for it up to [`WRITE_WAIT`] (Unreachable past
    /// it). Called from a thread of the app's, never from the runtime's.
    fn block<T>(&self, fut: impl Future<Output = Result<T, CoreError>>) -> Result<T, CoreError> {
        self.rt.block_on(async {
            tokio::time::timeout(WRITE_WAIT, fut)
                .await
                .unwrap_or(Err(CoreError::Unreachable))
        })
    }

    /// The engine `id`, its client and its write lock; or why a write cannot be made.
    fn engine(&self, id: &str) -> Result<(Client, Arc<tokio::sync::Mutex<()>>), CoreError> {
        let inner = lock(&self.inner);
        let d = inner
            .devices
            .iter()
            .find(|d| d.id == id)
            .ok_or(CoreError::NotFound)?;
        if d.engine == Some(false) {
            return Err(CoreError::refused("not an Anyway Route engine"));
        }
        let client = match (d.reachable, inner.clients.get(id)) {
            (true, Some(c)) => c.clone(),
            _ => return Err(CoreError::Unreachable),
        };
        Ok((client, inner.writing[id].clone()))
    }

    /// Plans with `plan` from the mirror of engine `id` and carries it out (see the module).
    pub fn write(
        &self,
        id: &str,
        plan: impl FnOnce(&[Device], &Device) -> Result<model::Plan, CoreError>,
    ) -> Result<(), CoreError> {
        if model::dante_found(&self.snapshot())
            .iter()
            .any(|x| x.id == id)
        {
            return Err(CoreError::refused(
                "a Dante device is patched in Dante Controller",
            ));
        }
        let (client, writing) = self.engine(id)?;
        let this = self.clone();
        let id = id.to_string();
        self.block(async move {
            let _turn = writing.lock().await;
            let devices = this.snapshot();
            let d = devices
                .iter()
                .find(|d| d.id == id)
                .ok_or(CoreError::NotFound)?;
            let calls = plan(&devices, d)?.map_err(CoreError::refused)?;
            if calls.is_empty() {
                return Ok(());
            }
            this.write_begins(&id, |d| d.endpoints_stale = true);
            // Whatever ends the write, the mirror is not left stale: past WRITE_WAIT this future
            // is dropped where it stands, and the guard reads the endpoints again then.
            let mut settle = Settle {
                control: this.clone(),
                id: id.clone(),
                client: client.clone(),
                armed: true,
            };
            let app: OcaMediaTransportApplicationProxy<Client> = client.object(objects::STREAMS);
            let mut outcome = Ok(());
            for call in calls {
                let r = match call {
                    model::Call::SetMap { id, map, .. } => {
                        app.set_endpoint_channel_map(id, OcaMultiMap(map)).await
                    }
                    model::Call::Add { endpoint } => app
                        .add_endpoint(endpoint, OcaMediaStreamEndpointState::Running)
                        .await
                        .map(|_| ()),
                    model::Call::Delete { id } => app.delete_endpoint(id).await,
                    model::Call::Start { id } => {
                        app.apply_endpoint_command(id, OcaMediaStreamEndpointCommand::Start)
                            .await
                    }
                };
                if let Err(e) = r {
                    outcome = Err(refusal(e));
                    break;
                }
            }
            // What the engine holds now, whatever happened.
            let ticket = this.ticket(&id);
            let read = Read {
                transport: read_transport(&client).await.ok(),
                ..Read::default()
            };
            this.apply_read(&id, ticket, read, |d| d.endpoints_stale = false);
            settle.armed = false;
            outcome
        })
    }
    /// Engine `id`'s output `output` fed by `option` (None: nothing), as the routing page's
    /// phone list does it: a stream's channel is routePlan on; "—" is routePlan off of what fed
    /// it.
    pub fn set_feed(
        &self,
        id: &str,
        output: u16,
        option: Option<model::FeedOption>,
    ) -> Result<(), CoreError> {
        self.write(id, move |devices, d| {
            model::feed_plan(devices, d, output, option.as_ref()).ok_or(CoreError::NotFound)
        })
    }

    /// Send `send`'s channel `channel` on engine `id` carrying input `input` (the page's
    /// pickPlan). A send channel always carries an input: None is refused.
    pub fn set_send_input(
        &self,
        id: &str,
        send: u32,
        channel: u16,
        input: Option<u16>,
    ) -> Result<(), CoreError> {
        let Some(input) = input else {
            return Err(CoreError::refused("a send channel always carries an input"));
        };
        self.write(id, move |_, d| {
            Ok(model::pick_plan(d, send, channel, input))
        })
    }
}

impl Control {
    /// Asks engine `id` for `endpoint` (a send to the phone, see [`crate::phone_send`]); the
    /// endpoint as the engine made it.
    pub fn ask_send(
        &self,
        id: &str,
        endpoint: anyway_control_client::model::OcaMediaStreamEndpoint,
    ) -> Result<anyway_control_client::model::OcaMediaStreamEndpoint, CoreError> {
        let (client, writing) = self.engine(id)?;
        self.block(async move {
            let _turn = writing.lock().await;
            let app: OcaMediaTransportApplicationProxy<Client> = client.object(objects::STREAMS);
            app.add_endpoint(endpoint, OcaMediaStreamEndpointState::Running)
                .await
                .map_err(refusal)
        })
    }

    /// Engine `id`'s endpoint `endpoint`'s adaptation data, read now.
    pub fn adaptation_of(&self, id: &str, endpoint: u32) -> Result<Vec<u8>, CoreError> {
        let (client, _) = self.engine(id)?;
        self.block(async move {
            let app: OcaMediaTransportApplicationProxy<Client> = client.object(objects::STREAMS);
            app.get_endpoint(endpoint)
                .await
                .map(|e| e.adaptation_data)
                .map_err(refusal)
        })
    }

    /// Deletes engine `id`'s endpoint `endpoint` (a send to the phone ending).
    pub fn delete_endpoint(&self, id: &str, endpoint: u32) -> Result<(), CoreError> {
        let (client, writing) = self.engine(id)?;
        self.block(async move {
            let _turn = writing.lock().await;
            let app: OcaMediaTransportApplicationProxy<Client> = client.object(objects::STREAMS);
            app.delete_endpoint(endpoint).await.map_err(refusal)
        })
    }
}

/// Clears a write's stale mark if the write is dropped before it does (see [`Control::write`]),
/// and reads the engine's endpoints again in the background.
struct Settle {
    control: Control,
    id: String,
    client: Client,
    armed: bool,
}

impl Drop for Settle {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let (control, id, client) = (self.control.clone(), self.id.clone(), self.client.clone());
        control.update(&id, |d| d.endpoints_stale = false);
        let ticket = control.ticket(&id);
        self.control.rt.spawn(async move {
            if let Ok(transport) = read_transport(&client).await {
                let read = Read {
                    transport: Some(transport),
                    ..Read::default()
                };
                control.apply_read(&id, ticket, read, |_| {});
            }
        });
    }
}

/// A refused call in the page's words (`view::refusal_text`); a lost connection or no answer
/// is Unreachable.
pub fn refusal(e: Error) -> CoreError {
    let words = match e {
        Error::Timeout | Error::Closed(_) | Error::TaskEnded => return CoreError::Unreachable,
        Error::Status(s) => model::refusal_text(s),
        other => format!("{other}"),
    };
    CoreError::Refused { reason: words }
}

// ---------------------------------------------------------------------
/// True when `id` (`host:port`) answers over OCP.1 as an Anyway engine within `wait` (to
/// connect, and again to answer): what pairing checks before it mirrors an address a code gave.
pub async fn answers_as_engine(id: &str, wait: Duration) -> bool {
    let Ok(Ok(client)) = tokio::time::timeout(wait, connect_tcp(id.to_string(), limits())).await
    else {
        return false;
    };
    let role = tokio::time::timeout(wait, client.call(generic::role_of(objects::ENGINE))).await;
    client.close();
    matches!(role, Ok(Ok(r)) if r == roles::ENGINE)
}

// One device's task.

fn limits() -> Limits {
    let mut l = Limits::default();
    l.keep_alive_ms = KEEP_ALIVE_MS;
    l.command_timeout_ms = WRITE_WAIT.as_millis() as u64;
    l
}

/// Connects to device `id` again and again for as long as the task (`number`) is the device's.
async fn run(control: Control, id: String, number: u64) {
    let mut wait = RETRY_FIRST;
    loop {
        // Asked before each connection: the phone may be on another network by now.
        let attempt = if control.may_connect(&id) {
            tokio::time::timeout(CONNECT_WAIT, connect_tcp(id.clone(), limits()))
                .await
                .ok()
        } else {
            None
        };
        if let Some(Ok(client)) = attempt {
            {
                let mut inner = lock(&control.inner);
                // Dropped as it connected: no connection is kept of a mirror that is gone.
                if !inner.is_task(&id, number) {
                    client.close();
                    return;
                }
                inner.clients.insert(id.clone(), client.clone());
            }
            if session(&control, &id, number, &client).await {
                wait = RETRY_FIRST;
            }
            client.close();
            let mut inner = lock(&control.inner);
            if !inner.is_task(&id, number) {
                return;
            }
            inner.clients.remove(&id);
        }
        control.update(&id, |d| {
            d.reachable = false;
            d.endpoints_stale = false;
        });
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(RETRY_MOST);
    }
}

/// Which object changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Manager,
    Transport,
    Device,
    Engine,
}

/// One connection: reads, follows changes, until it is lost. True when it got as far as being
/// read.
async fn session(control: &Control, id: &str, number: u64, client: &Client) -> bool {
    let engine = matches!(
        client.call(generic::role_of(objects::ENGINE)).await,
        Ok(role) if role == roles::ENGINE
    );
    // Hear what changes before reading it, so nothing is missed between.
    let (tx, mut rx) = mpsc::unbounded_channel::<Part>();
    let mut watched = vec![(1u32, Part::Manager)];
    if engine {
        watched.extend([
            (objects::STREAMS, Part::Transport),
            (objects::DEVICE, Part::Device),
            (objects::ENGINE, Part::Engine),
        ]);
    }
    let mut forwarders = Vec::new();
    // The objects whose changes are not heard (a device that refuses subscriptions): read again
    // every POLL instead.
    let mut unheard = Vec::new();
    for (ono, part) in watched {
        let Ok(mut sub) = client.subscribe(ono, PROPERTY_CHANGED).await else {
            unheard.push(part);
            continue;
        };
        let tx = tx.clone();
        forwarders.push(tokio::spawn(async move {
            while sub.next().await.is_some() {
                if tx.send(part).is_err() {
                    break;
                }
            }
        }));
    }
    drop(tx);
    let mut parts = vec![Part::Manager];
    if engine {
        parts.extend([Part::Transport, Part::Device, Part::Engine]);
    }
    let ticket = control.ticket(id);
    let read = read_parts(client, &parts).await;
    let Ok(read) = read else {
        for f in forwarders {
            f.abort();
        }
        return false;
    };
    control.apply_read(id, ticket, read, |d| {
        d.engine = Some(engine);
        d.reachable = true;
    });
    // Written after the lock is let go: the screens' reads wait on it.
    let note = lock(&control.inner).reached(id, number);
    if let Some(note) = note {
        note.write();
    }
    let mut hearing = !forwarders.is_empty();
    let mut poll = tokio::time::interval(POLL);
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    poll.tick().await;
    loop {
        tokio::select! {
            _ = client.closed() => break,
            _ = poll.tick(), if !unheard.is_empty() => {
                let ticket = control.ticket(id);
                match read_parts(client, &unheard).await {
                    Ok(read) => control.apply_read(id, ticket, read, |_| {}),
                    Err(_) => break,
                }
            }
            part = rx.recv(), if hearing => {
                let Some(part) = part else {
                    // Every subscription has ended, the connection has not: read on a timer.
                    hearing = false;
                    unheard = parts.clone();
                    continue;
                };
                // Let a burst of changes settle, then read each object that changed once.
                tokio::time::sleep(Duration::from_millis(30)).await;
                let mut parts = vec![part];
                while let Ok(p) = rx.try_recv() {
                    if !parts.contains(&p) {
                        parts.push(p);
                    }
                }
                let ticket = control.ticket(id);
                match read_parts(client, &parts).await {
                    Ok(read) => control.apply_read(id, ticket, read, |_| {}),
                    Err(_) => break,
                }
            }
        }
    }
    for f in forwarders {
        f.abort();
    }
    true
}

/// The tickets of one device's endpoint reads (see the module).
#[derive(Default, Debug)]
struct Reads {
    /// The last ticket given.
    given: u64,
    /// The newest ticket whose endpoints were kept.
    kept: u64,
    /// The last ticket given when the latest write began: reads up to it are older than it.
    before_write: u64,
}

impl Reads {
    /// A ticket for a read about to be asked for.
    fn ticket(&mut self) -> u64 {
        self.given += 1;
        self.given
    }

    fn write_begins(&mut self) {
        self.before_write = self.given;
    }

    /// Whether the endpoints a read with `ticket` found are kept (and so the newest kept).
    fn keep(&mut self, ticket: u64) -> bool {
        if ticket <= self.kept || ticket <= self.before_write {
            return false;
        }
        self.kept = ticket;
        true
    }
}

/// What a read of some objects found.
#[derive(Default)]
struct Read {
    name: Option<String>,
    /// The DeviceRole, when the device manager was read: `Some(None)` when it was refused.
    role: Option<Option<String>>,
    transport: Option<Transport>,
    device: Option<DeviceRead>,
    engine: Option<EngineRead>,
}

type Transport = (
    Vec<anyway_control_client::model::OcaPort>,
    Vec<anyway_control_client::model::OcaMediaStreamEndpoint>,
    Vec<(
        u32,
        anyway_control_client::model::OcaMediaStreamEndpointStatus,
    )>,
);

struct DeviceRead {
    info: Option<DeviceInfoEntry>,
    states: Vec<StateEntry>,
    send_states: Vec<SendStateEntry>,
    device_states: Vec<DeviceStateEntry>,
    clock: Option<DeviceClockEntry>,
}

struct EngineRead {
    streams_seen: Vec<StreamSeenEntry>,
    devices_found: Vec<FoundDeviceEntry>,
    alerts: Vec<AlertEntry>,
    health: Option<HealthEntry>,
}

impl Read {
    fn apply(self, d: &mut Device) {
        if let Some(n) = self.name {
            d.name = n;
        }
        if let Some(r) = self.role {
            d.role = r;
        }
        if let Some((ports, endpoints, statuses)) = self.transport {
            d.ports = Some(ports);
            d.endpoints = Some(endpoints);
            d.statuses = statuses;
        }
        if let Some(r) = self.device {
            d.info = r.info.or(d.info.take());
            d.states = r.states;
            d.send_states = r.send_states;
            d.device_states = r.device_states;
            d.clock = r.clock;
        }
        if let Some(r) = self.engine {
            d.streams_seen = r.streams_seen;
            d.devices_found = r.devices_found;
            d.alerts = r.alerts;
            d.health = r.health;
        }
    }
}

/// Reads the objects named. A lost connection is an error; a member the device does not
/// answer (an older engine) is left empty.
async fn read_parts(client: &Client, parts: &[Part]) -> Result<Read, Error> {
    let mut read = Read::default();
    for part in parts {
        match part {
            Part::Manager => {
                read.name = Some(
                    client
                        .call(oca_device_manager::get_device_name(1))
                        .await
                        .map(Some)
                        .or_else(soft)?
                        .unwrap_or_default(),
                );
                // Where it is (property 3.6): a device that does not answer has no location.
                read.role = Some(
                    client
                        .call(oca_device_manager::get_device_role(1))
                        .await
                        .map(Some)
                        .or_else(soft)?,
                );
            }
            Part::Transport => read.transport = Some(read_transport(client).await?),
            Part::Device => {
                let o = objects::DEVICE;
                read.device = Some(DeviceRead {
                    info: client
                        .call(get(o, dv::GET_DEVICE_INFO))
                        .await
                        .or_else(soft)?,
                    states: listed(client.call(get(o, dv::GET_STATES)).await)?,
                    send_states: listed(client.call(get(o, dv::GET_SEND_STATES)).await)?,
                    device_states: listed(client.call(get(o, dv::GET_DEVICE_STATES)).await)?,
                    clock: client.call(get(o, dv::GET_CLOCK)).await.or_else(soft)?,
                });
            }
            Part::Engine => {
                let o = objects::ENGINE;
                read.engine = Some(EngineRead {
                    streams_seen: paged(client, o, en::GET_STREAMS_SEEN).await?,
                    devices_found: paged(client, o, en::GET_DEVICES_FOUND).await?,
                    alerts: listed(client.call(get(o, en::GET_ALERTS)).await)?,
                    health: client.call(get(o, en::GET_HEALTH)).await.or_else(soft)?,
                });
            }
        }
    }
    Ok(read)
}

/// The transport object's ports, endpoints and their statuses.
async fn read_transport(client: &Client) -> Result<Transport, Error> {
    let app: OcaMediaTransportApplicationProxy<Client> = client.object(objects::STREAMS);
    let ports = app.get_ports().await?;
    let endpoints = app.get_endpoints().await?;
    let statuses = app
        .get_endpoint_statuses()
        .await
        .map(|m| m.0)
        .or_else(|e| soft(e).map(Option::unwrap_or_default))?;
    Ok((ports, endpoints, statuses))
}

/// A refusal of one member is no value; a lost connection stays an error.
fn soft<T>(e: Error) -> Result<Option<T>, Error> {
    match e {
        Error::Timeout | Error::Closed(_) | Error::TaskEnded => Err(e),
        _ => Ok(None),
    }
}

fn listed<T>(r: Result<Option<Vec<T>>, Error>) -> Result<Vec<T>, Error> {
    match r {
        Ok(v) => Ok(v.unwrap_or_default()),
        Err(e) => soft::<()>(e).map(|_| Vec::new()),
    }
}

/// A method with no inputs and one output, decoded as `T`.
fn get<T: Decode + Encode + Send + 'static>(
    ono: u32,
    method: anyway_control_client::model::MethodId,
) -> Call<Option<T>> {
    Call::new(ono, method, &(), |n, bytes| {
        <(T,) as Params>::decode_params(n, bytes).map(|(v,)| Some(v))
    })
}

/// Every page of a paged member (start: u32, count: u16 → total: u32, generation: u32,
/// items), at most [`PAGES_MOST`] pages.
async fn paged<T: Decode + Encode + Send + 'static>(
    client: &Client,
    ono: u32,
    method: anyway_control_client::model::MethodId,
) -> Result<Vec<T>, Error> {
    let mut out: Vec<T> = Vec::new();
    for _ in 0..PAGES_MOST {
        let start = out.len() as u32;
        let call: Call<(u32, u32, Vec<T>)> =
            Call::new(ono, method, &(start, PAGE_ITEMS), |n, bytes| {
                <(u32, u32, Vec<T>) as Params>::decode_params(n, bytes)
            });
        let (total, _, items) = match client.call(call).await {
            Ok(page) => page,
            Err(e) => {
                soft::<()>(e)?;
                return Ok(out);
            }
        };
        let got = items.len();
        out.extend(items);
        if got == 0 || out.len() as u32 >= total {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_role_read_is_the_device_s_location_and_a_refusal_is_none() {
        let mut d = Device::default();
        Read {
            role: Some(Some("Stage".into())),
            ..Read::default()
        }
        .apply(&mut d);
        assert_eq!(d.role.as_deref(), Some("Stage"));
        Read::default().apply(&mut d);
        assert_eq!(d.role.as_deref(), Some("Stage"), "not read again: kept");
        Read {
            role: Some(None),
            ..Read::default()
        }
        .apply(&mut d);
        assert_eq!(d.role, None);
    }

    // System review 2026-12-22, finding 2: every address any engine listed was mirrored, a
    // name through DNS, with no cap, and for good.

    fn listed(addresses: &[&str]) -> Vec<(String, String)> {
        addresses
            .iter()
            .map(|a| (a.to_string(), String::new()))
            .collect()
    }

    fn mirror(id: &str, reachable: bool) -> Device {
        Device {
            id: id.into(),
            reachable,
            ..Device::default()
        }
    }

    /// A phone on the three documentation subnets the tests' found devices are on.
    fn doc_nets() -> Reach {
        Reach {
            loopback: false,
            own: ["192.0.2.250", "198.51.100.250", "203.0.113.250"]
                .iter()
                .map(|a| (a.parse().unwrap(), 24))
                .collect(),
            zones: Vec::new(),
        }
    }

    #[test]
    fn only_an_address_written_out_on_the_phones_own_subnet_is_mirrored_from_an_engines_list() {
        let mut found = Found::default();
        let now = Instant::now();
        let own = || Reach {
            loopback: false,
            own: vec![
                ("198.18.4.77".parse().unwrap(), 24),
                ("192.0.2.77".parse().unwrap(), 24),
            ],
            zones: Vec::new(),
        };
        // An IPv6 unique-local address, made from numbers so that none is spelled out here.
        let unique_local = format!(
            "[{}]:65000",
            std::net::Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 7)
        );
        let (add, drop) = found.judge(
            &listed(&[
                "192.0.2.41:65000",
                "8.8.8.8:65000",
                "amp.example.com:65000",
                "amp.example.net:65000",
                "127.0.0.1:65000",
                "198.18.4.9:65000",
                "198.18.9.9:65000",
                "192.0.2.41:0",
                "198.51.100.1:80",
                &unique_local,
            ]),
            &[],
            &own,
            now,
        );
        let ids: Vec<&str> = add.iter().map(|(a, _)| a.as_str()).collect();
        assert_eq!(
            ids,
            ["192.0.2.41:65000", "198.18.4.9:65000"],
            "not the internet, not a name (it would be resolved), not the phone itself, and \
             not a local range the phone is not on (a router's page, a VPN's host): only the \
             phone's own subnets"
        );
        assert!(drop.is_empty());
    }

    #[test]
    fn the_engines_lists_are_looked_at_when_one_changes_and_every_ten_seconds() {
        let mut found = Found::default();
        let t0 = Instant::now();
        assert!(found.due(false, t0), "never looked at yet");
        found.judge(&[], &[], &doc_nets, t0);
        assert!(!found.due(false, t0 + Duration::from_secs(1)), "a level");
        assert!(found.due(true, t0 + Duration::from_secs(1)), "a list");
        assert!(found.due(false, t0 + FOUND_LOOK));
        // Often enough that a device still listed is never dropped for not being looked at.
        assert!(FOUND_LOOK * 4 <= FOUND_KEEP);
    }

    #[test]
    fn at_most_64_found_devices_are_mirrored() {
        let mut found = Found::default();
        let now = Instant::now();
        let nets = ["192.0.2", "198.51.100", "203.0.113"];
        let many: Vec<String> = (0..600)
            .map(|i| format!("{}.{}:65000", nets[i / 200], 1 + i % 200))
            .collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let (add, _) = found.judge(&listed(&many), &[], &doc_nets, now);
        assert_eq!(add.len(), FOUND_MOST);
        assert_eq!(FOUND_MOST, 64);
        // The rest are not dropped in silence: how many is kept, for the line the app shows.
        assert_eq!(found.passed_over, 600 - FOUND_MOST);
        assert_eq!(
            model::found_not_shown_line(found.passed_over, FOUND_MOST).as_deref(),
            Some("64 devices the engines found are shown; 536 more are not (this app follows at most 64 found devices at once)")
        );
        // Again: none more, and none twice.
        let mirrors: Vec<Device> = add.iter().map(|(a, _)| mirror(a, false)).collect();
        let (again, drop) = found.judge(&listed(&many), &mirrors, &doc_nets, now);
        assert!(again.is_empty() && drop.is_empty());
        assert_eq!(found.passed_over, 600 - FOUND_MOST, "the same, asked again");
        // One the rule refuses is not one passed over for want of room; and with room for
        // all, none is.
        found.judge(&listed(&["8.8.8.8:65000"]), &mirrors, &doc_nets, now);
        assert_eq!(found.passed_over, 0);
        assert_eq!(model::found_not_shown_line(0, FOUND_MOST), None);
        // A device the person added is not one of the 64, and is never dropped here.
        let mut found = Found::default();
        let own = [mirror("192.0.2.1:65000", false)];
        let (add, _) = found.judge(&listed(&many), &own, &doc_nets, now);
        assert_eq!(add.len(), FOUND_MOST);
        assert!(!add.iter().any(|(a, _)| a == "192.0.2.1:65000"));
    }

    #[test]
    fn a_found_device_no_engine_lists_any_more_is_dropped_once_it_does_not_answer() {
        let mut found = Found::default();
        let t0 = Instant::now();
        let (add, _) = found.judge(
            &listed(&["192.0.2.41:65000", "192.0.2.42:65000", "192.0.2.43:65000"]),
            &[mirror("192.0.2.9:65000", false)],
            &doc_nets,
            t0,
        );
        assert_eq!(add.len(), 3);
        let mirrors = [
            mirror("192.0.2.9:65000", false),
            mirror("192.0.2.41:65000", false),
            mirror("192.0.2.42:65000", true),
            mirror("192.0.2.43:65000", false),
        ];
        // Only .43 is still listed. Within the wait nothing is dropped.
        let still = listed(&["192.0.2.43:65000"]);
        let soon = t0 + FOUND_KEEP - Duration::from_secs(1);
        assert!(found.judge(&still, &mirrors, &doc_nets, soon).1.is_empty());
        // Past it: the one that does not answer goes; the one that answers stays, as does the
        // one still listed (as of `soon`) and the one the person added.
        let later = t0 + FOUND_KEEP + Duration::from_secs(1);
        let (add, drop) = found.judge(&still, &mirrors, &doc_nets, later);
        assert!(add.is_empty());
        assert_eq!(drop, ["192.0.2.41:65000"]);
        // Dropped, it makes room, and is mirrored again if an engine lists it again.
        let (add, _) = found.judge(
            &listed(&["192.0.2.41:65000"]),
            &mirrors[..1],
            &doc_nets,
            later,
        );
        assert_eq!(add.len(), 1);
        // One the person then adds themselves is theirs: never dropped.
        let mut found = Found::default();
        found.judge(&listed(&["192.0.2.50:65000"]), &[], &doc_nets, t0);
        found.taken_over("192.0.2.50:65000");
        let (_, drop) = found.judge(&[], &[mirror("192.0.2.50:65000", false)], &doc_nets, later);
        assert!(drop.is_empty());
    }

    /// A phone on `net` (a /24) alone.
    fn on(net: &str) -> Reach {
        Reach {
            loopback: false,
            own: vec![(net.parse().unwrap(), 24)],
            zones: Vec::new(),
        }
    }

    #[test]
    fn a_found_device_the_rule_refuses_after_a_network_change_is_dropped_though_still_listed() {
        let mut found = Found::default();
        let t0 = Instant::now();
        let list = listed(&["192.0.2.41:65000", "192.0.2.42:65000"]);
        let home = || on("192.0.2.77");
        let (add, _) = found.judge(&list, &[], &home, t0);
        assert_eq!(add.len(), 2);
        let mirrors = [
            mirror("192.0.2.41:65000", true),
            mirror("192.0.2.42:65000", false),
        ];
        // No network for a moment: nothing is judged by it, and nothing dropped.
        let soon = t0 + Duration::from_secs(1);
        let (add, drop) = found.judge(&list, &mirrors, &Reach::default, soon);
        assert!(add.is_empty() && drop.is_empty());
        // Another network: both go, the one that answers too, though an engine lists them.
        let away = || on("198.51.100.77");
        let (add, drop) = found.judge(&list, &mirrors, &away, soon);
        assert!(add.is_empty(), "{add:?}");
        assert_eq!(drop, ["192.0.2.41:65000", "192.0.2.42:65000"]);
        // Home again: judged as if new.
        let (add, drop) = found.judge(&list, &[], &home, soon);
        assert_eq!((add.len(), drop.len()), (2, 0));
    }

    #[test]
    fn what_an_engine_out_of_reach_listed_is_not_listed_now() {
        let engine = |reachable| Device {
            engine: Some(true),
            devices_found: vec![found_entry("192.0.2.41:65000")],
            ..mirror("192.0.2.9:65000", reachable)
        };
        assert_eq!(listed_now(&[engine(true)]).len(), 1);
        assert!(listed_now(&[engine(false)]).is_empty());
        // So what only it listed runs out.
        let mut found = Found::default();
        let t0 = Instant::now();
        let of = |d: &Device| listed_now(std::slice::from_ref(d));
        found.judge(&of(&engine(true)), &[], &doc_nets, t0);
        let mirrors = [engine(false), mirror("192.0.2.41:65000", false)];
        let later = t0 + FOUND_KEEP + Duration::from_secs(1);
        let (_, drop) = found.judge(&of(&engine(false)), &mirrors, &doc_nets, later);
        assert_eq!(drop, ["192.0.2.41:65000"]);
    }

    fn found_entry(address: &str) -> FoundDeviceEntry {
        FoundDeviceEntry {
            address: address.into(),
            ..FoundDeviceEntry::default()
        }
    }

    #[test]
    fn what_the_phone_hears_nearby_has_the_rule_the_room_and_the_time_of_an_engines_list() {
        let t0 = Instant::now();
        let secs = |n| t0 + Duration::from_secs(n);
        let hear = |found: &mut Found, address: &str, at| {
            found.hear(address.parse().unwrap(), "Heard".into(), at);
        };
        // The rule: on the phone's subnet, and again after a network change.
        let mut found = Found::default();
        hear(&mut found, "192.0.2.41:65000", t0);
        hear(&mut found, "8.8.8.8:65000", t0);
        let home = || on("192.0.2.77");
        let (add, _) = found.judge(&[], &[], &home, t0);
        assert_eq!(add, [("192.0.2.41:65000".to_string(), "Heard".to_string())]);
        assert!(!found.is_own("192.0.2.41:65000"));
        let mirrors = [mirror("192.0.2.41:65000", true)];
        let (add, drop) = found.judge(&[], &mirrors, &|| on("198.51.100.77"), secs(1));
        assert!(add.is_empty());
        assert_eq!(drop, ["192.0.2.41:65000"]);
        // The time: a minute from when it was last heard, unless it answers.
        let mut found = Found::default();
        hear(&mut found, "192.0.2.41:65000", t0);
        found.judge(&[], &[], &home, t0);
        let silent = [mirror("192.0.2.41:65000", false)];
        assert!(found.judge(&[], &silent, &home, secs(59)).1.is_empty());
        assert!(found.judge(&[], &mirrors, &home, secs(61)).1.is_empty());
        // It answered then: its minute runs from there.
        assert!(found.judge(&[], &silent, &home, secs(121)).1.is_empty());
        let (add, drop) = found.judge(&[], &silent, &home, secs(122));
        assert_eq!((add.len(), drop.len()), (0, 1));
        // The room: one limit for both, and what does not fit is counted.
        let mut found = Found::default();
        let many: Vec<String> = (1..=60).map(|i| format!("192.0.2.{i}:65000")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        for i in 61..=70 {
            hear(&mut found, &format!("192.0.2.{i}:65000"), t0);
        }
        let (add, _) = found.judge(&listed(&many), &[], &home, t0);
        assert_eq!((add.len(), found.passed_over), (FOUND_MOST, 6));
        // What is heard and not mirrored is bounded too: the longest unheard goes.
        let mut found = Found::default();
        for i in 0..1_000u64 {
            hear(
                &mut found,
                &format!("8.8.{}.{}:65000", i / 250, 1 + i % 250),
                t0 + Duration::from_millis(i),
            );
        }
        assert_eq!(found.nearby.len(), HEARD_MOST);
        assert!(found.nearby.contains_key("8.8.3.250:65000"));
    }

    #[test]
    fn one_address_takes_at_most_four_places_whoever_names_it() {
        let t0 = Instant::now();
        let home = || on("192.0.2.77");
        let mut found = Found::default();
        // A real device heard, then one host heard on a thousand ports: neither the places
        // nor the table of what is heard is the host's to fill.
        let hear = |found: &mut Found, id: &str, ms| {
            let at = t0 + Duration::from_millis(ms);
            found.hear(id.parse().unwrap(), String::new(), at);
        };
        hear(&mut found, "192.0.2.41:65000", 0);
        for i in 1..=1_000 {
            hear(&mut found, &format!("192.0.2.66:{i}"), i);
        }
        assert_eq!(found.nearby.len(), 1 + HEARD_AT_ONE);
        // An engine lists more of the same host's, the same address written as IPv6 too, each
        // twice, and another device last.
        let mut many: Vec<String> = (2_000..2_100).map(|p| format!("192.0.2.66:{p}")).collect();
        many.extend((3_000..3_010).map(|p| format!("[::ffff:192.0.2.66]:{p}")));
        many.extend(many.clone());
        many.push("192.0.2.42:65000".into());
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let now = t0 + Duration::from_secs(1);
        let (add, _) = found.judge(&listed(&many), &[], &home, now);
        let of = |ip: &str| add.iter().filter(|(id, _)| id.contains(ip)).count();
        assert_eq!((of("192.0.2.66"), add.len()), (FOUND_AT_ONE, 6), "{add:?}");
        assert_eq!((of("192.0.2.41"), of("192.0.2.42")), (1, 1));
        // The rest are counted, each once.
        let rest = 100 + 10 + HEARD_AT_ONE - FOUND_AT_ONE;
        assert_eq!((found.passed_over, found.crowded), (0, rest));
        assert_eq!(
            crowded_line(1),
            "1 more device found is not shown (this app follows at most 4 found devices at one address)"
        );
    }

    /// The reviewer's case: an engine lists four dead ports before the real engine at one
    /// address. The places are not whose are named first.
    #[test]
    fn a_place_that_does_not_answer_goes_to_one_that_waits() {
        let home = || on("192.0.2.77");
        let t0 = Instant::now();
        let secs = |n| t0 + Duration::from_secs(n);
        let dead = [1, 2, 3, 4].map(|p| format!("192.0.2.66:{p}"));
        let real = "192.0.2.66:65000";
        let mut list: Vec<&str> = dead.iter().map(String::as_str).collect();
        list.push(real);
        let list = listed(&list);
        let mut found = Found::default();
        let mut mirrors: Vec<Device> = Vec::new();
        // One look, as the control makes it: drops, then adds; only the real one answers.
        let mut look = |found: &mut Found, answers: bool, at| {
            let (add, drop) = found.judge(&list, &mirrors, &home, at);
            mirrors.retain(|d| !drop.contains(&d.id));
            mirrors.extend(add.iter().map(|(id, _)| mirror(id, false)));
            for d in &mut mirrors {
                d.reachable = answers && d.id == real;
            }
            assert_eq!((mirrors.len(), found.crowded), (FOUND_AT_ONE, 1));
            mirrors.iter().any(|d| d.id == real)
        };
        assert!(!look(&mut found, true, t0), "named last");
        assert!(
            !look(&mut found, true, secs(9)),
            "the others have their try"
        );
        assert!(look(&mut found, true, secs(10)));
        // It answers: an hour on it is there at every look, while the dead ones take turns.
        for i in 2..360 {
            assert!(look(&mut found, true, secs(10 * i)), "{i}");
        }
        // It restarts (silent under a minute): its place is still its own.
        for i in 360..365 {
            assert!(look(&mut found, false, secs(10 * i)), "{i}");
        }
        assert!(look(&mut found, true, secs(3_650)));
        // Gone for longer, it takes its turn, and is tried again before long.
        let mut last = 3_650;
        for i in 366..500 {
            if look(&mut found, false, secs(10 * i)) {
                last = 10 * i;
            }
            assert!(10 * i - last <= 60, "not tried since {last}");
        }
    }

    #[test]
    fn a_place_among_the_64_that_does_not_answer_goes_to_one_that_waits() {
        let t0 = Instant::now();
        let many: Vec<String> = (1..=65).map(|i| format!("192.0.2.{i}:65000")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let mut found = Found::default();
        let (add, _) = found.judge(&listed(&many), &[], &doc_nets, t0);
        assert_eq!((add.len(), found.passed_over), (FOUND_MOST, 1));
        let mirrors: Vec<Device> = add
            .iter()
            .map(|(a, _)| mirror(a, a != "192.0.2.7:65000"))
            .collect();
        let (add, drop) = found.judge(&listed(&many), &mirrors, &doc_nets, t0 + FOUND_TRY);
        assert_eq!(add, [("192.0.2.65:65000".to_string(), String::new())]);
        assert_eq!(drop, ["192.0.2.7:65000"], "the one that never answered");
        assert_eq!(found.passed_over, 1);
    }

    /// Judged when the network changes, not only when a mirror says something or something is
    /// heard: here nothing does.
    #[test]
    fn a_change_of_network_drops_what_it_refuses_by_itself() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let rule = Arc::new(Mutex::new(on("192.0.2.77")));
        let now = rule.clone();
        let reach: ReachNow = Arc::new(move || now.lock().unwrap().clone());
        let dir = std::env::temp_dir().join(format!("anyway-change-{}", std::process::id()));
        let known = crate::known::Known::load(dir.join("none"));
        let control = Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, reach);
        control.found_nearby("192.0.2.41", 65000, "Heard".into());
        // Its task ended: no update of its, which would have it judged.
        lock(&control.inner).stop("192.0.2.41:65000");
        assert_eq!(control.snapshot().len(), 1);
        *rule.lock().unwrap() = on("198.51.100.77");
        let began = Instant::now();
        while !control.snapshot().is_empty() {
            assert!(began.elapsed() < FOUND_LOOK - NETWORK_LOOK, "still there");
            std::thread::sleep(Duration::from_millis(20));
        }
        control.shutdown();
    }

    /// A search asks the rule for each address right before it connects to it: a change of
    /// network midway ends it.
    #[test]
    fn a_search_judges_each_address_as_it_comes_to_it() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        // The rule takes loopback the first five times it is asked.
        let asked = AtomicUsize::new(0);
        let reach: ReachNow = Arc::new(move || Reach {
            loopback: asked.fetch_add(1, Ordering::SeqCst) < 5,
            ..Reach::default()
        });
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        std::thread::spawn(move || {
            for c in listener.incoming() {
                count.fetch_add(1, Ordering::SeqCst);
                drop(c);
            }
        });
        let control = Control::new(rt.handle().clone(), Arc::new(|| {}));
        lock(&control.inner).reach = Some(reach);
        let hosts = vec![std::net::Ipv4Addr::LOCALHOST; 100];
        rt.block_on(crate::search::find(control, hosts, port));
        std::thread::sleep(Duration::from_millis(200));
        let calls = calls.load(Ordering::SeqCst);
        assert!(
            (1..=5).contains(&calls),
            "{calls} connections after five yeses"
        );
    }

    /// Before each connection, not only at the engines' lists: a found device's task on a
    /// network where the rule refuses it connects no more, one of the person's own does.
    #[test]
    fn a_connection_to_a_found_device_is_asked_for_by_the_rule_each_time() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let rule = Arc::new(Mutex::new(Reach {
            loopback: true,
            ..Reach::default()
        }));
        let now = rule.clone();
        let reach: ReachNow = Arc::new(move || now.lock().unwrap().clone());
        let dir = std::env::temp_dir().join(format!("anyway-may-connect-{}", std::process::id()));
        let known = crate::known::Known::load(dir.join("none"));
        let control = Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, reach);
        // Two devices that take a connection and close it: each is tried again, 1 s on.
        let listen = || {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let (id, n) = (l.local_addr().unwrap(), Arc::new(AtomicUsize::new(0)));
            let count = n.clone();
            std::thread::spawn(move || {
                for c in l.incoming() {
                    count.fetch_add(1, Ordering::Relaxed);
                    std::mem::drop(c);
                }
            });
            (id, n)
        };
        let ((own, to_own), (other, to_found)) = (listen(), listen());
        lock(&control.inner).found.places.insert(
            other.to_string(),
            Place::new(Instant::now(), Instant::now()),
        );
        control.mirror(&mut lock(&control.inner), other.to_string(), String::new());
        control.add_address("127.0.0.1", own.port());
        let until = |what: &str, f: &dyn Fn() -> bool| {
            let began = Instant::now();
            while !f() {
                assert!(began.elapsed() < Duration::from_secs(20), "{what}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let tried = |n: &AtomicUsize| n.load(Ordering::Relaxed);
        until("both tried", &|| tried(&to_own) > 0 && tried(&to_found) > 0);
        // Off every network (so that it is not dropped, only not connected to).
        rule.lock().unwrap().loopback = false;
        assert!(!control.may_connect(&other.to_string()));
        assert!(control.may_connect(&own.to_string()));
        // One connection may have been under way.
        std::thread::sleep(Duration::from_millis(200));
        let (a, b) = (tried(&to_own), tried(&to_found));
        until("the person's own is tried twice more", &|| {
            tried(&to_own) >= a + 2
        });
        assert_eq!(tried(&to_found), b, "the found one is not");
        // The person adds it: theirs, and tried at once.
        control.add_address("127.0.0.1", other.port());
        until("tried again once added", &|| tried(&to_found) > b);
        control.shutdown();
    }

    /// What the person did not choose is not theirs, whatever became of it: dropped, run out,
    /// never heard of. It is neither connected to nor saved.
    #[test]
    fn a_device_dropped_or_never_heard_of_is_not_the_persons() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let rule = Arc::new(Mutex::new(on("192.0.2.77")));
        let now = rule.clone();
        let reach: ReachNow = Arc::new(move || now.lock().unwrap().clone());
        let dir = std::env::temp_dir().join(format!("anyway-whose-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(crate::known::FILE);
        let list = format!("{}\n192.0.2.9:65000\n", crate::known::HEAD);
        std::fs::write(&file, &list).unwrap();
        let known = crate::known::Known::load(file.clone());
        let control = Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, reach);
        let id = "192.0.2.41:65000";
        control.found_nearby("192.0.2.41", 65000, "Heard".into());
        let number = lock(&control.inner).tasks[id].0;
        assert!(control.may_connect(id));
        // Another network: judged at the next look, the entry, the mirror and the task go in
        // one hold of the lock.
        *rule.lock().unwrap() = on("198.51.100.77");
        {
            let mut inner = lock(&control.inner);
            assert!(control.look(&mut inner, Instant::now()));
            assert!(!inner.found.places.contains_key(id) && !inner.tasks.contains_key(id));
            assert!(!inner.devices.iter().any(|d| d.id == id));
            // Its task, still running to its next wait, saves nothing.
            assert!(!inner.is_task(id, number));
            assert!(inner.reached(id, number).is_none());
        }
        assert!(!control.may_connect(id), "dropped");
        assert!(!control.may_connect("198.51.101.9:65000"), "never heard of");
        assert!(
            control.may_connect("192.0.2.9:65000"),
            "a saved one of theirs"
        );
        // Mirrored for another reason than the person's choice: not saved either.
        {
            let mut inner = lock(&control.inner);
            control.mirror(&mut inner, id.into(), String::new());
            let number = inner.tasks[id].0;
            assert!(inner.reached(id, number).is_none());
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), list);
        // Added by the person: theirs on any network, and saved once reached.
        control.add_address("192.0.2.41", 65000);
        assert!(control.may_connect(id));
        {
            let mut inner = lock(&control.inner);
            let (newer, _) = inner.tasks[id];
            assert!(
                inner.reached(id, newer - 1).is_none(),
                "an older task of its"
            );
            assert!(inner.reached(id, newer).is_some());
        }
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_read_asked_for_later_wins_whichever_answers_first() {
        // A write's read back asked for first, a change notice's read after: the notice's
        // answers first and is kept; the read back's, older, is then not.
        let mut r = Reads::default();
        r.write_begins();
        let back = r.ticket();
        let notice = r.ticket();
        assert!(r.keep(notice));
        assert!(!r.keep(back));
        // In the order asked: both kept.
        let (a, b) = (r.ticket(), r.ticket());
        assert!(r.keep(a));
        assert!(r.keep(b));
    }

    #[test]
    fn a_read_asked_for_before_a_write_began_is_not_kept() {
        let mut r = Reads::default();
        let before = r.ticket();
        r.write_begins();
        let back = r.ticket();
        // The old read answers after the write's read back, or before it: never kept.
        assert!(!r.keep(before));
        assert!(r.keep(back));
        let mut r = Reads::default();
        let before = r.ticket();
        r.write_begins();
        assert!(!r.keep(before));
        let back = r.ticket();
        assert!(r.keep(back));
    }
}
