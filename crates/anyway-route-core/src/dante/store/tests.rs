// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::super::document::tests::{doc, own, route};
use super::*;

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("anyway-dante-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn store(&self) -> DanteStore {
        DanteStore::beside(&self.0.join("patch.toml"), Mode::Normal)
    }
    fn names(&self) -> Vec<String> {
        let all = std::fs::read_dir(&self.0).unwrap();
        let mut all: Vec<_> = all
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        all.sort();
        all
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_document_is_read_back_as_written_and_the_one_before_is_kept() {
    let d = Dir::new("round");
    assert_eq!(d.store().load(), Loaded::Absent);
    assert!(d.names().is_empty(), "reading writes nothing");
    let (one, two) = (doc(1), doc(2));
    d.store().save(&one).unwrap();
    assert_eq!(d.store().load(), Loaded::Document(Box::new(one.clone())));
    assert_eq!(d.names(), ["dante.toml"]);
    d.store().save(&two).unwrap();
    assert_eq!(d.store().load(), Loaded::Document(Box::new(two)));
    assert_eq!(d.names(), ["dante.toml", "dante.toml.previous"]);
    let previous = d.0.join("dante.toml.previous");
    assert!(matches!(read(&previous), Read::Document(p) if *p == one));
}

#[test]
fn a_damaged_file_comes_back_from_its_copy_and_with_both_gone_that_is_said() {
    let d = Dir::new("damage");
    let (one, two) = (doc(1), doc(2));
    d.store().save(&one).unwrap();
    d.store().save(&two).unwrap();
    let file = d.0.join(DANTE_FILE);
    let whole = std::fs::read_to_string(&file).unwrap();
    // One digit of a group is damage too, though it reads.
    let group = two.lines[0].group.to_string();
    let other = whole.replacen(&group, "239.69.250.250", 1);
    assert!(Document::parse(&other).is_ok());
    for bytes in [other.as_bytes(), b"", b"\xff\xfe", &whole.as_bytes()[..90]] {
        std::fs::write(&file, bytes).unwrap();
        let mut store = d.store();
        let Loaded::Recovered(back, why) = store.load() else {
            panic!("not from the copy: {bytes:?}");
        };
        assert_eq!(*back, one);
        assert!(why.contains(DANTE_FILE));
        // Saved again, the damaged file is not the copy.
        store.save(&back).unwrap();
        assert_eq!(d.store().load(), Loaded::Document(Box::new(one.clone())));
    }
    std::fs::remove_file(&file).unwrap();
    assert!(matches!(d.store().load(), Loaded::Recovered(back, _) if *back == one));

    std::fs::write(&file, "x").unwrap();
    std::fs::write(with_suffix(&file, ".previous"), "y").unwrap();
    let mut store = d.store();
    assert!(matches!(store.load(), Loaded::Lost(_)));
    assert!(d.names().iter().filter(|n| n.contains("damaged")).count() >= 2);
    // Set aside, not deleted; and still said at the next start, until there are lines again.
    assert!(matches!(d.store().load(), Loaded::Lost(why) if why.contains("the lines are lost")));
    store.save(&two).unwrap();
    assert_eq!(d.store().load(), Loaded::Document(Box::new(two)));
}

#[test]
fn a_newer_programs_file_is_left_alone() {
    let d = Dir::new("newer");
    let file = d.0.join(DANTE_FILE);
    let text = "version = 2\nwhat = \"nobody knows yet\"\n";
    std::fs::write(&file, text).unwrap();
    let mut store = d.store();
    assert!(matches!(store.load(), Loaded::NotRead(why, None) if why.contains("version 2")));
    assert!(store.save(&doc(1)).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    assert_eq!(d.names(), [DANTE_FILE]);
}

#[test]
fn a_mode_that_writes_nothing_writes_nothing() {
    let d = Dir::new("pinned");
    d.store().save(&doc(1)).unwrap();
    let file = d.0.join(DANTE_FILE);
    std::fs::write(&file, "x").unwrap();
    for mode in [Mode::Pinned, Mode::ReadOnly] {
        let mut store = DanteStore::beside(&d.0.join("patch.toml"), mode);
        assert!(matches!(store.load(), Loaded::Lost(_)));
        store.save(&doc(2)).unwrap();
        assert_eq!(d.names(), [DANTE_FILE]);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "x");
    }
}

#[test]
fn a_save_that_fails_leaves_the_file_as_it_was() {
    let d = Dir::new("fails");
    let one = doc(1);
    d.store().save(&one).unwrap();
    // A folder where the new file is made.
    std::fs::create_dir(d.0.join("dante.toml.tmp")).unwrap();
    assert!(d.store().save(&doc(2)).is_err());
    assert_eq!(d.store().load(), Loaded::Document(Box::new(one)));
    // What would not read back is not written either.
    let mut bad = doc(1);
    bad.chain.delay_ms = 7;
    std::fs::remove_dir(d.0.join("dante.toml.tmp")).unwrap();
    assert!(d.store().save(&bad).is_err());
    assert!(matches!(d.store().load(), Loaded::Document(_)));
}

#[test]
fn the_id_kept_is_this_copys_own() {
    let d = Dir::new("id");
    assert_eq!(kept_id(&d.0), None);
    let mut with = doc(1);
    route(&mut with, 1, "Stage box : 1", 2);
    d.store().save(&with).unwrap();
    assert_eq!(kept_id(&d.0), Some(own().0));
}

/// Found by the review: 69 of 2,190 lengths read as a whole document with fewer lines or routes.
#[test]
fn a_file_cut_short_anywhere_is_not_taken_for_a_whole_one() {
    let d = Dir::new("cut");
    let mut whole = doc(4);
    route(&mut whole, 1, "Stage box : 1", 2);
    route(&mut whole, 2, "Desk : 1", 1);
    d.store().save(&whole).unwrap();
    d.store().save(&whole).unwrap();
    let file = d.0.join(DANTE_FILE);
    let text = std::fs::read(&file).unwrap();
    // Past the checksum itself only a word on it is cut.
    let last = String::from_utf8_lossy(&text).rfind(CHECKSUM_PREFIX);
    let last = last.unwrap() + CHECKSUM_PREFIX.len() + 8;
    let mut other = 0;
    for cut in 0..text.len() {
        std::fs::write(&file, &text[..cut]).unwrap();
        match read(&file) {
            Read::Document(got) => assert!(*got == whole && cut >= last, "at {cut}"),
            Read::Damaged(..) => other += 1,
            _ => panic!("at {cut}"),
        }
    }
    assert_eq!(other, last);
    std::fs::write(&file, &text[..text.len() / 2]).unwrap();
    assert!(matches!(d.store().load(), Loaded::Recovered(back, _) if *back == whole));
}

/// A file with a checksum that matches, put there by hand or by another program: a line that is
/// here keeps its address.
#[test]
fn a_file_that_moves_a_line_is_not_taken() {
    let d = Dir::new("moved");
    let one = doc(2);
    d.store().save(&one).unwrap();
    let mut moved = one.clone();
    moved.lines[1].group = std::net::Ipv4Addr::new(239, 69, 99, 99);
    d.store().save(&moved).unwrap();
    let loaded = d.store().load();
    let Loaded::Recovered(back, why) = loaded else {
        panic!("{loaded:?}");
    };
    assert_eq!(*back, one);
    assert!(
        why.contains("another address or session for Anyway Out 2"),
        "{why}"
    );
}

/// A file that cannot be read now (a folder in its place stands for a bad sector): the copy before
/// it is sent from, and nothing is written.
#[test]
fn a_file_that_cannot_be_read_is_left_and_its_copy_is_used() {
    let d = Dir::new("unreadable");
    let (one, two) = (doc(1), doc(2));
    d.store().save(&one).unwrap();
    d.store().save(&two).unwrap();
    let file = d.0.join(DANTE_FILE);
    let text = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let mut store = d.store();
    assert!(matches!(store.load(), Loaded::NotRead(_, Some(copy)) if *copy == one));
    assert!(store.save(&two).is_err());
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, text).unwrap();
    assert_eq!(store.load(), Loaded::Document(Box::new(two.clone())));
    store.save(&two).unwrap();
}
