// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The system file (`<name>.anyway`), which another person may have made: `system::System::parse`.
//! Never panics; what is taken is written and read back the same.

#![no_main]

use anyway_route_core::system::System;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok(system) = System::parse(text) {
        let written = system.to_text().expect("a system that was read is written");
        assert!(System::parse(&written) == Ok(system), "read back the same");
    }
});
