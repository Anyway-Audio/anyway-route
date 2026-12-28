// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The patch file, frozen (docs/patch-file.md, "Frozen"). Two things are pinned here:
//!
//! 1. Every file under `tests/fixtures/v<N>/` must keep loading. A fixture is never edited and
//!    never removed; a new version adds a folder (and its own migration test), so a later Anyway Route
//!    cannot quietly stop reading an older file.
//!    Each fixture's length and SHA-256 are pinned in `PINS` below, so a fixture cannot be
//!    edited, or regenerated, without a test failing. The pins are never changed; a new
//!    fixture adds a line.
//! 2. What this Anyway Route writes for the patches below, byte for byte, in
//!    `tests/golden/v3/` (version 3: the version it writes for a patch without a virtual card)
//!    `tests/golden/v4/` (version 4: a patch with one, `[card]`) and `tests/golden/v5/` (version 5:
//!    a patch with a location). If a test here fails, the format
//!    changed. That is not allowed for version 3 except by a compatible addition (see the
//!    document), and then the golden files grow by that addition only. The version 2 goldens,
//!    as page-engine builds wrote them (with the checksum line), are kept as
//!    `tests/fixtures/v2/checksummed-*.toml`, which are only loaded and migrated now. The goldens (not the fixtures) are what
//!    `UPDATE_GOLDEN=1 cargo test -p anyway-route-core --test patch_file_golden` rewrites: read the
//!    diff, and check the fixtures still load.

use anyway_route_core::patch::{
    Card, CardKind, ClockPin, Follow, Format, KnownOutput, MapEntry, Message, MessageLevel, Patch,
    PathEntry, SendStream, Subscription, CARD_VERSION, LOCATION_VERSION, NEWEST_VERSION,
    PATCH_VERSION,
};
use anyway_route_core::store::{Loaded, Store};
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
        let d =
            std::env::temp_dir().join(format!("anyway-route-golden-{}-{tag}", std::process::id()));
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
fn v3_minimal() -> Patch {
    Patch::new("Golden Engine", None, vec!["Out 1".into(), "Out 2".into()])
}

/// Every field of the format, used: two subscriptions (one redundant, with an identity, text
/// that needs escaping and a second path with no description), two sends (one in a format this
/// Anyway Route cannot send, which is kept as it is).
fn v3_full() -> Patch {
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
        follow: None,
        enabled: true,
        last_ptp: true,
        redundant_set: 1,
        delay_us: None,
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
        follow: None,
        enabled: false,
        last_ptp: false,
        redundant_set: 0,
        delay_us: None,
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
    // New in version 3.
    p.clock_role = ClockPin::Backup;
    p
}

/// The version 1 fixture, read and written as version 3.
fn v1_migrated() -> Patch {
    let text = fs::read_to_string(fixtures().join("v1/receive-only.toml")).unwrap();
    let (p, was) = Patch::parse_file(&text).unwrap();
    assert_eq!(was, Some(1));
    p
}

/// The version 2 fixture that uses every field, read and written as version 3.
fn v2_migrated() -> Patch {
    let text = fs::read_to_string(fixtures().join("v2/full.toml")).unwrap();
    let (p, was) = Patch::parse_file(&text).unwrap();
    assert_eq!(was, Some(2));
    p
}

fn check_golden(name: &str, bytes: &[u8]) {
    check_golden_in(3, name, bytes)
}

fn check_golden_in(version: u32, name: &str, bytes: &[u8]) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/golden/v{version}"))
        .join(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::write(&path, bytes).unwrap();
    }
    let want = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(
        String::from_utf8_lossy(bytes),
        String::from_utf8_lossy(&want),
        "the version {version} file written for {name} changed: the format is frozen (docs/patch-file.md)"
    );
    assert_eq!(bytes, &want[..]);
}

#[test]
fn the_version_3_bytes_written_for_a_new_patch_are_pinned() {
    check_golden("minimal.toml", &saved(&v3_minimal(), "min"));
}

