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
//! in which it still could be. An engine with the object `Anyway Routes` is sent only the entries
//! that differ (`single`), so what somebody else does to another output of the same stream
//! stands. One without it gets whole maps, as before: where it says in time that somebody was
//! there, the person is told ([`words::SOMEBODY`]). The wait for the writes before it is [`TURN_WAIT`] at most; from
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
//! endpoints over newer ones. The same holds for its Dante output blocks, which a pick on one of their channels
//! is planned from.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::report::{self, Answer, Got, ReportEngine, ReportFile};
use anyway_control_client::generated::calls::{
    oca_device_manager, oca_identification_actuator, oca_worker,
};
use anyway_control_client::generated::events::oca_root::PROPERTY_CHANGED;
use anyway_control_client::generated::OcaMediaTransportApplicationProxy;
use anyway_control_client::model::{
    OcaIODirection, OcaMediaStreamEndpointCommand, OcaMediaStreamEndpointState, OcaMultiMap,
    OcaPortID, OcaStatus,
};
use anyway_control_client::ocp1::{from_bytes, Decode, Encode, Params};
use anyway_control_client::{generic, Call, Caller, Error, Limits};
use anyway_control_face::numbers::{device as dv, engine as en, objects, roles, routes};
use anyway_control_face::wire::{
    AccessEntry, AlertEntry, CheckEntry, DanteBlockEntry, DanteBlocksEntry, DanteSourceEntry,
    DeviceClockEntry, DeviceInfoEntry, DeviceStateEntry, FoundDeviceEntry, HealthEntry,
    LatencyEntry, OutputGroupEntry, ReportEntry, SendStateEntry, SetEntry, SetHeadEntry,
    StateEntry, StreamSeenEntry, TakeAnswerEntry, TakeEntry,
};
use anyway_control_net::controller::connect_tcp;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

use crate::api::CoreError;
use anyway_route_core::health::AlertKind;
use anyway_route_core::reach::Reach;
use anyway_route_core::view::location::Location;
use anyway_route_core::view::ready::{self, Checks};
use anyway_route_core::view::{self as model, Device};

use crate::known::{given, unix_s};
use crate::line::Link;
pub use crate::talk::Old;
use crate::used::{Is, Used};
use crate::words;

pub(crate) mod single;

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
    /// Whether each engine is asked for what its device page says of it: its model and version, its
    /// pages' addresses, and what this controller may do there.
    pub facts: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            keep_alive_ms: KEEP_ALIVE_MS,
            retry_most: RETRY_MOST,
            found_most: FOUND_MOST,
            anyway_first: false,
            web_page: false,
            facts: true,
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
pub const UNANSWERED: &str = "No answer. It may have been made: look before you press again.";

/// The same of a send to the phone: what the engine may have made of it ends with the
/// connection, so there is nothing to look for.
const SEND_UNANSWERED: &str = "no answer from the engine: try again";

/// What is said of a write whose turn did not come in [`TURN_WAIT`].
const TURN_MISSED: &str = "Not made: the engine is busy with the changes before it. Press again.";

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
/// How often an engine is asked how far off its clock is, while that is on the screen: as often
/// as the routing page does.
pub const CLOCK_POLL: Duration = Duration::from_secs(2);
const PAGES_MOST: u32 = 32;
/// The Dante output blocks of one page: an engine gives no more.
const BLOCKS_PAGE: u16 = 8;
/// How often they are read from the first again as they changed between two pages.
const BLOCKS_AGAIN: u32 = 2;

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

/// How long a device that was only found and never used stays listed, not found, once it is
/// silent: then it leaves the list by itself (`Inner::leave`).
pub const LEAVE_AFTER: Duration = Duration::from_secs(600);

/// How long after a device went silent another that says its ID, at another address and by another
/// name, is another one for certain: nobody moves and renames a device within that.
pub const APART_WITHIN: Duration = Duration::from_secs(30);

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

/// See [`Control::snapshot_and_twins`].
pub(crate) type Snapshot = (
    Vec<Device>,
    BTreeMap<String, [u8; 16]>,
    BTreeMap<String, u64>,
);

/// The connection somebody answers on: where it led to, and which running device they say they are.
#[derive(Clone, Copy, Default)]
struct On {
    at: Option<SocketAddr>,
    run: Option<[u8; 16]>,
}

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
    Some(match (n, more) {
        (0, false) => return None,
        (0 | 1, true) => "Some devices found do not answer yet. Are they on?".to_string(),
        (1, false) => "1 device found does not answer yet. Is it on?".to_string(),
        (n, true) => format!("More than {n} devices found do not answer yet. Are they on?"),
        (n, false) => format!("{n} devices found do not answer yet. Are they on?"),
    })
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
            if inner.tried_on.as_ref() != Some(&reach) {
                // What did not answer on the network before says nothing of this one.
                inner.tried.clear();
                inner.tried_on = Some(reach.clone());
            }
            let waits = !inner.found.waits.is_empty();
            let due = inner.found.due(changed, now);
            let look = due || (waits && inner.found.yielding(None, now).is_some());
            let left = inner.leave(now);
            let moved = look && control.look(&mut inner, now);
            (left || moved, note)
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

/// The refusal of an act on `shown`, where another device answers by now: by another name, with a
/// device ID where there was none, or with none where there was one (`now` is its name).
fn another_here(shown: &Shown, now: &str) -> CoreError {
    CoreError::refused(words::another_by_now(now, &shown.name))
}

/// The address in a device's key, `host:port`: a second device at one address has a key of its
/// own, made of the address, `#` and which device it is (`Inner::new_key`).
pub fn place_in(key: &str) -> &str {
    key.split_once('#').map_or(key, |(place, _)| place)
}

/// How often a device that states no device ID, where one that does was, is asked for it again.
const ASK_AGAIN: Duration = Duration::from_secs(3);

/// The refusal of an act on a device that says no device ID read on another connection than
/// the one up now: who answers may be another by now.
fn read_again(shown: &Shown) -> CoreError {
    CoreError::refused(words::connected_anew(&shown.name))
}

/// What a question shows of a device that gives no name.
pub const GIVES_NO_NAME: &str = "Gives no name";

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
    anyway_route_core::reach::literal(place_in(id)).is_some_and(|at| rule.takes_found(at))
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
    /// The connection it was read on (0: none): an answer about one that says no device ID is
    /// of what is on that connection.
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
}

/// What the mirrors hold, shared with the tasks.
#[derive(Default)]
struct Inner {
    /// By key, in the order added: `host:port`, the address each was first at, or one made of
    /// that and who it is where the address was another's first (`Inner::new_key`). **An
    /// address is not a device**: a key is of one device for good, wherever that answers, and
    /// what this holds by device never passes to another.
    devices: Vec<Device>,
    clients: BTreeMap<String, Link>,
    /// One write at a time per device.
    writing: BTreeMap<String, Arc<tokio::sync::Mutex<()>>>,
    /// By device: the tickets of its endpoint reads (see the module).
    reads: BTreeMap<String, Reads>,
    /// By device: which one it is, as it said last, or as it is saved. None: nobody has answered
    /// there yet.
    is: BTreeMap<String, Is>,
    /// By address: which device has it for its key, or had it in this run: no other gets it.
    first_at: BTreeMap<String, Is>,
    /// By address connected to: the connection up, whoever answers.
    links: BTreeMap<String, Link>,
    /// By device: the address whose connection is its own now.
    way: BTreeMap<String, String>,
    /// By device: since when it is silent.
    left: BTreeMap<String, Instant>,
    /// By device: the connection up now ([`Shown::conn`]), numbered from 1.
    conns: BTreeMap<String, u64>,
    /// By device: which running one it says it is, on the connection up now.
    instances: BTreeMap<String, [u8; 16]>,
    /// By device: the running one it was when it said so last, connected or not.
    ran: BTreeMap<String, [u8; 16]>,
    /// By device: when the connection up now, or the last one, began, by the steady clock in ms.
    began: BTreeMap<String, u64>,
    /// By device: the address whose connection was its own last.
    last: BTreeMap<String, String>,
    /// The device IDs that more than one device says, as was seen: each of those is told by its
    /// address too from then on ([`Inner::apart`]).
    copied: BTreeSet<[u8; 16]>,
    /// By device: the connection on which one that says its ID answered at another address than
    /// before, or by another name there, where nothing told whether it is that one
    /// ([`Control::snapshot_and_twins`]). Or on which it was listed anew.
    moves: BTreeMap<String, u64>,
    /// Those of them of which that is still to be said, as nobody has acted on them since: with
    /// the name it went by, where that is what is another.
    moved: BTreeMap<String, Option<String>>,
    /// By device: that it does not answer on the connection up now, though it stands.
    old: BTreeMap<String, Old>,
    /// Asks the engines for their clocks ([`Control::show_clocks`]).
    clocks: Option<tokio::task::JoinHandle<()>>,
    /// The app is in the background: no device is asked anything for the sake of asking.
    background: bool,
    /// The last connection number given.
    conn_serial: u64,
    /// The devices this phone has used ([`crate::used`]). None: this app changes nothing on a
    /// device (the desktop's window).
    used: Option<Used>,
    /// By engine: how many hold on to its mirror now ([`Control::hold`]).
    holds: BTreeMap<String, usize>,
    /// By device: the address it was last connected to at, looked up anew for a host name at
    /// each connection.
    at: BTreeMap<String, SocketAddr>,
    /// By address: when the last tries to connect to it that nothing answered began, at most
    /// [`TRIES_KEPT`], the oldest first. Of the network the phone is on now: all are let go of
    /// when that changes.
    tried: BTreeMap<String, VecDeque<Instant>>,
    /// The network [`Inner::tried`] is of.
    tried_on: Option<Reach>,
    /// By device: since when it answers.
    up: BTreeMap<String, Instant>,
    /// By address connected to: its task, and the task's number.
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
    /// Those that do not answer and are listed by another key already: left out.
    doubled: BTreeSet<String>,
}

impl Inner {
    /// Whether task `number` is still address `id`'s: false once that is let go of, or
    /// another task has taken its place. An aborted task runs on to its next wait.
    fn is_task(&self, id: &str, number: u64) -> bool {
        self.tasks.get(id).is_some_and(|(n, _)| *n == number)
    }

