// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The sets an engine keeps, over AES70: kept over a restart, their limits, files cut short, two
//! people editing one, a deletion while an engine was off; a set recalled; Undo in the list.

use super::*;
use crate::core::Identity;
use anyway_control_face::numbers::routes::{GET_SET, GET_SETS, PUT_SET, TAKE};
use anyway_control_face::numbers::{limits, set_flags, take_result};

const OWN: [u8; 16] = [0x5a; 16];

/// An engine with its ID, and one subscription "Desk" on output 1.
struct Engine {
    d: Dir,
    core: Shared,
    dev: Device,
    p: Peer,
    ono: u32,
}

fn engine_in(d: Dir) -> Engine {
    let core = open(&d);
    lock(&core).set_identity(Identity { aid: OWN, caps: 0 });
    let (mut dev, t, _, mut p, _) = rig(&core);
    if lock(&core).patch().subscriptions.is_empty() {
        add(
            &mut p,
            &mut dev,
            t,
            &endpoint("Desk", &[(1, 1)], 0),
            EpState::Running,
        )
        .unwrap();
    }
    let root = dev.root().ono();
    let tree = dev.tree();
    let ono = *tree
        .children(root)
        .iter()
        .find(|&&o| tree.role(o) == Some(roles::ROUTES))
        .unwrap();
    Engine {
        d,
        core,
        dev,
        p,
        ono,
    }
}

fn engine(tag: &str) -> Engine {
    engine_in(Dir::new(tag))
}

impl Engine {
    fn put(&mut self, set: &SetEntry) -> Result<(), OcaStatus> {
        self.p
            .call(&mut self.dev, self.ono, PUT_SET, &(set.clone(),))
    }
    fn list(&mut self) -> (u32, Vec<SetHeadEntry>) {
        self.p.call(&mut self.dev, self.ono, GET_SETS, &()).unwrap()
    }
    fn get(&mut self, id: [u8; 16]) -> Result<SetEntry, OcaStatus> {
        let got: Result<(SetEntry,), _> = self.p.call(&mut self.dev, self.ono, GET_SET, &(id,));
        got.map(|(s,)| s)
    }
    fn take(&mut self, number: u8, set: [u8; 16]) -> TakeAnswerEntry {
        let t = TakeEntry {
            format: FORMAT,
            number: [number; 8],
            set,
            ..TakeEntry::default()
        };
        let (a,): (TakeAnswerEntry,) = self.p.call(&mut self.dev, self.ono, TAKE, &(t,)).unwrap();
        a
    }
    /// Stopped and started again on its folder.
    fn again(self) -> Engine {
        let Engine { d, core, .. } = self;
        drop(core);
        engine_in(d)
    }
    fn sets_dir(&self) -> PathBuf {
        self.d.0.join(crate::sets::SETS_DIR)
    }
}

/// A set `n` for this engine: output 1 plays "Desk" channel `channel`, output 2 nothing.
fn a_set(n: u8, channel: u16) -> SetEntry {
    SetEntry {
        format: FORMAT,
        id: [n; 16],
        edit: [n.wrapping_add(100); 16],
        name: format!("Set {n}"),
        sends: vec![SetSendEntry {
            name: "Desk".into(),
            channels: vec!["L".into(), "R".into()],
            ..SetSendEntry::default()
        }],
        devices: vec![SetDeviceEntry {
            device_id: OWN,
            name: "Anyway Route test".into(),
            lines: vec![
                SetLine::Route {
                    output: 1,
                    source: Some((0, channel)),
                }
                .entry(),
                SetLine::Route {
                    output: 2,
                    source: None,
                }
                .entry(),
            ],
            ..SetDeviceEntry::default()
        }],
        ..SetEntry::default()
    }
}

/// The next edit of `s`, made from the one it is.
fn edited(s: &SetEntry, edit: u8) -> SetEntry {
    let mut next = s.clone();
    next.earlier.insert(0, s.edit);
    next.earlier.truncate(limits::SET_EARLIER);
    next.edit = [edit; 16];
    next
}

