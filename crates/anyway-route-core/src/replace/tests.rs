// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::ident::device_id;
use crate::patch::{Card, CardKind, MapEntry, PathEntry, SendStream, Subscription};
use crate::store::{Loaded, Mode, Store};

const FOH: [u8; 16] = [0xf0; 16];

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("route-replace-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn patch(&self) -> PathBuf {
        self.0.join("patch.toml")
    }

    fn all(&self) -> BTreeMap<String, String> {
        let files = std::fs::read_dir(&self.0).unwrap().map(|f| f.unwrap());
        files
            .map(|f| {
                let name = f.file_name().into_string().unwrap();
                (name, std::fs::read_to_string(f.path()).unwrap())
            })
            .collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn out(n: usize, what: &str) -> Vec<String> {
    (1..=n).map(|i| format!("{what} {i}")).collect()
}

/// FOH: two sends, one route on output 3 of four.
fn foh() -> Patch {
    let mut p = Patch::new("FOH", Some("Old card"), out(4, "FOH out"));
    p.inputs = out(2, "FOH in");
    p.sends_on_card = Some(false);
    p.subscriptions.push(Subscription {
        id: 1,
        label: String::new(),
        name: "Stage : 1".into(),
        identity: None,
        follow: None,
        enabled: true,
        last_ptp: false,
        redundant_set: 0,
        delay_us: None,
        map: vec![MapEntry {
            channel: 1,
            output: 3,
        }],
        paths: vec![PathEntry {
            endpoint: 1,
            sdp: None,
        }],
    });
    for n in 2..4u32 {
        p.sends.push(SendStream {
            id: n,
            uid: format!("{n:032x}"),
            session_id: n.into(),
            name: format!("FOH : {n}"),
            enabled: true,
            group: std::net::Ipv4Addr::new(239, 69, 1, n as u8),
            port: 5004,
            sources: vec![1],
            format: Default::default(),
        });
    }
    p.last_id = 3;
    p
}

fn spare() -> Patch {
    let mut p = Patch::new("Spare", Some("New card"), out(2, "Spare out"));
    p.inputs = out(6, "Spare in");
    p.sends_on_card = Some(false);
    p
}

fn taken(number: u64) -> Taken {
    let text = text_of(&foh()).unwrap();
    let p = in_its_place(&text, &spare()).unwrap();
    let place = Place {
        device_id: FOH,
        number,
        ..Place::default()
    };
    Taken::new(place, Some(&p), "streams = \"Stage\"\n").unwrap()
}

/// A spare that ran before, with files of its own.
fn ran(d: &Dir) {
    let s = Store::at(d.patch());
    s.save(&spare()).unwrap();
    s.save(&spare()).unwrap();
    device_id(&d.0, true);
}

fn loaded(d: &Dir) -> Patch {
    match Store::at(d.patch()).with_mode(Mode::Normal).load() {
        Loaded::Patch(p) => p,
        _ => panic!("no patch"),
    }
}

#[test]
fn the_others_routes_and_names_on_this_computers_sound_device() {
    let p = in_its_place(&text_of(&foh()).unwrap(), &spare()).unwrap();
    assert_eq!(
        (p.name.as_str(), p.device.as_deref()),
        ("FOH", Some("New card"))
    );
    assert_eq!(p.subscriptions, foh().subscriptions);
    assert_eq!(p.sends, foh().sends);
    assert_eq!(p.outputs, out(4, "FOH out"));
    assert_eq!(p.inputs[..2], out(2, "FOH in"));
    assert_eq!(p.inputs[2..], out(6, "Spare in")[2..]);

    // A virtual card with more channels than the other one had.
    let mut here = spare();
    here.outputs = out(8, "Spare out");
    here.card = Some(Card {
        kind: CardKind::Virtual,
        outputs: 8,
        inputs: 6,
    });
    let p = in_its_place(&text_of(&foh()).unwrap(), &here).unwrap();
    assert_eq!(p.card, here.card);
    assert_eq!(p.outputs[4..], here.outputs[4..]);

    assert!(in_its_place("version = 99\n", &here).is_err());
    assert!(in_its_place("", &here).is_err());
}

#[test]
fn a_place_taken_is_carried_out_once_and_what_was_there_is_kept() {
    let d = Dir::new("carry");
    ran(&d);
    let before = d.all();
    assert_eq!(carry_out(&d.patch()).unwrap(), None);
    taken(7).save(&d.0).unwrap();
    assert!(carry_out(&d.patch()).unwrap().is_some());

    assert_eq!(loaded(&d).name, "FOH");
    assert_eq!(device_id(&d.0, false).0, FOH);
    let (place, said) = place_of(&d.0, FOH);
    assert_eq!((place.number, place.silent, said), (7, false, None));
    let after = d.all();
    assert!(!after.contains_key(TAKEN_FILE));
    assert!(after["labels.toml"].contains("Stage"));
    assert_eq!(after["patch.toml"], after["patch.toml.previous"]);
    for file in ["patch.toml", "patch.toml.previous", "device-id"] {
        assert_eq!(after[&format!("{file}.before-place")], before[file]);
    }

    // The deletion failed: the file is there again, and a person has routed since.
    let mut now = loaded(&d);
    now.subscriptions.clear();
    Store::at(d.patch()).save(&now).unwrap();
    taken(7).save(&d.0).unwrap();
    assert_eq!(carry_out(&d.patch()).unwrap(), None);
    assert!(loaded(&d).subscriptions.is_empty());
    assert!(!d.0.join(TAKEN_FILE).exists());
}

/// The power is lost after any of the writes: the next start ends with the same files.
#[test]
fn cut_short_anywhere_the_next_start_finishes_it() {
    let whole = Dir::new("whole");
    ran(&whole);
    let own = whole.all();
    taken(7).save(&whole.0).unwrap();
    carry_out(&whole.patch()).unwrap();
    let whole = whole.all();
    // In the order they are written.
    let order = [
        "patch.toml",
        "patch.toml.previous",
        "labels.toml",
        "device-id",
        "place",
    ];
    for cut in 0..=order.len() {
        let d = Dir::new("cut");
        for (name, text) in &own {
            std::fs::write(d.0.join(name), text).unwrap();
        }
        for name in &order[..cut] {
            if let Some(was) = own.get(*name) {
                std::fs::write(d.0.join(format!("{name}.before-place")), was).unwrap();
            }
            std::fs::write(d.0.join(name), &whole[*name]).unwrap();
        }
        taken(7).save(&d.0).unwrap();
        carry_out(&d.patch()).unwrap();
        assert_eq!(d.all(), whole, "cut after {cut} writes");
    }
}

#[test]
fn a_damaged_file_changes_nothing_and_is_said() {
    let d = Dir::new("damaged");
    ran(&d);
    taken(7).save(&d.0).unwrap();
    let file = d.0.join(TAKEN_FILE);
    let text = std::fs::read_to_string(&file)
        .unwrap()
        .replace("FOH", "F0H");
    std::fs::write(&file, text).unwrap();
    let before = d.all();
    assert!(carry_out(&d.patch()).is_err());
    assert_eq!(d.all(), before);
}

/// A new identity: no patch, so that the next start makes one, and an ID of its own.
#[test]
fn a_new_identity_leaves_no_patch() {
    let d = Dir::new("new");
    ran(&d);
    let place = Place {
        device_id: [3; 16],
        ..Place::default()
    };
    Taken::new(place, None, "").unwrap().save(&d.0).unwrap();
    carry_out(&d.patch()).unwrap();
    assert!(matches!(Store::at(d.patch()).load(), Loaded::Absent));
    assert_eq!(device_id(&d.0, false).0, [3; 16]);
    assert!(d.0.join("patch.toml.before-place").exists());
}

#[test]
fn a_place_file_of_another_id_is_not_this_computers() {
    let d = Dir::new("other-id");
    let place = Place {
        device_id: FOH,
        number: 9,
        silent: true,
        ..Place::default()
    };
    place.save(&d.0).unwrap();
    assert!(place_of(&d.0, FOH).0.silent);
    let (place, said) = place_of(&d.0, [1; 16]);
    assert_eq!((place.number, place.silent, said), (0, false, None));
    std::fs::write(d.0.join("place"), "number = 9").unwrap();
    assert!(place_of(&d.0, FOH).1.is_some());
}

fn read_at(id: u8, name: &str, unix_ms: u64) -> Device {
    let patch = Patch {
        name: name.into(),
        ..foh()
    };
    device(
        ([id; 16], 1),
        "1.0".into(),
        text_of(&patch).unwrap(),
        String::new(),
        unix_ms,
    )
    .unwrap()
}

#[test]
fn places_are_kept_written_only_when_they_change_and_the_oldest_go() {
    let d = Dir::new("kept");
    let dir = folder(&d.patch()).unwrap();
    assert!(kept(&dir).is_empty());
    assert!(keep(&dir, read_at(1, "FOH", 10), None).unwrap());
    assert!(!keep(&dir, read_at(1, "FOH", 20), None).unwrap());
    assert_eq!(kept(&dir)[0].devices[0].read_unix_ms, 10);
    assert!(keep(&dir, read_at(1, "FOH 2", 30), None).unwrap());
    assert!(keep(&dir, read_at(1, "FOH 2", 40), Some("lines".into())).unwrap());
    for n in 2..=PLACES as u8 + 1 {
        keep(&dir, read_at(n, "More", 100 + u64::from(n)), None).unwrap();
    }
    let all = kept(&dir);
    assert_eq!(all.len(), PLACES);
    assert!(all.iter().all(|s| s.devices[0].device_id != [1; 16]));
    // One damaged is passed over.
    std::fs::write(files(&dir)[0].clone(), "{").unwrap();
    assert_eq!(kept(&dir).len(), PLACES - 1);
}

#[test]
fn the_system_is_its_own_place_first_then_the_newest_kept_and_the_names_of_the_rest() {
    let one = |d: Device, lines: Option<&str>| System {
        made_unix_ms: d.read_unix_ms,
        devices: vec![d],
        lines: lines.map(String::from),
        ..System::default()
    };
    let own = one(read_at(1, "Here", 50), None);
    let found = BTreeMap::from([([2; 16], "FOH".into()), ([9; 16], "Old version".into())]);
    let kept = vec![
        one(read_at(1, "Here, long ago", 5), None),
        one(read_at(2, "FOH", 10), Some("old")),
        one(read_at(3, "Stage", 20), Some("new")),
    ];
    let s = join((own, found), kept);
    let names: Vec<&str> = s.devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["Here", "Stage", "FOH"]);
    assert_eq!(s.lines.as_deref(), Some("new"));
    assert_eq!(s.missing, ["Old version"]);
    assert_eq!(System::parse(&s.to_text().unwrap()), Ok(s));
}
