// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `cielo run` on a taken AES70 port, with a patch file that cannot be read: the program, not a
//! helper of it, must say that the patch could not be read before it says it cannot listen.
//! Loopback only; the patch file exists, so no sound device is needed to get as far as the bind.

use std::process::Command;

#[test]
fn run_says_the_unreadable_patch_before_it_fails_to_listen() {
    let dir = std::env::temp_dir().join(format!("cielo-run-bind-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let patch = dir.join("patch.toml");
    std::fs::write(&patch, b"not a patch \xff\xfe").unwrap();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();

    let out = Command::new(env!("CARGO_BIN_EXE_cielo"))
        .args(["run", "--interface", "127.0.0.1", "--port"])
        .arg(port.to_string())
        .arg("--patch")
        .arg(&patch)
        .output()
        .expect("the program runs");
    let _ = std::fs::remove_dir_all(&dir);

    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    let said = err
        .find("the patch file could not be read")
        .unwrap_or_else(|| panic!("the unreadable patch is not said: {err}"));
    let failed = err
        .find("cannot listen on")
        .unwrap_or_else(|| panic!("the bind failure is not said: {err}"));
    assert!(said < failed, "{err}");
}
