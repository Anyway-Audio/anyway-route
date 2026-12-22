// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! `anyway-route run` on a store another engine holds (system review 2026-12-22, finding 1):
//! the second copy must stop before it reads, probes or writes anything. Before, it took the
//! store's lock only as its engine started, after it had loaded the patch and saved what its
//! command line changed (`--card`), so a copy started by hand rewrote the running engine's
//! patch file, and the running engine read that file at its next start.
//!
//! The running engine here is this test, holding the store's lock as an engine does. Loopback
//! only; `--card null` needs no sound device.

use std::process::Command;

use anyway_route::core::core::Core;
use anyway_route::core::store::{Store, StoreLock};

/// A free loopback port in 49152 to 65535 (the engine's AES70 range), let go for the engine.
fn free_port() -> u16 {
    let start = 49152 + (std::process::id() % 16000) as u16;
    (start..=65535)
        .chain(49152..start)
        .find(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok())
        .expect("a free port in 49152 to 65535")
}

#[test]
fn a_second_copy_on_a_held_store_stops_before_it_changes_the_patch_file() {
    let dir = std::env::temp_dir().join(format!("anyway-route-store-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let patch = dir.join("patch.toml");
    // The running engine's patch: on a sound device, with no card.
    drop(Core::open(
        Store::at(patch.clone()),
        None,
        "Anyway Route test",
        None,
        vec!["Out 1".into(), "Out 2".into()],
        true,
        0,
        1_000,
    ));
    let before = std::fs::read(&patch).expect("the patch file was written");
    let listing = |d: &std::path::Path| {
        let mut names: Vec<String> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let held = StoreLock::take(&patch).expect("the running engine's lock");
    let files = listing(&dir);

    // A second copy, started by hand with another card.
    let out = Command::new(env!("CARGO_BIN_EXE_anyway-route"))
        .args([
            "run",
            "--interface",
            "127.0.0.1",
            "--no-announce",
            "--discovery",
            "sap",
            "--no-web",
            "--card",
            "null",
            "--port",
        ])
        .arg(free_port().to_string())
        .arg("--patch")
        .arg(&patch)
        .output()
        .expect("the program runs");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(
        err.contains("another Anyway Route engine is already running"),
        "{err}"
    );
    // Not assert_eq: a patch's bytes are not for a test log.
    assert!(
        std::fs::read(&patch).unwrap() == before,
        "the running engine's patch file was rewritten"
    );
    assert_eq!(listing(&dir), files, "a file was made or rotated beside it");
    drop(held);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The patch file kept where the program kept it under its old name is brought forward only
/// by the copy that holds the store: a second copy must stop before it copies anything into
/// the running engine's folder (it took the lock after that, before).
#[cfg(target_os = "linux")]
#[test]
fn a_second_copy_does_not_bring_the_old_patch_file_into_a_held_store() {
    let dir = std::env::temp_dir().join(format!(
        "anyway-route-store-held-legacy-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let (new, old) = (dir.join("anyway-route"), dir.join("cielo"));
    std::fs::create_dir_all(&new).unwrap();
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(
        old.join("patch.toml"),
        b"version = 2\nname = \"Example Engine\"\noutputs = [\"Out 1\"]\n",
    )
    .unwrap();
    // The running engine: it holds the store and has saved no patch yet.
    let patch = new.join("patch.toml");
    let held = StoreLock::take(&patch).expect("the running engine's lock");
    let out = Command::new(env!("CARGO_BIN_EXE_anyway-route"))
        .env("XDG_CONFIG_HOME", &dir)
        .args([
            "run",
            "--interface",
            "127.0.0.1",
            "--no-announce",
            "--discovery",
            "sap",
            "--no-web",
            "--card",
            "null",
            "--port",
        ])
        .arg(free_port().to_string())
        .output()
        .expect("the program runs");
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(
        err.contains("another Anyway Route engine is already running"),
        "{err}"
    );
    assert!(
        !patch.exists(),
        "the old patch file was copied into the running engine's store"
    );
    drop(held);
    let _ = std::fs::remove_dir_all(&dir);
}
