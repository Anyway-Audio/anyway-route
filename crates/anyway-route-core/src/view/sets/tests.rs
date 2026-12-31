// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::book::{Book, Put};
use super::*;
use crate::view::fixtures::*;
use crate::view::lock::Mode;
use crate::view::take::Take;

fn how(name: &str, edit: u8) -> Saving {
    Saving {
        name: name.into(),
        by: "Laptop".into(),
        id: [1; 16],
        edit: [edit; 16],
        ..Saving::default()
    }
}

/// The mockups' system, each device with an ID of its own and each send with a UID.
fn system() -> (Matrix, Vec<Device>) {
    let (_, mut ds) = mockup_system();
    for (i, d) in ds.iter_mut().enumerate() {
        let mut info = d.info.clone().unwrap_or_default();
        info.aid = [i as u8 + 1; 16];
        d.info = Some(info);
        for s in &mut d.send_states {
            s.uid = format!("send-{}", s.endpoint);
        }
    }
    drawn(ds)
}

fn all(m: &Matrix, ds: &[Device]) -> SetEntry {
    let (set, left) = save(m, ds, &Scope::All, &[], &how("Show open", 1));
    assert!(left.is_empty(), "{left:?}");
    set
}

fn against(set: &SetEntry, m: &Matrix, ds: &[Device]) -> Compared {
    compare(set, m, ds, &Scope::All)
}

/// The first receiving output that plays something: its device, its number, and its subscription
/// taken away.
fn silence(ds: &mut [Device]) -> (String, u16) {
    for d in ds.iter_mut() {
        let subs = super::super::subscriptions_of(d);
        let Some(s) = subs.iter().find(|s| s.on && !s.map.is_empty()) else {
            continue;
        };
        let (id, output) = (s.id, s.map[0].1.index);
        d.endpoints
            .as_mut()
            .unwrap()
            .retain(|e| e.id_internal != id);
        return (d.id.clone(), output);
    }
    panic!("nothing plays");
}

#[test]
fn what_was_saved_is_as_now_and_silence_is_in_it() {
    let (m, ds) = system();
    let set = all(&m, &ds);
    let outputs: usize = receivers(&m, &ds).iter().map(|x| x.1.len()).sum();
    assert_eq!(set.line_count(), outputs);
    let nothing = |l: &SetLineEntry| matches!(l.read(), Some(SetLine::Route { source: None, .. }));
    assert!(set.devices.iter().flat_map(|d| &d.lines).any(nothing));
    let c = against(&set, &m, &ds);
    assert_eq!((c.right, c.words().as_str()), (outputs, "as now"), "{c:?}");
}

#[test]
fn a_recall_plans_what_differs_and_only_in_edit() {
    let (m, mut ds) = system();
    let set = all(&m, &ds);
    let (id, output) = silence(&mut ds);
    let (m, ds) = drawn(ds);
    let c = against(&set, &m, &ds);
    assert!(!c.differs.is_empty() && c.left_out.is_empty(), "{c:?}");
    assert!(c
        .changes
        .iter()
        .any(|x| x.device == id && x.output == output));
    assert!(c.differs.iter().all(|x| x.now == "off" && x.to != "off"));
    let mut t = Take::default();
    assert_eq!(t.recall(&m, &ds, &c.changes).0, 0, "Locked");
    t.press("Locked", 1, 1, true);
    assert_eq!(t.mode(), Mode::Edit);
    assert_eq!(t.recall(&m, &ds, &c.changes), (c.changes.len(), vec![]));
    // Again: the same, not twice.
    t.recall(&m, &ds, &c.changes);
    assert_eq!(t.count(), c.changes.len());
    // What is planned is a set of its own.
    let (small, _) = save(&m, &ds, &Scope::Planned, &t.planned(), &how("Small", 2));
    assert_eq!(small.line_count(), c.changes.len());
    assert_eq!(against(&small, &m, &ds).differs, c.differs);
}

