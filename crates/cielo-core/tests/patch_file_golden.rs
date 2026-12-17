// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The patch file, frozen (docs/patch-file.md, "Frozen"). Two things are pinned here:
//!
//! 1. Every file under `tests/fixtures/v<N>/` must keep loading. A fixture is never edited and
//!    never removed; a new version adds a folder (and its own migration test), so a later Cielo
//!    cannot quietly stop reading an older file.
//! 2. What this Cielo writes for the version 2 patches below, byte for byte. If a test here
//!    fails, the format changed. That is not allowed for version 2 except by a compatible
//!    addition (see the document), and then the golden files grow by that addition only.
//!
//! To write the golden files again after a deliberate, compatible change:
//! `UPDATE_GOLDEN=1 cargo test -p cielo-core --test patch_file_golden`, then read the diff.

use cielo_core::patch::{
    Format, MapEntry, Patch, PathEntry, SendStream, Subscription, PATCH_VERSION,
};
use cielo_core::store::{Loaded, Store};
use std::fs;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// A scratch folder removed on drop.
struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("cielo-golden-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What a save writes for `patch`: the bytes of the patch file, made by the real writer.
fn saved(patch: &Patch, tag: &str) -> Vec<u8> {
    let d = Dir::new(tag);
    let file = d.0.join("patch.toml");
    Store::at(file.clone()).save(patch).unwrap();
    fs::read(file).unwrap()
}

/// A patch made for the first time, before any input is known.
fn v2_minimal() -> Patch {
    Patch::new("Golden Engine", None, vec!["Out 1".into(), "Out 2".into()])
}

/// Every field of the format, used: two subscriptions (one redundant, with an identity, text
/// that needs escaping and a second path with no description), two sends (one in a format this
/// Cielo cannot send, which is kept as it is).
fn v2_full() -> Patch {
    let mut p = Patch::new(
        "Golden \"Engine\" \u{e9}",
        Some("Example Interface"),
        vec![
            "Out 1".into(),
            "Out 2".into(),
            "Out 3".into(),
            "Out 4".into(),
        ],
    );
    p.input_device = Some("Example Interface".into());
    p.inputs = vec!["In 1".into(), "In 2".into(), "In 3".into()];
    p.default_send_decided = true;
    p.add(Subscription {
        id: 1,
        label: "Stage left".into(),
        name: "Example Stage".into(),
        identity: Some("abc".into()),
        enabled: true,
        last_ptp: true,
        redundant_set: 1,
        map: vec![
            MapEntry {
                output: 1,
                channel: 1,
            },
            MapEntry {
                output: 2,
                channel: 2,
            },
        ],
        paths: vec![
            PathEntry {
                endpoint: 1,
                sdp: Some("v=0\r\ns=Example Stage\r\n".into()),
            },
            PathEntry {
                endpoint: 2,
                sdp: None,
            },
        ],
    })
    .unwrap();
    p.add(Subscription {
        id: 3,
        label: "Talk-back \\ \"quoted\" \u{65e5}\u{672c}".into(),
        name: "Example Talkback".into(),
        identity: None,
        enabled: false,
        last_ptp: false,
        redundant_set: 0,
        map: vec![MapEntry {
            output: 4,
            channel: 1,
        }],
        paths: vec![PathEntry {
            endpoint: 3,
            sdp: None,
        }],
    })
    .unwrap();
    p.add_send(SendStream {
        id: 4,
        uid: "00112233445566778899aabbccddeeff".into(),
        session_id: 1_234_567_890,
        name: "golden-host".into(),
        enabled: true,
        group: Ipv4Addr::new(239, 69, 12, 34),
        port: 5004,
        sources: vec![1, 2],
        format: Format::default(),
    })
    .unwrap();
    p.add_send(SendStream {
        id: 5,
        uid: "ffeeddccbbaa99887766554433221100".into(),
        session_id: 4_294_967_295,
        name: "golden-odd".into(),
        enabled: false,
        group: Ipv4Addr::new(239, 69, 255, 254),
        port: 65535,
        sources: vec![3, 3, 1],
        format: Format {
            encoding: "L16".into(),
            sample_rate: 96_000,
            frames_per_packet: 96,
        },
    })
    .unwrap();
    p
}

/// The version 1 fixture, read and written as version 2.
fn v1_migrated() -> Patch {
    let text = fs::read_to_string(fixtures().join("v1/receive-only.toml")).unwrap();
    let (p, was) = Patch::parse_file(&text).unwrap();
    assert_eq!(was, Some(1));
    p
}

fn check_golden(name: &str, bytes: &[u8]) {
    let path = fixtures().join("v2").join(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::write(&path, bytes).unwrap();
    }
    let want = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(
        String::from_utf8_lossy(bytes),
        String::from_utf8_lossy(&want),
        "the version 2 file written for {name} changed: the format is frozen (docs/patch-file.md)"
    );
    assert_eq!(bytes, &want[..]);
}

#[test]
fn the_version_2_bytes_written_for_a_new_patch_are_pinned() {
    check_golden("minimal.toml", &saved(&v2_minimal(), "min"));
}

#[test]
fn the_version_2_bytes_written_for_every_field_are_pinned() {
    check_golden("full.toml", &saved(&v2_full(), "full"));
}

#[test]
fn the_version_2_bytes_written_for_a_migrated_version_1_file_are_pinned() {
    check_golden("migrated-from-v1.toml", &saved(&v1_migrated(), "mig"));
}

#[test]
fn every_fixture_of_every_version_loads() {
    let mut seen = 0;
    for dir in fs::read_dir(fixtures()).unwrap() {
        let dir = dir.unwrap().path();
        let version: u32 = dir
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix('v'))
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("{} is not a v<N> folder", dir.display()));
        assert!(
            version <= PATCH_VERSION,
            "a fixture of a version this Cielo does not know"
        );
        for file in fs::read_dir(&dir).unwrap() {
            let file = file.unwrap().path();
            let text = fs::read_to_string(&file).unwrap();
            let (p, was) = Patch::parse_file(&text)
                .unwrap_or_else(|e| panic!("{} no longer loads: {e:?}", file.display()));
            assert_eq!(p.version, PATCH_VERSION, "{}", file.display());
            assert_eq!(
                was,
                (version < PATCH_VERSION).then_some(version),
                "{}",
                file.display()
            );
            // It loads through the store as well, as the engine does.
            let d = Dir::new("fx");
            let copy = d.0.join("patch.toml");
            fs::write(&copy, &text).unwrap();
            assert!(
                matches!(Store::at(copy).load(), Loaded::Patch(_)),
                "{}",
                file.display()
            );
            seen += 1;
        }
    }
    assert!(seen >= 4, "the fixtures are missing");
}

