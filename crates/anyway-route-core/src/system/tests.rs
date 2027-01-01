// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;
use crate::sets::tests::{a_set, golden};

fn system() -> System {
    System {
        made_unix_ms: 1_798_000_000_000,
        by: "Laptop".into(),
        devices: vec![Device {
            device_id: [3; 16],
            name: "FOH".into(),
            location: "Booth".into(),
            version: "0.1.0".into(),
            number: 2,
            patch: "version = 3\nname = \"FOH\"\noutputs = []\n".into(),
            labels: String::new(),
            read_unix_ms: 0,
        }],
        lines: Some("format = 1\n".into()),
        sets: vec![a_set()],
        missing: vec!["Stagebox B".into()],
    }
}

#[test]
fn a_system_is_read_as_it_was_written_and_a_patch_in_it_is_plain_text() {
    let text = system().to_text().unwrap();
    golden("format-1.anyway", text.as_bytes());
    assert_eq!(System::parse(&text), Ok(system()));
    assert!(text.contains("name = \\\"FOH\\\""), "{text}");
    let empty = System::default();
    assert_eq!(System::parse(&empty.to_text().unwrap()), Ok(empty));
}

#[test]
fn one_cut_short_changed_or_later_is_refused() {
    let text = system().to_text().unwrap();
    for n in 0..text.len() - 1 {
        assert!(System::parse(&text[..n]).is_err(), "{n}");
    }
    let later = text.replace("\"format\": 1", "\"format\": 2");
    assert_eq!(System::parse(&later), Err(SystemError::Newer(2)));
    // A later program's keys are read past in this format.
    let more = text.replacen("{", "{\"colour\": [1],", 1);
    assert_eq!(System::parse(&more), Ok(system()));
    for (from, to) in [
        ("\"format\": 1", "\"format\": 0"),
        ("\"number\": 2", "\"number\": 9007199254740992"),
        ("\"number\": 2", "\"number\": -2"),
        (&"03".repeat(16), &"00".repeat(16)),
        (&"03".repeat(16), "03"),
        ("Stagebox B", "Stagebox\\nB"),
        ("\"AQ", "\"BQ"),
        ("\"AQ", "\"A!"),
    ] {
        let other = text.replacen(from, to, 1);
        assert_ne!(other, text);
        let read = System::parse(&other);
        assert!(
            matches!(read, Err(SystemError::Damaged(_))),
            "{to}: {read:?}"
        );
    }
}

#[test]
fn what_no_reader_would_take_is_not_written() {
    let mut twice = system();
    twice.devices.push(twice.devices[0].clone());
    let mut large = system();
    large.devices[0].patch = "#".repeat(PLACE_BYTES + 1);
    let mut sets = system();
    sets.sets.push(a_set());
    let mut many = system();
    many.missing = vec!["x".into(); MAX_DEVICES];
    for s in [twice, large, sets, many] {
        assert!(s.to_text().is_err());
    }
}

#[test]
fn base64_is_the_standards_and_only_what_is_written() {
    for (bytes, text) in [
        (&b""[..], ""),
        (b"f", "Zg=="),
        (b"fo", "Zm8="),
        (b"foo", "Zm9v"),
        (b"\xff\xfe\xfd\xfc", "//79/A=="),
    ] {
        assert_eq!(to_base64(bytes), text);
        assert_eq!(from_base64(text).as_deref(), Some(bytes));
    }
    for bad in [
        "Zg",
        "Zg=",
        "Zh==",
        "====",
        "Z===",
        "Zg==Zg==",
        "Zm 8",
        "Zm9\u{e9}",
    ] {
        assert_eq!(from_base64(bad), None, "{bad}");
    }
}
