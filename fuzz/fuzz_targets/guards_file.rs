// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The PTP guards file (`ptp-guards.toml`): `guards::Guards::parse`, and the clock
//! identities it holds. Never panics; a file taken holds at most 64 identities, each of which
//! reads as one and is written as it reads; what is written reads back the same.

#![no_main]

use anyway_route_core::guards::{checked, identity, identity_text, Guards, TRUSTED_LEADERS_MAX};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    // One identity, as SetTrustedLeaders is given it.
    if let Some(id) = identity(text) {
        assert_eq!(identity(&identity_text(&id)), Some(id));
    }
    let Ok(guards) = Guards::parse(text) else {
        return;
    };
    if let Some(list) = &guards.trusted_leaders {
        assert!(list.len() <= TRUSTED_LEADERS_MAX);
        for l in list {
            // Nothing of the input in the messages: the fuzzer keeps the input itself.
            let id = identity(l).expect("an entry of a list taken is an identity");
            assert!(identity_text(&id) == *l, "an identity is kept as written");
        }
        assert_eq!(
            checked(list).as_ref(),
            Ok(list),
            "a list taken checks again"
        );
    }
    let again = Guards::parse(&guards.to_text()).expect("what is written reads");
    assert_eq!(again, guards);
});