#[test]
fn a_device_that_is_not_here_is_left_out_and_said() {
    let (m, mut ds) = system();
    let set = all(&m, &ds);
    let (id, _) = silence(&mut ds.clone());
    let d = ds.iter_mut().find(|d| d.id == id).unwrap();
    d.reachable = false;
    let name = d.name.clone();
    let lines = |s: &SetEntry| {
        s.devices
            .iter()
            .find(|d| d.name == name)
            .unwrap()
            .lines
            .len()
    };
    let n = lines(&set);
    let (m, mut ds) = drawn(ds);
    let c = against(&set, &m, &ds);
    assert!(
        c.left_out.contains(&format!("{name} is not reachable")),
        "{c:?}"
    );
    assert!(c.changes.iter().all(|x| x.device != id));
    // Saved over meanwhile, its lines stay as they were.
    let over = edited(&set, &m, &ds, &[], &how("Show open", 2));
    assert_eq!(lines(&over), n);
    assert_eq!(over.earlier, [[1; 16]]);
    // Another device at its address is not it.
    let d = ds.iter_mut().find(|d| d.id == id).unwrap();
    d.reachable = true;
    d.info.as_mut().unwrap().aid = [99; 16];
    let (m, ds) = drawn(ds);
    let c = against(&set, &m, &ds);
    assert!(c.left_out.contains(&format!("{name} not found")), "{c:?}");
}

/// A stream that is followed by its send's own ID when it is renamed, and by its name alone, which
/// is said, when the set has no more than that.
#[test]
fn a_send_is_found_by_its_id_then_by_its_name() {
    let (m, mut ds) = system();
    let mut set = all(&m, &ds);
    silence(&mut ds);
    let (m, mut ds) = drawn(ds);
    let c = against(&set, &m, &ds);
    let send = c.changes[0].to.clone().unwrap();
    for s in &mut set.sends {
        s.device_id = [0; 16];
        s.uid.clear();
        s.session_id = 0;
    }
    let by_name = against(&set, &m, &ds);
    assert!(by_name.differs.iter().all(|x| x.by_name), "{by_name:?}");
    let set = all(&m, &ds);
    let from = ds.iter_mut().find(|d| d.id == send.device).unwrap();
    for s in from.send_states.iter_mut().filter(|s| s.name == send.name) {
        s.name = "Renamed".into();
    }
    let (m, ds) = drawn(ds);
    let of = set.sends.iter().find(|s| s.name == send.name);
    let f = Finder::new(&set, &m, &ds);
    if let Some(e) = of {
        let (row, by_name) = f.row(e, 1).unwrap();
        assert_eq!((row.name.as_str(), by_name), ("Renamed", false));
        assert_eq!(
            f.row(e, 99).unwrap_err(),
            "Renamed has no channel 99".to_string()
        );
    }
}

#[test]
fn a_line_of_a_newer_version_is_kept_and_left_out() {
    let (m, ds) = system();
    let mut set = all(&m, &ds);
    let odd = SetLineEntry {
        kind: 200,
        data: vec![1, 2, 3],
    };
    set.devices[0].lines.push(odd.clone());
    assert_eq!(against(&set, &m, &ds).left_out.len(), 1);
    let over = edited(&set, &m, &ds, &[], &how("Show open", 2));
    assert!(over.devices[0].lines.contains(&odd));
    assert_eq!(over.line_count(), set.line_count());
}

#[test]
fn copies_are_made_alike_and_a_clash_is_told() {
    let c = |k: &str, edit: u8, from: &[u8]| {
        let from = from.iter().map(|e| [*e; 16]).collect();
        (k.to_string(), [edit; 16], from)
    };
    let give = |edit: u8, to: &[&str]| {
        Some(Alike::Give {
            edit: [edit; 16],
            to: to.iter().map(|k| k.to_string()).collect(),
        })
    };
    assert_eq!(alike(&[c("a", 1, &[]), c("b", 1, &[])], &[]), None);
    assert_eq!(
        alike(&[c("a", 1, &[]), c("b", 2, &[1])], &[]),
        give(2, &["a"])
    );
    assert_eq!(alike(&[c("a", 1, &[])], &["b".into()]), give(1, &["b"]));
    let clash = [c("a", 2, &[1]), c("b", 3, &[1])];
    assert_eq!(
        alike(&clash, &[]),
        Some(Alike::Clash(vec![[2; 16], [3; 16]]))
    );
    assert_eq!(alike(&[], &[]), None);
}

#[test]
fn an_edit_names_those_before_it_and_undo_comes_after() {
    let (m, ds) = system();
    let set = all(&m, &ds);
    let mut last = set.clone();
    for n in 2..14 {
        last = renamed(&last, true, &how("Doors", n));
    }
    assert_eq!(last.earlier.len(), EARLIER);
    assert_eq!(
        (last.earlier[0], last.flags),
        ([12; 16], set_flags::PROTECTED)
    );
    let gone = deleted(&last, &how("", 20));
    assert_eq!((gone.line_count(), gone.flags), (0, set_flags::DELETED));
    assert_eq!(gone.name, "Doors");
    let back = restored(&last, &gone, &how("", 21));
    assert_eq!(back.earlier[0], [20; 16]);
    assert_eq!(
        (back.line_count(), back.flags),
        (last.line_count(), last.flags)
    );
    assert!(name_problem(&"x".repeat(65)).is_some());
    assert_eq!(name_problem("Doors"), None);
}

