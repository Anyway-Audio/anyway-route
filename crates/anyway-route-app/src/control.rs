// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The AES70 side: one live mirror per device over OCP.1 on TCP (anyway-control-client over
//! anyway-control-net), read as the routing page reads it, and the picks carried out as the
//! routing model plans them.
//!
//! Each device has a task of its own: it connects (3 s at most), reads the members the page
//! reads, subscribes to their objects' property changes and reads an object again when it
//! says it changed (again and again while it has no answer: only the keep-alives say that a
//! device is lost; one that is there and does not answer is [`Old`]), with a keep-alive every 10 s; when the connection is lost the device is
//! unreachable and the task connects again after a wait that doubles from 1 s to 30 s. Every
//! engine's DevicesFound adds the AES70 devices it lists (Dante devices are listed from it as
//! they are, without a connection).
//!
//! A write waits for the device's writes before it (one plan at a time per device, as the page
//! queues them), reads the engine's endpoints, plans from that answer, makes the calls, and reads
//! the endpoints again before it ends. So what somebody else has set by then is seen, and is not
//! undone from an old picture; between that answer and the change there is one way there and back,
//! in which it still could be: where the engine says so in time, the person is told
//! ([`words::SOMEBODY`]). The wait for the writes before it is [`TURN_WAIT`] at most; from
//! its turn on, the engine has [`WRITE_WAIT`] for each answer, and longer for a large one that is
//! coming in (`answered`), so a slow way is not taken for one that is gone. A write whose
//! engine gives no answer fails with every write that waits behind it: they would be made long
//! after their press.
//!
//! **A change the phone has given up is not made later by itself.** What was written to a TCP
//! connection is sent again and again while the way is gone, and would be carried out when it is
//! back, over what somebody has set since. So a change is sent only to an engine that has just
//! answered a question (that read, or `answers`): without that answer nothing was sent, and the
//! engine is unreachable. Where the change itself then has no answer, its connection is ended at once
//! (`src/line.rs`): what had not arrived never does. What had arrived may be carried out, so
//! that is said ([`UNANSWERED`]), and what the engine holds is read anew on the next connection.
//! The one exception is the end of the phone's own send ([`Control::delete_endpoint`]), which is
//! wanted however late it comes.
//!
//! Every read of a device's endpoints (the task's, a write's read back, a dropped write's) takes
//! a ticket when it is asked for, and its endpoints are kept only if no read asked for later has
//! been kept already and no write began after it was asked for: a slow read never puts older
//! endpoints over newer ones. The same holds for its Dante lines, which a pick on one of their channels
//! is planned from.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyway_control_client::generated::calls::oca_device_manager;
use anyway_control_client::generated::events::oca_root::PROPERTY_CHANGED;
use anyway_control_client::generated::OcaMediaTransportApplicationProxy;
use anyway_control_client::model::{
    OcaIODirection, OcaMediaStreamEndpointCommand, OcaMediaStreamEndpointState, OcaMultiMap,
    OcaPortID,
};
use anyway_control_client::ocp1::{from_bytes, Decode, Encode, Params};
use anyway_control_client::{generic, Call, Caller, Error, Limits};
use anyway_control_face::numbers::{device as dv, engine as en, objects, roles};
use anyway_control_face::wire::{
    AlertEntry, DanteLinesEntry, DanteSourceEntry, DeviceClockEntry, DeviceInfoEntry,
    DeviceStateEntry, FoundDeviceEntry, HealthEntry, OutputGroupEntry, SendStateEntry, StateEntry,
    StreamSeenEntry,
};
use anyway_control_net::controller::connect_tcp;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

use crate::api::CoreError;
use anyway_route_core::reach::Reach;
use anyway_route_core::view::location::Location;
use anyway_route_core::view::{self as model, Device};

use crate::known::{given, unix_s};
use crate::line::Link;
pub use crate::talk::Old;
use crate::words;

/// The keep-alive interval: a device silent for three of them is lost.
pub const KEEP_ALIVE_MS: u32 = 10_000;

/// What an app may set otherwise than the phone: [`Settings::default`] is the phone's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The keep-alive interval in ms: a device silent for three of them is lost. A pulled
    /// cable is seen by nothing else.
    pub keep_alive_ms: u32,
    /// The longest wait before a device is tried again.
    pub retry_most: Duration,
    /// The most devices mirrored because they were found.
    pub found_most: usize,
    /// Devices known to be Anyway's (their announcement says a device ID) get a place before
    /// any other found, and take one from another when there is none left: a site's many other
    /// AES70 devices never keep an engine out.
    pub anyway_first: bool,
    /// Whether each engine is asked for its page's address, and each device which running one it
    /// is ([`Watched::instance`]).
    pub web_page: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            keep_alive_ms: KEEP_ALIVE_MS,
            retry_most: RETRY_MOST,
            found_most: FOUND_MOST,
            anyway_first: false,
            web_page: false,
        }
    }
}

/// How long an engine may take to answer, beside the way there and back: the question before a
/// change, and each call of the change.
pub const WRITE_WAIT: Duration = crate::talk::SILENT_AFTER;

/// How long an answer may take that is coming in all the while: the endpoints of a large engine
/// on a slow way.
const ANSWER_MOST: Duration = Duration::from_secs(10);

/// The bytes in [`WRITE_WAIT`] that say so: more than keep-alives and notices are.
const COMING_IN: u64 = 1_000;

/// How long a write may take from its turn on, whatever comes in: an engine that dribbles its
/// answers holds nobody up longer. With the wait for its turn ([`TURN_WAIT`]) that is 30 s from
/// the press.
const WRITE_MOST: Duration = Duration::from_secs(20);

/// How long a write waits for the ones before it on its device; past it nothing is sent.
pub const TURN_WAIT: Duration = Duration::from_secs(10);

/// What is said of a change that was sent and had no answer. A refusal's reason: "unreachable"
/// is said only where nothing was sent.
pub const UNANSWERED: &str = "No answer: maybe made. Look before you press again.";

/// The same of a send to the phone: what the engine may have made of it ends with the
/// connection, so there is nothing to look for.
const SEND_UNANSWERED: &str = "no answer from the engine: try again";

/// What is said of a write whose turn did not come in [`TURN_WAIT`].
const TURN_MISSED: &str = "Not made: the changes before it are still waiting for the engine.";

/// AnywayDevice's GetInstance (class version 2; Anyway Control 0.1.0-beta.13 names it).
const GET_INSTANCE: anyway_control_client::model::MethodId =
    anyway_control_client::model::MethodId {
        level: 3,
        index: 16,
    };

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
/// The Dante lines asked for: as many as an engine has at most.
const LINES_MOST: u16 = 16;

/// The most bytes of UTF-8 a name or a location set from the phone holds.
const TEXT_MOST: usize = 255;

/// The default AES70 port.
pub const DEFAULT_PORT: u16 = 65000;

/// The most devices mirrored because an engine found them (as many as are remembered,
/// `known::MOST`): each is a connection the phone keeps, or keeps trying. One past it is not
/// mirrored until one of them is dropped; the devices the person added do not count.
pub const FOUND_MOST: usize = crate::known::MOST;

/// The most of them at one address, on whatever ports, of what the engines list and the phone
/// hears together: one host cannot take every place, nor aim that many connections at another.
/// One past it waits for its turn and is counted meanwhile ([`Control::found_note`]).
///
/// **How long a device waits for its turn at an address.** What waits takes turns in the order
/// first named, so names that come later, however many, never put it off. The default port
/// ([`DEFAULT_PORT`], one at an address) goes first and keeps its place there, so the other
/// three are what the rest take turns in. With `n` names there before it, a device on another
/// port has its turn within `n / 3 + 1` turns; a turn is [`FOUND_TRY`] and a look
/// ([`NETWORK_LOOK`]) for a port that says nothing, and [`FOUND_KEEP`] at most for one that takes
/// the connection and then does not answer. A place whose device answers is not given up, so
/// this holds while none of the three does: with four devices there that answer, a fifth is only
/// counted. Nor does it hold while all [`FOUND_MOST`] places are taken: then the turns are among
/// every address's. And a device on another port that is only heard does not wait at all while
/// [`HEARD_AT_ONE`] others at its address are: the count then says "more than".
pub const FOUND_AT_ONE: usize = 4;

/// How long a found device that has never answered keeps its place when another waits for it
/// (time for two attempts to connect at least), or [`FOUND_KEEP`] while it holds a connection
/// (a slow one's first read). One that has answered keeps it for [`FOUND_KEEP`] from when it
/// last did.
pub const FOUND_TRY: Duration = Duration::from_secs(10);

/// How long after a try that nothing answered another device that answers says something of it:
/// longer than it takes to see that a connection is gone (three keep-alives), or a switch that
/// has just failed would leave one device answering, as it seems, beside many that do not.
const WITNESS_AFTER: Duration = Duration::from_secs(45);

/// The tries kept of each device: with the waits between them ([`RETRY_FIRST`] doubling to
/// [`RETRY_MOST`]) some of these are always older than [`WITNESS_AFTER`].
const TRIES_KEPT: usize = 8;

/// How often the phone's network is looked at, for the found devices a change of it refuses.
pub const NETWORK_LOOK: Duration = Duration::from_secs(2);

/// How long a device mirrored because an engine found it is kept once no engine lists it,
/// from when it last answered. One that answers stays for as long as it does.
pub const FOUND_KEEP: Duration = Duration::from_secs(60);

/// The most addresses kept of what the phone's own browser heard ([`Control::found_nearby`]),
/// mirrored or not. A new one past it is not kept, only counted, so that what is kept keeps its
/// turn; but one on the default port takes the place of another port's.
pub const HEARD_MOST: usize = 4 * FOUND_MOST;

/// The most of those kept at one address, beside the one on the default port.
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
    /// It holds a connection, as of the last look.
    connected: bool,
    /// It had a place before and did not answer.
    again: bool,
}

impl Place {
    fn new(since: Instant, heard: Instant) -> Place {
        Place {
            since,
            heard,
            answered: None,
            connected: false,
            again: false,
        }
    }

    /// Whether it gives its place to one that waits, at `now`.
    fn yields(&self, now: Instant) -> bool {
        let past = |at, most| now.saturating_duration_since(at) >= most;
        match self.answered {
            Some(at) => past(at, FOUND_KEEP),
            None if self.connected => past(self.since, FOUND_KEEP),
            None => past(self.since, FOUND_TRY),
        }
    }

    /// Whether it had its try and did not answer.
    fn silent(&self, now: Instant) -> bool {
        let tried = self.again || now.saturating_duration_since(self.since) >= FOUND_TRY;
        self.answered.is_none() && tried
    }
}

/// The devices mirrored because an engine listed them (DevicesFound) or the phone's own
/// browser heard them (Bonjour), by id, with when each was last listed or heard. That is
/// whatever announced itself on a network, and nobody chose it, so it
/// is held to a rule narrower than the pairing code's (`anyway_route_core::reach`,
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
    /// [`Settings::found_most`] when it is not [`FOUND_MOST`].
    most: Option<usize>,
    /// [`Settings::anyway_first`]: the devices named now that are Anyway's, by id; None when
    /// they go before no other.
    anyway: Option<BTreeSet<String>>,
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
    /// The addresses where one of the person's own answers, as of the last look: what is found
    /// there is that device, and is not mirrored a second time.
    owned: BTreeSet<String>,
    /// The engines a send to the phone is held on ([`Control::hold`]): their mirrors stay,
    /// answering or not, for as long as the network they are on is the phone's.
    held: BTreeSet<String>,
    /// The devices named now that wait for a place, and since when: the order they take turns in.
    waits: BTreeMap<String, Instant>,
    /// The devices named now that had a place and did not answer.
    tried: BTreeSet<String>,
    /// How many devices named at the last look the rule takes and that wait for a place.
    left_out: usize,
    /// When something heard was last not kept ([`HEARD_MOST`], [`HEARD_AT_ONE`]): the count
    /// says "more than" for as long as it would have been kept.
    not_kept: Option<Instant>,
    /// The phone's network as the last look that asked had it: another now, and it is time
    /// for a look ([`watch_network`]).
    judged_by: Option<Reach>,
    /// When the engines' lists were last looked at ([`Found::due`]).
    looked_at: Option<Instant>,
}

impl Found {
    fn most(&self) -> usize {
        self.most.unwrap_or(FOUND_MOST)
    }

    /// Whether `id` goes before another: known to be Anyway's.
    fn is_first(&self, id: &str) -> bool {
        self.anyway.as_ref().is_some_and(|a| a.contains(id))
    }

    /// The phone's own browser heard a device at `at`.
    fn hear(&mut self, at: SocketAddr, name: String, now: Instant) {
        let id = at.to_string();
        if let Some(heard) = self.nearby.get_mut(&id) {
            // A report with no name says nothing new of it: the last name stays.
            if !name.is_empty() {
                heard.0 = name;
            }
            heard.1 = now;
            return;
        }
        let ip = Some(at.ip().to_canonical());
        let there = |id: &&String| ip_of(id) == ip && !is_default(id);
        let full = self.nearby.len() >= HEARD_MOST.max(4 * self.most());
        if is_default(&id) {
            if full {
                self.not_kept = Some(now);
                let others = self.nearby.iter().filter(|(id, _)| !is_default(id));
                let longest = others.min_by_key(|(_, (_, heard))| *heard);
                let Some(id) = longest.map(|(id, _)| id.clone()) else {
                    return;
                };
                self.nearby.remove(&id);
            }
        } else if full || self.nearby.keys().filter(there).count() >= HEARD_AT_ONE {
            self.not_kept = Some(now);
            return;
        }
        self.nearby.insert(id, (name, now));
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
        let owned = |id: &&String| self.owned.contains(*id) && !self.held.contains(*id);
        let theirs = self.places.keys().filter(owned);
        let theirs: Vec<String> = theirs.cloned().collect();
        for id in theirs {
            self.places.remove(&id);
            drop.push(id);
        }
        self.nearby
            .retain(|_, (_, heard)| now.saturating_duration_since(*heard) <= FOUND_KEEP);
        // Each device named, once, and those of them that wait for a place: id, name, heard.
        let mut named = BTreeSet::new();
        let mut waiting: Vec<(String, String, Instant)> = Vec::new();
        let listed = listed.iter().map(|(address, name)| (address, name, now));
        let nearby = self.nearby.iter().map(|(id, (name, at))| (id, name, *at));
        for (address, name, heard) in listed.chain(nearby) {
            let Some(at) = anyway_route_core::reach::literal(address) else {
                continue;
            };
            let id = at.to_string();
            if let Some(place) = self.places.get_mut(&id) {
                place.heard = heard.max(place.heard);
                named.insert(id);
                continue;
            }
            // Mirrored already for another reason (the person's own, one remembered): theirs.
            if self.owned.contains(&id) || mirrors.iter().any(|d| d.id == id) {
                continue;
            }
            let taken = rule.get_or_insert_with(reach).takes_found(at);
            if taken && named.insert(id.clone()) {
                waiting.push((id, name.clone(), heard));
            }
        }
        // One that is held stays, silent or not: its minute begins when it is let go.
        for id in &self.held {
            if let Some(place) = self.places.get_mut(id) {
                place.heard = now;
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
    /// (which is then in `drop`), in the order [`FOUND_AT_ONE`] says, and counts those left
    /// without. Those given one.
    fn give_places(
        &mut self,
        mut waiting: Vec<(String, String, Instant)>,
        named: &BTreeSet<String>,
        drop: &mut Vec<String>,
        now: Instant,
    ) -> Vec<(String, String)> {
        self.waits.retain(|id, _| named.contains(id));
        self.tried.retain(|id| named.contains(id));
        // Of those there, the one on the default port waits since the first of them did.
        let mut first: BTreeMap<Option<std::net::IpAddr>, Instant> = BTreeMap::new();
        for (id, ..) in &waiting {
            let since = *self.waits.entry(id.clone()).or_insert(now);
            let at = first.entry(ip_of(id)).or_insert(since);
            *at = since.min(*at);
        }
        waiting.sort_by_key(|(id, ..)| match is_default(id) {
            true => (!self.is_first(id), first[&ip_of(id)], 0),
            false => (!self.is_first(id), self.waits[id], 1),
        });
        let mut add = Vec::new();
        for (id, name, heard) in waiting {
            let ip = ip_of(&id);
            let here = self.places.keys().filter(|p| ip_of(p) == ip).count() >= FOUND_AT_ONE;
            if here || self.places.len() >= self.most() {
                let out = self.yielding(ip.filter(|_| here), now);
                let other = || (!here && self.is_first(&id)).then(|| self.another_make());
                let Some(out) = out.or_else(|| other().flatten()) else {
                    continue;
                };
                self.places.remove(&out);
                if named.contains(&out) {
                    self.waits.insert(out.clone(), now);
                    self.tried.insert(out.clone());
                }
                drop.push(out);
            }
            self.waits.remove(&id);
            let mut place = Place::new(now, heard);
            place.again = self.tried.contains(&id);
            self.places.insert(id.clone(), place);
            add.push((id, name));
        }
        self.left_out = self.waits.len();
        add
    }

    /// The device that gives its place to another: at `ip` (never the one on the default port,
    /// which keeps its place there), or anywhere (None); one that never answered first, then
    /// the one silent longest.
    fn yielding(&self, ip: Option<std::net::IpAddr>, now: Instant) -> Option<String> {
        let places = self.places.iter();
        let places = places.filter(|(id, p)| p.yields(now) && !self.held.contains(*id));
        places
            .filter(|(id, _)| ip.is_none() || (ip_of(id) == ip && !is_default(id)))
            .min_by_key(|(_, p)| (p.answered.is_some(), p.answered.unwrap_or(p.since)))
            .map(|(id, _)| id.clone())
    }

    /// The device not known to be Anyway's that has had its place longest ([`Settings::anyway_first`]).
    fn another_make(&self) -> Option<String> {
        let others = self.places.iter();
        let others = others.filter(|(id, _)| !self.is_first(id) && !self.held.contains(*id));
        others
            .min_by_key(|(_, p)| p.since)
            .map(|(id, _)| id.clone())
    }

    /// The line for the devices found and not shown: those that had their try and did not
    /// answer, and those that wait for it.
    fn note(&self, now: Instant) -> Option<String> {
        let silent = self.places.values().filter(|p| p.silent(now)).count();
        let more = self
            .not_kept
            .is_some_and(|at| now.saturating_duration_since(at) <= FOUND_KEEP);
        not_shown_line(silent + self.left_out, more)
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

/// The line for `n` devices found and not shown ([`Control::found_note`]); `more`: and others
/// that were not counted.
fn not_shown_line(n: usize, more: bool) -> Option<String> {
    let what = match (n, more) {
        (0, false) => return None,
        (0 | 1, true) => {
            "some devices found are not shown: they have not answered, or wait for their turn"
        }
        (1, false) => "1 device found is not shown: it has not answered, or waits for its turn",
        _ => "devices found are not shown: they have not answered, or wait for their turn",
    };
    let count = match (n, more) {
        (0 | 1, _) => String::new(),
        (_, true) => format!("more than {n} "),
        (_, false) => format!("{n} "),
    };
    Some(format!(
        "{count}{what} (at most {FOUND_MOST} are tried at once, {FOUND_AT_ONE} at one address)"
    ))
}

/// The line for `n` devices the person added that are not saved ([`Control::note_of`]).
fn unsaved_line(n: usize) -> Option<String> {
    let what = match n {
        0 => return None,
        1 => "1 device you added is not saved: it says why",
        _ => {
            return Some(format!(
                "{n} devices you added are not saved: each says why"
            ))
        }
    };
    Some(what.to_string())
}

/// The most lines about devices that say they are another.
const SAME_SAID: usize = 3;

/// The line for `b`, which says it is the same device as `a`.
fn same_line(a: &Device, b: &Device) -> String {
    let name = |d: &Device| match d.shown_name() {
        name if name == d.id => name,
        name => format!("{} ({})", model::short_name(&name), d.id),
    };
    let (a, b) = (name(a), name(b));
    format!("{b} says it is the same device as {a}: it is there twice, or one is a copy")
}

/// Judges the found devices again when the phone's network changes, and when a look is due
/// though no mirror said anything ([`Found::due`]).
async fn watch_network(control: Control) {
    loop {
        tokio::time::sleep(NETWORK_LOOK).await;
        let reach = control.reach();
        let (moved, note) = {
            let mut inner = lock(&control.inner);
            let note = inner.answering();
            let now = Instant::now();
            let was = &inner.found.judged_by;
            let changed = was.as_ref().is_some_and(|was| *was != reach);
            if changed {
                // A yes was to who answered on the network before.
                inner.consent.clear();
                inner.carried.clear();
            }
            if inner.tried_on.as_ref() != Some(&reach) {
                // What did not answer on the network before says nothing of this one; nor
                // was a yes given to who answers on it.
                inner.consent.clear();
                inner.carried.clear();
                inner.tried.clear();
                inner.tried_on = Some(reach.clone());
            }
            let waits = !inner.found.waits.is_empty();
            let due = inner.found.due(changed, now);
            let look = due || (waits && inner.found.yielding(None, now).is_some());
            (look && control.look(&mut inner, now), note)
        };
        if let Some(note) = note {
            note.write();
        }
        if moved {
            (control.changed)();
        }
    }
}

/// What the engines reachable now list. The list held of one that is not (the phone left its
/// network, say) is what it said then.
/// Device `id`, mirrored, is heard (by the phone's browser, or in an engine's list) as `name`:
/// the name it was found by from now on. Nothing for no name, and never for one of the person's
/// own (`found`): what anyone says at an address does not rename the device saved there.
fn heard_as_named(devices: &mut [Device], found: &Found, id: &str, name: &str) {
    let d = devices
        .iter_mut()
        .find(|d| d.id == id && !found.is_own(&d.id));
    if let Some(d) = d.filter(|d| !name.is_empty() && d.found_name != name) {
        d.found_name = name.to_string();
    }
}

/// What the engines in reach list, `(address, name)`, each address in its one written form
/// (the phone's own, [`canonical`]); the first name for each.
fn listed_now(devices: &[Device]) -> Vec<(String, String)> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut out: Vec<(String, String)> = Vec::new();
    for d in devices.iter().filter(|d| d.reachable) {
        for (address, name) in model::aes70_found(std::slice::from_ref(d)) {
            // Several engines list the same device: the first to name it does.
            let Some(address) = canonical(&address) else {
                continue;
            };
            if seen.insert(address.clone()) {
                out.push((address, name));
            }
        }
    }
    out
}

/// The devices known to be Anyway's, by id: those an engine that answers lists with a device ID,
/// and those the app's own browser heard say so (`said`).
fn anyways_now(devices: &[Device], said: &BTreeSet<String>) -> BTreeSet<String> {
    let listed = devices.iter().filter(|d| d.reachable);
    let listed = listed.flat_map(|d| &d.devices_found);
    let listed = listed.filter(|f| f.aid != [0; 16]);
    let mut out: BTreeSet<String> = listed.filter_map(|f| canonical(&f.address)).collect();
    out.extend(said.iter().cloned());
    out
}

/// Address `id` (`address:port`) in its one written form, as the phone's browser writes it;
/// None for one that is not an address written out.
fn canonical(id: &str) -> Option<String> {
    anyway_route_core::reach::literal(id).map(|a| a.to_string())
}

/// The address of `id` (`address:port`), of any form of it.
fn ip_of(id: &str) -> Option<std::net::IpAddr> {
    let at = anyway_route_core::reach::literal(id)?;
    Some(at.ip().to_canonical())
}

/// The refusal of an act on `shown` when another device answers at its address now: by
/// another name, with a device ID where there was none, or with none where there was one
/// (`now` is its name).
fn another_here(shown: &Shown, now: &str) -> CoreError {
    CoreError::refused(format!(
        "nothing was done: another device answers here now ({}); you read about {}. Look again",
        model::short_name(now),
        model::short_name(&shown.name)
    ))
}

/// The refusal of a pairing with `now` where `saved`, another device, is saved: only on the
/// person's word with both names before them.
fn saved_here(saved: &Shown, now: &Shown) -> CoreError {
    CoreError::refused(format!(
        "nothing was done: {} is saved at {}; pairing puts {} in its place. Ask again with both names",
        model::short_name(&saved.name),
        saved.id,
        model::short_name(&now.name)
    ))
}

/// The refusal of a change to a device that says no device ID before the person said yes to
/// who answers there, on this connection.
pub const YES_FIRST: &str =
    "Not done: this device says no device ID. Allow changes to who answers there now first";

/// The refusal of a change to a device that says a device ID but is not one of the person's
/// own (one found), before they said yes to it on this connection.
pub const YES_FIRST_NOT_YOURS: &str =
    "Not done: this device is not one of yours. Allow changes to it, or add it as yours, first";

/// How soon the connection an act opens must be up for the act's yes to hold on it.
const CARRIED_FOR: Duration = Duration::from_secs(15);
/// How often a kept connection to another device is asked again who it is.
const ASK_AGAIN: Duration = Duration::from_secs(3);

/// A yes to changes on a device: the connection, the name and the device ID (or none) it was
/// given to, and the network the phone was on.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Consent {
    conn: u64,
    name: String,
    aid: Option<[u8; 16]>,
    on: Reach,
}

/// A yes carried to the connection an act opens ([`Inner::carried`]).
#[derive(Clone, Debug)]
struct Carried {
    name: String,
    /// Where the person read it answer: the new connection must be to that address.
    address: String,
    on: Reach,
    at: Instant,
}

/// The refusal of an act on a device that says no device ID read on another connection than
/// the one up now: who answers may be another by now.
fn read_again(shown: &Shown) -> CoreError {
    CoreError::refused(format!(
        "nothing was done: {} says no device ID, and its connection has changed since. Look again",
        if shown.name.trim().is_empty() {
            "it".to_string()
        } else {
            model::short_name(&shown.name)
        }
    ))
}

/// What a question shows of a device that gives no name.
pub const GIVES_NO_NAME: &str = "Gives no name";

/// What the app says when the person types an address: nothing is taken by its address.
pub const ADDED_ASKS: &str =
    "Added. Before it is paired with or replaced, the app shows who answers there and asks you.";

/// What a question shows of a device as it answered (`shown_now`), a line each: its address,
/// then its name, or that it gives none.
pub fn shown_lines(shown: &Shown) -> Vec<String> {
    vec![format!("Address: {}", shown.at), name_line(&shown.name)]
}

/// "Name: …", short and isolated, or that it gives none.
fn name_line(name: &str) -> String {
    if name.trim().is_empty() {
        GIVES_NO_NAME.to_string()
    } else {
        format!("Name: {}", model::short_name(name))
    }
}

/// The Connect question's lines, for an engine's code (`code_name`, what the code claims, and
/// its `addresses`): before it is asked, what the code says; once `shown` answered, its name and
/// address, both names when the code claimed another, and the one saved there that it would
/// replace (`replaces`).
pub fn connect_lines(
    code_name: &str,
    addresses: &[String],
    shown: Option<&Shown>,
    replaces: Option<&Shown>,
) -> Vec<String> {
    let short = model::short_name;
    let claims = !code_name.trim().is_empty();
    let Some(s) = shown else {
        let name = claims.then(|| format!("Name: {}", short(code_name)));
        let at = format!("The code points to {}.", addresses.join(", "));
        return name.into_iter().chain([at]).collect();
    };
    let mut lines = vec![match s.name.trim().is_empty() {
        true => format!("Name: {GIVES_NO_NAME}"),
        false => format!("Name: {}", short(&s.name)),
    }];
    if claims && model::display_name(code_name) != s.name {
        lines.push(format!(
            "The code says {}; the engine answers as {}",
            short(code_name),
            short(&s.name)
        ));
    }
    lines.push(format!("Address: {}", s.at));
    if let Some(r) = replaces {
        lines.push(format!(
            "In place of {}, saved at this address",
            short(&r.name)
        ));
    }
    lines
}

/// The refusal of an act on `shown`, where `now` is by now.
fn changed_since(shown: &Shown, now: &str) -> CoreError {
    CoreError::refused(format!(
        "nothing was done: {} has changed since you read about {}; {} is there now. Look again",
        shown.id,
        model::short_name(&shown.name),
        model::short_name(now)
    ))
}

/// What is said on `d`'s row while `other` answers there.
/// `first`: the one saved there never answered (typed, or on a list from before IDs were
/// kept), so what answers may well be it.
fn other_line(other: &Stranger, d: &Device, first: bool) -> String {
    if first {
        return format!("{} answers here. Use it?", model::short_name(&other.name));
    }
    let was = model::short_name(&d.shown_name());
    format!(
        "Another device answers here now ({}); was {was}",
        model::short_name(&other.name)
    )
}

/// The device ID `d` says, once it is read; None when it says none.
fn device_id(d: &Device) -> Option<[u8; 16]> {
    d.info.as_ref().map(|i| i.aid).filter(|aid| *aid != [0; 16])
}

/// Whether both say a device ID, and not the same.
fn another_id(a: &Device, b: &Device) -> bool {
    matches!((device_id(a), device_id(b)), (Some(a), Some(b)) if a != b)
}

/// Whether `id` is on the default port.
fn is_default(id: &str) -> bool {
    anyway_route_core::reach::literal(id).is_some_and(|at| at.port() == DEFAULT_PORT)
}

/// Whether `rule` lets the phone connect to `id` (`address:port`), a device nobody chose.
fn takes_found(rule: &Reach, id: &str) -> bool {
    anyway_route_core::reach::literal(id).is_some_and(|at| rule.takes_found(at))
}

/// A hold on an engine's mirror ([`Control::hold`]), let go of when dropped.
#[derive(Default)]
pub struct Hold(Option<(Control, String)>);

impl std::fmt::Debug for Hold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Hold")
            .field(&self.0.as_ref().map(|(_, id)| id))
            .finish()
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let Some((control, id)) = self.0.take() else {
            return;
        };
        let mut inner = lock(&control.inner);
        if let Some(n) = inner.holds.get_mut(&id) {
            *n -= 1;
            if *n == 0 {
                inner.holds.remove(&id);
            }
        }
    }
}

/// Another device that answers where one of the person's own did ([`Control::other`]).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stranger {
    who: Option<crate::known::Who>,
    /// Its name, or what stands for one.
    name: String,
}