fn deleted(s: &SetEntry, edit: u8) -> SetEntry {
    SetEntry {
        flags: set_flags::DELETED,
        sends: Vec::new(),
        devices: Vec::new(),
        ..edited(s, edit)
    }
}

#[test]
fn a_set_is_kept_over_a_restart_and_read_as_it_was_given() {
    let mut e = engine("sets-restart");
    let (n, none) = e.list();
    assert!(none.is_empty());
    e.put(&a_set(1, 2)).unwrap();
    let (m, heads) = e.list();
    assert!(m != n);
    assert_eq!(heads, [a_set(1, 2).head()]);
    // The same edit again (its answer was lost) is no change.
    e.put(&a_set(1, 2)).unwrap();
    assert_eq!(e.list().0, m);
    let mut e = e.again();
    assert_eq!(e.get([1; 16]).unwrap(), a_set(1, 2));
    assert_eq!(e.get([7; 16]), Err(OcaStatus::ParameterOutOfRange));
}

#[test]
fn an_old_edit_is_refused_and_the_newer_stands() {
    let mut e = engine("sets-two-people");
    let first = a_set(1, 1);
    e.put(&first).unwrap();
    // Two screens read the same edit; the first to save wins.
    let (a, b) = (edited(&first, 31), edited(&first, 32));
    e.put(&a).unwrap();
    assert_eq!(e.put(&b), Err(OcaStatus::InvalidRequest));
    assert_eq!(e.get([1; 16]).unwrap(), a);
    // The page shows both; the one chosen is made from both edits.
    let mut both = edited(&a, 33);
    both.earlier.push(b.edit);
    e.put(&both).unwrap();
    assert_eq!(e.get([1; 16]).unwrap().edit, [33; 16]);
}

#[test]
fn a_set_deleted_while_an_engine_was_off_does_not_come_back() {
    let (mut on, mut off) = (engine("sets-on"), engine("sets-off"));
    let set = a_set(1, 1);
    on.put(&set).unwrap();
    off.put(&set).unwrap();
    // While `off` is off, the set is deleted on `on`.
    let off = off.again();
    let mark = deleted(&set, 40);
    on.put(&mark).unwrap();
    let mut off = off;
    // The page meets `off`'s old set and `on`'s mark: the old one may not go over the mark, the
    // mark goes over the old one.
    assert_eq!(on.put(&set), Err(OcaStatus::InvalidRequest));
    off.put(&mark).unwrap();
    for e in [&mut on, &mut off] {
        let heads = e.list().1;
        assert_eq!(heads.len(), 1);
        assert_eq!(heads[0].flags, set_flags::DELETED);
        assert_eq!(heads[0].lines, 0);
    }
    // Brought back only by a newer edit: the page's Undo of a delete.
    let back = SetEntry {
        earlier: vec![mark.edit, set.edit],
        edit: [41; 16],
        ..set.clone()
    };
    off.put(&back).unwrap();
    assert_eq!(off.again().get([1; 16]).unwrap().edit, [41; 16]);
}

#[test]
fn the_limits_of_number_and_size_refuse_and_change_nothing() {
    let mut e = engine("sets-limits");
    for n in 0..limits::SETS as u8 {
        e.put(&a_set(n + 1, 1)).unwrap();
    }
    let before = e.list();
    assert_eq!(e.put(&a_set(200, 1)), Err(OcaStatus::BufferOverflow));
    assert_eq!(e.list(), before);
    // A set kept may still change, and a mark takes no room of a set.
    e.put(&edited(&a_set(1, 1), 250)).unwrap();
    e.put(&deleted(&a_set(2, 1), 251)).unwrap();
    e.put(&a_set(200, 1)).unwrap();
    // Too many bytes in all: sets of nearly 256 KiB each.
    let mut e = engine("sets-bytes");
    let big = |n: u8| {
        let mut s = a_set(n, 1);
        s.sends[0].channels = vec!["x".repeat(200); 1_200];
        s
    };
    for n in 1..=4 {
        e.put(&big(n)).unwrap();
    }
    assert_eq!(e.put(&big(5)), Err(OcaStatus::BufferOverflow));
    assert_eq!(e.list().1.len(), 4);
    // Past 64 marks the oldest goes: an engine that was off for more deletions may bring that back.
    let mut e = engine("sets-marks");
    for n in 1..=crate::sets::MARKS as u8 + 1 {
        let mut mark = deleted(&a_set(n, 1), 1);
        mark.saved_at.seconds = u64::from(n);
        e.put(&mark).unwrap();
    }
    let heads = e.list().1;
    assert_eq!(heads.len(), crate::sets::MARKS);
    assert!(heads.iter().all(|h| h.id != [1; 16]));
    assert_eq!(
        crate::sets::kept(&e.sets_dir()).unwrap().len(),
        crate::sets::MARKS
    );
}

