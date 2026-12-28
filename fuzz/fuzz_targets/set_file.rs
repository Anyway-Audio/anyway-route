// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The file of a set of routes (`sets/<ID>.set`): `sets::from_file`. Never panics; what is taken is
//! written as it was read. The input is read as it is, and with the checksum it should have, which a
//! fuzzer does not find by itself.

#![no_main]

use anyway_route_core::{sets, store::crc32};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = sets::from_file(data);
    let mut file = data.to_vec();
    file.extend(crc32(data).to_be_bytes());
    if let Ok(set) = sets::from_file(&file) {
        let again = sets::to_file(&set).expect("a set that was read is written");
        assert!(again == file, "written as it was read");
    }
});