#[test]
fn the_version_3_bytes_written_for_every_field_are_pinned() {
    check_golden("full.toml", &saved(&v3_full(), "full"));
}

#[test]
fn the_version_3_bytes_written_for_a_migrated_version_1_file_are_pinned() {
    check_golden("migrated-from-v1.toml", &saved(&v1_migrated(), "mig"));
}

#[test]
fn the_version_3_bytes_written_for_a_migrated_version_2_file_are_pinned() {
    check_golden("migrated-from-v2.toml", &saved(&v2_migrated(), "mig2"));
}

/// New in version 3: a pinned clock role (`clock_role`, which an automatic engine does not
/// write).
#[test]
fn the_version_3_bytes_written_for_a_clock_role_are_pinned() {
    let mut p = v3_minimal();
    p.clock_role = ClockPin::Primary;
    check_golden("clock-role.toml", &saved(&p, "role"));
}

/// Added to version 3 in a compatible way: what a subscription is followed by (`follow`), and
/// whom it played last in its `identity`.
#[test]
fn the_version_3_bytes_written_for_what_is_followed_are_pinned() {
    let mut p = v3_minimal();
    p.outputs.push("Out 3".into());
    for (id, name, follow, identity) in [
        (
            1,
            "Example Stage",
            Follow::Name,
            Some("from=192.0.2.1;session=192.0.2.1/7;last=192.0.2.1,198.51.100.1@239.1.2.3:5004"),
        ),
        (2, "Example Truck", Follow::Address, None),
        (3, "Example Van", Follow::Sdp, None),
    ] {
        p.add(Subscription {
            id,
            label: name.into(),
            name: name.into(),
            identity: identity.map(String::from),
            follow: Some(follow),
            enabled: true,
            last_ptp: false,
            redundant_set: 0,
            delay_us: None,
            map: vec![MapEntry {
                output: id as u16,
                channel: 1,
            }],
            paths: vec![PathEntry {
                endpoint: id,
                sdp: None,
            }],
        })
        .unwrap();
    }
    let bytes = saved(&p, "follow");
    check_golden("follow.toml", &bytes);
    let text = String::from_utf8(bytes).unwrap();
    assert_eq!(Patch::parse_file(&text).unwrap().0, p);
    // A word it does not know is none, not a damaged file.
    let other = text.replace("\"address\"", "\"colour\"");
    let read = Patch::parse_file(&other).unwrap().0;
    assert_eq!(read.get(2).unwrap().follow, None);
    assert_eq!(read.get(3).unwrap().follow, Some(Follow::Sdp));
}

/// New in version 4: a virtual card, whose counts a person set; three outputs named and two in
/// use, with a route kept on the third (missing).
fn v4_card() -> Patch {
    let mut p = Patch::new(
        "Golden Engine",
        None,
        vec!["Out 1".into(), "Out 2".into(), "Out 3".into()],
    );
    p.inputs = vec!["In 1".into(), "In 2".into()];
    p.default_send_decided = true;
    p.add(Subscription {
        id: 1,
        label: "Stage".into(),
        name: "Example Stage".into(),
        identity: None,
        follow: None,
        enabled: true,
        last_ptp: true,
        redundant_set: 0,
        delay_us: None,
        map: vec![
            MapEntry {
                output: 1,
                channel: 1,
            },
            MapEntry {
                output: 3,
                channel: 2,
            },
        ],
        paths: vec![PathEntry {
            endpoint: 1,
            sdp: None,
        }],
    })
    .unwrap();
    p.card = Some(Card {
        kind: CardKind::Virtual,
        outputs: 2,
        inputs: 2,
    });
    // Its sends checked with the card, as the engine records it.
    p.sends_on_card = Some(true);
    p
}

#[test]
fn the_version_4_bytes_written_for_a_virtual_card_are_pinned() {
    let bytes = saved(&v4_card(), "card");
    assert!(String::from_utf8_lossy(&bytes).starts_with("version = 4\n"));
    check_golden_in(4, "card.toml", &bytes);
}

