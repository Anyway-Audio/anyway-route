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
}
impl U {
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
        lock(&self.core).tick(m, x);
        self.act();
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
                .filter(|(_, u)| {
                    u.on && (p == 0 || u.twice) && Some(group(u.group, p == 1)) == at[p]
                })
                .map(|(i, u)| (i, host(u.from)))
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
            joined: true,
            packet_age_ms: age,
            playing: self.plays.is_some(),
            ptp: Some(false),
            ptp_locked: false,
            ptp_usable: false,
            stream_clock_why: None,
            grandmaster_changed: false,
            failed: None,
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