/// Engines that keep sets, as the book's calls find them.
struct Kept(Vec<(String, Vec<SetEntry>)>);

impl Kept {
    fn put(&mut self, puts: Vec<Put>) -> usize {
        let n = puts.len();
        for p in puts {
            let (_, sets) = self.0.iter_mut().find(|x| x.0 == p.engine).unwrap();
            // As an engine does: refused unless it is made from what is held.
            let held = sets.iter().position(|s| s.id == p.set.id);
            if let Some(i) = held {
                assert!(p.set.earlier.contains(&sets[i].edit), "an old edit");
                sets.remove(i);
            }
            sets.push(p.set);
        }
        n
    }

    fn book(&self) -> Book {
        let mut b = Book::default();
        for (engine, sets) in &self.0 {
            b.listed(engine, sets.iter().map(SetEntry::head).collect());
        }
        while let Some((engine, id, edit)) = b.wants() {
            let (_, sets) = self.0.iter().find(|x| x.0 == engine).unwrap();
            let its = sets.iter().find(|s| s.id == id).cloned();
            b.read(&engine, edit, its);
        }
        b
    }

    fn names(&self, m: &Matrix, ds: &[Device]) -> Vec<String> {
        let list = self.book().list(m, ds);
        list.into_iter().map(|r| r.name).collect()
    }
}

fn drawing(from: u8) -> impl FnMut() -> [u8; 16] {
    let mut n = from;
    move || {
        n += 1;
        [n; 16]
    }
}

#[test]
fn every_engine_gets_every_set_and_nothing_is_written_twice() {
    let (m, ds) = system();
    let mut kept = Kept(["a", "b", "c"].map(|k| (k.to_string(), Vec::new())).into());
    let set = all(&m, &ds);
    // Saved while c was off.
    let mut puts = kept.book().everywhere(&set);
    puts.pop();
    kept.put(puts);
    let b = kept.book();
    let row = &b.list(&m, &ds)[0];
    assert_eq!(
        (row.name.as_str(), row.now, row.read),
        ("Show open", true, true)
    );
    assert_eq!(kept.put(b.sync(&mut drawing(50))), 1);
    assert_eq!(kept.put(kept.book().sync(&mut drawing(60))), 0);
    // Deleted while c is off again, and not back when it returns.
    let (mut gone, was) = kept.book().delete(&set.id, &how("", 9)).unwrap();
    assert_eq!(was, set);
    gone.pop();
    kept.put(gone);
    assert!(kept.names(&m, &ds).is_empty());
    assert_eq!(kept.put(kept.book().sync(&mut drawing(70))), 1);
    assert!(kept.0.iter().all(|x| x.1[0].flags == set_flags::DELETED));
}

#[test]
fn two_changes_at_once_are_both_kept() {
    let (m, ds) = system();
    let first = all(&m, &ds);
    let mine = renamed(&first, false, &how("Show open", 2));
    let mut theirs = renamed(&first, false, &how("Show open", 3));
    theirs.saved_at.seconds += 5;
    let two = |x: &SetEntry, y: &SetEntry| {
        Kept(vec![
            ("a".into(), vec![x.clone()]),
            ("b".into(), vec![y.clone()]),
        ])
    };
    let mut kept = two(&mine, &theirs);
    kept.put(kept.book().sync(&mut drawing(50)));
    assert_eq!(kept.names(&m, &ds), ["Show open", "Show open (2)"]);
    assert_eq!(kept.put(kept.book().sync(&mut drawing(80))), 0);
    // A change stands against a deletion.
    let mut kept = two(&mine, &deleted(&first, &how("", 4)));
    kept.put(kept.book().sync(&mut drawing(50)));
    assert_eq!(kept.names(&m, &ds), ["Show open"]);
    assert_eq!(kept.put(kept.book().sync(&mut drawing(80))), 0);
}