/// A patch with no card is written as version 3, whatever version it was read as: a version 4
/// file whose card was taken away is read again by an Anyway Route that knows only 3.
#[test]
fn a_patch_without_a_card_is_written_as_version_3() {
    let mut p = v4_card();
    p.card = None;
    p.version = CARD_VERSION;
    let bytes = saved(&p, "nocard");
    assert!(String::from_utf8_lossy(&bytes).starts_with("version = 3\n"));
}

/// New in version 5: the engine's location, written only when there is one.
#[test]
fn the_version_5_bytes_written_for_a_location_are_pinned() {
    let mut p = v3_minimal();
    p.location = "FOH Booth / Rack B".into();
    let bytes = saved(&p, "location");
    assert!(String::from_utf8_lossy(&bytes).starts_with("version = 5\n"));
    check_golden_in(5, "location.toml", &bytes);
}

/// A location over a virtual card is version 5 too, with the `[card]` as in version 4.
#[test]
fn a_location_over_a_card_is_written_as_version_5_with_the_card() {
    let mut p = v4_card();
    p.location = "Stage".into();
    let bytes = saved(&p, "loccard");
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.starts_with("version = 5\n") && text.contains("[card]"),
        "{text}"
    );
    assert_eq!(p.file_version(), LOCATION_VERSION);
}

/// New in version 6: the sound outputs beside the card, and routes on them.
fn v6_known() -> Patch {
    let mut p = v4_card();
    let known = |block, id: &str, name: &str, outputs: &[&str]| KnownOutput {
        block,
        was: None,
        id: id.into(),
        name: name.into(),
        outputs: outputs.iter().map(|o| o.to_string()).collect(),
    };
    p.known_outputs = vec![
        known(1, "", "Speakers", &["Speakers 1", "Speakers 2"]),
        known(2, "example.usb-two", "USB Two", &["Left", "Right"]),
    ];
    for output in [257, 514] {
        p.subscriptions[0].map.push(MapEntry { output, channel: 1 });
    }
    p
}

#[test]
fn the_version_6_bytes_written_for_other_outputs_are_pinned() {
    let bytes = saved(&v6_known(), "known");
    assert!(String::from_utf8_lossy(&bytes).starts_with("version = 6\n"));
    check_golden_in(6, "known-outputs.toml", &bytes);
}

/// New in version 7: a delay a person chose, a send's channel with no input, and whom the engine
/// tells; here over everything version 6 holds.
fn v7_choices() -> Patch {
    let mut p = v6_known();
    p.location = "FOH Booth".into();
    p.subscriptions[0].delay_us = Some(2_000);
    p.add_send(SendStream {
        id: 2,
        uid: "00112233445566778899aabbccddeeff".into(),
        session_id: 7,
        name: "Example Desk".into(),
        enabled: true,
        group: Ipv4Addr::new(239, 69, 1, 2),
        port: 5004,
        sources: vec![2, 1, 2],
        format: Format::default(),
    })
    .unwrap();
    p.sends[0].sources[1] = 0;
    p.message = Some(Message {
        to: "https://example.com/alerts?of=foh".into(),
        level: MessageLevel::Fail,
    });
    p
}

#[test]
fn the_version_7_bytes_written_for_a_persons_choices_are_pinned() {
    let bytes = saved(&v7_choices(), "choices");
    assert!(String::from_utf8_lossy(&bytes).starts_with("version = 7\n"));
    check_golden_in(7, "choices.toml", &bytes);
}

