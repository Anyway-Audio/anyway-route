// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The resolver's rules 20 to 22 from the outside: the whole core with a real patch file, entries
//! made in every way there is, crossed with what may happen on the network and with the engine
//! started again before and after it. Written by the reviewer of those rules; nothing is excused:
//! every wrong unit and every silence is measured.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyway_control_face::model::{EndpointId, MapEntry as FaceMap, ReceiverConfig, StreamRef};
use anyway_control_face::{Change, ChangeSource, HostCell};
use anyway_route_core::control::cell;
use anyway_route_core::control::face as anyway_control_face;
use anyway_route_core::core::{lock, Core, Shared};
use anyway_route_core::nmos::connection::activate_receiver;
use anyway_route_core::nmos::model::is05::{ReceiverLeg, ReceiverStaged, TransportFile};
use anyway_route_core::patch::{MapEntry, PathEntry, Subscription};
use anyway_route_core::resolve::{
    Action, Fine, Heard, Look, PathState, Report, SecondPath, Sighting,
};
use anyway_route_core::store::Store;
use anyway_stream_proto::sdp::{Sdp, StreamInfo};

const NAMES: [&str; 3] = ["Pulpit", "Dressing", "Drums"];
const UNIX: u64 = 1_790_000_000_000;
fn host(n: u8) -> Ipv4Addr {
    Ipv4Addr::new(192, 0, 2, n)
}
fn group(g: usize, second: bool) -> Ipv4Addr {
    Ipv4Addr::new(239, if second { 20 } else { 10 }, 0, 1 + g as u8)
}
fn sdp(name: &str, origin: u8, session: u64, g: Ipv4Addr) -> String {
    format!("v=0\r\no=- {session} {session} IN IP4 {}\r\ns={name}\r\nc=IN IP4 {g}/32\r\nt=0 0\r\nm=audio 5004 RTP/AVP 97\r\na=rtpmap:97 L24/48000/2\r\na=ptime:1\r\na=sync-time:0\r\n", host(origin))
}
fn info(s: &str) -> StreamInfo {
    Sdp::parse(s).unwrap().streams().remove(0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Way {
    Click,
    NameFirst,
    SdpFirst,
    Repoint,
    RepointFirst,
    FileName,
    FileOldIdentity,
    FileSdp,
    FileNameOnly,
    FileAddress,
    NmosSdp,
    NmosAddress,
}
use Way::*;
const WAYS: [Way; 12] = [
    Click,
    NameFirst,
    SdpFirst,
    Repoint,
    RepointFirst,
    FileName,
    FileOldIdentity,
    FileSdp,
    FileNameOnly,
    FileAddress,
    NmosSdp,
    NmosAddress,
];
impl Way {
    /// Before anything is announced to the engine.
    fn first(self) -> bool {
        !matches!(self, Click | Repoint | NmosSdp | NmosAddress)
    }
    fn by_address(self) -> bool {
        matches!(self, FileAddress | NmosAddress)
    }
}

#[derive(Clone, Debug)]
struct U {
    name: usize,
    group: usize,
    origin: u8,
    from: u8,
    session: u64,
    on: bool,
    told: bool,
    period: u64,
    next: u64,
    since: u64,
    twice: bool,
    /// Its ports that are down, and whether the second has an address of its own.
    down: [bool; 2],
    own2: bool,
}
impl U {
    /// Whether it sends on path `p`, and from where.
    fn sends(&self, p: usize) -> bool {
        self.on && !self.down[p] && (p == 0 || self.twice)
    }
    fn at(&self, p: usize) -> Ipv4Addr {
        match p == 1 && self.own2 {
            true => Ipv4Addr::new(198, 51, 100, self.from),
            false => host(self.from),
        }
    }
    fn sdp(&self) -> String {
        sdp(
            NAMES[self.name],
            self.origin,
            self.session,
            group(self.group, false),
        )
    }
    fn key(&self) -> String {
        format!("sap {} {}", host(self.origin), self.session)
    }
}

struct W {
    dir: PathBuf,
    core: Shared,
    units: Vec<U>,
    held: BTreeMap<String, (StreamInfo, u64)>,
    now: u64,
    base: u64,
    log: Vec<String>,
    at: Option<(StreamInfo, Option<StreamInfo>)>,
    listen: bool,
    watch: bool,
    from: [Option<Ipv4Addr>; 2],
    last: Option<u64>,
    look: u64,
    plays: Option<usize>,
    /// When each announcement was first heard as it is held now.
    heard: BTreeMap<String, u64>,
    /// Who is played since when, with no gap of 2 s but one with the entry turned off (its
    /// announcements are heard meanwhile), and when last; and whether it has had the
    /// address that an announcement of the name "Pulpit" gives meanwhile.
    began: Option<(usize, u64, u64)>,
    /// The addresses confirmed as its own since a person routed it: one its announcement gives,
    /// one that a person routed it to while it played, and one played for as long as another
    /// unit's announcement may take, with its name announced then (the first), or since.
    confirmed: std::collections::BTreeSet<u8>,
    /// Whom a person's word may stand for: who played when they routed it, or first since. The
    /// inside check (`whose/networks.rs`) is exact there.
    vouched: std::collections::BTreeSet<u8>,
    /// The announcements that gave the name "Pulpit" to the address played while that unit played.
    named: std::collections::BTreeSet<String>,
    word: bool,
    /// What alert 24 asked when a person routed it: answered with that.
    answered: std::collections::BTreeSet<String>,
    /// For how many steps `unsaid` has held.
    unsaid: u32,
    /// The sender's address that plays, since when and until when, with no gap: one device may
    /// send one stream after another from it.
    sender: Option<(u8, Option<Ipv4Addr>, u64, u64)>,
    /// The entry is turned off; the group its unit sent to then.
    off: Option<usize>,
    given: bool,
    /// Whom a person accepted while it played on the second path alone, and who has not left the
    /// place since; and since when only the second path of what plays is sent on.
    yes: Option<(usize, Ipv4Addr, usize)>,
    /// The same, also after the entry was set or turned on again.
    said_yes: Option<(usize, Ipv4Addr, usize)>,
    /// The same, however short it had played there: with alert 24 up it plays on.
    pressed: Option<(usize, Ipv4Addr, usize)>,
    alone: Option<u64>,
    told_beside: bool,
    /// Ports go down in this network.
    ports: bool,
    id: u32,
}
impl Drop for W {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl W {
    fn open(dir: &Path, now: u64) -> Shared {
        Arc::new(Mutex::new(Core::open(
            Store::at(dir.join("patch.toml")),
            None,
            "rv",
            None,
            (1..=2).map(|n| format!("Out {n}")).collect(),
            true,
            now,
            UNIX + now,
        )))
    }
    fn new(tag: &str) -> W {
        let dir =
            std::env::temp_dir().join(format!("anyway-route-entries-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = W::open(&dir, 0);
        W {
            dir,
            core,
            units: Vec::new(),
            held: BTreeMap::new(),
            now: 0,
            base: 0,
            log: Vec::new(),
            at: None,
            listen: false,
            watch: false,
            from: [None; 2],
            last: None,
            look: 0,
            plays: None,
            heard: BTreeMap::new(),
            began: None,
            confirmed: Default::default(),
            vouched: Default::default(),
            named: Default::default(),
            word: false,
            answered: Default::default(),
            unsaid: 0,
            sender: None,
            off: None,
            given: false,
            yes: None,
            said_yes: None,
            pressed: None,
            alone: None,
            told_beside: false,
            ports: false,
            id: 0,
        }
    }
    fn t(&self) -> (u64, u64) {
        (self.now - self.base, UNIX + self.now)
    }
    fn note(&mut self, s: String) {
        self.log.push(format!("{:>8} {s}", self.now));
    }
    fn change(&mut self, c: Change) {
        let t = self.t();
        let cell = cell(self.core.clone(), Arc::new(move || t));
        let r = cell.with(|h| {
            let now = h.now();
            h.apply(now, &ChangeSource::device(), c)
        });
        self.note(format!("change: {r:?}"));
        self.act();
    }
    fn restart(&mut self) {
        // Saves are at most one a second.
        lock(&self.core).stopping(self.now - self.base, UNIX + self.now);
        self.base = self.now;
        self.core = W::open(&self.dir, 0);
        self.held.clear();
        // A yes to one on the second path alone is kept in the patch only of a unit that is known.
        let known = lock(&self.core)
            .patch()
            .get(self.id)
            .map(|s| s.identity.is_some());
        (self.yes, self.said_yes) = (None, None);
        if self.ports && known == Some(false) {
            (self.confirmed, self.vouched) = Default::default();
        }
        (self.began, self.sender) = (None, None);
        (self.at, self.from, self.last, self.plays, self.listen) =
            (None, [None; 2], None, None, false);
        self.note("ENGINE again".into());
        for u in &mut self.units {
            u.next = self.now + 300 + (u.since % 7) * 100;
        }
        self.act();
    }
    fn file(&mut self, s: Subscription) {
        let (a, b) = self.t();
        lock(&self.core).add(a, b, s).unwrap();
        self.act();
    }
    /// The entry, made this way, for the unit `u`.
    fn enter(&mut self, way: Way, u: &U, two: bool) {
        let name = NAMES[u.name].to_string();
        let map = vec![FaceMap {
            channel: 1,
            output: 1,
        }];
        let stream = |sdp: Option<String>| StreamRef {
            name: name.clone(),
            identity: None,
            sdp,
        };
        let config = |stream| ReceiverConfig {
            label: "Desk".into(),
            enabled: true,
            stream,
            map: map.clone(),
            redundant_set: if two { 7 } else { 0 },
            second_path: None,
        };
        let text = u.sdp();
        let next = lock(&self.core).patch().next_id();
        self.id = next;
        let sub = |identity: Option<&str>, sdp: Option<String>, follow: Option<&str>| {
            // Through the text of the file, as an older program or a person wrote it.
            let mut s = Subscription {
                id: next,
                label: "Desk".into(),
                name: name.clone(),
                identity: identity.map(String::from),
                enabled: true,
                last_ptp: false,
                redundant_set: if two { 7 } else { 0 },
                delay_us: None,
                map: vec![MapEntry {
                    output: 1,
                    channel: 1,
                }],
                paths: vec![PathEntry {
                    endpoint: next,
                    sdp,
                }],
                follow: None,
            };
            s.follow = follow.map(|f| {
                if f == "name" {
                    anyway_route_core::patch::Follow::Name
                } else {
                    anyway_route_core::patch::Follow::Address
                }
            });
            s
        };
        match way {
            Click | SdpFirst => self.change(Change::AddReceiver(config(stream(Some(text))))),
            NameFirst => self.change(Change::AddReceiver(config(stream(None)))),
            Repoint | RepointFirst => {
                let other = StreamRef {
                    name: "Somebody".into(),
                    identity: None,
                    sdp: None,
                };
                self.change(Change::AddReceiver(config(other)));
                self.change(Change::SetSource {
                    id: EndpointId(next),
                    stream: stream((way == Repoint).then_some(text)),
                });
            }
            FileName => self.file(sub(None, Some(text), Some("name"))),
            FileOldIdentity => self.file(sub(Some("example-unit-1"), Some(text), None)),
            FileSdp => self.file(sub(None, Some(text), None)),
            FileNameOnly => self.file(sub(None, None, None)),
            FileAddress => self.file(sub(None, Some(text), Some("address"))),
            NmosSdp | NmosAddress => {
                let staged = ReceiverStaged {
                    sender_id: None,
                    master_enable: true,
                    transport_file: TransportFile {
                        data: Some(text),
                        kind: Some("application/sdp".into()),
                    },
                    transport_params: vec![ReceiverLeg::default()],
                };
                let t = self.t();
                let r = activate_receiver(&mut lock(&self.core), t, 1, &staged, way == NmosAddress);
                self.note(format!("NMOS {r:?}"));
                self.act();
            }
        }
        if two && !matches!(way, NmosSdp | NmosAddress) {
            self.change(Change::AddPath {
                id: EndpointId(next),
                sdp: Some(sdp(
                    NAMES[u.name],
                    u.origin,
                    u.session,
                    group(u.group, true),
                )),
            });
        }
        if way as usize >= FileName as usize && way as usize <= FileAddress as usize {
            self.restart();
        }
        // Refused with the disk full, say.
        let made = lock(&self.core).patch().get(next).is_some();
        assert!(made, "the entry was not made: {}", self.log.join("\n"));
    }
    fn act(&mut self) {
        let acts = lock(&self.core).take_actions();
        for a in acts {
            match a {
                Action::Join {
                    id,
                    stream,
                    second,
                    listen,
                    watch,
                    from,
                    ..
                } if id == self.id => {
                    self.note(format!(
                        "join {} {:?} listen {listen} watch {watch} {from:?}",
                        stream.destination,
                        second.as_ref().map(|s| s.destination)
                    ));
                    (self.at, self.listen, self.watch, self.from) =
                        (Some((stream, second)), listen, watch, from);
                    self.last = None;
                }
                Action::Watch { id, on } if id == self.id => self.watch = on,
                Action::Leave { id } if id == self.id => {
                    self.note("leave".into());
                    self.at = None;
                    self.last = None;
                    self.plays = None;
                }
                Action::Say { id, line } if id == self.id => self.note(format!("says {line}")),
                _ => {}
            }
        }
    }
    fn step(&mut self) {
        self.now += 100;
        let (m, x) = self.t();
        for i in 0..self.units.len() {
            let u = self.units[i].clone();
            if !u.on || !u.told || self.now < u.next {
                continue;
            }
            self.units[i].next = self.now + u.period;
            let s = info(&u.sdp());
            if let Some((h, l)) = self.held.get_mut(&u.key()) {
                if *h == s {
                    *l = self.now;
                    continue;
                }
            }
            self.held.insert(u.key(), (s.clone(), self.now));
            self.heard.insert(u.key(), self.now);
            self.note(format!(
                "heard {} at {} origin .{} session {}",
                s.name, s.destination, u.origin, u.session
            ));
            let second = u.twice.then(|| {
                info(&sdp(
                    NAMES[u.name],
                    u.origin,
                    u.session,
                    group(u.group, true),
                ))
            });
            lock(&self.core).found(
                m,
                x,
                Sighting {
                    keywords: None,
                    addresses: vec![(s.destination, s.port)],
                    stream: s,
                    key: u.key(),
                    heard_from: Some(host(u.origin)),
                    second,
                },
            );
            self.act();
        }
        let old: Vec<String> = self
            .held
            .iter()
            .filter(|(_, (_, l))| self.now - l > 300_000)
            .map(|(k, _)| k.clone())
            .collect();
        for k in old {
            self.forget(&k);
        }
        self.air();
        self.track();
        lock(&self.core).tick(m, x);
        self.act();
    }
    fn track(&mut self) {
        if let (Some(g), Some((i, _, last))) = (self.off, self.began.as_mut()) {
            if self.units[*i].group == g {
                *last = self.now;
                if let Some((.., last)) = self.sender.as_mut() {
                    *last = self.now;
                }
            }
        }
        let alone = self.plays.is_some_and(|i| !self.units[i].sends(0));
        self.alone = self.alone.or(Some(self.now)).filter(|_| alone);
        let Some(i) = self.plays else { return };
        let u = &self.units[i];
        let start = self
            .began
            .filter(|(p, _, last)| *p == i && self.now - last <= 2_000);
        let gives = |s: &StreamInfo| s.name == "Pulpit" && s.origin == host(u.from);
        let given = u.from != u.origin && self.held.values().any(|(s, _)| gives(s));
        self.given = given || (self.given && start.is_some());
        if start.is_none() {
            self.named.clear();
        }
        let to = self.at.as_ref().map(|(a, _)| a.destination);
        for (k, (s, _)) in &self.held {
            if s.name == "Pulpit" && Some(s.destination) == to {
                self.named.insert(k.clone());
            }
        }
        self.began = Some((i, start.map_or(self.now, |(_, t, _)| t), self.now));
        let to = self.at.as_ref().map(|(a, _)| a.destination);
        let same = |(a, g, _, last): &(u8, Option<Ipv4Addr>, u64, u64)| {
            (*a, *g) == (u.from, to) && self.now - last <= 2_000
        };
        let since = self.sender.filter(same).map_or(self.now, |(.., t, _)| t);
        self.sender = Some((u.from, to, since, self.now));
        if std::mem::take(&mut self.word) {
            self.vouched.insert(u.from);
        }
        let at = self.at.as_ref().map(|(a, _)| a.destination);
        let its = |(k, (s, _)): (&String, &(StreamInfo, u64))| {
            (s.name == "Pulpit" && Some(s.destination) == at)
                .then(|| (s.origin, self.heard.get(k).copied().unwrap_or(0)))
        };
        let own: Vec<(Ipv4Addr, u64)> = self.held.iter().filter_map(its).collect();
        if Some(group(u.group, false)) != at {
            // Played on the second path alone: the first's announcements say nothing of it.
            return;
        }
        // While another name is announced at the address too, nobody is confirmed.
        if self
            .held
            .values()
            .any(|(s, _)| s.name != "Pulpit" && Some(s.destination) == at)
        {
            return;
        }
        let second = (self.from[0].is_none() || !u.sends(0)) && u.own2;
        if !second && own.iter().any(|(o, _)| *o == host(u.from)) {
            self.confirmed.insert(u.from);
        }
    }
    /// The one announced as itself, by the only announcement of the name there and no other name
    /// beside it, sends where the entry listens, and another is played.
    fn passed_over(&self) -> bool {
        let Some(at) = self.at.as_ref().map(|(a, _)| a.destination) else {
            return false;
        };
        let there: Vec<&StreamInfo> = self.held.values().map(|(s, _)| s).collect();
        let there: Vec<&&StreamInfo> = there.iter().filter(|s| s.destination == at).collect();
        let [only] = there.as_slice() else {
            return false;
        };
        let its =
            |u: &&U| u.sends(0) && u.origin == u.from && u.name == 0 && **only == &info(&u.sdp());
        let right = self.units.iter().find(its);
        // One announced under the name too, played on its second path, stays: a known limit.
        let other = |u: &U| {
            let says = |(s, _): &(StreamInfo, u64)| *s == info(&u.sdp());
            u.name == 0 && self.held.get(&u.key()).is_some_and(says)
        };
        // Nor is the one known thrown off, or whom a person accepted there: that is said at once.
        let known = |u: &U| {
            let c = lock(&self.core);
            let known = c.patch().get(self.id).and_then(|s| s.identity.clone());
            let known = known.is_some_and(|k| {
                let from = host(u.from);
                let its = [format!("from={from};"), format!("session={from}/")];
                its.iter().any(|i| k.contains(i)) && !k.contains("disputed")
            });
            known && (self.from[0].is_none() || !u.sends(0))
        };
        let accepted = |i: usize| {
            let there = Some((i, self.units[i].at(1), self.units[i].group));
            [self.said_yes, self.pressed].contains(&there)
                && (self.told_beside || self.alerts().contains("24"))
        };
        // Nor one that a person was asked about and accepted, wherever it plays there: rule 29.
        let word = self.word(at);
        let wrong = |i: usize, r: &U| {
            let u = &self.units[i];
            let stands_in = word == Some(host(u.from));
            u.from != r.from && !other(u) && !known(u) && !accepted(i) && !stands_in
        };
        right.is_some_and(|r| self.plays.is_some_and(|i| wrong(i, r)))
    }
    /// Rule 29: whom the patch says that a person was asked about and accepted, where the stream is
    /// sent to `at`.
    fn word(&self, at: Ipv4Addr) -> Option<Ipv4Addr> {
        let c = lock(&self.core);
        let known = c.patch().get(self.id)?.identity.clone()?;
        let says = known.contains(&format!("accepted={at}:")) && !known.contains("disputed");
        let from = known.split(';').find_map(|p| p.strip_prefix("from="));
        from.filter(|_| says)?.parse().ok()
    }
    /// Who has played on the second path alone for long enough to be known to do so, and from where.
    fn alone_now(&self) -> Option<(usize, Ipv4Addr, usize)> {
        let long = self.alone.is_some_and(|t| self.now - t >= 2_000);
        let i = self.plays.filter(|_| long)?;
        let u = &self.units[i];
        // (Not one that the engine has just left.)
        let still = self.from[1] == Some(u.at(1)) && self.from[0].is_none_or(|a| a == host(u.from));
        still.then_some((i, u.at(1), u.group))
    }
    /// A person routes it again: whom that accepts there, and whether alert 24 was up, which it
    /// answers.
    fn says_yes(&mut self) {
        let yes = self.alone_now();
        let again = yes.is_some() && yes == self.said_yes;
        (self.yes, self.said_yes) = (yes, yes);
        let alone = |i: &usize| self.from[0].is_none() || !self.units[*i].sends(0);
        // (Or that has just stopped: the engine sees it later.)
        let last = self.began.filter(|(.., t)| self.now - t <= 2_000);
        let alone = self.plays.or(last.map(|(i, ..)| i)).filter(alone);
        let pressed = alone.map(|i| (i, self.units[i].at(1), self.units[i].group));
        let again = again || pressed.is_some() && pressed == self.pressed;
        self.told_beside = again && self.told_beside || self.alerts().contains("24");
        self.pressed = pressed;
    }
    /// What alert 24 asks now.
    fn asked(&self) -> Option<String> {
        let c = lock(&self.core);
        let its = |a: &&anyway_route_core::health::Alert| a.endpoint == self.id;
        let mut all = c.health().alerts().iter().filter(its);
        all.find(|a| a.kind.number() == 24).map(|a| a.text.clone())
    }
    /// The patch says that a person accepted who plays, nothing contradicts it, and it is asked
    /// again. One that its announcement gives and that sends beside who plays contradicts it, once:
    /// not after a person routed it with that said.
    fn asked_again(&self) -> bool {
        let Some(asked) = self.asked() else {
            return false;
        };
        if asked.contains("sends too, which") && !self.answered.contains(&asked) {
            return false;
        }
        let c = lock(&self.core);
        let known = c.patch().get(self.id).and_then(|s| s.identity.clone());
        let known = known.unwrap_or_default();
        let from = self
            .plays
            .map(|i| format!("from={};", host(self.units[i].from)));
        // From an address of its second port, which nothing has given yet, it cannot be told.
        let second = self.plays.and_then(|i| self.units[i].own2.then_some(()));
        let untold = self.from[0].is_none() && second.is_some();
        from.is_some_and(|f| known.contains(&f))
            && !untold
            && known.contains("by=person")
            && !known.contains("disputed")
    }
    /// A sender plays that is not confirmed, in the place of one that was, and no alert says so.
    fn unsaid(&self) -> bool {
        let strange = |i: usize| {
            let from = &self.units[i].from;
            !self.confirmed.contains(from) && !self.vouched.contains(from)
        };
        let c = lock(&self.core);
        // Nor is the unit the patch says it is known by.
        let known = c.patch().get(self.id).and_then(|s| s.identity.clone());
        let known = known.unwrap_or_default();
        let strange = |i: usize| {
            let from = format!("from={};", host(self.units[i].from));
            // With no unit known, its own announcement gives it, also on the second path alone.
            let u = &self.units[i];
            let told = |(s, _): &(StreamInfo, u64)| u.origin == u.from && *s == info(&u.sdp());
            let given = u.name == 0 && u.twice && self.held.get(&u.key()).is_some_and(told);
            // (By another one of the device, too.)
            let by = |(s, _): &(StreamInfo, u64)| s.name == "Pulpit" && s.origin == u.at(1);
            let given = given || self.ports && u.twice && self.held.values().any(by);
            let given = given && !known.contains("from=");
            strange(i) && !known.contains(&from) && !given
        };
        let its = |a: &&anyway_route_core::health::Alert| a.endpoint == self.id;
        !self.confirmed.is_empty()
            && self.plays.is_some_and(strange)
            && !c
                .health()
                .alerts()
                .iter()
                .filter(its)
                .any(|a| [24, 29].contains(&a.kind.number()))
    }
    /// Why what is played cannot be known to be another's, from what the engine has heard.
    fn unheard(&self, i: usize) -> Option<&'static str> {
        let u = &self.units[i];
        let says = |(s, _): &(StreamInfo, u64)| *s == info(&u.sdp());
        if !self.held.get(&u.key()).is_some_and(says) {
            return Some("not announced");
        }
        // One renamed in place was its own as its announcer said, however late that is: the same
        // session, or the same announcer that announces its own name there no more.
        let origin = format!("sap {} ", host(u.origin));
        let to = self.at.as_ref().map(|(a, _)| a.destination);
        let still = self.held.iter().any(|(k, (s, _))| {
            k.starts_with(&origin) && s.name == "Pulpit" && Some(s.destination) == to
        });
        if self.named.contains(&u.key())
            || (!still && self.named.iter().any(|k| k.starts_with(&origin)))
        {
            return None;
        }
        let start = self.began.map_or(self.now, |(_, t, _)| t);
        let late = self.heard.get(&u.key());
        if late.is_some_and(|t| *t >= start + 35_000) {
            return Some("announced later than the engine waits");
        }
        // Its address has played for longer, with another stream of the device before this one.
        let start = self.sender.map_or(self.now, |(.., t, _)| t);
        if u.from != u.origin && late.is_some_and(|t| *t >= start + 35_000) {
            return Some("took the place of its device's other stream with no gap");
        }
        (self.given).then_some("has the address an announcement of the name gives")
    }
    fn forget(&mut self, k: &str) {
        let (m, x) = self.t();
        if self.held.remove(k).is_some() {
            self.note(format!("withdrawn or timed out {k}"));
            lock(&self.core).lost(m, x, k);
            self.act();
        }
    }
    fn air(&mut self) {
        self.plays = None;
        let Some((one, two)) = self.at.clone() else {
            return;
        };
        let at = [Some(one.destination), two.as_ref().map(|s| s.destination)];
        let air = [0, 1].map(|p| {
            self.units
                .iter()
                .enumerate()
                .filter(|(_, u)| u.sends(p) && Some(group(u.group, p == 1)) == at[p])
                .map(|(i, u)| (i, u.at(p)))
                .collect::<Vec<_>>()
        });
        let got = [0, 1].map(|p| {
            air[p]
                .iter()
                .find(|(_, a)| !self.listen && self.from[p] == Some(*a))
                .map(|(i, _)| *i)
        });
        self.plays = got[0].or(got[1]);
        if self.plays.is_some() {
            self.last = Some(self.now);
        }
        let age = self.last.map(|t| self.now - t);
        let quiet = age.is_none_or(|a| a >= 1_000);
        let open = two.is_some() && got.contains(&None) && self.now.is_multiple_of(1_000);
        let mut look = Look::default();
        if self.listen || self.watch || quiet || open {
            self.look += 1;
        }
        look.number = self.look;
        if self.listen || self.watch || quiet || open {
            look.paths = [0, 1].map(|p| {
                air[p]
                    .iter()
                    .map(|(i, a)| Heard {
                        from: *a,
                        packets: 100,
                        ssrc: *i as u32,
                        sequence: self.now as u16,
                        timestamp: (self.now as u32).wrapping_mul(48),
                    })
                    .collect()
            });
        }
        let r = Report {
            beside: None,
            not_its_sender: None,
            joined: true,
            packet_age_ms: age,
            playing: self.plays.is_some(),
            ptp: Some(false),
            ptp_locked: false,
            ptp_usable: false,
            stream_clock_why: None,
            grandmaster_changed: false,
            failed: None,
            no_room: None,
            change_waits: false,
            misread_ms: None,
            audio_bytes: 0,
            delay_ms: None,
            counters: [0; 4],
            player: 1,
            second_path: if two.is_some() && !self.listen {
                SecondPath::Played {
                    paths: got.map(|g| {
                        if g.is_some() {
                            PathState::Active
                        } else {
                            PathState::Silent
                        }
                    }),
                }
            } else {
                SecondPath::None
            },
            look,
        };
        let (m, x) = self.t();
        lock(&self.core).report(m, x, self.id, r);
        self.act();
    }
    /// Runs `ms`: how long each unit was played, and when it was first.
    fn run(&mut self, ms: u64) -> Vec<(u64, Option<u64>)> {
        let mut out = vec![(0, None); self.units.len()];
        let t0 = self.now;
        while self.now < t0 + ms {
            self.step();
            if let Some(i) = self.plays {
                out[i].0 += 100;
                out[i].1.get_or_insert(self.now - t0);
            }
        }
        out
    }
    fn unit(&mut self, name: usize, g: usize, origin: u8, from: u8, on: bool) -> usize {
        let i = self.units.len();
        self.units.push(U {
            name,
            group: g,
            origin,
            from,
            session: 100 + i as u64,
            on,
            told: true,
            period: 10_000,
            next: self.now + 200,
            since: i as u64,
            twice: false,
            down: [false; 2],
            own2: false,
        });
        i
    }
    fn alerts(&self) -> String {
        let c = lock(&self.core);
        c.health()
            .alerts()
            .iter()
            .filter(|a| a.endpoint == self.id)
            .map(|a| a.kind.number().to_string())
            .collect::<Vec<_>>()
            .join(",")
    }
    fn fine(&self) -> Option<Fine> {
        lock(&self.core).state(self.id).map(|s| s.fine)
    }
}

const EVENTS: [&str; 10] = [
    "other, withdrawn",
    "other away, withdrawn",
    "other, pulled",
    "renamed same session",
    "renamed new session",
    "spare elsewhere",
    "silent 60 s, back",
    "new session, same",
    "new address (DHCP)",
    "never announced",
];

/// One cell: the entry this way, the event, with the engine started again before (1), after (2)
/// the event or not (0). Returns (ms of a wrong unit once told of, ms to the right one, alerts).
fn cell_of(
    way: Way,
    event: usize,
    again: u8,
    away: bool,
    two: bool,
) -> (u64, Option<u64>, String, Vec<String>) {
    let mut w = W::new(&format!("{way:?}-{event}-{again}-{away}-{two}"));
    let a = w.unit(0, 0, 11, if away { 21 } else { 11 }, true);
    w.units[a].twice = two;
    if event == 9 {
        w.units[a].told = false;
    }
    let u = w.units[a].clone();
    if way.first() {
        w.enter(way, &u, two);
        w.run(1_000);
        w.units[a].next = w.now + 3_000;
        w.run(15_000);
    } else {
        w.run(5_000);
        w.enter(way, &u, two);
        w.run(15_000);
    }
    if again == 1 {
        w.restart();
        w.run(15_000);
    }
    let k = w.units[a].key();
    let mut right = None;
    match event {
        0..=2 => {
            w.units[a].on = false;
            if event != 2 {
                w.forget(&k);
            }
            let o = w.unit(1, 0, 12, if event == 1 { 22 } else { 12 }, true);
            w.units[o].twice = two;
        }
        3 | 4 => {
            w.units[a].name = 1;
            w.units[a].next = w.now;
            if event == 4 {
                w.forget(&k);
                w.units[a].session += 50;
            }
        }
        5 => {
            w.units[a].on = false;
            w.forget(&k);
            w.run(5_000);
            right = Some(w.unit(0, 1, 13, 13, true));
        }
        6 => {
            w.units[a].on = false;
            w.run(60_000);
            w.units[a].on = true;
            w.units[a].next = w.now + 5_000;
            right = Some(a);
        }
        7 => {
            w.units[a].on = false;
            w.run(5_000);
            w.units[a].on = true;
            w.units[a].session += 50;
            w.units[a].next = w.now + 300;
            right = Some(a);
        }
        8 => {
            w.units[a].on = false;
            w.run(5_000);
            w.units[a].on = true;
            w.units[a].from += 60;
            if !away {
                w.units[a].origin += 60;
            }
            w.units[a].next = w.now + 300;
            right = Some(a);
        }
        _ => right = Some(a),
    }
    if again == 2 {
        w.run(3_000);
        w.restart();
    }
    w.run(1_000);
    let got = w.run(60_000);
    let wrong: u64 = got
        .iter()
        .enumerate()
        .filter(|(i, _)| w.units[*i].name != 0)
        .map(|(_, g)| g.0)
        .sum();
    let r = right.map(|i| got[i].1.unwrap_or(u64::MAX));
    let alerts = format!("{} {:?}", w.alerts(), w.fine().unwrap_or(Fine::Disabled));
    (wrong, r, alerts, std::mem::take(&mut w.log))
}

#[test]
fn no_entry_that_goes_by_its_name_plays_another_device() {
    let mut bad = Vec::new();
    for two in [false, true] {
        for away in [false, true] {
            for again in 0..3u8 {
                println!(
                    "\n== two paths {two}, its sender away {away}, engine again {}",
                    ["no", "before", "after"][again as usize]
                );
                for way in WAYS {
                    let mut row = format!("{way:?}")
                        .chars()
                        .chain(std::iter::repeat(' '))
                        .take(16)
                        .collect::<String>();
                    for (event, what) in EVENTS.iter().enumerate() {
                        let (wrong, right, alerts, log) = cell_of(way, event, again, away, two);
                        let late = right.is_some_and(|r| r > 5_000);
                        let is_bad = (wrong > 0 && !way.by_address()) || late;
                        row += &match right {
                            Some(u64::MAX) => " NEVER".to_string(),
                            Some(r) => format!(" r{:<5}", r),
                            None => {
                                if wrong > 0 {
                                    format!(" W{:<5}", wrong)
                                } else {
                                    " ok    ".into()
                                }
                            }
                        };
                        if is_bad {
                            bad.push((format!("{way:?} / {} / again {again} / away {away} / two {two}: wrong {wrong} right {right:?} alerts {alerts}", what), log));
                        }
                    }
                    println!("{row}");
                }
            }
        }
    }
    println!("\ncolumns: {EVENTS:?}\n{} bad cells", bad.len());
    let mut seen = std::collections::BTreeSet::new();
    for (what, log) in &bad {
        println!("BAD {what}");
        let k = what.split(" / ").take(2).collect::<Vec<_>>().join("/");
        if seen.len() < 8 && seen.insert(k) {
            println!("{}", log.join("\n"));
        }
    }
    // Late ones are printed only: a name alone never announced has nothing to play, and a new
    // address no announcement gives waits 35 s.
    let wrong = bad
        .iter()
        .filter(|(what, _)| !what.contains(": wrong 0 "))
        .count();
    assert_eq!(
        wrong, 0,
        "cells in which an entry that goes by name played another device"
    );
}

/// The PM's ruling of 12-23 for an entry made with an SDP before its name is announced: it goes by
/// name from the first announcement of that name that is evidently its stream (the SDP's origin and
/// session; or its group, whatever the origin and session), and by address until then.
#[test]
fn an_entry_made_with_an_sdp_goes_by_its_name_once_it_is_announced_there() {
    // (what, the announcement: origin, session, group; goes by name)
    let cases: [(&str, u8, u64, usize, bool); 8] = [
        ("same origin and session", 11, 100, 0, true),
        ("same group and origin, new session", 11, 777, 0, true),
        ("same origin and session, another group", 11, 100, 1, true),
        ("same origin, new session, another group", 11, 777, 1, false),
        ("another origin, another group", 13, 555, 1, false),
        (
            "another origin and group, the same session number",
            13,
            100,
            1,
            false,
        ),
        (
            "another computer announces it, the same group",
            13,
            555,
            0,
            true,
        ),
        ("a spare in its place, the same group", 14, 556, 0, true),
    ];
    let mut bad = 0;
    for (what, origin, session, g, by_name) in cases {
        for again in 0..3u8 {
            for two in [false, true] {
                let mut w = W::new(&format!("sdp-{origin}-{session}-{g}-{again}-{two}"));
                // Its own unit sends all along and says nothing.
                let a = w.unit(0, 0, 11, 11, true);
                (w.units[a].told, w.units[a].twice) = (false, two);
                let u = w.units[a].clone();
                w.enter(SdpFirst, &u, two);
                let before = w.run(5_000)[a].0;
                if again == 1 {
                    w.restart();
                    w.run(3_000);
                }
                // The announcement. Where it is another device's, that one sends too.
                let b = w.unit(0, g, origin, origin, false);
                (w.units[b].session, w.units[b].twice) = (session, two);
                let its = by_name;
                let spare = origin == 14;
                if spare {
                    w.units[a].on = false;
                    (w.units[b].on, w.units[b].next) = (true, w.now + 200);
                } else if origin == 13 && its {
                    // Its unit sends on; the other computer only announces.
                    (w.units[a].origin, w.units[a].session) = (origin, session);
                    (w.units[a].told, w.units[a].next) = (true, w.now + 200);
                } else if its {
                    w.units[a].on = g == 0;
                    w.units[b].on = g != 0;
                    let (own, twin) = (w.units[b].clone(), if g == 0 { a } else { b });
                    (
                        w.units[twin].session,
                        w.units[twin].told,
                        w.units[twin].next,
                    ) = (own.session, true, w.now + 200);
                } else {
                    (w.units[b].on, w.units[b].next) = (true, w.now + 200);
                }
                let own = if its && (g != 0 || spare) { b } else { a };
                let t = w.run(10_000);
                // Another group's announcement of the name takes nothing over.
                let kept = t[own].0;
                if again == 2 {
                    w.restart();
                    w.run(5_000);
                }
                // Now its own goes, and another name has the address it is played from.
                let k = w.units[own].key();
                w.units[own].on = false;
                w.forget(&k);
                let o = w.unit(1, w.units[own].group, 12, 12, true);
                w.units[o].twice = two;
                w.run(1_000);
                let other = w.run(40_000)[o].0;
                let ok = match by_name {
                    true => {
                        before >= 4_000
                            && kept >= if g != 0 || spare { 6_000 } else { 9_000 }
                            && other == 0
                    }
                    false => before >= 4_000 && kept >= 9_900 && other > 0,
                };
                bad += usize::from(!ok);
                println!("{} {what} / again {again} / two {two}: before {before} of 5000, its own then {kept} of 10000, the other name after {other} of 40000; alerts {} follow {:?}",
                    if ok { "ok  " } else { "BAD " }, w.alerts(), lock(&w.core).patch().get(w.id).and_then(|s| s.follow));
                if !ok && again == 0 && !two {
                    println!("{}", w.log.join("\n"));
                }
            }
        }
    }
    println!("made with an SDP: {bad} bad");
    assert_eq!(bad, 0);
}

/// The PM's ruling of 12-23: an entry that stays by its address, silent while its name is
/// announced on another group, says so and where (in its state or an alert, by that group's
/// address), and a person who routes it again plays that stream.
#[test]
fn a_name_announced_elsewhere_is_said_and_followed_when_routed_again() {
    let mut bad = 0;
    for (what, origin, session) in [
        ("the same origin, a new session", 11, 777),
        ("another origin", 13, 555),
    ] {
        for again in [false, true] {
            let mut w = W::new(&format!("else-{origin}-{again}"));
            let a = w.unit(0, 0, 11, 11, true);
            w.units[a].told = false;
            let u = w.units[a].clone();
            w.enter(SdpFirst, &u, false);
            w.run(5_000);
            w.units[a].on = false;
            let b = w.unit(0, 1, origin, origin, true);
            w.units[b].session = session;
            w.run(5_000);
            if again {
                w.restart();
            }
            let taken = w.run(40_000)[b].0;
            let there = group(1, false).to_string();
            let said = {
                let c = lock(&w.core);
                let alert = c
                    .health()
                    .alerts()
                    .iter()
                    .any(|a| a.endpoint == w.id && a.text.contains(&there));
                alert || format!("{:?}", c.state(w.id)).contains(&there)
            };
            w.change(Change::SetSource {
                id: EndpointId(w.id),
                stream: StreamRef {
                    name: "Pulpit".into(),
                    identity: None,
                    sdp: None,
                },
            });
            let after = w.run(10_000)[b];
            let ok = taken == 0 && said && after.0 >= 7_000;
            bad += usize::from(!ok);
            println!("{} {what} / engine again {again}: taken over {taken} ms, says {there}: {said}, routed again plays {} of 10000", if ok { "ok  " } else { "BAD " }, after.0);
        }
    }
    println!("announced elsewhere: {bad} bad");
    assert_eq!(bad, 0);
}

/// How long a sender has played counts for one stream: routed to another that the same device
/// sends, the wait for another unit's announcement starts anew.
#[test]
fn the_wait_for_an_announcement_starts_anew_for_another_stream() {
    let mut w = W::new("anew");
    // One device sends both; its Drums are announced, by a computer.
    let drums = w.unit(2, 0, 200, 11, true);
    // Pulpit is announced and silent; what the device sends there is Dressing, announced late.
    let pulpit = w.unit(0, 1, 201, 12, true);
    let dressing = w.unit(1, 1, 13, 11, true);
    w.units[dressing].told = false;
    w.run(3_000);
    w.units[pulpit].on = false;
    let u = w.units[drums].clone();
    w.enter(Click, &u, false);
    w.run(60_000);
    let id = EndpointId(w.id);
    w.change(Change::SetSource {
        id,
        stream: StreamRef {
            name: "Pulpit".into(),
            identity: None,
            sdp: None,
        },
    });
    w.run(3_000);
    w.change(Change::SetEnabled { id, on: false });
    w.run(1_000);
    w.change(Change::SetEnabled { id, on: true });
    w.run(5_000);
    w.units[dressing].told = true;
    w.units[dressing].next = w.now + 100;
    w.run(3_000);
    let r = w.run(20_000);
    assert_eq!(r[dressing].0, 0, "{}", w.log.join("\n"));
}

/// Another sender in the place of the one known, played after the wait: alert 24 says so for as
/// long as it plays, and after the engine started again.
#[test]
fn whoever_plays_in_the_place_of_the_one_known_has_an_alert_all_the_while() {
    for (what, stands, new_address) in [
        ("a stranger, the old announcement stands", true, false),
        ("a stranger, the old one withdrawn", false, false),
        ("the same unit from a new address", true, true),
    ] {
        let mut w = W::new(&format!("told{}", what.len()));
        let a = w.unit(0, 0, 11, if new_address { 21 } else { 11 }, true);
        w.run(3_000);
        let u = w.units[a].clone();
        w.enter(Click, &u, false);
        w.run(120_000);
        if new_address {
            // No announcement gives its address: a person says that it is the one.
            w.change(Change::SetSource {
                id: EndpointId(w.id),
                stream: StreamRef {
                    name: "Pulpit".into(),
                    identity: None,
                    sdp: None,
                },
            });
            w.run(1_000);
        }
        assert_eq!(w.alerts(), "", "{what}");
        w.units[a].on = false;
        w.units[a].told = new_address;
        if !stands {
            let k = w.units[a].key();
            w.forget(&k);
        }
        w.run(5_000);
        if new_address {
            (w.units[a].from, w.units[a].on) = (22, true);
        } else {
            let b = w.unit(1, 0, 12, 22, true);
            w.units[b].told = false;
        }
        for again in [false, true] {
            if again {
                w.restart();
            }
            let (mut plays, mut said) = (0, 0);
            for _ in 0..6_000 {
                w.step();
                plays += u32::from(w.plays.is_some());
                said += u32::from(w.plays.is_some() && w.alerts().contains("24"));
            }
            assert!(plays > 5_000, "{what}, again {again}: plays {plays}");
            assert_eq!(plays, said, "{what}, again {again}\n{}", w.log.join("\n"));
        }
        // It stops: nothing plays, and the alert for who plays is over. A person's word ends it.
        let last = w.units.len() - 1;
        w.units[last].on = false;
        w.run(5_000);
        w.units[last].on = true;
        w.run(60_000);
        w.change(Change::SetSource {
            id: EndpointId(w.id),
            stream: StreamRef {
                name: "Pulpit".into(),
                identity: None,
                sdp: None,
            },
        });
        w.run(60_000);
        assert!(w.plays.is_some(), "{what}");
        assert_eq!(w.alerts(), "", "{what}: accepted");
    }
}

/// A person's word is for what played when it was given: not for another device played later.
#[test]
fn a_person_accepts_what_plays_and_not_whoever_is_next() {
    let mut w = W::new("word");
    let a = w.unit(0, 0, 11, 11, true);
    let other = w.unit(1, 0, 12, 12, false);
    w.run(3_000);
    let u = w.units[a].clone();
    w.enter(Click, &u, false);
    w.run(40_000);
    // Another name comes to its address; it plays on, and a person routes it again.
    w.units[other].on = true;
    w.units[other].next = w.now;
    w.run(3_000);
    w.change(Change::SetSource {
        id: EndpointId(w.id),
        stream: StreamRef {
            name: "Pulpit".into(),
            identity: None,
            sdp: None,
        },
    });
    w.run(3_000);
    assert!(w.plays == Some(a));
    // Both go, and a spare that no announcement gives has the name elsewhere.
    for i in [a, other] {
        w.units[i].on = false;
        let k = w.units[i].key();
        w.forget(&k);
    }
    let spare = w.unit(0, 1, 13, 23, true);
    let r = w.run(60_000);
    assert!(r[spare].0 > 40_000, "{}", w.log.join("\n"));
    assert!(w.alerts().contains("24"), "{}", w.log.join("\n"));
}

/// What was learned in the second before a stop is in the patch file.
#[test]
fn a_stop_loses_nothing_learned() {
    let mut w = W::new("stop");
    let a = w.unit(0, 0, 11, 11, true);
    let u = w.units[a].clone();
    w.enter(NameFirst, &u, false);
    let identity = |w: &W| lock(&w.core).patch().get(w.id).unwrap().identity.clone();
    while identity(&w).is_none() {
        w.step();
        assert!(w.now < 5_000);
    }
    let was = identity(&w);
    w.restart();
    assert_eq!(identity(&w), was);
}

/// With nothing known, a stranger under a standing announcement plays, and is never learned: the
/// one announced plays as soon as it sends, beside it or after a gap, and after the engine
/// started again.
#[test]
fn a_stranger_is_never_learned_by_the_time_it_plays() {
    for (again, gap) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut w = W::new(&format!("learned{again}{gap}"));
        let a = w.unit(0, 0, 11, 11, true);
        w.run(1_000);
        w.units[a].on = false;
        let b = w.unit(1, 0, 12, 22, true);
        w.units[b].told = false;
        let u = w.units[a].clone();
        w.enter(Click, &u, false);
        w.run(120_000);
        assert_eq!(w.plays, Some(b));
        let identity = |w: &W| lock(&w.core).patch().get(w.id).unwrap().identity.clone();
        assert_eq!(identity(&w), None);
        if again {
            w.restart();
            w.run(5_000);
        }
        if gap {
            w.units[b].on = false;
            w.run(5_000);
            w.units[b].on = true;
            w.run(60_000);
        }
        (w.units[a].on, w.units[a].next) = (true, w.now);
        w.run(3_000);
        assert_eq!(w.plays, Some(a), "{again} {gap}: {}", w.log.join("\n"));
        w.run(3_000);
        assert_eq!(w.alerts(), "", "{again} {gap}");
        assert!(identity(&w).is_some_and(|i| i.contains("by=announcement")));
    }
}

/// Of a stream nothing is known of, sent from another address than its announcement gives, alert
/// 24 is up only until its name is announced: whether that comes before its audio or after makes
/// no difference.
#[test]
fn a_first_sender_has_no_alert_once_its_name_is_announced() {
    let mut w = W::new("late");
    let a = w.unit(0, 0, 11, 21, true);
    w.run(1_000);
    let u = w.units[a].clone();
    w.enter(Click, &u, false);
    w.run(20_000);
    assert_eq!(w.alerts(), "");
    w.units[a].next = w.now + 15_000;
    w.restart();
    w.units[a].next = w.now + 15_000;
    w.run(10_000);
    assert_eq!((w.plays, w.alerts().as_str()), (Some(a), "24"));
    w.run(10_000);
    assert_eq!((w.plays, w.alerts().as_str()), (Some(a), ""));
}

/// Another device alone on the second path, played by a person's word and given by no announcement:
/// the one announced as itself on the first path takes its place back as soon as it sends.
/// (The random networks' seed 361002232.) One that its own announcement gives plays on.
#[test]
fn the_one_announced_as_itself_takes_its_place_back_from_the_second_path() {
    for given in [false, true] {
        let mut w = W::new(&format!("second-alone-{given}"));
        // The other device sends two streams, both announced by a computer for it.
        let other = w.unit(0, 0, 12, 11, true);
        w.units[other].twice = true;
        let shares = w.unit(1, 1, 12, 11, true);
        let its = w.unit(0, 1, 15, 15, true);
        for (i, next) in [(other, 3_700), (shares, 1_600), (its, 3_000)] {
            (w.units[i].next, w.units[i].period) = (next, 30_000);
        }
        let u = w.units[other].clone();
        // The second path is where that device sends its own.
        w.enter(NameFirst, &u, true);
        w.run(16_600);
        // Another name is announced at its address before its own: in dispute.
        w.restart();
        for (i, next) in [(other, 300), (shares, 400), (its, 600)] {
            w.units[i].next = w.now + next;
        }
        w.run(60_000);
        assert_eq!(w.plays, Some(its), "{given}: {}", w.log.join("\n"));
        w.units[its].on = false;
        w.units[shares].on = false;
        let k = w.units[shares].key();
        w.forget(&k);
        w.run(10_000);
        w.change(Change::SetSource {
            id: EndpointId(w.id),
            stream: StreamRef {
                name: "Pulpit".into(),
                identity: None,
                sdp: None,
            },
        });
        w.run(60_000);
        assert_eq!(w.plays, Some(other), "{given}: {}", w.log.join("\n"));
        if given {
            // It announces the name itself.
            (w.units[other].origin, w.units[other].next) = (11, w.now + 100);
            w.run(2_000);
        } else {
            // Renamed, and that is never announced.
            (w.units[other].name, w.units[other].told) = (2, false);
        }
        (w.units[its].on, w.units[its].next) = (true, w.now + 10_000);
        w.run(3_000);
        let right = if given { other } else { its };
        assert_eq!(w.plays, Some(right), "{given}: {}", w.log.join("\n"));
        w.run(60_000);
        assert_eq!(w.plays, Some(right), "{given}: {}", w.log.join("\n"));
        assert_eq!(w.alerts(), "", "{given}: {}", w.log.join("\n"));
    }
}

/// The right device with its first port down, and one of its name that comes on the first path: the
/// one known plays on where the session was made on the second path alone, and where the other took
/// its place it is back once that one is gone, as on one path.
#[test]
fn the_unit_known_is_played_on_the_second_path_and_again_once_another_is_gone() {
    let mut bad = Vec::new();
    for (n, how) in ["made before", "engine again", "off and on"]
        .iter()
        .enumerate()
    {
        for yes in ["no", "before", "alone"] {
            for ports in [false, true] {
                for told in [false, true] {
                    let what = format!("{how}, yes {yes}, two addresses {ports}, told {told}");
                    let mut w = W::new(&format!("known{n}{yes}{ports}{told}"));
                    let d = w.unit(0, 0, 11, 11, true);
                    w.units[d].twice = true;
                    w.units[d].own2 = ports;
                    let x = w.unit(0, 0, 12, 12, false);
                    w.run(1_000);
                    let u = w.units[d].clone();
                    w.enter(Click, &u, true);
                    w.run(60_000);
                    let id = EndpointId(w.id);
                    let route = |w: &mut W| {
                        let stream = StreamRef {
                            name: "Pulpit".into(),
                            identity: None,
                            sdp: None,
                        };
                        w.change(Change::SetSource { id, stream });
                        w.run(10_000);
                    };
                    if yes == "before" {
                        route(&mut w);
                    }
                    w.units[d].down[0] = true;
                    w.run(5_000);
                    match n {
                        1 => w.restart(),
                        2 => {
                            w.change(Change::SetEnabled { id, on: false });
                            w.run(3_000);
                            w.change(Change::SetEnabled { id, on: true });
                        }
                        _ => {}
                    }
                    w.run(60_000);
                    if !told {
                        w.units[d].told = false;
                        w.run(320_000);
                    }
                    if yes == "alone" {
                        route(&mut w);
                    }
                    let plays = w.plays == Some(d) && w.alerts().is_empty();
                    (w.units[x].on, w.units[x].next) = (true, w.now + 200);
                    let with = w.run(60_000);
                    w.units[x].on = false;
                    let after = w.run(400_000);
                    let kept = with[d].0 >= 59_000;
                    let back = after[d].1.is_some_and(|t| t <= 5_000) && after[d].0 >= 395_000;
                    let ok = plays && back && (kept || yes != "alone");
                    let line = format!(
                        "{what}: before {plays}; beside the other {} of 60000; then {} of 400000, first {:?}; alerts [{}]",
                        with[d].0, after[d].0, after[d].1, w.alerts()
                    );
                    println!("{} {line}", if ok { "ok " } else { "BAD" });
                    if !ok {
                        bad.push(format!("{line}\n{}", w.log.join("\n")));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} bad, the first:\n{}", bad.len(), bad[0]);
}

/// Looked for on the second path by its address, the unit known is never another device: not one
/// that was played there in its place, nor the host that announces it for it, nor one of which
/// nothing is known. After the engine starts again, too.
#[test]
fn nobody_else_is_taken_for_the_unit_known_on_the_second_path() {
    let mut bad = Vec::new();
    for who in ["played in its place", "its announcer", "a stranger"] {
        for ports in [false, true] {
            for shared in [false, true] {
                for again in [false, true] {
                    let what =
                        format!("{who}, two addresses {ports}, shared {shared}, again {again}");
                    let mut w = W::new(&format!("else{who}{ports}{shared}{again}"));
                    let origin = if who == "its announcer" { 200 } else { 11 };
                    let d = w.unit(0, 0, origin, 11, true);
                    let x = w.unit(0, 0, 12, 12, false);
                    // Another stream at the first path's address: there nobody new is learned.
                    let v = w.unit(1, 0, 13, 13, false);
                    for i in [d, x] {
                        (w.units[i].twice, w.units[i].own2) = (true, ports);
                    }
                    w.run(1_000);
                    let u = w.units[d].clone();
                    w.enter(Click, &u, true);
                    w.run(60_000);
                    let id = EndpointId(w.id);
                    let stream = StreamRef {
                        name: "Pulpit".into(),
                        identity: None,
                        sdp: None,
                    };
                    w.change(Change::SetSource { id, stream });
                    w.run(10_000);
                    assert_eq!(w.plays, Some(d), "{what}");
                    if shared {
                        (w.units[v].on, w.units[v].next) = (true, w.now + 100);
                        w.run(5_000);
                    }
                    w.units[d].on = false;
                    if who == "played in its place" {
                        // On both, then alone on the second, given by its announcement; then not.
                        (w.units[x].on, w.units[x].next) = (true, w.now + 100);
                        w.run(60_000);
                        w.units[x].down = [true, false];
                        w.run(60_000);
                        w.units[x].on = false;
                        let k = w.units[x].key();
                        w.forget(&k);
                        // The one known is back, by the first path alone.
                        (w.units[d].on, w.units[d].twice) = (true, false);
                        w.run(60_000);
                        w.units[d].on = false;
                    }
                    let k = w.units[d].key();
                    w.forget(&k);
                    if shared {
                        w.units[v].on = false;
                        let k = w.units[v].key();
                        w.forget(&k);
                    }
                    w.run(5_000);
                    if again {
                        w.restart();
                    }
                    let from = if who == "its announcer" { 200 } else { 12 };
                    let s = &mut w.units[x];
                    (s.on, s.told, s.from, s.origin) = (true, false, from, from);
                    s.down = [true, false];
                    let played = w.run(30_000)[x].0;
                    if played > 0 {
                        bad.push(format!("{what}: played {played} ms\n{}", w.log.join("\n")));
                    }
                }
            }
        }
    }
    let first = bad.first().map_or("", |b| b);
    let all: Vec<&str> = bad.iter().filter_map(|b| b.lines().next()).collect();
    assert!(bad.is_empty(), "{all:#?}, the first:\n{first}");
}

/// On the second path alone, by the address of its second port, which no announcement gives: with
/// another name announced there the unit known plays on, one renamed is silent within a second,
/// and so is one of which nothing is known; and why is said.
#[test]
fn another_name_on_the_second_path_alone_silences_whom_nothing_tells() {
    for (n, (known, renamed)) in [(true, false), (true, true), (false, false), (false, true)]
        .into_iter()
        .enumerate()
    {
        for (again, origin) in [(false, 11), (true, 11), (false, 200), (true, 200)] {
            let what = format!("known {known}, renamed {renamed}, again {again}, by {origin}");
            let mut w = W::new(&format!("name{n}{again}{origin}"));
            let d = w.unit(0, 0, origin, 11, true);
            let v = w.unit(1, 0, 13, 13, false);
            for i in [d, v] {
                (w.units[i].twice, w.units[i].own2) = (true, true);
            }
            if !known {
                w.units[d].down = [true, false];
            }
            w.run(1_000);
            let u = w.units[d].clone();
            w.enter(Click, &u, true);
            w.run(60_000);
            if known && origin != 11 {
                // Its announcer is another host: a person says that it is the one.
                let stream = StreamRef {
                    name: "Pulpit".into(),
                    identity: None,
                    sdp: None,
                };
                let id = EndpointId(w.id);
                w.change(Change::SetSource { id, stream });
                w.run(10_000);
            }
            w.units[d].down = [true, false];
            w.run(5_000);
            if again {
                w.restart();
                w.run(5_000);
            }
            assert_eq!(w.plays, Some(d), "{what}: {}", w.log.join("\n"));
            let named = if renamed { d } else { v };
            w.units[named].name = 1;
            (w.units[named].on, w.units[named].next) = (true, w.now + 100);
            w.run(1_500);
            let played = w.run(30_000)[d].0;
            let want = if known && !renamed { 30_000 } else { 0 };
            assert_eq!(played, want, "{what}: {}", w.log.join("\n"));
            let state = lock(&w.core).state(w.id).cloned().unwrap();
            let said = state.taken.is_some() || state.stranger.is_some();
            assert!(want > 0 || said, "{what}: {state:?}");
        }
    }
}

/// What a person accepted once is not asked again: with nothing announced, whoever was known
/// before, over gaps and engine starts, with no wait.
#[test]
fn what_a_person_accepted_stays_accepted() {
    for known_before in [false, true] {
        for two in [false, true] {
            let mut w = W::new(&format!("accepted{known_before}{two}"));
            let a = w.unit(0, 0, 11, 11, known_before);
            w.units[a].twice = two;
            w.run(1_000);
            let u = w.units[a].clone();
            w.enter(if known_before { Click } else { NmosSdp }, &u, false);
            w.run(20_000);
            w.units[a].on = false;
            let k = w.units[a].key();
            w.forget(&k);
            let b = w.unit(1, 0, 12, 22, true);
            w.units[b].told = false;
            w.run(60_000);
            assert_eq!((w.plays, w.alerts().contains("24")), (Some(b), true));
            w.change(Change::SetSource {
                id: EndpointId(w.id),
                stream: StreamRef {
                    name: "Pulpit".into(),
                    identity: None,
                    sdp: None,
                },
            });
            w.run(5_000);
            for how in ["on", "gap", "engine again", "engine again in a gap"] {
                if how.contains("gap") {
                    w.units[b].on = false;
                    w.run(600_000);
                }
                if how.contains("engine") {
                    w.restart();
                }
                w.units[b].on = true;
                let first = w.run(60_000)[b].1;
                assert!(first.is_some_and(|t| t <= 1_000), "{how}: {first:?}");
                assert_eq!(w.alerts(), "", "{how}\n{}", w.log.join("\n"));
            }
        }
    }
}

/// A person routes a silent entry: what was known of its unit is gone from the patch file too.
#[test]
fn an_engine_started_again_does_not_know_what_a_person_made_it_forget() {
    let mut w = W::new("forgets");
    let a = w.unit(0, 0, 11, 11, true);
    w.run(3_000);
    let u = w.units[a].clone();
    w.enter(Click, &u, false);
    w.run(40_000);
    let identity = |w: &W| lock(&w.core).patch().get(w.id).unwrap().identity.clone();
    assert!(identity(&w).is_some());
    w.units[a].on = false;
    w.run(5_000);
    w.change(Change::SetSource {
        id: EndpointId(w.id),
        stream: StreamRef {
            name: "Pulpit".into(),
            identity: None,
            sdp: None,
        },
    });
    w.run(3_000);
    w.restart();
    assert_eq!(identity(&w), None);
}

/// A dispute ends: the unit known before, back at the address it had, with its name alone
/// announced, is known again once it has played for as long as another's announcement may take.
#[test]
fn a_dispute_ends_for_the_unit_known_before() {
    let mut w = W::new("ends");
    let a = w.unit(0, 0, 11, 21, true);
    let o = w.unit(1, 0, 12, 12, false);
    w.run(3_000);
    let u = w.units[a].clone();
    w.enter(Click, &u, false);
    w.run(60_000);
    // No announcement gives its address: a person says that it is the one.
    w.change(Change::SetSource {
        id: EndpointId(w.id),
        stream: StreamRef {
            name: "Pulpit".into(),
            identity: None,
            sdp: None,
        },
    });
    w.run(1_000);
    w.units[a].on = false;
    w.run(4_000);
    w.units[o].on = true;
    w.units[o].next = w.now;
    w.run(4_000);
    w.units[a].on = true;
    assert_eq!(w.run(10_000)[a].0, 0, "both announced");
    w.units[o].on = false;
    let k = w.units[o].key();
    w.forget(&k);
    w.run(80_000);
    assert!(w.plays.is_some());
    assert_eq!(w.alerts(), "", "{}", w.log.join("\n"));
    for how in ["again", "off and on"] {
        if how == "again" {
            w.restart();
        } else {
            let id = EndpointId(w.id);
            w.change(Change::SetEnabled { id, on: false });
            w.run(10_000);
            w.change(Change::SetEnabled { id, on: true });
        }
        let first = w.run(10_000)[a].1;
        assert!(first.is_some_and(|t| t <= 1_000), "{how}: {first:?}");
    }
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }
    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

#[derive(Default)]
struct Tally(BTreeMap<String, (u64, u64, u64, u64, String, u64)>);
impl Tally {
    fn add(&mut self, class: String, ms: u64, seed: u64, at: u64, log: &[String], end: &str) {
        // RV_EACH: every network of a class, not the longest alone.
        if std::env::var_os("RV_EACH").is_some() && self.0.get(&class).is_none_or(|e| e.5 != seed) {
            println!("EACH {seed} at {at}: {class}");
        }
        let e = self.0.entry(class).or_default();
        e.0 += 1;
        e.5 = seed;
        if ms > e.1 {
            let lines = std::env::var("RV_LOG").ok().and_then(|v| v.parse().ok());
            let lines = lines.unwrap_or(40);
            let mut l: Vec<String> = log.iter().rev().take(lines).rev().cloned().collect();
            l.push(end.into());
            (e.1, e.2, e.3, e.4) = (ms, seed, at, l.join("\n"));
        }
    }
}

/// A class of fault, and since when.
type Since = Option<(String, u64)>;

/// The first port of the one that plays goes down, the session is made anew, its announcement goes,
/// a person routes it again, another of the name comes on the first path, and goes, or the port is
/// back: in this order or nearly, any of them left out. Returns when each is due.
fn ports_down(g: &mut Rng, now: u64) -> Vec<(u64, u8)> {
    let mut at = now;
    let mut plan = Vec::new();
    for step in 0..6 {
        at += [100, 3_000, 20_000, 60_000][g.below(4) as usize];
        if !g.one_in(8) {
            plan.push((at, step));
        }
    }
    if g.one_in(4) && plan.len() > 2 {
        (plan[1].1, plan[2].1) = (plan[2].1, plan[1].1);
    }
    plan
}

/// One step of that. `new`: an address nobody has had.
/// `twins`: units 0 and 1 are one device, whose two streams never go to one group.
fn port_step(w: &mut W, g: &mut Rng, step: u8, new: u8, session: &mut u64, twins: bool) {
    let it = w.plays.unwrap_or(0);
    let others = |i: &usize| *i != it && w.units[*i].group == w.units[it].group;
    let own = |i: &usize| twins && *i < 2 && it < 2;
    let other = (0..4).find(|i| others(i) && !own(i));
    let other = other.unwrap_or(if own(&((it + 1) % 4)) {
        2
    } else {
        (it + 1) % 4
    });
    w.note(format!("PORTS step {step}: plays {it}, other {other}"));
    let id = EndpointId(w.id);
    match step {
        0 => {
            if w.units[it].twice {
                w.units[it].down = [true, false];
                w.units[other].on = false;
            }
        }
        1 => match g.below(3) {
            0 => w.restart(),
            1 => {
                w.yes = None;
                w.change(Change::SetEnabled { id, on: false });
                w.run(3_000);
                w.change(Change::SetEnabled { id, on: true });
            }
            _ => {
                w.yes = None;
                let (a, b) = w.t();
                let id = w.id;
                lock(&w.core).set_again(a, b, id);
                w.act();
            }
        },
        2 => {
            let k = w.units[it].key();
            w.units[it].told = false;
            if g.one_in(3) {
                w.units[it].name = 1 + g.below(2) as usize;
            }
            w.forget(&k);
        }
        3 if g.one_in(2) => {
            w.note("PERSON routes it again".into());
            let asked = w.asked();
            w.answered.extend(asked);
            w.confirmed.clear();
            w.vouched = w.plays.map(|i| w.units[i].from).into_iter().collect();
            w.word = true;
            w.says_yes();
            w.change(Change::SetSource {
                id,
                stream: StreamRef {
                    name: "Pulpit".into(),
                    identity: None,
                    sdp: None,
                },
            });
        }
        4 => {
            *session += 1;
            let next = w.now + [100, 10_000, 30_000][g.below(3) as usize];
            let place = w.units[it].group;
            let v = &mut w.units[other];
            (v.name, v.group, v.on, v.told) = (0, place, true, true);
            (v.down, v.session, v.next) = ([false; 2], *session, next);
            if v.origin != v.from || g.one_in(2) {
                (v.origin, v.from) = (new, new);
            }
            if twins && other < 2 {
                let (origin, from) = (v.origin, v.from);
                let t = &mut w.units[1 - other];
                (t.origin, t.from) = (origin, from);
                if t.group == place {
                    (t.group, t.next) = ((place + 1) % 3, next);
                }
            }
        }
        5 => match g.below(3) {
            0 => w.units[other].on = false,
            1 => w.units[it].down = [false; 2],
            _ => {}
        },
        _ => {}
    }
}

/// One network of `secs`; the last 420 s are quiet. `ports`: with two paths, and ports that go down.
fn network(seed: u64, secs: u64, ports: bool, t: &mut Tally) {
    let mut g = Rng(seed.wrapping_mul(0xa076_1d64_78bd_642f) | 1);
    let way = WAYS[g.below(12) as usize];
    // (What the ports do is drawn apart: the other networks stay as they were, seed by seed.)
    let mut more = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let two = g.one_in(3) || ports;
    let proxy = g.one_in(4);
    let mut w = W::new(&format!("net{seed}{ports}"));
    w.ports = ports;
    let mut n = 10u8;
    let mut addr = move || {
        n = if n >= 190 { 10 } else { n + 1 };
        n
    };
    for i in 0..4 {
        let from = addr();
        let origin = if proxy {
            200
        } else if g.one_in(3) {
            addr()
        } else {
            from
        };
        let (name, gr) = if i == 0 {
            (0, 0)
        } else {
            (g.below(3) as usize, g.below(3) as usize)
        };
        let on = i == 0 || g.one_in(2);
        let u = w.unit(name, gr, origin, from, on);
        w.units[u].twice = two && g.one_in(2);
        w.units[u].period = [2_000, 30_000, 30_000, 60_000][g.below(4) as usize];
        w.units[u].next = 100 + g.below(4_000);
        if ports {
            w.units[u].twice = i == 0 || more.one_in(2);
            w.units[u].own2 = more.one_in(2);
        }
    }
    // Two streams of one device: one address sends both, to two groups.
    let twins = g.one_in(3);
    if twins {
        let (origin, from) = (w.units[0].origin, w.units[0].from);
        let v = &mut w.units[1];
        (v.origin, v.from, v.group) = (origin, from, 1);
    }
    let u = w.units[0].clone();
    if !way.first() {
        w.run(5_000);
    }
    w.enter(way, &u, two);
    let mut session = 5_000u64;
    let (mut wrong, mut mute): (Since, Since) = (None, None);
    let mut kept = None;
    let mut holds = [0; 2];
    let (mut stood, mut displaced) = (None::<usize>, 0);
    let mut lone: Option<u64> = None;
    let end = w.now + secs * 1_000;
    let mut at_last = w.now;
    let mut plan: Vec<(u64, u8)> = Vec::new();
    let (mut thrown, mut deaf) = (0u64, 0u64);
    while w.now < end {
        if ports && plan.is_empty() && w.now + 900_000 < end && more.one_in(200) {
            plan = ports_down(&mut more, w.now);
        }
        if let Some((_, step)) = plan.first().copied().filter(|(t, _)| *t <= w.now) {
            plan.remove(0);
            let new = addr();
            port_step(&mut w, &mut more, step, new, &mut session, twins);
        }
        if w.now + 420_000 < end && g.one_in(130) {
            let i = g.below(4) as usize;
            let new = addr();
            let u = w.units[i].clone();
            let k = u.key();
            let what = g.below(15);
            match what {
                0 => w.units[i].on = false,
                1 => {
                    if u.on {
                        w.units[i].on = false;
                        w.forget(&k);
                    }
                }
                2..=4 => {
                    if !u.on {
                        let v = &mut w.units[i];
                        v.on = true;
                        v.next = w.now + [100, 1_000, 10_000, 45_000][g.below(4) as usize];
                        if g.one_in(2) {
                            session += 1;
                            v.session = session;
                        }
                        if g.one_in(3) {
                            v.name = g.below(3) as usize;
                            v.group = g.below(3) as usize;
                            session += 1;
                            v.session = session;
                        }
                    }
                }
                // Two units change names, or groups, with one another.
                5 | 6 => {
                    let j = (i + 1 + g.below(3) as usize) % 4;
                    let (a, b) = (w.units[i].clone(), w.units[j].clone());
                    if what == 5 {
                        (w.units[i].name, w.units[j].name) = (b.name, a.name);
                    } else {
                        (w.units[i].group, w.units[j].group) = (b.group, a.group);
                    }
                    w.units[i].next = w.now + 100;
                    w.units[j].next = w.now + [100, 100, 8_000][g.below(3) as usize];
                }
                7 => {
                    if u.on {
                        w.units[i].name = g.below(3) as usize;
                        w.units[i].next = w.now + 100;
                        if g.one_in(2) {
                            w.forget(&k);
                            session += 1;
                            w.units[i].session = session;
                        }
                    }
                }
                8 => {
                    if u.origin != u.from {
                        w.units[i].from = new;
                    }
                }
                9 => {
                    if u.origin == u.from {
                        w.units[i].on = false;
                        (w.units[i].from, w.units[i].origin) = (new, new);
                        w.run(4_000);
                        w.units[i].on = true;
                        w.units[i].next = w.now + 300;
                    }
                }
                10 => w.units[i].told = !u.told,
                11 => w.restart(),
                // A person routes it again; turns it off and on; a controller sets it again.
                12 => {
                    let id = EndpointId(w.id);
                    w.note("PERSON routes it again".into());
                    let asked = w.asked();
                    w.answered.extend(asked);
                    w.confirmed.clear();
                    w.vouched = w.plays.map(|i| w.units[i].from).into_iter().collect();
                    w.word = true;
                    w.says_yes();
                    w.change(Change::SetSource {
                        id,
                        stream: StreamRef {
                            name: "Pulpit".into(),
                            identity: None,
                            sdp: None,
                        },
                    });
                }
                13 => {
                    let id = EndpointId(w.id);
                    w.off = w.plays.map(|i| w.units[i].group);
                    w.yes = None;
                    w.change(Change::SetEnabled { id, on: false });
                    w.run(1_000 + g.below(20_000));
                    w.change(Change::SetEnabled { id, on: true });
                    w.off = None;
                }
                _ => {
                    let (a, b) = w.t();
                    let id = w.id;
                    lock(&w.core).set_again(a, b, id);
                    w.yes = None;
                    w.note("set again".into());
                    w.act();
                }
            }
            if twins {
                // One device: one address, and never both streams at one group.
                let (from, origin) = (w.units[i.min(1)].from, w.units[i.min(1)].origin);
                for v in &mut w.units[..2] {
                    (v.from, v.origin) = (from, origin);
                }
                if w.units[0].group == w.units[1].group {
                    w.units[1].group = (w.units[0].group + 1 + g.below(2) as usize) % 3;
                    w.units[1].next = w.now + 100;
                }
            }
            if what < 11 {
                let u = &w.units[i];
                let s = format!("event {what}: unit {i} {u:?}");
                w.note(s);
            }
        }
        if w.now > at_last + 100 {
            // The event ran on by itself: nothing was looked at meanwhile.
            (wrong, mute, lone) = (None, None, None);
        }
        w.step();
        at_last = w.now;
        let identity = lock(&w.core).patch().get(w.id).unwrap().identity.clone();
        if identity != kept {
            w.note(format!("kept {identity:?}"));
            kept.clone_from(&identity);
        }
        let (state, follow, at, alerts) = {
            let c = lock(&w.core);
            let s = c.patch().get(w.id).unwrap();
            let at =
                w.at.as_ref()
                    .map(|(a, _)| a.destination)
                    .or_else(|| s.paths[0].sdp.as_deref().map(|t| info(t).destination));
            (
                c.state(w.id).cloned(),
                s.follow,
                at,
                c.health()
                    .alerts()
                    .iter()
                    .filter(|a| a.endpoint == w.id)
                    .map(|a| format!("{}: {}", a.kind.number(), a.text))
                    .collect::<Vec<_>>(),
            )
        };
        let state = state.unwrap();
        let tail = format!("   now {} follow {follow:?} state {:?} taken {:?} stranger {:?} announced_at {:?} unit {:?} confirmed {:?} alerts {alerts:?}\n   units {:#?}", w.now, state.fine, state.taken, state.stranger, state.announced_at, identity, w.confirmed, w.units.iter().map(|u| format!("{u:?}")).collect::<Vec<_>>());
        let told = |u: &U| {
            w.held
                .get(&u.key())
                .is_some_and(|(s, _)| *s == info(&u.sdp()))
        };
        let by_name = follow == Some(anyway_route_core::patch::Follow::Name);
        // Another unit, whose own announcement says so.
        let class = w.plays.filter(|i| w.units[*i].name != 0 && by_name).map(|i| {
            let u = &w.units[i];
            let first = w.held.values().any(|(s, _)| s.name == "Pulpit" && Some(s.destination) == at);
            let right = w.units.iter().any(|v| v.on && v.name == 0 && told(v) && Some(group(v.group, false)) == at);
            let person = w.log.iter().any(|l| l.contains("PERSON"));
            let alerts: Vec<&String> = alerts.iter().filter(|a| !a.starts_with("3:")).collect();
            format!("WRONG right one there too {right} | a person pressed before {person} | {} | gives its address {} | Pulpit announced there {first} | alert {:?}", w.unheard(i).unwrap_or("ANNOUNCED"), u.from == u.origin, alerts.iter().map(|a| a[..2].to_string()).collect::<Vec<_>>())
        });
        if wrong.as_ref().map(|(c, _)| c) != class.as_ref() {
            // (That the first path is back is in a report, 100 ms after what is announced there.)
            let told = |(_, s): &(String, u64)| !ports || w.now - s > 100;
            if let Some((c, s)) = wrong.take().filter(told) {
                t.add(c, w.now - s, seed, s, &w.log, &tail);
            }
            wrong = class.map(|c| (c, w.now));
        }
        // At every moment: who plays unconfirmed has an alert.
        if !by_name {
            // Until it goes by its name nobody is confirmed.
            w.confirmed.clear();
        }
        w.unsaid = if by_name && w.unsaid() {
            w.unsaid + 1
        } else {
            0
        };
        // (Of the step in which who plays changes, one half is told before the other.)
        if w.unsaid > 1 {
            t.add(
                "UNSAID: a sender not confirmed plays, no alert".into(),
                100,
                seed,
                w.now,
                &w.log,
                &tail,
            );
        }
        for (n, (what, limit, now)) in [
            // It is looked for once a second, also after the engine started again.
            (
                "PASSED OVER: the one announced as itself sends, and another plays",
                30,
                w.passed_over(),
            ),
            (
                "ASKED AGAIN: a person accepted who plays",
                2,
                w.asked_again(),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            holds[n] = if now && by_name { holds[n] + 1 } else { 0 };
            if holds[n] > limit {
                t.add(what.into(), 100, seed, w.now, &w.log, &tail);
            }
        }
        // Rule 29: whom a person was asked about and accepted plays on for as long as it sends, over
        // a start of the engine too. (Not where another name is announced there.)
        let word = at.and_then(|at| w.word(at)).filter(|_| by_name);
        let here = |s: &StreamInfo| Some(s.destination) == at;
        let another = (w.held.values()).any(|(s, _)| here(s) && s.name != "Pulpit");
        let sends = |i: &usize| {
            let u = &w.units[*i];
            u.sends(0) && Some(group(u.group, false)) == at && word == Some(host(u.from))
        };
        stood = stood.filter(|i| sends(i) && !another && state.fine != Fine::Disabled);
        if let Some(i) = w.plays.filter(|i| sends(i) && !another) {
            stood = Some(i);
        }
        let other = |i: usize| w.plays.is_some_and(|p| w.units[p].from != w.units[i].from);
        displaced = if stood.is_some_and(other) {
            displaced + 1
        } else {
            0
        };
        if displaced > 2 {
            let what = "DISPLACED: a person accepted it, it sends on, and another plays";
            t.add(what.into(), 100, seed, w.now, &w.log, &tail);
        }
        let second = w.at.as_ref().and_then(|(_, b)| b.as_ref());
        let second = second.map(|s| s.destination);
        let second_here = |u: &U| u.sends(1) && Some(group(u.group, true)) == second;
        if ports {
            let named = |s: &StreamInfo| s.name == "Pulpit";
            let place = |s: &StreamInfo| {
                let g = s.destination;
                (0..3).find(|n| g == group(*n, false) || g == group(*n, true))
            };
            let here = |g: usize| Some(group(g, false)) == at;
            let shared = w
                .held
                .values()
                .any(|(s, _)| !named(s) && place(s).is_some_and(here));
            // Whom a person accepted there plays for as long as it sends there, and nowhere else.
            let gone = |(i, from, place): (usize, Ipv4Addr, usize)| {
                let u = &w.units[i];
                (u.at(1), u.group) != (from, place)
                    || u.sends(0)
                    || !second_here(u)
                    || !here(u.group)
                    || state.fine == Fine::Disabled
            };
            let disputed = identity.as_deref().is_some_and(|k| k.contains("disputed"));
            if w.yes.is_some_and(gone) || shared || disputed || !by_name {
                w.yes = None;
            }
            let off = state.fine == Fine::Disabled;
            let from = |i: usize| w.units[i].from;
            let away = |(i, ..): (usize, Ipv4Addr, usize)| w.plays.map(from) != Some(from(i));
            let away = w.yes.is_some_and(away) && !off;
            thrown = if away { thrown + 1 } else { 0 };
            if thrown > 30 {
                let what = "THROWN OFF: a person accepted it, it sends on, and it does not play";
                t.add(what.into(), 100, seed, w.now, &w.log, &tail);
            }
            // The unit known sends on the second path, alone at the address, and nobody plays.
            let its = |u: &&U| {
                let from = format!("from={};", host(u.from));
                let known = identity.as_deref().is_some_and(|k| k.contains(&from));
                // Its second port's own address is known once it has been played from there.
                let first = group(u.group, false);
                let second = u.own2.then(|| format!(",{}@{first}:", u.at(1)));
                let second = second.is_none_or(|a| identity.as_deref().unwrap_or("").contains(&a));
                known && second && second_here(u) && here(u.group)
            };
            let alone = |i: &U| {
                let same = |u: &&U| u.group == i.group && (u.sends(0) || u.sends(1));
                w.units.iter().filter(same).count() == 1
            };
            let silent = w.plays.is_none() && by_name && !shared && !disputed && !off;
            let silent = silent && w.units.iter().find(its).is_some_and(alone);
            deaf = if silent { deaf + 1 } else { 0 };
            if deaf > 100 {
                let what = "DEAF: the unit known sends on the second path alone, and nobody plays";
                t.add(what.into(), 100, seed, w.now, &w.log, &tail);
            }
        }
        // Silent though somebody sends to its address, and no word of why.
        let there: Vec<&U> = w
            .units
            .iter()
            .filter(|u| (u.sends(0) || second_here(u)) && Some(group(u.group, false)) == at)
            .collect();
        let said = state.taken.is_some()
            || state.stranger.is_some()
            || state.announced_at.is_some()
            || matches!(
                state.fine,
                Fine::Conflict | Fine::Disabled | Fine::NoOutputs | Fine::FormatMismatch
            );
        let class = (w.plays.is_none() && !there.is_empty() && !said).then(|| {
            format!(
                "SILENT, no reason said: {} send there, its own among them {}",
                there.len(),
                there.iter().any(|u| u.name == 0)
            )
        });
        if mute.as_ref().map(|(c, _)| c) != class.as_ref() {
            if let Some((c, s)) = mute.take() {
                if w.now - s > 4_500 {
                    t.add(c, w.now - s, seed, s, &w.log, &tail);
                }
            }
            mute = class.map(|c| (c, w.now));
        }
        // Its own there, announced, alone in every way.
        let own: Vec<&U> = w.units.iter().filter(|u| u.on && u.name == 0).collect();
        let clear = by_name
            && own.len() == 1
            && own[0].sends(0)
            && told(own[0])
            && state.fine != Fine::Disabled
            && {
                let g0 = group(own[0].group, false);
                !w.units
                    .iter()
                    .any(|u| u.on && u.name != 0 && u.group == own[0].group)
                    && w.held
                        .values()
                        .all(|(s, _)| (s.name == "Pulpit") == (s.destination == g0))
            };
        if clear && w.plays.is_none() && !said {
            lone.get_or_insert(w.now);
        } else if let Some(s) = lone.take() {
            // Rule 7 tries the addresses of a name in turn, one in 30 s.
            if w.now - s > 31_000 {
                t.add(
                    "LATE: its own alone and announced, not played".into(),
                    w.now - s,
                    seed,
                    s,
                    &w.log,
                    &tail,
                );
            }
        }
    }
    // As above, with the same limits.
    let mute = mute.filter(|(_, s)| w.now - s > 4_500);
    let lone = lone.filter(|s| w.now - s > 31_000);
    let lone = lone.map(|s| ("LATE to the very end".to_string(), s));
    for (c, s) in wrong.into_iter().chain(mute).chain(lone) {
        t.add(format!("END {c}"), w.now - s, seed, s, &w.log, "");
    }
}

#[test]
fn nobody_is_played_against_an_announcement_and_every_silence_says_why() {
    let of = |n: &str, d| {
        std::env::var(n)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let mut t = Tally::default();
    // Another unit on the second path alone, with nothing said of it.
    network(5_722, 1_500, false, &mut t);
    let from: u64 = of("RV_FROM", 1);
    for seed in from..from + of("RV_SEEDS", 40) {
        network(seed, 1_500, false, &mut t);
    }
    judge(&t);
}

/// The same, of two paths, where the first port of the one that plays goes down: the one a person
/// accepted there is not thrown off, and the unit known comes back when another one is gone.
#[test]
fn nor_where_a_port_goes_down() {
    let of = |n: &str, d| {
        let v = std::env::var(n).ok().and_then(|v| v.parse().ok());
        v.unwrap_or(d)
    };
    let mut t = Tally::default();
    let from: u64 = of("RV_FROM", 1);
    for seed in from..from + of("RV_SEEDS", 40) {
        network(seed, 1_500, true, &mut t);
    }
    judge(&t);
}

fn judge(t: &Tally) {
    for (c, m) in &t.0 {
        println!(
            "RV {:>5} times, longest {:>7} ms (seed {}, at {}): {c}",
            m.0, m.1, m.2, m.3
        );
    }
    // An announcement heard is never played against, whatever alert is up. Only what the engine
    // could not know is told apart (`unheard`). No silence is without a reason while somebody sends there.
    let mut bad = 0;
    for (c, m) in &t.0 {
        let failed = c.contains("| ANNOUNCED |") || !c.contains("WRONG");
        bad += usize::from(failed);
        if failed || std::env::var_os("RV_ALL").is_some() {
            println!("\n#### {c}\n{}", m.4);
        }
    }
    assert_eq!(bad, 0, "classes of faults, above");
}

impl W {
    fn tell(&self, what: &str) {
        let c = lock(&self.core);
        let s = c.state(self.id).unwrap();
        println!(
            "{:>7} {what}: plays {:?} | {:?} taken {:?} untold {} stranger {:?} announced_at {:?}",
            self.now,
            self.plays
                .map(|i| (NAMES[self.units[i].name], self.units[i].from)),
            s.fine,
            s.taken,
            s.untold,
            s.stranger,
            s.announced_at
        );
        for a in c.health().alerts().iter().filter(|a| a.endpoint == self.id) {
            println!("           alert {} {}", a.kind.number(), a.text);
        }
        println!(
            "           identity {:?} follow {:?}",
            c.patch().get(self.id).unwrap().identity,
            c.patch().get(self.id).unwrap().follow
        );
    }
}

/// Correctly silent, then the engine starts again.
#[test]
fn an_engine_started_again_is_as_silent_as_it_was() {
    for (way, away, order) in [
        (SdpFirst, false, 0),
        (SdpFirst, false, 1),
        (SdpFirst, true, 0),
        (NameFirst, false, 0),
        (FileName, false, 0),
        (Click, false, 0),
        (NmosSdp, false, 0),
    ] {
        println!("== {way:?}, Pulpit's own sender away {away}, order {order}");
        let mut w = W::new(&format!("x01{way:?}{away}{order}"));
        // The other sends from an address its announcement does not give, and is not announced yet.
        let o = w.unit(1, 0, 12, 22, true);
        w.units[o].told = false;
        let a = w.unit(0, 0, 11, if away { 21 } else { 11 }, false);
        let u = w.units[a].clone();
        // Its own is off, or is announced and does not send (its audio is stopped).
        if !way.first() {
            w.held.clear();
            let s = info(&u.sdp());
            let (m, x) = w.t();
            w.held.insert(u.key(), (s.clone(), 0));
            lock(&w.core).found(
                m,
                x,
                Sighting {
                    keywords: None,
                    addresses: vec![(s.destination, s.port)],
                    stream: s,
                    key: u.key(),
                    heard_from: Some(host(11)),
                    second: None,
                },
            );
        }
        w.enter(way, &u, false);
        w.run(2_000);
        w.tell("only the other sends, nothing said of it");
        if way.first() {
            let s = info(&u.sdp());
            let (m, x) = w.t();
            w.held.insert(u.key(), (s.clone(), w.now));
            lock(&w.core).found(
                m,
                x,
                Sighting {
                    keywords: None,
                    addresses: vec![(s.destination, s.port)],
                    stream: s,
                    key: u.key(),
                    heard_from: Some(host(11)),
                    second: None,
                },
            );
            w.act();
        }
        w.run(10_000);
        w.tell("Pulpit announced");
        (w.units[o].told, w.units[o].next) = (true, w.now + 100);
        w.run(5_000);
        w.tell("Dressing announced");
        w.units[a].on = true;
        w.run(20_000);
        w.tell("Pulpit sends too");
        w.restart();
        w.units[a].next = w.now + if order == 0 { 300 } else { 2_000 };
        w.units[o].next = w.now + if order == 0 { 2_000 } else { 300 };
        w.run(60_000);
        w.tell("60 s after the engine started again");
        assert_ne!(w.plays, Some(o), "Dressing as Pulpit");
        if way == SdpFirst && order == 0 {
            println!("{}", w.log.join("\n"));
        }
    }
}

/// One device with two streams changes their groups round.
#[test]
fn a_device_that_moves_its_streams_round_is_followed() {
    for (gap, moved) in [
        (0u64, false),
        (0, true),
        (300, false),
        (5_000, false),
        (5_000, true),
    ] {
        let mut w = W::new(&format!("x02{gap}{moved}"));
        let a = w.unit(0, 0, 11, 11, true);
        let b = w.unit(2, 1, 11, 11, true);
        w.run(3_000);
        let u = w.units[a].clone();
        w.enter(Click, &u, false);
        w.run(20_000);
        (w.units[a].group, w.units[b].group) = (1, 0);
        // Which announcement is heard first.
        let (first, second) = if moved { (b, a) } else { (a, b) };
        (w.units[first].next, w.units[second].next) = (w.now + 100, w.now + 200 + gap);
        let r = w.run(290_000);
        println!("== gap {gap}, the other's first {moved}: Pulpit played {} of 290000, first after {:?}; the other {}", r[a].0, r[a].1, r[b].0);
        w.tell("after");
        assert!(r[a].0 >= 284_000 && r[b].0 == 0, "{r:?}");
        println!(
            "{}",
            w.log
                .iter()
                .rev()
                .take(14)
                .rev()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

/// x02 (its own first): what gets it out.
#[test]
fn a_stream_moved_to_where_another_was_is_played_whatever_a_person_does() {
    for how in [
        "route again",
        "engine again",
        "the page's advice: take the new name",
        "two devices, not one",
        "only Pulpit moves, Drums is withdrawn first",
        "a stream moves to where another of the device was, that one moves on",
    ] {
        let mut w = W::new(&format!("x03{}", how.len()));
        let two = how.starts_with("two devices");
        let a = w.unit(0, 0, 11, 11, true);
        let o = if two { 12 } else { 11 };
        let b = w.unit(2, 1, o, o, true);
        w.run(3_000);
        let u = w.units[a].clone();
        w.enter(Click, &u, false);
        w.run(20_000);
        let k = w.units[b].key();
        if how.starts_with("only") {
            w.units[b].on = false;
            w.forget(&k);
            w.run(100);
            w.units[a].group = 1;
            w.units[a].next = w.now + 100;
        } else if how.starts_with("a stream") {
            w.units[a].group = 1;
            w.units[a].next = w.now + 100;
            w.units[b].group = 2;
            w.units[b].next = w.now + 400;
        } else {
            (w.units[a].group, w.units[b].group) = (1, 0);
            (w.units[a].next, w.units[b].next) = (w.now + 100, w.now + 200);
        }
        w.run(20_000);
        let name = if how.starts_with("the page") {
            "Drums"
        } else {
            "Pulpit"
        };
        if how == "engine again" {
            w.restart();
        }
        if how == "route again" || name == "Drums" {
            w.change(Change::SetSource {
                id: EndpointId(w.id),
                stream: StreamRef {
                    name: name.into(),
                    identity: None,
                    sdp: None,
                },
            });
        }
        let r = w.run(60_000);
        let right = if name == "Drums" { b } else { a };
        assert!(r[right].0 >= 59_000, "{how}: {r:?}\n{}", w.log.join("\n"));
        println!(
            "== {how}: then Pulpit {} of 60000, the other {}",
            r[a].0, r[b].0
        );
        w.tell("after");
    }
}

/// A controller offers a button where the alert's text ends with [`ROUTE_AGAIN`]: the press (the
/// entry's own name, no description) plays it then, with its ID, label and outputs kept. Here the
/// two endings that need a history: an address set over NMOS while the name is announced
/// elsewhere, and a unit that gave the address another name before.
#[test]
fn where_the_text_says_route_it_again_the_press_plays_it() {
    use anyway_route_core::health::ROUTE_AGAIN;
    let mut reached = BTreeMap::new();
    for what in ["set, elsewhere", "given, elsewhere", "renamed"] {
        for again in [false, true] {
            let mut w = W::new(&format!("press-{}-{again}", what.len()));
            let plays = if what == "renamed" {
                // "Dressing" and then "Pulpit", one device at one address, no withdrawal heard.
                let old = w.unit(1, 0, 11, 11, true);
                w.run(1_000);
                w.units[old].on = false;
                let new = w.unit(0, 0, 11, 11, true);
                w.run(1_000);
                let u = w.units[new].clone();
                w.enter(Click, &u, false);
                w.run(5_000);
                assert_eq!(w.plays, Some(new), "{}", w.log.join("\n"));
                w.units[new].on = false;
                new
            } else if what.starts_with("set") {
                // Announced at one address; a controller's description gives another, where nobody
                // sends.
                let there = w.unit(0, 1, 13, 13, true);
                w.run(1_000);
                let mut u = w.units[there].clone();
                (u.group, u.origin, u.session) = (0, 11, 777);
                w.enter(NmosSdp, &u, false);
                there
            } else {
                let a = w.unit(0, 0, 11, 11, true);
                w.units[a].told = false;
                let u = w.units[a].clone();
                w.enter(NmosSdp, &u, false);
                w.run(5_000);
                w.units[a].on = false;
                let b = w.unit(0, 1, 13, 13, true);
                w.units[b].session = 555;
                b
            };
            w.run(5_000);
            if again {
                w.restart();
                w.run(5_000);
            }
            let text = {
                let c = lock(&w.core);
                let alerts = c.health().alerts();
                let mut own = alerts.iter().filter(|a| a.endpoint == w.id);
                own.find(|a| a.text.ends_with(ROUTE_AGAIN))
                    .map(|a| a.text.clone())
            };
            println!(
                "{what} / engine again {again}: {text:?}, plays {:?}",
                w.plays
            );
            let Some(text) = text else { continue };
            assert_eq!(w.plays, None, "{text}");
            *reached.entry(what).or_insert(0) += 1;
            let entry = |w: &W| lock(&w.core).patch().get(w.id).unwrap().clone();
            let was = entry(&w);
            w.units[plays].on = true;
            w.change(Change::SetSource {
                id: EndpointId(w.id),
                stream: StreamRef {
                    name: was.name.clone(),
                    identity: None,
                    sdp: None,
                },
            });
            let ran = w.run(10_000);
            assert!(
                ran[plays].0 >= 7_000,
                "{what} / {again}: \"{text}\", and the press played {ran:?}\n{}",
                w.log.join("\n")
            );
            let is = entry(&w);
            assert_eq!(
                (is.id, is.label, is.map, is.paths.len()),
                (was.id, was.label, was.map, was.paths.len())
            );
        }
    }
    println!("reached: {reached:?}");
    assert_eq!(reached.len(), 3, "{reached:?}");
}
