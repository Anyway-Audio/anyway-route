// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `anyway_route_core::dante::document::Document::parse`, the one door the Dante lines' text comes
//! through, from their file and from another computer; and what is done with a document it accepts:
//! a write that must read back as the same, and a merge with itself that changes nothing.

#![no_main]

use anyway_route_core::dante::document::Document;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(doc) = Document::parse(text) else {
        return;
    };
    let written = doc.to_text().expect("an accepted document can be written");
    assert_eq!(Document::parse(&written).as_ref(), Ok(&doc), "{written}");
    let shared = doc.to_shared_text().expect("and given to another computer");
    let shared = Document::parse(&shared).expect("which reads it");
    assert_eq!(doc.merge(&shared).as_ref(), Ok(&doc));
    assert_eq!(doc.merge(&doc).as_ref(), Ok(&doc));
    for line in &doc.lines {
        let _ = (line.name(), line.ssrc(), line.change_count(), doc.shares_address(line));
    }
});