/// Each of the three raises the file to version 7 by itself, and none left brings it back to the
/// version it was, the same bytes.
#[test]
fn a_file_is_version_7_only_while_it_holds_a_choice() {
    let plain = v6_known();
    let before = saved(&plain, "way-back");
    let all = v7_choices();
    let (mut delay, mut message) = (plain.clone(), plain.clone());
    delay.subscriptions[0].delay_us = Some(1_000);
    message.message = all.message.clone();
    let mut gap = v3_full();
    gap.sends[0].sources[0] = 0;
    for p in [&delay, &message, &gap] {
        assert!(saved(p, "one").starts_with(b"version = 7\n"));
    }
    delay.version = 7;
    delay.subscriptions[0].delay_us = None;
    assert_eq!(saved(&delay, "back"), before);
}

/// A computer updated from beta.7, .8 or .9 (the fixture is what all three write): nothing is lost,
/// the first choice keeps the older file's bytes, and those are what an older program goes back to.
#[test]
fn a_version_6_file_keeps_every_route_forward_and_back() {
    let text = fs::read_to_string(fixtures().join("v6/known-outputs.toml")).unwrap();
    let d = Dir::new("forward-back");
    let file = d.0.join("patch.toml");
    fs::write(&file, &text).unwrap();
    let mut store = Store::at(file.clone());
    let Loaded::Patch(mut p) = store.load() else {
        panic!("not read");
    };
    assert_eq!(p, v6_known_as_read());
    // A save with no choice: the same bytes, no copy.
    store.save(&p).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
    let kept = d.0.join("patch.toml.v6");
    assert!(!kept.exists());
    p.subscriptions[0].delay_us = Some(6_000);
    store.save(&p).unwrap();
    assert!(fs::read_to_string(&file)
        .unwrap()
        .starts_with("version = 7\n"));
    assert_eq!(fs::read_to_string(&kept).unwrap(), text);
    // The routes of the version 7 file are those of the version 6 one.
    let (seven, _) = Patch::parse_file(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(seven.subscriptions[0].map, v6_known().subscriptions[0].map);
    // The choice taken back: version 6 again, readable by the older program as it stands.
    p.subscriptions[0].delay_us = None;
    store.save(&p).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
}

fn v6_known_as_read() -> Patch {
    let mut p = v6_known();
    p.version = 6;
    p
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
            version <= NEWEST_VERSION,
            "a fixture of a version this Anyway Route does not know"
        );
        for file in fs::read_dir(&dir).unwrap() {
            let file = file.unwrap().path();
            let text = fs::read_to_string(&file).unwrap();
            let (p, was) = Patch::parse_file(&text)
                .unwrap_or_else(|e| panic!("{} no longer loads: {e:?}", file.display()));
            assert_eq!(p.version, version.max(PATCH_VERSION), "{}", file.display());
            // Version 4 holds a card; version 5 holds a location, and a card when it says so.
            let name = file.file_name().unwrap().to_string_lossy();
            let card = version == CARD_VERSION
                || (version == LOCATION_VERSION && name.contains("card"))
                || version > LOCATION_VERSION;
            assert_eq!(p.card.is_some(), card, "{}", file.display());
            assert_eq!(
                !p.location.is_empty(),
                version == LOCATION_VERSION || version == 7,
                "{}",
                file.display()
            );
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
    assert!(seen >= 14, "the fixtures are missing");
}

/// Every golden is what a save writes: read and written again it is the same bytes, and
/// read twice it is the same patch. Only the goldens: a fixture is only loaded, so a later
/// compatible field addition cannot fail on a file nobody may edit.
#[test]
fn every_golden_round_trips_byte_for_byte() {
    let goldens = [3, 4, 5, 6, 7]
        .map(|v| format!("tests/golden/v{v}"))
        .map(|g| {
            fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(g))
                .unwrap()
                .collect::<Vec<_>>()
        });
    for file in goldens.into_iter().flatten() {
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

/// What the frozen version 2 fixtures hold, as a later Anyway Route must still read it.
#[test]
fn the_version_2_fixtures_hold_their_values() {
    let read = |n: &str| {
        let t = fs::read_to_string(fixtures().join("v2").join(n)).unwrap();
        Patch::parse_file(&t).unwrap().0
    };
    let full = read("full.toml");
    assert_eq!(full.name, "Golden \"Engine\" \u{e9}");
    assert_eq!(
        (full.subscriptions.len(), full.sends.len(), full.last_id),
        (2, 2, 5)
    );
    assert_eq!(full.sends[1].session_id, 4_294_967_295);
    assert_eq!(full.sends[1].sources, vec![3, 3, 1]);
    assert_eq!(full.sends[1].format.encoding, "L16");
    let min = read("minimal.toml");
    assert_eq!((min.name.as_str(), min.outputs.len()), ("Golden Engine", 2));
    assert!(!min.default_send_decided && min.sends.is_empty());
    // Version 2 has no clock role: every version 2 file is automatic.
    assert_eq!(min.clock_role, ClockPin::Auto);
    assert_eq!(full.clock_role, ClockPin::Auto);
    let mig = read("migrated-from-v1.toml");
    assert_eq!((mig.subscriptions.len(), mig.sends.len()), (1, 0));
    assert!(mig.default_send_decided);
}

/// A version 2 file a page-engine build wrote ends in a checksum line: it loads as written by
/// Anyway Route (not as edited by hand), is migrated, and holds what the same file without the
/// line holds.
#[test]
fn a_checksummed_version_2_file_loads_unedited_and_migrates() {
    for (with, without) in [
        ("checksummed-full.toml", "full.toml"),
        ("checksummed-minimal.toml", "minimal.toml"),
        ("checksummed-migrated-from-v1.toml", "migrated-from-v1.toml"),
    ] {
        let text = fs::read_to_string(fixtures().join("v2").join(with)).unwrap();
        assert!(text.contains("\n# crc32 "), "{with}");
        let d = Dir::new("crc");
        let copy = d.0.join("patch.toml");
        fs::write(&copy, &text).unwrap();
        let mut store = Store::at(copy);
        let Loaded::Patch(p) = store.load() else {
            panic!("{with} does not load");
        };
        assert_eq!(store.edited(), None, "{with}");
        assert_eq!(store.migrated_from(), Some(2), "{with}");
        let plain = fs::read_to_string(fixtures().join("v2").join(without)).unwrap();
        assert_eq!(p, Patch::parse_file(&plain).unwrap().0, "{with}");
    }
}

/// What the frozen version 3 fixtures hold, as a later Anyway Route must still read it.
#[test]
fn the_version_3_fixtures_hold_their_values() {
    let read = |n: &str| {
        let t = fs::read_to_string(fixtures().join("v3").join(n)).unwrap();
        let (p, was) = Patch::parse_file(&t).unwrap();
        assert_eq!(was, None, "{n}");
        p
    };
    let full = read("full.toml");
    assert_eq!(full.clock_role, ClockPin::Backup);
    assert_eq!(
        (full.subscriptions.len(), full.sends.len(), full.last_id),
        (2, 2, 5)
    );
    assert_eq!(read("clock-role.toml").clock_role, ClockPin::Primary);
    let min = read("minimal.toml");
    assert_eq!(min.clock_role, ClockPin::Auto);
    assert!(!min.default_send_decided && min.sends.is_empty());
    let mig = read("migrated-from-v2.toml");
    assert_eq!((mig.subscriptions.len(), mig.sends.len()), (2, 2));
    assert_eq!(mig.clock_role, ClockPin::Auto);
}

/// The frozen fixtures: path under `tests/fixtures/`, length, SHA-256. Never changed.
const PINS: &[(&str, usize, &str)] = &[
    (
        "v1/receive-only.toml",
        393,
        "dd33fa844f18a2145489ddf16dc688806ee6bb7b4ad897939d30d80fc744e511",
    ),
    (
        "v2/checksummed-full.toml",
        1447,
        "38a25bcadea00d1821f5957e6b1ddceae9d9b4c31c80aee9f56df03b073bc25c",
    ),
    (
        "v2/checksummed-migrated-from-v1.toml",
        567,
        "66f13c3515f110c652f524520fc3aa48602db3132c4de8b85ca2d5ee4b39d490",
    ),
    (
        "v2/checksummed-minimal.toml",
        266,
        "63a27b164dcd66a2e502ec0f0363b8e922c2dd11111459974df5435a6312e2ab",
    ),
    (
        "v2/full.toml",
        1337,
        "2af528cba3239802c692e4ea97f008411a0d166a53c9dceec6f9fcac65488818",
    ),
    (
        "v2/migrated-from-v1.toml",
        457,
        "05824df866ae5fa442fc8b7dead2173bcfa901a4bcf008668b084496c73efa27",
    ),
    (
        "v2/minimal.toml",
        156,
        "66955b94fb7c91923899f7547bfc5c53bf5a5512c06980884a5af0f6aa7b8b74",
    ),
    (
        "v3/clock-role.toml",
        289,
        "e2b0768dd04acf484cf335f569183ac63451e6f018f4b1ce2a88e652131f64c8",
    ),
    (
        "v3/follow.toml",
        1029,
        "229ebf2fd6d0172e52e4ec673be27ea2ec86d2af474aaa3a543168caa55198bc",
    ),
    (
        "v3/full.toml",
        1469,
        "b517a4f4c06732c92426dc490542a99dc6c28e7ca545dd97308808bfab7ffd56",
    ),
    (
        "v3/migrated-from-v2.toml",
        1447,
        "8d2bbd6cc72719691eda1dd6f60bddd4ade575878802848d9910567be0bba285",
    ),
    (
        "v3/minimal.toml",
        266,
        "2c1b8401bccee15bae21693e9bdc81210a648a025f6bdec0071d13c8458a1524",
    ),
    (
        "v3/sends-on-card.toml",
        288,
        "7d3ae359da36be97b6e7421e1344014a51d0e11128f394d634ce6c3df31d7c45",
    ),
    (
        "v4/card.toml",
        572,
        "c15c8e5a32d02c7941c5c07908459af5df19f70a8e020b385f732e1f0635728d",
    ),
    (
        "v5/location-card.toml",
        494,
        "323ae984ddf6af25cedc43fbd442e371f25bd5132babcbaa3d5c45c2674d46a6",
    ),
    (
        "v5/location.toml",
        320,
        "1d5392ce96d394986de0180b160349eb676b2e150fd5546adee56d5e4c536423",
    ),
    (
        "v6/known-outputs.toml",
        890,
        "712f811bbf9fe1eedba49877a1621126a896b09319e17718c58d40bb4c5c2cb6",
    ),
    (
        "v7/choices.toml",
        1239,
        "072d5adb01cc8aff62876ca2768f8b9db1689fe41b9902392ea63c7990db4cfa",
    ),
];

#[test]
fn the_fixtures_are_the_pinned_bytes_and_none_is_unpinned() {
    let mut found = Vec::new();
    for dir in fs::read_dir(fixtures()).unwrap() {
        let dir = dir.unwrap().path();
        for file in fs::read_dir(&dir).unwrap() {
            let file = file.unwrap().path();
            let rel = format!(
                "{}/{}",
                dir.file_name().unwrap().to_str().unwrap(),
                file.file_name().unwrap().to_str().unwrap()
            );
            let bytes = fs::read(&file).unwrap();
            let pin = PINS
                .iter()
                .find(|p| p.0 == rel)
                .unwrap_or_else(|| panic!("{rel} is not pinned in PINS"));
            assert_eq!(bytes.len(), pin.1, "{rel} was edited (length)");
            assert_eq!(sha256_hex(&bytes), pin.2, "{rel} was edited (SHA-256)");
            found.push(rel);
        }
    }
    for pin in PINS {
        assert!(found.iter().any(|f| f == pin.0), "{} was removed", pin.0);
    }
}

/// SHA-256 (FIPS 180-4), here so the test needs no new dependency.
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[4 * i..4 * i + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

#[test]
fn sha256_matches_known_values() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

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
