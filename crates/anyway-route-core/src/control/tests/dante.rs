// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The Dante output blocks over AES70 (class version 7), against a running core: each call, what it
//! saves, and what it refuses.

use std::sync::atomic::{AtomicU64, Ordering};

use anyway_control_face::numbers::{dante_carrier, dante_document, dante_fit, dante_source};
use anyway_control_face::wire::{DanteFitEntry, DantePresenceEntry};

use anyway_control_device::model::OcaLongBlob;

use super::*;
use crate::dante::document::{Document, Id};
use crate::dante::store::{DanteStore, DANTE_FILE};
use crate::network::ClockState;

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
            ..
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

    /// The first page of the blocks, 8 at most.
    fn blocks(&mut self) -> DanteBlocksEntry {
        let (d,): (DanteBlocksEntry,) = self.call(en::GET_DANTE_BLOCKS, &(0u32, 8u16)).unwrap();
        d
    }

    /// A stereo block of this name, sent here; its entry as GetDanteBlocks has it.
    fn add(&mut self, name: &str) -> Result<DanteBlockEntry, OcaStatus> {
        let own = lock(&self.core).own_line_id().unwrap().0;
        let made: Result<([u8; 16],), _> =
            self.call(en::ADD_DANTE_BLOCK, &(name.to_string(), 2u16, own));
        let (uid,) = made?;
        for start in (0..256u32).step_by(8) {
            let (page,): (DanteBlocksEntry,) =
                self.call(en::GET_DANTE_BLOCKS, &(start, 8u16)).unwrap();
            if let Some(b) = page.blocks.into_iter().find(|b| b.uid == uid) {
                return Ok(b);
            }
        }
        panic!("made, and not listed")
    }

    fn rename(&mut self, uid: [u8; 16], name: &str) -> Result<(), OcaStatus> {
        self.call(en::RENAME_DANTE_BLOCK, &(uid, name.to_string()))
    }

    fn label(&mut self, uid: [u8; 16], channel: u16, label: &str) -> Result<(), OcaStatus> {
        self.call(en::SET_DANTE_LABEL, &(uid, channel, label.to_string()))
    }

    fn home(&mut self, uid: [u8; 16], home: [u8; 16]) -> Result<(), OcaStatus> {
        self.call(en::SET_DANTE_BLOCK_HOME, &(uid, home))
    }

    fn delay(&mut self, uid: [u8; 16], ms: u16) -> Result<(), OcaStatus> {
        self.call(en::SET_DANTE_BLOCK_DELAY, &(uid, ms))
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
        self.found_said(s, None);
    }

    /// Another system's block, as its own description says it is one.
    fn found_block(&self, s: &StreamInfo) {
        self.found_said(s, Some(crate::dante::document::BLOCK_KEYWORDS.into()));
    }

    fn found_said(&self, s: &StreamInfo, keywords: Option<String>) {
        let sighting = Sighting {
            keywords,
            key: format!("sap {} {}", s.origin, s.session_id),
            heard_from: Some(s.origin),
            second: None,
            addresses: Vec::new(),
            stream: s.clone(),
        };
        let now = self.now.load(Ordering::Relaxed);
        lock(&self.core).found(now, now, sighting);
    }

    /// The engine started again on its files, as `--pinned` (the patch file decides, nothing is
    /// written), or as before.
    fn restart(&mut self, pinned: bool) {
        let mode = match pinned {
            true => crate::store::Mode::Pinned,
            false => crate::store::Mode::Normal,
        };
        let now = self.now.load(Ordering::Relaxed);
        let mut c = Core::open(
            Store::at(self.d.file()).with_mode(mode),
            None,
            "Anyway Route test",
            None,
            (1..=4).map(|n| format!("Out {n}")).collect(),
            true,
            now,
            now,
        );
        c.set_clock(ClockState {
            locked: true,
            leader: Some("02-00-00-FF-FE-00-00-01".into()),
            ..ClockState::default()
        });
        c.send_link(now, now, LinkKind::Wired);
        c.send_clock(now, now, PtpState::Following);
        let identity = crate::core::Identity {
            aid: OWN,
            caps: ENGINE_CAPS,
        };
        c.carry_lines(now, now, identity, OWN_AT);
        *lock(&self.core) = c;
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

/// The history, newest last.
fn said(core: &Shared) -> String {
    let core = lock(core);
    let all = core.history().since(0);
    let all: Vec<String> = all.iter().map(|e| e.line.clone()).collect();
    all.join("\n")
}

/// Class version 7: the blocks' members, and none of the lines' own.
#[test]
fn class_version_7_answers_get_dante_blocks_and_not_add_dante_line_nor_set_dante_set_up() {
    let mut l = Lines::new("dante-v7", 40_000);
    let none = l.blocks();
    assert_eq!((none.total, none.wait, none.text.as_str()), (0, 0, ""));
    assert_eq!(none.chain.len(), 0, "no document before the first block");
    let made = l.add("Stage amps").unwrap();
    let lines: Result<(DanteLinesEntry,), _> = l.call(en::GET_DANTE_LINES, &(0u32, 16u16));
    assert_eq!(lines, Err(OcaStatus::NotImplemented));
    let receiver = DanteReceiverEntry {
        device_id: AMP,
        name: "Amp".into(),
        model: String::new(),
    };
    let add: Result<(DanteLineEntry,), _> = l.call(en::ADD_DANTE_LINE, &(receiver, 2u16));
    assert_eq!(add, Err(OcaStatus::NotImplemented));
    let set_up: Result<(), _> = l.call(en::SET_DANTE_SET_UP, &(made.uid, true));
    assert_eq!(set_up, Err(OcaStatus::NotImplemented));
    let accept: Result<(), _> = l.call(en::ACCEPT_DANTE_RECEIVER, &(made.uid, AMP));
    assert_eq!(accept, Err(OcaStatus::NotImplemented));
    let delay: Result<(), _> = l.call(en::SET_DANTE_DELAY, &(10u16,));
    assert_eq!(delay, Err(OcaStatus::NotImplemented));
    let all = l.blocks();
    assert_eq!(all.chain[0].device_id, OWN);
    assert_eq!(all.chain[0].name, "Anyway Route test");
    assert_eq!(all.chain[0].state, dante_carrier::READY);
    assert_eq!(
        (all.chain[0].max_blocks, all.chain[0].max_channels),
        (16, 128)
    );
    assert_eq!(made.number, 1);
    assert_eq!(
        (made.name.as_str(), made.home, made.delay_ms),
        ("Stage amps", OWN, 5)
    );
    assert!(made.group.starts_with("239.69."), "{}", made.group);
    assert_eq!((made.port, made.channels.len()), (5004, 2));
    assert_eq!(made.channels[0].label, "");
    assert_eq!(made.channels[0].state, dante_source::NONE);
}

/// One call of a test, to the block given.
type Step = fn(&mut Lines, [u8; 16]) -> Result<(), OcaStatus>;

/// A block added, renamed, labelled, routed and removed over AES70; each one change, saved once.
#[test]
fn a_block_is_added_renamed_labelled_routed_and_removed_and_each_change_is_one_save() {
    let mut l = Lines::new("dante-blocks", 40_000);
    subscribe(&mut l.p, &mut l.dev, l.e, CHANGED);
    l.told();
    let (OcaLongBlob(document),): (OcaLongBlob,) = l.call(en::GET_DANTE_DOCUMENT, &()).unwrap();
    assert!(document.is_empty());
    let made = l.add("Stage amps").unwrap();
    assert!(l.told().contains(&en::PROP_DANTE_BLOCKS));
    let (kept, mut when) = l.file();
    assert_eq!(kept.lines[0].uid, Id(made.uid));
    let changes = |l: &Lines| l.file().0.lines[0].change_count();
    let first = changes(&l);
    // Each change one save and one change of the block; the same again, none.
    let steps: [(&str, Step); 5] = [
        ("rename", |l, uid| l.rename(uid, "Foyer")),
        ("label", |l, uid| l.label(uid, 1, "Amp L")),
        ("label cleared", |l, uid| l.label(uid, 1, "")),
        ("home", |l, uid| l.home(uid, OWN)),
        ("delay", |l, uid| l.delay(uid, 10)),
    ];
    let mut count = first;
    for (what, step) in steps {
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(step(&mut l, made.uid), Ok(()), "{what}");
        let (_, now) = l.file();
        let changed = what != "home";
        assert_eq!(now != when, changed, "{what}: saved once, or not at all");
        count += u64::from(changed);
        assert_eq!(changes(&l), count, "{what}");
        when = now;
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(step(&mut l, made.uid), Ok(()), "{what} again");
        assert_eq!(l.file().1, when, "{what} again: nothing written");
    }
    let now = l.blocks().blocks.remove(0);
    assert_eq!(
        (
            now.name.as_str(),
            now.channels[0].label.as_str(),
            now.delay_ms
        ),
        ("Foyer", "", 10)
    );
    assert_eq!(l.delay(made.uid, 7), Err(OcaStatus::ParameterOutOfRange));
    l.label(made.uid, 2, "Amp R").unwrap();
    assert_eq!(l.blocks().blocks[0].channels[1].label, "Amp R");
    let history = said(&l.core);
    for words in [
        "Stage amps added, 2 channels: silent until something is routed to it",
        "Stage amps renamed Foyer",
        "Foyer channel 1 labelled Amp L",
        "Foyer channel 1: no label",
        "Foyer: delay to Dante 10 ms",
    ] {
        assert!(history.contains(words), "{words}: {history}");
    }

    // The stream of that name from there, and no other.
    l.found(&stage_box());
    assert_eq!(
        l.route(made.uid, 1, source(22, 1)),
        Err(OcaStatus::ParameterOutOfRange)
    );
    assert_eq!(l.route(made.uid, 1, source(21, 2)), Ok(()));
    let now = l.blocks();
    assert_eq!(now.blocks[0].channels[0].source, source(21, 2));
    // It is a block's own: no subscription of the patch.
    assert!(saved(&l.d).subscriptions.is_empty());
    let gone: Result<(), _> = l.call(en::REMOVE_DANTE_LINE, &(made.uid,));
    assert_eq!((gone, l.blocks().total), (Ok(()), 0));
    assert_eq!(l.file().0.gone, [Id(made.uid)]);
}

/// GetDanteBlocks gives them in their order, top first, 8 a page at most.
#[test]
fn get_dante_blocks_pages_in_priority_order_at_most_8() {
    let mut l = Lines::new("dante-pages", 40_000);
    let names: Vec<String> = (1..=10).map(|n| format!("Block {n}")).collect();
    for name in &names {
        l.add(name).unwrap();
    }
    // The order as a person set it: the last made first.
    let mut doc = l.file().0;
    let mut order = doc.block_order();
    order.reverse();
    assert!(doc.set_order(Id(OWN), &order).unwrap());
    DanteStore::beside(&l.d.file(), crate::store::Mode::Normal)
        .save(&doc)
        .unwrap();
    l.restart(false);
    let page = |l: &mut Lines, start: u32, count: u16| {
        let (d,): (DanteBlocksEntry,) = l.call(en::GET_DANTE_BLOCKS, &(start, count)).unwrap();
        let names: Vec<String> = d.blocks.iter().map(|b| b.name.clone()).collect();
        (d.total, names)
    };
    let (total, first) = page(&mut l, 0, 16);
    assert_eq!((total, first.len()), (10, 8));
    let wanted: Vec<String> = names.iter().rev().cloned().collect();
    assert_eq!(first, wanted[..8]);
    assert_eq!(page(&mut l, 8, 8), (10, wanted[8..].to_vec()));
}

/// Each refusal by its status, its words in the history, and nothing written.
#[test]
fn what_the_core_refuses_of_the_blocks_is_answered_and_changes_nothing() {
    let mut l = Lines::new("dante-refused", 5_000);
    // Other systems' blocks are looked for first.
    assert_eq!(l.blocks().wait, 30);
    assert_eq!(l.add("Amp"), Err(OcaStatus::ProcessingFailed));
    l.now.store(40_000, Ordering::Relaxed);
    let uid = l.add("Amp").unwrap().uid;
    let was = l.file();
    // A name like another's; a size there is not; a home nobody here has; what the face checks.
    assert_eq!(l.add(" amp "), Err(OcaStatus::InvalidRequest));
    let three: Result<([u8; 16],), _> =
        l.call(en::ADD_DANTE_BLOCK, &("Odd".to_string(), 3u16, OWN));
    assert_eq!(three, Err(OcaStatus::ParameterOutOfRange));
    assert_eq!(l.home(uid, [7u8; 16]), Err(OcaStatus::ParameterOutOfRange));
    let elsewhere: Result<([u8; 16],), _> =
        l.call(en::ADD_DANTE_BLOCK, &("Far".to_string(), 2u16, [7u8; 16]));
    assert_eq!(elsewhere, Err(OcaStatus::ParameterOutOfRange));
    assert_eq!(l.label(uid, 1, "a\nb"), Err(OcaStatus::ParameterError));
    assert_eq!(
        l.label(uid, 1, &"x".repeat(41)),
        Err(OcaStatus::ParameterError)
    );
    assert_eq!(
        l.rename(uid, &"x".repeat(64)),
        Err(OcaStatus::ParameterError)
    );
    let two: Result<(), _> = l.call(en::SET_DANTE_CHAIN, &(vec![OWN, [7u8; 16]],));
    assert_eq!(two, Err(OcaStatus::ParameterOutOfRange));
    let text: Result<(u8,), _> = l.call(en::PUT_DANTE_DOCUMENT, &(OcaLongBlob(vec![0xff, 0xfe]),));
    assert_eq!(text, Err(OcaStatus::ParameterError), "not text");
    // A block carries no block.
    let mut own = stage_box();
    let block = l.blocks().blocks.remove(0);
    (own.name, own.destination) = ("Loop".into(), block.group.parse().unwrap());
    l.found(&own);
    let looped = DanteSourceEntry {
        stream: "Loop".into(),
        ..source(21, 1)
    };
    assert_eq!(l.route(uid, 1, looped), Err(OcaStatus::ParameterError));
    assert_eq!(l.file(), was, "nothing was written");
    let history = said(&l.core);
    for words in [
        "Looking for other blocks first (30 s)",
        "no Dante output block was added: a name like Amp is taken: Dante Controller would list the two alike",
        "a Dante output block has 1, 2, 4 or 8 channels, not 3",
        "Amp was not given another home: no engine found here has that ID",
        "the chain of the Dante output blocks was not changed: no engine found here has that ID",
        "a document of the Dante output blocks from another computer was not taken",
        "cannot carry a Dante output block",
    ] {
        assert!(history.contains(words), "{words}: {history}");
    }
    // It cannot be saved: refused, and as it was.
    l.found(&stage_box());
    l.d.break_it();
    assert_eq!(l.route(uid, 1, source(21, 1)), Err(OcaStatus::DeviceError));
    assert_eq!(l.rename(uid, "Other"), Err(OcaStatus::DeviceError));
    let now = l.blocks().blocks.remove(0);
    assert_eq!(now.channels[0].source, DanteSourceEntry::default());
    assert_eq!(now.name, "Amp");
}

/// `--pinned`: the files decide, and every change of the blocks is refused as locked.
#[test]
fn a_pinned_engine_refuses_every_change_of_the_blocks() {
    let mut l = Lines::new("dante-pinned", 40_000);
    let uid = l.add("Amp").unwrap().uid;
    l.restart(true);
    let was = l.file();
    assert_eq!(l.blocks().blocks.len(), 1);
    assert_eq!(l.add("Other"), Err(OcaStatus::Locked));
    assert_eq!(l.rename(uid, "Other"), Err(OcaStatus::Locked));
    assert_eq!(l.label(uid, 1, "Amp L"), Err(OcaStatus::Locked));
    assert_eq!(l.home(uid, OWN), Err(OcaStatus::Locked));
    l.found(&stage_box());
    assert_eq!(l.route(uid, 1, source(21, 1)), Err(OcaStatus::Locked));
    let gone: Result<(), _> = l.call(en::REMOVE_DANTE_LINE, &(uid,));
    assert_eq!(gone, Err(OcaStatus::Locked));
    assert_eq!(l.file(), was, "nothing was written");
}

/// What a person reads stands still while nothing changes, though seconds pass and counts rise.
#[test]
fn the_blocks_are_told_again_only_when_something_changed() {
    let mut l = Lines::new("dante-told", 1_000);
    subscribe(&mut l.p, &mut l.dev, l.e, CHANGED);
    l.told();
    for now in (1_000..60_000).step_by(1_000) {
        l.now.store(now, Ordering::Relaxed);
        lock(&l.core).tick(now, now);
        assert!(!l.told().contains(&en::PROP_DANTE_BLOCKS), "at {now} ms");
    }
    let uid = l.add("Amp").unwrap().uid;
    assert!(l.told().contains(&en::PROP_DANTE_BLOCKS));
    l.rename(uid, "Amps").unwrap();
    assert!(l.told().contains(&en::PROP_DANTE_BLOCKS));
}

/// An engine that carries no blocks says so by not doing them.
#[test]
fn an_engine_that_carries_no_blocks_answers_not_implemented() {
    let d = Dir::new("dante-none");
    let core = open(&d);
    let (mut dev, _, _, mut p, h) = rig(&core);
    let e = engine_ono(&h);
    let got: Result<(DanteBlocksEntry,), _> =
        p.call(&mut dev, e, en::GET_DANTE_BLOCKS, &(0u32, 8u16));
    assert_eq!(got, Err(OcaStatus::NotImplemented));
    let got: Result<(DanteLinesEntry,), _> =
        p.call(&mut dev, e, en::GET_DANTE_LINES, &(0u32, 16u16));
    assert_eq!(got, Err(OcaStatus::NotImplemented));
}

/// A block's own name, as the computer at 192.0.2.10 announces it.
fn announced(b: &DanteBlockEntry) -> StreamInfo {
    StreamInfo {
        origin: OWN_AT,
        session_id: 77,
        destination: b.group.parse().unwrap(),
        ..stream(&b.name)
    }
}

const RACK: [u8; 16] = [0x6b; 16];

impl Lines {
    /// Another computer, "Rack", at 192.0.2.11.
    fn rack(tag: &str) -> Lines {
        let l = Lines::new(tag, 100_000);
        let identity = crate::core::Identity {
            aid: RACK,
            caps: ENGINE_CAPS,
        };
        lock(&l.core).carry_lines(0, 0, identity, Ipv4Addr::new(192, 0, 2, 11));
        l
    }

    /// The history, newest last.
    fn said(&self) -> String {
        said(&self.core)
    }
}

/// A document given over AES70 is joined, from a page or another engine of the chain alike (design
/// 7a): PutDanteDocument answers whose holds. One that names two computers is followed: the second
/// stands by for the blocks, and sends those whose home it does not hear; and a block added here
/// while another computer's are announced is refused, saying where.
#[test]
fn a_document_given_is_joined_and_a_second_computer_is_refused_a_block() {
    let mut a = Lines::new("dante-one-a", 100_000);
    let made = a.add("Amp").unwrap();
    let (OcaLongBlob(document),): (OcaLongBlob,) = a.call(en::GET_DANTE_DOCUMENT, &()).unwrap();
    let text = String::from_utf8(document).unwrap();
    let rack = crate::ident::hex(&RACK);
    let two = format!("[[chain.computers]]\nid = \"{rack}\"\nname = \"Rack\"\n\n[chain.changes]");
    let two = text.replacen("[chain.changes]", &two, 1);
    assert!(Document::parse(&two).is_ok(), "{two}");
    let mut l = Lines::rack("dante-one-two");
    l.found_block(&announced(&made));
    let blob = OcaLongBlob(two.into_bytes());
    let done: Result<(u8,), _> = l.call(en::PUT_DANTE_DOCUMENT, &(blob,));
    assert_eq!(done, Ok((dante_document::GIVEN,)));
    assert!(
        lock(&l.core).sends_lines(),
        "two computers: the second carries what it does not hear sent"
    );
    // The same again is the one that is here.
    let mut c = Lines::rack("dante-one-copy");
    let blob = || OcaLongBlob(text.clone().into_bytes());
    assert_eq!(
        c.call(en::PUT_DANTE_DOCUMENT, &(blob(),)),
        Ok((dante_document::GIVEN,))
    );
    assert_eq!(
        c.call(en::PUT_DANTE_DOCUMENT, &(blob(),)),
        Ok((dante_document::KEPT,))
    );
    assert_eq!(c.blocks().blocks.len(), 1);

    let mut b = Lines::rack("dante-one-b");
    b.found_block(&announced(&made));
    assert!(b.add("Amp").is_err());
    let said = b.said();
    assert!(
        said.contains("192.0.2.10 carries the Dante output blocks (Amp): add it there"),
        "{said}"
    );
    // Once that one is gone for good, and its announcement with it, one can be made here.
    lock(&b.core).lost(200_000, 200_000, "sap 192.0.2.10 77");
    assert!(b.add("Amp").is_ok());
}

/// The way back when the computer that carries the lines is gone: this one, chosen. No ID that nobody
/// has here, and not while the other one is heard sending them.
#[test]
fn the_lines_are_carried_here_once_chosen() {
    let mut a = Lines::new("dante-back", 100_000);
    let made = a.add("Amp").unwrap();
    let nobody: Result<(), _> = a.call(en::SET_DANTE_CHAIN, &(vec![[0x33; 16]],));
    assert!(nobody.is_err(), "nobody here has that ID");
    assert!(lock(&a.core).sends_lines());
    // The folder on another computer.
    let identity = crate::core::Identity {
        aid: RACK,
        caps: ENGINE_CAPS,
    };
    lock(&a.core).carry_lines(100_000, 0, identity, Ipv4Addr::new(192, 0, 2, 11));
    assert!(a.blocks().text.contains("sends to the Dante devices"));
    a.now.store(140_000, Ordering::Relaxed);
    let (id, ssrc) = {
        let mut core = lock(&a.core);
        let doc = core.lines().unwrap().document.unwrap().clone();
        let acts = core.take_send_actions();
        let id = acts.iter().find_map(|x| match x {
            crate::send_state::SendAction::Listen {
                id, at: Some(_), ..
            } => Some(*id),
            _ => None,
        });
        (id.unwrap(), doc.lines[0].ssrc())
    };
    let heard = |l: &Lines, now: u64, sends: bool| {
        let its = crate::resolve::LineHeard {
            heard: crate::resolve::Heard {
                from: OWN_AT,
                packets: 100,
                ssrc,
                sequence: 1,
                timestamp: 48,
            },
            sounds: 1,
            age: None,
        };
        let all = if sends { vec![its] } else { Vec::new() };
        l.now.store(now, Ordering::Relaxed);
        lock(&l.core).line_heard(now, now, id, &all, 0);
        lock(&l.core).tick(now, now);
    };
    heard(&a, 141_000, true);
    // Not without the block's home: refused before anything changes, naming the block.
    let refused: Result<(), _> = a.call(en::SET_DANTE_CHAIN, &(vec![RACK],));
    assert!(refused.is_err());
    let words = "it is the home of Amp: give them another home first";
    assert!(a.said().contains(words), "{}", a.said());
    // Beside it, this one stands by while the home is heard sending, and sends once it is not.
    let done: Result<(), _> = a.call(en::SET_DANTE_CHAIN, &(vec![OWN, RACK],));
    assert_eq!(done, Ok(()));
    heard(&a, 142_000, true);
    let standby = anyway_control_face::numbers::dante_line::NOT_OUR_TURN;
    assert_eq!(a.blocks().blocks[0].state, standby, "it stands by");
    let mut opened = false;
    for t in (146_000..160_000).step_by(500) {
        heard(&a, t, false);
        let acts = lock(&a.core).take_send_actions();
        opened |= acts
            .iter()
            .any(|x| matches!(x, crate::send_state::SendAction::Open { .. }));
    }
    assert!(opened, "it sends once the home is heard no more");
    assert_ne!(a.blocks().blocks[0].state, standby);
    let now = a.blocks();
    assert_eq!((now.text.as_str(), now.blocks[0].uid), ("", made.uid));
}

fn a_presence() -> crate::dante::peers::Presence {
    use crate::dante::peers::{Fit, Presence};
    Presence {
        id: Id([0x61; 16]),
        kind: crate::dante::document::Kind::Conductor,
        rank: crate::dante::document::Rank::Secondary,
        max_blocks: 16,
        max_channels: 128,
        sending: vec![Id([1; 16]), Id([2; 16])],
        fits: vec![("Desk".into(), Fit::Within5), ("Vox".into(), Fit::TooLate)],
        digest: 0x1234_5678_9abc_def0,
        changes: 42,
        rebalance: 3,
        cannot_send: true,
    }
}

#[test]
fn presence_round_trips_through_its_entry() {
    let p = a_presence();
    let e = crate::control::presence_entry(&p);
    assert_eq!(e.fits[0].fit, dante_fit::WITHIN_5);
    assert_eq!(e.device_id, [0x61; 16]);
    assert_eq!(crate::control::presence_of(&e), Ok(p));
}

#[test]
fn a_presence_with_a_bad_name_is_refused() {
    let good = crate::control::presence_entry(&a_presence());
    let with = |f: &dyn Fn(&mut DantePresenceEntry)| {
        let mut e = good.clone();
        f(&mut e);
        crate::control::presence_of(&e)
    };
    let bad_name = |e: &mut DantePresenceEntry| e.fits[0].stream = "De\nsk".into();
    assert!(with(&bad_name).is_err(), "a control character");
    let long = |e: &mut DantePresenceEntry| e.fits[1].stream = "x".repeat(300);
    assert!(with(&long).is_err(), "past the text limit");
    assert!(with(&|e| e.kind = 9).is_err());
    assert!(with(&|e| e.rank = 9).is_err());
    assert!(with(&|e| e.device_id = [0; 16]).is_err());
    assert!(with(&|e| e.fits[0].fit = 9).is_err());
    let many = |e: &mut DantePresenceEntry| {
        e.fits = vec![DanteFitEntry::default(); 65];
    };
    assert!(with(&many).is_err(), "65 fits");
    assert!(
        with(&|e| e.sending = vec![[3; 16]; 17]).is_err(),
        "17 blocks"
    );
    assert!(with(&|e| e.sending.push([0; 16])).is_err());
}

#[test]
fn get_dante_presence_tells_the_document_held_and_what_is_sent() {
    let mut l = Lines::new("dante-presence", 100_000);
    l.add("Amp").unwrap();
    let (e,): (DantePresenceEntry,) = l.call(en::GET_DANTE_PRESENCE, &()).unwrap();
    let p = crate::control::presence_of(&e).unwrap();
    let c = lock(&l.core);
    let doc = c.lines().unwrap().document.unwrap();
    assert_eq!(p.id, Id(OWN));
    assert_eq!(p.digest, doc.digest());
    assert_eq!(p.changes, doc.change_total());
    assert_eq!((p.max_blocks, p.max_channels), (16, 128));
    assert_eq!(p, c.presence());
}

/// Methods 3.35, 3.37 and 3.38, by one engine alone: what they change in the document, what the
/// history says, and what is refused.
#[test]
fn take_over_the_order_and_rebalance_over_aes70() {
    let mut l = Lines::new("dante-order", 40_000);
    let (a, b) = (
        l.add("Stage amps").unwrap().uid,
        l.add("Foyer").unwrap().uid,
    );
    let count = |l: &Lines| {
        let core = lock(&l.core);
        let doc = core.lines().unwrap().document.unwrap();
        (doc.block_order(), doc.order.rebalance)
    };
    let order = |l: &mut Lines, uids: Vec<[u8; 16]>, over: bool| -> Result<(), OcaStatus> {
        l.call(en::SET_DANTE_BLOCK_ORDER, &(uids, over))
    };
    order(&mut l, vec![b, a], false).unwrap();
    assert_eq!(count(&l), (vec![Id(b), Id(a)], 0));
    assert!(said(&l.core).contains("the order of the Dante output blocks is Foyer, Stage amps"));
    // Both are sent: nothing is to be taken over, whatever a page asks.
    order(&mut l, vec![a, b], true).unwrap();
    assert_eq!(count(&l), (vec![Id(a), Id(b)], 0));
    for wrong in [vec![a, a], vec![a, [7; 16]]] {
        assert!(order(&mut l, wrong, true).is_err());
    }
    let done: Result<(), _> = l.call(en::REBALANCE_DANTE_BLOCKS, &());
    done.unwrap();
    assert_eq!(count(&l).1, 1);
    let own = lock(&l.core).own_line_id().unwrap().0;
    let done: Result<(), _> = l.call(en::TAKE_OVER_DANTE_BLOCKS, &(own,));
    done.unwrap();
    assert_eq!(count(&l).1, 2);
    // One that nobody has found.
    let nobody: Result<(), _> = l.call(en::TAKE_OVER_DANTE_BLOCKS, &([7u8; 16],));
    assert!(nobody.is_err());
    assert_eq!(count(&l).1, 2);
}
