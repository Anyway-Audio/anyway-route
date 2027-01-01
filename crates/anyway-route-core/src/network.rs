// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What the engine knows of the network beyond its patch, for a controller that draws the whole
//! network from one engine (the routing page): the streams it sees announced, and the other AES70
//! devices it finds by DNS-SD. See
//! docs/aes70.md, "What the engine sees on the network".

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr};

use crate::patch::SendStream;

/// At most this many devices found are listed (AnywayEngine's GetDevicesFound, paged). More
/// are counted, up to `MAX_ENGINES_COUNTED`, and said by an alert while the list is short of them.
pub const MAX_ENGINES: usize = 1024;
/// The most devices with this device's ID that its alert names; more are counted.
pub const TWINS_SAID: usize = 4;
/// The most devices the browser holds (its table's `max_devices`), counting this engine's own
/// instance: past `MAX_ENGINES`, only for the count the alert gives.
pub const MAX_ENGINES_COUNTED: usize = 2 * MAX_ENGINES;

/// The capability bit (16, the device core register's `DANTE_FOUND`) an engine sets on a device
/// found for a Dante device it found only by Dante's own DNS-SD (`_netaudio-arc._udp`): it has no
/// AES70, so its WebSocket URL is empty, and its address is its bare address (`a.b.c.d`, no
/// port). Never announced in TXT.
pub const CAP_DANTE_FOUND: u32 = 1 << anyway_control_face::numbers::caps::DANTE_FOUND;

/// What a Dante device says of itself in its DNS-SD records, word for word; empty: it does not say.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Product {
    pub maker: String,
    pub model: String,
    /// Of its Dante firmware (`router_vers=`).
    pub version: String,
    /// As [`FoundEngine::address`] gives it.
    pub address: String,
}

/// The products as a controller reads them: a line for each kind, its maker, model, version and the
/// addresses of its devices, tabs between them and spaces between the addresses. No more than an OCA
/// string holds: what is over is left out.
pub fn product_lines(products: &[Product]) -> String {
    const MOST: usize = 60_000;
    let mut sorted: Vec<&Product> = products.iter().collect();
    sorted.sort();
    let mut out = String::new();
    let mut before: Option<&Product> = None;
    for p in sorted {
        let of = |p: &Product| (p.maker.clone(), p.model.clone(), p.version.clone());
        let more = match before.is_some_and(|b| of(b) == of(p)) {
            true => format!(" {}", p.address),
            false => {
                let line = [&*p.maker, &p.model, &p.version, &p.address].join("\t");
                let end = if out.is_empty() { "" } else { "\n" };
                format!("{end}{line}")
            }
        };
        if out.len() + more.len() > MOST {
            break;
        }
        out.push_str(&more);
        before = Some(p);
    }
    out
}

/// One AES70 device found by DNS-SD: where a controller reaches it. DNS-SD does not say which is
/// an Anyway Route engine; a controller tells them by the device manager's model.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct FoundEngine {
    /// Its DNS-SD instance name (its device name; numbered after a conflict).
    pub name: String,
    /// `ws://a.b.c.d:port/path`, from its `_ocaws._tcp` service; empty when it offers none.
    pub ws_url: String,
    /// `a.b.c.d:port`, from its `_oca._tcp` service; empty when it offers none. A Dante device
    /// (`CAP_DANTE_FOUND`) gives its bare address, `a.b.c.d`.
    pub address: String,
    /// Its device ID, from its TXT `aid=`; zero when it announces none.
    pub aid: [u8; 16],
    /// Its capability bits, from its TXT `caps=`; 0 when it announces none.
    pub caps: u32,
    /// Every IPv4 address DNS-SD gives it, those above among them: a device with two cards has
    /// two. For the engine's own use; no controller is told.
    pub addresses: Vec<Ipv4Addr>,
}

/// A device ID as the patch file keeps it, in hexadecimal.
pub fn device_id(aid: &[u8; 16]) -> String {
    aid.iter().map(|b| format!("{b:02x}")).collect()
}

/// The device IDs (hexadecimal) found at each IPv4 address: two where two programs of one computer
/// announce, or while one device has gone and another has its address.
pub type Devices = BTreeMap<Ipv4Addr, BTreeSet<String>>;

