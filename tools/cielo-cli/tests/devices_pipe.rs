// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `cielo devices | head` must end quietly, as any command-line tool does, not with a panic
//! about a broken pipe.

#![cfg(unix)]

use std::process::{Command, Stdio};

#[test]
fn devices_with_its_output_closed_does_not_panic() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_cielo"))
        .arg("devices")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program starts");
    // The reader goes away before the program has listed anything.
    drop(child.stdout.take());
    let out = child.wait_with_output().expect("the program ends");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!said.contains("panicked"), "{said}");
    assert_ne!(out.status.code(), Some(101), "{said}");
}
