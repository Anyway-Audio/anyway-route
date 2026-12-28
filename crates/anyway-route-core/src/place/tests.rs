// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

use super::*;

fn place() -> Place {
    Place {
        device_id: [0xab; 16],
        number: 3,
        seen: 4,
        silent: true,
    }
}

/// The bytes are the file's format: they change only with it.
#[test]
fn the_file_is_these_bytes() {
    let id = "ab".repeat(16);
    let text = place().to_text();
    let lines = format!("format = 1\ndevice_id = \"{id}\"\nnumber = 3\nseen = 4\nsilent = true\n");
    assert!(text.starts_with(&format!("{lines}# crc32 ")), "{text}");
    crate::sets::tests::golden("format-1.place", text.as_bytes());
    let taken = Place {
        seen: 0,
        silent: false,
        ..place()
    };
    let text = taken.to_text();
    assert!(!text.contains("seen") && !text.contains("silent"));
    for p in [place(), taken] {
        assert_eq!(Place::parse(&p.to_text()), Ok(p));
    }
}

#[test]
fn a_file_cut_short_or_changed_is_damaged_and_never_no_file() {
    let text = place().to_text();
    // The last byte is the newline after a whole line.
    for n in 0..text.len() - 1 {
        // Past the figures of the checksum only its note for people is cut.
        let cut = Place::parse(&text[..n]);
        let whole = text[..n]
            .lines()
            .last()
            .is_some_and(|l| l.len() >= 16 && l.starts_with("# crc32 "));
        assert_eq!(cut.is_ok(), whole, "{n}");
    }
    let sum = |body: &str| format!("{body}{}", checksum_line(body));
    let id = "ab".repeat(16);
    for body in [
        String::new(),
        "format = 0\n".into(),
        "format = 1\n".into(),
        format!("format = 1\ndevice_id = \"{id}\"\nnumber = -1\n"),
        format!("format = 1\ndevice_id = \"{id}\"\nnumber = 9007199254740992\n"),
        format!("format = 1\ndevice_id = \"{id}\"\nnumber = 1\nseen = \"x\"\n"),
        format!(
            "format = 1\ndevice_id = \"{}\"\nnumber = 1\n",
            "00".repeat(16)
        ),
        format!("format = 1\ndevice_id = \"{id}ab\"\nnumber = 1\n"),
    ] {
        let read = Place::parse(&sum(&body));
        assert!(matches!(read, Err(PlaceError::Damaged(_))), "{body}");
    }
    // Without its checksum, or changed under it.
    assert!(Place::parse(&text.replace("number = 3", "number = 9")).is_err());
    assert!(Place::parse(text.split("# crc32").next().unwrap()).is_err());
    assert_eq!(
        Place::parse(&sum("format = 2\nnumber = \"another\"\n")),
        Err(PlaceError::Newer(2))
    );
}

#[test]
fn it_is_kept_beside_the_patch_and_leaves_the_device_id_alone() {
    let d = std::env::temp_dir().join(format!("anyway-place-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("device-id"), "x").unwrap();
    assert_eq!(Place::load(&d), Ok(None));
    place().save(&d).unwrap();
    assert_eq!(Place::load(&d), Ok(Some(place())));
    let too_high = Place {
        number: PLACE_NUMBER + 1,
        ..place()
    };
    assert!(too_high.save(&d).is_err());
    assert_eq!(Place::load(&d), Ok(Some(place())));
    // A power cut before the rename: the temporary is passed over.
    std::fs::write(d.join("place.tmp"), "format = 1").unwrap();
    assert_eq!(Place::load(&d), Ok(Some(place())));
    std::fs::write(d.join(PLACE_FILE), [0xff, 0xfe]).unwrap();
    assert!(matches!(Place::load(&d), Err(PlaceError::Damaged(_))));
    assert_eq!(std::fs::read(d.join("device-id")).unwrap(), b"x");
    std::fs::remove_dir_all(&d).unwrap();
}