#[test]
fn a_set_not_read_is_listed_and_nothing_is_made_of_it() {
    let (m, ds) = system();
    let mut b = Book::default();
    assert!(!b.kept());
    b.listed("a", vec![all(&m, &ds).head()]);
    b.listed("b", Vec::new());
    let row = &b.list(&m, &ds)[0];
    assert_eq!(
        (row.read, row.now, row.differs.as_str()),
        (false, false, "")
    );
    let (engine, _, edit) = b.wants().unwrap();
    b.read(&engine, edit, None);
    assert_eq!(b.wants(), None, "not asked for again");
    assert!(b.sync(&mut drawing(50)).is_empty());
    b.only(&["b".into()]);
    assert!(b.list(&m, &ds).is_empty() && b.kept());
}

/// Two senders of one name and one address: a send is written with its own device's session, or
/// with none.
#[test]
fn a_send_has_its_own_session_not_its_twins() {
    let (_, mut ds) = system();
    let seen = |id, own, s: &crate::view::Send| StreamSeenEntry {
        name: s.name.clone(),
        origin: "192.0.2.7".into(),
        session_id: id,
        destination: s.destination.clone(),
        own,
        ..StreamSeenEntry::default()
    };
    let has = |d: &Device| super::super::sends_of(d).into_iter().next();
    let i = ds.iter().position(|d| has(d).is_some()).unwrap();
    let s = has(&ds[i]).unwrap();
    for d in &mut ds {
        d.streams_seen.retain(|x| x.name != s.name);
        d.streams_seen.insert(0, seen(1, false, &s));
    }
    ds[i].streams_seen.push(seen(2, true, &s));
    let entry = |ds: &[Device]| {
        let (m, ds) = drawn(ds.to_vec());
        let rows = rows_of(&m);
        let its = |r: &&RowAt| r.device == ds[i].id && r.name == s.name;
        send_entry(&ds, &rows, rows.iter().find(its).unwrap()).session_id
    };
    assert_eq!(entry(&ds), 2);
    ds[i].streams_seen.last_mut().unwrap().own = false;
    assert_eq!(entry(&ds), 0, "either could be it");
    ds[i].streams_seen.pop();
    assert_eq!(entry(&ds), 1);
}

#[test]
fn a_file_brings_back_what_is_gone_and_replaces_what_differs() {
    let (m, ds) = system();
    let one = all(&m, &ds);
    let mut book = Book::default();
    let mut held: Vec<SetEntry> = Vec::new();
    let put = |book: &mut Book, held: &mut Vec<SetEntry>, puts: Vec<Put>| {
        for p in puts {
            // As an engine does: only what comes after the edit it holds.
            let was = held.iter().position(|s| s.id == p.set.id);
            if let Some(i) = was {
                assert!(p.set.earlier.contains(&held[i].edit), "refused");
                held.remove(i);
            }
            held.push(p.set);
        }
        book.listed("a", held.iter().map(SetEntry::head).collect());
        while let Some((engine, id, edit)) = book.wants() {
            let set = held.iter().find(|s| s.id == id).cloned();
            book.read(&engine, edit, set);
        }
    };
    put(&mut book, &mut held, vec![]);
    let puts = book.load(std::slice::from_ref(&one), &mut drawing(40));
    assert_eq!(puts.len(), 1);
    put(&mut book, &mut held, puts);
    let file = book.all();
    assert_eq!(file, std::slice::from_ref(&one));
    assert_eq!(book.loading(&file), (0, 0));
    assert!(book.load(&file, &mut drawing(50)).is_empty());
    // Renamed since: the file's replaces it.
    let puts = book.everywhere(&renamed(&one, false, &how("Later", 9)));
    put(&mut book, &mut held, puts);
    assert_eq!(book.loading(&file), (0, 1));
    let puts = book.load(&file, &mut drawing(60));
    put(&mut book, &mut held, puts);
    assert_eq!(book.all()[0].name, "Show open");
    // Deleted since: it is back.
    let (puts, _) = book.delete(&one.id, &how("", 10)).unwrap();
    put(&mut book, &mut held, puts);
    assert!(book.all().is_empty());
    assert_eq!(book.loading(&file), (1, 0));
    let puts = book.load(&file, &mut drawing(70));
    put(&mut book, &mut held, puts);
    assert_eq!(book.all().len(), 1);
    // Another of the same name gets a number.
    let mut other = one.clone();
    (other.id, other.edit) = ([77; 16], [78; 16]);
    let puts = book.load(&[other], &mut drawing(80));
    put(&mut book, &mut held, puts);
    let names: Vec<String> = book.all().into_iter().map(|s| s.name).collect();
    assert!(names.contains(&"Show open (2)".into()), "{names:?}");
}
