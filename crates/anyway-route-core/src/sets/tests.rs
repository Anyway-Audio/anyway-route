// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use anyway_control_face::numbers::set_flags;
use anyway_control_face::wire::{SetDeviceEntry, SetLine, SetLineEntry, SetSendEntry, FORMAT};
use std::fs;

/// A set of one device and one send, with a line of a kind that is not known.
pub(crate) fn a_set() -> SetEntry {
    SetEntry {
        format: FORMAT,
        id: [1; 16],
        edit: [2; 16],
        name: "Monday \u{e9}".into(),
        sends: vec![SetSendEntry {
            device_id: [3; 16],
            device_name: "Stagebox A".into(),
            uid: "a-send".into(),
            name: "Keys".into(),
            origin: "192.0.2.7".into(),
            session_id: 77,
            channels: vec!["Left".into(), "Right".into()],
        }],
        devices: vec![SetDeviceEntry {
            name: "Monitors".into(),
            lines: vec![
                SetLine::Route {
                    output: 1,
                    source: Some((0, 2)),
                }
                .entry(),
                SetLineEntry {
                    kind: 200,
                    data: vec![1, 2, 3],
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// `bytes` are those of `tests/golden/kept/<name>` (UPDATE_GOLDEN=1 writes it, for a new format only).
pub(crate) fn golden(name: &str, bytes: &[u8]) {
    let kept = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/kept");
    let file = kept.join(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::write(&file, bytes).unwrap();
    }
    assert!(fs::read(&file).unwrap() == bytes, "{name} changed");
}

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("anyway-sets-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_set_is_read_as_it_was_written_unknown_lines_too() {
    let bytes = to_file(&a_set()).unwrap();
    assert_eq!(bytes[0], FORMAT);
    // The bytes of format 1: a later program must go on reading them.
    golden("format-1.set", &bytes);
    assert_eq!(from_file(&bytes), Ok(a_set()));
    let mut large = a_set();
    large.sends[0].channels = vec!["x".repeat(255); 1_100];
    assert_eq!(to_file(&large), Err("the set is too large"));
}

/// Cut at any byte, one byte changed, or one more: damaged, never a set, never a panic.
#[test]
fn a_file_cut_short_or_changed_is_no_set() {
    let bytes = to_file(&a_set()).unwrap();
    for n in 0..bytes.len() {
        let cut = from_file(&bytes[..n]);
        assert!(matches!(cut, Err(SetError::Damaged(_))), "{n}");
        let mut other = bytes.clone();
        other[n] ^= 0x10;
        let changed = from_file(&other);
        assert!(matches!(changed, Err(SetError::Damaged(_))), "{n}");
    }
    let mut more = bytes.clone();
    more.push(0);
    assert!(from_file(&more).is_err());
    assert!(from_file(&vec![1; SET_BYTES + CRC + 1]).is_err());
    // Whole, by its checksum, and of a later format.
    let mut later = bytes[..bytes.len() - CRC].to_vec();
    later[0] = 9;
    later.extend(crc32(&later).to_be_bytes());
    assert_eq!(from_file(&later), Err(SetError::Newer(9)));
}

#[test]
fn a_damaged_file_gives_the_one_before_and_does_not_take_its_place() {
    let d = Dir::new("previous");
    let dir = d.0.as_path();
    let id = [1; 16];
    assert_eq!(kept(dir).unwrap(), Vec::<[u8; 16]>::new());
    assert_eq!(load(dir, &id), Loaded::Absent);
    let first = a_set();
    save(dir, &first).unwrap();
    let mut second = a_set();
    (second.edit, second.earlier) = ([5; 16], vec![first.edit]);
    save(dir, &second).unwrap();
    assert_eq!(load(dir, &id), Loaded::Set(second.clone()));
    assert_eq!(kept(dir).unwrap(), [id]);

    // Half-written: a leftover temporary is passed over, a file cut short gives the previous one.
    let file = path(dir, &id);
    fs::write(with_suffix(&file, ".tmp"), b"half").unwrap();
    let whole = fs::read(&file).unwrap();
    fs::write(&file, &whole[..whole.len() / 2]).unwrap();
    assert_eq!(kept(dir).unwrap(), [id]);
    assert!(matches!(load(dir, &id), Loaded::Previous(s, _) if s == first));
    // Set aside, the previous one still stands; and so after the next save.
    assert!(set_aside(dir, &id).unwrap().is_some());
    assert_eq!(kept(dir).unwrap(), [id]);
    assert!(matches!(load(dir, &id), Loaded::Previous(s, _) if s == first));
    fs::write(&file, b"damaged").unwrap();
    save(dir, &second).unwrap();
    assert_eq!(load(dir, &id), Loaded::Set(second.clone()));
    fs::remove_file(&file).unwrap();
    assert!(matches!(load(dir, &id), Loaded::Previous(s, _) if s == first));

    // Another set's file under this name is not this set.
    let mut other = a_set();
    other.id = [7; 16];
    save(dir, &other).unwrap();
    fs::copy(path(dir, &[7; 16]), &file).unwrap();
    fs::remove_file(with_suffix(&file, ".previous")).unwrap();
    assert!(matches!(load(dir, &id), Loaded::Damaged(_)));
}

#[test]
fn a_later_programs_set_is_left_alone() {
    let d = Dir::new("later");
    let dir = d.0.as_path();
    save(dir, &a_set()).unwrap();
    let file = path(dir, &[1; 16]);
    let mut later = fs::read(&file).unwrap();
    later.truncate(later.len() - CRC);
    later[0] = 2;
    later.extend(crc32(&later).to_be_bytes());
    fs::write(&file, &later).unwrap();
    assert!(matches!(load(dir, &[1; 16]), Loaded::LeftAlone(_)));
    assert!(save(dir, &a_set()).is_err());
    assert_eq!(fs::read(&file).unwrap(), later);
}

/// The mark of a deleted set is a file like the others.
#[test]
fn the_mark_of_a_deleted_set_is_kept() {
    let mark = SetEntry {
        format: FORMAT,
        id: [1; 16],
        edit: [3; 16],
        flags: set_flags::DELETED,
        ..Default::default()
    };
    assert_eq!(from_file(&to_file(&mark).unwrap()), Ok(mark));
}

/// Two engines whose patch files are in one folder keep their sets apart.
#[test]
fn each_patch_file_has_a_folder_of_its_own() {
    let of = |p: &str| folder(Path::new(p)).unwrap();
    assert_eq!(of("/state/patch.toml"), Path::new("/state/sets"));
    assert_eq!(of("/state/left.toml"), Path::new("/state/left-sets"));
    assert_ne!(of("/state/left.toml"), of("/state/right.toml"));
}