#[test]
fn a_power_cut_at_any_write_leaves_a_set_whole() {
    let mut e = engine("sets-power");
    let first = a_set(1, 1);
    e.put(&first).unwrap();
    let second = edited(&first, 60);
    e.put(&second).unwrap();
    let dir = e.sets_dir();
    let file = crate::sets::path(&dir, &[1; 16]);
    let bytes = fs::read(&file).unwrap();
    let previous = fs::read(crate::store::with_suffix(&file, ".previous")).unwrap();
    // Each moment of a save: a temporary half written beside it; the previous one being made;
    // the file cut short after the rename, with and without its previous.
    type Cut<'a> = (
        &'a str,
        Option<&'a [u8]>,
        Option<&'a [u8]>,
        Option<SetEntry>,
    );
    let cuts: [Cut; 4] = [
        ("tmp", Some(&bytes), Some(&previous), Some(second.clone())),
        ("previous.tmp", Some(&bytes), None, Some(second.clone())),
        (
            "cut",
            Some(&bytes[..bytes.len() / 2]),
            Some(&previous),
            Some(first.clone()),
        ),
        ("cut alone", Some(&bytes[..7]), None, None),
    ];
    for (what, now, before, read) in cuts {
        let e = engine_in(Dir::new(&format!("sets-power-{}", what.replace(' ', "-"))));
        let dir = e.sets_dir();
        fs::create_dir_all(&dir).unwrap();
        let file = crate::sets::path(&dir, &[1; 16]);
        if let Some(b) = now {
            fs::write(&file, b).unwrap();
        }
        if let Some(b) = before {
            fs::write(crate::store::with_suffix(&file, ".previous"), b).unwrap();
        }
        fs::write(crate::store::with_suffix(&file, ".tmp"), &bytes[..3]).unwrap();
        // Another set beside it reads, whatever this one does.
        crate::sets::save(&dir, &a_set(2, 1)).unwrap();
        let mut e2 = e.again();
        assert_eq!(e2.get([1; 16]).ok(), read, "{what}");
        assert!(e2.get([2; 16]).is_ok(), "{what}");
        // And it is saved again whole: the next start reads the same.
        if let Some(read) = read {
            assert_eq!(e2.again().get([1; 16]).unwrap(), read, "{what}");
        }
    }
}

#[test]
fn a_set_is_recalled_and_recalled_again_there_is_nothing_left_to_do() {
    let mut e = engine("sets-recall");
    e.put(&a_set(1, 2)).unwrap();
    let a = e.take(1, [1; 16]);
    assert!(a.applied);
    let said: Vec<_> = a.results.iter().map(|r| (r.output, r.result)).collect();
    assert_eq!(said, [(1, take_result::DONE), (2, take_result::DONE)]);
    assert_eq!(map_of(&saved(&e.d), 1), [(1, 2)]);
    let (patch, n) = (saved(&e.d), e.list().0);
    let again = e.take(2, [1; 16]);
    assert_eq!(again.undo, [0; 16]);
    assert_eq!(saved(&e.d), patch);
    // The Undo of the first is in the list, for the page.
    let heads = e.list().1;
    let undo = heads
        .iter()
        .find(|h| h.flags & set_flags::UNDO != 0)
        .unwrap();
    assert_eq!((undo.id, undo.take), (a.undo, [1; 8]));
    assert_eq!(e.list().0, n);
    let back = e.take(3, a.undo);
    assert!(back.applied);
    assert_eq!(map_of(&saved(&e.d), 1), [(1, 1)]);
    // A set has no Undo flag from outside.
    let mut made = a_set(3, 1);
    made.flags = set_flags::UNDO;
    assert_eq!(e.put(&made), Err(OcaStatus::ParameterError));
}