/// The devices found, by address. A device with no ID is left out.
pub fn devices_by_address(found: &[FoundEngine]) -> Devices {
    let mut out = Devices::new();
    for f in found.iter().filter(|f| f.aid != [0; 16]) {
        let ws_host = f.ws_url.strip_prefix("ws://").unwrap_or_default();
        let host = |s: &str| {
            s.split([':', '/'])
                .next()
                .and_then(|h| h.parse::<Ipv4Addr>().ok())
        };
        let id = device_id(&f.aid);
        let one = host(&f.address).or_else(|| host(ws_host));
        for at in one.into_iter().chain(f.addresses.iter().copied()) {
            out.entry(at).or_default().insert(id.clone());
        }
    }
    out
}

/// At most this many announcements are held (the send machine's bound, `MAX_ANNOUNCED`); a new
/// one past it is not held until one held goes, and is counted (`StreamsSeen::refused`), so
/// that the list never stops short unsaid. Every stream of the announcements held is listed.
pub const MAX_ANNOUNCEMENTS_SEEN: usize = crate::send_state::MAX_ANNOUNCED;

/// One stream the engine sees announced, as discovery reported it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenStream {
    /// Its session name (SDP `s=`).
    pub name: String,
    /// The address in its description's origin (SDP `o=`).
    pub origin: Ipv4Addr,
    /// The session id in that origin.
    pub session_id: u64,
    /// The address the announcement was heard from.
    pub host: IpAddr,
    /// Where its audio goes.
    pub destination: Ipv4Addr,
    pub port: u16,
    pub channels: u16,
    /// Its encoding as SDP names it (`L24`).
    pub encoding: &'static str,
    /// In hertz.
    pub sample_rate: u32,
    /// The audio in one packet, in microseconds.
    pub packet_time_us: u32,
}

impl SeenStream {
    /// Whether it is one of `sends`: its session id is a send's, at that send's group and port
    /// (the rule by which the send machine tells its own announcement from another origin's).
    pub fn is_one_of(&self, sends: &[SendStream]) -> bool {
        sends.iter().any(|s| {
            s.session_id == self.session_id && s.group == self.destination && s.port == self.port
        })
    }
}

/// The streams seen, by announcement (discovery's key).
#[derive(Clone, Debug)]
pub struct StreamsSeen {
    /// Announcements held at most, and waiting.
    most: usize,
    most_waiting: usize,
    by_key: BTreeMap<String, Vec<SeenStream>>,
    /// The announcements heard and not held for want of room, with their streams (at most
    /// `most_waiting`): discovery tells an announcement once, not at each repeat, so
    /// one refused is kept here and held when room comes, or dropped at its own withdrawal.
    waiting: BTreeMap<String, Vec<SeenStream>>,
    /// More were refused than `waiting` keeps: those are not told again until they change or
    /// go, so the list may lack them for the rest of the run.
    lost_some: bool,
}

impl Default for StreamsSeen {
    fn default() -> StreamsSeen {
        StreamsSeen {
            most: MAX_ANNOUNCEMENTS_SEEN,
            most_waiting: MAX_ANNOUNCEMENTS_SEEN,
            by_key: BTreeMap::new(),
            waiting: BTreeMap::new(),
            lost_some: false,
        }
    }
}

impl StreamsSeen {
    /// Holds at most `most` announcements, [`MAX_ANNOUNCEMENTS_SEEN`] at the most, of the `heard`
    /// that there may be: the others wait.
    pub fn set_most(&mut self, most: usize, heard: usize) {
        self.most = most.min(MAX_ANNOUNCEMENTS_SEEN);
        self.most_waiting = heard.saturating_sub(self.most);
    }

    /// The streams of the announcement under `key` replace those held under it; a stream of a
    /// name already among them (the same stream's second path, `a=group:DUP`) is not kept.
    /// With no room, it waits (`counts`). Returns whether the list changed.
    pub fn announced(&mut self, key: &str, streams: Vec<SeenStream>) -> bool {
        let mut kept: Vec<SeenStream> = Vec::new();
        for s in streams {
            if !kept.iter().any(|k| k.name == s.name) {
                kept.push(s);
            }
        }
        if self.by_key.get(key) == Some(&kept) {
            return false;
        }
        if !self.by_key.contains_key(key) && self.by_key.len() >= self.most {
            if self.waiting.contains_key(key) || self.waiting.len() < self.most_waiting {
                self.waiting.insert(key.to_string(), kept);
            } else {
                self.lost_some = true;
            }
            return false;
        }
        self.waiting.remove(key);
        self.by_key.insert(key.to_string(), kept);
        true
    }

