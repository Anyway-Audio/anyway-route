// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The routing page reads the device core's register from page/numbers.json (its tests check
//! the page's tables against it): that copy must be the register of the face this engine
//! serves.

use anyway_route_core::control::face::numbers;

#[test]
fn the_pages_copy_of_the_register_is_the_faces() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../page/numbers.json");
    let kept = std::fs::read_to_string(path)
        .expect("page/numbers.json")
        .replace("\r\n", "\n");
    assert_eq!(
        kept,
        numbers::numbers_json(),
        "page/numbers.json differs from anyway-control-face's register: copy its numbers.json"
    );
}