#[test]
fn a_device_not_known_yet_is_found_by_its_name_and_another_never() {
    let mut e = engine("sets-by-name");
    let mut by_name = a_set(1, 2);
    by_name.devices[0].device_id = [0; 16];
    let mut other = a_set(2, 2);
    other.devices[0].device_id = [0x77; 16];
    other.devices[0].name = "Anyway Route test".into();
    e.put(&by_name).unwrap();
    e.put(&other).unwrap();
    assert!(e.take(1, [1; 16]).applied);
    assert_eq!(map_of(&saved(&e.d), 1), [(1, 2)]);
    // Another device's lines, under this one's name: nothing of it plays here.
    let before = saved(&e.d);
    let t = TakeEntry {
        format: FORMAT,
        number: [2; 8],
        set: [2; 16],
        ..TakeEntry::default()
    };
    let got =
        e.p.call::<_, (TakeAnswerEntry,)>(&mut e.dev, e.ono, TAKE, &(t,));
    assert_eq!(got.unwrap_err(), OcaStatus::ParameterOutOfRange);
    assert_eq!(saved(&e.d), before);
}

#[test]
fn a_pinned_engine_keeps_no_set_and_a_read_only_one_in_memory() {
    let d = Dir::new("sets-pinned");
    drop(engine_in(Dir(d.0.clone())));
    let core = Arc::new(Mutex::new(Core::open(
        Store::at(d.file()).with_mode(crate::store::Mode::Pinned),
        None,
        "Anyway Route test",
        None,
        (1..=4).map(|n| format!("Out {n}")).collect(),
        true,
        0,
        1_000,
    )));
    let (mut dev, _, _, mut p, _) = rig(&core);
    let ono = objects_routes(&dev);
    let put = p.call::<_, ()>(&mut dev, ono, PUT_SET, &(a_set(1, 1),));
    assert_eq!(put, Err(OcaStatus::Locked));
    let d = Dir::new("sets-read-only");
    let core = Arc::new(Mutex::new(Core::open(
        Store::at(d.file()).with_mode(crate::store::Mode::ReadOnly),
        None,
        "Anyway Route test",
        None,
        (1..=4).map(|n| format!("Out {n}")).collect(),
        true,
        0,
        1_000,
    )));
    let (mut dev, _, _, mut p, _) = rig(&core);
    let ono = objects_routes(&dev);
    p.call::<_, ()>(&mut dev, ono, PUT_SET, &(a_set(1, 1),))
        .unwrap();
    assert!(!d.0.join(crate::sets::SETS_DIR).exists());
}

fn objects_routes(dev: &Device) -> u32 {
    let tree = dev.tree();
    *tree
        .children(dev.root().ono())
        .iter()
        .find(|&&o| tree.role(o) == Some(roles::ROUTES))
        .unwrap()
}

/// What a Take and a set come to at their limits, as bytes on the wire: printed for the memory
/// budget of a small device, which keeps no sets and takes a Take whole.
#[test]
fn the_largest_take_and_set_fit_what_a_session_may_hold() {
    use anyway_control_device::ocp1::to_bytes;
    let long = |n: usize| "x".repeat(n);
    let key = SourceKey {
        device_id: [1; 16],
        uid: long(32),
        name: long(64),
        origin: long(39),
        session_id: u64::MAX,
        channel: 64,
    };
    let take = TakeEntry {
        format: FORMAT,
        number: [1; 8],
        name: long(64),
        lines: (1..=limits::TAKE_LINES as u16)
            .map(|output| TakeLineEntry {
                output,
                to: key.clone(),
                asked: true,
                expects: key.clone(),
            })
            .collect(),
        ..TakeEntry::default()
    };
    let take = to_bytes(&take).unwrap().len();
    println!("a Take of {} lines: {take} bytes", limits::TAKE_LINES);
    assert!(take < limits::SET_BYTES);
}
