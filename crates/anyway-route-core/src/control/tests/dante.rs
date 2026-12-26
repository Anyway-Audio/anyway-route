// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Dante lines over AES70, against a running core: each call, what it saves, and what it refuses.

use std::sync::atomic::{AtomicU64, Ordering};

use anyway_control_face::numbers::{
    dante_carrier, dante_document, dante_line, dante_receiver, dante_source,
};

use anyway_control_device::model::OcaLongBlob;

use super::*;
use crate::dante::document::{Document, Id};
use crate::dante::store::DANTE_FILE;
use crate::network::{ClockState, CAP_DANTE_FOUND};

const OWN: [u8; 16] = [0x5a; 16];
const AMP: [u8; 16] = [2, 0, 0, 0xff, 0xfe, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 0];
const OWN_AT: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);

struct Lines {
    d: Dir,
    core: Shared,
    dev: Device,
    e: u32,
    p: Peer,
    h: Handles,
    now: Arc<AtomicU64>,
}

impl Lines {
    /// An engine that carries lines, on a good network, `now` ms after its start.
    fn new(tag: &str, now: u64) -> Lines {
        let d = Dir::new(tag);
        let core = open(&d);
        {
            let mut c = lock(&core);
            c.set_clock(ClockState {
                locked: true,
                leader: Some("02-00-00-FF-FE-00-00-01".into()),
                ..ClockState::default()
            });
            c.send_link(0, 0, LinkKind::Wired);
            c.send_clock(0, 0, PtpState::Following);
            let identity = crate::core::Identity {
                aid: OWN,
                caps: ENGINE_CAPS,
            };
            c.carry_lines(0, 0, identity, OWN_AT);
        }
        let time = Arc::new(AtomicU64::new(now));
        let of = time.clone();
        let clock: Clock = Arc::new(move || {
            let now = of.load(Ordering::Relaxed);
            (now, 1_700_000_000_000 + now)
        });
        let Face {
            mut device,
            objects,
            cell,
            levels: _,
        } = build(core.clone(), clock);
        let p = Peer::connect(&mut device);
        let h = (objects, cell);
        let e = engine_ono(&h);
        Lines {
            d,
            core,
            dev: device,
            e,
            p,
            h,
            now: time,
        }
    }

    fn call<A, R>(&mut self, method: MethodId, args: &A) -> Result<R, OcaStatus>
    where
        A: anyway_control_device::ocp1::Params,
        R: anyway_control_device::ocp1::Params,
    {
        self.p.call(&mut self.dev, self.e, method, args)
    }

    fn lines(&mut self) -> DanteLinesEntry {
        let (d,): (DanteLinesEntry,) = self.call(en::GET_DANTE_LINES, &(0u32, 16u16)).unwrap();
        d
    }

    fn add(&mut self, device_id: [u8; 16], name: &str) -> Result<DanteLineEntry, OcaStatus> {
        let receiver = DanteReceiverEntry {
            device_id,
            name: name.into(),
            model: String::new(),
        };
        let made: Result<(DanteLineEntry,), _> = self.call(en::ADD_DANTE_LINE, &(receiver, 2u16));
        made.map(|m| m.0)
    }

    fn route(
        &mut self,
        uid: [u8; 16],
        channel: u16,
        source: DanteSourceEntry,
    ) -> Result<(), OcaStatus> {
        self.call(en::SET_DANTE_ROUTE, &(uid, channel, source))
    }

    /// The document as the file has it, and when that was written.
    fn file(&self) -> (Document, std::time::SystemTime) {
        let at = self.d.0.join(DANTE_FILE);
        let text = fs::read_to_string(&at).unwrap();
        let when = fs::metadata(&at).unwrap().modified().unwrap();
        (Document::parse(&text).unwrap(), when)
    }

    fn found(&self, s: &StreamInfo) {
        let sighting = Sighting {
            key: format!("sap {} {}", s.origin, s.session_id),
            heard_from: Some(s.origin),
            second: None,
            addresses: Vec::new(),
            stream: s.clone(),
        };
        let now = self.now.load(Ordering::Relaxed);
        lock(&self.core).found(now, now, sighting);
    }

    fn told(&mut self) -> Vec<PropertyId> {
        tell(&mut self.dev, &self.h);
        changed(&notified(&mut self.p, &mut self.dev), self.e)
    }
}

/// "Stage box : 1", sent from 192.0.2.21.
fn stage_box() -> StreamInfo {
    StreamInfo {
        origin: Ipv4Addr::new(192, 0, 2, 21),
        session_id: 21,
        destination: "239.69.21.1".parse().unwrap(),
        ..stream("Stage box : 1")
    }
}

fn source(session: u64, channel: u16) -> DanteSourceEntry {
    DanteSourceEntry {
        stream: "Stage box : 1".into(),
        origin: "192.0.2.21".into(),
        session,
        channel,
    }
}

