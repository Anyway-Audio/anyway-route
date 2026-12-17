// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `cielo devices | head` must end quietly, as any command-line tool does, not with a panic
//! about a broken pipe.

#![cfg(unix)]

use std::os::fd::FromRawFd;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};

#[test]
fn devices_with_its_output_closed_does_not_panic() {
    // A pipe whose read end is closed before the program starts, so that its first write fails,
    // however many devices the machine has: the listing always ends with a line of its own.
    let mut fds = [0 as libc::c_int; 2];
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    unsafe { libc::close(fds[0]) };
    // SAFETY: fds[1] is a descriptor this test owns and nothing else closes.
    let write_end = unsafe { std::fs::File::from_raw_fd(fds[1]) };
    let out = Command::new(env!("CARGO_BIN_EXE_cielo"))
        .arg("devices")
        .stdout(Stdio::from(write_end))
        .stderr(Stdio::piped())
        .output()
        .expect("the program runs");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!said.contains("panicked"), "{said}");
    assert_ne!(out.status.code(), Some(101), "{said}");
    // Ended by the signal a closed pipe sends, as `head` ends other tools; or, where the machine
    // cannot list devices at all, by its own message before anything was written.
    assert!(
        out.status.signal() == Some(libc::SIGPIPE) || said.contains("cannot list the devices"),
        "{:?} {said}",
        out.status
    );
}
