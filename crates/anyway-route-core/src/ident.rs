// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The identity a send is given once: its uid and its session id. Both are made by chance, from
//! the operating system's seed (through the standard library's hasher keys), and then stored;
//! nothing here is meant to be hard to guess, only unlikely to be met twice.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::entry;
use crate::line::{self, Line};

/// A number that is different on every call and on every run.
pub fn random_u64() -> u64 {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let n = CALLS.fetch_add(1, Ordering::Relaxed);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    RandomState::new().hash_one((n, t))
}

/// Which run of the program this is: 16 random bytes, drawn at the first call and the same until
/// the program ends (GetInstance). It tells one engine at two addresses from two with one
/// device ID. In memory only: never in a file (it would be copied with it) nor in a log.
pub fn instance() -> [u8; 16] {
    static DRAWN: std::sync::OnceLock<[u8; 16]> = std::sync::OnceLock::new();
    *DRAWN.get_or_init(|| {
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&random_u64().to_be_bytes());
        bytes[8..].copy_from_slice(&random_u64().to_be_bytes());
        bytes
    })
}

/// The file beside the patch file that keeps the engine's device ID.
pub const DEVICE_ID_FILE: &str = "device-id";

/// 16 bytes as 32 lower-case hexadecimal digits.
pub fn hex(bytes: &[u8; 16]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn read_hex(text: &str) -> Option<[u8; 16]> {
    let text = text.trim();
    if text.len() != 32 || !text.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut out = [0; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// The engine's device ID (the device core's `aid`): read from `DEVICE_ID_FILE` in `dir`, or,
/// when there is none or it does not read, the one the file of the Dante output blocks keeps
/// ([`crate::dante::store::kept_id`]: with another, this computer would not know itself among those
/// that carry the lines), else 16 random bytes; written there when `write` (kept
/// for this run only otherwise). Never in the patch file. The line says what was done, when
/// something was.
pub fn device_id(dir: &std::path::Path, write: bool) -> ([u8; 16], Option<Line>) {
    let path = dir.join(DEVICE_ID_FILE);
    let found = std::fs::read_to_string(&path).ok();
    if let Some(aid) = found.as_deref().and_then(read_hex) {
        return (aid, None);
    }
    let lost = match found {
        Some(_) => "the one kept did not read; ",
        None => "",
    };
    let (aid, there, made) = match crate::dante::store::kept_id(dir) {
        Some(aid) => {
            let there = entry!(Info, File, "{} has it; ", crate::dante::store::DANTE_FILE);
            (aid, Some(there), "taken from there")
        }
        None => {
            let mut aid = [0; 16];
            aid[..8].copy_from_slice(&random_u64().to_be_bytes());
            aid[8..].copy_from_slice(&random_u64().to_be_bytes());
            (aid, None, "made")
        }
    };
    let why = entry!(Info, File, "{}{}", lost, there);
    if !write {
        return (
            aid,
            Some(entry!(
                Info,
                File,
                "device ID: {} ({}{} for this run only: nothing is written beside the patch file)",
                line::id(hex(&aid)),
                why,
                made
            )),
        );
    }
    let line = match write_whole(&path, format!("{}\n", hex(&aid)).as_bytes()) {
        Ok(()) => entry!(
            Info,
            File,
            "device ID: {} ({}{} and kept in {})",
            line::id(hex(&aid)),
            why,
            made,
            line::path(&path)
        ),
        Err(e) => entry!(
            Error,
            File,
            "device ID: {} ({}{}, but it cannot be kept in {}: {})",
            line::id(hex(&aid)),
            why,
            made,
            line::path(&path),
            line::other(e)
        ),
    };
    (aid, Some(line))
}

/// Writes `bytes` to `path` whole or not at all: to a file beside it, flushed to disk, then
/// renamed over it, so a crash leaves the old file or the new one, never a part; and the folder
/// is synced after the rename, as the patch store does, so that a power loss just after does
/// not bring the old state back (no device ID: a new one, and a new identity to controllers).
pub fn write_whole(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut part = path.as_os_str().to_owned();
    part.push(".new");
    let part = std::path::PathBuf::from(part);
    let written = (|| {
        let mut f = std::fs::File::create(&part)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&part, path)
    })();
    match &written {
        Ok(()) => crate::store::sync_folder(path),
        Err(_) => {
            let _ = std::fs::remove_file(&part);
        }
    }
    written
}

/// 32 lowercase hexadecimal digits.
pub fn new_uid() -> String {
    uid_from(&mut random_u64)
}

/// A session id in 1 to u32::MAX that is not in `taken`.
pub fn new_session_id(taken: &[u64]) -> u64 {
    session_id_from(&mut || random_u64() as u32, taken)
}

pub(crate) fn uid_from(random: &mut dyn FnMut() -> u64) -> String {
    format!("{:016x}{:016x}", random(), random())
}

/// Counts on from what `random` gives, so it ends: `taken` holds fewer than u32::MAX numbers.
pub(crate) fn session_id_from(random: &mut dyn FnMut() -> u32, taken: &[u64]) -> u64 {
    let mut id = u64::from(random());
    loop {
        if id == 0 || id > u64::from(u32::MAX) {
            id = 1;
        }
        if !taken.contains(&id) {
            return id;
        }
        id += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("anyway-route-aid-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// System review 2026-12-22, finding 9: the rename is kept by syncing its folder.
    #[test]
    fn a_file_written_whole_has_its_folder_synced_after_the_rename() {
        let d = scratch("folder-sync");
        let _ = crate::store::take_synced();
        write_whole(&d.join("device-id"), b"x\n").unwrap();
        assert_eq!(crate::store::take_synced(), std::slice::from_ref(&d));
        // A write that fails syncs nothing and leaves no part behind.
        assert!(write_whole(&d.join("no-such-folder").join("device-id"), b"x\n").is_err());
        assert!(crate::store::take_synced().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_device_id_is_made_once_and_kept() {
        let d = scratch("kept");
        let (first, said) = device_id(&d, true);
        assert_ne!(first, [0; 16]);
        assert!(said.is_some_and(|l| l.contains("made")));
        let text = std::fs::read_to_string(d.join(DEVICE_ID_FILE)).unwrap();
        assert_eq!(text.trim(), hex(&first));
        let (again, said) = device_id(&d, true);
        assert_eq!(again, first);
        assert_eq!(said, None);
        // Written whole by a rename: no part file is left beside it.
        let left: Vec<_> = std::fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, [std::ffi::OsString::from(DEVICE_ID_FILE)]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_device_id_that_cannot_be_written_leaves_no_part_and_is_said() {
        let d = scratch("unwritable");
        // A folder where the file would go: the rename fails after the part is written.
        std::fs::create_dir(d.join(DEVICE_ID_FILE)).unwrap();
        std::fs::write(d.join(DEVICE_ID_FILE).join("x"), "").unwrap();
        let (aid, said) = device_id(&d, true);
        assert_ne!(aid, [0; 16]);
        assert!(said.is_some_and(|l| l.contains("cannot be kept")));
        assert!(!d.join(format!("{DEVICE_ID_FILE}.new")).exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_device_id_that_does_not_read_is_replaced_and_said() {
        let d = scratch("bad");
        std::fs::write(d.join(DEVICE_ID_FILE), "not hex\n").unwrap();
        let (aid, said) = device_id(&d, true);
        assert_ne!(aid, [0; 16]);
        assert!(said.is_some_and(|l| l.contains("did not read")));
        let text = std::fs::read_to_string(d.join(DEVICE_ID_FILE)).unwrap();
        assert_eq!(text.trim(), hex(&aid));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// The engine must find itself among the computers that carry the Dante output blocks after a
    /// flash fault in the small file alone.
    #[test]
    fn a_lost_or_damaged_device_id_is_taken_from_the_dante_lines() {
        use crate::dante::{document, store};
        let d = scratch("from-lines");
        let own = document::Id([0x5a; 16]);
        let doc = document::Document::new(own, "Studio A", &mut random_u64);
        let lines = store::DanteStore::beside(&d.join("patch.toml"), crate::store::Mode::Normal);
        lines.save(&doc).unwrap();
        for damage in [None, Some("not hex\n"), Some("")] {
            let _ = std::fs::remove_file(d.join(DEVICE_ID_FILE));
            if let Some(text) = damage {
                std::fs::write(d.join(DEVICE_ID_FILE), text).unwrap();
            }
            let (aid, said) = device_id(&d, true);
            assert_eq!(aid, own.0);
            assert!(said.is_some_and(|l| l.contains("dante.toml has it; taken from there")));
            assert_eq!(device_id(&d, true), (own.0, None), "written again");
        }
        // The lines' own file damaged: the copy before it has the ID too.
        lines.save(&doc).unwrap();
        std::fs::write(lines.path(), "x").unwrap();
        std::fs::remove_file(d.join(DEVICE_ID_FILE)).unwrap();
        assert_eq!(device_id(&d, true).0, own.0);
        // The ID's own file reads: it counts, whatever the lines say (a folder copied here).
        std::fs::write(d.join(DEVICE_ID_FILE), format!("{}\n", hex(&[7; 16]))).unwrap();
        assert_eq!(device_id(&d, true), ([7; 16], None));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_device_id_not_written_is_kept_for_the_run_only() {
        let d = scratch("ro");
        let (aid, said) = device_id(&d, false);
        assert_ne!(aid, [0; 16]);
        assert!(said.is_some_and(|l| l.contains("this run")));
        assert!(!d.join(DEVICE_ID_FILE).exists());
        // One there is read, never written.
        std::fs::write(d.join(DEVICE_ID_FILE), format!("{}\n", hex(&[7; 16]))).unwrap();
        assert_eq!(device_id(&d, false), ([7; 16], None));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_uid_is_32_lowercase_hex_digits_and_differs_each_time() {
        let a = new_uid();
        let b = new_uid();
        for u in [&a, &b] {
            assert_eq!(u.len(), 32);
            assert!(u.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')));
        }
        assert_ne!(a, b);
    }

    #[test]
    fn a_uid_pads_with_zeros() {
        assert_eq!(
            uid_from(&mut || 0xab),
            format!("{:016x}{:016x}", 0xab, 0xab)
        );
    }

    #[test]
    fn a_session_id_is_in_range_and_not_taken() {
        for _ in 0..1000 {
            let id = new_session_id(&[]);
            assert!((1..=u64::from(u32::MAX)).contains(&id));
        }
        assert_eq!(session_id_from(&mut || 5, &[5, 6]), 7);
        assert_eq!(session_id_from(&mut || 0, &[]), 1);
        assert_eq!(session_id_from(&mut || u32::MAX, &[u64::from(u32::MAX)]), 1);
        let taken: Vec<u64> = (1..=50).collect();
        assert!(!taken.contains(&new_session_id(&taken)));
    }
}