    /// Device `d` as [`Control::engines`] gives it.
    fn watched(&self, d: &Device) -> Watched {
        let is = self.is.get(&d.id);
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
            aid: device_id(d).or(is.and_then(|is| is.aid)),
            name: if d.name.is_empty() && d.found_name.is_empty() {
                is.map(|is| is.name.clone()).unwrap_or_default()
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
        lines.extend(unsaved_line(view.unsaved));
        lines.extend(known.and_then(crate::known::Known::trouble).map(|why| {
            format!("The list of your devices could not be saved ({why}). Anyway will try again at the next change")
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
        view.doubled = self.doubled();
        let (own, others): (Vec<&Device>, Vec<&Device>) =
            self.devices.iter().partition(|d| self.found.is_own(&d.id));
        let mut own_at: BTreeMap<SocketAddr, &Device> = BTreeMap::new();
        for d in own.iter().filter(|d| d.reachable) {
            own_at.extend(self.address_of(&d.id).map(|at| (at, *d)));
        }
        let found = others.into_iter().filter(|d| {
            let there = self.address_of(&d.id).and_then(|at| own_at.get(&at));
            // One that is silent was there: it says nothing of who is now.
            let theirs = d.reachable && there.is_some_and(|own| !another_id(own, d));
            !theirs && (d.engine.is_some() || self.stays(&d.id))
        });
        // The first shown that says each device ID.
        let mut first: BTreeMap<[u8; 16], &Device> = BTreeMap::new();
        let all = own.iter().copied().chain(found);
        for d in all
            .filter(|d| !view.doubled.contains(&d.id))
            .collect::<Vec<_>>()
        {
            let unsaved = |kept: &BTreeSet<String>| {
                self.found.is_own(&d.id) && !kept.contains(&d.id.to_ascii_lowercase())
            };
            let why = kept.as_ref().filter(|kept| unsaved(kept));
            let why = why.map(|_| Inner::unsaved(&d.id));
            view.unsaved += usize::from(why.is_some());
            let mut said: Vec<String> = Vec::new();
            said.extend(why);
            if let Some(was) = self.moved.get(&d.id).filter(|_| d.reachable) {
                said.push(match was {
                    Some(was) => words::by_another_name(&d.shown_name(), was),
                    None => words::at_another_address(&self.last_place(&d.id)),
                });
            }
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

    /// The devices shown, in their order.
    fn in_order<'a>(&'a self, view: &'a View) -> impl Iterator<Item = &'a Device> {
        let by: BTreeMap<&str, &Device> = self.devices.iter().map(|d| (d.id.as_str(), d)).collect();
        view.shown
            .iter()
            .filter_map(move |id| by.get(id.as_str()).copied())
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
        let saved = self.is.get(id).and_then(|is| is.aid);
        Some(Shown {
            id: id.to_string(),
            at: self
                .address_of(id)
                .map_or_else(String::new, |at| at.to_string()),
            aid: device_id(d).or(saved),
            name: model::display_name(&d.shown_name()),
            conn: self.conns.get(id).copied().unwrap_or(0),
        })
    }

    /// Device `id` as it is saved: what the person lets go of.
    fn saved_as(&self, id: &str) -> Option<Shown> {
        let d = self.devices.iter().find(|d| d.id == id)?;
        let is = self.is.get(id);
        // One known by its name: that name, whatever is heard of it.
        let named = is.filter(|is| is.aid.is_none() && !is.name.is_empty());
        let name = named.map_or_else(|| d.shown_name(), |is| is.name.clone());
        Some(Shown {
            id: id.to_string(),
            at: self
                .address_of(id)
                .map_or_else(String::new, |at| at.to_string()),
            aid: is.and_then(|is| is.aid).or_else(|| device_id(d)),
            name: model::display_name(&name),
            conn: 0,
        })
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
            return Err(another_here(shown, &now.name));
        }
        match (shown.aid, now.aid) {
            (Some(a), Some(b)) if a == b => Ok(()),
            (Some(_), Some(_)) => Err(another_here(shown, &now.name)),
            (None, None) if shown.conn == 0 || self.conns.get(&shown.id) != Some(&shown.conn) => {
                Err(read_again(shown))
            }
            (None, None) if now.name != shown.name => Err(another_here(shown, &now.name)),
            (None, None) => Ok(()),
            _ => Err(another_here(shown, &now.name)),
        }
    }

    /// Whether device `id` is listed whether or not it answers: the person's own, one kept from
    /// an earlier version's list, and one that was used.
    fn stays(&self, id: &str) -> bool {
        let known = || self.known.iter().flat_map(|k| k.entries());
        self.found.is_own(id) || known().any(|e| e.id == id) || self.is_used(id)
    }

    /// Whether something was planned, changed or listened to on device `id`.
    fn is_used(&self, id: &str) -> bool {
        let is = self.is.get(id).zip(self.used.as_ref());
        is.is_some_and(|(is, used)| used.has(place_in(id), is))
    }

    /// By key, the place of each in the list that is saved: the one added or reached last at the
    /// end, as the next start has them.
    fn saved_order(&self) -> BTreeMap<&str, usize> {
        let known = self.known.iter().flat_map(|k| k.entries());
        known.map(|e| e.id.as_str()).zip(1..).collect()
    }

    /// Those that do not answer now and are listed by another key: one device, one entry, by
    /// its ID. The one that answers is listed, or the person's own (added or reached last), or
    /// the first.
    fn doubled(&self) -> BTreeSet<String> {
        let mut lead: BTreeMap<[u8; 16], (bool, bool, usize, &str)> = BTreeMap::new();
        let mut silent = Vec::new();
        let saved = self.saved_order();
        for (n, d) in self.devices.iter().enumerate() {
            let Some(aid) = self.is.get(&d.id).and_then(|is| is.aid) else {
                continue;
            };
            // Two devices are two entries.
            if self.copied.contains(&aid) {
                continue;
            }
            let own = self.found.is_own(&d.id);
            let last = || saved.get(d.id.as_str()).copied().unwrap_or(0);
            let turn = if own { last() } else { usize::MAX - n };
            let this = (d.reachable, own, turn, d.id.as_str());
            let first = lead.entry(aid).or_insert(this);
            *first = this.max(*first);
            if !d.reachable {
                silent.push((aid, &d.id));
            }
        }
        let other = silent.into_iter().filter(|(aid, id)| lead[aid].3 != *id);
        other.map(|(_, id)| id.clone()).collect()
    }

    /// The device listed that `is`, which answers at `place`, is. By its ID, at any address; with
    /// none, by its name at this one. The person's own at this very address goes first, then
    /// another of theirs. One that is connected at another address is not taken: two answer.
    /// Nor is one that is another for all that is known ([`Inner::apart`]). None: it is a new one.
    fn its_row(&self, place: &str, is: &Is, on: On) -> Option<String> {
        let saved = self.saved_order();
        let rank = |(n, d): (usize, &Device)| {
            let id = d.id.as_str();
            if self.way.get(id).is_some_and(|way| way != place) {
                return None;
            }
            let (own, here) = (self.found.is_own(id), place_in(id) == place);
            let rank = match self.is.get(id) {
                Some(was) if was.is_now(is, here) && !self.apart(id, place, is, on) => {
                    match (own, here) {
                        (true, true) => 0,
                        (true, false) => 2,
                        (false, true) => 3,
                        (false, false) => 4,
                    }
                }
                // Whoever answers first at an address the person added is the one meant.
                None if own && here => 1,
                None if id == place && self.may_have(place, is) => 5,
                _ => return None,
            };
            // Of the person's own the one added or reached last.
            let last = || saved.get(id).copied().unwrap_or(0);
            let turn = if rank == 2 { usize::MAX - last() } else { n };
            Some((rank, turn, n))
        };
        let best = self.devices.iter().enumerate().filter_map(rank).min();
        best.map(|(.., n)| self.devices[n].id.clone())
    }

    /// The address whose connection was device `id`'s last, in this run or, as is kept of one that
    /// was used, before it; else the one in its key.
    fn last_place(&self, id: &str) -> String {
        let kept = || self.used.as_ref().and_then(|used| used.last_place(id));
        let last = self.last.get(id).map(String::as_str);
        last.or_else(kept).unwrap_or(place_in(id)).to_string()
    }

    /// Whether `place`, which leads to `on`, is where device `id` was last.
    fn was_there(&self, id: &str, place: &str, on: On) -> bool {
        let last = self.last_place(id);
        let same = |at: SocketAddr| {
            let its = self.at.get(id).copied();
            its.or_else(|| anyway_route_core::reach::literal(&last)) == Some(at)
        };
        last == place || on.at.is_some_and(same)
    }

    /// Whether who answers on `on` is the very running device that device `id` was.
    fn is_running(&self, id: &str, on: On) -> bool {
        on.run.is_some() && self.ran.get(id).copied() == on.run
    }

    /// Whether `is`, which says the ID of device `id` and answers at `place`, is another one for
    /// all that is known. **An ID alone does not make two the same**: boxes made from one image
    /// have one. At another address than that one's last it is another where two that say the ID
    /// were seen to answer at the same time, or where its name is another too and that one has
    /// only just gone silent. At that very address too, by another name, once it is known that two
    /// say the ID. Never where both say that they are the same running device.
    fn apart(&self, id: &str, place: &str, is: &Is, on: On) -> bool {
        let Some(aid) = is.aid else {
            return false;
        };
        if self.is_running(id, on) {
            return false;
        }
        let renamed = self.is.get(id).is_some_and(|was| was.renamed(is));
        if self.was_there(id, place, on) {
            return renamed && self.copied.contains(&aid);
        }
        let just = self.left.get(id);
        let just = just.is_some_and(|at| at.elapsed() < APART_WITHIN);
        self.copied.contains(&aid) || (just && renamed)
    }

    /// Notes, as device `id` is about to lose its connection, whether another that says its ID
    /// answered while it did: then those are two.
    fn tell_apart(&mut self, id: &str) {
        let Some(aid) = self.is.get(id).and_then(|is| is.aid) else {
            return;
        };
        let others = self
            .way
            .keys()
            .filter(|o| *o != id && self.is.get(*o).is_some_and(|is| is.aid == Some(aid)));
        // Something came from `a` once `b` had connected.
        let after = |a: &str, b: &str| {
            let came = self.clients.get(a).map(Link::came);
            came.zip(self.began.get(b))
                .is_some_and(|(came, began)| came >= *began)
        };
        let two = |o: &String| {
            let one = self
                .ran
                .get(id)
                .zip(self.ran.get(o))
                .is_some_and(|(a, b)| a == b);
            !one && after(id, o) && after(o, id)
        };
        if others.into_iter().any(two) {
            self.copied.insert(aid);
        }
    }

    /// Whether the plain address `place` may be the key of `is`: no other has had it.
    fn may_have(&self, place: &str, is: &Is) -> bool {
        let first = self.first_at.get(place);
        first.is_none_or(|first| first.is_now(is, true))
    }

    /// A key for `is`, first found at `place`: the address where no other has it for its key,
    /// else that, `#`, and its ID or its name in hex digits.
    fn new_key(&self, place: &str, is: &Is) -> String {
        let taken = |key: &str| self.devices.iter().any(|d| d.id == key);
        if !taken(place) && self.may_have(place, is) {
            return place.to_string();
        }
        let hex = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() };
        let which = match &is.aid {
            Some(aid) => hex(aid),
            None => format!("n{}", hex(model::display_name(&is.name).as_bytes())),
        };
        let key = format!("{place}#{which}");
        let mut keys = (2..).map(|n| format!("{key}.{n}"));
        match taken(&key) {
            true => keys.find(|key| !taken(key)).unwrap_or(key),
            false => key,
        }
    }

    /// The key of what the person typed as `place`, where nothing is listed: that, or one of its
    /// own where another device had it for its key in this run (and was forgotten, say). What was
    /// planned on that one names it still.
    fn typed(&self, place: String) -> String {
        if !self.first_at.contains_key(&place) {
            return place;
        }
        let taken = |key: &String| self.devices.iter().any(|d| d.id == *key);
        let mut keys = (self.conn_serial..).map(|n| format!("{place}#t{n}"));
        keys.find(|key| !taken(key)).unwrap_or(place)
    }

    /// Lists a device by `id`, `is` when that is known.
    fn list(&mut self, id: &str, is: Option<Is>, found_name: String) {
        if let Some(is) = is {
            if place_in(id) == id {
                self.first_at.insert(id.to_string(), is.clone());
            }
            self.is.insert(id.to_string(), is);
        }
        self.changed();
        if self.devices.iter().any(|d| d.id == id) {
            return;
        }
        self.devices.push(Device {
            id: id.to_string(),
            found_name,
            ..Device::default()
        });
        let turn = Arc::new(tokio::sync::Mutex::new(()));
        self.writing.insert(id.to_string(), turn);
    }

    /// `is` answers on the connection to `place` (which led to `at`): that connection is
    /// from now on the device's that it says it is, and nobody else's. `run`: which running
    /// device it is ([`Watched::instance`]). The device, the connection's number, and the lists to
    /// write.
    fn answers(
        &mut self,
        place: &str,
        is: Is,
        at: SocketAddr,
        run: Option<[u8; 16]>,
    ) -> (String, u64, Vec<crate::known::Note>) {
        let on = On { at: Some(at), run };
        if let Some(aid) = is.aid {
            let same = |id: &&String| self.is.get(*id).is_some_and(|was| was.aid == Some(aid));
            let mut silent = self.left.keys().filter(same);
            if silent.any(|id| self.apart(id, place, &is, on)) {
                self.copied.insert(aid);
            }
        }
        let mut notes = Vec::new();
        let id = match self.its_row(place, &is, on) {
            Some(id) => {
                let id = self.plain_again(id, place, &is, &mut notes);
                // Never more than an address until now: nothing planned there is of this one.
                if !self.is.contains_key(&id) {
                    self.moves.insert(id.clone(), self.conn_serial + 1);
                }
                let was = self.is.get(&id).filter(|was| was.aid.is_some());
                let was = was.filter(|_| !self.is_running(&id, on));
                let here = self.was_there(&id, place, on);
                if let Some(was) = was.filter(|was| !here || was.renamed(&is)) {
                    let name = here.then(|| was.name.clone());
                    self.moves.insert(id.clone(), self.conn_serial + 1);
                    self.moved.insert(id.clone(), name);
                }
                id
            }
            None => {
                self.make_room();
                let id = self.new_key(place, &is);
                // One that left the list may have had this key: what was planned on that one is
                // not for this one.
                self.moves.insert(id.clone(), self.conn_serial + 1);
                self.list(&id, None, String::new());
                id
            }
        };
        if id == place {
            self.first_at.insert(id.clone(), is.clone());
        }
        self.conn_serial += 1;
        let conn = self.conn_serial;
        self.conns.insert(id.clone(), conn);
        self.way.insert(id.clone(), place.to_string());
        self.last.insert(id.clone(), place.to_string());
        self.began.insert(id.clone(), crate::awake::steady_ms());
        self.at.insert(id.clone(), at);
        match run {
            Some(run) => {
                self.instances.insert(id.clone(), run);
                self.ran.insert(id.clone(), run);
            }
            None => {
                self.ran.remove(&id);
            }
        }
        self.old.remove(&id);
        self.left.remove(&id);
        // Who it is, it says anew on this connection.
        if let Some(d) = self.devices.iter_mut().find(|d| d.id == id) {
            d.info = None;
        }
        let was = self.is.get(&id).cloned();
        notes.extend(self.says(&id, is, was));
        self.fold(&id);
        (id, conn, notes)
    }

    /// Device `id`, whose key is one of its own because `place` was another's ([`Inner::typed`]),
    /// answers there for the first time and is the one that had it: `place` is its key again, as
    /// earlier versions read it. Its key now.
    fn plain_again(
        &mut self,
        id: String,
        place: &str,
        is: &Is,
        notes: &mut Vec<crate::known::Note>,
    ) -> String {
        let typed = place_in(&id) == place && id != place && !self.is.contains_key(&id);
        let taken = self.devices.iter().any(|d| d.id == place);
        if !typed || taken || !self.may_have(place, is) {
            return id;
        }
        let Some(n) = self.devices.iter().position(|d| d.id == id) else {
            return id;
        };
        let name = self.devices[n].found_name.clone();
        let own = self.found.own.remove(&id);
        notes.extend(self.known.as_mut().and_then(|k| k.forget(&id)));
        self.drop_row(&id);
        self.list(place, None, name);
        if let Some(d) = self.devices.pop() {
            self.devices.insert(n, d);
        }
        self.moves.insert(place.to_string(), self.conn_serial + 1);
        if own {
            self.found.own.insert(place.to_string());
            notes.extend(self.known.as_mut().and_then(|k| k.note(place)));
        }
        place.to_string()
    }

    /// Those only found that are device `id`, by its ID or by its name at its address, and do not
    /// answer: they are that device.
    fn fold(&mut self, id: &str) {
        let Some(is) = self.is.get(id).cloned() else {
            return;
        };
        if is.aid.is_some_and(|aid| self.copied.contains(&aid)) {
            return;
        }
        let known = |id: &str| {
            let mut entries = self.known.iter().flat_map(|k| k.entries());
            entries.any(|e| e.id == id)
        };
        let same = |o: &&String| {
            let here = place_in(o) == place_in(id);
            let was = self
                .is
                .get(*o)
                .filter(|was| was.aid.is_some() || !was.name.is_empty());
            was.is_some_and(|was| was.is_now(&is, here))
        };
        let its = self.devices.iter().map(|d| &d.id).filter(same);
        let its = its.filter(|o| *o != id && !self.way.contains_key(*o));
        let its = its.filter(|o| !self.found.is_own(o) && !known(o));
        for other in its.cloned().collect::<Vec<_>>() {
            self.drop_row(&other);
        }
    }

    /// Device `id` says that it is `is`; it was `was`. The lists to write.
    fn says(&mut self, id: &str, is: Is, was: Option<Is>) -> Vec<crate::known::Note> {
        let place = self.way.get(id).cloned();
        let place = place.unwrap_or_else(|| place_in(id).to_string());
        let listed = |used: &Used| used.has(&place, &is);
        let used = self.is_used(id) || self.used.as_ref().is_some_and(listed);
        self.is.insert(id.to_string(), is.clone());
        self.changed();
        if used {
            // Kept by its name until now: by the new one, or by its ID.
            if let (Some(was), Some(list)) = (was.filter(|w| w.aid.is_none()), &mut self.used) {
                if was != is {
                    list.forget(&place, &was);
                }
            }
        }
        if used || self.found.is_own(id) {
            return self.uses(id, used);
        }
        Vec::new()
    }

    /// Device `id`, as it said it is, is saved as that where it is the person's own, and is on
    /// the list of those used (`used`). The lists to write.
    fn uses(&mut self, id: &str, used: bool) -> Vec<crate::known::Note> {
        let Some(is) = self.is.get(id).cloned() else {
            return Vec::new();
        };
        let mut notes = Vec::new();
        let place = self.way.get(id).map_or(place_in(id), String::as_str);
        if let Some(list) = self.used.as_mut().filter(|_| used) {
            notes.extend(list.yes(place, id, &is));
        }
        if let Some(known) = self.known.as_mut().filter(|_| self.found.own.contains(id)) {
            let who = is.aid.and_then(|aid| crate::known::Who::new(aid, &is.name));
            let bare = who.is_none();
            notes.extend(known.is(id, who));
            notes.extend(bare.then(|| known.named(id, &is.name)).flatten());
        }
        if !notes.is_empty() {
            self.changed();
        }
        notes
    }

    /// Whether what says `aid` in the session of device `id` is still that device: one with an
    /// ID says the same one, and one that said none until now says one nobody else listed has
    /// (else it is that one, and connects anew as it).
    fn is_still(&self, id: &str, aid: [u8; 16]) -> bool {
        match self.is.get(id) {
            Some(Is { aid: Some(was), .. }) => *was == aid,
            _ => !self.is.values().any(|is| is.aid == Some(aid)),
        }
    }

    /// Device `id` said more of itself on the connection up: `aid` where it states one now, and
    /// `name`. On one connection it stays the device it was, whatever it calls itself. The lists
    /// to write.
    fn says_more(
        &mut self,
        id: &str,
        aid: Option<[u8; 16]>,
        name: &str,
    ) -> Vec<crate::known::Note> {
        let Some(was) = self.is.get(id).cloned() else {
            return Vec::new();
        };
        let is = Is::new(aid.or(was.aid), name);
        if is == was {
            return Vec::new();
        }
        if self.first_at.get(id) == Some(&was) {
            self.first_at.insert(id.to_string(), is.clone());
        }
        self.says(id, is, Some(was))
    }

    /// Whether device `id` states no device ID at an address where one that does was: it may be
    /// that one, whose ID could not be read.
    fn no_id_yet(&self, id: &str) -> bool {
        let none = self.is.get(id).is_some_and(|is| is.aid.is_none());
        let with = |(at, is): (&String, &Is)| place_in(at) == place_in(id) && is.aid.is_some();
        none && self.is.iter().any(with)
    }

    /// Lets go of the device only found and never used that is silent longest, while as many of
    /// those are listed as may be mirrored: whoever says another ID each time crowds nobody out.
    fn make_room(&mut self) {
        let mut silent: Vec<(Instant, String)> = Vec::new();
        for (id, since) in &self.left {
            if !self.stays(id) && !self.holds.contains_key(id) {
                silent.push((*since, id.clone()));
            }
        }
        silent.sort();
        let over = (silent.len() + 1).saturating_sub(FOUND_MOST);
        for (_, id) in silent.into_iter().take(over) {
            self.drop_row(&id);
        }
    }

    /// The devices only found, never used and silent for [`LEAVE_AFTER`] leave the list. Whether
    /// any did.
    fn leave(&mut self, now: Instant) -> bool {
        let past = |at: &Instant| now.saturating_duration_since(*at) >= LEAVE_AFTER;
        let gone = self
            .left
            .iter()
            .filter(|(id, at)| past(at) && !self.stays(id) && !self.holds.contains_key(*id));
        let gone: Vec<String> = gone.map(|(id, _)| id.clone()).collect();
        for id in &gone {
            self.drop_row(id);
        }
        !gone.is_empty()
    }

    /// Where device `id` is: where it was connected to last, or its address written out.
    fn address_of(&self, id: &str) -> Option<SocketAddr> {
        let at = self.at.get(id).copied();
        at.or_else(|| anyway_route_core::reach::literal(place_in(id)))
    }

    /// Ends the task of address `place` and its connection, whoever answers there.
    fn stop(&mut self, place: &str) {
        if let Some((_, task)) = self.tasks.remove(place) {
            task.abort();
        }
        if let Some(link) = self.links.remove(place) {
            link.close();
        }
        if let Some(id) = self.carried(place) {
            self.off(&id);
        }
    }

    /// The device whose connection is the one to `place`.
    fn carried(&self, place: &str) -> Option<String> {
        let its = self.way.iter().find(|(_, way)| *way == place);
        its.map(|(id, _)| id.clone())
    }

    /// Device `id` has no connection any more: it stays listed as it was, not found.
    fn off(&mut self, id: &str) {
        self.tell_apart(id);
        self.way.remove(id);
        self.conns.remove(id);
        self.clients.remove(id);
        self.instances.remove(id);
        self.old.remove(id);
        self.up.remove(id);
        self.left.insert(id.to_string(), Instant::now());
        if let Some(d) = self.devices.iter_mut().find(|d| d.id == id) {
            d.reachable = false;
            // Who it said it was is of the connection that is gone; so is a yes carried to it.
            d.info = None;
            d.endpoints_stale = false;
        }
        self.changed();
    }

    /// Address `place` is connected to no more. What was never more than an address leaves the
    /// list; so does (`all`: the phone's network leads there no more, or the person's own is
    /// there by its name) what was only found there and never used.
    fn drop_place(&mut self, place: &str, all: bool) {
        let its = self.carried(place);
        self.stop(place);
        let ids: Vec<String> = self.devices.iter().map(|d| d.id.clone()).collect();
        for id in ids {
            let here = place_in(&id) == place || Some(&id) == its.as_ref();
            let silent = here && !self.way.contains_key(&id);
            if silent && !self.stays(&id) && (all || !self.is.contains_key(&id)) {
                self.drop_row(&id);
            }
        }
    }

    /// Device `id` has just gone silent. Where it answers at another address already (it has
    /// moved), by an entry nobody chose: that connection ends, and the next is this device's.
    /// Where it is only found itself, and listed by another key: that one is the entry. Nothing
    /// where those are two devices with one ID ([`Inner::apart`]).
    fn meets(&mut self, id: &str) {
        let Some(is) = self.is.get(id).cloned() else {
            return;
        };
        let Some(aid) = is.aid else {
            return;
        };
        let runs = |a: &str, b: &str| {
            let both = self.ran.get(a).zip(self.ran.get(b));
            both.is_some_and(|(a, b)| a == b)
        };
        let mut up = self.way.keys().filter(|o| *o != id);
        if up.any(|o| {
            let another = |o: &Is| o.aid == Some(aid) && o.renamed(&is);
            self.is.get(o).is_some_and(another) && !runs(id, o)
        }) {
            self.copied.insert(aid);
        }
        if self.copied.contains(&aid) {
            return;
        }
        let same = self.is.iter().filter(|(_, is)| is.aid == Some(aid));
        let others: Vec<String> = same.map(|x| x.0.clone()).filter(|o| o != id).collect();
        if others.is_empty() {
            return;
        }
        let chosen = |id: &str| {
            let mut known = self.known.iter().flat_map(|k| k.entries());
            self.found.is_own(id) || known.any(|e| e.id == id)
        };
        if !chosen(id) && others.iter().any(|o| chosen(o)) {
            self.drop_row(id);
            return;
        }
        for other in others.iter().filter(|o| !chosen(o)) {
            if let Some(link) = self.clients.get(other) {
                link.close();
            }
        }
    }

    /// Whether device `id` may be forgotten ([`Control::can_forget`]).
    fn may_forget(&self, id: &str) -> bool {
        let there = self.devices.iter().find(|d| d.id == id);
        let known = || self.known.iter().flat_map(|k| k.entries());
        let chosen = || self.found.is_own(id) || known().any(|e| e.id == id);
        there.is_some_and(|d| chosen() || (!d.reachable && self.is_used(id)))
    }

    /// The person's own at `place` is forgotten: nothing connects there any more on their word.
    /// Another device that answers there goes on as any found one.
    fn let_go(&mut self, place: &str) {
        let known = || self.known.iter().flat_map(|k| k.entries());
        let own = self.found.own.iter().any(|own| place_in(own) == place);
        if own || known().any(|e| place_in(&e.id) == place) {
            return;
        }
        if self.found.places.contains_key(place) {
            return;
        }
        if self.carried(place).is_some() {
            let now = Instant::now();
            self.found
                .places
                .insert(place.to_string(), Place::new(now, now));
            return;
        }
        self.stop(place);
    }

    /// Address `place` is heard, or listed by an engine, as `name`: the device there now, or that
    /// was never more than the address, is.
    fn heard_as(&mut self, place: &str, name: &str) {
        let here = self.way.get(place).is_some_and(|way| way == place);
        if here || !self.is.contains_key(place) {
            heard_as_named(&mut self.devices, &self.found, place, name);
        }
    }

    /// Lists device `id` no more: nothing is held of it.
    fn drop_row(&mut self, id: &str) {
        self.off(id);
        self.left.remove(id);
        let is = self.is.remove(id);
        if let Some(aid) = is.and_then(|is| is.aid) {
            if !self.is.values().any(|is| is.aid == Some(aid)) {
                self.copied.remove(&aid);
            }
        }
        self.ran.remove(id);
        self.began.remove(id);
        self.last.remove(id);
        self.moves.remove(id);
        self.moved.remove(id);
        self.writing.remove(id);
        self.reads.remove(id);
        self.at.remove(id);
        self.devices.retain(|d| d.id != id);
        self.changed();
    }

    /// The list to write as device `id` was reached on connection `conn`, before that is shown:
    /// only the person's own is saved, and only while its mirror is there. None: nothing to
    /// write.
    fn reached(&mut self, id: &str, conn: u64) -> Option<crate::known::Note> {
        if self.conns.get(id) != Some(&conn) || !self.found.is_own(id) {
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
        let ids = self.devices.iter().filter(answer).map(|d| d.id.clone());
        let ids: Vec<String> = ids.collect();
        let ids = ids.iter().map(String::as_str);
        self.known.as_mut()?.answered(ids, unix_s())
    }

    /// Whether it can be told from here, on `reach`, that device `d` is silent at `now`: its
    /// address is on a network the phone is on, a try to connect to it there was not answered,
    /// and a witness was up before that try and is still, [`WITNESS_AFTER`] later. A witness is
    /// another of the person's own on that network that answers as the device it is saved as:
    /// a stranger would answer at any site numbered alike. So a whole site that is out of
    /// reach, has just failed or was not tried yet is never taken for silent.
    fn silent_from_here(&self, d: &Device, reach: &Reach, now: Instant) -> bool {
        let place = place_in(&d.id);
        let address = anyway_route_core::reach::literal(place).map(|at| at.ip());
        let (Some(ip), Some(tries)) = (address, self.tried.get(place)) else {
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
            let saved = self.is.get(&other.id).and_then(|is| is.aid);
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
        let doubled = self.doubled();
        for d in &self.devices {
            if d.reachable || !self.found.is_own(&d.id) || doubled.contains(&d.id) {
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
        let control = Control::with(rt, changed, Settings::default());
        lock(&control.inner).used = Some(Used::default());
        control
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

    /// As [`Control::new`], with the devices used kept beside `known`, keeping each device of the person's own that is reached in `known`,
    /// and mirroring at once every device it holds from before. `reach` is what the phone may
    /// connect to among the devices it was not told of by the person, asked as each is judged.
    pub fn remembering(
        rt: Handle,
        changed: Arc<dyn Fn() + Send + Sync>,
        known: crate::known::Known,
        reach: ReachNow,
    ) -> Control {
        let control = Control::new(rt, changed);
        lock(&control.inner).used = Some(Used::beside(known.file().path()));
        control.remember(known, reach)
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
                let named = e.name.as_deref().unwrap_or_default();
                let is = match &e.who {
                    Some(w) => Some(Is::new(Some(w.aid), &w.name)),
                    // It answered, with no ID and maybe no name.
                    None if e.answered.is_some() || !named.is_empty() => Some(Is::new(None, named)),
                    None => None,
                };
                let name = is.as_ref().map_or_else(String::new, |is| is.name.clone());
                inner.list(&e.id, is, name.clone());
                control.mirror(&mut inner, e.id, name);
            }
            // One that was used is listed too, and connected to once it is found.
            let used = inner.used.as_ref().map_or_else(Vec::new, Used::list);
            for (key, is) in used {
                let place = place_in(&key).to_string();
                let its = |(id, other): (&String, &Is)| is.is_now(other, place_in(id) == place);
                if inner.is.iter().any(its) {
                    continue;
                }
                let key = match inner.is.contains_key(&key) || inner.found.is_own(&key) {
                    true => inner.new_key(&place, &is),
                    false => key,
                };
                let name = is.name.clone();
                inner.list(&key, Some(is), name);
            }
            inner.watch = Some(control.rt.spawn(watch_network(control.clone())));
        }
        (control.changed)();
        control
    }

    /// Every mirror there is, as it stands: what the core itself plans and plays from. The
    /// screens have [`Control::snapshot`].
    pub fn mirrors(&self) -> Vec<Device> {
        let mut inner = lock(&self.inner);
        let view = inner.view();
        let listed = inner.devices.iter();
        let listed = listed.filter(|d| !view.doubled.contains(&d.id));
        listed.cloned().collect()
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

    /// Device `id` does not answer on its connection `conn`, or does. False when that connection
    /// has gone: what was found of it says nothing of the next.
    fn set_old(&self, id: &str, conn: u64, old: Option<Old>) -> bool {
        {
            let mut inner = lock(&self.inner);
            if inner.conns.get(id) != Some(&conn) {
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
    /// Last, by id, the number of the connection on which each says the ID of one that was at
    /// another address before, where nothing tells whether it is that one ([`Control::moves`]).
    pub(crate) fn snapshot_and_twins(&self) -> Snapshot {
        let (view, mut all, moves) = {
            let mut inner = lock(&self.inner);
            (inner.view(), inner.devices.clone(), inner.moves.clone())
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
        (all, twins, moves)
    }

    /// By device: the last connection on which what answers for it may be another with its ID.
    /// What was planned before is for the person to plan again.
    #[cfg(any(test, feature = "listen"))]
    pub(crate) fn moves(&self) -> BTreeMap<String, u64> {
        lock(&self.inner).moves.clone()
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
        let own = {
            let inner = lock(&self.inner);
            let own = inner.found.own.iter().any(|own| place_in(own) == id);
            own
        };
        own || takes_found(&self.reach(), id)
    }

    /// Where device `id` is, or was last: `address:port`, or the name it was added by.
    pub fn place_of(&self, id: &str) -> String {
        let at = lock(&self.inner).address_of(id);
        at.map_or_else(|| place_in(id).to_string(), |at| at.to_string())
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
            inner.heard_as(&at.to_string(), &name);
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
            place.connected = inner.links.contains_key(id);
        }
        // Where those that are held are connected, or were at first.
        let place = |id: &String| match inner.way.get(id) {
            Some(way) => way.clone(),
            None => place_in(id).to_string(),
        };
        inner.found.held = inner.holds.keys().map(place).collect();
        // Where one of the person's own answers that is connected to by its name, say.
        let by_id: BTreeMap<&str, &Device> =
            inner.devices.iter().map(|d| (d.id.as_str(), d)).collect();
        let there: BTreeMap<&str, &Device> = inner
            .way
            .iter()
            .filter_map(|(id, way)| Some((way.as_str(), *by_id.get(id.as_str())?)))
            .collect();
        let own = inner.devices.iter().filter(|d| d.reachable);
        let own = own.filter(|d| inner.found.is_own(&d.id));
        let owned = own.filter_map(|d| Some((inner.address_of(&d.id)?.to_string(), d)));
        let owned = owned.filter(|(at, own)| {
            let other = there.get(at.as_str());
            !other.is_some_and(|d| d.id == own.id || another_id(own, d))
        });
        let owned = owned.map(|(at, _)| at).collect();
        // What is connected to now, by address: what is found is judged by that.
        let dialled = |place: &String| Device {
            id: place.clone(),
            reachable: there.get(place.as_str()).is_some_and(|d| d.reachable),
            ..Device::default()
        };
        let dialled: Vec<Device> = inner.tasks.keys().map(dialled).collect();
        inner.found.owned = owned;
        let listed = listed_now(&inner.devices);
        if inner.found.anyway.is_some() {
            inner.found.anyway = Some(anyways_now(&inner.devices, &inner.said_anyway));
        }
        // The name the phone's own browser heard is kept over an engine's.
        for (address, name) in &listed {
            let heard = inner.found.nearby.get(address);
            if !heard.is_some_and(|(n, _)| !n.is_empty()) {
                inner.heard_as(address, name);
            }
        }
        let reach = inner.reach.clone();
        let reach = || reach.as_ref().map_or_else(Reach::default, |r| r());
        let (add, drop) = inner.found.judge(&listed, &dialled, &reach, now);
        for place in drop {
            let refused = || !takes_found(&reach(), &place);
            let all = inner.found.owned.contains(&place) || refused();
            inner.drop_place(&place, all);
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
    /// Whoever answers there first is the one meant.
    pub fn add_address(&self, host: &str, port: u16) {
        self.add(&key(host.trim(), port));
    }

    /// Whether device `id` may be forgotten in the app: any that would stay listed though it is
    /// silent (the person's own, one kept from an earlier version's list, one that was used),
    /// but not one only found that is there now: it would be found again at once.
    pub fn can_forget(&self, id: &str) -> bool {
        lock(&self.inner).may_forget(id)
    }

    /// As [`Control::add_address`], for `id` (`host:port`). The id it has here: an address in
    /// its usual form, a name as it was typed first, or that of the device that answers there.
    pub fn add(&self, id: &str) -> String {
        let literal = anyway_route_core::reach::literal(id);
        let place = literal.map_or_else(|| id.to_string(), |at| at.to_string());
        let mut notes = Vec::new();
        let id = {
            let mut guard = lock(&self.inner);
            let same = |d: &&Device| d.id.eq_ignore_ascii_case(&place);
            // One that has this address for its key and is at another now is not the one meant.
            let elsewhere = |d: &&Device| guard.way.get(&d.id).is_some_and(|way| *way != place);
            let listed = guard.devices.iter().find(same).filter(|d| !elsewhere(d));
            let listed = listed.map(|d| d.id.clone());
            // Never more than an address that was heard, and once another device's key.
            let bare = |id: &String| {
                let blank = !guard.is.contains_key(id) && !guard.found.is_own(id);
                blank && guard.first_at.contains_key(id)
            };
            let bare = listed.as_ref().is_some_and(bare);
            let listed = match listed {
                Some(id) if bare => {
                    guard.drop_row(&id);
                    None
                }
                listed => listed,
            };
            let id = guard.carried(&place).or(listed);
            let id = id.unwrap_or_else(|| guard.typed(place));
            self.add_in(&mut guard, &id, &mut notes);
            id
        };
        self.write_all(notes);
        id
    }

    fn write_all(&self, notes: Vec<crate::known::Note>) {
        for note in notes {
            note.write();
        }
        (self.changed)();
    }

    /// Device `id` is the person's own from now on, in the caller's hold of the lock: the lists
    /// to write.
    fn add_in(&self, inner: &mut Inner, id: &str, notes: &mut Vec<crate::known::Note>) {
        let place = place_in(id).to_string();
        inner.found.places.remove(&place);
        let not_theirs = inner.found.taken_over(id);
        inner.changed();
        if not_theirs && !inner.way.contains_key(id) && inner.carried(&place).is_none() {
            // Tried again at once.
            inner.stop(&place);
        }
        self.mirror(inner, id.to_string(), String::new());
        notes.extend(inner.known.as_mut().and_then(|k| k.note(id)));
        // The person named it: it is used, once it has said who it is.
        notes.extend(inner.uses(id, true));
    }

    /// Each device of `ids` that has said who it is is used here from now on: something was
    /// planned, changed or listened to there.
    pub fn use_all<'a>(&self, ids: impl IntoIterator<Item = &'a str>) {
        let mut notes = Vec::new();
        {
            let mut inner = lock(&self.inner);
            for id in ids {
                notes.extend(inner.uses(id, true));
                // The person has acted on what answers there.
                if inner.moved.remove(id).is_some() {
                    inner.changed();
                }
            }
        }
        for note in notes {
            note.write();
        }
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
    /// shown and still with no ID. It is told by its name from then on.
    pub fn add_shown(&self, shown: &Shown) -> Result<(), CoreError> {
        let mut notes = Vec::new();
        {
            // Judged in the same hold of the lock as it is added.
            let mut guard = lock(&self.inner);
            guard.still(shown)?;
            self.add_in(&mut guard, &shown.id, &mut notes);
        }
        self.write_all(notes);
        Ok(())
    }

    /// The person paired with the engine they read about ([`who_is_at`]), which was asked again
    /// just now: `now` is what it said. Another device saved at that address stays as it is,
    /// listed beside this one.
    pub fn pair_shown(&self, shown: &Shown, now: Option<Shown>) -> Result<String, CoreError> {
        let now = now.ok_or(CoreError::Unreachable)?;
        if now.at != shown.at {
            return Err(another_here(shown, &now.name));
        }
        match (shown.aid, now.aid) {
            (Some(a), Some(b)) if a == b => {}
            // As it answered when it was asked and shown, no name too.
            (None, None) if now.name == shown.name => {}
            _ => return Err(another_here(shown, &now.name)),
        }
        let literal = anyway_route_core::reach::literal(&shown.id);
        let place = literal.map_or_else(|| shown.id.clone(), |at| at.to_string());
        let is = Is::new(now.aid, &now.name);
        let mut notes = Vec::new();
        let id = {
            let mut guard = lock(&self.inner);
            let inner = &mut *guard;
            // One that is connected at another address too is the same one, by its ID.
            let two = |id: &String, was: &Is| {
                let copied = is.aid.is_some_and(|aid| inner.copied.contains(&aid));
                copied || was.renamed(&is) || !inner.way.contains_key(id)
            };
            let same = |(id, was): (&String, &Is)| {
                (was.is_now(&is, false) && !two(id, was)).then(|| id.clone())
            };
            let on = On {
                at: literal,
                run: None,
            };
            let id = inner.its_row(&place, &is, on);
            let id = id.or_else(|| inner.is.iter().find_map(same));
            let id = id.unwrap_or_else(|| inner.new_key(&place, &is));
            if !inner.way.contains_key(&id) {
                inner.list(&id, Some(is.clone()), now.name.clone());
            }
            self.add_in(inner, &id, &mut notes);
            // It answers here now, wherever it was before.
            self.mirror_place(inner, &place);
            id
        };
        self.write_all(notes);
        Ok(id)
    }

    /// Device `id` is the person's no more: not saved and not mirrored, unless it is found
    /// again ([`Control::found_nearby`], or an engine's list). NotFound when there is no such
    /// device; refused for one only found, which is not the person's to forget. This version
    /// keeps no keys for a device; one that does forgets them here.
    /// Refused too when another device is saved there than the one the person read about
    /// ([`Control::saved_as`]); where it answers makes no difference.
    pub fn forget(&self, shown: &Shown) -> Result<(), CoreError> {
        let mut notes = Vec::new();
        let note = Self::forget_in(&mut lock(&self.inner), shown, &mut notes)?;
        for note in note.into_iter().chain(notes) {
            note.write();
        }
        (self.changed)();
        Ok(())
    }

    /// [`Control::forget`] in the caller's hold of the lock: the list to write.
    fn forget_in(
        inner: &mut Inner,
        shown: &Shown,
        notes: &mut Vec<crate::known::Note>,
    ) -> Result<Option<crate::known::Note>, CoreError> {
        let id = shown.id.as_str();
        if !inner.devices.iter().any(|d| d.id == id) {
            return Err(CoreError::NotFound);
        }
        if !inner.may_forget(id) {
            return Err(CoreError::refused(words::ONLY_FOUND));
        }
        let saved = inner.saved_as(id).ok_or(CoreError::NotFound)?;
        if shown.aid != saved.aid {
            return Err(another_here(shown, &saved.name));
        }
        // What is left of it by another key goes with it.
        let doubled = inner.doubled();
        let same = |d: &&Device| inner.is.get(&d.id).and_then(|is| is.aid) == saved.aid;
        let doubled = inner.devices.iter().filter(|d| doubled.contains(&d.id));
        let doubled = doubled.filter(|_| saved.aid.is_some()).filter(same);
        let mut ids: Vec<String> = doubled.map(|d| d.id.clone()).collect();
        ids.push(id.to_string());
        let mut note = None;
        for id in &ids {
            let place = inner.way.get(id).cloned();
            let place = place.unwrap_or_else(|| place_in(id).to_string());
            inner.found.own.remove(id);
            if let Some((is, used)) = inner.is.get(id).zip(inner.used.as_mut()) {
                notes.extend(used.forget(&place, is));
            }
            note = inner.known.as_mut().and_then(|k| k.forget(id)).or(note);
            if inner.way.contains_key(id) {
                inner.stop(&place);
                inner.found.places.remove(&place);
            }
            inner.drop_row(id);
            inner.let_go(place_in(id));
        }
        // One added while the list was full has room now.
        for own in &inner.found.own {
            let known = inner.known.as_mut().filter(|k| !k.keeps(own));
            note = known.and_then(|k| k.note(own)).or(note);
        }
        inner.changed();
        Ok(note)
    }

    /// Lists device `id` and connects to its address, in the caller's hold of the lock; nothing
    /// of it that is so already.
    fn mirror(&self, inner: &mut Inner, id: String, found_name: String) {
        inner.list(&id, None, found_name);
        self.mirror_place(inner, place_in(&id));
    }

    /// Connects to `place`; nothing when a task of its does.
    fn mirror_place(&self, inner: &mut Inner, place: &str) {
        if !inner.tasks.contains_key(place) {
            self.start_task(inner, place.to_string());
        }
    }

    fn start_task(&self, inner: &mut Inner, id: String) {
        inner.task_number += 1;
        let number = inner.task_number;
        let task = self.rt.spawn(run(self.clone(), id.clone(), number));
        inner.tasks.insert(id, (number, task));
    }

    /// Who answers task `number` of address `place` says that it is `is`: the device that is, and
    /// the number of its connection. None when the task has ended.
    fn answers(
        &self,
        (place, number): (&str, u64),
        is: Is,
        link: &Link,
        On { at, run }: On,
    ) -> Option<(String, u64)> {
        let at = at?;
        let (id, conn, notes) = {
            let mut inner = lock(&self.inner);
            if !inner.is_task(place, number) {
                return None;
            }
            let aid = is.aid;
            let its = inner.answers(place, is, at, run);
            inner.clients.insert(its.0.clone(), link.clone());
            // Asked now, each that says the same ID and is connected tells by its answer that it
            // is there beside this one ([`Inner::tell_apart`]).
            let same = |(id, _): &(&String, &Link)| {
                let is = inner.is.get(*id);
                **id != its.0 && aid.is_some() && is.is_some_and(|is| is.aid == aid)
            };
            for (_, other) in inner.clients.iter().filter(same) {
                let other = other.clone();
                self.rt.spawn(async move {
                    let _ = other.call(oca_device_manager::get_device_name(1)).await;
                });
            }
            its
        };
        for note in notes {
            note.write();
        }
        Some((id, conn))
    }

    /// Task `number` of address `place` has no connection: the device that had it is off. False,
    /// and nothing changed, when the task has ended: another's connection is not its to end.
    fn lost(&self, place: &str, number: u64) -> bool {
        let note = {
            let mut guard = lock(&self.inner);
            let inner = &mut *guard;
            if !inner.is_task(place, number) {
                return false;
            }
            inner.links.remove(place);
            // It answered until now.
            let note = inner.answering();
            let id = inner.carried(place);
            let was = id.is_some();
            if let Some(id) = id {
                inner.off(&id);
                inner.meets(&id);
            }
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
        let mut notes = Vec::new();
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
                        match Self::forget_in(inner, shown, &mut notes) {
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
        for note in note.into_iter().chain(notes) {
            note.write();
        }
        (self.changed)();
        kept
    }

    /// Whether engine `id` has Dante output blocks, as last read.
    fn has_blocks(&self, id: &str) -> bool {
        let inner = lock(&self.inner);
        let d = inner.devices.iter().find(|d| d.id == id);
        let known = d.and_then(|d| d.dante.as_ref());
        known.is_some_and(|l| !l.blocks.is_empty())
    }

    /// Reads engine `id`'s endpoints, and its Dante output blocks where it has any, over `link` before a
    /// change to them is planned, and keeps what it finds. The endpoints are given back: the mirror is as new as that answer, or newer.
    async fn read_now(&self, id: &str, link: &Link) -> Result<Endpoints, CoreError> {
        let ticket = self.ticket(id);
        let has_blocks = self.has_blocks(id);
        let read = asked(link, answered(link, read_routes(link, has_blocks)).await)?;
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

    /// What a read with `ticket` found: its endpoints and Dante output blocks are kept only if newer than the mirror's
    /// (see the module); the rest of it, and `then`, always.
    fn apply_read(&self, id: &str, ticket: u64, mut read: Read, then: impl FnOnce(&mut Device)) {
        // Another device than the one this is kept of: nothing of it is, and the connection ends.
        // The next one is that device's own.
        let said = read
            .device
            .as_ref()
            .and_then(|d| Some(d.info.as_ref()?.aid));
        if let Some(aid) = said.filter(|aid| *aid != [0; 16]) {
            let inner = lock(&self.inner);
            if !inner.is_still(id, aid) {
                if let Some(link) = inner.clients.get(id) {
                    link.close();
                }
                return;
            }
        }
        self.update_with_reads(id, |d, reads| {
            // Only one that has endpoints: else an older one that has them were refused for it.
            read.transport = read.transport.take().filter(|_| reads.keep(ticket));
            read.blocks = read.blocks.take().filter(|_| reads.keep_blocks(ticket));
            if let Some(t) = &read.transport {
                reads.order = t.3;
            }
            read.apply(d);
            then(d);
        });
    }

    /// [`Control::update`], given the device's read tickets too, in the same lock.
    fn update_with_reads(&self, id: &str, f: impl FnOnce(&mut Device, &mut Reads)) {
        let notes = {
            let mut guard = lock(&self.inner);
            let inner = &mut *guard;
            let Some(d) = inner.devices.iter_mut().find(|d| d.id == id) else {
                return;
            };
            let before = d.devices_found.clone();
            let (answered, called) = (d.reachable, d.name.clone());
            let said = (d.engine, d.shown_name(), device_id(d));
            let reads = inner.reads.entry(id.to_string()).or_default();
            reads.version += 1;
            f(d, reads);
            // One of the person's own that answers now may be one found too.
            let list_changed = d.devices_found != before || d.reachable != answered;
            if d.reachable != answered || (d.engine, d.shown_name(), device_id(d)) != said {
                inner.view = None;
            }
            let (aid, name, d_up) = (device_id(d), d.name.clone(), d.reachable);
            let mut notes = Vec::new();
            if d_up && (!answered || (aid, &name) != (said.2, &called)) {
                notes = inner.says_more(id, aid, &name);
            }
            let now = Instant::now();
            if inner.found.due(list_changed, now) {
                self.look(inner, now);
            }
            notes
        };
        for note in notes {
            note.write();
        }
        (self.changed)();
    }

    /// Stops every task and closes every connection.
    pub fn shutdown(&self) {
        let mut inner = lock(&self.inner);
        for task in [inner.watch.take(), inner.clocks.take()] {
            task.iter().for_each(|t| t.abort());
        }
        for (_, (_, t)) in std::mem::take(&mut inner.tasks) {
            t.abort();
        }
        inner.clients.clear();
        for (_, link) in std::mem::take(&mut inner.links) {
            link.close();
        }
    }

    /// Runs `fut` on the core's runtime and waits for it: each of its steps has its own end.
    /// Called from a thread of the app's, never from the runtime's.
    fn block<T>(&self, fut: impl Future<Output = Result<T, CoreError>>) -> Result<T, CoreError> {
        self.rt.block_on(fut)
    }

    /// The engine `id`, its client and its write lock; or why a write cannot be made.
    fn engine(&self, id: &str) -> Result<(Link, Arc<tokio::sync::Mutex<()>>), CoreError> {
        let (client, writing, _) = Self::engine_in(&lock(&self.inner), id)?;
        Ok((client, writing))
    }

    /// [`Control::engine`] in the caller's hold of the lock, with the connection the client
    /// is of: what is checked against it there is of that very client (after a reconnect, a
    /// call on it fails on the closed client, and never reaches what answers now).
    fn engine_in(
        inner: &Inner,
        id: &str,
    ) -> Result<(Link, Arc<tokio::sync::Mutex<()>>, u64), CoreError> {
        let d = inner
            .devices
            .iter()
            .find(|d| d.id == id)
            .ok_or(CoreError::NotFound)?;
        if d.engine == Some(false) {
            return Err(CoreError::refused(words::NO_ROUTES));
        }
        let client = match (d.reachable, inner.clients.get(id)) {
            (true, Some(c)) => c.clone(),
            _ => return Err(CoreError::Unreachable),
        };
        let conn = inner.conns.get(id).copied().ok_or(CoreError::Unreachable)?;
        Ok((client, inner.writing[id].clone(), conn))
    }

    /// Reads engine `id`'s endpoints, plans with `plan` and carries it out (see the module).
    /// `plan` is given the devices as the phone held them before that read, which is what the
    /// person saw, and as they are now. Where the engine has the object `Anyway Routes`, only
    /// what is to differ is sent (`single`), and it is planned again, at most
    /// `single::AGAIN_MOST` times, when somebody removed the subscription in that instant.
    pub fn write(
        &self,
        id: &str,
        plan: impl Fn(&[Device], &[Device]) -> Result<model::Plan, CoreError>,
    ) -> Result<(), CoreError> {
        self.not_dante(id)?;
        let (client, writing) = self.engine(id)?;
        let this = self.clone();
        let id = id.to_string();
        // What to say where it takes longer than WRITE_MOST: dropped there, a change without an
        // answer ends its connection ([`change`]).
        let late = std::cell::RefCell::new(Err(CoreError::Unreachable));
        let write = async {
            let hears = client.hears();
            let seen = this.mirrors();
            let joins = client.joins();
            let mut read = this.read_now(&id, &client).await?;
            // Whatever ends the write, the mirror is not left stale: where its endpoints could
            // not be read back, the guard reads them again.
            let mut settle = Settle {
                control: this.clone(),
                id: id.clone(),
                client: client.clone(),
                armed: false,
            };
            let app: OcaMediaTransportApplicationProxy<Link> = client.object(objects::STREAMS);
            // What a Dante channel was given is not given again.
            let mut given = Vec::new();
            let mut again = 0;
            // Kept over every round: whether somebody else was at what this changes.
            let mut somebody = false;
            // What somebody else has put on an output between two rounds, by the output.
            let mut theirs: BTreeSet<Port> = BTreeSet::new();
            let mut outcome = 'planned: loop {
                let mut heard = Some(hears.mark());
                let calls = plan(&seen, &this.mirrors())?.map_err(CoreError::refused)?;
                if calls.is_empty() && !settle.armed {
                    return Ok(());
                }
                this.write_begins(&id, |d| d.endpoints_stale = true);
                settle.armed = true;
                let mut touched = Touched::by(&calls, &read);
                // Theirs is not taken off unasked: what is there now is for the person to see.
                // (A take leaves such a line out by itself, and goes on with the others.)
                if !touched.outputs.is_disjoint(&theirs) {
                    break Err(CoreError::refused(words::SOMEBODY));
                }
                let steps = if joins {
                    // Another entry of the same map is somebody else's own affair.
                    touched.ids.clear();
                    single::steps(calls, &read, anyway_route_core::ident::random_u64)
                } else {
                    calls.into_iter().map(single::Step::Whole).collect()
                };
                // What this round has put on an output itself.
                let mut sets: BTreeSet<Port> = BTreeSet::new();
                for step in steps {
                    if given.contains(&step) {
                        continue;
                    }
                    let _ = late.replace(Err(CoreError::refused(UNANSWERED)));
                    let made = make(&client, &app, step.clone()).await;
                    // What the engine said before it answered the first change was not of the
                    // phone's doing, if it is other than what was read.
                    if let Some(from) = heard.take() {
                        let lists = hears.since(from);
                        somebody |= lists.iter().any(|list| touched.changed_in(list, &read));
                    }
                    if let single::Step::Whole(model::Call::DanteRoute { .. }) = step {
                        given.push(step.clone());
                    }
                    let Err(refused) = made else {
                        sets.extend(step.sets());
                        continue;
                    };
                    let gone = matches!(refused, NotMade::Refused(OcaStatus::ParameterOutOfRange));
                    if let (true, true, Some(of)) =
                        (joins && gone, again < single::AGAIN_MOST, step.of())
                    {
                        // The next plan is of what the engine holds without it.
                        let before = std::mem::take(&mut read);
                        read = match this.read_now(&id, &client).await {
                            Ok(read) => read,
                            // What was made before this step may stand.
                            Err(CoreError::Unreachable) => {
                                break 'planned Err(CoreError::refused(UNANSWERED))
                            }
                            Err(other) => return Err(other),
                        };
                        if !read.iter().any(|e| e.id_internal == of) {
                            again += 1;
                            theirs.extend(come(&before, &read).difference(&sets));
                            continue 'planned;
                        }
                    }
                    break 'planned Err(refused.said());
                }
                break Ok(());
            };
            if somebody && outcome.is_ok() {
                outcome = Err(CoreError::refused(words::SOMEBODY));
            }
            let _ = late.replace(outcome.clone());
            // What the engine holds now, whatever happened.
            let ticket = this.ticket(&id);
            let has_blocks = this.has_blocks(&id);
            if let Ok(read) = answered(&client, read_routes(&client, has_blocks)).await {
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

impl Control {
    /// A Take on engine `id` as one call, made from what it and the others say now: all of it or
    /// nothing. None: nothing was made, and it goes by [`Control::write`] instead, as the engine is
    /// older, has not heard a stream yet, or `entry` gave none.
    pub fn take_whole(
        &self,
        id: &str,
        entry: impl Fn(&[Device]) -> Option<TakeEntry>,
    ) -> Result<Option<TakeAnswerEntry>, CoreError> {
        self.not_dante(id)?;
        let (client, writing) = self.engine(id)?;
        if !client.joins() {
            return Ok(None);
        }
        self.block(async {
            let _turn = turn(&writing, &client).await?;
            self.read_now(id, &client).await?;
            let Some(entry) = entry(&self.mirrors()) else {
                return Ok(None);
            };
            self.write_begins(id, |d| d.endpoints_stale = true);
            // However it ends, the mirror is not left stale.
            let mut settle = Settle {
                control: self.clone(),
                id: id.to_string(),
                client: client.clone(),
                armed: true,
            };
            let made = changed(&client, UNANSWERED, single::take(&client, &entry)).await;
            settle.armed = self.read_now(id, &client).await.is_err();
            match made {
                Ok(answer) if single::unheard(&answer) => Ok(None),
                Ok(answer) => Ok(Some(answer)),
                Err(NotMade::Refused(OcaStatus::BadMethod | OcaStatus::NotImplemented)) => Ok(None),
                Err(other) => Err(other.said()),
            }
        })
    }
}

/// The saved sets (docs/aes70.md, AnywayRoutes class version 2).
impl Control {
    /// The engines that may keep sets, as far as they answer: each one's id, its connection, and
    /// how often it has said on that one that its list is another.
    pub(crate) fn set_keepers(&self) -> Vec<(String, u64, u64)> {
        let inner = lock(&self.inner);
        let there = inner.devices.iter().filter(|d| d.reachable);
        let one = |d: &Device| {
            let link = inner.clients.get(&d.id).filter(|l| l.joins())?;
            let news = link.sets().load(std::sync::atomic::Ordering::Relaxed);
            Some((d.id.clone(), *inner.conns.get(&d.id)?, news))
        };
        there.filter_map(one).collect()
    }

    /// Engine `id`'s list of sets; None: it keeps none, being older.
    pub(crate) fn sets_of(&self, id: &str) -> Result<Option<Vec<SetHeadEntry>>, CoreError> {
        let (link, _) = self.engine(id)?;
        let call = Call::new(single::OBJECT, routes::GET_SETS, &(), |n, bytes| {
            <(u32, Vec<SetHeadEntry>) as Params>::decode_params(n, bytes)
        });
        self.block(async {
            match answered(&link, link.call(call)).await {
                Ok((_, heads)) => Ok(Some(heads)),
                Err(e) => match soft::<()>(e) {
                    Ok(_) => Ok(None),
                    Err(_) => Err(CoreError::Unreachable),
                },
            }
        })
    }

    /// One set, as engine `id` keeps it; None: it gave none.
    pub(crate) fn set_of(&self, id: &str, set: [u8; 16]) -> Option<SetEntry> {
        let (link, _) = self.engine(id).ok()?;
        let call = Call::new(single::OBJECT, routes::GET_SET, &(set,), |n, bytes| {
            <(SetEntry,) as Params>::decode_params(n, bytes).map(|s| s.0)
        });
        let set = self.rt.block_on(answered(&link, link.call(call)));
        set.ok()
    }

    /// Has engine `id` keep `set`, or the mark of a deleted one.
    pub(crate) fn put_set(&self, id: &str, set: &SetEntry) -> Result<(), CoreError> {
        let (link, _) = self.engine(id)?;
        let what = (set.clone(),);
        let call = Call::new(single::OBJECT, routes::PUT_SET, &what, |n, bytes| {
            <() as Params>::decode_params(n, bytes)
        });
        self.block(change(&link, UNANSWERED, link.call(call)))
    }
}

/// An engine whose levels can be followed ([`crate::levels`]).
pub(crate) struct Metered {
    pub(crate) id: String,
    pub(crate) link: Link,
    /// The order of its lists, as the mirror has it ([`Link::order`]).
    pub(crate) order: Option<u64>,
    pub(crate) version: u64,
    /// Whose the channels of its lists of what it sends and of what it receives are, by the
    /// matrix's rows and columns, in the lists' order; None: as at the version given.
    pub(crate) keys: Option<[Vec<String>; 2]>,
}

/// See [`Control::show_clocks`].
async fn ask_clocks(control: Control) {
    let mut turn = tokio::time::interval(CLOCK_POLL);
    turn.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut asks: tokio::task::JoinSet<(String, Link, Result<_, Error>)> =
        tokio::task::JoinSet::new();
    // Those that have not answered yet.
    let mut waits: BTreeSet<String> = BTreeSet::new();
    loop {
        tokio::select! {
            Some(said) = asks.join_next() => {
                // (A task that ended in a panic says nothing, not even whose it was.)
                let Ok((id, link, said)) = said else { continue };
                waits.remove(&id);
                if let Ok(Some(said)) = said {
                    clock_said(&control, &id, &link, said);
                }
                continue;
            }
            _ = turn.tick() => {}
        }
        let links: Vec<(String, Link)> = {
            let inner = lock(&control.inner);
            let engines = inner.devices.iter();
            let engines = engines.filter(|d| d.reachable && d.engine == Some(true));
            let engines = engines.filter(|_| !inner.background);
            let link = |d: &Device| Some((d.id.clone(), inner.clients.get(&d.id)?.clone()));
            engines.filter_map(link).collect()
        };
        // Each by itself: one that does not answer holds up no other, now or at the next turn.
        for (id, link) in links {
            if !waits.insert(id.clone()) {
                continue;
            }
            asks.spawn(async move {
                let said = answered(&link, link.call(get(objects::DEVICE, dv::GET_CLOCK))).await;
                (id, link, said)
            });
        }
    }
}

/// Engine `id` said, on `link`, how far off its clock is.
fn clock_said(control: &Control, id: &str, link: &Link, said: DeviceClockEntry) {
    let mut inner = lock(&control.inner);
    // Of this very connection: another device may answer there by now.
    if !inner.clients.get(id).is_some_and(|l| l.is(link)) {
        return;
    }
    let Some(d) = inner.devices.iter_mut().find(|d| d.id == id) else {
        return;
    };
    if d.clock.as_ref() != Some(&said) {
        d.clock = Some(said);
        drop(inner);
        (control.changed)();
    }
}

/// The matrix's row of each channel of `d`'s sends, and its column of each output, in the order
/// of the engine's lists of levels (docs/design/live-levels.md).
fn level_keys(d: &Device) -> [Vec<String>; 2] {
    use model::matrix::{col_key, row_key};
    let sends = model::sends_of(d);
    let order = d.endpoints.iter().flatten();
    let order = order.filter(|e| e.direction == OcaIODirection::Output);
    let sends = order.filter_map(|e| sends.iter().find(|s| s.id == e.id_internal));
    let rows = sends
        .flat_map(|s| (1..=s.inputs.len()).map(|ch| row_key(&s.name, &s.destination, ch as u16)));
    let ports = d.ports.iter().flatten().map(|p| &p.id);
    let outputs = ports.filter(|p| p.direction == OcaIODirection::Output);
    let columns = outputs.map(|o| col_key(&d.id, o.index));
    [rows.collect(), columns.collect()]
}

impl Control {
    pub(crate) fn runtime(&self) -> &Handle {
        &self.rt
    }

    /// The clocks are on the screen, or not any more. An engine says by itself when anything of its
    /// clock changes but how far off it is; while they are on the screen it is asked for that,
    /// every [`CLOCK_POLL`], and never while the app is in the background.
    pub fn show_clocks(&self, show: bool) {
        let mut inner = lock(&self.inner);
        if show == inner.clocks.is_some() {
            return;
        }
        let ask = show.then(|| self.rt.spawn(ask_clocks(self.clone())));
        if let Some(old) = std::mem::replace(&mut inner.clocks, ask) {
            old.abort();
        }
    }

    /// The engines that are connected, as the matrix has them, for their levels. `known`: the
    /// version of each whose keys the caller has.
    ///
    /// In the order of the rows drawn, and only those drawn: where two have one row, it shows the
    /// level of the one it is drawn for.
    pub(crate) fn metered(&self, known: &BTreeMap<String, u64>) -> Vec<Metered> {
        let mut inner = lock(&self.inner);
        let shown = inner.view();
        let engines = inner.in_order(&shown);
        let engines = engines.filter(|d| d.reachable && d.engine == Some(true));
        let metered = engines.filter_map(|d| {
            let (link, reads) = (inner.clients.get(&d.id)?, inner.reads.get(&d.id)?);
            Some(Metered {
                id: d.id.clone(),
                link: link.clone(),
                order: reads.order,
                version: reads.version,
                keys: (known.get(&d.id) != Some(&reads.version)).then(|| level_keys(d)),
            })
        });
        metered.collect()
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
        self.edit(id, name, Part::Manager, |client| async move {
            client
                .call(oca_device_manager::set_device_name(1, name_set))
                .await
        })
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

    /// The delay of engine `id`'s receive `endpoint`, in microseconds; 0 automatic
    /// (AnywayDevice SetLinkOffset).
    pub fn set_delay(&self, id: &str, endpoint: u32, us: u32) -> Result<(), CoreError> {
        self.edit(id, "", Part::Device, |client| async move {
            let what = (endpoint, us);
            let call = Call::new(objects::DEVICE, dv::SET_LINK_OFFSET, &what, |n, bytes| {
                <() as Params>::decode_params(n, bytes)
            });
            client.call(call).await
        })
    }

    /// Engine `id`'s send `send` to `group` and `port`; its session and name stay.
    pub fn set_send_address(
        &self,
        id: &str,
        send: u32,
        group: Ipv4Addr,
        port: u16,
    ) -> Result<(), CoreError> {
        let devices = self.mirrors();
        let device = devices.iter().find(|d| d.id == id);
        let endpoint =
            device.and_then(|d| d.endpoints.iter().flatten().find(|e| e.id_internal == send));
        let name = &endpoint.ok_or(CoreError::NotFound)?.user_label;
        let text = format!("anyway-route-send 1\nname: {name}\ngroup: {group}\nport: {port}\n");
        self.edit(id, "", Part::Transport, |client| async move {
            let app: OcaMediaTransportApplicationProxy<Link> = client.object(objects::STREAMS);
            app.set_endpoint_adaptation_data(send, text.into_bytes())
                .await
        })
    }

    /// What shows which computer engine `id` is: "Screen", "Lamp", "Tone" or "Nothing to
    /// show" (the Identify object's label).
    pub fn identify_by(&self, id: &str) -> Result<String, CoreError> {
        self.not_dante(id)?;
        let (client, _) = self.engine(id)?;
        self.block(async move {
            let said = answered(
                &client,
                client.call(oca_worker::get_label(objects::IDENTIFY)),
            );
            said.await.map_err(refusal)
        })
    }

    /// Another computer has the place of engine `id`, which is silent for it (alert 53): where
    /// its web page is, for the choices made there ("" when it says none).
    pub fn place_taken(&self, id: &str) -> Option<String> {
        let d = self.snapshot().into_iter().find(|d| d.id == id)?;
        let taken = AlertKind::PlaceTaken.number();
        d.alerts
            .iter()
            .any(|a| a.kind == taken)
            .then(|| anyway_route_core::view::device_page::web_href(&d.web_url).unwrap_or_default())
    }

    /// "Ready check": every engine that answers is asked for its checks now, and the core's
    /// answer from those and all devices ([`ready::ready`], as its text). `waiting`: the lines
    /// that wait for TAKE; `set`: the set last opened.
    pub fn ready(&self, waiting: usize, set: Option<&SetEntry>) -> String {
        let devices = self.mirrors();
        let asked: Vec<(String, Link)> = {
            let inner = lock(&self.inner);
            let there = inner
                .devices
                .iter()
                .filter(|d| d.reachable && d.engine.is_some());
            let linked = there.filter_map(|d| Some((d.id.clone(), inner.clients.get(&d.id)?)));
            linked.map(|(id, link)| (id, link.clone())).collect()
        };
        let asked_all = self.block(async {
            let mut all = Vec::new();
            for (id, client) in asked {
                let call = get::<Vec<CheckEntry>>(objects::DEVICE, dv::GET_CHECKS);
                match answered(&client, client.call(call)).await {
                    Ok(Some(said)) => all.push((id, Checks::Said(said, 0))),
                    Ok(None) => {}
                    Err(Error::Status(OcaStatus::BadMethod | OcaStatus::NotImplemented)) => {
                        all.push((id, Checks::TooOld));
                    }
                    Err(_) => {}
                }
            }
            Ok(all)
        });
        let checks: Vec<(String, Checks)> = asked_all.unwrap_or_default();
        ready::ready(&devices, &[], &checks, waiting, set).text()
    }

    /// The engines "Report" offers: each one watched that may be an engine, and why one cannot
    /// answer.
    pub fn report_engines(&self) -> Vec<ReportEngine> {
        let watched = self.engines().into_iter();
        watched
            .filter(|w| w.engine != Some(false))
            .map(|w| ReportEngine {
                host: host_of(&w.id).to_string(),
                name: match w.name.is_empty() {
                    true => w.id.clone(),
                    false => w.name,
                },
                why: match w.up {
                    true => String::new(),
                    false => words::NO_ANSWER_REPORT.to_string(),
                },
                id: w.id,
            })
            .collect()
    }

    /// "Report": each engine of `ids` asked for its report, [`report::AT_ONCE`] at a time, and
    /// the answers made one file ([`report::make_file`]). `step`: how many of how many have
    /// answered. Waits up to 20 s for an engine: call it off the main thread.
    pub fn report(
        &self,
        ids: &[String],
        step: &(dyn Fn(usize, usize) + Sync),
        clock: &str,
    ) -> ReportFile {
        let listed = self.report_engines();
        let versions: BTreeMap<String, String> = self
            .mirrors()
            .into_iter()
            .map(|d| (d.id, d.version))
            .collect();
        let chosen: Vec<(ReportEngine, Option<Link>)> = {
            let inner = lock(&self.inner);
            let chosen = listed.into_iter().filter(|e| ids.contains(&e.id));
            chosen
                .map(|e| {
                    let link = inner.clients.get(&e.id).filter(|_| e.why.is_empty());
                    let link = link.cloned();
                    (e, link)
                })
                .collect()
        };
        let of = chosen.len();
        let mut answers: Vec<Option<Answer>> = vec![None; of];
        let mut waiting = chosen.into_iter().enumerate();
        let all = self.block(async {
            let mut asked = tokio::task::JoinSet::new();
            let mut done = 0;
            step(done, of);
            loop {
                while asked.len() < report::AT_ONCE {
                    let Some((at, (engine, link))) = waiting.next() else {
                        break;
                    };
                    let version = versions.get(&engine.id).cloned().unwrap_or_default();
                    asked.spawn(async move {
                        let got = match link {
                            Some(link) => ask_report(&link, &version).await,
                            None => Err(words::NO_ANSWER_REPORT.to_string()),
                        };
                        let answer = Answer {
                            name: engine.name,
                            host: engine.host,
                            got,
                        };
                        (at, answer)
                    });
                }
                let Some(ended) = asked.join_next().await else {
                    break;
                };
                if let Ok((at, answer)) = ended {
                    answers[at] = Some(answer);
                }
                done += 1;
                step(done, of);
            }
            Ok(())
        });
        // Nothing was asked where the core is shutting down.
        let _ = all;
        let answers: Vec<Answer> = answers.into_iter().flatten().collect();
        report::make_file(&answers, now_ms(), clock)
    }

    /// Engine `id` shows which computer it is, for 10 s.
    pub fn identify_now(&self, id: &str) -> Result<(), CoreError> {
        self.edit(id, "", Part::Manager, |client| async move {
            client
                .call(oca_identification_actuator::set_active(
                    objects::IDENTIFY,
                    true,
                ))
                .await
        })
    }

    /// Refused when `id` is a Dante device an engine found: it is set up in Dante
    /// Controller, never here.
    fn not_dante(&self, id: &str) -> Result<(), CoreError> {
        if model::dante_found(&self.mirrors())
            .iter()
            .any(|x| x.id == id)
        {
            return Err(CoreError::refused(words::DANTE));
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
        self.not_dante(id)?;
        if text.len() > TEXT_MOST {
            return Err(CoreError::refused(words::TOO_LONG));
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
            let read = read_parts(&client, &parts, &self.settings);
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
        let (client, writing, conn) = Self::engine_in(&lock(&self.inner), id)?;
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
        let (client, _) = self.engine(id)?;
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
        // The end of the phone's own send, on its own connection.
        // Checked and cloned in one hold of the lock: the client is of the connection checked.
        let (client, writing) = {
            let inner = lock(&self.inner);
            if inner.conns.get(id) != Some(&conn) {
                return Ok(());
            }
            match Self::engine_in(&inner, id)? {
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

/// The ports at which an endpoint has a channel in `now` that it had not in `before`.
fn come(before: &Endpoints, now: &Endpoints) -> BTreeSet<Port> {
    let all = |list: &Endpoints| {
        let each = list.iter().flat_map(|e| {
            let of = move |(channel, port)| (e.id_internal, channel, port);
            entries(&e.channel_map.0).into_iter().map(of)
        });
        each.collect::<BTreeSet<_>>()
    };
    let new = all(now)
        .difference(&all(before))
        .copied()
        .collect::<Vec<_>>();
    new.into_iter().map(|(_, _, port)| port).collect()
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

/// Why a change was not made, or may not have been.
enum NotMade {
    /// The engine refused it.
    Refused(OcaStatus),
    Other(CoreError),
}

impl NotMade {
    fn said(self) -> CoreError {
        match self {
            NotMade::Refused(status) => refusal(Error::Status(status)),
            NotMade::Other(e) => e,
        }
    }
}

/// Makes one step of a pick.
async fn make(
    link: &Link,
    app: &OcaMediaTransportApplicationProxy<Link>,
    step: single::Step,
) -> Result<(), NotMade> {
    use OcaMediaStreamEndpointCommand::Start;
    let call = match step {
        single::Step::Change { id, set, clear } => {
            return changed(link, UNANSWERED, single::change_map(link, id, set, clear)).await
        }
        single::Step::Whole(call) => call,
    };
    match call {
        model::Call::SetMap { id, map, .. } => {
            let set = app.set_endpoint_channel_map(id, OcaMultiMap(map));
            changed(link, UNANSWERED, set).await
        }
        model::Call::Add { endpoint } => {
            let add = app.add_endpoint(endpoint, OcaMediaStreamEndpointState::Running);
            changed(link, UNANSWERED, add).await.map(|_| ())
        }
        model::Call::Delete { id } => changed(link, UNANSWERED, app.delete_endpoint(id)).await,
        model::Call::Start { id } => {
            changed(link, UNANSWERED, app.apply_endpoint_command(id, Start)).await
        }
        model::Call::DanteRoute {
            uid,
            channel,
            source,
        } => {
            changed(
                link,
                UNANSWERED,
                set_dante_route(link, uid, channel, source),
            )
            .await
        }
    }
}

/// [`changed`], with the refusal in words.
async fn change<T>(
    link: &Link,
    unanswered: &str,
    call: impl Future<Output = Result<T, Error>>,
) -> Result<T, CoreError> {
    let made = changed(link, unanswered, call).await;
    made.map_err(NotMade::said)
}

/// Makes `call`, which changes something on the engine at `link`. Without an answer in time
/// ([`answered`]) the connection is ended at once, so that the change is not made later by
/// itself, and `unanswered` is said: it may have been made already.
async fn changed<T>(
    link: &Link,
    unanswered: &str,
    call: impl Future<Output = Result<T, Error>>,
) -> Result<T, NotMade> {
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
            Err(NotMade::Other(CoreError::refused(unanswered)))
        }
        answer => {
            open.0 = None;
            answer.map_err(|e| match e {
                Error::Status(status) => NotMade::Refused(status),
                other => NotMade::Other(refusal(other)),
            })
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
        let has_blocks = control.has_blocks(&id);
        self.control.rt.spawn(async move {
            if let Ok(read) = read_routes(&client, has_blocks).await {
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

/// Connects to address `place` again and again for as long as the task (`number`) is its own.
/// Whose each connection is, who answers says ([`Inner::answers`]).
async fn run(control: Control, place: String, number: u64) {
    let mut wait = RETRY_FIRST;
    let mut round = 0;
    loop {
        // Asked before each connection: the phone may be on another network by now.
        let (began, on) = (Instant::now(), control.reach());
        let may = control.may_connect(&place);
        let held = lock(&control.inner).loopback_only;
        let attempt = if may {
            dial(&place, round, held, control.settings.keep_alive_ms).await
        } else {
            None
        };
        round = if attempt.is_some() { 0 } else { round + 1 };
        if attempt.is_none() {
            let mut inner = lock(&control.inner);
            if inner.is_task(&place, number) && may && inner.tried_on.as_ref() == Some(&on) {
                let tries = inner.tried.entry(place.clone()).or_default();
                while tries.len() >= TRIES_KEPT {
                    tries.pop_front();
                }
                tries.push_back(began);
            }
        }
        if let Some((at, client)) = attempt {
            {
                let mut inner = lock(&control.inner);
                // Dropped as it connected: no connection is kept of a mirror that is gone.
                if !inner.is_task(&place, number) {
                    client.close();
                    return;
                }
                inner.links.insert(place.clone(), client.clone());
                inner.tried.remove(&place);
            }
            if session(&control, (&place, number), at, &client).await {
                wait = RETRY_FIRST;
            }
            client.close();
        }
        if !control.lost(&place, number) {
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
async fn session(control: &Control, task: (&str, u64), at: SocketAddr, client: &Link) -> bool {
    let Ok(engine) = has_role(client, objects::ENGINE, roles::ENGINE).await else {
        return false;
    };
    if engine {
        let Ok(joins) = has_role(client, single::OBJECT, single::ROLE).await else {
            return false;
        };
        client.set_joins(joins);
    }
    // Who it is, before anything else is asked of it or kept.
    let Ok((who, name)) = who_answers(client).await else {
        return false;
    };
    // An older device has no such method, and refuses: then nothing is known.
    let run = match engine {
        true => client.call(get(objects::DEVICE, GET_INSTANCE)).await,
        false => Ok(None),
    };
    let Ok(run) = run.or_else(soft) else {
        return false;
    };
    let on = On {
        at: Some(at),
        run: run.filter(|run: &[u8; 16]| *run != [0; 16]),
    };
    let is = Is::new(who.map(|w| w.aid), &name);
    let Some((id, conn)) = control.answers(task, is, client, on) else {
        return false;
    };
    let id = id.as_str();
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
    // Its saved sets: that they are others now is counted, and read when a screen shows them.
    if client.joins() {
        if let Ok(mut sub) = client.subscribe(single::OBJECT, PROPERTY_CHANGED).await {
            let (control, client) = (control.clone(), client.clone());
            forwarders.push(tokio::spawn(async move {
                while sub.next().await.is_some() {
                    client
                        .sets()
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    (control.changed)();
                }
            }));
        }
    }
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
    let read = read_parts(client, &parts, &control.settings).await;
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
        if inner.conns.get(id) == Some(&conn) {
            inner.up.insert(id.to_string(), Instant::now());
        }
        inner.reached(id, conn)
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
        conn,
        client.clone(),
        engine,
    )));
    let mut hearing = !forwarders.is_empty();
    let mut who = tokio::time::interval(ASK_AGAIN);
    who.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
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
            // One that stated no device ID where one that does was is asked again: a read that
            // failed once does not keep it another device.
            _ = who.tick(), if engine && lock(&control.inner).no_id_yet(id) => {
                if !read_changed(control, id, client, &[Part::Device]).await {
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
async fn vigil(control: Control, id: String, conn: u64, link: Link, engine: bool) {
    let mut said = None;
    loop {
        let (old, next, ask) = link.look();
        if old != said && !control.set_old(&id, conn, old) {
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
        match read_parts(client, parts, &control.settings).await {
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
    /// The same of the Dante output blocks.
    kept_blocks: u64,
    /// The last ticket given when the latest write began: reads up to it are older than it.
    before_write: u64,
    /// The order the endpoints kept are in ([`Link::order`]).
    order: Option<u64>,
    /// Another number after each change of the mirror.
    version: u64,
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

    /// [`Reads::keep`], of the Dante output blocks.
    fn keep_blocks(&mut self, ticket: u64) -> bool {
        Self::newer(ticket, self.before_write, &mut self.kept_blocks)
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
    /// Its model and version, where they were asked for and it says them.
    product: Option<(String, String)>,
    transport: Option<Transport>,
    device: Option<DeviceRead>,
    engine: Option<EngineRead>,
    /// The Dante output blocks, when they were asked for: `Some(None)` from an engine that does none.
    blocks: Option<Option<DanteBlocksEntry>>,
}

type Transport = (
    Vec<anyway_control_client::model::OcaPort>,
    Endpoints,
    Vec<(
        u32,
        anyway_control_client::model::OcaMediaStreamEndpointStatus,
    )>,
    // The order they are in ([`Link::order`]); None: it changed while they were read, and they
    // are read again.
    Option<u64>,
);

struct DeviceRead {
    info: Option<DeviceInfoEntry>,
    states: Vec<StateEntry>,
    send_states: Vec<SendStateEntry>,
    latencies: Vec<LatencyEntry>,
    device_states: Vec<DeviceStateEntry>,
    clock: Option<DeviceClockEntry>,
    access: Option<AccessEntry>,
}

struct EngineRead {
    streams_seen: Vec<StreamSeenEntry>,
    devices_found: Vec<FoundDeviceEntry>,
    alerts: Vec<AlertEntry>,
    output_groups: Vec<OutputGroupEntry>,
    health: Option<HealthEntry>,
    web_url: Option<String>,
    metrics_url: Option<String>,
}

impl Read {
    fn apply(self, d: &mut Device) {
        if let Some(n) = self.name {
            d.name = n;
        }
        if let Some(r) = self.role {
            d.role = r;
        }
        if let Some((model, version)) = self.product {
            (d.model, d.version) = (model, version);
        }
        if let Some((ports, endpoints, statuses, _)) = self.transport {
            d.ports = Some(ports);
            d.endpoints = Some(endpoints);
            d.statuses = statuses;
        }
        if let Some(blocks) = self.blocks {
            d.dante = blocks;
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
            d.latencies = r.latencies;
            d.device_states = r.device_states;
            d.clock = r.clock;
            d.device_states_read = true;
            d.access = r.access.map(|a| model::Access {
                role: a.role,
                locked: a.locked,
            });
        }
        if let Some(r) = self.engine {
            d.streams_seen = r.streams_seen;
            d.devices_found = r.devices_found;
            d.alerts = r.alerts;
            d.output_groups = r.output_groups;
            d.health = r.health;
            d.web_url = r.web_url.unwrap_or_default();
            d.metrics_url = r.metrics_url.unwrap_or_default();
        }
    }
}

/// Reads the objects named. A lost connection is an error; a member the device does not
/// answer (an older engine) is left empty.
async fn read_parts(client: &Link, parts: &[Part], s: &Settings) -> Result<Read, Error> {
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
                if s.facts {
                    let product = client.call(oca_device_manager::get_product(1)).await;
                    let product = product.map(Some).or_else(soft)?;
                    read.product = product.map(|p| (p.name, p.revision_level));
                }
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
                    latencies: listed(client.call(get(o, dv::GET_LATENCIES)).await)?,
                    device_states: listed(client.call(get(o, dv::GET_DEVICE_STATES)).await)?,
                    clock: client.call(get(o, dv::GET_CLOCK)).await.or_else(soft)?,
                    access: match s.facts {
                        true => client.call(get(o, dv::GET_MY_ACCESS)).await.or_else(soft)?,
                        false => None,
                    },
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
                    web_url: match s.web_page || s.facts {
                        true => client.call(get(o, en::GET_WEB_URL)).await.or_else(soft)?,
                        false => None,
                    },
                    metrics_url: match s.facts {
                        true => {
                            let url = client.call(get(o, en::GET_METRICS_URL)).await;
                            url.or_else(soft)?
                        }
                        false => None,
                    },
                });
                read.blocks = Some(read_blocks(client).await?);
            }
        }
    }
    Ok(read)
}

/// The transport object's ports, endpoints and their statuses.
async fn read_transport(client: &Link) -> Result<Transport, Error> {
    let order = client.order();
    let app: OcaMediaTransportApplicationProxy<Link> = client.object(objects::STREAMS);
    let ports = app.get_ports().await?;
    let endpoints = app.get_endpoints().await?;
    let statuses = app
        .get_endpoint_statuses()
        .await
        .map(|m| m.0)
        .or_else(|e| soft(e).map(Option::unwrap_or_default))?;
    let order = Some(order).filter(|o| *o == client.order());
    Ok((ports, endpoints, statuses, order))
}

/// [`read_transport`] with its questions asked together: one time there and back.
async fn read_transport_at_once(client: &Link) -> Result<Transport, Error> {
    let app: OcaMediaTransportApplicationProxy<Link> = client.object(objects::STREAMS);
    let statuses = async {
        let read = app.get_endpoint_statuses().await.map(|m| m.0);
        read.or_else(|e| soft(e).map(Option::unwrap_or_default))
    };
    let order = client.order();
    let (ports, endpoints, statuses) =
        tokio::try_join!(app.get_ports(), app.get_endpoints(), statuses)?;
    let order = Some(order).filter(|o| *o == client.order());
    Ok((ports, endpoints, statuses, order))
}

/// What a pick is planned from: the endpoints and, with `lines`, the Dante output blocks, asked for
/// together.
async fn read_routes(client: &Link, blocks: bool) -> Result<Read, Error> {
    let blocks = async {
        match blocks {
            true => read_blocks(client).await.map(Some),
            false => Ok(None),
        }
    };
    let (transport, blocks) = tokio::try_join!(read_transport_at_once(client), blocks)?;
    Ok(Read {
        transport: Some(transport),
        blocks,
        ..Read::default()
    })
}

/// The Dante output blocks, all pages of one generation; None from an engine before class version 7,
/// which has none. Where they change with every read of them, the last whole read is taken.
async fn read_blocks(client: &Link) -> Result<Option<DanteBlocksEntry>, Error> {
    let mut all: Option<DanteBlocksEntry> = None;
    let mut again = 0;
    for _ in 0..PAGES_MOST {
        let start = all.as_ref().map_or(0, |a| a.blocks.len() as u32);
        let page = (start, BLOCKS_PAGE);
        let call = Call::new(objects::ENGINE, en::GET_DANTE_BLOCKS, &page, |n, bytes| {
            <(DanteBlocksEntry,) as Params>::decode_params(n, bytes).map(|(v,)| Some(v))
        });
        let Some(mut got) = client.call(call).await.or_else(soft)? else {
            return Ok(None);
        };
        let last = got.blocks.is_empty();
        match all.as_mut() {
            Some(a) if a.generation != got.generation && again < BLOCKS_AGAIN => {
                // They changed between two pages: from the first again.
                again += 1;
                all = None;
                continue;
            }
            Some(a) => {
                let new = |b: &DanteBlockEntry| a.blocks.iter().all(|x| x.uid != b.uid);
                got.blocks.retain(new);
                a.blocks.append(&mut got.blocks);
            }
            None => all = Some(got),
        }
        let whole = |a: &DanteBlocksEntry| a.blocks.len() as u32 >= a.total;
        if last || all.as_ref().is_some_and(whole) {
            break;
        }
    }
    Ok(all)
}

/// What channel `channel` of the Dante output block `uid` carries from now on.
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

/// The address of the device at `id` ("host:port", or "[v6]:port").
fn host_of(id: &str) -> &str {
    let place = place_in(id);
    let host = place.rsplit_once(':').map_or(place, |(host, _)| host);
    host.trim_start_matches('[').trim_end_matches(']')
}

fn now_ms() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |s| s.as_millis() as u64)
}

/// The report of the engine at `link`, of `version` ("" when it says none): asked again while it
/// is being made, [`report::WAIT`] in all.
async fn ask_report(link: &Link, version: &str) -> Result<Got, String> {
    let asked = now_ms();
    let until = tokio::time::Instant::now() + report::WAIT;
    loop {
        let call = get::<ReportEntry>(objects::DEVICE, dv::GET_REPORT);
        let said = tokio::time::timeout_at(until, answered(link, link.call(call))).await;
        let why = match said {
            Ok(Ok(Some(report))) => {
                return Ok(Got {
                    asked,
                    answered: now_ms(),
                    report,
                })
            }
            Ok(Err(Error::Status(OcaStatus::ProcessingFailed)))
                if tokio::time::Instant::now() < until =>
            {
                tokio::time::sleep(report::AGAIN).await;
                continue;
            }
            Ok(Err(Error::Status(OcaStatus::BadMethod | OcaStatus::NotImplemented))) => {
                let version = match version {
                    "" => String::new(),
                    v => format!(" ({v})"),
                };
                format!("its version{version} gives no report; needs an update")
            }
            Ok(Err(e @ Error::Status(_))) => match refusal(e) {
                CoreError::Refused { reason } => reason,
                _ => words::NO_ANSWER_REPORT.to_string(),
            },
            _ => words::NO_ANSWER_REPORT.to_string(),
        };
        return Err(why);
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
mod swaps;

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
            "More than 122 devices found do not answer yet. Are they on?"
        );
        assert_eq!(
            not_shown_line(1, false).unwrap(),
            "1 device found does not answer yet. Is it on?"
        );
        assert_eq!(not_shown_line(0, false), None);
        for n in [0, 1] {
            let line = not_shown_line(n, true).unwrap();
            assert!(line.starts_with("Some devices found do not answer"));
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
        let (at, is) = (id.parse().unwrap(), Is::new(None, "Amp"));
        lock(&control.inner).answers(id, is, at, None);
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
    pub(super) fn told() -> (tokio::runtime::Runtime, Control, std::path::PathBuf) {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let reach: ReachNow = Arc::new(|| on("192.0.2.77"));
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("anyway-told-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let known = crate::known::Known::load(dir.join(crate::known::FILE));
        // As the desktop's window has it; the phone's own way is in tests/control.rs.
        let control = Control::with(rt.handle().clone(), Arc::new(|| {}), Settings::default());
        (rt, control.remember(known, reach), dir)
    }

    /// The device with `aid`, named as its address, answers at `id` (or did).
    pub(super) fn says(control: &Control, id: &str, reachable: bool, aid: [u8; 16]) {
        let row = connects(control, id, id, Some(aid));
        control.update(&row, |d| d.reachable = reachable);
        if !reachable {
            lock(&control.inner).off(&row);
        }
    }

    /// The device "Desk" with the ID 7 7 7 answers at `id` (or did).
    fn says_as(control: &Control, id: &str, reachable: bool) {
        let row = connects(control, id, "Desk", Some([7; 16]));
        if !reachable {
            lock(&control.inner).off(&row);
        }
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
        inner.is.insert(at(n), Is::new(Some([n; 16]), "Amp"));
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
        let other = Is::new(Some([77; 16]), "Other");
        let saved = lock(&control.inner).is.insert(at(9), other).unwrap();
        none(&control, "not the one that was saved there");
        lock(&control.inner).is.insert(at(9), saved);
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
        says_as(&control, own, true);
        says_as(&control, own, false);
        control.found_nearby("192.0.2.66", 65000, "Stranger".into());
        says_as(&control, stranger, true);
        // Its own is silent: by the ID it is one device, listed once, where it answers.
        assert_eq!(ids(&control.snapshot()), [own]);
        assert_eq!(control.place_of(own), stranger);
        // Both answer: they are two, whatever either says.
        says_as(&control, own, true);
        let shown = control.snapshot();
        assert_eq!(shown.len(), 2);
        // As the app lists them, which would fold two that say one ID.
        assert_eq!(model::rows(&shown).len(), 2);
        let line = control.found_note().unwrap();
        assert!(line.contains("says it is the same device as"), "{line}");
        for d in &shown {
            assert!(control.note_of(&d.id).unwrap().ends_with(&line));
        }
        control.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Of two of the person's own with one ID (cards cloned from one image, or one device at two
    /// addresses, which cannot be told apart) both are there while both answer, and a line says
    /// so; else they are one entry: the one that answers, or the one added last. (Where it was seen
    /// that they are two, each stays: `swaps.rs`.)
    #[test]
    fn every_own_entry_is_listed_whatever_ids_are_said() {
        let (_rt, control, dir) = told();
        let (a, b) = ("192.0.2.41:65000", "[2001:db8::41]:65000");
        control.add(a);
        control.add(b);
        for (a_on, b_on) in [(true, true), (true, false), (false, true), (false, false)] {
            says_as(&control, a, a_on);
            says_as(&control, b, b_on);
            let shown = control.snapshot();
            let both = a_on && b_on;
            let one = if a_on { a } else { b };
            assert_eq!(ids(&shown), if both { vec![a, b] } else { vec![one] });
            assert!(shown.iter().all(|d| d.reachable == (a_on || b_on)));
            assert_eq!(model::rows(&shown).len(), shown.len(), "nor folded there");
            let line = control.found_note();
            let says = "says it is the same device as";
            assert_eq!(line.as_ref().is_some_and(|l| l.contains(says)), both);
            assert_eq!(
                (control.note_of(a), control.note_of(b)),
                (line.clone(), line)
            );
        }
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
            inner.conns.insert(id.into(), 1);
            assert!(inner.reached(id, 1).is_none());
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
            inner.conns.insert(id.into(), 2);
            assert!(inner.reached(id, 1).is_none(), "an older one of its");
            assert!(inner.reached(id, 2).is_some(), "last of the list again");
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
            control.not_dante(&id),
            Err(CoreError::refused(words::DANTE))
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
        // The one read about, though it is another that is there now.
        let other = format!("{id}#{}", crate::known::Who::hex(&[2; 16]));
        let wrong = Shown {
            id: other.clone(),
            ..read.clone()
        };
        let name = control.shown_now(&other).unwrap().name;
        assert_eq!(control.add_shown(&wrong), Err(another_here(&wrong, &name)));
        assert_eq!(control.add_shown(&read), Ok(()));
        let inner = lock(&control.inner);
        assert!(inner.found.is_own(id) && !inner.found.is_own(&other));
        drop(inner);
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
            lock(&control.inner).is.get(id).map(|is| is.name.as_str()),
            Some("Amp")
        );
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
        assert_eq!(control.pair_shown(&desk, None), Err(CoreError::Unreachable));
        let bar = shown("Bar", None);
        assert_eq!(
            control.pair_shown(&desk, Some(bar)),
            Err(another_here(&desk, "Bar"))
        );
        let with_id = shown("Desk", Some([2; 16]));
        assert_eq!(
            control.pair_shown(&desk, Some(with_id.clone())),
            Err(another_here(&desk, "Desk"))
        );
        assert_eq!(
            control.pair_shown(&with_id, Some(desk.clone())),
            Err(another_here(&with_id, "Desk"))
        );
        // Neither an ID nor a name: shown so, and asked; paired as it answered.
        let nameless = shown("", None);
        assert_eq!(
            control.pair_shown(&nameless, Some(nameless.clone())),
            Ok(id.to_string())
        );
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

    /// The device `name` with `aid` answers at address `place`: its key.
    pub(super) fn connects(
        control: &Control,
        place: &str,
        name: &str,
        aid: Option<[u8; 16]>,
    ) -> String {
        lock(&control.inner).stop(place);
        task(control, place);
        let id = {
            let mut inner = lock(&control.inner);
            let at = anyway_route_core::reach::literal(place);
            let at = at.or_else(|| inner.at.get(place).copied());
            let at = at.unwrap_or_else(|| "192.0.2.99:65000".parse().unwrap());
            let (id, _, notes) = inner.answers(place, Is::new(aid, name), at, None);
            drop(inner);
            notes.into_iter().for_each(crate::known::Note::write);
            id
        };
        control.update(&id, |d| {
            (d.engine, d.reachable, d.name) = (Some(true), true, name.into());
            d.info = aid.map(|aid| DeviceInfoEntry {
                aid,
                ..DeviceInfoEntry::default()
            });
        });
        id
    }

    /// A task number for device `id`, as `run` holds one while it is connected.
    pub(super) fn task(control: &Control, id: &str) -> u64 {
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
        let there = connects(&control, id, "Bravo", None);
        assert!(matches!(
            control.add_shown(&alpha),
            Err(CoreError::Refused { .. })
        ));
        assert!(!lock(&control.inner).found.is_own(id));
        // As Bravo was read on this connection: done.
        let bravo = control.shown_now(&there).unwrap();
        assert_eq!(control.add_shown(&bravo), Ok(()));
        assert!(!lock(&control.inner).found.is_own(id));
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
                latencies: Vec::new(),
                device_states: Vec::new(),
                clock: None,
                access: None,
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
            transport: Some((Vec::new(), Vec::new(), Vec::new(), None)),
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
            let mut inner = lock(&control.inner);
            inner.conns.insert(id.into(), conn);
            inner.way.insert(id.into(), id.into());
        };
        let old = Some(Old {
            good: 5_000,
            now_and_then: false,
        });
        connect(1);
        assert!(control.set_old(id, 1, old));
        assert_eq!(control.old().len(), 1);
        // The connection goes, and the silence with it.
        lock(&control.inner).conns.remove(id);
        assert!(control.lost(id, number));
        assert!(control.old().is_empty());
        assert!(!control.set_old(id, 1, old), "none is up");
        connect(2);
        assert!(!control.set_old(id, 1, old), "another is up");
        assert!(control.old().is_empty());
        assert!(control.set_old(id, 2, old));
    }
}