/// Every version 2 fixture is what a save writes: read and written again it is the same
/// bytes, and saved twice (a load, a save, a load, a save) nothing drifts.
#[test]
fn every_version_2_fixture_round_trips_byte_for_byte() {
    for file in fs::read_dir(fixtures().join("v2")).unwrap() {
        let file = file.unwrap().path();
        let want = fs::read(&file).unwrap();
        let (p, was) = Patch::parse_file(std::str::from_utf8(&want).unwrap()).unwrap();
        assert_eq!(was, None, "{}", file.display());
        let once = saved(&p, "rt1");
        assert_eq!(once, want, "{} does not round-trip", file.display());
        let (again, _) = Patch::parse_file(std::str::from_utf8(&once).unwrap()).unwrap();
        assert_eq!(again, p, "{}", file.display());
    }
}

/// The version 1 fixture is never edited: its bytes are pinned by length and sum, so an
/// edit that still loads is noticed.
#[test]
fn the_version_1_fixture_is_not_edited() {
    let bytes = fs::read(fixtures().join("v1/receive-only.toml")).unwrap();
    let sum: u64 = bytes.iter().map(|&b| u64::from(b)).sum();
    assert_eq!((bytes.len(), sum), (V1_LEN, V1_SUM));
}
const V1_LEN: usize = 393;
const V1_SUM: u64 = 33103;

/// The fuzz target's seeds hold every fixture, so a fixture added here seeds the fuzzer.
#[test]
fn the_fuzz_seed_corpus_holds_every_fixture() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/patch_file");
    let seeds: Vec<Vec<u8>> = fs::read_dir(&corpus)
        .unwrap()
        .map(|f| fs::read(f.unwrap().path()).unwrap())
        .collect();
    for dir in fs::read_dir(fixtures()).unwrap() {
        for file in fs::read_dir(dir.unwrap().path()).unwrap() {
            let file = file.unwrap().path();
            let bytes = fs::read(&file).unwrap();
            assert!(
                seeds.contains(&bytes),
                "{} is not in fuzz/corpus/patch_file",
                file.display()
            );
        }
    }
}
