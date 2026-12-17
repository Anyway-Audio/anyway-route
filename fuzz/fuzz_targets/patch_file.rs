// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `cielo_core::patch::Patch::parse_file`, the one door a patch file's text comes through,
//! and what is done with a patch it accepts: its queries, and a write that must read back
//! as the same patch.

#![no_main]

use cielo_core::patch::Patch;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Ok((mut patch, _was)) = Patch::parse_file(text) else {
        return;
    };
    let _ = patch.next_id();
    for s in &patch.subscriptions {
        let _ = patch.feed_map(s.id);
    }
    // A patch that was accepted is valid as it stands.
    patch.validate().expect("an accepted patch validates again");
    // What a save writes (the store's writer), read back, is the same patch, current version.
    let written = toml::to_string_pretty(&patch).expect("an accepted patch can be written");
    let (again, was) = Patch::parse_file(&written)
        .unwrap_or_else(|e| panic!("a written patch parses: {e:?}\n{written}"));
    assert_eq!(was, None);
    assert_eq!(again, patch, "written:\n{written}");
});
