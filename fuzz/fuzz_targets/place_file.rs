// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The file of a computer's place (`place`): `place::Place::parse`. Never panics; what is taken is
//! written and read back the same. The input is read as it is, and with the checksum it should have.

#![no_main]

use anyway_route_core::place::Place;
use anyway_route_core::store::{crc32, CHECKSUM_PREFIX};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let _ = Place::parse(text);
    let body = format!("{text}\n");
    let line = format!("{CHECKSUM_PREFIX}{:08x}\n", crc32(body.as_bytes()));
    if let Ok(place) = Place::parse(&(body + &line)) {
        assert_eq!(Place::parse(&place.to_text()), Ok(place));
    }
});