/// A device as the person reads about it before they act on it ([`Control::shown_now`]): each
/// act takes it back, and is refused when another device is there by then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The row's id.
    pub id: String,
    /// Where it answers (`address:port`), "" when that is not known: a name that never led
    /// anywhere.
    pub at: String,
    /// The device ID of what answers there, or answered last; None when it said none.
    pub aid: Option<[u8; 16]>,
    /// Its name, for the question.
    pub name: String,
    /// The connection it was read on (0: none). For one that says no device ID, the person's
    /// yes holds for that connection only.
    pub conn: u64,
}

/// An engine as [`Control::engines`] gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watched {
    /// The row's id: the address as it was added or found.
    pub id: String,
    /// Its device ID, as it said on the connection up now, or as it is saved; None when it says
    /// none, or has not answered yet.
    pub aid: Option<[u8; 16]>,
    /// "" when no name of it is known.
    pub name: String,
    /// The person added it.
    pub own: bool,
    /// It is an Anyway engine; None: it has not said yet.
    pub engine: Option<bool>,
    pub up: bool,
    /// It is connected and does not answer: what else is said here is of then.
    pub old: Option<Old>,
    /// Which running device answers: 16 bytes it drew at its start, the same on every connection
    /// until it ends (GetInstance). None: it does not say, or no connection is up. No proof of
    /// who it is: a device can say another's.
    pub instance: Option<[u8; 16]>,
    /// The connection up now, another number after each reconnect; 0: none.
    pub conn: u64,
    /// Where it was connected to last.
    pub at: Option<SocketAddr>,
    /// Its page's address as it says it ([`Settings::web_page`]); "" for none.
    pub page: String,
    /// Red in every app ([`model::Health::Attention`]).
    pub attention: bool,
    /// Its alerts of the level "fail", and of the level "warn".
    pub failed: Vec<crate::watch::Failed>,
    pub warned: Vec<crate::watch::Failed>,
    /// Another device answers there.
    pub other: Option<Other>,
}

/// Another device that answers where one the person added was to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Other {
    pub aid: Option<[u8; 16]>,
    pub name: String,
    /// None answered there before: it may well be the one meant.
    pub first: bool,
}

/// What the mirrors hold, shared with the tasks.
#[derive(Default)]
struct Inner {
    /// Told when the person says "Use this one": a kept connection to another device goes on.
    used: Arc<tokio::sync::Notify>,
    /// By id (`host:port`), in the order added.
    devices: Vec<Device>,
    clients: BTreeMap<String, Link>,
    /// One write at a time per device.
    writing: BTreeMap<String, Arc<tokio::sync::Mutex<()>>>,
    /// By device: the tickets of its endpoint reads (see the module).
    reads: BTreeMap<String, Reads>,
    /// Which device each of the person's own is, as it said when it first answered (saved
    /// beside it, [`crate::known::Who`]). **An address or a name is not a device**: when
    /// another answers there, its mirror is not made. It is read no further than who it is,
    /// nothing is written to it, and the person is asked ([`Control::use_this`]).
    who: BTreeMap<String, crate::known::Who>,
    /// The person's own where another device answers now.
    strangers: BTreeMap<String, Stranger>,
    /// The person's own that say no device ID: the name each answered by first (saved beside
    /// it). Another name there is another device.
    names: BTreeMap<String, String>,
    /// By device: the connection up now ([`Shown::conn`]), numbered from 1.
    conns: BTreeMap<String, u64>,
    /// By device: which running one it says it is, on the connection up now.
    instances: BTreeMap<String, [u8; 16]>,
    /// By device: that it does not answer on the connection up now, though it stands.
    old: BTreeMap<String, Old>,
    /// The app is in the background: no device is asked anything for the sake of asking.
    background: bool,
    /// The last connection number given.
    conn_serial: u64,
    /// By device that says no device ID: the connection on which the person said yes to
    /// changes, and the name it answered by. It dies with the connection, on a network change,
    /// and when another name or an ID appears.
    consent: BTreeMap<String, Consent>,
    /// By device: a yes the person gave to an act that opens a connection anew ("Use this
    /// one", pairing): it holds on that connection only if it opens at once, on the same
    /// network, and the device answers there as the person read it.
    carried: BTreeMap<String, Carried>,
    /// By engine: how many hold on to its mirror now ([`Control::hold`]).
    holds: BTreeMap<String, usize>,
    /// By device: the address it was last connected to at, looked up anew for a host name at
    /// each connection.
    at: BTreeMap<String, SocketAddr>,
    /// By device: when the last tries to connect to it that nothing answered began, at most
    /// [`TRIES_KEPT`], the oldest first. Of the network the phone is on now: all are let go of
    /// when that changes.
    tried: BTreeMap<String, VecDeque<Instant>>,
    /// The network [`Inner::tried`] is of.
    tried_on: Option<Reach>,
    /// By device: since when it answers.
    up: BTreeMap<String, Instant>,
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
    /// Held to loopback ([`Control::hold_to_loopback`]): no connection to anything else.
    loopback_only: bool,
    /// The addresses the app's own browser heard Anyway devices at ([`Control::hears_anyway`]).
    said_anyway: BTreeSet<String>,
    /// What is said of the devices shown, worked out in one pass when it is asked for after a
    /// change ([`Inner::changed`]), never for each row.
    view: Option<Arc<View>>,
    /// What the last look left to be seen: the devices shown and the line under them.
    seen: (Vec<String>, Option<String>),
    /// Looks at the phone's network ([`NETWORK_LOOK`]).
    watch: Option<tokio::task::JoinHandle<()>>,
}

/// What is said of the devices shown ([`Inner::look_over`]).
#[derive(Default)]
struct View {
    /// The ids of the devices shown: the person's own first.
    shown: Vec<String>,
    /// By id: the lines for that device's own row.
    said: BTreeMap<String, Vec<String>>,
    /// The ids of those that say a device ID one before them says.
    repeats: BTreeSet<String>,
    /// The line of each of those.
    same: Vec<String>,
    /// How many of the person's own are not saved.
    unsaved: usize,
    /// At how many of them another device answers.
    strangers: usize,
    /// Of those, the ones whose saved device never answered before.
    first: usize,
}

impl Inner {
    /// Whether task `number` is still device `id`'s: false once its mirror is dropped, or
    /// another task has taken its place. An aborted task runs on to its next wait.
    fn is_task(&self, id: &str, number: u64) -> bool {
        self.tasks.get(id).is_some_and(|(n, _)| *n == number)
    }

    /// Device `d` as [`Control::engines`] gives it.
    fn watched(&self, d: &Device) -> Watched {
        let who = self.who.get(&d.id);
        // What each is about, as every controller says it.
        let said = model::alerts::alert_list(std::slice::from_ref(d));
        let alert = |a: &AlertEntry| {
            let i = said.iter().find(|i| i.seq == a.seq);
            let (about, acknowledged) =
                i.map_or((String::new(), false), |i| (i.about.clone(), i.acked));
            crate::watch::Failed {
                number: a.seq,
                subject: format!("{} {}", a.kind, a.endpoint),
                text: words::alert(&about, &a.text),
                acknowledged,
            }
        };
        let of = |level: fn(u8) -> bool| {
            let alerts = d.alerts.iter().filter(move |a| level(a.level));
            alerts.map(alert).collect::<Vec<_>>()
        };
        Watched {
            id: d.id.clone(),
            aid: device_id(d).or(who.map(|w| w.aid)),
            name: if d.name.is_empty() && d.found_name.is_empty() {
                self.names.get(&d.id).cloned().unwrap_or_default()
            } else {
                d.shown_name()
            },
            own: self.found.is_own(&d.id),
            engine: d.engine,
            up: d.reachable,
            old: self.old.get(&d.id).copied().filter(|_| d.reachable),
            instance: self.instances.get(&d.id).copied().filter(|_| d.reachable),
            conn: self.conns.get(&d.id).copied().unwrap_or(0),
            at: self.at.get(&d.id).copied(),
            page: d.web_url.clone(),
            attention: model::health_of(d) == model::Health::Attention,
            failed: of(|level| level >= 2),
            warned: of(|level| level == 1),
            other: self.strangers.get(&d.id).map(|s| Other {
                aid: s.who.as_ref().map(|w| w.aid),
                name: s.name.clone(),
                first: self.first_answer(&d.id),
            }),
        }
    }

    /// [`Control::found_note`].
    fn note(&mut self, now: Instant) -> Option<String> {
        let view = self.view();
        let known = self.known.as_ref();
        let mut lines: Vec<String> = self.found.note(now).into_iter().collect();
        lines.extend(view.same.iter().take(SAME_SAID).cloned());
        if view.same.len() > SAME_SAID {
            let more = view.same.len() - SAME_SAID;
            lines.push(format!(
                "and {more} more say they are a device already listed"
            ));
        }
        lines.extend(match view.strangers {
            0 => None,
            1 => Some("Another device answers where 1 you added did: it says which".to_string()),
            n => Some(format!(
                "Other devices answer where {n} you added did: each says which"
            )),
        });
        lines.extend(match view.first {
            0 => None,
            1 => Some(
                "1 you added answers for the first time: say whether it is the one".to_string(),
            ),
            n => Some(format!(
                "{n} you added answer for the first time: say whether each is the one"
            )),
        });
        lines.extend(unsaved_line(view.unsaved));
        lines.extend(known.and_then(crate::known::Known::trouble).map(|why| {
            format!("The list of your devices could not be saved ({why}): it is tried again at the next change")
        }));
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// Which devices there are, whose they are, or what one says of itself is another now.
    fn changed(&mut self) {
        self.view = None;
    }

    fn view(&mut self) -> Arc<View> {
        if self.view.is_none() {
            self.view = Some(Arc::new(self.look_over()));
        }
        self.view.clone().unwrap_or_default()
    }

    /// The devices shown, and what is said of each, in one pass over them.
    ///
    /// Shown are the person's own, every one of them, on or off, and those found that have
    /// answered. **What a device says of itself never puts it in another's place**: one found
    /// is left out only where one of the person's own answers at the very same address, and
    /// does not say another device ID.
    fn look_over(&self) -> View {
        let mut view = View::default();
        let kept = self.known.as_ref().map(crate::known::Known::own);
        let (own, others): (Vec<&Device>, Vec<&Device>) =
            self.devices.iter().partition(|d| self.found.is_own(&d.id));
        let mut own_at: BTreeMap<SocketAddr, &Device> = BTreeMap::new();
        for d in own.iter().filter(|d| d.reachable) {
            own_at.extend(self.address_of(&d.id).map(|at| (at, *d)));
        }
        let found = others.into_iter().filter(|d| {
            let there = self.address_of(&d.id).and_then(|at| own_at.get(&at));
            let theirs = there.is_some_and(|own| !another_id(own, d));
            !theirs && (d.engine.is_some() || !self.found.places.contains_key(&d.id))
        });
        // The first shown that says each device ID.
        let mut first: BTreeMap<[u8; 16], &Device> = BTreeMap::new();
        for d in own.iter().copied().chain(found) {
            let unsaved = |kept: &BTreeSet<String>| {
                self.found.is_own(&d.id) && !kept.contains(&d.id.to_ascii_lowercase())
            };
            let why = kept.as_ref().filter(|kept| unsaved(kept));
            let why = why.map(|_| Inner::unsaved(&d.id));
            view.unsaved += usize::from(why.is_some());
            let mut said: Vec<String> = Vec::new();
            if let Some(other) = self.strangers.get(&d.id) {
                let first = self.first_answer(&d.id);
                if first {
                    view.first += 1;
                } else {
                    view.strangers += 1;
                }
                said.push(other_line(other, d, first));
            }
            said.extend(why);
            if let Some(id) = device_id(d) {
                match first.get(&id) {
                    Some(a) => {
                        let line = same_line(a, d);
                        view.repeats.insert(d.id.clone());
                        view.said
                            .entry(a.id.clone())
                            .or_default()
                            .push(line.clone());
                        said.push(line.clone());
                        view.same.push(line);
                    }
                    None => {
                        first.insert(id, d);
                    }
                }
            }
            if !said.is_empty() {
                view.said.entry(d.id.clone()).or_default().extend(said);
            }
            view.shown.push(d.id.clone());
        }
        view
    }

    /// Why `id`, one of the person's own that is not `kept`, is not saved.
    fn unsaved(id: &str) -> String {
        match crate::known::kept_as(id) {
            None => "not saved: it is no address or name this app can keep".to_string(),
            Some(_) => format!(
                "not saved: this app keeps {}. Forget one you no longer use",
                crate::known::OWN_MOST
            ),
        }
    }

    /// Device `id` as it is to be read about now.
    fn shown_now(&self, id: &str) -> Option<Shown> {
        let d = self.devices.iter().find(|d| d.id == id)?;
        let (aid, name) = match self.strangers.get(id) {
            Some(other) => (other.who.as_ref().map(|w| w.aid), other.name.clone()),
            None => {
                let saved = self.who.get(id).map(|w| w.aid);
                (device_id(d).or(saved), model::display_name(&d.shown_name()))
            }
        };
        Some(Shown {
            id: id.to_string(),
            at: self
                .address_of(id)
                .map_or_else(String::new, |at| at.to_string()),
            aid,
            name,
            conn: self.conns.get(id).copied().unwrap_or(0),
        })
    }

    /// Device `id` as it is saved, whoever answers there now: what the person lets go of.
    fn saved_as(&self, id: &str) -> Option<Shown> {
        let d = self.devices.iter().find(|d| d.id == id)?;
        let saved = self.who.get(id).map(|w| w.aid);
        Some(Shown {
            id: id.to_string(),
            at: self
                .address_of(id)
                .map_or_else(String::new, |at| at.to_string()),
            aid: saved.or_else(|| device_id(d)),
            // One known by its name: that name, whatever it answers by now.
            name: model::display_name(
                self.names
                    .get(id)
                    .filter(|n| !n.is_empty())
                    .unwrap_or(&d.shown_name()),
            ),
            conn: 0,
        })
    }

    /// [`Control::replaces`] in the caller's hold of the lock.
    fn replaces(&self, shown: &Shown) -> Option<Shown> {
        let id = shown.id.as_str();
        // One of the person's own that says no ID: always, whatever either has; a name is
        // no proof.
        let another = match self.who.get(id) {
            Some(saved) => Some(saved.aid) != shown.aid,
            None => self.found.is_own(id) || self.names.contains_key(id),
        };
        another.then(|| self.saved_as(id)).flatten()
    }

    /// Whether the device the person read about is the one there now; else what is said.
    ///
    /// **An address is not a device.** With a device ID on both sides, the ID decides. Where
    /// either says none, it is the one only while it is reachable now and answers by the very
    /// name shown, which nothing heard of it there (the phone's browser, an engine's list, the
    /// name saved) contradicts; a new ID, a missing one or another name is another device.
    fn still(&self, shown: &Shown) -> Result<(), CoreError> {
        let now = self.shown_now(&shown.id).ok_or(CoreError::NotFound)?;
        if now.at != shown.at {
            return Err(changed_since(shown, &now.name));
        }
        match (shown.aid, now.aid) {
            (Some(a), Some(b)) if a == b => Ok(()),
            (Some(_), Some(_)) => Err(changed_since(shown, &now.name)),
            (None, None) if shown.conn == 0 || self.conns.get(&shown.id) != Some(&shown.conn) => {
                Err(read_again(shown))
            }
            (None, None) if now.name != shown.name => Err(another_here(shown, &now.name)),
            (None, None) => Ok(()),
            _ => Err(another_here(shown, &now.name)),
        }
    }

    /// [`Inner::still`] for a device that says no device ID: nothing tells it from another
    /// at its address, so only what the person read when who answers there was asked just now
    /// (`asked`), given back as it was read.
    /// The person said yes to changes on device `id`, as `shown` (checked): for its connection.
    fn allow_in(&mut self, id: &str, shown: &Shown) {
        let consent = Consent {
            conn: shown.conn,
            name: shown.name.clone(),
            aid: shown.aid,
            on: self.reach_now(),
        };
        self.consent.insert(id.to_string(), consent);
    }

    /// The act the person said yes to on device `id` (as `shown`) opens its connection anew:
    /// the yes holds on that one if it opens at once, by the same name, on this network.
    fn carry(&mut self, id: &str, shown: &Shown) {
        let carried = Carried {
            name: shown.name.clone(),
            address: shown.at.clone(),
            on: self.reach_now(),
            at: Instant::now(),
        };
        self.carried.insert(id.to_string(), carried);
    }

    /// Device `id`'s new connection, which says no device ID and `name`: a yes carried to it
    /// holds there if it is fresh, by that name, on the network it was given on. Either way it
    /// is used up.
    fn take_carried(&mut self, id: &str, name: &str) {
        let Some(c) = self.carried.remove(id) else {
            return;
        };
        let Some(&conn) = self.conns.get(id) else {
            return;
        };
        let same = model::display_name(&c.name) == model::display_name(name);
        let there = self
            .address_of(id)
            .is_some_and(|at| at.to_string() == c.address);
        if same && there && c.at.elapsed() < CARRIED_FOR && c.on == self.reach_now() {
            let consent = Consent {
                conn,
                name: model::display_name(name),
                aid: None,
                on: c.on,
            };
            self.consent.insert(id.to_string(), consent);
        }
    }

    /// Whether device `id`, one of the person's own, answers for the first time: saved with no
    /// device ID and nothing heard of it (typed, or on a list from before IDs were kept).
    ///
    /// Answered once as itself (a session with it was taken, even one with a blank name and no
    /// ID, which leaves no name saved), it is no first answer: what answers now is another.
    fn first_answer(&self, id: &str) -> bool {
        let answered = self.known.as_ref().is_some_and(|k| {
            k.entries()
                .iter()
                .any(|e| e.id.eq_ignore_ascii_case(id) && e.answered.is_some())
        });
        !self.who.contains_key(id) && !self.names.contains_key(id) && !answered
    }

    /// What the phone may connect to now: the network a yes is given on.
    fn reach_now(&self) -> Reach {
        self.reach.as_ref().map_or_else(Reach::default, |r| r())
    }

    /// The refusal of a change to device `id` where that waits for the person's yes.
    fn yes_first(&self, id: &str) -> Option<&'static str> {
        let d = self.devices.iter().find(|d| d.id == id)?;
        self.needs_yes(id).then(|| match device_id(d) {
            Some(_) => YES_FIRST_NOT_YOURS,
            None => YES_FIRST,
        })
    }

    /// Whether changes to device `id` wait for the person's yes: it says no device ID and no
    /// yes holds for the connection up now, by the name it answers by now.
    fn needs_yes(&self, id: &str) -> bool {
        let Some(d) = self.devices.iter().find(|d| d.id == id) else {
            return false;
        };
        // Another answers here: refused as that, whatever the person says.
        if self.strangers.contains_key(id) {
            return false;
        }
        // Only the person's own, saying on this connection the very ID saved for it, is told
        // from another without asking: an ID said is no proof by itself.
        let saved = self.who.get(id).map(|w| w.aid);
        if self.found.is_own(id) && saved.is_some() && device_id(d) == saved {
            return false;
        }
        let Some(now) = self.shown_now(id) else {
            return false;
        };
        let now = Consent {
            conn: now.conn,
            name: now.name,
            aid: now.aid,
            on: self.reach_now(),
        };
        self.consent.get(id) != Some(&now)
    }

    /// Device `id` said device ID `aid` during a session: one of the person's own saved with
    /// another ID, or with none, is another device answering here (never saved by itself), and
    /// that session ends.
    fn judge_again(&mut self, id: &str, aid: Option<[u8; 16]>, name: &str) {
        if !self.found.is_own(id) || self.who.get(id).map(|w| w.aid) == aid {
            return;
        }
        let who = aid.and_then(|aid| crate::known::Who::new(aid, name));
        let name = named(name, "it says no name");
        self.strangers
            .insert(id.to_string(), Stranger { who, name });
        self.consent.remove(id);
        if let Some(client) = self.clients.get(id) {
            client.close();
        }
        self.changed();
    }

    /// Where device `id` is: its address written out, or where its name last led.
    fn address_of(&self, id: &str) -> Option<SocketAddr> {
        anyway_route_core::reach::literal(id).or_else(|| self.at.get(id).copied())
    }