    /// The announcement under `key` went (its own withdrawal or time-out). Of those waiting,
    /// the one with the lowest key (not the one that came first) takes
    /// the room it leaves. Returns whether the list changed.
    pub fn withdrawn(&mut self, key: &str) -> bool {
        self.waiting.remove(key);
        if self.by_key.remove(key).is_none() {
            return false;
        }
        if let Some((next, streams)) = self.waiting.pop_first() {
            self.by_key.insert(next, streams);
        }
        true
    }

    /// The announcements held; those heard and waiting for room, each once; and whether more
    /// were refused than are kept waiting (true for the rest of the run).
    pub fn counts(&self) -> (usize, usize, bool) {
        (self.by_key.len(), self.waiting.len(), self.lost_some)
    }

    /// How many streams are held (as `list` would list them).
    pub fn len(&self) -> usize {
        self.shown().count()
    }

    pub fn is_empty(&self) -> bool {
        self.shown().next().is_none()
    }

    /// The streams held, each once: what another host announces for a stream's own (a gateway, or
    /// the second address of the same device) is not shown beside the same from that one itself.
    fn shown(&self) -> impl Iterator<Item = &SeenStream> {
        let by_another = |key: &str| crate::resolve::announced_by_another(key).is_some();
        let same = |a: &SeenStream, b: &SeenStream| {
            let host = b.host;
            *b == SeenStream { host, ..a.clone() }
        };
        self.by_key.iter().flat_map(move |(key, streams)| {
            let shown = move |s: &&SeenStream| {
                let mut own = self.by_key.iter().filter(|(k, _)| !by_another(k));
                !by_another(key) || !own.any(|(_, all)| all.iter().any(|o| same(s, o)))
            };
            streams.iter().filter(shown)
        })
    }

    /// Every stream held, in the order of name, then host, then destination.
    pub fn list(&self) -> Vec<&SeenStream> {
        let mut all: Vec<&SeenStream> = self.shown().collect();
        all.sort_by(|a, b| {
            (&a.name, a.host, a.destination, a.port, a.session_id).cmp(&(
                &b.name,
                b.host,
                b.destination,
                b.port,
                b.session_id,
            ))
        });
        all
    }
}

/// What the engine's PTP clock is doing (the Clock state's Role).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClockRole {
    /// No PTP clock runs in the domain.
    #[default]
    None,
    /// This engine is the grandmaster.
    Leading,
    /// Another clock leads.
    Following,
    /// A clock runs but neither leads nor follows: free-running.
    Alone,
}

/// A clock's quality as an Announce carries it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClockQuality {
    pub priority1: u8,
    pub class: u8,
    pub accuracy: u8,
    pub variance: u16,
}

/// The dataset a clock announces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dataset {
    pub quality: ClockQuality,
    pub priority2: u8,
}

/// How arrivals are timestamped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timestamping {
    Software,
    Hardware,
}

/// The engine's PTP clock in its domain, as the extension's Clock shows it; None is unknown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClockState {
    pub domain: u8,
    pub role: ClockRole,
    pub locked: bool,
    /// The leader's clock identity, as `00-1D-C1-FF-FE-12-34-56`.
    pub leader: Option<String>,
    pub leader_quality: Option<ClockQuality>,
    pub own_identity: Option<String>,
    pub own_dataset: Option<Dataset>,
    pub offset_ns: Option<i64>,
    pub jitter_ns: Option<i64>,
    /// The mean path delay to the leader, as measured now, while following.
    pub path_delay_ns: Option<i64>,
    /// offsetScaledLogVariance, measured.
    pub steadiness: Option<u16>,
    pub timestamping: Option<Timestamping>,
}