#[test]
fn a_line_is_added_routed_and_removed_over_aes70_and_each_is_in_the_file() {
    let mut l = Lines::new("dante-lines", 40_000);
    subscribe(&mut l.p, &mut l.dev, l.e, CHANGED);
    l.told();
    let none = l.lines();
    assert_eq!((none.total, none.delay_ms, none.wait), (0, 5, 0));
    assert_eq!((none.max_lines, none.text.as_str()), (16, ""));
    let (OcaLongBlob(document),): (OcaLongBlob,) = l.call(en::GET_DANTE_DOCUMENT, &()).unwrap();
    assert!(document.is_empty());

    let made = l.add(AMP, "Stage left amp").unwrap();
    assert_eq!((made.number, made.name.as_str()), (1, "Anyway Out 1"));
    assert!(made.group.starts_with("239.69."), "{}", made.group);
    assert_eq!((made.port, made.channels.len()), (5004, 2));
    assert_eq!(made.receiver.name, "Stage left amp");
    assert!(l.told().contains(&en::PROP_DANTE_LINES));
    assert_eq!(l.file().0.lines[0].uid, Id(made.uid));
    let all = l.lines();
    assert_eq!(all.total, 1);
    assert_eq!(all.chain[0].device_id, OWN);
    assert_eq!(all.chain[0].name, "Anyway Route test");
    assert_eq!(all.chain[0].state, dante_carrier::READY);
    assert_eq!(all.lines[0].channels[0].state, dante_source::NONE);

    // The stream of that name from there, and no other.
    l.found(&stage_box());
    assert_eq!(
        l.route(made.uid, 1, source(22, 1)),
        Err(OcaStatus::ParameterOutOfRange)
    );
    assert!(l.file().0.lines[0].routes.is_empty());
    assert_eq!(l.route(made.uid, 1, source(21, 2)), Ok(()));
    let now = l.lines();
    assert_eq!(now.lines[0].channels[0].source, source(21, 2));
    assert_eq!(now.lines[0].channels[1].source, DanteSourceEntry::default());
    let kept = l.file().0;
    let route = &kept.lines[0].routes[0];
    assert_eq!((route.stream.as_str(), route.from), ("Stage box : 1", 2));
    // It is a line's own: no subscription of the patch.
    assert!(saved(&l.d).subscriptions.is_empty());
    // To nothing.
    let empty = DanteSourceEntry::default();
    assert_eq!(l.route(made.uid, 1, empty), Ok(()));
    assert!(l.file().0.lines[0].routes.is_empty());

    let done: Result<(), _> = l.call(en::SET_DANTE_DELAY, &(10u16,));
    assert_eq!((done, l.lines().delay_ms), (Ok(()), 10));
    let gone: Result<(), _> = l.call(en::REMOVE_DANTE_LINE, &(made.uid,));
    assert_eq!((gone, l.lines().total), (Ok(()), 0));
    assert_eq!(l.file().0.gone, [Id(made.uid)]);
}

/// Each refusal by its status, its words in the history, and nothing written.
#[test]
fn what_the_core_refuses_of_the_lines_is_answered_and_changes_nothing() {
    let mut l = Lines::new("dante-refused", 5_000);
    // Other systems' lines are looked for first.
    assert_eq!(l.lines().wait, 30);
    assert_eq!(l.add(AMP, "Amp"), Err(OcaStatus::ProcessingFailed));
    l.now.store(40_000, Ordering::Relaxed);
    let uid = l.add(AMP, "Amp").unwrap().uid;
    let was = l.file();
    // One line for one receiver; one computer; and what the face checks itself.
    assert_eq!(l.add(AMP, "Amp"), Err(OcaStatus::InvalidRequest));
    let two: Result<(), _> = l.call(en::SET_DANTE_CHAIN, &(vec![OWN, [7u8; 16]],));
    assert_eq!(two, Err(OcaStatus::ParameterOutOfRange));
    let text: Result<(u8,), _> = l.call(en::PUT_DANTE_DOCUMENT, &(OcaLongBlob(vec![0xff, 0xfe]),));
    assert_eq!(text, Err(OcaStatus::ParameterError));
    let accept: Result<(), _> = l.call(en::ACCEPT_DANTE_RECEIVER, &(uid, [7u8; 16]));
    assert_eq!(accept, Err(OcaStatus::InvalidRequest));
    // A line carries no line.
    let mut own = stage_box();
    let line = l.lines().lines.remove(0);
    (own.name, own.destination) = ("Loop".into(), line.group.parse().unwrap());
    l.found(&own);
    let looped = DanteSourceEntry {
        stream: "Loop".into(),
        ..source(21, 1)
    };
    assert_eq!(l.route(uid, 1, looped), Err(OcaStatus::ParameterError));
    assert_eq!(l.file(), was, "nothing was written");
    let said: Vec<String> = {
        let core = lock(&l.core);
        let all = core.history().newest(50);
        all.iter().map(|e| e.line.clone()).collect()
    };
    for words in [
        "Looking for other lines first (30 s)",
        "it has a line already: Anyway Out 1",
        "one computer carries the Dante lines",
        "is not text",
        "cannot carry a Dante line",
    ] {
        assert!(said.iter().any(|s| s.contains(words)), "{words}: {said:?}");
    }
    // It cannot be saved: refused, and as it was.
    l.found(&stage_box());
    l.d.break_it();
    assert_eq!(l.route(uid, 1, source(21, 1)), Err(OcaStatus::DeviceError));
    assert_eq!(
        l.lines().lines[0].channels[0].source,
        DanteSourceEntry::default()
    );
}