    /// Ends device `id`'s task and its connection.
    fn stop(&mut self, id: &str) {
        self.conns.remove(id);
        self.consent.remove(id);
        // A yes carried to its next connection goes too (an act that opens one carries after).
        self.carried.remove(id);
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
        self.at.remove(id);
        self.tried.remove(id);
        self.up.remove(id);
        self.devices.retain(|d| d.id != id);
        self.changed();
    }

    /// The list to write as task `number` of device `id` has reached it, before that is shown:
    /// only the person's own is saved, and only while its mirror is there. None: nothing to
    /// write.
    fn reached(&mut self, id: &str, number: u64) -> Option<crate::known::Note> {
        if !self.is_task(id, number) || !self.found.is_own(id) {
            return None;
        }
        let known = self.known.as_mut()?;
        let last = known.note(id);
        let answered = known.answered([id], unix_s());
        self.answering().or(answered).or(last)
    }

    /// Notes that the person's own that answer now do. The list to write, when one of them is
    /// not in the file to within the hour.
    fn answering(&mut self) -> Option<crate::known::Note> {
        let answer = |d: &&Device| d.reachable && self.found.is_own(&d.id);
        let ids = self.devices.iter().filter(answer).map(|d| d.id.as_str());
        self.known.as_mut()?.answered(ids, unix_s())
    }

    /// Whether it can be told from here, on `reach`, that device `d` is silent at `now`: its
    /// address is on a network the phone is on, a try to connect to it there was not answered,
    /// and a witness was up before that try and is still, [`WITNESS_AFTER`] later. A witness is
    /// another of the person's own on that network that answers as the device it is saved as:
    /// a stranger would answer at any site numbered alike. So a whole site that is out of
    /// reach, has just failed or was not tried yet is never taken for silent.
    fn silent_from_here(&self, d: &Device, reach: &Reach, now: Instant) -> bool {
        let address = |id: &str| anyway_route_core::reach::literal(id).map(|at| at.ip());
        let (Some(ip), Some(tries)) = (address(&d.id), self.tried.get(&d.id)) else {
            // A name may lead somewhere else today: it cannot be told.
            return false;
        };
        if self.tried_on.as_ref() != Some(reach) {
            // The phone has just moved: the tries are of the network before.
            return false;
        }
        let ip = ip.to_canonical();
        let net = reach
            .own
            .iter()
            .find(|(own, bits)| same_net(*own, ip, *bits));
        let Some(&(own, bits)) = net.filter(|_| !d.reachable) else {
            return false;
        };
        // The latest that is old enough: whoever was up before an earlier one was before it.
        let old = |t: &&Instant| now.saturating_duration_since(**t) >= WITNESS_AFTER;
        let Some(tried) = tries.iter().rev().find(old) else {
            return false;
        };
        self.devices.iter().any(|other| {
            let at = self.address_of(&other.id).map(|at| at.ip().to_canonical());
            let saved = self.who.get(&other.id).map(|w| w.aid);
            other.reachable
                && self.found.is_own(&other.id)
                && saved.is_some()
                && saved == device_id(other)
                && at.is_some_and(|at| at != ip && same_net(own, at, bits))
                && self.up.get(&other.id).is_some_and(|since| since <= tried)
        })
    }

    /// Whether the time noted for device `id` is later than now: by a clock that was ahead,
    /// and so before the person read it, for an answer since would be noted by this one.
    fn ahead(&self, id: &str) -> bool {
        let entries = self.known.iter().flat_map(|k| k.entries());
        let mut own = entries.filter(|e| e.id.eq_ignore_ascii_case(id));
        let now = unix_s();
        own.any(|e| e.answered.is_some_and(|at| given(at, now) != at))
    }

    /// Those of the person's own that do not answer now ([`Control::silent`]).
    fn silent(&self, reach: &Reach, now: Instant) -> Silent {
        let mut out = Silent::default();
        let Some(known) = self.known.as_ref() else {
            return out;
        };
        let clock = unix_s();
        out.noted_since = given(known.noted_since(), clock);
        let when: BTreeMap<String, u64> = known
            .entries()
            .iter()
            .filter_map(|e| Some((e.id.to_ascii_lowercase(), e.answered?)))
            .collect();
        for d in &self.devices {
            if d.reachable || !self.found.is_own(&d.id) {
                continue;
            }
            let Some(shown) = self.saved_as(&d.id) else {
                continue;
            };
            let at = when.get(&d.id.to_ascii_lowercase());
            let at = at.map(|at| given(*at, clock));
            let list = match at {
                _ if !self.silent_from_here(d, reach, now) => &mut out.cannot_tell,
                Some(_) => &mut out.silent,
                None => &mut out.not_noted,
            };
            list.push((shown, at));
        }
        for list in [&mut out.silent, &mut out.not_noted, &mut out.cannot_tell] {
            list.sort_by(|a, b| (a.1, &a.0.name, &a.0.id).cmp(&(b.1, &b.0.name, &b.0.id)));
        }
        out
    }
}

/// The person's own devices that do not answer now, each as it is saved, with when it last did
/// in seconds since 1970, never later than now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Silent {
    /// Tried from here in vain while another of the person's own on the same network answered:
    /// the longest silent first. Only these can be picked together ([`Control::forget_silent`]).
    pub silent: Vec<(Shown, Option<u64>)>,
    /// Likewise, but no answer was ever noted.
    pub not_noted: Vec<(Shown, Option<u64>)>,
    /// All others: out of the phone's reach, not tried yet, or known by a name.
    pub cannot_tell: Vec<(Shown, Option<u64>)>,
    /// Since when answers are noted.
    pub noted_since: u64,
}

/// Whether two addresses share their first `bits` bits. Never for a prefix of 0.
fn same_net(a: std::net::IpAddr, b: std::net::IpAddr, bits: u8) -> bool {
    use std::net::IpAddr::{V4, V6};
    let share = |a: u128, b: u128, width: u32| {
        let rest = width.checked_sub(u32::from(bits)).filter(|r| *r < width);
        rest.is_some_and(|rest| a >> rest == b >> rest)
    };
    match (a.to_canonical(), b.to_canonical()) {
        (V4(a), V4(b)) => share(u32::from(a).into(), u32::from(b).into(), 32),
        (V6(a), V6(b)) => share(a.into(), b.into(), 128),
        _ => false,
    }
}