/// What the engine's PTP clock received since it started (Anyway Stream's `ReceiveCounts`), for
/// /metrics (ER 1009 5.4 to 5.7: the rates of each type a user can compare with what the leader
/// states, and the refusals). Counts start again when the clock does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PtpCounts {
    /// Datagrams read on the two PTP ports, before any check.
    pub received: u64,
    /// Passed every check and handed to the clock.
    pub accepted: u64,
    pub malformed: u64,
    pub other_domain: u64,
    /// From off the interface's subnet, with `--ptp-on-link-only`.
    pub off_link: u64,
    /// Not for this kind of clock.
    pub not_for_us: u64,
    /// Accepted from other clocks, by type.
    pub announces: u64,
    pub syncs: u64,
    pub follow_ups: u64,
    pub delay_resps: u64,
    /// Delay_Reqs this clock sent to the leaders it followed, and of those the ones that got
    /// no Delay_Resp within 1 s (ER 1009 5.6).
    pub delay_reqs_sent: u64,
    pub delay_resps_missing: u64,
    /// Syncs and Announces from the port of the leader followed, before any check of their
    /// content or rate (ER 1009 5.4, 5.5).
    pub leader_syncs: u64,
    pub leader_announces: u64,
    /// The logMessageInterval the leader followed states in its Syncs and its Announces (log2
    /// seconds); None when not following, or before the first.
    pub leader_sync_log_interval: Option<i8>,
    pub leader_announce_log_interval: Option<i8>,
    /// PTP management messages heard (not this clock's own), and how each was taken: answered,
    /// answered NOT_SUPPORTED, not answered as no answer is due, not answered for their rate
    /// (ER 1009 5.8, 5.9).
    pub management_received: u64,
    pub management_answered: u64,
    pub management_not_supported: u64,
    pub management_ignored: u64,
    pub management_rate_limited: u64,
    /// The clock identity of the leader followed; None when not following. A change starts
    /// the Sync rate's window again.
    pub leader: Option<[u8; 8]>,
}

impl ClockState {
    /// No clock in `domain`.
    pub fn none(domain: u8) -> ClockState {
        ClockState {
            domain,
            ..ClockState::default()
        }
    }

