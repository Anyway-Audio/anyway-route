// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! DNS-SD for `anyway-route run`, with anyway-control-discovery: the engine announces its AES70
//! listeners (OCP.1 over TCP as `_oca._tcp`, the device core's WebSocket listener as
//! `_ocaws._tcp`) under its device name, and browses for the other AES70 devices on the
//! network. `--no-announce` turns both off. The page's own listener (8080) is not announced.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use anyway_control_discovery::net::anyway_dns::browser::{BrowseEvent, BrowseLimits};
use anyway_control_discovery::net::anyway_dns::driver::{InterfaceChoice, MdnsConfig};
pub use anyway_control_discovery::net::Listener;
use anyway_control_discovery::net::{
    Announcement, AnnouncementEnd, AnnouncementState, AnywayEngine, BrowseOptions, DeviceBrowser,
    DeviceEvent, EngineError, SkipReason,
};
pub use anyway_control_discovery::AnywayKeys;
use anyway_control_discovery::{DeviceRecord, Transport};
use anyway_route::core::network::{FoundEngine, Product};
use anyway_route::core::profile::Profile;
use anyway_route::core::versions::Word;
use tokio::sync::watch;

mod found;
mod origins;
mod room;
mod word;

pub use found::*;
pub use origins::*;
pub use room::*;
use word::Worded;

/// How often the names announced are read again.
const NAME_POLL: std::time::Duration = std::time::Duration::from_secs(1);

/// What is said, as a history line of the engine.
pub type Say = Arc<dyn Fn(String) + Send + Sync>;

/// This engine's own instance name, as its announcement holds it: `None` while that is not
/// known yet (the browse holds its list until it is, so the engine never lists itself),
/// `Some(None)` when it is known that none is held (every listener skipped, or the
/// announcement ended).
pub type Own = Option<Option<String>>;

/// The multicast DNS engine and this engine's own instance name. Dropped, it stops multicast
/// DNS for every handle (see `Drop`).
pub struct Dnssd {
    pub engine: AnywayEngine,
    /// The engine's own interface address, by which a Dante device's addresses are ranked.
    pub near: std::sync::Mutex<Option<Ipv4Addr>>,
    /// How many devices are listed.
    pub profile: Profile,
    own: Arc<watch::Sender<Own>>,
    say: Say,
    /// What this engine and the others say of a newer version, in the announcements.
    worded: Worded,
    words: Words,
}

/// What the devices found say of a newer version, by device ID, as the browse last saw them.
type Words = Arc<std::sync::Mutex<Vec<([u8; 16], Word)>>>;

impl Dnssd {
    /// Starts multicast DNS (anyway-dns, beside the system's responder) on the interface holding
    /// `address`, the engine's own ([`mdns_config`]); the error says why it could not.
    pub fn start(address: Ipv4Addr, profile: Profile, say: Say) -> Result<Dnssd, String> {
        let engine =
            AnywayEngine::start(mdns_config(address, profile)).map_err(|e| e.to_string())?;
        let mut d = Dnssd::on(engine, say);
        d.profile = profile;
        // A Dante device on two networks is listed at its address nearest this one.
        *d.near.lock().unwrap_or_else(|p| p.into_inner()) = Some(address);
        Ok(d)
    }

    /// On a multicast DNS engine already started (a test's, on loopback).
    pub fn on(engine: AnywayEngine, say: Say) -> Dnssd {
        Dnssd {
            worded: Worded::new(engine.clone()),
            words: Words::default(),
            engine,
            near: std::sync::Mutex::new(None),
            profile: Profile::default(),
            own: Arc::new(watch::channel(None).0),
            say,
        }
    }