/// The mirrors of every device the phone knows.
#[derive(Clone)]
pub struct Control {
    inner: Arc<Mutex<Inner>>,
    rt: Handle,
    changed: Arc<dyn Fn() + Send + Sync>,
    settings: Arc<Settings>,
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
        Control::with(rt, changed, Settings::default())
    }

    /// [`Control::new`], set as `settings` says.
    pub fn with(rt: Handle, changed: Arc<dyn Fn() + Send + Sync>, settings: Settings) -> Control {
        let mut inner = Inner::default();
        inner.found.most = Some(settings.found_most);
        inner.found.anyway = settings.anyway_first.then(BTreeSet::new);
        Control {
            inner: Arc::new(Mutex::new(inner)),
            rt,
            changed,
            settings: Arc::new(settings),
        }
    }

    /// From now on no connection is made to anything but loopback, whoever's the device is
    /// and whatever its name is looked up to (a core held to loopback: `CoreConfig::loopback_only`).
    pub fn hold_to_loopback(&self) {
        lock(&self.inner).loopback_only = true;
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
        Control::new(rt, changed).remember(known, reach)
    }

    /// [`Control::remembering`], of one made before.
    pub fn remember(self, known: crate::known::Known, reach: ReachNow) -> Control {
        let entries = known.entries().to_vec();
        let control = self;
        {
            let mut inner = lock(&control.inner);
            inner.known = Some(known);
            inner.reach = Some(reach);
            for e in entries {
                if e.own {
                    inner.found.own.insert(e.id.clone());
                }
                let name = e.who.as_ref().map(|w| w.name.clone()).or(e.name.clone());
                let name = name.unwrap_or_default();
                if e.own && e.who.is_none() {
                    inner.names.extend(e.name.map(|n| (e.id.clone(), n)));
                }
                inner.who.extend(e.who.map(|who| (e.id.clone(), who)));
                control.mirror(&mut inner, e.id, name);
            }
            inner.watch = Some(control.rt.spawn(watch_network(control.clone())));
        }
        (control.changed)();
        control
    }

    /// Every mirror there is, as it stands: what the core itself plans and plays from. The
    /// screens have [`Control::snapshot`].
    pub fn mirrors(&self) -> Vec<Device> {
        lock(&self.inner).devices.clone()
    }

    /// The devices that are connected and do not answer, by id: what [`Control::snapshot`] has of
    /// them is of then.
    pub fn old(&self) -> BTreeMap<String, Old> {
        lock(&self.inner).old.clone()
    }

    /// The app went to the background, where no device is asked anything for the sake of asking;
    /// or it is on show again, and each is asked at once.
    pub fn set_background(&self, background: bool) {
        let mut inner = lock(&self.inner);
        let back = std::mem::replace(&mut inner.background, background) && !background;
        for link in inner.clients.values() {
            link.talk(|t| back.then(|| t.wants()));
        }
    }

    /// Task `number` of device `id` found that it does not answer on its connection `conn`, or
    /// does. False when the task is the device's no more, or that connection has gone: what was
    /// found of it says nothing of the next.
    fn set_old(&self, id: &str, number: u64, conn: u64, old: Option<Old>) -> bool {
        {
            let mut inner = lock(&self.inner);
            if !inner.is_task(id, number) || inner.conns.get(id) != Some(&conn) {
                return false;
            }
            match old {
                Some(old) => inner.old.insert(id.to_string(), old),
                None => inner.old.remove(id),
            };
        }
        (self.changed)();
        true
    }

    /// The app's own browser hears Anyway devices at `ids` now ([`Settings::anyway_first`]).
    pub fn hears_anyway(&self, ids: BTreeSet<String>) {
        lock(&self.inner).said_anyway = ids;
    }

    /// What there is to watch: every device shown that is an engine, and what the person added
    /// whatever it is ([`Watched::engine`]). Read under one lock, no mirror cloned: asked for at
    /// every change.
    pub fn engines(&self) -> Vec<Watched> {
        let mut inner = lock(&self.inner);
        let view = inner.view();
        let by_id: BTreeMap<&str, &Device> =
            inner.devices.iter().map(|d| (d.id.as_str(), d)).collect();
        let shown = view.shown.iter().filter_map(|id| by_id.get(id.as_str()));
        shown
            .filter(|d| d.engine == Some(true) || inner.found.is_own(&d.id))
            .map(|d| inner.watched(d))
            .collect()
    }

    /// Holds on to engine `id`'s mirror, and so to the session a send to the phone lives in,
    /// for as long as what is given back is kept.
    pub fn hold(&self, id: &str) -> Hold {
        *lock(&self.inner).holds.entry(id.to_string()).or_default() += 1;
        Hold(Some((self.clone(), id.to_string())))
    }

    /// What is to be said on device `id`'s own row, one a line: why it is not saved, and which
    /// device it says it is the same as. None when there is nothing. It is looked up in what
    /// one pass over the list worked out, so it may be asked for each row.
    pub fn note_of(&self, id: &str) -> Option<String> {
        let view = lock(&self.inner).view();
        view.said.get(id).map(|lines| lines.join("\n"))
    }

    /// The mirror of every device shown, as it stands: a found one only once it has answered,
    /// so that those that take turns ([`FOUND_AT_ONE`]) move no row; they are only counted
    /// ([`Control::found_note`]). One that answered stays until it is dropped.
    pub fn snapshot(&self) -> Vec<Device> {
        self.snapshot_and_twins().0
    }

    /// [`Control::snapshot`], and by id the device ID of each that does not keep it there.
    pub(crate) fn snapshot_and_twins(&self) -> (Vec<Device>, BTreeMap<String, [u8; 16]>) {
        let (view, mut all) = {
            let mut inner = lock(&self.inner);
            (inner.view(), inner.devices.clone())
        };
        let place: BTreeMap<&str, usize> = view.shown.iter().map(String::as_str).zip(0..).collect();
        all.retain(|d| place.contains_key(d.id.as_str()));
        all.sort_by_key(|d| place.get(d.id.as_str()).copied());
        // A device ID that two of them say tells neither from the other: only the first keeps
        // it, or the screens would take them for one ([`model::rows`]).
        let mut twins = BTreeMap::new();
        for d in all.iter_mut().filter(|d| view.repeats.contains(&d.id)) {
            if let Some(info) = &mut d.info {
                twins.insert(d.id.clone(), std::mem::take(&mut info.aid));
            }
        }
        (all, twins)
    }

    /// When what is shown of device `id` was good last, by the steady clock: as it last answered,
    /// and whatever changed was read. None: it is not connected.
    #[cfg(feature = "listen")]
    pub(crate) fn good(&self, id: &str) -> Option<u64> {
        let inner = lock(&self.inner);
        Some(inner.clients.get(id)?.good())
    }

    /// The lines to show under the devices, one a line: how many were found that are not shown
    /// (they have not answered, or wait for their turn to be tried), and how many the person
    /// added that could not be saved. None when there is neither.
    pub fn found_note(&self) -> Option<String> {
        lock(&self.inner).note(Instant::now())
    }
    /// Whether the phone may connect to device `id` now: the person's own always, any other
    /// (found, dropped a moment ago, never heard of) only by the rule for found devices, on
    /// the network the phone is on now.
    fn may_connect(&self, id: &str) -> bool {
        lock(&self.inner).found.is_own(id) || takes_found(&self.reach(), id)
    }

    /// Each device mirrored: whose it is, and whether the rule keeps it away now (not the
    /// person's, not reached, and not on a network the phone is on).
    pub fn trust(&self) -> Vec<(String, bool, bool)> {
        let reach = self.reach();
        let inner = lock(&self.inner);
        let devices = inner.devices.iter();
        devices
            .map(|d| {
                let own = inner.found.is_own(&d.id);
                (
                    d.id.clone(),
                    own,
                    !own && !d.reachable && !takes_found(&reach, &d.id),
                )
            })
            .collect()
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
        let Some(at) = anyway_route_core::reach::literal(&key(host, port)) else {
            return;
        };
        // Not even kept in mind where the rule refuses it: the app says it again.
        if !self.reach().takes_found(at) {
            return;
        }
        let moved = {
            let mut guard = lock(&self.inner);
            let inner = &mut *guard;
            let now = Instant::now();
            heard_as_named(&mut inner.devices, &inner.found, &at.to_string(), &name);
            inner.found.hear(at, name, now);
            self.look(inner, now)
        };
        if moved {
            (self.changed)();
        }
    }

    /// Judges what the engines list and the phone hears now ([`Found::judge`]), and drops and
    /// starts mirrors as judged, all in the caller's hold of the lock: no mirror is ever there
    /// whose entry is gone, nor the other way round. Whether there is something new to see: not
    /// when only devices that are not shown took turns.
    fn look(&self, inner: &mut Inner, now: Instant) -> bool {
        for (id, place) in &mut inner.found.places {
            place.connected = inner.clients.contains_key(id);
        }
        inner.found.held = inner.holds.keys().cloned().collect();
        let answers = inner.devices.iter().filter(|d| d.reachable);
        let own = answers.filter(|d| inner.found.is_own(&d.id));
        let owned = own.filter_map(|d| Some((inner.address_of(&d.id)?.to_string(), d)));
        let others: BTreeMap<&str, &Device> =
            inner.devices.iter().map(|d| (d.id.as_str(), d)).collect();
        let another = |at: &str, own: &Device| others.get(at).is_some_and(|d| another_id(own, d));
        let owned = owned.filter(|(at, own)| !another(at, own));
        let owned = owned.map(|(at, _)| at).collect();
        inner.found.owned = owned;
        let listed = listed_now(&inner.devices);
        if inner.found.anyway.is_some() {
            inner.found.anyway = Some(anyways_now(&inner.devices, &inner.said_anyway));
        }
        // The name the phone's own browser heard is kept over an engine's.
        for (address, name) in &listed {
            let heard = inner.found.nearby.get(address);
            if !heard.is_some_and(|(n, _)| !n.is_empty()) {
                heard_as_named(&mut inner.devices, &inner.found, address, name);
            }
        }
        let reach = inner.reach.clone();
        let reach = || reach.as_ref().map_or_else(Reach::default, |r| r());
        let (add, drop) = inner.found.judge(&listed, &inner.devices, &reach, now);
        for id in drop {
            inner.drop_mirror(&id);
        }
        for (address, name) in add {
            self.mirror(inner, address, name);
        }
        inner.changed();
        let seen = (inner.view().shown.clone(), inner.note(now));
        let news = seen != inner.seen;
        inner.seen = seen;
        news
    }

    /// Starts mirroring `host:port`, a device the person chose (typed; never
    /// one only heard, listed or searched for: [`Control::found_nearby`]). It is their own from
    /// now on: saved before this returns, whether or not it answers and by the name they typed
    /// (looked up again at each connection), and kept until they forget it
    /// ([`Control::forget`]). One mirrored already that was not theirs and does not answer is
    /// tried again at once.
    /// What the app says of it: one saved with no device ID is seen and listened to; changes
    /// there wait for the person's yes ([`ADDED_ASKS`]).
    pub fn add_address(&self, host: &str, port: u16) -> Option<String> {
        let id = self.add(&key(host.trim(), port));
        let inner = lock(&self.inner);
        (!inner.who.contains_key(&id)).then(|| ADDED_ASKS.to_string())
    }

    /// Whether device `id` may be forgotten in the app: any mirrored that is not only found
    /// (one kept from an earlier version's list too).
    pub fn can_forget(&self, id: &str) -> bool {
        let inner = lock(&self.inner);
        inner.devices.iter().any(|d| d.id == id) && !inner.found.places.contains_key(id)
    }

    /// The device saved at `shown`'s place that pairing with `shown` would replace: another
    /// device ID (or one where `shown` says none). None when none is saved there, or the same.
    /// One saved with no device ID, known by its name, is replaced by one that says an ID or
    /// goes by another name.
    pub fn replaces(&self, shown: &Shown) -> Option<Shown> {
        lock(&self.inner).replaces(shown)
    }

    /// As [`Control::add_address`], for `id` (`host:port`). The id it has here: an address in
    /// its usual form, and a name as it was typed first.
    pub fn add(&self, id: &str) -> String {
        self.add_who(id, None)
    }

    /// [`Control::add`], for a device that has said which it is.
    fn add_who(&self, id: &str, who: Option<crate::known::Who>) -> String {
        match self.add_who_if(id, who, None) {
            Ok(id) | Err((id, _)) => id,
        }
    }

    /// [`Control::add_who`], only when the device is still `shown` (the one the person read
    /// about), judged in the same hold of the lock as it is added: else nothing is done.
    fn add_who_if(
        &self,
        id: &str,
        who: Option<crate::known::Who>,
        shown: Option<&Shown>,
    ) -> Result<String, (String, CoreError)> {
        let literal = anyway_route_core::reach::literal(id);
        let mut id = literal.map_or_else(|| id.to_string(), |at| at.to_string());
        let note = {
            let mut guard = lock(&self.inner);
            if let Some(shown) = shown {
                guard.still(shown).map_err(|e| (id.clone(), e))?;
            }
            self.add_in(&mut guard, &mut id, who)
        };
        if let Some(note) = note {
            note.write();
        }
        (self.changed)();
        Ok(id)
    }

    /// [`Control::add_who`] in the caller's hold of the lock, for `id` in its usual form (made
    /// the form it is listed by): the list to write.
    fn add_in(
        &self,
        inner: &mut Inner,
        id: &mut String,
        who: Option<crate::known::Who>,
    ) -> Option<crate::known::Note> {
        {
            let same = |d: &&Device| d.id.eq_ignore_ascii_case(id);
            if let Some(d) = inner.devices.iter().find(same) {
                *id = d.id.clone();
            }
            let id = id.clone();
            inner.changed();
            let not_theirs = inner.found.taken_over(&id);
            let mut read = None;
            match inner.devices.iter().find(|d| d.id == id) {
                None => self.mirror(inner, id.clone(), String::new()),
                Some(d) if !d.reachable && not_theirs => {
                    inner.stop(&id);
                    self.start_task(inner, id.clone());
                }
                // Connected already: it has said which device it is.
                Some(d) if d.reachable => {
                    read = device_id(d).and_then(|aid| crate::known::Who::new(aid, &d.name));
                }
                Some(_) => {}
            }
            let who = who.or(read).filter(|_| !inner.who.contains_key(&id));
            if let Some(who) = &who {
                inner.who.insert(id.clone(), who.clone());
            }
            let known = inner.known.as_mut();
            known.and_then(|k| {
                let note = k.note(&id);
                who.and_then(|who| k.is(&id, Some(who))).or(note)
            })
        }
    }

    /// The person said yes to changes on device `shown`, one that says no device ID, as read
    /// with [`Control::shown_now`]: for the connection it was read on, until it ends.
    ///
    /// One found that says a device ID (not the person's own) is allowed likewise: for this
    /// connection, by this ID and name.
    pub fn allow_changes(&self, shown: &Shown) -> Result<(), CoreError> {
        let mut inner = lock(&self.inner);
        if !inner.needs_yes(&shown.id) {
            return Ok(());
        }
        inner.still(shown)?;
        if shown.aid.is_some() && inner.conns.get(&shown.id) != Some(&shown.conn) {
            return Err(read_again(shown));
        }
        inner.allow_in(&shown.id, shown);
        Ok(())
    }

    /// Why nothing may be changed on device `id` before the person's yes; None: it may.
    #[cfg(feature = "listen")]
    pub(crate) fn yes_first(&self, id: &str) -> Option<&'static str> {
        lock(&self.inner).yes_first(id)
    }

    /// Whether changes to device `id` wait for the person's yes on this connection
    /// ([`Control::allow_changes`]).
    pub fn needs_yes(&self, id: &str) -> bool {
        lock(&self.inner).needs_yes(id)
    }

    /// Device `id` as the person reads about it now, for the act they are asked about.
    pub fn shown_now(&self, id: &str) -> Option<Shown> {
        lock(&self.inner).shown_now(id)
    }

    /// Device `id` as it is saved, for the person to read about before they forget it.
    pub fn saved_as(&self, id: &str) -> Option<Shown> {
        lock(&self.inner).saved_as(id)
    }

    /// The person makes the device they read about, one found, their own: saved, with which
    /// device it is, and kept on any network ([`Control::add_address`]). Refused when it has
    /// changed since.
    ///
    /// One that says no device ID: only as read on the connection up now, by the very name
    /// shown and still with no ID. The yes is for that connection: changes there are allowed
    /// until it ends. Its name is saved, for showing only.
    pub fn add_shown(&self, shown: &Shown) -> Result<(), CoreError> {
        let who = shown
            .aid
            .and_then(|aid| crate::known::Who::new(aid, &shown.name));
        let id = self
            .add_who_if(&shown.id, who, Some(shown))
            .map_err(|(_, e)| e)?;
        if shown.aid.is_none() {
            let mut inner = lock(&self.inner);
            Inner::allow_in(&mut inner, &id, shown);
            drop(inner);
            self.name_it(&id, &shown.name);
        }
        Ok(())
    }

    /// Device `id`, one of the person's own that says no device ID, is told by `name` from now
    /// on, saved beside it. Nothing for a blank name, or one that says an ID.
    fn name_it(&self, id: &str, name: &str) {
        let note = Self::name_in(&mut lock(&self.inner), id, name);
        if let Some(note) = note {
            note.write();
        }
    }

    /// [`Control::name_it`] in the caller's hold of the lock: the list to write.
    fn name_in(inner: &mut Inner, id: &str, name: &str) -> Option<crate::known::Note> {
        let name = crate::known::kept_name(name);
        if name.is_empty() || inner.who.contains_key(id) || !inner.found.is_own(id) {
            return None;
        }
        inner.names.insert(id.to_string(), name.clone());
        inner.known.as_mut().and_then(|k| k.named(id, &name))
    }

    /// The person paired with the engine they read about ([`who_is_at`]), which was asked again
    /// just now: `now` is what it said.
    pub fn pair_shown(
        &self,
        shown: &Shown,
        now: Option<Shown>,
        replaces: Option<&Shown>,
    ) -> Result<String, CoreError> {
        let now = now.ok_or(CoreError::Unreachable)?;
        if now.at != shown.at {
            return Err(changed_since(shown, &now.name));
        }
        match (shown.aid, now.aid) {
            (Some(a), Some(b)) if a != b => return Err(changed_since(shown, &now.name)),
            (Some(_), Some(_)) => {}
            // As it answered when it was asked and shown, no name too.
            (None, None) if now.name != shown.name => {
                return Err(another_here(shown, &now.name));
            }
            (None, None) => {}
            _ => return Err(another_here(shown, &now.name)),
        }
        let who = now
            .aid
            .and_then(|aid| crate::known::Who::new(aid, &now.name));
        let literal = anyway_route_core::reach::literal(&shown.id);
        let mut id = literal.map_or_else(|| shown.id.clone(), |at| at.to_string());
        // Judged and done in one hold of the lock: nothing is saved there in between.
        let note = {
            let mut guard = lock(&self.inner);
            let inner = &mut *guard;
            let same = |d: &&Device| d.id.eq_ignore_ascii_case(&id);
            if let Some(d) = inner.devices.iter().find(same) {
                id = d.id.clone();
            }
            // Another saved there: only on the person's word, with both names before them.
            let here = Shown {
                id: id.clone(),
                ..now.clone()
            };
            let replaced = inner.replaces(&here);
            if let Some(saved) = &replaced {
                let read = |r: &Shown| (r.id.clone(), r.aid, r.name.clone());
                if replaces.map(read) != Some(read(saved)) {
                    return Err(saved_here(saved, &now));
                }
            }
            let mut note = self.add_in(inner, &mut id, who.clone());
            // Where another was saved, this one takes its place: the person read who it is.
            if replaced.is_some() {
                note = self
                    .is_from_now_on(inner, &id, who, now.name.clone())
                    .or(note);
            }
            if now.aid.is_none() {
                note = Self::name_in(inner, &id, &now.name).or(note);
                // The person said Connect to who answered there: changes are allowed on the
                // connection up now, if it answers by that name, and on the one about to open.
                let here = Shown {
                    id: id.clone(),
                    ..now.clone()
                };
                // Connected already: the yes counts for that connection only if it is the very one
                // the question showed (`shown.conn`, taken when it was raised). No connection
                // opens for the act then, so nothing is carried.
                match inner.shown_now(&id).filter(|m| m.conn != 0) {
                    Some(mirror) => {
                        let same = mirror.aid.is_none()
                            && mirror.conn == shown.conn
                            && model::display_name(&mirror.name) == model::display_name(&now.name);
                        if same {
                            inner.allow_in(&id, &mirror);
                        }
                    }
                    None => inner.carry(&id, &here),
                }
            }
            note
        };
        if let Some(note) = note {
            note.write();
        }
        (self.changed)();
        Ok(id)
    }

    /// Device `id` is the person's no more: not saved and not mirrored, unless it is found
    /// again ([`Control::found_nearby`], or an engine's list). NotFound when there is no such
    /// device; refused for one only found, which is not the person's to forget. This version
    /// keeps no keys for a device; one that does forgets them here.
    /// Refused too when another device is saved there than the one the person read about
    /// ([`Control::saved_as`]); where it answers makes no difference.
    pub fn forget(&self, shown: &Shown) -> Result<(), CoreError> {
        let note = Self::forget_in(&mut lock(&self.inner), shown)?;
        if let Some(note) = note {
            note.write();
        }
        (self.changed)();
        Ok(())
    }

    /// [`Control::forget`] in the caller's hold of the lock: the list to write.
    fn forget_in(
        inner: &mut Inner,
        shown: &Shown,
    ) -> Result<Option<crate::known::Note>, CoreError> {
        let id = shown.id.as_str();
        if inner.found.places.contains_key(id) {
            return Err(CoreError::refused(
                "it was found on the network and is not saved: it leaves the list by itself",
            ));
        }
        if !inner.devices.iter().any(|d| d.id == id) {
            return Err(CoreError::NotFound);
        }
        let saved = inner.saved_as(id).ok_or(CoreError::NotFound)?;
        if shown.aid != saved.aid {
            return Err(changed_since(shown, &saved.name));
        }
        inner.found.own.remove(id);
        inner.who.remove(id);
        inner.names.remove(id);
        inner.strangers.remove(id);
        inner.drop_mirror(id);
        let mut note = inner.known.as_mut().and_then(|k| k.forget(id));
        // One added while the list was full has room now.
        for own in &inner.found.own {
            let known = inner.known.as_mut().filter(|k| !k.keeps(own));
            note = known.and_then(|k| k.note(own)).or(note);
        }
        inner.changed();
        Ok(note)
    }

    /// Starts mirroring device `id`, in the caller's hold of the lock; nothing when it is.
    fn mirror(&self, inner: &mut Inner, id: String, found_name: String) {
        if inner.devices.iter().any(|d| d.id == id) {
            return;
        }
        inner.changed();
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

    /// Whether what answers task `number` at `id` is the device that is to be there: `who` it
    /// says it is, and `name` it. For one of the person's own that is the one that answered
    /// first; another is noted ([`Control::other`]) and left alone. One found is whatever it is.
    fn is_the_one(
        &self,
        id: &str,
        number: u64,
        who: Option<crate::known::Who>,
        name: &str,
    ) -> bool {
        let (is, note) = {
            let mut guard = lock(&self.inner);
            let inner = &mut *guard;
            if !inner.is_task(id, number) || !inner.found.is_own(id) {
                return inner.is_task(id, number);
            }
            let is = match (inner.who.get(id), &who) {
                (Some(was), Some(now)) => was.aid == now.aid,
                // It says no ID (another make of device, say), where one that did was.
                (Some(_), None) => false,
                // Saved with no ID: an ID now is another device, never saved by itself.
                (None, Some(_)) => false,
                // Seen and listened to, whatever its name: changes wait for a yes on this
                // connection ([`Inner::needs_yes`]).
                (None, None) => true,
            };
            if is {
                inner.strangers.remove(id);
                if let Some(who) = &who {
                    inner.names.remove(id);
                    inner.who.insert(id.to_string(), who.clone());
                } else {
                    inner.take_carried(id, name);
                }
            } else {
                let name = named(name, "it says no name");
                inner.strangers.insert(
                    id.to_string(),
                    Stranger {
                        who: who.clone(),
                        name,
                    },
                );
            }
            inner.changed();
            let known = inner.known.as_mut().filter(|_| is && who.is_some());
            (is, known.and_then(|k| k.is(id, who)))
        };
        if let Some(note) = note {
            note.write();
        }
        is
    }

    /// Device `id`, one of the person's own, is another from now on, by their word: `who`, called
    /// `name`. The list to write.
    fn is_from_now_on(
        &self,
        inner: &mut Inner,
        id: &str,
        who: Option<crate::known::Who>,
        name: String,
    ) -> Option<crate::known::Note> {
        inner.strangers.remove(id);
        inner.names.remove(id);
        match &who {
            Some(who) => inner.who.insert(id.to_string(), who.clone()),
            None => inner.who.remove(id),
        };
        // Nothing of what the one before it said is left on its row.
        inner.stop(id);
        if let Some(d) = inner.devices.iter_mut().find(|d| d.id == id) {
            *d = Device {
                id: id.to_string(),
                found_name: name,
                ..Device::default()
            };
        }
        inner.changed();
        self.start_task(inner, id.to_string());
        inner.known.as_mut().and_then(|k| k.is(id, who))
    }

    /// [`Control::is_from_now_on`] on the connection up now, which goes on: nothing of the one
    /// before is left on the row, and what answers is asked again ([`Inner::used`]).
    fn taken_as(
        inner: &mut Inner,
        id: &str,
        who: Option<crate::known::Who>,
        name: String,
    ) -> Option<crate::known::Note> {
        inner.strangers.remove(id);
        inner.names.remove(id);
        match &who {
            Some(who) => inner.who.insert(id.to_string(), who.clone()),
            None => inner.who.remove(id),
        };
        inner.consent.remove(id);
        inner.carried.remove(id);
        if let Some(d) = inner.devices.iter_mut().find(|d| d.id == id) {
            *d = Device {
                id: id.to_string(),
                found_name: name,
                ..Device::default()
            };
        }
        inner.changed();
        inner.known.as_mut().and_then(|k| k.is(id, who))
    }

    /// The name of the other device that answers now where `id`, one of the person's own, did,
    /// and the name of the one that did; None when none does.
    pub fn other(&self, id: &str) -> Option<(String, String)> {
        let inner = lock(&self.inner);
        let other = inner.strangers.get(id)?;
        let d = inner.devices.iter().find(|d| d.id == id)?;
        Some((other.name.clone(), model::display_name(&d.shown_name())))
    }

    /// The person says that the other device that answers at `id` ([`Control::other`]) is the
    /// one they mean from now on: the one they read about ([`Control::shown_now`]). NotFound
    /// when no other answers there; refused when it is a third by now.
    pub fn use_this(&self, shown: &Shown) -> Result<(), CoreError> {
        let id = shown.id.as_str();
        let note = {
            let mut guard = lock(&self.inner);
            let inner = &mut *guard;
            if !inner.strangers.contains_key(id) {
                return Err(CoreError::NotFound);
            }
            inner.still(shown)?;
            let other = inner.strangers.remove(id).ok_or(CoreError::NotFound)?;
            let no_id = other.who.is_none();
            let note = if inner.conns.contains_key(id) {
                // Its connection is up, kept: it goes on as the person's, and their yes holds
                // on it (the one they read, checked above).
                let note = Self::taken_as(inner, id, other.who, other.name);
                if no_id {
                    inner.allow_in(id, shown);
                }
                inner.used.notify_waiters();
                note
            } else {
                // No connection to go on with: one opens anew (a device ID decides there).
                self.is_from_now_on(inner, id, other.who, other.name)
            };
            if no_id {
                Self::name_in(inner, id, &shown.name).or(note)
            } else {
                note
            }
        };
        if let Some(note) = note {
            note.write();
        }
        (self.changed)();
        Ok(())
    }

    /// Task `number` of device `id` has no connection: the mirror is off. False, and nothing
    /// changed, when the task is the device's no more: another's connection is not its to end.
    fn lost(&self, id: &str, number: u64) -> bool {
        let note = {
            let mut guard = lock(&self.inner);
            let inner = &mut *guard;
            if !inner.is_task(id, number) {
                return false;
            }
            // It answered until now.
            let note = inner.answering();
            let Some(d) = inner.devices.iter_mut().find(|d| d.id == id) else {
                return false;
            };
            let was = std::mem::replace(&mut d.reachable, false);
            // Who it said it was is of the connection that is gone; so is a yes carried to it.
            d.info = None;
            inner.old.remove(id);
            inner.carried.remove(id);
            inner.up.remove(id);
            inner.view = None;
            d.endpoints_stale = false;
            let now = Instant::now();
            if inner.found.due(was, now) {
                self.look(inner, now);
            }
            note
        };
        if let Some(note) = note {
            note.write();
        }
        (self.changed)();
        true
    }

    /// The person's own that do not answer now, and of which that can be told from here.
    pub fn silent(&self) -> Silent {
        let reach = self.reach();
        lock(&self.inner).silent(&reach, Instant::now())
    }

    /// [`Control::forget`] for several the person picked from [`Silent::silent`], each with the
    /// time they read, saved once. Each is judged again: one that answered since, is another
    /// than they read about, or of which it cannot be told from here any more, is kept. A line
    /// for each kept.
    pub fn forget_silent(&self, picked: &[(Shown, Option<u64>)]) -> Vec<String> {
        let mut kept = Vec::new();
        let reach = self.reach();
        let note = {
            let mut guard = lock(&self.inner);
            let inner = &mut *guard;
            let now = inner.silent(&reach, Instant::now());
            let mut note = None;
            for (shown, read) in picked {
                if !inner.devices.iter().any(|d| d.id == shown.id) {
                    continue; // It is gone already.
                }
                let silent = now.silent.iter().find(|(s, _)| s.id == shown.id);
                let why = match silent {
                    Some((_, at)) if at == read || inner.ahead(&shown.id) => {
                        match Self::forget_in(inner, shown) {
                            Ok(list) => {
                                note = list.or(note);
                                continue;
                            }
                            Err(why) => why.to_string(),
                        }
                    }
                    Some(_) => "it has answered since".to_string(),
                    None if inner
                        .devices
                        .iter()
                        .any(|d| d.id == shown.id && d.reachable) =>
                    {
                        "it answers again".to_string()
                    }
                    None => "from here it cannot be told whether it is silent".to_string(),
                };
                kept.push(format!("{} is kept: {why}", shown.name));
            }
            note
        };
        if let Some(note) = note {
            note.write();
        }
        (self.changed)();
        kept
    }

    /// Whether engine `id` has Dante lines, as last read.
    fn has_lines(&self, id: &str) -> bool {
        let inner = lock(&self.inner);
        let d = inner.devices.iter().find(|d| d.id == id);
        let lines = d.and_then(|d| d.dante.as_ref());
        lines.is_some_and(|l| !l.lines.is_empty())
    }

    /// Reads engine `id`'s endpoints, and its Dante lines where it has any, over `link` before a
    /// change to them is planned, and keeps what it finds. The endpoints are given back: the mirror is as new as that answer, or newer.
    async fn read_now(&self, id: &str, link: &Link) -> Result<Endpoints, CoreError> {
        let ticket = self.ticket(id);
        let has_lines = self.has_lines(id);
        let read = asked(link, answered(link, read_routes(link, has_lines)).await)?;
        let endpoints = read.transport.as_ref().map(|t| t.1.clone());
        let endpoints = endpoints.unwrap_or_default();
        self.apply_read(id, ticket, read, |d| d.endpoints_stale = false);
        Ok(endpoints)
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

    /// What a read with `ticket` found: its endpoints and Dante lines are kept only if newer than the mirror's
    /// (see the module); the rest of it, and `then`, always.
    fn apply_read(&self, id: &str, ticket: u64, mut read: Read, then: impl FnOnce(&mut Device)) {
        self.update_with_reads(id, |d, reads| {
            // Only one that has endpoints: else an older one that has them were refused for it.
            read.transport = read.transport.take().filter(|_| reads.keep(ticket));
            read.lines = read.lines.take().filter(|_| reads.keep_lines(ticket));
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
            let answered = d.reachable;
            let said = (d.engine, d.shown_name(), device_id(d));
            f(d, inner.reads.entry(id.to_string()).or_default());
            // One of the person's own that answers now may be one found too.
            let list_changed = d.devices_found != before || d.reachable != answered;
            if d.reachable != answered || (d.engine, d.shown_name(), device_id(d)) != said {
                inner.view = None;
            }
            // A device ID said anew in the session is judged again, as at its start.
            let (aid, name) = (device_id(d), d.name.clone());
            if aid.is_some() && aid != said.2 {
                inner.judge_again(id, aid, &name);
            }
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

    /// Runs `fut` on the core's runtime and waits for it: each of its steps has its own end.
    /// Called from a thread of the app's, never from the runtime's.
    fn block<T>(&self, fut: impl Future<Output = Result<T, CoreError>>) -> Result<T, CoreError> {
        self.rt.block_on(fut)
    }

    /// The engine `id`, its client and its write lock; or why a write cannot be made.
    fn engine(&self, id: &str) -> Result<(Link, Arc<tokio::sync::Mutex<()>>), CoreError> {
        self.engine_for(id, true)
    }

    /// [`Control::engine`]; `change` false for a read or the phone's own send to it (listening),
    /// which need no yes.
    fn engine_for(
        &self,
        id: &str,
        change: bool,
    ) -> Result<(Link, Arc<tokio::sync::Mutex<()>>), CoreError> {
        let (client, writing, _) = Self::engine_in(&lock(&self.inner), id, change)?;
        Ok((client, writing))
    }

    /// [`Control::engine_for`] in the caller's hold of the lock, with the connection the client
    /// is of: what is checked against it there is of that very client (after a reconnect, a
    /// call on it fails on the closed client, and never reaches what answers now).
    fn engine_in(
        inner: &Inner,
        id: &str,
        change: bool,
    ) -> Result<(Link, Arc<tokio::sync::Mutex<()>>, u64), CoreError> {
        let d = inner
            .devices
            .iter()
            .find(|d| d.id == id)
            .ok_or(CoreError::NotFound)?;
        if let Some(other) = inner.strangers.get(id) {
            return Err(CoreError::refused(other_line(
                other,
                d,
                inner.first_answer(id),
            )));
        }
        if d.engine == Some(false) {
            return Err(CoreError::refused("not an Anyway Route engine"));
        }
        let client = match (d.reachable, inner.clients.get(id)) {
            (true, Some(c)) => c.clone(),
            _ => return Err(CoreError::Unreachable),
        };
        let conn = inner.conns.get(id).copied().ok_or(CoreError::Unreachable)?;
        if let Some(why) = inner.yes_first(id).filter(|_| change) {
            return Err(CoreError::refused(why));
        }
        Ok((client, inner.writing[id].clone(), conn))
    }

    /// Reads engine `id`'s endpoints, plans with `plan` and carries it out (see the module).
    /// `plan` is given the devices as the phone held them before that read, which is what the
    /// person saw, and as they are now.
    pub fn write(
        &self,
        id: &str,
        plan: impl FnOnce(&[Device], &[Device]) -> Result<model::Plan, CoreError>,
    ) -> Result<(), CoreError> {
        self.not_dante(id, "a Dante device is patched in Dante Controller")?;
        let (client, writing) = self.engine(id)?;
        let this = self.clone();
        let id = id.to_string();
        // What to say where it takes longer than WRITE_MOST: dropped there, a change without an
        // answer ends its connection ([`change`]).
        let late = std::cell::RefCell::new(Err(CoreError::Unreachable));
        let write = async {
            let hears = client.hears();
            let seen = this.mirrors();
            let read = this.read_now(&id, &client).await?;
            let mut heard = Some(hears.mark());
            let mut somebody = false;
            let calls = plan(&seen, &this.mirrors())?.map_err(CoreError::refused)?;
            if calls.is_empty() {
                return Ok(());
            }
            this.write_begins(&id, |d| d.endpoints_stale = true);
            // Whatever ends the write, the mirror is not left stale: where its endpoints could
            // not be read back, the guard reads them again.
            let mut settle = Settle {
                control: this.clone(),
                id: id.clone(),
                client: client.clone(),
                armed: true,
            };
            let app: OcaMediaTransportApplicationProxy<Link> = client.object(objects::STREAMS);
            let mut outcome = Ok(());
            let touched = Touched::by(&calls, &read);
            for call in calls {
                let _ = late.replace(Err(CoreError::refused(UNANSWERED)));
                let made = match call {
                    model::Call::SetMap { id, map, .. } => {
                        let set = app.set_endpoint_channel_map(id, OcaMultiMap(map));
                        change(&client, UNANSWERED, set).await
                    }
                    model::Call::Add { endpoint } => {
                        let add = app.add_endpoint(endpoint, OcaMediaStreamEndpointState::Running);
                        change(&client, UNANSWERED, add).await.map(|_| ())
                    }
                    model::Call::Delete { id } => {
                        change(&client, UNANSWERED, app.delete_endpoint(id)).await
                    }
                    model::Call::Start { id } => {
                        let start =
                            app.apply_endpoint_command(id, OcaMediaStreamEndpointCommand::Start);
                        change(&client, UNANSWERED, start).await
                    }
                    model::Call::DanteRoute {
                        uid,
                        channel,
                        source,
                    } => {
                        let set = set_dante_route(&client, uid, channel, source);
                        change(&client, UNANSWERED, set).await
                    }
                };
                // What the engine said before it answered the first change was not of the phone's
                // doing, if it is other than what was read.
                if let Some(from) = heard.take() {
                    let lists = hears.since(from);
                    somebody = lists.iter().any(|list| touched.changed_in(list, &read));
                }
                if made.is_err() {
                    outcome = made;
                    break;
                }
            }
            if somebody && outcome.is_ok() {
                outcome = Err(CoreError::refused(words::SOMEBODY));
            }
            let _ = late.replace(outcome.clone());
            // What the engine holds now, whatever happened.
            let ticket = this.ticket(&id);
            let has_lines = this.has_lines(&id);
            if let Ok(read) = answered(&client, read_routes(&client, has_lines)).await {
                this.apply_read(&id, ticket, read, |d| d.endpoints_stale = false);
                settle.armed = false;
            }
            outcome
        };
        self.block(async {
            let _turn = turn(&writing, &client).await?;
            match tokio::time::timeout(WRITE_MOST, write).await {
                Ok(outcome) => outcome,
                Err(_) => {
                    let said = late.replace(Ok(()));
                    if said == Err(CoreError::Unreachable) {
                        client.silent();
                    }
                    said
                }
            }
        })
    }
}

/// The routing page's edits of an engine, by the calls it makes. Each waits its turn as a write
/// does, and reads the part it changed again before it ends, so the mirror shows the new value.
impl Control {
    /// The engine's name (the device manager's SetDeviceName).
    pub fn rename(&self, id: &str, name: &str) -> Result<(), CoreError> {
        if let Some(why) = model::label_problem(name) {
            return Err(CoreError::refused(why));
        }
        let name_set = name.to_string();
        let conn = self.conn_of(id);
        self.edit(id, name, Part::Manager, |client| async move {
            client
                .call(oca_device_manager::set_device_name(1, name_set))
                .await
        })?;
        // The name the app itself just wrote: a yes on this connection still holds by it.
        let mut inner = lock(&self.inner);
        let now = inner.shown_now(id);
        if let (Some(c), Some(now)) = (inner.consent.get_mut(id), now) {
            let written = now.name == model::display_name(name);
            if written && Some(c.conn) == conn && now.conn == c.conn {
                c.name = now.name;
            }
        }
        Ok(())
    }

    /// Where the engine is (the device manager's SetDeviceRole): `text` as the core reads a
    /// location (the page's `locationParse`), "" for none.
    pub fn set_location(&self, id: &str, text: &str) -> Result<(), CoreError> {
        let parsed = Location::parse(text).text();
        let role = parsed.clone();
        self.edit(id, &parsed, Part::Manager, |client| async move {
            client
                .call(oca_device_manager::set_device_role(1, role))
                .await
        })
    }

    /// Output (`output` true) or input `index`, from 1, named `name` (the transport object's
    /// SetPortName).
    pub fn name_port(
        &self,
        id: &str,
        output: bool,
        index: u16,
        name: &str,
    ) -> Result<(), CoreError> {
        let direction = if output {
            OcaIODirection::Output
        } else {
            OcaIODirection::Input
        };
        if let Some(why) = model::label_problem(name) {
            return Err(CoreError::refused(why));
        }
        let port = OcaPortID { direction, index };
        let role = name.to_string();
        self.edit(id, name, Part::Transport, |client| async move {
            let app: OcaMediaTransportApplicationProxy<Link> = client.object(objects::STREAMS);
            app.set_port_name(port, role).await
        })
    }

    /// Refused with `why` when `id` is a Dante device an engine found: it is set up in Dante
    /// Controller, never here.
    fn not_dante(&self, id: &str, why: &str) -> Result<(), CoreError> {
        if model::dante_found(&self.mirrors())
            .iter()
            .any(|x| x.id == id)
        {
            return Err(CoreError::refused(why));
        }
        Ok(())
    }

    /// Makes `call`, which sets `text` on engine `id`, and reads `part` again.
    fn edit<F: Future<Output = Result<(), Error>>>(
        &self,
        id: &str,
        text: &str,
        part: Part,
        call: impl FnOnce(Link) -> F,
    ) -> Result<(), CoreError> {
        self.not_dante(id, "a Dante device is set up in Dante Controller")?;
        if text.len() > TEXT_MOST {
            return Err(CoreError::refused("at most 255 bytes"));
        }
        let (client, writing) = self.engine(id)?;
        self.block(async {
            let _turn = turn(&writing, &client).await?;
            answers(&client).await?;
            if part == Part::Transport {
                // Endpoint reads asked for before this are older than it (see the module).
                self.write_begins(id, |_| {});
            }
            let outcome = change(&client, UNANSWERED, call(client.clone())).await;
            let ticket = self.ticket(id);
            let parts = [part];
            let read = read_parts(&client, &parts, self.settings.web_page);
            if let Ok(Ok(read)) = tokio::time::timeout(ANSWER_MOST, read).await {
                self.apply_read(id, ticket, read, |_| {});
            }
            outcome
        })
    }
}

impl Control {
    /// Asks engine `id` for the endpoint `make` gives for the engine as it is now (a send to the
    /// phone, see `phone_send`); the endpoint as the engine made it.
    pub fn ask_send(
        &self,
        id: &str,
        make: &dyn Fn(&Device) -> anyway_control_client::model::OcaMediaStreamEndpoint,
    ) -> Result<(anyway_control_client::model::OcaMediaStreamEndpoint, u64), CoreError> {
        // Listening, which any device may be used for: no yes (only the phone's own send).
        let (client, writing, conn) = Self::engine_in(&lock(&self.inner), id, false)?;
        let made = self.block(async {
            let _turn = turn(&writing, &client).await?;
            self.read_now(id, &client).await?;
            let now = self.mirrors();
            let endpoint = make(now.iter().find(|d| d.id == id).ok_or(CoreError::NotFound)?);
            let app: OcaMediaTransportApplicationProxy<Link> = client.object(objects::STREAMS);
            let add = app.add_endpoint(endpoint, OcaMediaStreamEndpointState::Running);
            change(&client, SEND_UNANSWERED, add).await
        })?;
        Ok((made, conn))
    }

    /// The connection up now to device `id` ([`Shown::conn`]); None: none.
    pub fn conn_of(&self, id: &str) -> Option<u64> {
        lock(&self.inner).conns.get(id).copied()
    }

    /// Engine `id`'s endpoint `endpoint`'s adaptation data, read now.
    pub fn adaptation_of(&self, id: &str, endpoint: u32) -> Result<Vec<u8>, CoreError> {
        let (client, _) = self.engine_for(id, false)?;
        self.block(async move {
            let app: OcaMediaTransportApplicationProxy<Link> = client.object(objects::STREAMS);
            let read = answered(&client, app.get_endpoint(endpoint)).await;
            read.map(|e| e.adaptation_data).map_err(refusal)
        })
    }

    /// Deletes engine `id`'s endpoint `endpoint` (a send to the phone ending).
    /// Made on connection `conn` ([`Control::ask_send`]): once that is gone, nothing is sent
    /// (the send lived as long as its session, and another device may answer there now).
    pub fn delete_endpoint(&self, id: &str, endpoint: u32, conn: u64) -> Result<(), CoreError> {
        // The end of the phone's own send, on its own connection: no yes, as for asking for it.
        // Checked and cloned in one hold of the lock: the client is of the connection checked.
        let (client, writing) = {
            let inner = lock(&self.inner);
            if inner.conns.get(id) != Some(&conn) {
                return Ok(());
            }
            match Self::engine_in(&inner, id, false)? {
                (client, writing, now) if now == conn => (client, writing),
                _ => return Ok(()),
            }
        };
        self.block(async move {
            // Not asked first, and no connection ended for it: late is better than never, since
            // an engine that did not hear of it sends to the phone for as long as they are
            // connected. It is in the way of no plan, so its turn matters little.
            let _turn = tokio::time::timeout(TURN_WAIT, writing.lock()).await;
            let app: OcaMediaTransportApplicationProxy<Link> = client.object(objects::STREAMS);
            let ended = answered(&client, app.delete_endpoint(endpoint)).await;
            ended.map_err(refusal)
        })
    }
}

/// A write's turn on its device, once the ones before it are done. Unreachable, with nothing
/// sent, when the engine left one of them without an answer.
async fn turn<'a>(
    writing: &'a tokio::sync::Mutex<()>,
    link: &Link,
) -> Result<tokio::sync::MutexGuard<'a, ()>, CoreError> {
    let silences = link.silences();
    let turn = tokio::time::timeout(TURN_WAIT, writing.lock()).await;
    let turn = turn.map_err(|_| CoreError::refused(TURN_MISSED))?;
    if link.silences() != silences {
        return Err(CoreError::Unreachable);
    }
    Ok(turn)
}

/// The answer to `call` from the engine at `link`: a timeout after [`WRITE_WAIT`] beside the time
/// the way took last (an engine answers a change once it is on its disk), or, while a large answer is coming in (this one, or one before it), after [`ANSWER_MOST`].
async fn answered<T>(
    link: &Link,
    call: impl Future<Output = Result<T, Error>>,
) -> Result<T, Error> {
    let in_time = async {
        tokio::pin!(call);
        loop {
            let heard = link.heard();
            match tokio::time::timeout(link.patience(), &mut call).await {
                Ok(answer) => return answer,
                Err(_) if link.heard() - heard < COMING_IN => return Err(Error::Timeout),
                Err(_) => {}
            }
        }
    };
    let answer = tokio::time::timeout(ANSWER_MOST, in_time).await;
    answer.unwrap_or(Err(Error::Timeout))
}

type Endpoints = Vec<anyway_control_client::model::OcaMediaStreamEndpoint>;

/// An entry of a map as [`model::map_key`] has it, less the stream's channel: the port.
type Port = (u8, u16);

/// What a pick changes: what somebody else does elsewhere on the engine at the same moment is
/// none of its business.
struct Touched {
    /// The endpoints it changes.
    ids: BTreeSet<u32>,
    /// The outputs it puts something on or takes something off.
    outputs: BTreeSet<Port>,
}

impl Touched {
    /// By `calls`, which were planned from the endpoints `read`.
    fn by(calls: &[model::Call], read: &Endpoints) -> Touched {
        let mut touched = Touched {
            ids: BTreeSet::new(),
            outputs: BTreeSet::new(),
        };
        let held = |id: u32| {
            let endpoint = read.iter().find(|e| e.id_internal == id);
            endpoint.map(|e| entries(&e.channel_map.0))
        };
        for call in calls {
            let (id, before, after) = match call {
                model::Call::SetMap { id, map, kept } => {
                    let after = entries(map).into_iter().chain(entries(kept)).collect();
                    (Some(*id), held(*id), after)
                }
                model::Call::Delete { id } => (Some(*id), held(*id), BTreeSet::new()),
                model::Call::Start { id } => (Some(*id), None, BTreeSet::new()),
                // No endpoint is touched by it.
                model::Call::DanteRoute { .. } => (None, None, BTreeSet::new()),
                model::Call::Add { endpoint } => (None, None, entries(&endpoint.channel_map.0)),
            };
            touched.ids.extend(id);
            let changed = before.unwrap_or_default();
            let changed = changed.symmetric_difference(&after);
            touched.outputs.extend(changed.map(|(_, port)| *port));
        }
        touched
    }

    /// Whether in `list`, the endpoints as the engine says them by itself, any of it is other
    /// than it was `read`: an endpoint of the pick's, or what plays on its output. One that does
    /// not read says nothing.
    fn changed_in(&self, list: &[u8], read: &Endpoints) -> bool {
        let Ok(said) = from_bytes::<Endpoints>(list) else {
            return false;
        };
        let of = |all: &Endpoints| {
            let mut theirs = BTreeSet::new();
            for e in all {
                let whole = self.ids.contains(&e.id_internal);
                for (channel, port) in entries(&e.channel_map.0) {
                    if whole || self.outputs.contains(&port) {
                        theirs.insert((e.id_internal, Some((channel, port))));
                    }
                }
                if whole {
                    theirs.insert((e.id_internal, None));
                }
            }
            theirs
        };
        of(&said) != of(read)
    }
}

/// The entries of a map: the stream's channel, and the port it is at.
fn entries(map: &[(u16, OcaPortID)]) -> BTreeSet<(u16, Port)> {
    let all = model::map_key(map).into_iter();
    all.map(|(channel, direction, index)| (channel, (direction, index)))
        .collect()
}

/// What a question before a change came to: Unreachable without an answer (nothing was sent
/// that could be carried out later), and the writes behind it are told so ([`turn`]).
fn asked<T>(link: &Link, answer: Result<T, Error>) -> Result<T, CoreError> {
    if let Err(Error::Timeout | Error::Closed(_) | Error::TaskEnded) = answer {
        link.silent();
    }
    answer.map_err(refusal)
}

/// Whether the engine answers now: one harmless question, before a change that is planned from
/// nothing the engine holds (a name). Its page's address, which it is asked for, comes from the
/// engine itself: a role would be told by its AES70 side alone, while the engine behind it stands
/// still.
async fn answers(link: &Link) -> Result<(), CoreError> {
    let ask = link.call(get::<String>(objects::ENGINE, en::GET_WEB_URL));
    // A refusal is an answer too.
    asked(
        link,
        answered(link, ask)
            .await
            .map(|_| ())
            .or_else(|e| soft::<()>(e).map(|_| ())),
    )
}

/// Makes `call`, which changes something on the engine at `link`. Without an answer in time
/// ([`answered`]) the connection is ended at once, so that the change is not made later by
/// itself, and `unanswered` is said: it may have been made already.
async fn change<T>(
    link: &Link,
    unanswered: &str,
    call: impl Future<Output = Result<T, Error>>,
) -> Result<T, CoreError> {
    /// Ends the connection, unless the call had its answer (dropped before it, too).
    struct Open<'a>(Option<&'a Link>);
    impl Drop for Open<'_> {
        fn drop(&mut self) {
            if let Some(link) = self.0 {
                link.close();
            }
        }
    }
    let mut open = Open(Some(link));
    match answered(link, call).await {
        Err(Error::Timeout | Error::Closed(_) | Error::TaskEnded) => {
            Err(CoreError::refused(unanswered))
        }
        answer => {
            open.0 = None;
            answer.map_err(refusal)
        }
    }
}