    /// Whether `other` differs in more than the values of the offset, the jitter and the path
    /// delay (whether each is known still counts): what a controller is told of.
    pub fn changed_from(&self, other: &ClockState) -> bool {
        let shape = |c: &ClockState| ClockState {
            offset_ns: c.offset_ns.map(|_| 0),
            jitter_ns: c.jitter_ns.map(|_| 0),
            path_delay_ns: c.path_delay_ns.map(|_| 0),
            ..c.clone()
        };
        shape(self) != shape(other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_products_are_a_line_for_each_kind_and_never_too_long() {
        let of = |model: &str, version: &str, address: &str| Product {
            maker: "Audinate".into(),
            model: model.into(),
            version: version.into(),
            address: address.into(),
        };
        let all = [
            of("DIOUSBC", "4.3.0", "192.0.2.3"),
            of("DAO2", "", "192.0.2.2"),
            of("DIOUSBC", "4.3.0", "192.0.2.1"),
        ];
        let lines = "Audinate\tDAO2\t\t192.0.2.2\nAudinate\tDIOUSBC\t4.3.0\t192.0.2.1 192.0.2.3";
        assert_eq!(product_lines(&all), lines);
        assert_eq!(product_lines(&[]), "");
        let many: Vec<Product> = (0..2_000)
            .map(|n| of(&"M".repeat(64), "", &n.to_string()))
            .collect();
        assert!(product_lines(&many).len() < 60_000);
        let many: Vec<Product> = (0..2_000)
            .map(|n| of(&format!("{n:064}"), "", "192.0.2.1"))
            .collect();
        let text = product_lines(&many);
        assert!((59_000..=60_000).contains(&text.len()) && text.ends_with("\t192.0.2.1"));
    }

    #[test]
    fn a_clock_is_told_of_when_more_than_its_measured_values_change() {
        let a = ClockState {
            role: ClockRole::Following,
            locked: true,
            leader: Some("00-1D-C1-FF-FE-12-34-56".into()),
            jitter_ns: Some(800),
            ..ClockState::none(0)
        };
        let moved = ClockState {
            jitter_ns: Some(1_200),
            ..a.clone()
        };
        assert!(!a.changed_from(&moved), "a new jitter is not a change");
        let unlocked = ClockState {
            locked: false,
            jitter_ns: None,
            ..a.clone()
        };
        assert!(a.changed_from(&unlocked));
        let new_leader = ClockState {
            leader: Some("00-1D-C1-FF-FE-00-00-01".into()),
            ..a.clone()
        };
        assert!(a.changed_from(&new_leader));
        assert!(ClockState::none(0).changed_from(&ClockState::none(1)));
    }

    #[test]
    fn devices_are_told_by_address_and_two_at_one_address_are_both_told() {
        let ids = |n: &[u8]| {
            n.iter()
                .map(|n| device_id(&[*n; 16]))
                .collect::<BTreeSet<_>>()
        };
        let found = |address: &str, ws_url: &str, id: u8| FoundEngine {
            address: address.into(),
            ws_url: ws_url.into(),
            aid: [id; 16],
            ..FoundEngine::default()
        };
        let at = |n: u8| Ipv4Addr::new(192, 0, 2, n);
        let told = devices_by_address(&[
            found("192.0.2.1", "", 1),
            found("192.0.2.2:65000", "ws://192.0.2.2:65001/", 2),
            found("", "ws://192.0.2.3:65001/", 3),
            found("192.0.2.4", "", 0),
            found("192.0.2.5", "", 5),
            found("192.0.2.5:65000", "", 6),
            FoundEngine {
                addresses: vec![at(6), at(7)],
                ..found("192.0.2.6:65000", "", 7)
            },
        ]);
        assert_eq!(told[&at(6)], ids(&[7]));
        assert_eq!(told[&at(7)], ids(&[7]), "its second card");
        assert_eq!(told[&at(1)], ids(&[1]));
        assert_eq!(told[&at(2)], ids(&[2]));
        assert_eq!(told[&at(3)], ids(&[3]));
        assert!(!told.contains_key(&at(4)), "no ID");
        assert_eq!(told[&at(5)], ids(&[5, 6]), "two devices at one address");
    }

    fn stream(name: &str, host: [u8; 4], group: [u8; 4], session: u64) -> SeenStream {
        SeenStream {
            name: name.into(),
            origin: Ipv4Addr::from(host),
            session_id: session,
            host: IpAddr::V4(Ipv4Addr::from(host)),
            destination: Ipv4Addr::from(group),
            port: 5004,
            channels: 2,
            encoding: "L24",
            sample_rate: 48_000,
            packet_time_us: 1_000,
        }
    }

    fn names(seen: &StreamsSeen) -> Vec<String> {
        seen.list().iter().map(|s| s.name.clone()).collect()
    }

    #[test]
    fn announcements_replace_their_own_streams_and_go_when_withdrawn() {
        let mut seen = StreamsSeen::default();
        assert!(seen.announced(
            "a",
            vec![stream("Studio", [192, 0, 2, 1], [239, 69, 0, 1], 1)]
        ));
        assert!(!seen.announced(
            "a",
            vec![stream("Studio", [192, 0, 2, 1], [239, 69, 0, 1], 1)]
        ));
        assert!(seen.announced(
            "b",
            vec![
                stream("Desk", [192, 0, 2, 2], [239, 69, 0, 2], 2),
                stream("Desk", [192, 0, 2, 2], [239, 70, 0, 2], 2),
                stream("Alpha", [192, 0, 2, 2], [239, 69, 0, 3], 2),
            ]
        ));
        assert_eq!(
            names(&seen),
            ["Alpha", "Desk", "Studio"],
            "a DUP section once"
        );
        assert_eq!(seen.list()[1].destination, Ipv4Addr::new(239, 69, 0, 2));
        assert!(seen.announced(
            "a",
            vec![stream("Studio 2", [192, 0, 2, 1], [239, 69, 0, 1], 1)]
        ));
        assert_eq!(names(&seen), ["Alpha", "Desk", "Studio 2"]);
        assert!(seen.withdrawn("b"));
        assert!(!seen.withdrawn("b"));
        assert_eq!(names(&seen), ["Studio 2"]);
    }

    #[test]
    fn one_name_from_two_hosts_is_listed_twice_in_host_order() {
        let mut seen = StreamsSeen::default();
        seen.announced("x", vec![stream("Mix", [192, 0, 2, 9], [239, 69, 0, 9], 9)]);
        seen.announced("y", vec![stream("Mix", [192, 0, 2, 3], [239, 69, 0, 3], 3)]);
        let hosts: Vec<IpAddr> = seen.list().iter().map(|s| s.host).collect();
        assert_eq!(
            hosts,
            [
                IpAddr::V4(Ipv4Addr::new(192, 0, 2, 3)),
                IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9))
            ]
        );
    }

