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
use anyway_route::core::network::FoundEngine;
use anyway_route::core::profile::Profile;
use tokio::sync::watch;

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
}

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
            engine,
            near: std::sync::Mutex::new(None),
            profile: Profile::default(),
            own: Arc::new(watch::channel(None).0),
            say,
        }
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
            match Announcement::start_with(&self.engine, &name, &model, listeners, Some(&told)) {
                Ok(a) => a,
                Err(e) => {
                    given = Some(format!("{e}"));
                    Announcement::start(&self.engine, &name, &model, listeners)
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
    /// each time it changes (this engine left out), and it is said who comes and goes.
    pub fn browse(
        &self,
        told: impl FnMut(Vec<FoundEngine>, Origins) + Send + 'static,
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
        );
        tokio::spawn(browse(
            Room::new("AES70 devices", self.profile),
            browser,
            self.own.subscribe(),
            dante,
            self.say.clone(),
            told,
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

/// A change is told once no other has come for this long, so that a burst of them (a site
/// that powers up) is one change, and not one for each service.
pub const BURST_QUIET: Duration = Duration::from_millis(100);
/// But not later than this after the first.
pub const BURST_MOST: Duration = Duration::from_secs(1);

/// The most devices that come, move or go at once and are each named in the history: past it
/// the first ones are, and how many more there are.
const NAMED_AT_ONCE: usize = 20;

/// `lines` as they are said at once: past [`NAMED_AT_ONCE`] the rest are a count, so that a
/// thousand devices powered up together do not push everything else out of the history.
pub fn said_at_once(mut lines: Vec<String>) -> Vec<String> {
    if lines.len() > NAMED_AT_ONCE {
        let more = lines.len() - NAMED_AT_ONCE;
        lines.truncate(NAMED_AT_ONCE);
        lines.push(format!(
            "DNS-SD: and {more} more devices that came, moved or went at the same time"
        ));
    }
    lines
}

/// How long multicast DNS keeps a service that went without a word (its power cut): its PTR
/// and TXT live 75 minutes (RFC 6762, section 10), and it holds its place in the browse as long.
const GONE_KEPT: Duration = Duration::from_secs(75 * 60);

/// How full a browse of multicast DNS is, as far as can be told from outside: it says nothing
/// of what it drops. The services found, and those lost within [`GONE_KEPT`], which may hold
/// their places still. That counts too many: one that said goodbye gave its place up at once,
/// and one that is back is counted twice. So what is said is that the browse *may* be full.
pub struct Room {
    what: &'static str,
    most: usize,
    gone: VecDeque<tokio::time::Instant>,
    full: bool,
}

impl Room {
    /// For the browse for `what` that holds what `profile` says.
    pub fn new(what: &'static str, profile: Profile) -> Room {
        Room {
            what,
            most: browse_limits(profile).max_instances,
            gone: VecDeque::new(),
            full: false,
        }
    }

    /// Takes one event of the browse.
    pub fn take(&mut self, event: &BrowseEvent) {
        if matches!(event, BrowseEvent::Lost { .. }) {
            self.lost(1);
        }
    }

    /// `n` services were lost now.
    pub fn lost(&mut self, n: usize) {
        let now = tokio::time::Instant::now();
        self.gone.extend(std::iter::repeat_n(now, n));
        let over = self.gone.len().saturating_sub(self.most);
        self.gone.drain(..over);
    }

    /// What is said when the browse, with `held` services found, may have become full, and when
    /// it has room again.
    pub fn said(&mut self, held: usize) -> Option<String> {
        while self.gone.front().is_some_and(|at| at.elapsed() > GONE_KEPT) {
            self.gone.pop_front();
        }
        let gone = self.gone.len();
        let full = held + gone >= self.most;
        if full == std::mem::replace(&mut self.full, full) {
            return None;
        }
        let what = self.what;
        Some(if full {
            format!(
                "DNS-SD: the browse for {what} may be full ({held} services found and {gone} gone in the last {} minutes, of {} it holds): new ones may not be listed until some of those run out",
                GONE_KEPT.as_secs() / 60,
                self.most
            )
        } else {
            format!("DNS-SD: the browse for {what} has room again")
        })
    }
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
    mut told: impl FnMut(Vec<FoundEngine>, Origins),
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

/// What is said when the list changes: each device found, each found before that is now at
/// other addresses (a service added or withdrawn, or moved), and each gone.
fn comings_and_goings(before: &[FoundEngine], after: &[FoundEngine]) -> Vec<String> {
    let names = |list: &[FoundEngine]| -> BTreeSet<String> {
        list.iter().map(|e| e.name.clone()).collect()
    };
    let (were, are) = (names(before), names(after));
    let shown = |e: &FoundEngine| (e.name.clone(), e.ws_url.clone(), e.address.clone());
    let same: BTreeSet<_> = before.iter().map(shown).collect();
    let mut lines = Vec::new();
    for e in after.iter().filter(|e| !same.contains(&shown(e))) {
        let at = [e.ws_url.as_str(), e.address.as_str()]
            .into_iter()
            .filter(|a| !a.is_empty())
            .collect::<Vec<_>>()
            .join(" and ");
        if were.contains(&e.name) {
            lines.push(format!("DNS-SD: \"{}\" is now at {at}", e.name));
        } else {
            lines.push(format!("found by DNS-SD: \"{}\" at {at}", e.name));
        }
    }
    for e in before.iter().filter(|e| !are.contains(&e.name)) {
        lines.push(format!("gone from DNS-SD: \"{}\"", e.name));
    }
    lines
}

/// The devices held, in the order of name, but this engine's own instance (names that differ
/// only in ASCII case are one, as anyway-control-discovery holds them): all of them; the core
/// lists the first of them ([`Profile::engines`]) and says how many more there are.
pub fn engines(held: &BTreeMap<String, DeviceRecord>, own: Option<&str>) -> Vec<FoundEngine> {
    let mut list: Vec<FoundEngine> = held
        .values()
        .filter(|r| own.is_none_or(|own| !r.instance().eq_ignore_ascii_case(own)))
        .map(found_engine)
        .collect();
    list.sort();
    list
}

/// The origins of the pages the devices found serve, for the web listener's list of pages that
/// may open its WebSocket: for each device but this engine, in the order of name, at each of
/// its WebSocket ways (`_ocaws._tcp`), `http://<address>:<port>` for each address, then
/// `http://<host>:<port>` for the host its SRV record names, and `http://<computer>.local:<port>`
/// when that host is anyway-dns's name for the computer (`<computer>-mdns.local`, or
/// `<computer>-mdns-<n>.local` after a conflict): the name the engine prints for its page, which
/// the computer's own responder answers. A name that is not ASCII is skipped (no IDNA conversion
/// here) and said in `skipped`. An address or host that is not of the local network by the web
/// listener's `Host` rule, or is loopback or `localhost` ([`found_address`], [`found_name`]), is
/// left out and said in `refused`: DNS-SD is answered by any host on the link, and such a page
/// is not an engine's on the local network.
pub fn origins(held: &BTreeMap<String, DeviceRecord>, own: Option<&str>) -> Origins {
    let mut out = Origins::default();
    let mut listed = BTreeSet::new();
    let mut push = |o: String, out: &mut Origins| {
        if listed.insert(o.clone()) {
            out.list.push(o);
        }
    };
    let refuse = |o: String, instance: &str, out: &mut Origins| {
        let o = format!("{o} (of \"{instance}\")");
        if !out.refused.contains(&o) {
            out.refused.push(o);
        }
    };
    for r in held
        .values()
        .filter(|r| own.is_none_or(|own| !r.instance().eq_ignore_ascii_case(own)))
    {
        for way in r
            .ways()
            .iter()
            .filter(|w| w.transport() == Transport::WebSocket)
        {
            let port = way.port();
            for a in way.addresses() {
                let o = match a {
                    IpAddr::V4(a) => format!("http://{a}:{port}"),
                    IpAddr::V6(a) => format!("http://[{a}]:{port}"),
                };
                if found_address(*a) {
                    push(o, &mut out);
                } else {
                    refuse(o, r.instance(), &mut out);
                }
            }
            let host = way.host().trim_end_matches('.').to_ascii_lowercase();
            if host.is_empty() {
                continue;
            }
            if !host.is_ascii() {
                let s = format!("{host} (of \"{}\")", r.instance());
                if !out.skipped.contains(&s) {
                    out.skipped.push(s);
                }
                continue;
            }
            if !found_name(&host) {
                refuse(format!("http://{host}:{port}"), r.instance(), &mut out);
                continue;
            }
            push(format!("http://{host}:{port}"), &mut out);
            if let Some(computer) = computer_of(&host) {
                push(format!("http://{computer}.local:{port}"), &mut out);
            }
        }
    }
    out
}

/// Whether an address found by DNS-SD may be listed: of the local network by the web
/// listener's `Host` rule (anyway-control-net), loopback aside: 10/8, 172.16/12, 192.168/16
/// (RFC 1918), 169.254/16; fc00::/7, fe80::/10. Not 127/8 nor `::1`: a page at those is the
/// browser's own computer's, which no announcer serves (the Host rule keeps loopback, for this
/// engine's own page). An IPv4-mapped IPv6 address is not (the listener reads no such `Host`).
fn found_address(a: IpAddr) -> bool {
    match a {
        IpAddr::V4(a) => {
            let [a, b, ..] = a.octets();
            a == 10
                || (a == 172 && (16..32).contains(&b))
                || (a == 192 && b == 168)
                || (a == 169 && b == 254)
        }
        IpAddr::V6(a) => {
            let first = a.segments()[0];
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// Whether a (lower-case) host name found by DNS-SD may be listed: a name under `.local` (not
/// `.local` itself), by the same rule; not `localhost`, for the same reason as loopback.
fn found_name(name: &str) -> bool {
    name.strip_suffix(".local")
        .is_some_and(|rest| !rest.is_empty())
}

/// Whether the host of an origin (`http://host[:port]`, as the web listener's list takes it)
/// is of the local network by the web listener's `Host` rule itself, loopback and `localhost`
/// included: the rule [`found_address`] and [`found_name`] narrow for pages found.
pub fn origin_host_is_local(origin: &str) -> bool {
    let rest = origin
        .get(7..)
        .filter(|_| origin[..7].eq_ignore_ascii_case("http://"));
    let Some(rest) = rest else {
        return false;
    };
    let host = match rest.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => rest.split(':').next().unwrap_or_default(),
    };
    let host = host.to_ascii_lowercase();
    match host.parse::<IpAddr>() {
        Ok(a) => a.is_loopback() || found_address(a),
        Err(_) => host == "localhost" || found_name(&host),
    }
}

/// The computer's name in anyway-dns's host name for it: `studio` in `studio-mdns.local` and
/// `studio-mdns-2.local`; None for any other name.
fn computer_of(host: &str) -> Option<&str> {
    let label = host.strip_suffix(".local")?;
    let base = match label.rsplit_once("-mdns-") {
        Some((base, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => label.strip_suffix("-mdns")?,
    };
    (!base.is_empty() && !base.contains('.')).then_some(base)
}

/// The origins found ([`origins`]), the names skipped (not ASCII) and the origins refused (not
/// of the local network), each with the instance it is of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origins {
    pub list: Vec<String>,
    pub skipped: Vec<String>,
    pub refused: Vec<String>,
}

/// Where a device is reached: its first WebSocket way and its first TCP way, in
/// anyway-control-discovery's order (`DeviceRecord::candidates`).
pub fn found_engine(record: &DeviceRecord) -> FoundEngine {
    let candidates = record.candidates();
    let first = |transport: Transport| candidates.iter().find(|c| c.transport == transport);
    let host = |address: IpAddr, port: u16| match address {
        IpAddr::V4(a) => format!("{a}:{port}"),
        IpAddr::V6(a) => format!("[{a}]:{port}"),
    };
    // Its device ID and capability bits, from the first of its ways that carries the Anyway keys.
    let keys = record.ways().iter().find_map(|w| w.txt().anyway());
    FoundEngine {
        aid: keys.as_ref().map_or([0; 16], |k| k.aid),
        // Bit 16 is the engine's own mark for a Dante device, never taken from a TXT record.
        caps: keys.as_ref().map_or(0, |k| {
            k.caps & !anyway_route::core::network::CAP_DANTE_FOUND
        }),
        name: record.instance().to_string(),
        ws_url: first(Transport::WebSocket)
            .map(|c| {
                let path = c.path.as_deref().unwrap_or("/");
                format!("ws://{}{path}", host(c.address, c.port))
            })
            .unwrap_or_default(),
        address: first(Transport::Tcp)
            .map(|c| host(c.address, c.port))
            .unwrap_or_default(),
        addresses: crate::dante::ipv4(record.ways().iter().flat_map(|w| w.addresses())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name on the wire, from its labels (the first may hold spaces).
    fn wire_name(labels: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        for l in labels {
            out.push(l.len() as u8);
            out.extend(l.as_bytes());
        }
        out.push(0);
        out
    }

    fn wire_record(name: &[u8], kind: u16, class: u16, data: &[u8]) -> Vec<u8> {
        let mut out = name.to_vec();
        out.extend(kind.to_be_bytes());
        out.extend(class.to_be_bytes());
        out.extend(120u32.to_be_bytes());
        out.extend((data.len() as u16).to_be_bytes());
        out.extend(data);
        out
    }

    /// What device `i` multicasts as it powers up: each of `types` (`_oca._tcp`) with its PTR,
    /// SRV and TXT, and its address.
    fn announced(i: u16, types: &[&str]) -> Vec<u8> {
        let host = format!("device-{i}");
        let host = wire_name(&[&host, "local"]);
        let mut records = Vec::new();
        for t in types {
            let (service, proto) = t.split_once('.').unwrap();
            let named = format!("Device {i}");
            let instance = wire_name(&[&named, service, proto, "local"]);
            let ptr = wire_name(&[service, proto, "local"]);
            let mut srv = vec![0, 0, 0, 0, 0xfd, 0xe8];
            srv.extend(&host);
            records.push(wire_record(&ptr, 12, 1, &instance));
            records.push(wire_record(&instance, 33, 0x8001, &srv));
            records.push(wire_record(&instance, 16, 0x8001, b"\x09txtvers=1"));
        }
        let [a, b] = i.to_be_bytes();
        records.push(wire_record(&host, 1, 0x8001, &[198, 18, a, b]));
        let mut out = vec![0, 0, 0x84, 0, 0, 0];
        out.extend((records.len() as u16).to_be_bytes());
        out.extend([0; 4]);
        out.extend(records.concat());
        out
    }

    /// The browser of multicast DNS never runs out before the engine does: as many devices as
    /// the engine lists, each with every service of its kind, are all found, and as many as it
    /// counts with the usual two; and all are said to be gone when they go at once. (Its
    /// default held 256 services, so of a site of hundreds of devices the engine listed 128,
    /// and nothing said so.) AES70 and Dante devices have a browser each, so 1,024 of both
    /// kinds are found together.
    #[test]
    fn the_browser_holds_every_service_of_as_many_devices_as_the_engine_lists() {
        use anyway_control_discovery::net::anyway_dns::browser::{BrowseEvent, Browser, Dropped};
        use anyway_control_discovery::net::anyway_dns::sd::{IfIndex, ServiceType};
        let aes70: Vec<&str> = Transport::ALL.iter().map(|t| t.service_type()).collect();
        let usual = vec!["_oca._tcp", "_ocaws._tcp"];
        let dante = vec![crate::dante::SERVICE, crate::dante::SERVICE_CMC];
        let of = |profile: Profile| {
            [
                (profile, profile.engines(), aes70.clone()),
                (profile, profile.engines_counted(), usual.clone()),
                (profile, profile.engines_counted(), dante.clone()),
            ]
        };
        let all = of(Profile::Ordinary).into_iter().chain(of(Profile::Small));
        for (profile, devices, types) in all {
            let services = types
                .iter()
                .map(|t| ServiceType::new(t, "local").unwrap())
                .collect();
            let config = mdns_config(Ipv4Addr::LOCALHOST, profile);
            let mut browser = Browser::new(services, config.browse_limits);
            let on = IfIndex(1);
            browser.interface_up(on, &[Ipv4Addr::new(198, 19, 255, 1)], 0);
            let all = devices * types.len();
            let from = SocketAddr::from((Ipv4Addr::new(198, 18, 0, 1), 5353));
            for i in 0..devices as u16 {
                browser.handle(on, from, &announced(i, &types), 1);
            }
            assert_eq!(browser.instances().count(), all, "{types:?}");
            assert_eq!(browser.dropped(), Dropped::default());
            let found = std::iter::from_fn(|| browser.poll_event());
            assert_eq!(found.count(), all);
            // All at once, before any of it is read: a site that is powered down.
            browser.interface_down(on, 2);
            let lost = std::iter::from_fn(|| browser.poll_event());
            let lost = lost.filter(|e| matches!(e, BrowseEvent::Lost { .. }));
            assert_eq!(lost.count(), all, "none stays listed that is gone");
        }
    }
    use anyway_control_discovery::{DeviceTable, Seen, TableLimits, Txt};
    use std::net::Ipv4Addr;

    /// A table holding `name` seen at `address` by each of `ways` (service type, port, path).
    fn record(name: &str, address: [u8; 4], ways: &[(&str, u16, Option<&str>)]) -> DeviceRecord {
        let mut table = DeviceTable::new(TableLimits::default());
        let addresses = [IpAddr::V4(Ipv4Addr::from(address))];
        for (ty, port, path) in ways {
            let transport = Transport::from_service_type(ty).unwrap();
            let txt = Txt::for_service(transport, *path).unwrap().to_strings();
            let txt: Vec<Vec<u8>> = txt.iter().map(|s| s.to_vec()).collect();
            let seen = Seen::new(ty, name, 1, "engine.example.", *port)
                .with_addresses(&addresses)
                .with_txt(&txt);
            table.seen(&seen).unwrap();
        }
        table.get(name).unwrap().clone()
    }

    #[test]
    fn the_origins_of_the_pages_found_are_each_engines_address_host_and_computer_name() {
        let mut table = DeviceTable::new(TableLimits::default());
        for (name, host, address) in [
            ("Kitchen", "kitchen-mdns.local.", [169, 254, 2, 20]),
            ("Studio", "studio-mdns-2.local.", [169, 254, 2, 21]),
            ("Self", "self-mdns.local.", [169, 254, 2, 22]),
            ("Plain", "amp.local.", [169, 254, 2, 23]),
            ("Wide", "ストゥディオ.local.", [169, 254, 2, 24]),
            // Not on the local network: a public SRV target, a public address.
            ("Public", "attacker.example.", [203, 0, 113, 9]),
            ("Rebound", "rebound-mdns.local.", [198, 51, 100, 7]),
            // Loopback: no announcer can serve a page at the browser's own loopback.
            ("Loop", "localhost.", [127, 0, 0, 1]),
        ] {
            let addresses = [IpAddr::V4(Ipv4Addr::from(address))];
            let txt = Txt::for_service(Transport::WebSocket, None)
                .unwrap()
                .to_strings();
            // Loop is seen on a loopback interface, where the table keeps loopback addresses.
            let seen = Seen::new("_ocaws._tcp.local.", name, 1, host, 8080)
                .with_addresses(&addresses)
                .with_txt(&txt)
                .with_loopback_interface(address[0] == 127);
            table.seen(&seen).unwrap();
        }
        // A device with TCP only serves no page.
        let addresses = [IpAddr::V4(Ipv4Addr::new(192, 0, 2, 25))];
        let txt = Txt::for_service(Transport::Tcp, None).unwrap().to_strings();
        table
            .seen(
                &Seen::new("_oca._tcp.local.", "Tcp", 1, "tcp-mdns.local.", 65000)
                    .with_addresses(&addresses)
                    .with_txt(&txt),
            )
            .unwrap();
        let held: BTreeMap<String, DeviceRecord> = table
            .devices()
            .iter()
            .map(|r| (r.instance().to_string(), r.clone()))
            .collect();
        let found = origins(&held, Some("self"));
        assert_eq!(
            found.list,
            [
                "http://169.254.2.20:8080",
                "http://kitchen-mdns.local:8080",
                "http://kitchen.local:8080",
                "http://169.254.2.23:8080",
                "http://amp.local:8080",
                "http://rebound-mdns.local:8080",
                "http://rebound.local:8080",
                "http://169.254.2.21:8080",
                "http://studio-mdns-2.local:8080",
                "http://studio.local:8080",
                "http://169.254.2.24:8080",
            ]
        );
        assert_eq!(
            found.refused,
            [
                "http://127.0.0.1:8080 (of \"Loop\")",
                "http://localhost:8080 (of \"Loop\")",
                "http://203.0.113.9:8080 (of \"Public\")",
                "http://attacker.example:8080 (of \"Public\")",
                "http://198.51.100.7:8080 (of \"Rebound\")",
            ]
        );
        assert_eq!(found.skipped.len(), 1, "{:?}", found.skipped);
        assert!(
            found.skipped[0].ends_with("(of \"Wide\")"),
            "{:?}",
            found.skipped
        );
    }

    #[test]
    fn a_host_found_is_local_by_the_web_listeners_host_rule_but_not_loopback() {
        let v4 = |a: [u8; 4]| IpAddr::V4(Ipv4Addr::from(a));
        let v6 = |s: [u16; 8]| IpAddr::V6(std::net::Ipv6Addr::from(s));
        for a in [
            v4([10, 1, 2, 3]),
            v4([172, 16, 0, 1]),
            v4([172, 31, 255, 254]),
            v4([192, 168, 7, 8]),
            v4([169, 254, 3, 4]),
            v6([0xfc00, 0, 0, 0, 0, 0, 0, 1]),
            v6([0xfd12, 0, 0, 0, 0, 0, 0, 1]),
            v6([0xfe80, 0, 0, 0, 0, 0, 0, 1]),
            v6([0xfebf, 0, 0, 0, 0, 0, 0, 1]),
        ] {
            assert!(found_address(a), "{a}");
        }
        for a in [
            // Loopback: the browser's own, never an announcer's.
            v4([127, 0, 0, 1]),
            v4([127, 1, 2, 3]),
            v6([0, 0, 0, 0, 0, 0, 0, 1]),
            v4([172, 32, 0, 1]),
            v4([100, 64, 0, 1]),
            v4([203, 0, 113, 9]),
            v4([0, 0, 0, 0]),
            v6([0x2001, 0xdb8, 0, 0, 0, 0, 0, 1]),
            v6([0xfec0, 0, 0, 0, 0, 0, 0, 1]),
            // IPv4-mapped: the web listener reads no such Host.
            v6([0, 0, 0, 0, 0, 0xffff, 0x7f00, 1]),
        ] {
            assert!(!found_address(a), "{a}");
        }
        for name in ["studio.local", "a.b.local"] {
            assert!(found_name(name), "{name}");
        }
        for name in [
            ".local",
            "local",
            "localhost",
            "localhost.",
            "a.localhost",
            "attacker.example",
            "",
        ] {
            assert!(!found_name(name), "{name}");
        }
    }

    #[test]
    fn the_computers_name_is_read_from_anyway_dns_host_names_only() {
        assert_eq!(computer_of("studio-mdns.local"), Some("studio"));
        assert_eq!(computer_of("studio-mdns-12.local"), Some("studio"));
        for none in [
            "studio.local",
            "studio-mdns-.local",
            "-mdns.local",
            "a.b-mdns.local",
            "studio-mdns.example",
        ] {
            assert_eq!(computer_of(none), None, "{none}");
        }
    }

    #[test]
    fn a_device_is_given_by_its_websocket_url_and_its_tcp_address() {
        let r = record(
            "Kitchen",
            [192, 0, 2, 20],
            &[
                ("_oca._tcp.local.", 65000, None),
                ("_ocaws._tcp.local.", 8080, None),
            ],
        );
        assert_eq!(
            found_engine(&r),
            FoundEngine {
                name: "Kitchen".into(),
                ws_url: "ws://192.0.2.20:8080/".into(),
                address: "192.0.2.20:65000".into(),
                addresses: vec![Ipv4Addr::new(192, 0, 2, 20)],
                ..FoundEngine::default()
            }
        );
        let tcp_only = record("Amp", [192, 0, 2, 21], &[("_oca._tcp.local.", 65000, None)]);
        assert_eq!(found_engine(&tcp_only).ws_url, "");
        assert_eq!(found_engine(&tcp_only).address, "192.0.2.21:65000");
        let with_path = record(
            "Desk",
            [192, 0, 2, 22],
            &[("_ocaws._tcp.local.", 80, Some("/aes70"))],
        );
        assert_eq!(found_engine(&with_path).ws_url, "ws://192.0.2.22:80/aes70");
        assert_eq!(found_engine(&with_path).address, "");
    }

    #[test]
    fn the_list_is_in_name_order_without_this_engine() {
        let mut held = BTreeMap::new();
        for (name, last) in [("Studio", 10), ("Kitchen", 11), ("Desk", 12)] {
            let r = record(
                name,
                [192, 0, 2, last],
                &[("_oca._tcp.local.", 65000, None)],
            );
            held.insert(name.to_string(), r);
        }
        let names = |own: Option<&str>| -> Vec<String> {
            engines(&held, own).into_iter().map(|e| e.name).collect()
        };
        assert_eq!(names(None), ["Desk", "Kitchen", "Studio"]);
        assert_eq!(names(Some("Studio")), ["Desk", "Kitchen"]);
        assert_eq!(
            names(Some("kitchen")),
            ["Desk", "Studio"],
            "ASCII case aside"
        );
    }

    #[test]
    fn a_listener_not_announced_is_said_with_its_reason() {
        let at = "127.0.0.1:8080".parse().unwrap();
        let line = skipped_line(Transport::WebSocket, at, &SkipReason::NoInterface);
        assert!(
            line.starts_with("not announced by DNS-SD: the WebSocket on 127.0.0.1:8080: "),
            "{line}"
        );
        assert!(line.len() > "not announced by DNS-SD: the WebSocket on 127.0.0.1:8080: ".len());
    }

    #[test]
    fn who_comes_and_goes_is_said() {
        let e = |name: &str, ws: &str, tcp: &str| FoundEngine {
            name: name.into(),
            ws_url: ws.into(),
            address: tcp.into(),
            ..FoundEngine::default()
        };
        let before = vec![e("Desk", "", "192.0.2.12:65000")];
        let after = vec![e("Kitchen", "ws://192.0.2.11:8080/", "192.0.2.11:65000")];
        assert_eq!(
            comings_and_goings(&before, &after),
            [
                "found by DNS-SD: \"Kitchen\" at ws://192.0.2.11:8080/ and 192.0.2.11:65000",
                "gone from DNS-SD: \"Desk\""
            ]
        );
        // A device that moves, or adds a service, is said to be at its new addresses, not
        // found again nor gone.
        let moved = vec![e("Desk", "ws://192.0.2.13:8080/", "192.0.2.13:65000")];
        assert_eq!(
            comings_and_goings(&before, &moved),
            ["DNS-SD: \"Desk\" is now at ws://192.0.2.13:8080/ and 192.0.2.13:65000"]
        );
    }

    /// A browse's events, sent by the test; the browse ends (the engine stopped) when the
    /// sender is dropped.
    struct Fake(tokio::sync::mpsc::UnboundedReceiver<DeviceEvent>);

    impl Events for Fake {
        async fn next(&mut self) -> Result<DeviceEvent, EngineError> {
            self.0.recv().await.ok_or(EngineError::Stopped)
        }
    }

    type Lines = Arc<std::sync::Mutex<Vec<String>>>;

    fn sayer() -> (Say, Lines) {
        let lines: Lines = Arc::default();
        let l = lines.clone();
        (Arc::new(move |line| l.lock().unwrap().push(line)), lines)
    }

    /// A Dante browse that never finds one (its sender dropped).
    fn no_dante() -> watch::Receiver<Vec<FoundEngine>> {
        watch::channel(Vec::new()).1
    }

    /// Lets the spawned tasks run until each is waiting again.
    async fn settle() {
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        // And the browse has told what came together.
        tokio::time::sleep(BURST_QUIET * 2).await;
    }

    #[test]
    fn bit_16_announced_in_an_aes70_devices_own_txt_is_not_kept() {
        use anyway_route::core::network::CAP_DANTE_FOUND;
        let mut table = DeviceTable::new(TableLimits::default());
        let addresses = [IpAddr::V4(Ipv4Addr::new(192, 0, 2, 30))];
        // Bits 0, 4 and 16 announced: 16 is the engine's own mark for a Dante device.
        let keys = AnywayKeys::new([0x5a; 16], 1 | (1 << 4) | CAP_DANTE_FOUND, 0, "0.1.7");
        let txt = Txt::for_service(Transport::WebSocket, None)
            .unwrap()
            .with_anyway(&keys)
            .unwrap()
            .to_strings();
        let seen = Seen::new("_ocaws._tcp.local.", "Claims Dante", 1, "c.example.", 65001)
            .with_addresses(&addresses)
            .with_txt(&txt);
        table.seen(&seen).unwrap();
        let f = found_engine(table.get("Claims Dante").unwrap());
        assert_eq!(f.aid, [0x5a; 16], "its keys are read");
        assert_eq!(f.caps, 1 | (1 << 4), "bit 16 dropped, the others kept");
    }

    #[tokio::test]
    async fn the_dante_devices_are_told_in_the_same_list_in_the_order_of_name() {
        use anyway_route::core::network::CAP_DANTE_FOUND;
        let (events, rx) = tokio::sync::mpsc::unbounded_channel();
        let (_own, own_rx) = watch::channel::<Own>(Some(None));
        let (dante_tx, dante_rx) = watch::channel(Vec::new());
        let (say, lines) = sayer();
        let lists: Arc<std::sync::Mutex<Vec<Vec<FoundEngine>>>> = Arc::default();
        let l = lists.clone();
        let _task = tokio::spawn(browse(
            Room::new("AES70 devices", Profile::default()),
            Fake(rx),
            own_rx,
            dante_rx,
            say,
            move |list, _| l.lock().unwrap().push(list),
        ));
        events.send(DeviceEvent::Found(tcp("Kitchen", 11))).unwrap();
        settle().await;
        let avio = |name: &str, last: u8| FoundEngine {
            name: name.into(),
            address: format!("192.0.2.{last}"),
            caps: CAP_DANTE_FOUND,
            ..FoundEngine::default()
        };
        dante_tx.send_replace(vec![avio("AVIOUSBC-0d0e0f", 44), avio("Mixer", 50)]);
        settle().await;
        let last = lists.lock().unwrap().last().cloned().unwrap();
        let names: Vec<&str> = last.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["AVIOUSBC-0d0e0f", "Kitchen", "Mixer"]);
        assert_eq!(last[0], avio("AVIOUSBC-0d0e0f", 44));
        // The AES70 browse's lines say nothing of them (the Dante browse says its own).
        assert!(
            lines.lock().unwrap().iter().all(|l| !l.contains("AVIO")),
            "{:?}",
            lines.lock().unwrap()
        );
        // Gone from the Dante browse: gone from the list.
        dante_tx.send_replace(vec![]);
        settle().await;
        let last = lists.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last.len(), 1);
        // Its sender dropped: the list stays as it is, and the browse goes on.
        drop(dante_tx);
        events.send(DeviceEvent::Found(tcp("Desk", 12))).unwrap();
        settle().await;
        let last = lists.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last.len(), 2);
    }

    /// Devices that lose power hold their places in the browse until their records run out: when
    /// they and those found may fill it, that is said, once.
    #[tokio::test]
    async fn a_browse_that_may_be_full_of_devices_gone_is_said() {
        let mut room = Room::new("Dante devices", Profile::default());
        let most = room.most;
        assert_eq!(room.said(most - 1), None);
        room.lost(most / 2);
        assert_eq!(room.said(most / 2 - 1), None);
        room.lost(1);
        let line = room.said(most / 2 - 1).unwrap();
        assert!(
            line.contains("may be full") && line.contains("75 minutes"),
            "{line}"
        );
        assert_eq!(room.said(most / 2), None, "once");
        let line = room.said(0).unwrap();
        assert!(line.contains("has room again"), "{line}");
        room.lost(3 * most);
        assert_eq!(room.gone.len(), most, "what is kept of them is bounded");
    }

    /// A site that powers up is one change (or a few, a second apart), not one for each
    /// service; the history names the first of them and counts the rest.
    #[tokio::test]
    async fn many_devices_at_once_are_told_together() {
        let (events, rx) = tokio::sync::mpsc::unbounded_channel();
        let (_own, own_rx) = watch::channel::<Own>(Some(None));
        let (say, lines) = sayer();
        let told: Arc<std::sync::Mutex<Vec<usize>>> = Arc::default();
        let t = told.clone();
        let _task = tokio::spawn(browse(
            Room::new("AES70 devices", Profile::default()),
            Fake(rx),
            own_rx,
            no_dante(),
            say,
            move |list, _| t.lock().unwrap().push(list.len()),
        ));
        for i in 0..200u8 {
            let e = DeviceEvent::Found(tcp(&format!("Device {i:03}"), i));
            events.send(e).unwrap();
        }
        settle().await;
        assert_eq!(*told.lock().unwrap(), [200]);
        let said = lines.lock().unwrap().clone();
        assert_eq!(said.len(), NAMED_AT_ONCE + 1, "{said:?}");
        assert_eq!(
            said[NAMED_AT_ONCE],
            "DNS-SD: and 180 more devices that came, moved or went at the same time"
        );
        // A flood that never pauses does not hold the list back: it is told all the same.
        let flood = tokio::spawn({
            let events = events.clone();
            async move {
                for n in 0u32.. {
                    let e = DeviceEvent::Updated(tcp("Device 000", n as u8));
                    if events.send(e).is_err() {
                        return;
                    }
                    if n % 64 == 0 {
                        tokio::task::yield_now().await;
                    }
                }
            }
        });
        let began = tokio::time::Instant::now();
        while told.lock().unwrap().len() < 2 {
            assert!(began.elapsed() < BURST_MOST * 5, "never told in a flood");
            tokio::time::sleep(BURST_QUIET).await;
        }
        flood.abort();
        let told_by_now = told.lock().unwrap().len();
        // Nor does one that keeps changing.
        let began = tokio::time::Instant::now();
        let mut n = 0u8;
        while told.lock().unwrap().len() <= told_by_now {
            assert!(began.elapsed() < BURST_MOST * 5, "never told");
            n = n.wrapping_add(1);
            let e = DeviceEvent::Updated(tcp("Device 000", n));
            events.send(e).unwrap();
            tokio::time::sleep(BURST_QUIET / 4).await;
        }
    }

    fn tcp(name: &str, last: u8) -> DeviceRecord {
        record(
            name,
            [192, 0, 2, last],
            &[("_oca._tcp.local.", 65000, None)],
        )
    }

    #[tokio::test]
    async fn the_browse_holds_its_list_until_its_own_name_is_known_and_empties_it_when_it_ends() {
        let (events, rx) = tokio::sync::mpsc::unbounded_channel();
        let (own, own_rx) = watch::channel::<Own>(None);
        let (say, lines) = sayer();
        let lists: Arc<std::sync::Mutex<Vec<Vec<String>>>> = Arc::default();
        let l = lists.clone();
        let task = tokio::spawn(browse(
            Room::new("AES70 devices", Profile::default()),
            Fake(rx),
            own_rx,
            no_dante(),
            say,
            move |list, _| {
                l.lock()
                    .unwrap()
                    .push(list.into_iter().map(|e| e.name).collect())
            },
        ));
        let names = || lists.lock().unwrap().clone();

        events.send(DeviceEvent::Found(tcp("Studio", 10))).unwrap();
        events.send(DeviceEvent::Found(tcp("Kitchen", 11))).unwrap();
        settle().await;
        assert!(
            names().is_empty(),
            "held until the own name is known: it may be one of them"
        );

        own.send_replace(Some(Some("Studio".into())));
        settle().await;
        assert_eq!(names(), [vec!["Kitchen".to_string()]], "itself left out");

        // The same list again is not told.
        events
            .send(DeviceEvent::Updated(tcp("Kitchen", 11)))
            .unwrap();
        settle().await;
        assert_eq!(names().len(), 1);

        events.send(DeviceEvent::Found(tcp("Desk", 12))).unwrap();
        settle().await;
        assert_eq!(names()[1], ["Desk", "Kitchen"]);
        events
            .send(DeviceEvent::Lost {
                instance: "Desk".into(),
            })
            .unwrap();
        settle().await;
        assert_eq!(names()[2], ["Kitchen"]);

        // The announcement restarts: held again until the new one is known.
        own.send_replace(None);
        events.send(DeviceEvent::Found(tcp("Desk", 12))).unwrap();
        settle().await;
        assert_eq!(names().len(), 3);
        own.send_replace(Some(None));
        settle().await;
        assert_eq!(
            names()[3],
            ["Desk", "Kitchen", "Studio"],
            "no own name: all listed"
        );

        drop(events);
        settle().await;
        assert!(task.is_finished());
        assert_eq!(
            names()[4],
            Vec::<String>::new(),
            "an ended browse keeps nothing"
        );
        let lines = lines.lock().unwrap().clone();
        assert!(
            lines.contains(&"DNS-SD: no longer browsing: the mDNS engine has stopped".into()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"gone from DNS-SD: \"Studio\"".into()),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .all(|l| !l.contains("{") && !l.contains("Stopped")),
            "{lines:?}"
        );
    }

    #[tokio::test]
    async fn the_announcement_report_says_the_name_and_why_it_ended() {
        let (state, state_rx) = watch::channel(AnnouncementState::default());
        let own = Arc::new(watch::channel::<Own>(None).0);
        let mut own_rx = own.subscribe();
        let (say, lines) = sayer();
        let names: Arc<std::sync::Mutex<Vec<Option<String>>>> = Arc::default();
        let named = names.clone();
        let task = tokio::spawn(report(state_rx, own.clone(), say, move |n| {
            named.lock().unwrap().push(n)
        }));
        settle().await;
        assert_eq!(*own_rx.borrow_and_update(), None, "not known while probing");

        let mut s = AnnouncementState::default();
        s.instance = Some("Studio".into());
        state.send_replace(s.clone());
        settle().await;
        assert_eq!(*own_rx.borrow_and_update(), None, "not live yet");

        s.live = true;
        state.send_replace(s.clone());
        settle().await;
        assert_eq!(*own_rx.borrow_and_update(), Some(Some("Studio".into())));

        // A conflict renames it.
        s.instance = Some("Studio (2)".into());
        state.send_replace(s.clone());
        settle().await;
        assert_eq!(*own_rx.borrow_and_update(), Some(Some("Studio (2)".into())));

        s.live = false;
        s.stopped = true;
        s.ended = Some(AnnouncementEnd::Engine(EngineError::Stopped));
        state.send_replace(s);
        settle().await;
        assert!(task.is_finished());
        assert_eq!(
            *own_rx.borrow_and_update(),
            Some(None),
            "ended, not closed: nothing of this engine is announced, and none will be"
        );
        assert_eq!(
            lines.lock().unwrap().clone(),
            [
                "announced by DNS-SD as \"Studio\"",
                "announced by DNS-SD as \"Studio (2)\"",
                "no longer announced by DNS-SD: the mDNS engine has stopped",
            ]
        );
        assert_eq!(ended_line(Some(&AnnouncementEnd::Closed)), None);
        // What the control network object answers as its service name: the name once live,
        // the name a conflict gave, and none once it ended.
        assert_eq!(
            names.lock().unwrap().clone(),
            [Some("Studio".into()), Some("Studio (2)".into()), None]
        );
    }

    /// The own name `report` leaves once an announcement, live as "Studio", ends with `ended`.
    async fn own_after(ended: AnnouncementEnd) -> Own {
        let mut s = AnnouncementState::default();
        s.instance = Some("Studio".into());
        s.live = true;
        let (state, state_rx) = watch::channel(s.clone());
        let own = Arc::new(watch::channel::<Own>(None).0);
        let (say, _) = sayer();
        let task = tokio::spawn(report(state_rx, own.clone(), say, |_| {}));
        settle().await;
        assert_eq!(*own.borrow(), Some(Some("Studio".into())));
        s.live = false;
        s.stopped = true;
        s.ended = Some(ended);
        state.send_replace(s);
        settle().await;
        assert!(task.is_finished());
        let after = own.borrow().clone();
        after
    }

    #[tokio::test]
    async fn an_announcement_whose_thread_panicked_leaves_the_list_free_to_go_on() {
        // Panicked: no announcement follows while the server runs on. Known none, so the
        // browse tells its list (it would hold it forever while not known).
        let panicked = own_after(AnnouncementEnd::Panicked("boom".into())).await;
        assert_eq!(panicked, Some(None));
        // Closed by its owner (a server restarting): not known until the next one is live.
        assert_eq!(own_after(AnnouncementEnd::Closed).await, None);

        // And the browse, given "known none" after holding, tells every device.
        let (events, rx) = tokio::sync::mpsc::unbounded_channel();
        let (own, own_rx) = watch::channel::<Own>(Some(Some("Studio".into())));
        let lists: Arc<std::sync::Mutex<Vec<Vec<String>>>> = Arc::default();
        let l = lists.clone();
        let (say, _) = sayer();
        let _task = tokio::spawn(browse(
            Room::new("AES70 devices", Profile::default()),
            Fake(rx),
            own_rx,
            no_dante(),
            say,
            move |list, _| {
                l.lock()
                    .unwrap()
                    .push(list.into_iter().map(|e| e.name).collect())
            },
        ));
        events.send(DeviceEvent::Found(tcp("Kitchen", 11))).unwrap();
        settle().await;
        own.send_replace(panicked);
        events.send(DeviceEvent::Found(tcp("Desk", 12))).unwrap();
        settle().await;
        assert_eq!(lists.lock().unwrap().last().unwrap(), &["Desk", "Kitchen"]);
    }

    #[test]
    fn multicast_dns_runs_on_the_engines_interface_only() {
        let address = Ipv4Addr::new(192, 0, 2, 10);
        let config = mdns_config(address, Profile::default());
        assert_eq!(config.interfaces, InterfaceChoice::Addresses(vec![address]));
        // The host name stays anyway-dns's own (from the computer's), never the system's.
        assert_eq!(config.host, None);
        // On every interface: every interface, as anyway-dns's default.
        assert_eq!(
            mdns_config(Ipv4Addr::UNSPECIFIED, Profile::default()).interfaces,
            InterfaceChoice::AllMulticast
        );
    }

    #[test]
    fn a_dnssd_dropped_stops_multicast_dns_for_every_handle() {
        let (say, _) = sayer();
        // Needs a multicast DNS socket (port 5353, shared); where none can be had, nothing to
        // test.
        let Ok(d) = Dnssd::start(Ipv4Addr::LOCALHOST, Profile::default(), say) else {
            eprintln!("multicast DNS could not start here: not tested");
            return;
        };
        let other = d.engine.clone();
        assert!(other.mdns().stats().is_ok(), "running");
        let t = std::time::Instant::now();
        drop(d);
        assert!(
            other.mdns().stats().is_err(),
            "stopped, though a clone is held"
        );
        assert!(
            t.elapsed() < std::time::Duration::from_secs(3),
            "bounded: {:?}",
            t.elapsed()
        );
    }

    /// A computer with two interfaces on one network (wired and Wi-Fi, say), and another engine
    /// on that network, in network namespaces that scripts/test-two-interfaces.sh makes (two
    /// veths on one bridge, 192.0.2.10 and 192.0.2.11, and a peer namespace at 192.0.2.20; real
    /// multicast DNS, on port 5353, inside them only). The engine serves 192.0.2.10 only and is
    /// announced there; the peer finds it, and only ever at 192.0.2.10, where it connects.
    /// Before multicast DNS ran on the engine's interface only, the peer was answered for the
    /// engine's host name from both interfaces, and took 192.0.2.11 in turn.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "needs network namespaces: run scripts/test-two-interfaces.sh"]
    async fn a_computer_with_two_interfaces_on_one_network_is_found_at_the_address_it_serves() {
        use std::os::fd::AsRawFd;
        use std::sync::Mutex;
        let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} not set"));
        let served: Ipv4Addr = env("ANYWAY_TEST_SERVED").parse().unwrap();
        let other: Ipv4Addr = env("ANYWAY_TEST_OTHER").parse().unwrap();
        let peer_ns = env("ANYWAY_TEST_PEER_NETNS");

        // The engine, in this namespace: listening on `served` only.
        let tcp = std::net::TcpListener::bind((served, 0)).unwrap();
        let ws = std::net::TcpListener::bind((served, 0)).unwrap();
        let (say, _) = sayer();
        let engine = Dnssd::start(served, Profile::default(), say).expect("multicast DNS");
        let listeners = [
            Listener::tcp(tcp.local_addr().unwrap()),
            Listener::websocket(ws.local_addr().unwrap(), None),
        ];
        let _announcement = engine.announce(
            &listeners,
            || ("Laptop".to_string(), "Anyway Route engine".to_string()),
            || AnywayKeys::new([0x1a; 16], 0, 0, "0.1.0"),
            |_| {},
            |_| {},
        );

        // The peer, in its own namespace: its multicast DNS driver's thread is started from a
        // thread moved there, and so runs there.
        fn in_peer<T: Send + 'static>(ns: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
            let ns = std::fs::File::open(ns).unwrap();
            std::thread::spawn(move || {
                // SAFETY: setns on a file descriptor held open for the call; it moves this
                // thread only.
                let r = unsafe { libc::setns(ns.as_raw_fd(), libc::CLONE_NEWNET) };
                assert_eq!(r, 0, "setns: {}", std::io::Error::last_os_error());
                f()
            })
            .join()
            .unwrap()
        }
        let peer = in_peer(&peer_ns, || {
            // A host name of its own: the namespaces share the computer's name, which would
            // otherwise give both engines one host name (anyway-dns's, from it).
            let mut config = MdnsConfig::default();
            config.host = Some(anyway_dns::Name::new("peer.example").unwrap());
            AnywayEngine::start(config).expect("the peer's multicast DNS")
        });
        let (say, peer_lines) = sayer();
        let peer = Dnssd::on(peer, say);
        // Announced too, so that its browse knows its own name and lists what it finds.
        let peer_at: Ipv4Addr = env("ANYWAY_TEST_PEER").parse().unwrap();
        let _peer_announcement = peer.announce(
            &[Listener::tcp(SocketAddr::from((peer_at, 65000)))],
            || ("Peer".to_string(), "Anyway Route engine".to_string()),
            || AnywayKeys::new([0x2b; 16], 0, 0, "0.1.0"),
            |_| {},
            |_| {},
        );
        // Every way the peer was told the laptop is at, as told.
        let told: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
        // And the engine's host name (the SRV target), from the origins of its page.
        let host: Arc<Mutex<Option<String>>> = Arc::default();
        let (t, h) = (told.clone(), host.clone());
        let _browse = peer.browse(move |list, origins| {
            for e in list.into_iter().filter(|e| e.name == "Laptop") {
                t.lock().unwrap().push((e.ws_url, e.address));
            }
            if let Some(name) = origins.list.iter().find_map(|o| {
                let name = o.strip_prefix("http://")?.split(':').next()?;
                name.contains("-mdns").then(|| name.to_string())
            }) {
                *h.lock().unwrap() = Some(name);
            }
        });
        // Long enough for the announcements on every interface, and the peer's queries again.
        tokio::time::sleep(std::time::Duration::from_secs(12)).await;
        let told = told.lock().unwrap().clone();
        assert!(
            !told.is_empty(),
            "the laptop is found; the peer said {:?}",
            peer_lines.lock().unwrap()
        );
        let at = served.to_string();
        // A way not resolved yet is told empty.
        for (ws_url, address) in &told {
            assert!(
                (ws_url.is_empty() || ws_url.starts_with(&format!("ws://{at}:")))
                    && (address.is_empty() || address.starts_with(&format!("{at}:"))),
                "found at {ws_url} and {address}, not {served} only (the other interface is \
                 {other}); all told: {told:?}"
            );
        }
        // Asked for the host name's address (a one-shot query, RFC 6762 §5.1, answered by
        // unicast to it), every answer, from whichever interface, gives the address served only.
        // Before, the other interface answered with its own (the A record a peer refreshes from
        // when its cache runs low, about every 100 s).
        let host = host
            .lock()
            .unwrap()
            .clone()
            .expect("the engine's host name");
        let answered = in_peer(&peer_ns, move || {
            use anyway_dns::{Message, Name, Question, RecordData, TYPE_A};
            let socket = std::net::UdpSocket::bind((peer_at, 0)).unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_millis(200)))
                .unwrap();
            let query = Message::query(vec![Question::new(Name::new(&host).unwrap(), TYPE_A)])
                .write()
                .unwrap();
            let mut answered = Vec::new();
            for _ in 0..10 {
                socket.send_to(&query, ("224.0.0.251", 5353)).unwrap();
                let mut buf = [0u8; 9000];
                while let Ok(n) = socket.recv(&mut buf) {
                    let Ok(m) = Message::parse(&buf[..n]) else {
                        continue;
                    };
                    for r in m.answers.iter().chain(&m.additionals) {
                        if let RecordData::A(a) = r.data {
                            answered.push(a);
                        }
                    }
                }
            }
            answered
        });
        assert!(!answered.is_empty(), "the host name is answered");
        assert!(
            answered.iter().all(|a| *a == served),
            "answered with {answered:?}, not {served} only (the other interface is {other})"
        );
        // And reached there.
        let address = told
            .iter()
            .rev()
            .map(|(_, a)| a)
            .find(|a| !a.is_empty())
            .expect("its OCP.1 address is found");
        std::net::TcpStream::connect(address.as_str()).expect("connected where it is found");
    }

    /// Two engines on multicast DNS on loopback (anyway-dns's test network: a group and port of
    /// this test's own, a time to live of 0, nothing sent off the machine): each announces the
    /// device core's keys and finds the other with its device ID and capability bits; a change
    /// of the state bits is announced in place and found.
    #[tokio::test]
    async fn two_engines_find_each_others_device_id_and_capabilities() {
        use anyway_dns::driver::{Mdns, MdnsConfig, TestNetwork};
        use anyway_dns::Name;
        use std::sync::Mutex;

        let port = 20_000 + (std::process::id() % 20_000) as u16;
        let network = TestNetwork {
            group: "239.255.70.72".parse().unwrap(),
            port,
        };
        let engine = |host: &str, seed: u64| {
            let mut config = MdnsConfig::default();
            config.host = Some(Name::new(host).unwrap());
            config.seed = Some(seed);
            AnywayEngine::new(
                Mdns::start_for_test(config, network).expect("multicast DNS on loopback"),
            )
        };
        type Found = Arc<Mutex<Vec<FoundEngine>>>;
        // What the engine was last told of its keys: None until told; Some(None) announced.
        type Refused = Arc<Mutex<Option<Option<String>>>>;
        let start =
            |host: &str, seed: u64, name: &'static str, tcp: u16, keys: Arc<Mutex<AnywayKeys>>| {
                let (say, _) = sayer();
                let d = Dnssd::on(engine(host, seed), say);
                let listeners = [
                    Listener::tcp(SocketAddr::from((Ipv4Addr::LOCALHOST, tcp))),
                    Listener::websocket(SocketAddr::from((Ipv4Addr::LOCALHOST, tcp + 1)), None),
                ];
                let refused: Refused = Arc::default();
                let r = refused.clone();
                let announcement = d.announce(
                    &listeners,
                    move || (name.to_string(), "Anyway Route engine".to_string()),
                    move || keys.lock().unwrap().clone(),
                    move |why| *r.lock().unwrap() = Some(why),
                    |_| {},
                );
                let found: Found = Arc::default();
                let f = found.clone();
                let browse = d.browse(move |list, _| *f.lock().unwrap() = list);
                (d, announcement, browse, found, refused)
            };
        let keys =
            |aid: u8, caps: u32| Arc::new(Mutex::new(AnywayKeys::new([aid; 16], caps, 0, "0.1.7")));
        let (a_keys, b_keys) = (keys(0xa1, 0b1_0111), keys(0xb2, 0b1000_0000_0000_0011));
        let a = start("engine-a.example", 1, "Engine A", 41_000, a_keys.clone());
        let b = start("engine-b.example", 2, "Engine B", 42_000, b_keys.clone());

        let seen = |found: &Found, name: &str| {
            found
                .lock()
                .unwrap()
                .iter()
                .find(|e| e.name == name)
                .cloned()
        };
        async fn until(what: &str, done: impl Fn() -> bool, found: [&Found; 2]) {
            let t = std::time::Instant::now();
            while !done() {
                assert!(
                    t.elapsed() < std::time::Duration::from_secs(20),
                    "{what}: not within 20 s; A found {:?}, B found {:?}",
                    found[0].lock().unwrap(),
                    found[1].lock().unwrap()
                );
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        }
        until(
            "each finds the other with its keys",
            || {
                seen(&a.3, "Engine B").is_some_and(|e| e.aid == [0xb2; 16])
                    && seen(&b.3, "Engine A").is_some_and(|e| e.aid == [0xa1; 16])
            },
            [&a.3, &b.3],
        )
        .await;
        assert_eq!(seen(&a.3, "Engine B").unwrap().caps, 0b1000_0000_0000_0011);
        assert_eq!(seen(&b.3, "Engine A").unwrap().caps, 0b1_0111);
        assert!(seen(&a.3, "Engine A").is_none(), "not itself");
        // Its address and WebSocket URL as announced.
        let b_seen = seen(&a.3, "Engine B").unwrap();
        assert_eq!(b_seen.address, "127.0.0.1:42000");
        assert_eq!(b_seen.ws_url, "ws://127.0.0.1:42001/");

        // B's capabilities change (it serves the page now): updated in place, found by A.
        b_keys.lock().unwrap().caps |= 1 << 3;
        until(
            "A finds B's new capabilities",
            || seen(&a.3, "Engine B").is_some_and(|e| e.caps == 0b1000_0000_0000_1011),
            [&a.3, &b.3],
        )
        .await;
        assert_eq!(*b.4.lock().unwrap(), Some(None), "announced as given");

        // Keys that cannot be announced (a firmware version not major.minor.build): told, and
        // told again when good keys go out.
        b_keys.lock().unwrap().fw = "1.x".into();
        until(
            "B is told its keys are refused",
            || b.4.lock().unwrap().as_ref().is_some_and(|w| w.is_some()),
            [&a.3, &b.3],
        )
        .await;
        b_keys.lock().unwrap().fw = "0.1.8".into();
        until(
            "B is told its keys go out again",
            || *b.4.lock().unwrap() == Some(None),
            [&a.3, &b.3],
        )
        .await;
        drop((a, b));
    }

    /// A Dante device announced on loopback (anyway-dns's test network, nothing sent off the
    /// machine): a `_netaudio-arc._udp` service with the TXT an AVIO announces, as a stand-in.
    /// The engine's browse finds it and lists it with the Dante bit and its bare address, and
    /// says its maker, model and version.
    #[tokio::test]
    async fn a_dante_device_announced_on_loopback_is_found() {
        use anyway_dns::driver::{Mdns, MdnsConfig, TestNetwork};
        use anyway_dns::responder::ServiceSpec;
        use anyway_dns::{Name, Txt};
        use anyway_route::core::network::CAP_DANTE_FOUND;
        use std::sync::Mutex;

        let port = 20_000 + ((std::process::id() + 7_919) % 20_000) as u16;
        let network = TestNetwork {
            group: "239.255.70.73".parse().unwrap(),
            port,
        };
        let mdns = |host: &str, seed: u64| {
            let mut config = MdnsConfig::default();
            config.host = Some(Name::new(host).unwrap());
            config.seed = Some(seed);
            Mdns::start_for_test(config, network).expect("multicast DNS on loopback")
        };
        // The stand-in AVIO: only its DNS-SD; nothing listens on its port.
        let avio = mdns("avio-stand-in.example", 3);
        let mut spec = ServiceSpec::new("AVIOUSBC-0d0e0f", crate::dante::service_type(), 4440);
        spec.txt = Txt::new(
            [
                "model=DIOUSBC",
                "mf=Audinate",
                "router_info=DIOUSBC",
                "router_vers=4.0.2",
                "arcp_min=0.2.4",
                "arcp_vers=2.7.41",
            ]
            .iter()
            .map(|s| s.as_bytes()),
        )
        .unwrap();
        let _registration = avio.register(spec).expect("registered");

        let (say, lines) = sayer();
        let d = Dnssd::on(AnywayEngine::new(mdns("engine-c.example", 4)), say);
        // No announcement of its own: its own name is known to be none.
        d.own.send_replace(Some(None));
        let found: Arc<Mutex<Vec<FoundEngine>>> = Arc::default();
        let f = found.clone();
        let _browse = d.browse(move |list, _| *f.lock().unwrap() = list);
        let t = std::time::Instant::now();
        let listed = loop {
            let now = found.lock().unwrap().clone();
            if let Some(e) = now.iter().find(|e| e.name == "AVIOUSBC-0d0e0f") {
                break e.clone();
            }
            assert!(
                t.elapsed() < std::time::Duration::from_secs(20),
                "not found within 20 s: {now:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        };
        assert_eq!(listed.caps, CAP_DANTE_FOUND);
        assert_eq!(listed.ws_url, "");
        assert_eq!(listed.address, "127.0.0.1", "its bare address");
        assert!(
            lines.lock().unwrap().iter().any(|l| l
                == "found by DNS-SD: Dante device \"AVIOUSBC-0d0e0f\" (Audinate DIOUSBC, version 4.0.2) at 127.0.0.1"),
            "{:?}",
            lines.lock().unwrap()
        );
        avio.shutdown();
        drop(d);
    }
}