/// Clears a write's stale mark if the write is dropped before it does (see [`Control::write`]),
/// and reads the engine's endpoints again in the background.
struct Settle {
    control: Control,
    id: String,
    client: Link,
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
        let has_lines = control.has_lines(&id);
        self.control.rt.spawn(async move {
            if let Ok(read) = read_routes(&client, has_lines).await {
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
    let Ok(Ok(client)) =
        tokio::time::timeout(wait, connect_tcp(id.to_string(), limits(KEEP_ALIVE_MS))).await
    else {
        return false;
    };
    let role = tokio::time::timeout(wait, client.call(generic::role_of(objects::ENGINE))).await;
    client.close();
    matches!(role, Ok(Ok(r)) if r == roles::ENGINE)
}

// One device's task.

fn limits(keep_alive_ms: u32) -> Limits {
    let mut l = Limits::default();
    l.keep_alive_ms = keep_alive_ms;
    l.command_timeout_ms = ANSWER_MOST.as_millis() as u64;
    l
}

/// The most addresses of one name tried at each connection; the next ones at the next.
const NAME_ADDRESSES: usize = 4;

/// The addresses of `id` (`host:port`): the one written out, or those its name (or an IPv6
/// address with an interface's name) is looked up to now.
async fn addresses(id: &str) -> Vec<SocketAddr> {
    if let Some(at) = anyway_route_core::reach::literal(id) {
        return vec![at];
    }
    let Some((host, port)) = id.rsplit_once(':') else {
        return Vec::new();
    };
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
    let (host, Ok(port)) = (bare.unwrap_or(host), port.parse::<u16>()) else {
        return Vec::new();
    };
    let found = tokio::net::lookup_host((host, port)).await;
    found.map(Iterator::collect).unwrap_or_default()
}

/// Which of `all` to try at attempt `round` (from 0): IPv4 and IPv6 in turns, since a system
/// gives all of one kind first, [`NAME_ADDRESSES`] at a time, so that all are tried over time.
fn turn_of(all: Vec<SocketAddr>, round: usize) -> Vec<SocketAddr> {
    let (v4, v6): (Vec<_>, Vec<_>) = all.into_iter().partition(SocketAddr::is_ipv4);
    let mut turns = Vec::new();
    for i in 0..v4.len().max(v6.len()) {
        turns.extend(v4.get(i).into_iter().chain(v6.get(i)));
    }
    let n = turns.len();
    if n > NAME_ADDRESSES {
        turns.rotate_left(round * NAME_ADDRESSES % n);
        turns.truncate(NAME_ADDRESSES);
    }
    turns
}

/// A connection to `id` (`host:port`; a name is looked up now) and the address it is at. Each
/// address of a name has its share of [`CONNECT_WAIT`], so that one that does not answer (an
/// IPv6 address with no way there) leaves time for the next.
async fn dial(
    id: &str,
    round: usize,
    loopback_only: bool,
    keep_alive_ms: u32,
) -> Option<(SocketAddr, Link)> {
    let limits = || limits(keep_alive_ms);
    let found = tokio::time::timeout(CONNECT_WAIT, addresses(id)).await;
    let mut all = turn_of(found.ok()?, round);
    if loopback_only {
        all.retain(|at| at.ip().to_canonical().is_loopback());
    }
    let share = CONNECT_WAIT / u32::try_from(all.len().max(1)).unwrap_or(1);
    for at in all {
        if let Ok(Ok(client)) = tokio::time::timeout(share, Link::to(at, limits())).await {
            return Some((at, client));
        }
    }
    None
}

/// Connects to device `id` again and again for as long as the task (`number`) is the device's.
async fn run(control: Control, id: String, number: u64) {
    let mut wait = RETRY_FIRST;
    let mut round = 0;
    loop {
        // Asked before each connection: the phone may be on another network by now.
        let (began, on) = (Instant::now(), control.reach());
        let may = control.may_connect(&id);
        let held = lock(&control.inner).loopback_only;
        let attempt = if may {
            dial(&id, round, held, control.settings.keep_alive_ms).await
        } else {
            None
        };
        round = if attempt.is_some() { 0 } else { round + 1 };
        if attempt.is_none() {
            // Whoever else answered here does no more.
            let mut inner = lock(&control.inner);
            if inner.is_task(&id, number) {
                if inner.strangers.remove(&id).is_some() {
                    inner.changed();
                }
                if may && inner.tried_on.as_ref() == Some(&on) {
                    let tries = inner.tried.entry(id.clone()).or_default();
                    while tries.len() >= TRIES_KEPT {
                        tries.pop_front();
                    }
                    tries.push_back(began);
                }
            }
        }
        if let Some((at, client)) = attempt {
            let conn = {
                let mut inner = lock(&control.inner);
                // Dropped as it connected: no connection is kept of a mirror that is gone.
                if !inner.is_task(&id, number) {
                    client.close();
                    return;
                }
                inner.clients.insert(id.clone(), client.clone());
                inner.conn_serial += 1;
                let serial = inner.conn_serial;
                inner.conns.insert(id.clone(), serial);
                inner.old.remove(&id);
                inner.consent.remove(&id);
                // Who it is, it says anew on this connection.
                if let Some(d) = inner.devices.iter_mut().find(|d| d.id == id) {
                    d.info = None;
                }
                inner.at.insert(id.clone(), at);
                inner.tried.remove(&id);
                inner.changed();
                serial
            };
            if session(&control, &id, (number, conn), &client).await {
                wait = RETRY_FIRST;
            }
            client.close();
            let mut inner = lock(&control.inner);
            if !inner.is_task(&id, number) {
                return;
            }
            inner.clients.remove(&id);
            inner.conns.remove(&id);
            inner.instances.remove(&id);
            inner.old.remove(&id);
            inner.consent.remove(&id);
        }
        if !control.lost(&id, number) {
            return;
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(control.settings.retry_most);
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

/// `name` as it is shown, or `or` for none.
fn named(name: &str, or: &str) -> String {
    let name = if name.trim().is_empty() { or } else { name };
    model::display_name(name)
}

/// Whether the device's object `ono` has `role`: not when it refuses to say (it has no such
/// object); an error when it did not answer, which says nothing of it.
async fn has_role(client: &impl Caller, ono: u32, role: &str) -> Result<bool, Error> {
    let said = client.call(generic::role_of(ono)).await;
    let said = said.map(Some).or_else(soft)?;
    Ok(said.is_some_and(|said| said == role))
}

/// Which device answers, and its name: reads, nothing written. None for one that says no ID
/// (it is no Anyway device, or an old one).
async fn who_answers(client: &impl Caller) -> Result<(Option<crate::known::Who>, String), Error> {
    let name = client.call(oca_device_manager::get_device_name(1)).await;
    let name = name.map(Some).or_else(soft)?.unwrap_or_default();
    let mut info: Option<DeviceInfoEntry> = None;
    if has_role(client, objects::DEVICE, roles::DEVICE).await? {
        let said = client.call(get(objects::DEVICE, dv::GET_DEVICE_INFO)).await;
        info = said.or_else(soft)?;
    }
    let who = info.and_then(|i| crate::known::Who::new(i.aid, &name));
    Ok((who, name))
}

/// The Anyway engine at `at` (`address:port`), for the person to read about before they pair
/// with it: None when none answers there, each step within `wait`.
pub async fn who_is_at(at: &str, wait: Duration) -> Option<Shown> {
    let client = tokio::time::timeout(wait, connect_tcp(at.to_string(), limits(KEEP_ALIVE_MS)));
    let client = client.await.ok()?.ok()?;
    let ask = async {
        if !has_role(&client, objects::ENGINE, roles::ENGINE).await? {
            return Ok(None);
        }
        who_answers(&client).await.map(Some)
    };
    let said: Option<Result<_, Error>> = tokio::time::timeout(wait, ask).await.ok();
    client.close();
    let (who, name) = said?.ok()??;
    Some(Shown {
        id: at.to_string(),
        at: at.to_string(),
        aid: who.map(|w| w.aid),
        name: crate::known::kept_name(&name),
        conn: 0,
    })
}

/// Who answers at `at` (`address:port`), any AES70 device: asked again at the person's yes
/// for one that says no device ID. None when none answers, each step within `wait`.
pub async fn who_answers_at(at: &str, wait: Duration) -> Option<Shown> {
    let client = tokio::time::timeout(wait, connect_tcp(at.to_string(), limits(KEEP_ALIVE_MS)));
    let client = client.await.ok()?.ok()?;
    let said = tokio::time::timeout(wait, who_answers(&client)).await.ok();
    client.close();
    let (who, name) = said?.ok()?;
    Some(Shown {
        id: at.to_string(),
        at: at.to_string(),
        aid: who.map(|w| w.aid),
        name: crate::known::kept_name(&name),
        conn: 0,
    })
}

/// One connection: reads, follows changes, until it is lost. True when it got as far as being
/// read.
async fn session(control: &Control, id: &str, (number, conn): (u64, u64), client: &Link) -> bool {
    let Ok(engine) = has_role(client, objects::ENGINE, roles::ENGINE).await else {
        return false;
    };
    // Who it is, before anything else is asked of it or kept.
    let Ok((who, name)) = who_answers(client).await else {
        return false;
    };
    if !control.is_the_one(id, number, who, &name) {
        // Another device answers here: its connection is kept, with nothing written or read,
        // so that the person can read it and say "Use this one" on it, which goes on with this
        // very connection. Who it is is asked again every ASK_AGAIN: a read that failed once
        // (its device ID, say) does not keep the device it is taken for another.
        let used = lock(&control.inner).used.clone();
        loop {
            tokio::select! {
                _ = client.closed() => return false,
                _ = used.notified() => {}
                _ = tokio::time::sleep(ASK_AGAIN) => {}
            }
            if !lock(&control.inner).is_task(id, number) {
                return false;
            }
            let Ok((who, name)) = who_answers(client).await else {
                return false;
            };
            if control.is_the_one(id, number, who, &name) {
                break;
            }
        }
    }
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
    let page = control.settings.web_page;
    if page {
        // An older device has no such method, and refuses: then nothing is known.
        let Ok(said) = client
            .call(get(objects::DEVICE, GET_INSTANCE))
            .await
            .or_else(soft)
        else {
            return false;
        };
        let mut inner = lock(&control.inner);
        if inner.is_task(id, number) {
            match said.filter(|i: &[u8; 16]| *i != [0; 16]) {
                Some(i) => inner.instances.insert(id.to_string(), i),
                None => inner.instances.remove(id),
            };
        }
    }
    let ticket = control.ticket(id);
    let read = read_parts(client, &parts, page).await;
    let Ok(read) = read else {
        for f in forwarders {
            f.abort();
        }
        return false;
    };
    client.has_read();
    // Saved before it is shown as reached: an app closed in that instant would have forgotten it.
    // Written after the lock is let go: the screens' reads wait on it.
    let note = {
        let mut inner = lock(&control.inner);
        if inner.is_task(id, number) {
            inner.up.insert(id.to_string(), Instant::now());
        }
        inner.reached(id, number)
    };
    if let Some(note) = note {
        note.write();
    }
    control.apply_read(id, ticket, read, |d| {
        d.engine = Some(engine);
        d.reachable = true;
    });
    let _vigil = Vigil(tokio::spawn(vigil(
        control.clone(),
        id.to_string(),
        (number, conn),
        client.clone(),
        engine,
    )));
    let mut hearing = !forwarders.is_empty();
    let mut poll = tokio::time::interval(POLL);
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    poll.tick().await;
    loop {
        tokio::select! {
            _ = client.closed() => break,
            _ = poll.tick(), if !unheard.is_empty() => {
                if !read_changed(control, id, client, &unheard).await {
                    break;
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
                if !read_changed(control, id, client, &parts).await {
                    break;
                }
            }
        }
    }
    for f in forwarders {
        f.abort();
    }
    true
}

/// Ends with the session it watches.
struct Vigil(tokio::task::JoinHandle<()>);

impl Drop for Vigil {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Follows whether device `id` answers on its connection `link`, and asks it something when
/// nothing else does ([`crate::talk`]).
async fn vigil(control: Control, id: String, (number, conn): (u64, u64), link: Link, engine: bool) {
    let mut said = None;
    loop {
        let (old, next, ask) = link.look();
        if old != said && !control.set_old(&id, number, conn, old) {
            return;
        }
        said = old;
        let ask = ask.filter(|_| !lock(&control.inner).background);
        let until = |at: Option<Instant>| async move {
            match at {
                Some(at) => tokio::time::sleep_until(at.into()).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = link.closed() => return,
            _ = link.stirred() => {}
            _ = until(next) => {}
            _ = until(ask) => {
                // Small, and answered by the engine itself (see `answers`).
                let link = link.clone();
                let asks = async move {
                    if engine {
                        let _ = link.call(get::<String>(objects::ENGINE, en::GET_WEB_URL)).await;
                    } else {
                        let _ = link.call(oca_device_manager::get_device_name(1)).await;
                    }
                };
                tokio::spawn(asks);
                // Noted as asked before it is looked at again.
                tokio::task::yield_now().await;
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }
}

/// Reads `parts` of device `id`, which changed. Asked again while there is no answer: what is
/// shown is said to be old meanwhile ([`Old`]), and the keep-alives say when the device is lost.
/// A way that is gone for less ends no connection, and with it the phone's sends and a yes given
/// for it. False: the session is over.
async fn read_changed(control: &Control, id: &str, client: &Link, parts: &[Part]) -> bool {
    client.talk(|t| t.reads(Instant::now()));
    loop {
        let ticket = control.ticket(id);
        match read_parts(client, parts, control.settings.web_page).await {
            Ok(read) => {
                client.has_read();
                control.apply_read(id, ticket, read, |_| {});
                return true;
            }
            Err(Error::Timeout) => {}
            Err(_) => return false,
        }
    }
}

/// The tickets of one device's endpoint reads (see the module).
#[derive(Default, Debug)]
struct Reads {
    /// The last ticket given.
    given: u64,
    /// The newest ticket whose endpoints were kept.
    kept: u64,
    /// The same of the Dante lines.
    kept_lines: u64,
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
        Self::newer(ticket, self.before_write, &mut self.kept)
    }

    /// [`Reads::keep`], of the Dante lines.
    fn keep_lines(&mut self, ticket: u64) -> bool {
        Self::newer(ticket, self.before_write, &mut self.kept_lines)
    }

    fn newer(ticket: u64, before_write: u64, kept: &mut u64) -> bool {
        if ticket <= *kept || ticket <= before_write {
            return false;
        }
        *kept = ticket;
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
    /// The Dante lines, when they were asked for: `Some(None)` from an engine that does none.
    lines: Option<Option<DanteLinesEntry>>,
}

type Transport = (
    Vec<anyway_control_client::model::OcaPort>,
    Endpoints,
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
    output_groups: Vec<OutputGroupEntry>,
    health: Option<HealthEntry>,
    web_url: Option<String>,
}

impl Read {
    fn apply(self, d: &mut Device) {
        let tells = self.lines.is_some() || self.device.is_some();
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
        if let Some(lines) = self.lines {
            d.dante = lines;
        }
        if let Some(r) = self.device {
            // Of this connection only: what the one before said is no proof.
            d.info = r.info;
            // Asked, and it has none: it is told by its name then (`view::take`).
            d.unsupported.retain(|m| m != "deviceInfo");
            if d.info.is_none() {
                d.unsupported.push("deviceInfo".to_string());
            }
            d.states = r.states;
            d.send_states = r.send_states;
            d.device_states = r.device_states;
            d.clock = r.clock;
        }
        if let Some(r) = self.engine {
            d.streams_seen = r.streams_seen;
            d.devices_found = r.devices_found;
            d.alerts = r.alerts;
            d.output_groups = r.output_groups;
            d.health = r.health;
            d.web_url = r.web_url.unwrap_or_default();
        }
        if tells {
            // Kept when the connection, and with it the device's ID, is gone.
            let first = d.dante.as_ref().and_then(|l| l.chain.first());
            let own = first.zip(d.info.as_ref());
            d.carries_lines = Some(own.is_some_and(|(c, i)| c.device_id == i.aid));
        }
    }
}

/// Reads the objects named. A lost connection is an error; a member the device does not
/// answer (an older engine) is left empty.
async fn read_parts(client: &Link, parts: &[Part], page: bool) -> Result<Read, Error> {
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
                    // An engine before class version 4 has none.
                    output_groups: listed(client.call(get(o, en::GET_OUTPUT_GROUPS)).await)?,
                    health: client.call(get(o, en::GET_HEALTH)).await.or_else(soft)?,
                    web_url: match page {
                        true => client.call(get(o, en::GET_WEB_URL)).await.or_else(soft)?,
                        false => None,
                    },
                });
                read.lines = Some(read_lines(client).await?);
            }
        }
    }
    Ok(read)
}

/// The transport object's ports, endpoints and their statuses.
async fn read_transport(client: &Link) -> Result<Transport, Error> {
    let app: OcaMediaTransportApplicationProxy<Link> = client.object(objects::STREAMS);
    let ports = app.get_ports().await?;
    let endpoints = app.get_endpoints().await?;
    let statuses = app
        .get_endpoint_statuses()
        .await
        .map(|m| m.0)
        .or_else(|e| soft(e).map(Option::unwrap_or_default))?;
    Ok((ports, endpoints, statuses))
}

/// [`read_transport`] with its questions asked together: one time there and back.
async fn read_transport_at_once(client: &Link) -> Result<Transport, Error> {
    let app: OcaMediaTransportApplicationProxy<Link> = client.object(objects::STREAMS);
    let statuses = async {
        let read = app.get_endpoint_statuses().await.map(|m| m.0);
        read.or_else(|e| soft(e).map(Option::unwrap_or_default))
    };
    tokio::try_join!(app.get_ports(), app.get_endpoints(), statuses)
}

/// What a pick is planned from: the endpoints and, with `lines`, the Dante lines, asked for
/// together.
async fn read_routes(client: &Link, lines: bool) -> Result<Read, Error> {
    let lines = async {
        match lines {
            true => read_lines(client).await.map(Some),
            false => Ok(None),
        }
    };
    let (transport, lines) = tokio::try_join!(read_transport_at_once(client), lines)?;
    Ok(Read {
        transport: Some(transport),
        lines,
        ..Read::default()
    })
}

/// The Dante lines; None from an engine before class version 5, which does none.
async fn read_lines(client: &Link) -> Result<Option<DanteLinesEntry>, Error> {
    let page = (0u32, LINES_MOST);
    let call = Call::new(objects::ENGINE, en::GET_DANTE_LINES, &page, |n, bytes| {
        <(DanteLinesEntry,) as Params>::decode_params(n, bytes).map(|(v,)| Some(v))
    });
    client.call(call).await.or_else(soft)
}

/// What channel `channel` of the Dante line `uid` carries from now on.
async fn set_dante_route(
    client: &Link,
    uid: [u8; 16],
    channel: u16,
    source: DanteSourceEntry,
) -> Result<(), Error> {
    let route = (uid, channel, source);
    let call = Call::new(objects::ENGINE, en::SET_DANTE_ROUTE, &route, |n, bytes| {
        <() as Params>::decode_params(n, bytes)
    });
    client.call(call).await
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
    client: &Link,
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

    /// Two alerts that read alike, of two streams: each with its own number, its stream's name
    /// and whether a person has acknowledged it.
    #[test]
    fn an_alert_watched_keeps_its_number_and_says_its_stream() {
        let (devices, _) = anyway_route_core::view::sample::mockup_devices();
        let mut amp = devices.into_iter().find(|d| d.id == "amp").unwrap();
        let alert = |seq, endpoint, level| AlertEntry {
            seq,
            endpoint,
            level,
            text: "no sound arriving".into(),
            ..amp.alerts[0].clone()
        };
        amp.alerts = vec![alert(5, 2, 2), alert(6, 3, 2), alert(7, 3, 1)];
        amp.acknowledged = Some(vec![(6, "no sound arriving".into())]);
        let w = Inner::default().watched(&amp);
        let said = |f: &crate::watch::Failed| (f.number, f.text.clone(), f.acknowledged);
        let said: Vec<_> = w.failed.iter().map(said).collect();
        assert_eq!(
            said,
            [
                (5, "Console mix: no sound arriving".to_string(), false),
                (6, "Laptop play: no sound arriving".to_string(), true)
            ]
        );
        assert_ne!(w.failed[0].subject, w.failed[1].subject);
        assert_eq!((w.warned.len(), w.warned[0].number), (1, 7));
    }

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
        assert_eq!(found.left_out, 600 - FOUND_MOST);
        // Again: none more, and none twice.
        let mirrors: Vec<Device> = add.iter().map(|(a, _)| mirror(a, false)).collect();
        let (again, drop) = found.judge(&listed(&many), &mirrors, &doc_nets, now);
        assert!(again.is_empty() && drop.is_empty());
        assert_eq!(found.left_out, 600 - FOUND_MOST, "the same, asked again");
        // One the rule refuses is not one passed over for want of room; and with room for
        // all, none is.
        found.judge(&listed(&["8.8.8.8:65000"]), &mirrors, &doc_nets, now);
        assert_eq!(found.left_out, 0);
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
        assert_eq!((add.len(), found.left_out), (FOUND_MOST, 6));
        // What is heard and not mirrored is bounded too: what is kept keeps its place,
        // but a device on the default port takes another port's.
        let mut found = Found::default();
        let port = |i: u64| format!("198.51.{}.{}:9", i / 250, 1 + i % 250);
        for i in 0..1_000 {
            hear(&mut found, &port(i), t0 + Duration::from_millis(i));
        }
        assert_eq!(found.nearby.len(), HEARD_MOST);
        assert!(found.nearby.contains_key(&port(0)) && found.not_kept.is_some());
        hear(&mut found, "192.0.2.41:65000", secs(1));
        assert_eq!(found.nearby.len(), HEARD_MOST);
        assert!(found.nearby.contains_key("192.0.2.41:65000"));
        assert!(!found.nearby.contains_key(&port(0)));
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
        // The rest are counted, each once, and that there were more is said.
        assert_eq!(found.left_out, 100 + 10 + HEARD_AT_ONE - FOUND_AT_ONE);
        assert_eq!(
            found.note(now).unwrap(),
            "more than 122 devices found are not shown: they have not answered, or wait for their turn (at most 64 are tried at once, 4 at one address)"
        );
        assert_eq!(
            not_shown_line(1, false).unwrap(),
            "1 device found is not shown: it has not answered, or waits for its turn (at most 64 are tried at once, 4 at one address)"
        );
        assert_eq!(not_shown_line(0, false), None);
        for n in [0, 1] {
            let line = not_shown_line(n, true).unwrap();
            assert!(line.starts_with("some devices found are not shown: they"));
        }
    }

    /// A phone's looks at one engine's list every 10 s, `list(i)` at the `i`th, where only
    /// `real` answers, and from look `from` on: when it first has a place, in seconds.
    fn first_turn(real: &str, list: &dyn Fn(u64) -> Vec<String>, from: u64) -> Option<u64> {
        let t0 = Instant::now();
        let mut found = Found::default();
        let mut mirrors: Vec<Device> = Vec::new();
        let mut first = None;
        for i in 0..360 {
            let names = list(i);
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let at = t0 + Duration::from_secs(10 * i);
            let (add, drop) = found.judge(&listed(&names), &mirrors, &|| on("192.0.2.77"), at);
            mirrors.retain(|d| !drop.contains(&d.id));
            mirrors.extend(add.iter().map(|(id, _)| mirror(id, false)));
            for d in &mut mirrors {
                d.reachable = d.id == real && i >= from;
            }
            let there = mirrors.iter().any(|d| d.id == real);
            assert!(mirrors.len() <= FOUND_AT_ONE);
            assert!(first.is_none() || there, "it lost its place at look {i}");
            first = first.or((there && i >= from).then_some(10 * i));
        }
        first
    }

    /// The bound [`FOUND_AT_ONE`] states, however many new dead ports are named at each look.
    #[test]
    fn a_device_has_its_turn_however_many_others_are_named_at_its_address() {
        let dead = |ports: std::ops::Range<u64>| ports.map(|p| format!("192.0.2.66:{p}"));
        let new = |i: u64, n: u64| dead(1 + i * n..1 + (i + 1) * n);
        // On another port, named after `n` dead ones, and at each look `n` new ones come.
        let real = "192.0.2.66:64000";
        for n in [4, 40, 100] {
            let list = |i| new(i, n).chain([real.to_string()]).collect();
            let turns = n / 3 + 1;
            let first = first_turn(real, &list, 0).expect("never");
            assert!(first <= 10 * turns, "{n}: {first} s, over {turns} turns");
        }
        // On the default port: at the first look, whatever is named before it.
        let real = "192.0.2.66:65000";
        let list = |i| new(i, 100).chain([real.to_string()]).collect();
        assert_eq!(first_turn(real, &list, 0), Some(0));
        // Named only once the places are taken: at the next turn.
        let list = |i| {
            new(i, 100)
                .chain((i >= 5).then(|| real.to_string()))
                .collect()
        };
        assert!(first_turn(real, &list, 0) <= Some(60));
        // It is off at first: its place is kept for it.
        let list = |i| new(i, 100).chain([real.to_string()]).collect();
        assert_eq!(first_turn(real, &list, 50), Some(500));
    }

    /// Heard in one burst among `n` other ports, again every 20 s: the default port is kept,
    /// and is tried at once.
    #[test]
    fn a_device_heard_in_a_burst_of_ports_is_kept() {
        let t0 = Instant::now();
        for n in [10u16, 20, 40, 100] {
            let mut found = Found::default();
            let say = |found: &mut Found, port: u16| {
                let id = format!("192.0.2.66:{port}");
                found.hear(id.parse().unwrap(), String::new(), t0);
                let (add, _) = found.judge(&[], &[], &|| on("192.0.2.77"), t0);
                add.iter().any(|(a, _)| a.ends_with(":65000"))
            };
            let mut tried = false;
            for p in (1..=n / 2).chain([DEFAULT_PORT]).chain(n / 2 + 1..=n) {
                tried |= say(&mut found, p);
            }
            assert!(found.nearby.contains_key("192.0.2.66:65000"));
            if !tried {
                let later = t0 + FOUND_TRY;
                let (add, _) = found.judge(&[], &[], &|| on("192.0.2.77"), later);
                assert_eq!(add[0].0, "192.0.2.66:65000", "{n}: first in line");
            }
        }
    }

    /// One that answered keeps its place through a minute of silence; one that takes the
    /// connection and is slow to be read has as long; one that says nothing has 10 s.
    #[test]
    fn how_long_a_place_is_kept() {
        let t0 = Instant::now();
        let secs = |n| t0 + Duration::from_secs(n);
        let mut place = Place::new(t0, t0);
        assert!(!place.yields(secs(9)) && place.yields(secs(10)));
        place.connected = true;
        assert!(!place.yields(secs(59)) && place.yields(secs(60)));
        place.answered = Some(secs(100));
        place.connected = false;
        assert!(!place.yields(secs(159)) && place.yields(secs(160)));
    }

    #[test]
    fn a_place_among_the_64_that_does_not_answer_goes_to_one_that_waits() {
        let t0 = Instant::now();
        let many: Vec<String> = (1..=65).map(|i| format!("192.0.2.{i}:65000")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let mut found = Found::default();
        let (add, _) = found.judge(&listed(&many), &[], &doc_nets, t0);
        assert_eq!((add.len(), found.left_out), (FOUND_MOST, 1));
        let silent = "192.0.2.7:65000";
        let mirrors: Vec<Device> = add.iter().map(|(a, _)| mirror(a, a != silent)).collect();
        let (add, drop) = found.judge(&listed(&many), &mirrors, &doc_nets, t0 + FOUND_TRY);
        assert_eq!(add, [("192.0.2.65:65000".to_string(), String::new())]);
        assert_eq!(drop, [silent], "the one that never answered");
        assert_eq!(found.left_out, 1);
    }

    /// A task that was replaced, running on to its next wait, does not take its successor's
    /// connection for lost.
    #[test]
    fn a_replaced_task_does_not_mark_the_device_off() {
        let (_rt, control, dir) = told();
        let id = "192.0.2.41:65000";
        control.add(id);
        let old = lock(&control.inner).tasks[id].0;
        {
            let mut inner = lock(&control.inner);
            inner.stop(id);
            control.start_task(&mut inner, id.into());
            // Still the device's, and it does nothing by itself: its own try to connect
            // must not end between two lines here.
            inner.tasks[id].1.abort();
        }
        let new = lock(&control.inner).tasks[id].0;
        control.update(id, |d| d.reachable = true);
        assert!(!control.lost(id, old));
        assert!(control.mirrors()[0].reachable);
        assert!(control.lost(id, new));
        assert!(!control.mirrors()[0].reachable);
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The rows do not move for a device that has not answered: it is only counted. One that
    /// did stays listed when it stops, for as long as it is mirrored.
    #[test]
    fn a_found_device_is_shown_once_it_has_answered() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let reach: ReachNow = Arc::new(|| on("192.0.2.77"));
        let dir = std::env::temp_dir().join(format!("anyway-shown-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let known = crate::known::Known::load(dir.join("none"));
        let control = Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, reach);
        let (own, id) = ("192.0.2.9:65000", "192.0.2.41:65000");
        let shown = || -> Vec<String> { control.snapshot().into_iter().map(|d| d.id).collect() };
        control.add_address("192.0.2.9", 65000);
        control.found_nearby("192.0.2.41", 65000, "Heard".into());
        assert_eq!(shown(), [own], "the person's own always");
        assert_eq!(control.found_note(), None, "it has its try");
        let ago = Instant::now().checked_sub(FOUND_TRY).unwrap();
        lock(&control.inner).found.places.get_mut(id).unwrap().since = ago;
        assert_eq!(control.found_note(), not_shown_line(1, false));
        // The app is told when there is something to see, not when others take turns.
        let look = || control.look(&mut lock(&control.inner), Instant::now());
        assert!(look(), "the line under the list");
        assert!(!look());
        for port in 1..=4 {
            control.found_nearby("192.0.2.42", port, String::new());
        }
        assert!(!look(), "tried for the first time");
        control.update(id, |d| (d.engine, d.reachable) = (Some(true), true));
        assert_eq!(shown(), [own, id]);
        control.update(id, |d| d.reachable = false);
        assert_eq!(shown(), [own, id], "greyed, in its place");
        control.shutdown();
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
        let mirrored = || lock(&control.inner).devices.len();
        assert_eq!(mirrored(), 1);
        *rule.lock().unwrap() = on("198.51.100.77");
        let began = Instant::now();
        while mirrored() > 0 {
            assert!(began.elapsed() < FOUND_LOOK - NETWORK_LOOK, "still there");
            std::thread::sleep(Duration::from_millis(20));
        }
        control.shutdown();
    }

    /// A control with no network of its own, whose tests say what answers.
    fn told() -> (tokio::runtime::Runtime, Control, std::path::PathBuf) {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let reach: ReachNow = Arc::new(|| on("192.0.2.77"));
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("anyway-told-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let known = crate::known::Known::load(dir.join(crate::known::FILE));
        let control = Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, reach);
        (rt, control, dir)
    }

    /// What device `id` says from now on, its own task ended: nothing else changes it. One of
    /// the person's own is the one saved with that ID (as the person took it).
    fn says(control: &Control, id: &str, reachable: bool, aid: [u8; 16]) {
        {
            let mut inner = lock(&control.inner);
            inner.stop(id);
            if inner.found.is_own(id) {
                let who = crate::known::Who::new(aid, id).unwrap();
                inner.who.entry(id.into()).or_insert(who);
            }
        }
        control.update(id, |d| {
            (d.engine, d.reachable) = (Some(true), reachable);
            d.info = Some(DeviceInfoEntry {
                aid,
                ..DeviceInfoEntry::default()
            });
        });
    }

    /// Device `id` as the person reads about it now; one that is not there as if it were.
    fn read(control: &Control, id: &str) -> Shown {
        control.shown_now(id).unwrap_or(Shown {
            id: id.into(),
            at: String::new(),
            aid: None,
            name: String::new(),
            conn: 0,
        })
    }

    fn ids(devices: &[Device]) -> Vec<&str> {
        devices.iter().map(|d| d.id.as_str()).collect()
    }

    /// One device under a name the person typed and at the address it is found at: mirrored and
    /// shown once while the name's answers. While it does not, both are shown: the person's own
    /// as off, the other as found.
    #[test]
    fn a_device_known_by_a_name_and_found_at_its_address_is_shown_once() {
        let (_rt, control, dir) = told();
        let (name, address) = ("amp.invalid:65000", "192.0.2.41:65000");
        control.found_nearby("192.0.2.41", 65000, "Amp".into());
        says(&control, address, true, [7; 16]);
        assert_eq!(control.add(name), name);
        assert_eq!(control.add("AMP.invalid:65000"), name, "a name has no case");
        lock(&control.inner)
            .at
            .insert(name.into(), address.parse().unwrap());
        assert_eq!(ids(&control.snapshot()), [name, address]);
        // The listening plays from the found one: it stays while that is held.
        let hold = control.hold(address);
        says(&control, name, true, [7; 16]);
        assert_eq!(ids(&control.snapshot()), [name]);
        assert_eq!(ids(&control.mirrors()), [address, name]);
        drop(hold);
        control.look(&mut lock(&control.inner), Instant::now());
        assert_eq!(
            ids(&control.mirrors()),
            [name],
            "held no more: mirrored once"
        );
        control.found_nearby("192.0.2.41", 65000, "Amp".into());
        assert_eq!(ids(&control.mirrors()), [name], "nor again");
        // Forgotten, it is the network's again, and not the person's to forget.
        control.forget(&read(&control, name)).unwrap();
        assert_eq!(
            control.forget(&read(&control, name)),
            Err(CoreError::NotFound)
        );
        control.found_nearby("192.0.2.41", 65000, "Amp".into());
        assert_eq!(ids(&control.mirrors()), [address]);
        assert!(matches!(
            control.forget(&read(&control, address)),
            Err(CoreError::Refused { .. })
        ));
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Six of the person's own, `net`.1 to .4 and .9, and a name, all off; the times noted are
    /// some minutes ago, none for .4. As after a start: nothing tried yet.
    fn grown() -> (tokio::runtime::Runtime, Control, std::path::PathBuf, u64) {
        let (rt, control, dir) = told();
        let now = unix_s();
        for n in [1, 2, 3, 4, 9] {
            control.add(&at(n));
            says(&control, &at(n), false, [n; 16]);
        }
        control.add("amp.invalid:65000");
        lock(&control.inner).stop("amp.invalid:65000");
        {
            let mut inner = lock(&control.inner);
            // The network is what the test says, looked at by nothing else.
            inner.watch.take().unwrap().abort();
            inner.tried.clear();
            inner.tried_on = Some(on("192.0.2.77"));
            let known = inner.known.as_mut().unwrap();
            for (n, minutes) in [(1, 3), (2, 400), (3, 30), (9, 1)] {
                known.answered([at(n).as_str()], now - minutes * 60);
            }
        }
        (rt, control, dir, now)
    }

    fn at(n: u8) -> String {
        format!("192.0.2.{n}:65000")
    }

    fn ago(seconds: u64) -> Instant {
        Instant::now() - Duration::from_secs(seconds)
    }

    /// Device `n` answers, as the one it is saved as, since `seconds` ago.
    fn up(control: &Control, n: u8, seconds: u64) {
        says(control, &at(n), true, [n; 16]);
        let mut inner = lock(&control.inner);
        inner.up.insert(at(n), ago(seconds));
        let who = crate::known::Who::new([n; 16], "Amp").unwrap();
        inner.who.insert(at(n), who);
    }

    /// Device `n` was tried in vain so many seconds ago.
    fn tried(control: &Control, n: u8, seconds: &[u64]) {
        let tries = seconds.iter().map(|s| ago(*s)).collect();
        lock(&control.inner).tried.insert(at(n), tries);
    }

    fn ids_of(list: &[(Shown, Option<u64>)]) -> Vec<&str> {
        list.iter().map(|(s, _)| s.id.as_str()).collect()
    }

    /// A whole site never looks silent: not before it was tried, not while nothing there
    /// answers, not from another network, and not by a try that began before anything answered.
    #[test]
    fn a_device_is_silent_only_where_it_was_tried_beside_one_that_answers() {
        let (_rt, control, dir, _) = grown();
        let none = |control: &Control, why: &str| {
            let s = control.silent();
            assert!(
                s.silent.is_empty() && s.not_noted.is_empty(),
                "{why}: {s:?}"
            );
            let all = s.cannot_tell.clone();
            let before = control.mirrors().len();
            assert_eq!(control.forget_silent(&all).len(), all.len(), "{why}");
            assert_eq!(control.mirrors().len(), before, "{why}");
        };
        none(&control, "just started");
        let long = [300, 200, 100, 10];
        for n in [1, 2, 3, 4, 9] {
            tried(&control, n, &long);
        }
        none(&control, "nothing there answers");
        up(&control, 9, 50);
        none(&control, "tried before that one answered, and just now");
        // A switch has just failed, and it is not seen yet that .9 is gone too.
        up(&control, 9, 400);
        for n in [1, 2, 3, 4] {
            tried(&control, n, &[30, 28, 24, 16]);
        }
        none(&control, "the witness may be gone");
        // A stranger that was found is no witness, at a site numbered alike; nor is another
        // device that answers where one of the person's own did.
        for n in [1, 2, 4] {
            tried(&control, n, &long);
        }
        let other = crate::known::Who::new([77; 16], "Other").unwrap();
        let saved = lock(&control.inner).who.insert(at(9), other).unwrap();
        none(&control, "not the one that was saved there");
        lock(&control.inner).who.insert(at(9), saved);
        lock(&control.inner).found.own.remove(&at(9));
        none(&control, "a stranger");
        lock(&control.inner).found.own.insert(at(9));
        lock(&control.inner).tried.remove(&at(3));
        let s = control.silent();
        assert_eq!(ids_of(&s.silent), [at(2), at(1)]);
        assert_eq!(ids_of(&s.not_noted), [at(4)]);
        assert_eq!(ids_of(&s.cannot_tell), ["amp.invalid:65000".into(), at(3)]);
        // The phone has just moved, and the tries are still of the network before.
        lock(&control.inner).tried_on = Some(on("203.0.113.77"));
        none(&control, "tried on another network");
        lock(&control.inner).tried_on = Some(on("192.0.2.77"));
        // The same addresses from another network.
        lock(&control.inner).reach = Some(Arc::new(|| on("198.51.100.77")));
        none(&control, "on another network");
        lock(&control.inner).reach = Some(Arc::new(|| on("192.0.2.77")));
        assert_eq!(control.silent().silent.len(), 2);
        // Another at the very same address is no witness.
        assert!(!same_net(
            "192.0.2.1".parse().unwrap(),
            "192.0.2.9".parse().unwrap(),
            0
        ));
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A real try that nothing answers is noted, and let go of when the phone's network changes.
    #[test]
    fn a_try_nothing_answers_is_of_the_network_it_was_made_on() {
        let (_rt, control, dir) = told();
        let net = Arc::new(Mutex::new("127.0.0.1"));
        let now = net.clone();
        lock(&control.inner).reach = Some(Arc::new(move || on(*now.lock().unwrap())));
        // Nothing listens on port 1 there.
        let id = "127.0.0.3:1";
        control.add(id);
        let until = |what: &str, is: &dyn Fn(&Inner) -> bool| {
            let end = Instant::now() + Duration::from_secs(30);
            while !is(&lock(&control.inner)) {
                assert!(Instant::now() < end, "{what}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        until("the try is noted", &|inner| inner.tried.contains_key(id));
        let first = lock(&control.inner).tried[id][0];
        *net.lock().unwrap() = "198.51.100.77";
        let fresh = |inner: &Inner| inner.tried.get(id).is_none_or(|t| t[0] > first);
        until("not of the network before", &fresh);
        assert_eq!(lock(&control.inner).tried_on, Some(on("198.51.100.77")));
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the person picked is judged again when they press: one that answered since they
    /// read, though it is off again, stays, and so does one they could not have picked.
    #[test]
    fn several_silent_ones_are_forgotten_together_but_none_that_answered_since() {
        let (_rt, control, dir, now) = grown();
        up(&control, 9, 400);
        for n in [1, 2, 3, 4] {
            tried(&control, n, &[100]);
        }
        let s = control.silent();
        assert_eq!(ids_of(&s.silent), [at(2), at(3), at(1)]);
        assert_eq!(s.silent[0].1, Some(now - 400 * 60));
        let picked = [s.silent.clone(), s.not_noted.clone()].concat();
        // Read, and before the press: .3 answers, and is off again.
        up(&control, 3, 1);
        lock(&control.inner).answering();
        says(&control, &at(3), false, [3; 16]);
        lock(&control.inner).up.remove(&at(3));
        tried(&control, 3, &[100]);
        assert_eq!(control.silent().silent.len(), 3);
        // And .1 answers still.
        up(&control, 1, 1);
        let kept = control.forget_silent(&picked);
        let ends = |i: usize, with: &str| kept[i].ends_with(with);
        assert!(ends(0, "is kept: it has answered since"), "{kept:?}");
        assert!(ends(1, "is kept: it answers again"), "{kept:?}");
        assert!(ends(2, "cannot be told whether it is silent"), "{kept:?}");
        assert_eq!(kept.len(), 3);
        assert!(
            control.forget_silent(&picked[..1]).is_empty(),
            "gone already"
        );
        // Noted by a clock that was ahead and is put right: given as now, and the same when it
        // is given back a moment later.
        {
            let mut inner = lock(&control.inner);
            let known = inner.known.as_mut().unwrap();
            known.answered([at(3).as_str()], now + 1_000_000);
        }
        let ahead = control.silent().silent;
        assert!(ahead[0].1.unwrap() <= unix_s());
        std::thread::sleep(Duration::from_millis(1_100));
        assert!(
            control.forget_silent(&ahead).is_empty(),
            "not taken for an answer"
        );
        control.shutdown();
        let again = crate::known::Known::load(dir.join(crate::known::FILE));
        let left: Vec<&str> = again.entries().iter().map(|e| e.id.as_str()).collect();
        assert!(
            !left.contains(&at(2).as_str()) && left.len() == 4,
            "{left:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The reviewer's case, and the owner's: crews change every week, and a new device must
    /// never be taken for an old one, whatever it says of itself.
    #[test]
    fn a_found_device_never_takes_the_place_of_one_of_the_persons_own() {
        let (_rt, control, dir) = told();
        let (own, stranger) = ("192.0.2.41:65000", "192.0.2.66:65000");
        control.add(own);
        says(&control, own, true, [7; 16]);
        says(&control, own, false, [7; 16]);
        control.found_nearby("192.0.2.66", 65000, "Stranger".into());
        says(&control, stranger, true, [7; 16]);
        for answers in [false, true] {
            says(&control, own, answers, [7; 16]);
            let shown = control.snapshot();
            assert_eq!(ids(&shown), [own, stranger]);
            assert_eq!(shown[0].reachable, answers, "as it is");
            // As the app lists them, which would fold two that say one ID.
            assert_eq!(model::rows(&shown).len(), 2);
            let line = "\u{2068}Stranger\u{2069} (192.0.2.66:65000) says it is the same device as \
                        192.0.2.41:65000: it is there twice, or one is a copy";
            assert_eq!(control.found_note().as_deref(), Some(line));
            assert_eq!(control.note_of(own).as_deref(), Some(line));
            assert_eq!(control.note_of(stranger).as_deref(), Some(line));
        }
        says(&control, stranger, true, [8; 16]);
        assert_eq!((control.found_note(), control.note_of(own)), (None, None));
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// None of the person's own ever leaves the list but by Forget: of two with one ID (cards
    /// cloned from one image, or one device at two addresses, which cannot be told apart) both
    /// are there, on or off, and a line says so. The same for a name and an address of one
    /// device.
    #[test]
    fn every_own_entry_is_listed_whatever_ids_are_said() {
        let (_rt, control, dir) = told();
        let (a, b) = ("192.0.2.41:65000", "[2001:db8::41]:65000");
        control.add(a);
        control.add(b);
        for (a_on, b_on) in [(true, true), (true, false), (false, true), (false, false)] {
            says(&control, a, a_on, [7; 16]);
            says(&control, b, b_on, [7; 16]);
            let shown = control.snapshot();
            assert_eq!(ids(&shown), [a, b]);
            assert_eq!((shown[0].reachable, shown[1].reachable), (a_on, b_on));
            assert_eq!(model::rows(&shown).len(), 2, "nor folded by the screens");
            let line = control.found_note().unwrap();
            assert!(line.contains("says it is the same device as"), "{line}");
            assert_eq!(control.note_of(a), Some(line.clone()));
            assert_eq!(control.note_of(b), Some(line));
        }
        let name = "amp.invalid:65000";
        control.add(name);
        lock(&control.inner)
            .at
            .insert(name.into(), a.parse().unwrap());
        says(&control, name, true, [7; 16]);
        assert_eq!(ids(&control.snapshot()), [a, b, name]);
        // The name's device goes, and another answers at the address it led to: that one is
        // found and listed, whether or not the name is thought to answer still.
        control.forget(&read(&control, a)).unwrap();
        says(&control, name, false, [7; 16]);
        control.found_nearby("192.0.2.41", 65000, "Other".into());
        says(&control, a, true, [9; 16]);
        assert_eq!(ids(&control.snapshot()), [b, name, a]);
        says(&control, name, true, [7; 16]);
        assert_eq!(ids(&control.snapshot()), [b, name, a]);
        control.look(&mut lock(&control.inner), Instant::now());
        assert_eq!(ids(&control.snapshot()), [b, name, a]);
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the person says yes to is the device they read about, or nothing is done.
    #[test]
    fn an_act_is_refused_when_another_device_is_there_by_then() {
        let (_rt, control, dir) = told();
        let id = "192.0.2.41:65000";
        control.found_nearby("192.0.2.41", 65000, "Amp".into());
        says(&control, id, true, [1; 16]);
        control.update(id, |d| d.name = "Amp".into());
        let read_about = control.shown_now(id).unwrap();
        let (at, name) = (read_about.at.as_str(), read_about.name.as_str());
        assert_eq!((at, name, read_about.aid), (id, "Amp", Some([1; 16])));
        // Another took the address while the question stood.
        says(&control, id, true, [2; 16]);
        control.update(id, |d| d.name = "Desk".into());
        let words = "nothing was done: 192.0.2.41:65000 has changed since you read about \u{2068}Amp\u{2069}; \u{2068}Desk\u{2069} is there now. Look again";
        let refused = Err(CoreError::refused(words));
        assert_eq!(control.add_shown(&read_about), refused);
        assert!(!lock(&control.inner).found.is_own(id));
        // The one read about: saved with its ID at once, though it was connected already.
        control.add_shown(&control.shown_now(id).unwrap()).unwrap();
        let file = dir.join(crate::known::FILE);
        let line = format!("{id}\n# id {} Desk\n", crate::known::Who::hex(&[2; 16]));
        assert!(std::fs::read_to_string(&file).unwrap().ends_with(&line));
        assert_eq!(control.forget(&read_about), refused);
        assert!(lock(&control.inner).found.is_own(id));
        // Use this one: a third by the time of the tap.
        let third = |n: u8, name: &str| Stranger {
            who: crate::known::Who::new([n; 16], name),
            name: name.into(),
        };
        lock(&control.inner)
            .strangers
            .insert(id.into(), third(3, "Foyer"));
        let foyer = control.shown_now(id).unwrap();
        assert_eq!((foyer.name.as_str(), foyer.aid), ("Foyer", Some([3; 16])));
        lock(&control.inner)
            .strangers
            .insert(id.into(), third(4, "Bar"));
        assert!(matches!(
            control.use_this(&foyer),
            Err(CoreError::Refused { .. })
        ));
        assert_eq!(
            control.shown_now(id).unwrap().name,
            "Bar",
            "still asked about"
        );
        control.use_this(&control.shown_now(id).unwrap()).unwrap();
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains(&crate::known::Who::hex(&[4; 16])));
        // A name that leads elsewhere by now.
        let name = "amp.invalid:65000";
        control.add(name);
        let before = control.shown_now(name).unwrap();
        assert_eq!(before.at, "");
        lock(&control.inner)
            .at
            .insert(name.into(), "192.0.2.77:65000".parse().unwrap());
        assert!(matches!(
            control.add_shown(&before),
            Err(CoreError::Refused { .. })
        ));
        control
            .forget(&before)
            .expect("where it answers makes no difference to that");
        // While another answers there, it is the saved one that is let go of.
        lock(&control.inner)
            .strangers
            .insert(id.into(), third(5, "Lobby"));
        let (saved, there) = (
            control.saved_as(id).unwrap(),
            control.shown_now(id).unwrap(),
        );
        assert_eq!((saved.name.as_str(), there.name.as_str()), ("Bar", "Lobby"));
        assert!(matches!(
            control.forget(&there),
            Err(CoreError::Refused { .. })
        ));
        control.forget(&saved).unwrap();
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An address is not a device: when another answers where one of the person's own did, the
    /// row stays the old one's, off, and says so; nothing is sent to the other until the person
    /// says it is the one they mean.
    #[test]
    fn another_device_at_a_saved_address_is_not_taken_for_the_saved_one() {
        let (rt, control, dir) = told();
        let id = "192.0.2.41:65000";
        let who = |n: u8, name: &str| crate::known::Who::new([n; 16], name);
        control.add(id);
        let answers = |control: &Control, who: Option<crate::known::Who>, name: &str| {
            let number = {
                let mut inner = lock(&control.inner);
                inner.stop(id);
                inner.task_number += 1;
                let number = inner.task_number;
                let idle = control.rt.spawn(std::future::pending());
                inner.tasks.insert(id.into(), (number, idle));
                number
            };
            control.is_the_one(id, number, who, name)
        };
        // Added with no ID: what first answers with one is another device, never saved by
        // itself; the person's yes saves it.
        assert!(
            !answers(&control, who(1, "Stage"), "Stage"),
            "not taken unasked"
        );
        assert!(!lock(&control.inner).who.contains_key(id));
        control.use_this(&read(&control, id)).unwrap();
        assert!(
            answers(&control, who(1, "Stage"), "Stage"),
            "the one the person took"
        );
        assert_eq!(control.note_of(id), None);
        control.update(id, |d| d.name = "Stage".into());
        // The same one, renamed; and another.
        assert!(answers(&control, who(1, "Stage 1"), "Stage 1"));
        for (other, name) in [(who(2, "Monitors"), "Monitors"), (None, "Monitors")] {
            assert!(!answers(&control, other, name));
            let line = "Another device answers here now (\u{2068}Monitors\u{2069}); was \u{2068}Stage\u{2069}";
            assert_eq!(control.note_of(id).as_deref(), Some(line));
            assert_eq!(control.other(id), Some(("Monitors".into(), "Stage".into())));
            let said = control.found_note().unwrap();
            assert_eq!(
                said,
                "Another device answers where 1 you added did: it says which"
            );
            let refused = control.set_location(id, "Here");
            assert_eq!(refused, Err(CoreError::refused(line)));
        }
        // The old one is back: as before.
        assert!(answers(&control, who(1, "Stage 1"), "Stage 1"));
        assert_eq!((control.note_of(id), control.other(id)), (None, None));
        assert_eq!(
            control.use_this(&read(&control, id)),
            Err(CoreError::NotFound)
        );
        // The other again, and the person means it. After a restart too.
        assert!(!answers(&control, who(2, "Monitors"), "Monitors"));
        control.use_this(&read(&control, id)).unwrap();
        assert_eq!(control.note_of(id), None);
        assert_eq!(control.mirrors()[0].shown_name(), "Monitors");
        assert!(answers(&control, who(2, "Monitors"), "Monitors"));
        control.shutdown();
        let again = |dir: &std::path::Path| {
            let known = crate::known::Known::load(dir.join(crate::known::FILE));
            let nowhere: ReachNow = Arc::new(Reach::default);
            Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, nowhere)
        };
        let control = again(&dir);
        assert_eq!(
            control.mirrors()[0].shown_name(),
            "Monitors",
            "named before it answers"
        );
        assert!(!answers(&control, who(1, "Stage 1"), "Stage 1"));
        assert!(answers(&control, who(2, "Monitors"), "Monitors"));
        assert_eq!(control.note_of(id), None);
        control.shutdown();
        // A list from before it said which device each is: what answers with an ID is another
        // device, never taken unasked; once the person took it, it is that one.
        let file = dir.join(crate::known::FILE);
        std::fs::write(&file, format!("{}\n{id}\n", crate::known::HEAD)).unwrap();
        let control = again(&dir);
        assert!(!answers(&control, who(3, "Foyer"), "Foyer"));
        assert_eq!(control.other(id).map(|o| o.0), Some("Foyer".to_string()));
        control.use_this(&read(&control, id)).unwrap();
        assert!(!answers(&control, who(2, "Monitors"), "Monitors"));
        control.shutdown();
        let control = again(&dir);
        assert!(answers(&control, who(3, "Foyer"), "Foyer"));
        assert_eq!(control.note_of(id), None);
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An engine somebody listens to is not dropped for being silent; let go, it has the
    /// ordinary minute. The network rule drops it all the same.
    #[test]
    fn a_held_engine_stays_while_it_is_silent() {
        let t0 = Instant::now();
        let secs = |n| t0 + Duration::from_secs(n);
        let id = "192.0.2.41:65000";
        let mut found = Found::default();
        let home = || on("192.0.2.77");
        found.judge(&listed(&[id]), &[], &home, t0);
        found.held.insert(id.into());
        let silent = [mirror(id, false)];
        // Four others at its address wait for a place all the while.
        let others = [
            "192.0.2.41:1",
            "192.0.2.41:2",
            "192.0.2.41:3",
            "192.0.2.41:4",
        ];
        for n in (10..=3_600).step_by(10) {
            let (_, drop) = found.judge(&listed(&others), &silent, &home, secs(n));
            assert!(!drop.iter().any(|d| d == id), "dropped at {n} s");
        }
        found.held.clear();
        assert!(found
            .judge(&[], &silent, &home, secs(3_660))
            .1
            .iter()
            .all(|d| d != id));
        assert!(found
            .judge(&[], &silent, &home, secs(3_661))
            .1
            .iter()
            .any(|d| d == id));
        let mut found = Found::default();
        found.judge(&listed(&[id]), &[], &home, t0);
        found.held.insert(id.into());
        let (_, drop) = found.judge(&[], &silent, &|| on("198.51.100.77"), secs(1));
        assert_eq!(drop, [id]);
    }

    /// One pass over a full list (256 of the person's own and 64 found), each device asking for
    /// its row's note after it.
    #[test]
    fn what_is_said_of_320_devices_is_worked_out_in_one_pass() {
        let (_rt, control, dir) = told();
        let mut inner = lock(&control.inner);
        for i in 0..320u32 {
            let id = format!("198.51.{}.{}:65000", i / 250, 1 + i % 250);
            let mut aid = [0; 16];
            // Each tenth says the ID of the one before it.
            let said = if i % 10 == 0 { i.saturating_sub(1) } else { i };
            aid[..4].copy_from_slice(&(said + 1).to_be_bytes());
            let info = Some(DeviceInfoEntry {
                aid,
                ..DeviceInfoEntry::default()
            });
            inner.devices.push(Device {
                info,
                engine: Some(true),
                ..mirror(&id, i % 3 != 0)
            });
            if i < 256 {
                let _ = inner.known.as_mut().unwrap().note(&id);
                inner.found.own.insert(id);
            }
        }
        let mut best = Duration::MAX;
        for _ in 0..20 {
            inner.changed();
            let began = Instant::now();
            let view = inner.view();
            best = best.min(began.elapsed());
            assert_eq!((view.shown.len(), view.same.len()), (320, 31));
        }
        // Asked again, it is the same one: no other pass.
        let view = inner.view();
        assert!(Arc::ptr_eq(&view, &inner.view()));
        drop(inner);
        let began = Instant::now();
        let notes = view
            .shown
            .iter()
            .filter(|id| control.note_of(id).is_some())
            .count();
        let rows = began.elapsed();
        println!("one pass {best:?}, 320 rows' notes {rows:?}");
        assert!(notes >= 62);
        // Ten times as long for a build that is not optimized.
        let most = Duration::from_millis(if cfg!(debug_assertions) { 10 } else { 1 });
        assert!(best < most, "{best:?}");
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_names_addresses_are_tried_in_turns_of_both_kinds_and_all_of_them_over_time() {
        let v6 = |i: u16| SocketAddr::from(([0x2001, 0xdb8, 0, 0, 0, 0, 0, i], 65000));
        let v4 = |i: u8| SocketAddr::from(([192, 0, 2, i], 65000));
        // As a system gives them: IPv6 first.
        let all: Vec<SocketAddr> = (1..=6).map(v6).chain([v4(1)]).collect();
        assert_eq!(turn_of(all.clone(), 0), [v4(1), v6(1), v6(2), v6(3)]);
        let tried: BTreeSet<SocketAddr> = (0..7).flat_map(|n| turn_of(all.clone(), n)).collect();
        assert_eq!(tried.len(), 7);
        assert_eq!(turn_of(all, 1).len(), NAME_ADDRESSES);
        assert_eq!(
            turn_of(vec![v6(1), v4(1)], 5),
            [v4(1), v6(1)],
            "few: always all"
        );
        assert!(turn_of(Vec::new(), 3).is_empty());
    }

    /// What cannot be saved is said, on the device's own row and in the line under the list;
    /// and so is a list that could not be written.
    #[test]
    fn what_is_not_saved_is_said() {
        let (_rt, control, dir) = told();
        control.add("192.0.2.41:65000");
        assert_eq!(control.found_note(), None);
        std::fs::remove_dir_all(&dir).unwrap();
        control.add("192.0.2.42:65000");
        let line = control.found_note().unwrap();
        assert!(
            line.starts_with("The list of your devices could not be saved ("),
            "{line}"
        );
        assert_eq!(control.note_of("192.0.2.41:65000"), None);
        control.add("two words:65000");
        let why = control.note_of("two words:65000").unwrap();
        assert_eq!(why, "not saved: it is no address or name this app can keep");
        assert!(control
            .found_note()
            .unwrap()
            .contains("1 device you added is not saved"));
        control.shutdown();
    }

    /// Past the most kept nothing is let go in silence: the new one is followed, and it is
    /// said that it is not saved.
    #[test]
    fn a_device_added_to_a_full_list_is_followed_and_said_not_to_be_saved() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = std::env::temp_dir().join(format!("anyway-full-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(crate::known::FILE);
        let most = crate::known::OWN_MOST;
        let lines: String = (0..most)
            .map(|i| format!("amp{i}.invalid:65000\n"))
            .collect();
        std::fs::write(&file, format!("{}\n{lines}", crate::known::HEAD)).unwrap();
        let known = crate::known::Known::load(file);
        let nowhere: ReachNow = Arc::new(Reach::default);
        let control = Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, nowhere);
        assert_eq!(
            (control.snapshot().len(), control.found_note()),
            (most, None)
        );
        control.add("new.invalid:65000");
        assert_eq!(control.snapshot().len(), most + 1);
        assert_eq!(control.found_note(), unsaved_line(1));
        assert!(control
            .note_of("new.invalid:65000")
            .unwrap()
            .starts_with("not saved: this app keeps 256"));
        control
            .forget(&read(&control, "amp7.invalid:65000"))
            .unwrap();
        assert_eq!(control.found_note(), None, "there is room");
        let kept = std::fs::read_to_string(dir.join(crate::known::FILE)).unwrap();
        assert!(kept.ends_with("\nnew.invalid:65000\n") && !kept.contains("amp7."));
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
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
            control.look(&mut inner, Instant::now());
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
        // Added by the person: theirs on any network, and saved at once.
        control.add_address("192.0.2.41", 65000);
        let saved = std::fs::read_to_string(&file).unwrap();
        let devices = saved.lines().filter(|line| !line.starts_with("# answers"));
        let devices: Vec<&str> = devices.collect();
        assert_eq!(devices.join("\n") + "\n", format!("{list}{id}\n"));
        control.add_address("192.0.2.42", 65000);
        assert!(control.may_connect(id));
        {
            let mut inner = lock(&control.inner);
            let (newer, _) = inner.tasks[id];
            assert!(
                inner.reached(id, newer - 1).is_none(),
                "an older task of its"
            );
            assert!(inner.reached(id, newer).is_some(), "last of the list again");
        }
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The phone's own browser and an engine's list disagree on a device's name: the name the
    /// phone heard itself is kept.
    #[test]
    fn a_name_the_phone_heard_is_not_overwritten_by_an_engines_list() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let reach: ReachNow = Arc::new(|| on("192.0.2.77"));
        let dir = std::env::temp_dir().join(format!("anyway-two-names-{}", std::process::id()));
        let known = crate::known::Known::load(dir.join("none"));
        let control = Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, reach);
        let (id, engine) = ("192.0.2.41:65000", "192.0.2.9:65000");
        control.found_nearby("192.0.2.41", 65000, "Amp".into());
        control.mirror(&mut lock(&control.inner), engine.into(), String::new());
        control.update(engine, |d| {
            (d.engine, d.reachable) = (Some(true), true);
            d.devices_found = vec![FoundDeviceEntry {
                name: "Desk".into(),
                ..found_entry(id)
            }];
        });
        control.look(&mut lock(&control.inner), Instant::now());
        let found_name = |c: &Control| {
            let inner = lock(&c.inner);
            inner
                .devices
                .iter()
                .find(|d| d.id == id)
                .map(|d| d.found_name.clone())
        };
        assert_eq!(
            found_name(&control).as_deref(),
            Some("Amp"),
            "the phone's own"
        );
        control.shutdown();
    }

    /// A device heard again by another name, by the phone's browser or in an engine's list, is
    /// shown and judged by the new one.
    #[test]
    fn a_device_heard_by_a_new_name_takes_it() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let reach: ReachNow = Arc::new(|| on("192.0.2.77"));
        let dir = std::env::temp_dir().join(format!("anyway-renamed-{}", std::process::id()));
        let known = crate::known::Known::load(dir.join("none"));
        let control = Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, reach);
        let id = "192.0.2.41:65000";
        let found = |c: &Control| {
            let inner = lock(&c.inner);
            let d = inner.devices.iter().find(|d| d.id == id);
            d.map(|d| d.found_name.clone())
        };
        control.found_nearby("192.0.2.41", 65000, "Amp".into());
        assert_eq!(found(&control).as_deref(), Some("Amp"));
        control.found_nearby("192.0.2.41", 65000, "Desk".into());
        assert_eq!(found(&control).as_deref(), Some("Desk"));
        control.found_nearby("192.0.2.41", 65000, String::new());
        assert_eq!(
            found(&control).as_deref(),
            Some("Desk"),
            "no name says nothing new"
        );
        control.shutdown();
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

    /// What the phone hears at an address (its browser, or an engine's list) never renames one
    /// of the person's own: after a restart, while it is off, one announcement of another name
    /// there would put that name on the row, and on the question before Forget.
    #[test]
    fn what_is_heard_at_an_address_never_renames_the_persons_own() {
        let (_rt, control, _dir) = told();
        let (id, engine) = ("192.0.2.41:65000", "192.0.2.9:65000");
        control.add(id);
        lock(&control.inner).stop(id);
        control.update(id, |d| d.found_name = "Alpha".into());
        control.found_nearby("192.0.2.41", 65000, "Bravo".into());
        control.mirror(&mut lock(&control.inner), engine.into(), String::new());
        lock(&control.inner).stop(engine);
        control.update(engine, |d| {
            (d.engine, d.reachable) = (Some(true), true);
            d.devices_found = vec![FoundDeviceEntry {
                name: "Bravo".into(),
                ..found_entry(id)
            }];
        });
        control.look(&mut lock(&control.inner), Instant::now());
        assert_eq!(control.saved_as(id).unwrap().name, "Alpha");
        assert_eq!(control.shown_now(id).unwrap().name, "Alpha");
        control.shutdown();
    }

    /// A Dante device that any engine mirrored lists is set up in Dante Controller, also when
    /// that engine is not shown (one of the person's own answers at its address).
    #[test]
    fn a_dante_device_listed_by_an_engine_not_shown_is_still_refused() {
        let (_rt, control, _dir) = told();
        let (name, at) = ("stage.invalid:65000", "192.0.2.41:65000");
        control.add(name);
        lock(&control.inner).stop(name);
        lock(&control.inner)
            .at
            .insert(name.into(), at.parse().unwrap());
        control.update(name, |d| (d.engine, d.reachable) = (Some(true), true));
        control.mirror(&mut lock(&control.inner), at.into(), String::new());
        lock(&control.inner).stop(at);
        control.update(at, |d| {
            (d.engine, d.reachable) = (Some(true), true);
            d.devices_found = vec![FoundDeviceEntry {
                name: "Stage box".into(),
                caps: 1 << anyway_control_face::numbers::caps::DANTE_FOUND,
                ..found_entry("192.0.2.60:4440")
            }];
        });
        assert!(!control.snapshot().iter().any(|d| d.id == at), "not shown");
        let dante = model::dante_found(&control.mirrors());
        let id = dante[0].id.clone();
        assert_eq!(
            control.not_dante(&id, "set up in Dante Controller"),
            Err(CoreError::refused("set up in Dante Controller"))
        );
        control.shutdown();
    }

    /// One kept from a list of an earlier version, which did not say whose each was, can be
    /// forgotten; one only found cannot, nor one that is not there.
    #[test]
    fn one_kept_from_an_old_list_can_be_forgotten() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let reach: ReachNow = Arc::new(|| on("192.0.2.77"));
        let dir = std::env::temp_dir().join(format!("anyway-old-list-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(crate::known::FILE);
        std::fs::write(&file, "192.0.2.41:65000\n").unwrap();
        let known = crate::known::Known::load(file);
        let control = Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, reach);
        let id = "192.0.2.41:65000";
        assert!(
            !lock(&control.inner).found.is_own(id),
            "not said to be theirs"
        );
        assert!(control.can_forget(id));
        control.found_nearby("192.0.2.42", 65000, "Desk".into());
        assert!(!control.can_forget("192.0.2.42:65000"));
        assert!(!control.can_forget("192.0.2.99:65000"));
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With a device ID, the ID decides: another ID is refused whatever the name, and the
    /// same one is added without being asked again.
    #[test]
    fn a_device_with_an_id_is_told_by_it() {
        let (_rt, control, _dir) = told();
        let id = "192.0.2.41:65000";
        control.found_nearby("192.0.2.41", 65000, "Amp".into());
        says(&control, id, true, [1; 16]);
        control.update(id, |d| d.name = "Amp".into());
        let read = control.shown_now(id).unwrap();
        says(&control, id, true, [2; 16]);
        control.update(id, |d| d.name = "Amp".into());
        assert_eq!(control.add_shown(&read), Err(changed_since(&read, "Amp")));
        // It says no ID now: an impostor says nothing.
        lock(&control.inner).stop(id);
        control.update(id, |d| d.info = None);
        assert_eq!(control.add_shown(&read), Err(another_here(&read, "Amp")));
        says(&control, id, true, [1; 16]);
        assert_eq!(control.add_shown(&read), Ok(()));
        control.shutdown();
    }

    /// Pairing where another device ID is saved puts the new one in its place only on the
    /// person's word with both names before them (`replaces`, the saved one as they read it).
    #[test]
    fn pairing_in_place_of_another_saved_device_needs_the_persons_word() {
        let (_rt, control, _dir) = told();
        let id = "192.0.2.41:65000";
        let stage = crate::known::Who::new([1; 16], "Stage");
        control.add_who(id, stage);
        lock(&control.inner).stop(id);
        control.update(id, |d| d.found_name = "Stage".into());
        let desk = Shown {
            id: id.into(),
            at: id.into(),
            aid: Some([2; 16]),
            name: "Desk".into(),
            conn: 0,
        };
        let saved = control.replaces(&desk).unwrap();
        assert_eq!((saved.name.as_str(), saved.aid), ("Stage", Some([1; 16])));
        let refused = Err(saved_here(&saved, &desk));
        assert_eq!(control.pair_shown(&desk, Some(desk.clone()), None), refused);
        let third = Shown {
            aid: Some([3; 16]),
            ..saved.clone()
        };
        assert_eq!(
            control.pair_shown(&desk, Some(desk.clone()), Some(&third)),
            refused
        );
        assert_eq!(
            control.pair_shown(&desk, Some(desk.clone()), Some(&saved)),
            Ok(id.to_string())
        );
        assert_eq!(
            lock(&control.inner).who.get(id).map(|w| w.aid),
            Some([2; 16])
        );
        assert_eq!(control.replaces(&desk), None, "the same one now");
        control.shutdown();
    }

    /// The Connect question, a line each: for a link not asked yet, what the code says; for the
    /// engine that answered, its name and address; both names when the code claimed another;
    /// and the one it replaces when another is saved there.
    #[test]
    fn the_connect_question_says_what_answered_and_what_it_replaces() {
        let at = vec!["192.0.2.10:65000".to_string()];
        let i = |s: &str| format!("\u{2068}{s}\u{2069}");
        assert_eq!(
            connect_lines("Desk", &at, None, None),
            [
                format!("Name: {}", i("Desk")),
                "The code points to 192.0.2.10:65000.".into()
            ]
        );
        assert_eq!(
            connect_lines("", &at, None, None),
            ["The code points to 192.0.2.10:65000."]
        );
        let shown = |name: &str| Shown {
            id: at[0].clone(),
            at: at[0].clone(),
            aid: Some([2; 16]),
            name: name.into(),
            conn: 0,
        };
        assert_eq!(
            connect_lines("Desk", &at, Some(&shown("Desk")), None),
            [
                format!("Name: {}", i("Desk")),
                "Address: 192.0.2.10:65000".into()
            ]
        );
        assert_eq!(
            connect_lines("Desk", &at, Some(&shown("Impostor")), None),
            [
                format!("Name: {}", i("Impostor")),
                format!(
                    "The code says {}; the engine answers as {}",
                    i("Desk"),
                    i("Impostor")
                ),
                "Address: 192.0.2.10:65000".into()
            ]
        );
        let stage = shown("Stage");
        assert_eq!(
            connect_lines("", &at, Some(&shown("Desk")), Some(&stage)),
            [
                format!("Name: {}", i("Desk")),
                "Address: 192.0.2.10:65000".into(),
                format!("In place of {}, saved at this address", i("Stage")),
            ]
        );
    }

    /// An act on a device that says no device ID is done only as it was read on the connection
    /// up now, by the same name: never by its name or address alone. The yes holds for that
    /// connection. The interface (scope) of an IPv6 address is kept.
    #[test]
    fn an_act_on_a_device_without_an_id_needs_who_answers_now() {
        let (_rt, control, _dir) = told();
        let (id, bare) = (
            format!("[{:x}::1%4]:65000", 0xfe80),
            format!("[{:x}::1]:65000", 0xfe80),
        );
        let id = id.as_str();
        control.mirror(&mut lock(&control.inner), id.into(), "Amp".into());
        connects(&control, id, "Amp", None);
        let read = control.shown_now(id).unwrap();
        assert_eq!(read.aid, None);
        let unread = Shown {
            conn: 0,
            ..read.clone()
        };
        assert_eq!(control.add_shown(&unread), Err(read_again(&unread)));
        let desk = Shown {
            name: "Desk".into(),
            ..read.clone()
        };
        assert_eq!(control.add_shown(&desk), Err(another_here(&desk, "Amp")));
        assert_eq!(control.add_shown(&read), Ok(()));
        assert!(lock(&control.inner).found.is_own(id));
        assert!(
            !lock(&control.inner).found.is_own(&bare),
            "its interface kept"
        );
        assert_eq!(
            lock(&control.inner).names.get(id).map(String::as_str),
            Some("Amp")
        );
        assert!(!control.needs_yes(id), "the yes holds for this connection");
        control.shutdown();
    }

    /// "Use this one" where another device that says no ID answers: only as read on the
    /// connection up now.
    #[test]
    fn use_this_one_on_a_device_without_an_id_works_as_read_on_this_connection() {
        let (_rt, control, _dir) = told();
        let id = "192.0.2.41:65000";
        control.add(id);
        connects(&control, id, "Monitors", None);
        lock(&control.inner).strangers.insert(
            id.into(),
            Stranger {
                who: None,
                name: "Monitors".into(),
            },
        );
        let read = control.shown_now(id).unwrap();
        assert_eq!((read.name.as_str(), read.aid), ("Monitors", None));
        let unread = Shown {
            conn: 0,
            ..read.clone()
        };
        assert_eq!(control.use_this(&unread), Err(read_again(&unread)));
        assert_eq!(control.use_this(&read), Ok(()));
        let inner = lock(&control.inner);
        assert!(!inner.strangers.contains_key(id));
        assert_eq!(inner.names.get(id).map(String::as_str), Some("Monitors"));
        drop(inner);
        control.shutdown();
    }

    /// Pairing where one of the person's own that says no ID is saved (also from an older list
    /// with no name kept) always asks, naming the saved one and what answers now, whatever
    /// either has: a name is no proof. With a device ID saved, the same ID goes through.
    #[test]
    fn pairing_over_a_saved_device_without_an_id_asks_whatever_either_has() {
        let (_rt, control, dir) = told();
        let id = "192.0.2.41:65000";
        let shown = |name: &str, aid: Option<[u8; 16]>| Shown {
            id: id.into(),
            at: id.into(),
            aid,
            name: name.into(),
            conn: 0,
        };
        control.add(id);
        lock(&control.inner).stop(id);
        let asks = |control: &Control| {
            for new in [
                shown("Stage", Some([2; 16])),
                shown("Desk", None),
                shown("", None),
            ] {
                let saved = control.replaces(&new).expect("it asks");
                assert_eq!(saved.aid, None);
                assert_eq!(
                    control.pair_shown(&new, Some(new.clone()), None),
                    Err(saved_here(&saved, &new))
                );
            }
        };
        asks(&control);
        // A list kept by an older version: no name beside it.
        control.shutdown();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let reach: ReachNow = Arc::new(|| on("192.0.2.77"));
        let known = crate::known::Known::load(dir.join(crate::known::FILE));
        let control = Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, reach);
        lock(&control.inner).stop(id);
        asks(&control);
        let desk = shown("Desk", None);
        let saved = control.replaces(&desk).unwrap();
        assert_eq!(
            control.pair_shown(&desk, Some(desk.clone()), Some(&saved)),
            Ok(id.to_string())
        );
        assert_eq!(
            lock(&control.inner).names.get(id).map(String::as_str),
            Some("Desk")
        );
        let again = control
            .replaces(&desk)
            .expect("over itself too: a name is no proof");
        assert_eq!(again.name, "Desk");
        let stage = shown("Stage", Some([2; 16]));
        let saved = control.replaces(&stage).unwrap();
        assert_eq!(
            control.pair_shown(&stage, Some(stage.clone()), Some(&saved)),
            Ok(id.to_string())
        );
        assert_eq!(control.replaces(&stage), None, "the same ID");
        assert!(!lock(&control.inner).names.contains_key(id));
        control.shutdown();
    }

    /// An engine that says no ID is paired as it answered when asked: what answers at the
    /// second ask must be what the first showed (no name, a name, no ID); else nothing is done.
    #[test]
    fn an_engine_without_an_id_is_paired_as_it_answered() {
        let (_rt, control, _dir) = told();
        let id = "192.0.2.41:65000";
        let shown = |name: &str, aid: Option<[u8; 16]>| Shown {
            id: id.into(),
            at: id.into(),
            aid,
            name: name.into(),
            conn: 0,
        };
        let desk = shown("Desk", None);
        assert_eq!(
            control.pair_shown(&desk, None, None),
            Err(CoreError::Unreachable)
        );
        let bar = shown("Bar", None);
        assert_eq!(
            control.pair_shown(&desk, Some(bar), None),
            Err(another_here(&desk, "Bar"))
        );
        let with_id = shown("Desk", Some([2; 16]));
        assert_eq!(
            control.pair_shown(&desk, Some(with_id.clone()), None),
            Err(another_here(&desk, "Desk"))
        );
        assert_eq!(
            control.pair_shown(&with_id, Some(desk.clone()), None),
            Err(another_here(&with_id, "Desk"))
        );
        // Neither an ID nor a name: shown so, and asked; paired as it answered.
        let nameless = shown("", None);
        assert_eq!(
            control.pair_shown(&nameless, Some(nameless.clone()), None),
            Ok(id.to_string())
        );
        control.shutdown();
    }

    /// One that says no ID and answers by another name is seen by it, but the name saved is
    /// the one the person said yes to: nothing it says is saved as who it is.
    #[test]
    fn a_rename_of_a_device_without_an_id_is_shown_not_saved() {
        let (_rt, control, dir) = told();
        let id = "192.0.2.41:65000";
        let answers = |control: &Control, name: &str| {
            let number = task(control, id);
            control.is_the_one(id, number, None, name)
        };
        assert_eq!(
            control.add_address("192.0.2.41", 65000).as_deref(),
            Some(ADDED_ASKS)
        );
        let file = dir.join(crate::known::FILE);
        for name in ["Amp", "Desk", " "] {
            assert!(answers(&control, name), "seen");
            assert!(!std::fs::read_to_string(&file).unwrap().contains("# name"));
        }
        assert_eq!(lock(&control.inner).names.get(id), None);
        control.shutdown();
    }

    /// What a question shows of a device as it answered: its address, its name or that it gives
    /// none.
    #[test]
    fn a_question_shows_a_device_with_no_name_so() {
        let at = "192.0.2.10:65000".to_string();
        let shown = |name: &str| Shown {
            id: at.clone(),
            at: at.clone(),
            aid: None,
            name: name.into(),
            conn: 0,
        };
        assert_eq!(
            shown_lines(&shown("")),
            [format!("Address: {at}"), GIVES_NO_NAME.to_string()]
        );
        assert_eq!(
            shown_lines(&shown("Amp")),
            [
                format!("Address: {at}"),
                "Name: \u{2068}Amp\u{2069}".to_string()
            ]
        );
        let lines = connect_lines("", std::slice::from_ref(&at), Some(&shown("")), None);
        assert_eq!(
            lines,
            [format!("Name: {GIVES_NO_NAME}"), format!("Address: {at}")]
        );
    }

    /// Device `id` connects anew, saying `name` and `aid`, as `run` and `session` see it.
    fn connects(control: &Control, id: &str, name: &str, aid: Option<[u8; 16]>) {
        {
            let mut inner = lock(&control.inner);
            inner.stop(id);
            inner.conn_serial += 1;
            let serial = inner.conn_serial;
            inner.conns.insert(id.into(), serial);
        }
        control.update(id, |d| {
            (d.engine, d.reachable, d.name) = (Some(true), true, name.into());
            d.info = aid.map(|aid| DeviceInfoEntry {
                aid,
                ..DeviceInfoEntry::default()
            });
        });
    }

    /// A task number for device `id`, as `run` holds one while it is connected.
    fn task(control: &Control, id: &str) -> u64 {
        let mut inner = lock(&control.inner);
        inner.task_number += 1;
        let number = inner.task_number;
        let idle = control.rt.spawn(std::future::pending());
        inner.tasks.insert(id.into(), (number, idle));
        number
    }

    /// Finding 1: what the person read of Alpha (no device ID) does nothing once Bravo has taken
    /// its place at the same address: the yes is for the connection it was read on.
    #[test]
    fn a_yes_read_before_a_swap_acts_on_nothing() {
        let (_rt, control, _dir) = told();
        let id = "192.0.2.41:65000";
        control.mirror(&mut lock(&control.inner), id.into(), "Alpha".into());
        connects(&control, id, "Alpha", None);
        let alpha = control.shown_now(id).unwrap();
        assert_ne!(alpha.conn, 0);
        connects(&control, id, "Bravo", None);
        assert!(matches!(
            control.add_shown(&alpha),
            Err(CoreError::Refused { .. })
        ));
        assert!(matches!(
            control.allow_changes(&alpha),
            Err(CoreError::Refused { .. })
        ));
        assert!(!lock(&control.inner).found.is_own(id));
        // As Bravo was read on this connection: done.
        let bravo = control.shown_now(id).unwrap();
        assert_eq!(control.add_shown(&bravo), Ok(()));
        assert!(!control.needs_yes(id), "the yes was for this connection");
        connects(&control, id, "Bravo", None);
        assert!(control.needs_yes(id), "and dies with it");
        control.shutdown();
    }

    /// Finding 2: Alpha (no ID) saved; Bravo (no ID) at its address is seen, but nothing is
    /// written there before the person's yes on this connection, which dies with it and when
    /// another name appears. Charlie, with an ID, is another device, and its ID is never saved.
    #[test]
    fn changes_to_a_device_without_an_id_need_a_yes_for_this_connection() {
        let (_rt, control, _dir) = told();
        let id = "192.0.2.41:65000";
        control.add(id);
        connects(&control, id, "Alpha", None);
        assert!(control.needs_yes(id));
        control
            .allow_changes(&control.shown_now(id).unwrap())
            .unwrap();
        assert!(!control.needs_yes(id));
        // Another name on the same connection: asked again.
        control.update(id, |d| d.name = "Delta".into());
        assert!(control.needs_yes(id));
        control
            .allow_changes(&control.shown_now(id).unwrap())
            .unwrap();
        // Bravo, on a new connection: asked again.
        connects(&control, id, "Bravo", None);
        assert!(control.needs_yes(id));
        // Charlie says an ID: another device, never saved by itself.
        let charlie = crate::known::Who::new([3; 16], "Charlie");
        let number = task(&control, id);
        assert!(!control.is_the_one(id, number, charlie, "Charlie"));
        assert!(!lock(&control.inner).who.contains_key(id));
        // Typed, and never heard by a name: asked whether it is the one.
        let note = control.note_of(id).unwrap();
        assert_eq!(note, "\u{2068}Charlie\u{2069} answers here. Use it?");
        assert!(matches!(
            control.set_location(id, "Here"),
            Err(CoreError::Refused { .. })
        ));
        control.shutdown();
    }

    /// Finding 4: an old list's entry with a name kept beside it does not change hands: the
    /// name is for showing. Bravo there is seen, its name not saved, and nothing is written
    /// before a yes; Delta, with an ID, is another device.
    #[test]
    fn a_name_kept_in_the_list_is_no_identity() {
        let (rt, control, dir) = told();
        control.shutdown();
        let id = "192.0.2.41:65000";
        let file = dir.join(crate::known::FILE);
        std::fs::write(
            &file,
            format!("{}\n{id}\n# name Alpha\n", crate::known::HEAD),
        )
        .unwrap();
        let known = crate::known::Known::load(file.clone());
        let nowhere: ReachNow = Arc::new(Reach::default);
        let control = Control::remembering(rt.handle().clone(), Arc::new(|| {}), known, nowhere);
        assert_eq!(control.saved_as(id).unwrap().name, "Alpha", "shown");
        connects(&control, id, "Bravo", None);
        let number = task(&control, id);
        assert!(control.is_the_one(id, number, None, "Bravo"), "seen");
        assert_eq!(control.saved_as(id).unwrap().name, "Alpha");
        assert!(!std::fs::read_to_string(&file).unwrap().contains("Bravo"));
        assert!(control.needs_yes(id));
        let delta = crate::known::Who::new([4; 16], "Delta");
        assert!(!control.is_the_one(id, number, delta, "Delta"));
        assert!(!lock(&control.inner).who.contains_key(id));
        control.shutdown();
    }

    /// What a device said of itself is of the connection it said it on: a read that says no
    /// device info leaves none, and none is kept once the connection is lost.
    #[test]
    fn a_device_id_is_of_the_connection_it_was_said_on() {
        let (_rt, control, _dir) = told();
        let id = "192.0.2.41:65000";
        control.mirror(&mut lock(&control.inner), id.into(), "Alpha".into());
        connects(&control, id, "Alpha", Some([1; 16]));
        let read = Read {
            device: Some(DeviceRead {
                info: None,
                states: Vec::new(),
                send_states: Vec::new(),
                device_states: Vec::new(),
                clock: None,
            }),
            ..Read::default()
        };
        control.update(id, |d| read.apply(d));
        assert!(control.snapshot()[0].info.is_none(), "carried over");
        connects(&control, id, "Alpha", Some([1; 16]));
        let number = task(&control, id);
        assert!(control.lost(id, number));
        assert!(
            control.snapshot()[0].info.is_none(),
            "kept past the connection"
        );
        control.shutdown();
    }

    /// A device ID said is no reason to skip the yes: only the one saved for the person's own
    /// device. One found that says an ID needs the yes; the person's own with the ID saved does
    /// not, and with another ID it is another device.
    #[test]
    fn only_the_saved_id_of_ones_own_skips_the_yes() {
        let (_rt, control, _dir) = told();
        let found = "192.0.2.42:65000";
        control.mirror(&mut lock(&control.inner), found.into(), "Found".into());
        connects(&control, found, "Found", Some([7; 16]));
        assert!(control.needs_yes(found), "an ID said is not one saved");
        let id = "192.0.2.41:65000";
        control.add(id);
        let who = crate::known::Who::new([1; 16], "Alpha");
        lock(&control.inner).who.insert(id.into(), who.unwrap());
        connects(&control, id, "Alpha", Some([1; 16]));
        assert!(!control.needs_yes(id), "its own, by the ID saved");
        control.shutdown();
    }

    /// A read that changes the device ID during a session is judged again: one of the person's
    /// own saved with no ID that now says one, or says another than the one saved, is another
    /// device answering here, and that session ends.
    #[test]
    fn a_device_id_changed_in_a_session_is_judged_again() {
        let (_rt, control, _dir) = told();
        let info = |aid: [u8; 16]| DeviceInfoEntry {
            aid,
            ..DeviceInfoEntry::default()
        };
        for (id, saved) in [
            ("192.0.2.41:65000", None),
            ("192.0.2.43:65000", Some([1; 16])),
        ] {
            control.add(id);
            if let Some(aid) = saved {
                let who = crate::known::Who::new(aid, "Alpha").unwrap();
                lock(&control.inner).who.insert(id.into(), who);
            }
            connects(&control, id, "Alpha", saved);
            assert!(control.other(id).is_none());
            control.update(id, |d| d.info = Some(info([9; 16])));
            assert!(control.other(id).is_some(), "{id}: taken for the one saved");
            assert!(!lock(&control.inner)
                .who
                .get(id)
                .is_some_and(|w| w.aid == [9; 16]));
            // Saved with no ID and never heard: what answers may be it, and is asked about so.
            let line = match saved {
                None => "\u{2068}Alpha\u{2069} answers here. Use it?",
                Some(_) => "Another device answers here now (\u{2068}Alpha\u{2069}); was \u{2068}Alpha\u{2069}",
            };
            let note = control.note_of(id).unwrap();
            assert_eq!(note.lines().next(), Some(line), "{note}");
        }
        control.shutdown();
    }

    /// A yes was to who answered on the network the phone was on: on another one by the write,
    /// the write is refused.
    #[test]
    fn a_network_change_between_the_yes_and_the_write_asks_again() {
        let (_rt, control, _dir) = told();
        let id = "192.0.2.41:65000";
        control.add(id);
        connects(&control, id, "Alpha", None);
        control
            .allow_changes(&control.shown_now(id).unwrap())
            .unwrap();
        assert!(!control.needs_yes(id));
        let elsewhere: ReachNow = Arc::new(|| on("198.51.100.77"));
        lock(&control.inner).reach = Some(elsewhere);
        assert!(control.needs_yes(id), "the yes was on the network before");
        control.shutdown();
    }
    /// The phone's send is deleted only on the connection it was made on: on the next one
    /// nothing is sent (here none could be: no client is up, so any try is Unreachable).
    #[test]
    fn a_send_is_deleted_only_on_its_own_connection() {
        let (_rt, control, _dir) = told();
        let id = "192.0.2.41:65000";
        control.mirror(&mut lock(&control.inner), id.into(), "Alpha".into());
        connects(&control, id, "Alpha", None);
        let first = control.conn_of(id).unwrap();
        assert_eq!(
            control.delete_endpoint(id, 5, first),
            Err(CoreError::Unreachable),
            "tried"
        );
        connects(&control, id, "Bravo", None);
        assert_eq!(
            control.delete_endpoint(id, 5, first),
            Ok(()),
            "nothing sent"
        );
        control.shutdown();
    }

    /// A yes carried to the connection an act opens holds only at the address the person read
    /// it answer at: a name that leads elsewhere by then gets none.
    #[test]
    fn a_carried_yes_holds_only_at_the_address_read() {
        let (_rt, control, _dir) = told();
        let id = "amp.invalid:65000";
        control.add(id);
        for (later, holds) in [("192.0.2.42:65000", false), ("192.0.2.41:65000", true)] {
            lock(&control.inner)
                .at
                .insert(id.into(), "192.0.2.41:65000".parse().unwrap());
            connects(&control, id, "Alpha", None);
            let shown = control.shown_now(id).unwrap();
            assert_eq!(shown.at, "192.0.2.41:65000");
            lock(&control.inner).carry(id, &shown);
            {
                // The connection the act opens, to where the name leads now.
                let mut inner = lock(&control.inner);
                inner.at.insert(id.into(), later.parse().unwrap());
                inner.conn_serial += 1;
                let serial = inner.conn_serial;
                inner.conns.insert(id.into(), serial);
            }
            let number = task(&control, id);
            assert!(control.is_the_one(id, number, None, "Alpha"));
            assert_eq!(control.needs_yes(id), !holds, "at {later}");
        }
        control.shutdown();
    }

    /// One of the person's own taken once with no ID and a blank name (so no name is saved) has
    /// answered: what answers there later with an ID is another device, said so, not a first
    /// answer.
    #[test]
    fn one_taken_once_with_a_blank_name_is_no_first_answer() {
        let (_rt, control, _dir) = told();
        let id = "192.0.2.41:65000";
        control.add(id);
        let number = task(&control, id);
        assert!(control.is_the_one(id, number, None, " "));
        control.update(id, |d| d.reachable = true);
        let note = lock(&control.inner).reached(id, number);
        drop(note);
        let charlie = crate::known::Who::new([3; 16], "Charlie");
        let number = task(&control, id);
        assert!(!control.is_the_one(id, number, charlie, "Charlie"));
        let note = control.note_of(id).unwrap();
        assert!(note.starts_with("Another device answers here"), "{note}");
        control.shutdown();
    }

    /// A yes carried to the next connection goes with Forget: added again and reconnected, the
    /// device needs the yes.
    #[test]
    fn a_carried_yes_goes_with_forget() {
        let (_rt, control, _dir) = told();
        let id = "192.0.2.41:65000";
        control.add(id);
        connects(&control, id, "Alpha", None);
        let shown = control.shown_now(id).unwrap();
        lock(&control.inner).carry(id, &shown);
        control.forget(&control.saved_as(id).unwrap()).unwrap();
        control.add(id);
        {
            let mut inner = lock(&control.inner);
            inner.conn_serial += 1;
            let serial = inner.conn_serial;
            inner.conns.insert(id.into(), serial);
        }
        control.update(id, |d| {
            (d.engine, d.reachable, d.name) = (Some(true), true, "Alpha".into())
        });
        let number = task(&control, id);
        assert!(control.is_the_one(id, number, None, "Alpha"));
        assert!(control.needs_yes(id), "the yes outlived Forget");
        control.shutdown();
    }

    /// A read of something else on the device, asked for later and answered first, does not keep
    /// the endpoints out that a write has asked for: it would be planned from an old picture.
    #[test]
    fn a_later_read_without_endpoints_keeps_none_out() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let control = Control::new(rt.handle().clone(), Arc::new(|| {}));
        let id = "192.0.2.9:65000";
        control.add(id);
        let (asked, later) = (control.ticket(id), control.ticket(id));
        let name = Read {
            name: Some("Desk".into()),
            ..Read::default()
        };
        control.apply_read(id, later, name, |_| {});
        let endpoints = Read {
            transport: Some((Vec::new(), Vec::new(), Vec::new())),
            ..Read::default()
        };
        control.apply_read(id, asked, endpoints, |_| {});
        let d = control.mirrors().remove(0);
        assert_eq!((d.name.as_str(), d.endpoints), ("Desk", Some(Vec::new())));
    }

    /// What was found of one connection says nothing of the next: the engine's silence is not
    /// noted once that connection has gone, however late the one who watched it comes.
    #[test]
    fn a_silence_does_not_outlive_its_connection() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let control = Control::new(rt.handle().clone(), Arc::new(|| {}));
        let id = "192.0.2.9:65000";
        control.add(id);
        let number = task(&control, id);
        let connect = |conn: u64| {
            lock(&control.inner).conns.insert(id.into(), conn);
        };
        let old = Some(Old {
            good: 5_000,
            now_and_then: false,
        });
        connect(1);
        assert!(control.set_old(id, number, 1, old));
        assert_eq!(control.old().len(), 1);
        // The connection goes, and the silence with it.
        lock(&control.inner).conns.remove(id);
        assert!(control.lost(id, number));
        assert!(control.old().is_empty());
        assert!(!control.set_old(id, number, 1, old), "none is up");
        connect(2);
        assert!(!control.set_old(id, number, 1, old), "another is up");
        assert!(control.old().is_empty());
        assert!(control.set_old(id, number, 2, old));
    }
}