    #[test]
    fn the_announcements_held_are_bounded_and_those_past_it_counted() {
        let mut seen = StreamsSeen::default();
        for i in 0..MAX_ANNOUNCEMENTS_SEEN as u64 + 10 {
            let group = [239, 69, (i >> 8) as u8, i as u8];
            seen.announced(
                &format!("k{i}"),
                vec![stream(&format!("S{i:05}"), [192, 0, 2, 1], group, i)],
            );
        }
        assert_eq!(seen.by_key.len(), MAX_ANNOUNCEMENTS_SEEN);
        // Every stream held is listed, and those not held are counted, not dropped unsaid.
        let list = seen.list();
        assert_eq!(list.len(), MAX_ANNOUNCEMENTS_SEEN);
        assert_eq!(list[0].name, "S00000");
        assert_eq!(seen.counts(), (MAX_ANNOUNCEMENTS_SEEN, 10, false));
        // Each refused announcement is counted once, however often it is heard again.
        let i = MAX_ANNOUNCEMENTS_SEEN as u64;
        seen.announced(
            &format!("k{i}"),
            vec![stream(
                &format!("S{i:05}"),
                [192, 0, 2, 1],
                [239, 69, 4, 0],
                i,
            )],
        );
        assert_eq!(seen.counts(), (MAX_ANNOUNCEMENTS_SEEN, 10, false));
        // A held one goes: the waiting one with the lowest key takes its room, without being told again
        // (discovery tells an announcement once); the others keep waiting.
        assert!(seen.withdrawn("k0"));
        assert_eq!(seen.counts(), (MAX_ANNOUNCEMENTS_SEEN, 9, false));
        assert!(seen.list().iter().any(|s| s.name == "S01024"));
        // One waiting that goes stops waiting; the list does not change.
        assert!(!seen.withdrawn("k1033"));
        assert_eq!(seen.counts(), (MAX_ANNOUNCEMENTS_SEEN, 8, false));
        // Room for all: the waiting ones are held as held ones go.
        for i in 1..=8 {
            assert!(seen.withdrawn(&format!("k{i}")));
        }
        assert_eq!(seen.counts(), (MAX_ANNOUNCEMENTS_SEEN, 0, false));
        assert!(seen.withdrawn("k9"));
        assert!(seen.announced(
            "new",
            vec![stream("New", [192, 0, 2, 1], [239, 69, 9, 9], 7)]
        ));
        assert_eq!(seen.counts(), (MAX_ANNOUNCEMENTS_SEEN, 0, false));
    }

    #[test]
    fn more_waiting_than_are_kept_is_said_for_the_run() {
        let mut seen = StreamsSeen::default();
        for i in 0..3 * MAX_ANNOUNCEMENTS_SEEN as u64 {
            seen.announced(
                &format!("k{i:05}"),
                vec![stream(
                    &format!("S{i:05}"),
                    [192, 0, 2, 1],
                    [239, 69, 0, 1],
                    i,
                )],
            );
        }
        assert_eq!(
            seen.counts(),
            (MAX_ANNOUNCEMENTS_SEEN, MAX_ANNOUNCEMENTS_SEEN, true)
        );
        for i in 0..2 * MAX_ANNOUNCEMENTS_SEEN as u64 {
            seen.withdrawn(&format!("k{i:05}"));
        }
        // Those not kept waiting are not told again: still said.
        assert_eq!(seen.counts().1, 0);
        assert!(seen.counts().2);
    }

    #[test]
    fn a_stream_is_a_sends_by_session_id_group_and_port() {
        let s = stream("Mine", [192, 0, 2, 1], [239, 69, 1, 2], 4242);
        let send = |session: u64, group: [u8; 4], port: u16| SendStream {
            id: 1,
            uid: "0123456789abcdef0123456789abcdef".into(),
            session_id: session,
            name: "Mine".into(),
            enabled: true,
            group: Ipv4Addr::from(group),
            port,
            sources: vec![1, 2],
            format: Default::default(),
        };
        assert!(s.is_one_of(&[send(4242, [239, 69, 1, 2], 5004)]));
        assert!(!s.is_one_of(&[send(4243, [239, 69, 1, 2], 5004)]));
        assert!(!s.is_one_of(&[send(4242, [239, 69, 1, 3], 5004)]));
        assert!(!s.is_one_of(&[send(4242, [239, 69, 1, 2], 5006)]));
        assert!(!s.is_one_of(&[]));
    }
}