    /// What the engines found say of a newer version.
    pub fn words(&self) -> Vec<([u8; 16], Word)> {
        self.words.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Announces this engine's own word of it. Called again and again.
    pub fn say_word(&self, word: &Word) {
        self.worded.say(word);
    }

    /// Announces `listeners` (the server's OCP.1 TCP listener and the device core's WebSocket
    /// listener; not the page's, whose WebSocket is for the engines' own pages) under the names
    /// `names` gives (the device's name and its model), with the device core's TXT keys `keys`
    /// gives (`anyway`, `aid`, `caps`, `st`, `fw`) on every service; both are followed as they
    /// change (read every second: a change of the keys updates the records in place). `named`
    /// is told the instance name it is announced under once it is live, again after a conflict
    /// renames it, and None when it ends. Dropped, the services are withdrawn. Says what it is announced as, and what could not be. Must be
    /// called in a tokio runtime.
    pub fn announce(
        &self,
        listeners: &[Listener],
        names: impl Fn() -> (String, String) + Send + 'static,
        keys: impl Fn() -> AnywayKeys + Send + 'static,
        keys_refused: impl Fn(Option<String>) + Send + 'static,
        named: impl Fn(Option<String>) + Send + 'static,
    ) -> Arc<Announcement> {
        let (name, model) = names();
        let mut told = keys();
        // Why the keys were refused when last given (None: taken), and why the keys announced
        // are not the engine's, as last told.
        let mut given: Option<String> = None;
        let announcement =
            match Announcement::start_with(&self.worded, &name, &model, listeners, Some(&told)) {
                Ok(a) => a,
                Err(e) => {
                    given = Some(format!("{e}"));
                    Announcement::start(&self.worded, &name, &model, listeners)
                }
            };
        let mut refused = given.clone();
        keys_refused(refused.clone());
        let announcement = Arc::new(announcement);
        let following = Arc::downgrade(&announcement);
        tokio::spawn(async move {
            let mut last = (name, model);
            loop {
                tokio::time::sleep(NAME_POLL).await;
                // Dropped: withdrawn, nothing more to follow.
                let Some(announcement) = following.upgrade() else {
                    break;
                };
                let state = announcement.state();
                if state.stopped {
                    break;
                }
                let now = names();
                if now != last {
                    announcement.set_names(&now.0, &now.1);
                    last = now;
                }
                // The state bits (a lock) or the capability bits changed: the records are
                // updated in place (at most ten times a minute, the latest winning). Keys
                // refused, or a record the announcer could not write, stand until good keys go
                // out.
                let now = keys();
                if now != told {
                    given = announcement
                        .set_anyway(Some(&now))
                        .err()
                        .map(|e| format!("{e}"));
                    told = now;
                }
                let why = given
                    .clone()
                    .or_else(|| state.anyway_error.as_ref().map(|e| format!("{e}")));
                if why != refused {
                    keys_refused(why.clone());
                    refused = why;
                }
            }
        });
        tokio::spawn(report(
            announcement.subscribe(),
            self.own.clone(),
            self.say.clone(),
            named,
        ));
        announcement
    }

    /// Browses for AES70 devices, and for Dante devices (`crate::dante`); `told` gets the list
    /// each time it changes (this engine left out), and it is said who comes and goes; `products`, what
    /// the Dante devices say of themselves.
    pub fn browse(
        &self,
        told: impl FnMut(Vec<FoundEngine>, Origins) + Send + 'static,
        products: impl FnMut(Vec<Product>) + Send + 'static,
    ) -> tokio::task::JoinHandle<()> {
        // Room for more than are listed, so that the alert can say how many are not.
        let mut options = BrowseOptions::default();
        options.limits.max_devices = self.profile.engines_counted();
        let browser = DeviceBrowser::start(&self.engine, options);
        // And the Dante devices, by Dante's own DNS-SD (browse and resolve only).
        let dante = crate::dante::start(
            self.engine.mdns(),
            self.profile,
            *self.near.lock().unwrap_or_else(|p| p.into_inner()),
            self.say.clone(),
            products,
        );
        let words = self.words.clone();
        let told_words = move |now| *words.lock().unwrap_or_else(|p| p.into_inner()) = now;
        tokio::spawn(browse(
            Room::new("AES70 devices", self.profile),
            browser,
            self.own.subscribe(),
            dante,
            self.say.clone(),
            (told, told_words),
        ))
    }
}

/// Multicast DNS on the interface holding `address` only (loopback when it is loopback), as the
/// NMOS node's and the page name's election's (claim.rs) are: the engine's listeners are bound to that
/// address and no other. On every interface (anyway-dns's default), a computer with two
/// interfaces on one network (wired and Wi-Fi, say) answers for its host name
/// (anyway-dns's own, the SRV target) on both, each with its own address in a unique
/// (cache-flush) A record: the other engines then take whichever answer came last, and half the
/// time it is the address nothing listens on. On the one interface the A record is only the
/// address the engine serves. The second interface (`--second-interface`, ST 2022-7) carries the
/// second paths' media only; nothing is announced or browsed there, as nothing listens there,
/// and nor are a Dante device's secondary network nor any other network reached only through
/// another interface. A loopback engine has multicast DNS on loopback only. An engine on every
/// interface (`--interface 0.0.0.0`) has it on every interface, as before.
///
/// Its browsers hold what the engine counts ([`browse_limits`]).
pub fn mdns_config(address: Ipv4Addr, profile: Profile) -> MdnsConfig {
    let mut config = MdnsConfig::default();
    config.browse_limits = browse_limits(profile);
    if !address.is_unspecified() {
        config.interfaces = InterfaceChoice::Addresses(vec![address]);
    }
    config
}

/// What a browse of multicast DNS holds, made from what the engine lists so that it never runs
/// out first: anyway-dns drops what is past it and tells nobody. Every service of
/// [`Profile::engines`] devices in each of the two browses (AES70 and Dante): an AES70 device has at
/// most one of each type browsed. Two is usual, as for a Dante device, so of those as many are
/// held as the engine counts ([`Profile::engines_counted`]). On more than one interface
/// (`--interface 0.0.0.0`) a service counts once on each it is seen on. As many are told to be
/// gone at once: one past that would stay listed for good. What may be left out is said
/// ([`Room`]).
///
/// A service whose TXT is over 1,300 bytes, or that has no address, is never found, and
/// anyway-dns does not tell of it either.
///
/// So much room is a hostile host's to fill: by anyway-dns's own reckoning a service takes at
/// most 1,100 bytes and, for each SRV and TXT kept, 840, its TXT and 72 for each address. Two
/// of those and four addresses are kept (one of each is usual, a second while it changes), not
/// its default of four and eight, so a browse holds at most some 26 MB, and the two of an
/// engine 51 MB. A real device takes about 3 KB a service. (No more than this until anyway-dns
/// has a cap in bytes.)
fn browse_limits(profile: Profile) -> BrowseLimits {
    let services = Transport::ALL.len().max(crate::dante::SERVICES);
    let mut limits = BrowseLimits::default();
    limits.max_instances = profile.engines() * services;
    limits.max_events = limits.max_instances;
    limits.max_records_per_set = 2;
    limits.max_addresses_per_host = 4;
    limits
}

/// The announcement's and the browse's threads hold clones of the multicast DNS engine and end
/// on their own time, which may be after the program has ended, their goodbyes unsent: so the
/// Dnssd, dropped, stops the engine for every handle (`Mdns::shutdown`: the goodbyes are sent,
/// for at most anyway-dns's `SHUTDOWN_LIMIT`, 1.5 s, and its thread joined). It blocks that
/// long: drop the last Dnssd off the runtime.
impl Drop for Dnssd {
    fn drop(&mut self) {
        self.engine.mdns().shutdown();
    }
}

/// Follows an announcement: says the name each time it is won, and why it ended if not closed.
/// `own` is the name once live, and known to be none when every listener is skipped; once the
/// announcement ends it is not known (a restarted server announces again: until that is known,
/// the browse holds its list).
async fn report(
    mut state: watch::Receiver<AnnouncementState>,
    own: Arc<watch::Sender<Own>>,
    say: Say,
    named: impl Fn(Option<String>),
) {
    let mut said: Option<String> = None;
    let mut skipped_said = false;
    loop {
        let s = state.borrow_and_update().clone();
        if !skipped_said && !s.skipped.is_empty() {
            skipped_said = true;
            for skipped in &s.skipped {
                let l = &skipped.listener;
                say(skipped_line(l.transport, l.addr, &skipped.reason));
            }
        }
        if s.live && s.instance != said {
            if let Some(name) = &s.instance {
                say(format!("announced by DNS-SD as \"{name}\""));
            }
            said = s.instance.clone();
            own.send_replace(Some(said.clone()));
            named(said.clone());
        } else if !s.live && s.services.is_empty() && !s.skipped.is_empty() {
            // Nothing to announce: no instance of this engine can be found.
            own.send_if_modified(|o| o.is_none() && o.insert(None).is_none());
        }
        if s.stopped {
            // Closed by its owner: a restarted server announces again, so the own name is not
            // known until then. Ended otherwise (its thread panicked, the engine refused): no
            // other announcement comes, and nothing of this engine is announced.
            let closed = matches!(s.ended, None | Some(AnnouncementEnd::Closed));
            own.send_replace(if closed { None } else { Some(None) });
            named(None);
            if let Some(why) = ended_line(s.ended.as_ref()) {
                say(why);
            }
            return;
        }
        if state.changed().await.is_err() {
            own.send_replace(None);
            named(None);
            return;
        }
    }
}

/// What is said when an announcement ends: nothing when its owner closed it.
fn ended_line(ended: Option<&AnnouncementEnd>) -> Option<String> {
    let why = match ended? {
        AnnouncementEnd::Closed => return None,
        AnnouncementEnd::Engine(e) => e.to_string(),
        AnnouncementEnd::Panicked(text) => format!("its thread panicked: {text}"),
        _ => "it ended".to_string(),
    };
    Some(format!("no longer announced by DNS-SD: {why}"))
}

/// What is said of a listener not announced: which, and why.
fn skipped_line(transport: Transport, addr: SocketAddr, reason: &SkipReason) -> String {
    let kind = match transport {
        Transport::Tcp => "OCP.1 over TCP",
        Transport::WebSocket => "the WebSocket",
        _ => "a listener",
    };
    format!("not announced by DNS-SD: {kind} on {addr}: {reason}")
}

/// Where the browse's events come from: a `DeviceBrowser`, or a test's.
pub trait Events: Send {
    fn next(&mut self) -> impl Future<Output = Result<DeviceEvent, EngineError>> + Send;
}

impl Events for DeviceBrowser {
    fn next(&mut self) -> impl Future<Output = Result<DeviceEvent, EngineError>> + Send {
        DeviceBrowser::next(self)
    }
}

/// The browse: the devices held, and the list told each time it changes, but not before this
/// engine's own name is known. The Dante devices `dante` lists (each with capability bit 16) are
/// told in the same list, in the order of name. When the browse ends, an empty list is told:
/// nothing found is kept that would not be kept up to date.
async fn browse(
    mut room: Room,
    mut events: impl Events,
    mut own: watch::Receiver<Own>,
    mut dante: watch::Receiver<Vec<FoundEngine>>,
    say: Say,
    (mut told, mut words): (
        impl FnMut(Vec<FoundEngine>, Origins),
        impl FnMut(Vec<([u8; 16], Word)>),
    ),
) {
    let mut held: BTreeMap<String, DeviceRecord> = BTreeMap::new();
    // The AES70 devices last told (what is said of comings and goings), and the whole list.
    let mut last: Vec<FoundEngine> = Vec::new();
    let mut last_told: Vec<FoundEngine> = Vec::new();
    let mut last_origins = Origins::default();
    // Whether the Dante browse may still change its list (its sender not dropped).
    let mut dante_open = true;

    loop {
        tokio::select! {
            event = events.next() => {
                let since = tokio::time::Instant::now();
                let mut next = Some(event);
                while let Some(event) = next.take() {
                    match event {
                        Ok(DeviceEvent::Found(r) | DeviceEvent::Updated(r)) => {
                            held.insert(r.instance().to_string(), r);
                        }
                        Ok(DeviceEvent::Lost { instance }) => {
                            let ways = held.remove(&instance).map_or(1, |r| r.ways().len());
                            room.lost(ways);
                        }
                        // An event this version does not know: nothing to do.
                        Ok(_) => {}
                        Err(e) => {
                            say(format!("DNS-SD: no longer browsing: {e}"));
                            for line in said_at_once(comings_and_goings(&last, &[])) {
                                say(line);
                            }
                            if !last_told.is_empty() || last_origins != Origins::default() {
                                told(Vec::new(), Origins::default());
                            }
                            return;
                        }
                    }
                    // The rest of a burst, if this is one; what comes after it is the next.
                    let left = BURST_MOST.saturating_sub(since.elapsed());
                    if left.is_zero() {
                        break;
                    }
                    next = tokio::time::timeout(BURST_QUIET.min(left), events.next()).await.ok();
                }
            },
            changed = own.changed() => if changed.is_err() {
                return;
            },
            changed = dante.changed(), if dante_open => if changed.is_err() {
                dante_open = false;
            },
        }
        if let Some(line) = room.said(held.values().map(|r| r.ways().len()).sum()) {
            say(line);
        }
        let Some(me) = own.borrow().clone() else {
            continue;
        };
        words(word::words(&held, me.as_deref()));
        let list = engines(&held, me.as_deref());
        let found_origins = origins(&held, me.as_deref());
        let mut whole = list.clone();
        whole.extend(dante.borrow_and_update().iter().cloned());
        whole.sort();
        if whole != last_told || found_origins != last_origins {
            for line in said_at_once(comings_and_goings(&last, &list)) {
                say(line);
            }
            told(whole.clone(), found_origins.clone());
            last = list;
            last_told = whole;
            last_origins = found_origins;
        }
    }
}

#[cfg(test)]
mod tests;