/// Another device answers to the receiver's name: accepted as it was read, by its ID.
#[test]
fn another_unit_under_the_receivers_name_is_accepted_over_aes70() {
    let mut l = Lines::new("dante-accept", 40_000);
    let uid = l.add(AMP, "Amp").unwrap().uid;
    let other = {
        let mut id = AMP;
        id[7] = 8;
        id
    };
    let amp = |aid| FoundEngine {
        name: "Amp".into(),
        address: "192.0.2.31".into(),
        aid,
        caps: CAP_DANTE_FOUND,
        addresses: vec![Ipv4Addr::new(192, 0, 2, 31)],
        ..FoundEngine::default()
    };
    let see = |l: &mut Lines, aid| {
        let mut c = lock(&l.core);
        c.set_engines(41_000, vec![amp(aid)]);
        c.tick(41_000, 41_000);
    };
    see(&mut l, AMP);
    assert_eq!(l.lines().lines[0].receiver_state, dante_receiver::HERE);
    see(&mut l, other);
    let line = l.lines().lines.remove(0);
    let is = (line.receiver_state, line.heard);
    assert_eq!(is, (dante_receiver::OTHER_UNIT, other));
    let accept: Result<(), _> = l.call(en::ACCEPT_DANTE_RECEIVER, &(uid, other));
    assert_eq!(accept, Ok(()));
    let line = l.lines().lines.remove(0);
    assert_eq!(line.receiver.device_id, other);
    assert_eq!(line.receiver_state, dante_receiver::HERE);
}

/// The lines go from one engine to another by their document, with their addresses; and never are two
/// told to send them.
#[test]
fn lines_are_handed_to_another_engine_by_their_document() {
    let mut a = Lines::new("dante-hand-a", 40_000);
    let mut b = Lines::new("dante-hand-b", 40_000);
    let other = [0x6b; 16];
    {
        let identity = crate::core::Identity {
            aid: other,
            caps: ENGINE_CAPS,
        };
        let at = Ipv4Addr::new(192, 0, 2, 11);
        lock(&b.core).carry_lines(0, 0, identity, at);
    }
    let made = a.add(AMP, "Amp").unwrap();
    let chain: Result<(), _> = a.call(en::SET_DANTE_CHAIN, &(vec![other],));
    assert_eq!(chain, Ok(()));
    assert!(!lock(&a.core).sends_lines(), "it stops first");
    let now = a.lines();
    assert!(now.text.contains("carries the Dante lines"), "{}", now.text);
    assert_eq!(now.lines[0].state, dante_line::UNKNOWN);
    let (OcaLongBlob(document),): (OcaLongBlob,) = a.call(en::GET_DANTE_DOCUMENT, &()).unwrap();
    let (holds,): (u8,) = b
        .call(en::PUT_DANTE_DOCUMENT, &(OcaLongBlob(document.clone()),))
        .unwrap();
    assert_eq!(holds, dante_document::GIVEN);
    assert!(lock(&b.core).sends_lines());
    let there = b.lines().lines.remove(0);
    assert_eq!((there.uid, there.group), (made.uid, made.group));
    let (again,): (u8,) = b
        .call(en::PUT_DANTE_DOCUMENT, &(OcaLongBlob(document),))
        .unwrap();
    assert_eq!(again, dante_document::KEPT);
}

/// What a person reads stands still while nothing changes, though seconds pass and counts rise.
#[test]
fn the_lines_are_told_again_only_when_something_changed() {
    let mut l = Lines::new("dante-told", 1_000);
    subscribe(&mut l.p, &mut l.dev, l.e, CHANGED);
    l.told();
    for now in (1_000..60_000).step_by(1_000) {
        l.now.store(now, Ordering::Relaxed);
        lock(&l.core).tick(now, now);
        assert!(!l.told().contains(&en::PROP_DANTE_LINES), "at {now} ms");
    }
    l.add(AMP, "Amp").unwrap();
    assert!(l.told().contains(&en::PROP_DANTE_LINES));
}

/// An engine that carries no lines says so by not doing them.
#[test]
fn an_engine_that_carries_no_lines_answers_not_implemented() {
    let d = Dir::new("dante-none");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    let got: Result<(DanteLinesEntry,), _> =
        p.call(&mut dev, e, en::GET_DANTE_LINES, &(0u32, 16u16));
    assert_eq!(got, Err(OcaStatus::NotImplemented));
}
