// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The patch file on disk: written safely, never overwritten when it cannot be read, and read
//! from its previous copy when it is damaged.
//!
//! **A save** writes `<file>.tmp` with a checksum line at its end, syncs it, copies the current
//! file to `<file>.previous` and syncs that copy, renames the temporary over the file, and
//! syncs the folder, so that the rename itself survives a power cut.
//!
//! **A load** checks the checksum line when there is one (a file without one, written by hand
//! or by an earlier Anyway Route, is read as it is). A file that cannot be read for damage (it
//! cannot be read from the disk, is not UTF-8, is not TOML, contradicts itself, or does not
//! match its checksum) is replaced in memory by `<file>.previous`, when that one can be read:
//! [`Loaded::Recovered`]. A file written by a newer Anyway Route is not damage: it is never
//! replaced, and nothing is saved over it.

use crate::patch::{Patch, ReadError, PATCH_VERSION};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// What a store may write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Saves are written.
    #[default]
    Normal,
    /// Nothing is written: a save keeps the patch in memory only (`--read-only`).
    ReadOnly,
    /// Nothing is written, and the core refuses changes from controllers: the file decides
    /// (`--pinned`). A save of what the engine learns keeps it in memory only.
    Pinned,
}

/// The first words of the checksum line a save ends the file with; then 8 hexadecimal digits.
pub const CHECKSUM_PREFIX: &str = "# crc32 ";

/// The rest of the checksum line, for a person reading the file.
const CHECKSUM_NOTE: &str =
    ": written by Anyway Route over the lines above; remove this line if you edit the file by hand";

/// How many damaged files are kept aside (`.damaged`, then `.damaged.1` to `.damaged.8`); past
/// that a damaged file is left where it is and nothing is saved over it.
pub const DAMAGED_KEPT: u32 = 9;

pub struct Store {
    path: PathBuf,
    mode: Mode,
    unreadable: bool,
    /// A patch the next load() gives, in place of reading the file (see [`Store::with_patch`]).
    preloaded: Option<Patch>,
    /// The version of the file the last load() read, when that was older than PATCH_VERSION.
    migrated: Option<u32>,
    /// The bytes of the version 1 file the last load() migrated, until a save has kept them.
    v1_bytes: std::cell::RefCell<Option<Vec<u8>>>,
    v1_taken: bool,
}

pub enum Loaded {
    Patch(Patch),
    /// The file could not be read for damage, and `<file>.previous` could: this is its patch,
    /// with the reason the file could not be read. The damaged file is still in place; see
    /// [`Store::set_aside_damaged`].
    Recovered(Patch, String),
    Absent,
    /// The reason, for the history.
    Unreadable(String),
}

/// Where the patch file lives by default. Systems other than macOS, Linux and Windows
/// get `patch.toml` in the current folder; an app there passes its own path.
pub fn default_path() -> PathBuf {
    places(&|k| std::env::var_os(k)).0
}

/// Where this program (then called Cielo) kept the patch file before it was Anyway Route, or None
/// where the place did not change (a system with no default folder, or no home to find it in).
pub fn legacy_default_path() -> Option<PathBuf> {
    places(&|k| std::env::var_os(k)).1
}

/// The default place and the one before the rename, from the environment `env` reads.
fn places(env: &dyn Fn(&str) -> Option<OsString>) -> (PathBuf, Option<PathBuf>) {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = env("HOME") {
            let support = PathBuf::from(home).join("Library/Application Support");
            return (
                support.join("Anyway Route/patch.toml"),
                Some(support.join("Cielo/patch.toml")),
            );
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(x) = env("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            let x = PathBuf::from(x);
            return (
                x.join("anyway-route/patch.toml"),
                Some(x.join("cielo/patch.toml")),
            );
        }
        if let Some(home) = env("HOME") {
            let c = PathBuf::from(home).join(".config");
            return (
                c.join("anyway-route/patch.toml"),
                Some(c.join("cielo/patch.toml")),
            );
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(a) = env("APPDATA") {
            let a = PathBuf::from(a);
            return (
                a.join("Anyway Route\\patch.toml"),
                Some(a.join("Cielo\\patch.toml")),
            );
        }
    }
    let _ = env;
    (PathBuf::from("patch.toml"), None)
}

/// Brings a patch file saved under the old name forward: when nothing is at `new` and a file is
/// at `old`, copies it to `new` (making the folder) and returns true. The old file is left where
/// it is, never moved or changed, so an older build can still use it. False when there is
/// nothing to bring (something is at `new` already, or nothing at `old`). Only `patch.toml` is
/// copied: its `.previous`, `.v1` and history log stay behind.
pub fn adopt_legacy_patch(new: &Path, old: &Path) -> io::Result<bool> {
    if new.symlink_metadata().is_ok() {
        return Ok(false);
    }
    match old.metadata() {
        Ok(m) if m.is_file() => {}
        Ok(_) => return Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    }
    if let Some(folder) = new.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder)?;
    }
    // Written beside the new place and renamed in, so a failure half way leaves no short file.
    let tmp = with_suffix(new, ".tmp");
    copy_synced(old, &tmp)?;
    std::fs::rename(&tmp, new)?;
    Ok(true)
}

/// Copies `from` to `to` and syncs `to` to the disk before returning.
#[cfg(not(windows))]
fn copy_synced(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::copy(from, to)?;
    // fsync is allowed on a descriptor opened for reading only.
    std::fs::File::open(to)?.sync_all()
}

/// Copies `from` to `to` and syncs `to` to the disk before returning. On Windows a sync
/// (FlushFileBuffers) needs a handle with write access: on one opened for reading only it fails
/// with "Access is denied" (os error 5). And `std::fs::copy` (CopyFileEx) carries the old file's
/// attributes over, read-only among them, so the copy could not be reopened for writing either.
/// The bytes are written through one handle made for writing instead, and synced through it.
#[cfg(windows)]
fn copy_synced(from: &Path, to: &Path) -> io::Result<()> {
    let mut src = std::fs::File::open(from)?;
    let mut dst = std::fs::File::create(to)?;
    io::copy(&mut src, &mut dst)?;
    dst.sync_all()
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s: OsString = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Why a store could not be locked.
#[derive(Debug)]
pub enum LockError {
    /// Another engine holds it.
    Held(PathBuf),
    /// The lock file could not be made or locked, for another reason.
    Failed(PathBuf, String),
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LockError::Held(store) => write!(
                f,
                "another Anyway Route engine is already running on the patch file {}; stop it first (two engines on one store would send the same sessions to the same addresses)",
                store.display()
            ),
            LockError::Failed(store, why) => {
                write!(f, "the patch file {} could not be locked: {why}", store.display())
            }
        }
    }
}

/// An engine's claim on a store, held for its life, on a file beside the patch file (its name
/// with `.lock` added): on Unix an advisory lock (`flock`) on it, on Windows the file held open
/// with no sharing, so that no other handle to it can be opened. The system drops either when
/// the process ends, however it ends, so a crash leaves nothing to clear. On another system
/// there is no lock yet and a store is never refused.
pub struct StoreLock {
    #[cfg(any(unix, windows))]
    _file: std::fs::File,
}

impl StoreLock {
    /// Takes the lock for the store at `patch`, or says why not. It does not wait, and makes no
    /// folder: a store whose folder is not there yet has nothing another engine could share, and
    /// is told (`Failed`) like one whose folder cannot be written.
    pub fn take(patch: &Path) -> Result<StoreLock, LockError> {
        StoreLock::take_with(patch, true)
    }

    /// As [`StoreLock::take`]; with `create` false (a store that writes nothing) the lock file
    /// is not made: one already there is locked, and none there is told (`Failed`).
    pub fn take_with(patch: &Path, create: bool) -> Result<StoreLock, LockError> {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let mut name = patch.as_os_str().to_owned();
            name.push(".lock");
            let lock = PathBuf::from(name);
            let failed = |e: io::Error| LockError::Failed(patch.to_path_buf(), e.to_string());
            // flock takes a descriptor opened for reading as well.
            let file = std::fs::OpenOptions::new()
                .create(create)
                .truncate(false)
                .read(!create)
                .write(create)
                .open(&lock)
                .map_err(|e| {
                    if !create && e.kind() == io::ErrorKind::NotFound {
                        failed(io::Error::other(
                            "nothing is written in this mode, so no lock file is made (one made by hand beside the patch file is used)",
                        ))
                    } else {
                        failed(e)
                    }
                })?;
            // SAFETY: flock on a file descriptor this value owns; it takes no pointers.
            let taken = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if taken != 0 {
                let e = io::Error::last_os_error();
                return Err(if e.kind() == io::ErrorKind::WouldBlock {
                    LockError::Held(patch.to_path_buf())
                } else {
                    failed(e)
                });
            }
            Ok(StoreLock { _file: file })
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // ERROR_SHARING_VIOLATION: another handle has the file open with no sharing.
            const SHARING_VIOLATION: i32 = 32;
            let mut name = patch.as_os_str().to_owned();
            name.push(".lock");
            let lock = PathBuf::from(name);
            let file = std::fs::OpenOptions::new()
                .create(create)
                .truncate(false)
                .read(!create)
                .write(create)
                .share_mode(0)
                .open(&lock)
                .map_err(|e| {
                    if e.raw_os_error() == Some(SHARING_VIOLATION) {
                        LockError::Held(patch.to_path_buf())
                    } else if !create && e.kind() == io::ErrorKind::NotFound {
                        LockError::Failed(
                            patch.to_path_buf(),
                            "nothing is written in this mode, so no lock file is made (one made by hand beside the patch file is used)".into(),
                        )
                    } else {
                        LockError::Failed(patch.to_path_buf(), e.to_string())
                    }
                })?;
            Ok(StoreLock { _file: file })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (patch, create);
            Ok(StoreLock {})
        }
    }
}

impl Store {
    pub fn at(path: PathBuf) -> Store {
        Store {
            path,
            mode: Mode::Normal,
            unreadable: false,
            preloaded: None,
            migrated: None,
            v1_bytes: Default::default(),
            v1_taken: false,
        }
    }

    /// The same store, writing as `mode` says.
    pub fn with_mode(mut self, mode: Mode) -> Store {
        self.mode = mode;
        self
    }

    /// The same store, whose next load() gives `patch` without reading the file: a read-only
    /// engine started again (on a new address) keeps the changes it holds in memory.
    pub fn with_patch(mut self, patch: Patch) -> Store {
        self.preloaded = Some(patch);
        self
    }

    pub fn store_mode(&self) -> Mode {
        self.mode
    }

    /// Nothing is saved from now on, for the life of this Store (a damaged file that could not
    /// be set aside is left alone).
    pub fn mark_unreadable(&mut self) {
        self.unreadable = true;
    }

    /// Moves the damaged file aside after a load gave [`Loaded::Recovered`], to the first free
    /// name of `<file>.damaged`, `<file>.damaged.1` ... `<file>.damaged.8` (an earlier one is
    /// never overwritten), and syncs the folder. Returns where it went. Nothing is moved in a
    /// mode other than Normal.
    pub fn set_aside_damaged(&self) -> io::Result<PathBuf> {
        if self.mode != Mode::Normal {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "nothing is written in this mode",
            ));
        }
        for n in 0..DAMAGED_KEPT {
            let to = if n == 0 {
                with_suffix(&self.path, ".damaged")
            } else {
                with_suffix(&self.path, &format!(".damaged.{n}"))
            };
            if to.symlink_metadata().is_ok() {
                continue;
            }
            std::fs::rename(&self.path, &to)?;
            sync_folder(&self.path);
            return Ok(to);
        }
        Err(io::Error::other(format!(
            "{DAMAGED_KEPT} damaged copies are kept already; remove them to let one more be kept"
        )))
    }

    /// The version of the file the last load() read, when it was older than the current one
    /// and the patch was brought up to date in memory; the file itself is rewritten by the
    /// next save, which keeps the old file as `.previous`.
    /// Whether something already exists at `<file>.v1`, where the first save after a migration
    /// would keep the version 1 bytes; it is then left alone and they are not kept. Looked at
    /// by the last load() of a version 1 file.
    pub fn v1_copy_taken(&self) -> bool {
        self.v1_taken
    }

    pub fn migrated_from(&self) -> Option<u32> {
        self.migrated
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&mut self) -> Loaded {
        self.migrated = None;
        *self.v1_bytes.get_mut() = None;
        self.v1_taken = false;
        if let Some(p) = self.preloaded.take() {
            return Loaded::Patch(p);
        }
        let why = match read_patch(&self.path) {
            Read::Patch(p, was, text) => {
                self.migrated = was;
                if was == Some(1) {
                    *self.v1_bytes.get_mut() = Some(text.into_bytes());
                    self.v1_taken = with_suffix(&self.path, ".v1").symlink_metadata().is_ok();
                }
                return Loaded::Patch(p);
            }
            Read::Absent => return Loaded::Absent,
            Read::Newer(why) => {
                self.unreadable = true;
                return Loaded::Unreadable(why);
            }
            Read::Damaged(why) => why,
        };
        let previous = with_suffix(&self.path, ".previous");
        match read_patch(&previous) {
            Read::Patch(p, was, _) => {
                // Brought up to date in memory like the file itself; the version 1 bytes are
                // the file's to keep, not the previous copy's.
                self.migrated = was;
                Loaded::Recovered(p, why)
            }
            Read::Absent => {
                self.unreadable = true;
                Loaded::Unreadable(why)
            }
            Read::Newer(also) | Read::Damaged(also) => {
                self.unreadable = true;
                Loaded::Unreadable(format!("{why}; and {also}"))
            }
        }
    }

    /// Writes `<file>.tmp` (the patch and its checksum line), syncs it, copies the current file
    /// to `<file>.previous` and syncs the copy, renames the temporary over the file and syncs the
    /// folder. A temporary left by a failure is removed. After load() returned Unreadable (or
    /// [`Store::mark_unreadable`]), save() refuses with an error and writes nothing, for the
    /// life of this Store. In a mode other than Normal it writes nothing and returns Ok: the
    /// patch is kept in memory only.
    pub fn save(&self, patch: &Patch) -> io::Result<()> {
        use std::io::Write;
        if self.mode != Mode::Normal {
            return Ok(());
        }
        if self.unreadable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the patch file could not be read, so it is left alone",
            ));
        }
        let mut text = toml::to_string_pretty(patch).map_err(io::Error::other)?;
        text.push_str(&checksum_line(&text));
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = with_suffix(&self.path, ".tmp");
        let written = (|| {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()
        })();
        if let Err(e) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        // The first save after a migration keeps the version 1 bytes, once, for good: an
        // existing copy is never touched. A failure fails the save like a failed previous copy.
        // Written like the patch file (temporary, sync, rename), so the copy is whole or absent.
        if let Some(bytes) = self.v1_bytes.borrow().as_ref() {
            let v1 = with_suffix(&self.path, ".v1");
            if v1.symlink_metadata().is_err() {
                let v1_tmp = with_suffix(&v1, ".tmp");
                let written = (|| {
                    let mut f = std::fs::File::create(&v1_tmp)?;
                    f.write_all(bytes)?;
                    f.sync_all()?;
                    drop(f);
                    std::fs::rename(&v1_tmp, &v1)
                })();
                if let Err(e) = written {
                    let _ = std::fs::remove_file(&v1_tmp);
                    let _ = std::fs::remove_file(&tmp);
                    return Err(e);
                }
            }
        }
        // Copy, not rename: the patch file must exist at every moment once it has existed.
        // The copy is synced: it is the way back when the file is damaged. If the copy fails,
        // the patch file is untouched.
        if self.path.exists() {
            if let Err(e) = copy_synced(&self.path, &with_suffix(&self.path, ".previous")) {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        }
        if let Err(e) = std::fs::rename(&tmp, &self.path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        // Without this the rename may be lost at a power cut on some filesystems, and the old
        // file come back.
        sync_folder(&self.path);
        // Kept now; a later save does not write it again, even if the copy was removed.
        *self.v1_bytes.borrow_mut() = None;
        Ok(())
    }
}

/// What reading one file gave.
enum Read {
    /// The patch, the version it was migrated from, and the text.
    Patch(Patch, Option<u32>, String),
    Absent,
    /// Written by a newer Anyway Route: not damage.
    Newer(String),
    /// Damaged: the reason.
    Damaged(String),
}

fn read_patch(path: &Path) -> Read {
    let at = path.display();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Read::Absent,
        Err(e) => return Read::Damaged(format!("cannot read {at}: {e}")),
    };
    let parsed = Patch::parse_file(&text);
    // A newer Anyway Route's file is that, whatever its last line: it is never set aside.
    if let Err(ReadError::Newer(v)) = parsed {
        return Read::Newer(format!(
            "{at} is version {v}, newer than this program understands ({PATCH_VERSION})"
        ));
    }
    if let Err(why) = check_checksum(&text) {
        return Read::Damaged(format!("{at} {why}"));
    }
    match parsed {
        Ok((p, was)) => Read::Patch(p, was, text),
        Err(ReadError::Newer(_)) => unreachable!("returned above"),
        Err(ReadError::Contradicts(why)) => {
            Read::Damaged(format!("{at} contradicts itself: {why}"))
        }
        Err(ReadError::Syntax(e)) => Read::Damaged(format!("cannot parse {at}: {e}")),
    }
}

/// The CRC-32 (IEEE 802.3, the zlib one) of `bytes`, bit by bit: a patch file is a few KB and
/// saved at a person's pace, so no table is kept.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// The line a save ends the file with, over `text` (which ends with a newline).
fn checksum_line(text: &str) -> String {
    format!(
        "{CHECKSUM_PREFIX}{:08x}{CHECKSUM_NOTE}\n",
        crc32(text.as_bytes())
    )
}

/// Ok when the file's last line is no checksum line, or is one that matches the lines above
/// it; else why not (after the file's name).
fn check_checksum(text: &str) -> Result<(), String> {
    let body = text.strip_suffix('\n').unwrap_or(text);
    let start = body.rfind('\n').map_or(0, |i| i + 1);
    let Some(rest) = body[start..].strip_prefix(CHECKSUM_PREFIX) else {
        return Ok(());
    };
    let said = rest
        .get(..8)
        .and_then(|h| u32::from_str_radix(h, 16).ok())
        .ok_or_else(|| "has a checksum line that cannot be read".to_string())?;
    let got = crc32(&text.as_bytes()[..start]);
    if got == said {
        Ok(())
    } else {
        Err(format!(
            "does not match its checksum (crc32 {got:08x}, the file says {said:08x}): damaged, or edited by hand without removing the checksum line"
        ))
    }
}

/// Syncs the folder holding `file`, so that a rename in it is kept. Best effort: a filesystem
/// that cannot sync a folder has nothing more to do. On Windows a folder is not opened to sync.
fn sync_folder(file: &Path) {
    #[cfg(unix)]
    {
        let dir = match file.parent() {
            Some(d) if !d.as_os_str().is_empty() => d,
            _ => Path::new("."),
        };
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = file;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patch::{Format, MapEntry, PathEntry, SendStream, Subscription, SEND_PORT};
    use std::fs;

    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Dir {
            let d = std::env::temp_dir()
                .join(format!("anyway-route-store-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn file(&self) -> PathBuf {
            self.0.join("patch.toml")
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample() -> Patch {
        let mut p = Patch::new(
            "Anyway Route test",
            Some("Example Device"),
            vec!["Out 1".into(), "Out 2".into()],
        );
        p.add(Subscription {
            id: 1,
            label: "Desk".into(),
            name: "Example Stream".into(),
            identity: Some("abc".into()),
            enabled: true,
            last_ptp: true,
            redundant_set: 0,
            map: vec![MapEntry {
                output: 2,
                channel: 1,
            }],
            paths: vec![PathEntry {
                endpoint: 1,
                sdp: Some("v=0\ns=Example Stream\n".into()),
            }],
        })
        .unwrap();
        p
    }

    #[test]
    fn a_patch_round_trips() {
        let d = Dir::new("rt");
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Absent));
        s.save(&sample()).unwrap();
        let mut s2 = Store::at(d.file());
        match s2.load() {
            Loaded::Patch(p) => assert_eq!(p, sample()),
            _ => panic!("not loaded"),
        }
    }

    #[test]
    fn saving_keeps_the_previous_copy() {
        let d = Dir::new("prev");
        let s = Store::at(d.file());
        let first = sample();
        s.save(&first).unwrap();
        let mut second = first.clone();
        second.name = "Changed".into();
        s.save(&second).unwrap();
        let prev = fs::read_to_string(d.0.join("patch.toml.previous")).unwrap();
        assert_eq!(toml::from_str::<Patch>(&prev).unwrap(), first);
        assert!(!d.0.join("patch.toml.tmp").exists());
    }

    /// The default places for a home folder at `home`, on the system running the test.
    fn places_in(home: &Path) -> (PathBuf, Option<PathBuf>) {
        let h = home.as_os_str().to_owned();
        places(&move |k| match k {
            "HOME" | "APPDATA" => Some(h.clone()),
            _ => None,
        })
    }

    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    #[test]
    fn the_default_place_is_new_and_the_old_one_is_known() {
        let (new, old) = places_in(Path::new("/tmp/places-h"));
        let old = old.expect("an old place on this system");
        let (new, old) = (
            new.to_string_lossy().to_lowercase(),
            old.to_string_lossy().to_lowercase(),
        );
        assert!(
            new.contains("anyway") && new.contains("route") && !new.contains("cielo"),
            "{new}"
        );
        assert!(old.contains("cielo") && !old.contains("anyway"), "{old}");
    }

    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    #[test]
    fn a_patch_file_saved_under_the_old_name_and_place_still_loads() {
        // The version 2 fixture is a file as the program wrote it under its old name.
        let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/v2/full.toml");
        let saved = fs::read(fixture).unwrap();
        let direct = match Store::at(PathBuf::from(fixture)).load() {
            Loaded::Patch(p) => p,
            _ => panic!("the fixture loads"),
        };

        let d = Dir::new("legacy");
        let (new, old) = places_in(&d.0);
        let old = old.unwrap();
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, &saved).unwrap();
        fs::write(with_suffix(&old, ".previous"), b"an older copy").unwrap();
        assert!(!new.exists());

        assert!(adopt_legacy_patch(&new, &old).unwrap(), "brought forward");
        // Copied, not moved; the old file is as it was and its companions stay behind.
        assert_eq!(fs::read(&old).unwrap(), saved);
        assert_eq!(fs::read(&new).unwrap(), saved);
        assert!(!with_suffix(&new, ".previous").exists());
        assert!(!with_suffix(&new, ".tmp").exists());
        match Store::at(new.clone()).load() {
            Loaded::Patch(p) => assert_eq!(p, direct),
            _ => panic!("the copy loads"),
        }

        // Once there is a file at the new place nothing is copied over it.
        fs::write(&new, b"newer").unwrap();
        assert!(!adopt_legacy_patch(&new, &old).unwrap());
        assert_eq!(fs::read(&new).unwrap(), b"newer");
    }

    #[test]
    fn a_read_only_patch_file_at_the_old_place_is_brought_forward() {
        let d = Dir::new("legacyro");
        let (new, old) = (d.0.join("new/patch.toml"), d.0.join("old/patch.toml"));
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, b"name = \"x\"\n").unwrap();
        let mut ro = fs::metadata(&old).unwrap().permissions();
        ro.set_readonly(true);
        fs::set_permissions(&old, ro.clone()).unwrap();

        let brought = adopt_legacy_patch(&new, &old);
        // Writable again, so the folder can be removed (Windows refuses to delete a read-only file).
        #[allow(clippy::permissions_set_readonly_false)]
        ro.set_readonly(false);
        fs::set_permissions(&old, ro).unwrap();
        if new.exists() {
            let mut w = fs::metadata(&new).unwrap().permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            w.set_readonly(false);
            fs::set_permissions(&new, w).unwrap();
        }

        assert!(brought.unwrap(), "brought forward");
        assert_eq!(fs::read(&new).unwrap(), b"name = \"x\"\n");
        assert_eq!(fs::read(&old).unwrap(), b"name = \"x\"\n");
        assert!(!with_suffix(&new, ".tmp").exists());
    }

    #[test]
    fn nothing_at_the_old_place_brings_nothing() {
        let d = Dir::new("nolegacy");
        let new = d.0.join("new/patch.toml");
        assert!(!adopt_legacy_patch(&new, &d.0.join("old/patch.toml")).unwrap());
        assert!(!new.exists() && !d.0.join("new").exists());
        // A folder at the old place is not a patch file.
        fs::create_dir_all(d.0.join("old/patch.toml")).unwrap();
        assert!(!adopt_legacy_patch(&new, &d.0.join("old/patch.toml")).unwrap());
    }

    #[test]
    fn a_damaged_file_is_never_overwritten() {
        let d = Dir::new("bad");
        fs::write(d.file(), b"this is [not toml").unwrap();
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Unreadable(_)));
        assert!(s.save(&sample()).is_err());
        assert_eq!(fs::read(d.file()).unwrap(), b"this is [not toml");
        assert!(!d.0.join("patch.toml.previous").exists());
    }

    #[test]
    fn a_newer_version_is_unreadable() {
        let d = Dir::new("ver");
        let text = toml::to_string(&sample())
            .unwrap()
            .replace("version = 2", "version = 3");
        fs::write(d.file(), &text).unwrap();
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Unreadable(_)));
        assert!(s.save(&sample()).is_err());
        assert_eq!(fs::read_to_string(d.file()).unwrap(), text);
    }

    /// A version 1 file as an old Anyway Route wrote it, by hand: no inputs, no sends.
    const VERSION_1: &str = r#"version = 1
name = "Example Engine"
device = "Example Interface"
outputs = ["Out 1", "Out 2"]
last_id = 3

[[subscription]]
id = 1
label = "Stage left"
name = "Example Stage"
identity = "abc"
enabled = true
last_ptp = true
redundant_set = 0

[[subscription.map]]
output = 2
channel = 1

[[subscription.path]]
endpoint = 1
sdp = "v=0\r\ns=Example Stage\r\n"

[[subscription.path]]
endpoint = 3
"#;

    #[test]
    fn a_version_1_file_is_read_and_saved_as_version_2() {
        let d = Dir::new("v1");
        fs::write(d.file(), VERSION_1).unwrap();
        let mut s = Store::at(d.file());
        let Loaded::Patch(p) = s.load() else {
            panic!("a version 1 file must load");
        };
        assert_eq!(s.migrated_from(), Some(1));
        assert_eq!(p.version, 2);
        // What the file stored is what the patch holds.
        assert_eq!(p.name, "Example Engine");
        assert_eq!(p.device.as_deref(), Some("Example Interface"));
        assert_eq!(p.outputs, vec!["Out 1", "Out 2"]);
        assert_eq!(p.last_id, 3);
        let sub = &p.subscriptions[0];
        assert_eq!((sub.id, sub.label.as_str()), (1, "Stage left"));
        assert_eq!(sub.name, "Example Stage");
        assert_eq!(sub.identity.as_deref(), Some("abc"));
        assert!(sub.enabled && sub.last_ptp);
        assert_eq!(
            sub.map,
            vec![MapEntry {
                output: 2,
                channel: 1
            }]
        );
        assert_eq!(sub.paths.len(), 2);
        assert_eq!(
            sub.paths[0].sdp.as_deref(),
            Some("v=0\r\ns=Example Stage\r\n")
        );
        assert_eq!((sub.paths[1].endpoint, sub.paths[1].sdp.clone()), (3, None));
        assert!(p.sends.is_empty() && p.inputs.is_empty() && p.input_device.is_none());
        // The first save leaves the version 1 file as .previous and writes version 2.
        s.save(&p).unwrap();
        assert_eq!(
            fs::read_to_string(d.0.join("patch.toml.previous")).unwrap(),
            VERSION_1
        );
        let text = fs::read_to_string(d.file()).unwrap();
        assert!(text.starts_with("version = 2\n"), "{text}");
        let mut again = Store::at(d.file());
        assert_eq!(again.migrated_from(), None);
        match again.load() {
            Loaded::Patch(q) => assert_eq!(q, p),
            _ => panic!("not loaded"),
        }
        assert_eq!(again.migrated_from(), None);
    }

    #[test]
    fn a_version_1_file_gets_no_default_send() {
        let d = Dir::new("v1nosend");
        fs::write(d.file(), VERSION_1).unwrap();
        let mut s = Store::at(d.file());
        let Loaded::Patch(p) = s.load() else {
            panic!("a version 1 file must load");
        };
        assert!(p.sends.is_empty());
        s.save(&p).unwrap();
        let text = fs::read_to_string(d.file()).unwrap();
        assert!(!text.contains("[[send]]"), "{text}");
    }

    #[test]
    fn uid_session_and_group_survive_save_and_load() {
        let d = Dir::new("ident");
        let mut p = sample();
        p.input_device = Some("Example Input".into());
        p.inputs = vec!["In 1".into(), "In 2".into()];
        let uid = crate::ident::new_uid();
        let session_id = crate::ident::new_session_id(&[]);
        let group = p.pick_group(&Default::default(), &mut || 12_345);
        p.add_send(SendStream {
            id: p.next_id(),
            uid: uid.clone(),
            session_id,
            name: "Example Send".into(),
            enabled: false,
            group,
            port: SEND_PORT,
            sources: vec![2, 1],
            format: Format {
                encoding: "L16".into(),
                sample_rate: 44_100,
                frames_per_packet: 44,
            },
        })
        .unwrap();
        let s = Store::at(d.file());
        s.save(&p).unwrap();
        let mut s2 = Store::at(d.file());
        let Loaded::Patch(q) = s2.load() else {
            panic!("not loaded");
        };
        assert_eq!(q, p);
        let send = &q.sends[0];
        assert_eq!(
            (send.uid.as_str(), send.session_id, send.group),
            (uid.as_str(), session_id, group)
        );
        assert_eq!(send.sources, vec![2, 1]);
    }

    #[test]
    fn a_send_in_the_file_that_repeats_a_group_is_unreadable() {
        let d = Dir::new("dupgroup");
        let mut p = sample();
        p.inputs = vec!["In 1".into()];
        for n in 1..=2u32 {
            p.sends.push(SendStream {
                id: n + 1,
                uid: format!("{n:032x}"),
                session_id: u64::from(n),
                name: format!("s{n}"),
                enabled: true,
                group: "239.69.0.1".parse().unwrap(),
                port: SEND_PORT,
                sources: vec![1],
                format: Format::default(),
            });
        }
        let reason = unreadable_reason(load_text(&d, &toml::to_string(&p).unwrap()));
        assert!(reason.contains("group"), "{reason}");
    }

    #[test]
    fn the_example_in_the_patch_file_document_loads() {
        let doc = include_str!("../../../docs/patch-file.md");
        let toml = doc
            .split("```toml\n")
            .nth(1)
            .and_then(|t| t.split("```").next())
            .expect("the document has a toml example");
        let d = Dir::new("doc");
        let Loaded::Patch(p) = load_text(&d, toml) else {
            panic!("the example does not load");
        };
        assert_eq!((p.version, p.sends.len(), p.subscriptions.len()), (2, 1, 2));
        assert_eq!(p.sends[0].sources, vec![1, 2]);
    }

    #[test]
    fn a_send_in_the_file_with_a_group_that_is_not_multicast_or_port_0_is_unreadable() {
        let d = Dir::new("badgroup");
        let mut p = sample();
        p.inputs = vec!["In 1".into()];
        p.sends.push(SendStream {
            id: 2,
            uid: format!("{:032x}", 1),
            session_id: 1,
            name: "s".into(),
            enabled: true,
            group: "239.69.0.1".parse().unwrap(),
            port: SEND_PORT,
            sources: vec![1],
            format: Format::default(),
        });
        let good = toml::to_string(&p).unwrap();
        assert!(matches!(load_text(&d, &good), Loaded::Patch(_)));
        let reason = unreadable_reason(load_text(&d, &good.replace("239.69.0.1", "192.0.2.1")));
        assert!(reason.contains("group"), "{reason}");
        let reason = unreadable_reason(load_text(&d, &good.replace("port = 5004", "port = 0")));
        assert!(reason.contains("port"), "{reason}");
    }

    #[test]
    fn a_version_1_file_loads_decided_and_so_does_a_version_2_file_without_the_field() {
        let d = Dir::new("decided");
        match load_text(&d, VERSION_1) {
            Loaded::Patch(p) => assert!(p.default_send_decided),
            _ => panic!("not loaded"),
        }
        let text = toml::to_string(&sample())
            .unwrap()
            .replace("default_send_decided = false\n", "");
        assert!(!text.contains("default_send_decided"));
        match load_text(&d, &text) {
            Loaded::Patch(p) => assert!(p.default_send_decided),
            _ => panic!("not loaded"),
        }
    }

    #[test]
    fn the_first_save_after_a_migration_keeps_the_version_1_bytes_once() {
        let d = Dir::new("v1copy");
        let v1 = d.0.join("patch.toml.v1");
        fs::write(d.file(), VERSION_1).unwrap();
        let mut s = Store::at(d.file());
        let Loaded::Patch(p) = s.load() else {
            panic!("not loaded");
        };
        assert!(!v1.exists(), "nothing is written by loading");
        s.save(&p).unwrap();
        assert_eq!(fs::read(&v1).unwrap(), VERSION_1.as_bytes());
        // A later save, and a second migration, leave the copy alone.
        fs::write(&v1, b"kept").unwrap();
        s.save(&p).unwrap();
        assert_eq!(fs::read(&v1).unwrap(), b"kept");
        fs::write(d.file(), VERSION_1.replace("Example Engine", "Other")).unwrap();
        let mut s2 = Store::at(d.file());
        let Loaded::Patch(q) = s2.load() else {
            panic!("not loaded");
        };
        s2.save(&q).unwrap();
        assert_eq!(fs::read(&v1).unwrap(), b"kept");
    }

    #[test]
    fn the_version_1_copy_is_whole_or_absent() {
        let d = Dir::new("v1atomic");
        let v1 = d.0.join("patch.toml.v1");
        fs::write(d.file(), VERSION_1).unwrap();
        let mut s = Store::at(d.file());
        let Loaded::Patch(p) = s.load() else {
            panic!("not loaded");
        };
        // The temporary cannot be made: the save fails, nothing of the copy exists, and the
        // patch file is as it was.
        fs::create_dir(d.0.join("patch.toml.v1.tmp")).unwrap();
        assert!(s.save(&p).is_err());
        assert!(!v1.exists());
        assert_eq!(fs::read_to_string(d.file()).unwrap(), VERSION_1);
        fs::remove_dir(d.0.join("patch.toml.v1.tmp")).unwrap();
        // A half-written temporary from a failed run is replaced, and is gone after.
        fs::write(d.0.join("patch.toml.v1.tmp"), b"half").unwrap();
        s.save(&p).unwrap();
        assert_eq!(fs::read(&v1).unwrap(), VERSION_1.as_bytes());
        assert!(!d.0.join("patch.toml.v1.tmp").exists());
    }

    #[test]
    fn something_already_at_the_version_1_copy_is_noticed_and_left_alone() {
        let d = Dir::new("v1taken");
        fs::write(d.0.join("patch.toml.v1"), b"not ours").unwrap();
        fs::write(d.file(), VERSION_1).unwrap();
        let mut s = Store::at(d.file());
        let Loaded::Patch(p) = s.load() else {
            panic!("not loaded");
        };
        assert!(s.v1_copy_taken());
        s.save(&p).unwrap();
        assert_eq!(fs::read(d.0.join("patch.toml.v1")).unwrap(), b"not ours");
        let d2 = Dir::new("v1free");
        fs::write(d2.file(), VERSION_1).unwrap();
        let mut s = Store::at(d2.file());
        s.load();
        assert!(!s.v1_copy_taken());
    }

    #[test]
    fn a_file_that_was_never_version_1_leaves_no_copy() {
        let d = Dir::new("nov1copy");
        let s = Store::at(d.file());
        s.save(&sample()).unwrap();
        let mut s = Store::at(d.file());
        let Loaded::Patch(p) = s.load() else {
            panic!("not loaded");
        };
        s.save(&p).unwrap();
        assert!(!d.0.join("patch.toml.v1").exists());
    }

    #[test]
    fn a_leftover_temporary_does_not_hide_the_file() {
        let d = Dir::new("tmp");
        Store::at(d.file()).save(&sample()).unwrap();
        fs::write(d.0.join("patch.toml.tmp"), b"half a wri").unwrap();
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Patch(_)));
        s.save(&sample()).unwrap();
    }

    fn load_text(d: &Dir, text: &str) -> Loaded {
        fs::write(d.file(), text).unwrap();
        Store::at(d.file()).load()
    }

    fn unreadable_reason(l: Loaded) -> String {
        match l {
            Loaded::Unreadable(r) => r,
            _ => panic!("expected Unreadable"),
        }
    }

    #[test]
    fn a_file_without_last_id_does_not_reuse_an_id() {
        let d = Dir::new("nolast");
        let text: String = toml::to_string(&sample())
            .unwrap()
            .lines()
            .filter(|l| !l.starts_with("last_id"))
            .map(|l| format!("{l}\n"))
            .collect();
        assert!(!text.contains("last_id"));
        match load_text(&d, &text) {
            Loaded::Patch(mut p) => {
                assert_eq!(p.last_id, 1);
                assert_eq!(p.next_id(), 2);
                assert!(p.add(p.get(1).unwrap().clone()).is_err());
            }
            _ => panic!("not loaded"),
        }
    }

    #[test]
    fn two_subscriptions_on_one_output_in_the_file_is_unreadable() {
        let d = Dir::new("twoout");
        let mut p = sample();
        let mut other = p.get(1).unwrap().clone();
        other.id = 2;
        other.paths[0].endpoint = 2;
        p.subscriptions.push(other);
        p.last_id = 2;
        let reason = unreadable_reason(load_text(&d, &toml::to_string(&p).unwrap()));
        assert!(reason.contains("output 2"), "{reason}");
    }

    #[test]
    fn a_duplicate_subscription_id_in_the_file_is_unreadable() {
        let d = Dir::new("dupid");
        let mut p = sample();
        let mut other = p.get(1).unwrap().clone();
        other.map.clear();
        p.subscriptions.push(other);
        assert!(matches!(
            load_text(&d, &toml::to_string(&p).unwrap()),
            Loaded::Unreadable(_)
        ));
    }

    #[test]
    fn an_over_long_name_in_the_file_is_unreadable() {
        let d = Dir::new("longname");
        let mut p = sample();
        p.subscriptions[0].name = "x".repeat(crate::patch::MAX_TEXT + 1);
        let reason = unreadable_reason(load_text(&d, &toml::to_string(&p).unwrap()));
        assert!(reason.contains("name"), "{reason}");
    }

    #[test]
    fn a_channel_of_zero_in_the_file_is_unreadable() {
        let d = Dir::new("chan0");
        let mut p = sample();
        p.subscriptions[0].map[0].channel = 0;
        assert!(matches!(
            load_text(&d, &toml::to_string(&p).unwrap()),
            Loaded::Unreadable(_)
        ));
    }

    #[test]
    fn a_contradicting_file_is_never_overwritten() {
        let d = Dir::new("contra");
        let mut p = sample();
        p.subscriptions[0].paths.clear();
        let text = toml::to_string(&p).unwrap();
        fs::write(d.file(), &text).unwrap();
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Unreadable(_)));
        assert!(s.save(&sample()).is_err());
        assert_eq!(fs::read_to_string(d.file()).unwrap(), text);
    }

    #[test]
    #[allow(clippy::permissions_set_readonly_false)] // undone so the folder can be removed
    fn a_failed_previous_copy_leaves_the_patch_file_alone() {
        let d = Dir::new("prevfail");
        let s = Store::at(d.file());
        s.save(&sample()).unwrap();
        let old = fs::read(d.file()).unwrap();
        // A read-only .previous cannot be copied over, but could be renamed over.
        let prev = d.0.join("patch.toml.previous");
        fs::write(&prev, b"old previous").unwrap();
        let mut perm = fs::metadata(&prev).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(&prev, perm).unwrap();
        let mut changed = sample();
        changed.name = "Changed".into();
        assert!(s.save(&changed).is_err());
        assert_eq!(fs::read(d.file()).unwrap(), old);
        let mut perm = fs::metadata(&prev).unwrap().permissions();
        perm.set_readonly(false);
        fs::set_permissions(&prev, perm).unwrap();
    }

    #[test]
    fn a_previous_that_is_a_folder_leaves_the_patch_file_alone() {
        let d = Dir::new("prevdir");
        let s = Store::at(d.file());
        s.save(&sample()).unwrap();
        let old = fs::read(d.file()).unwrap();
        fs::create_dir(d.0.join("patch.toml.previous")).unwrap();
        assert!(s.save(&sample()).is_err());
        assert_eq!(fs::read(d.file()).unwrap(), old);
        assert!(
            !d.0.join("patch.toml.tmp").exists(),
            "a failed save leaves no temporary"
        );
    }

    #[test]
    fn crc32_is_the_zlib_one() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn a_save_ends_with_a_checksum_line_that_matches() {
        let d = Dir::new("sum");
        Store::at(d.file()).save(&sample()).unwrap();
        let text = fs::read_to_string(d.file()).unwrap();
        let last = text.lines().last().unwrap();
        assert!(last.starts_with(CHECKSUM_PREFIX), "{text}");
        let body = &text[..text.len() - last.len() - 1];
        assert!(
            last.contains(&format!("{:08x}", crc32(body.as_bytes()))),
            "{last}"
        );
        assert!(check_checksum(&text).is_ok());
        // An earlier engine's TOML reader reads the line as a comment: the patch is the same.
        assert_eq!(toml::from_str::<Patch>(&text).unwrap(), sample());
    }

    #[test]
    fn a_file_that_does_not_match_its_checksum_is_damaged() {
        let d = Dir::new("sumbad");
        Store::at(d.file()).save(&sample()).unwrap();
        let text = fs::read_to_string(d.file()).unwrap();
        // A digit flipped: the file still parses, but is not what was written.
        let flipped = text.replacen("output = 2", "output = 1", 1);
        assert_ne!(flipped, text);
        let reason = unreadable_reason(load_text(&d, &flipped));
        assert!(reason.contains("checksum"), "{reason}");
        // Without the checksum line it is a file edited by hand, and loads.
        let hand: String = flipped
            .lines()
            .filter(|l| !l.starts_with(CHECKSUM_PREFIX))
            .map(|l| format!("{l}\n"))
            .collect();
        assert!(matches!(load_text(&d, &hand), Loaded::Patch(_)));
    }

    /// Saves `first` then `second`, so that `.previous` holds `first`, and damages the file.
    fn damaged_with_previous(d: &Dir, first: &Patch, second: &Patch) -> Vec<u8> {
        let s = Store::at(d.file());
        s.save(first).unwrap();
        s.save(second).unwrap();
        let bad = b"version = 2\nname = [damaged".to_vec();
        fs::write(d.file(), &bad).unwrap();
        bad
    }

    #[test]
    fn a_damaged_file_falls_back_to_the_previous_copy() {
        let d = Dir::new("fallback");
        let first = sample();
        let mut second = sample();
        second.name = "Changed".into();
        let bad = damaged_with_previous(&d, &first, &second);
        let mut s = Store::at(d.file());
        let Loaded::Recovered(p, why) = s.load() else {
            panic!("not recovered");
        };
        assert_eq!(p, first, "the previous copy's patch");
        assert!(why.contains("cannot parse"), "{why}");
        // Nothing is written by loading.
        assert_eq!(fs::read(d.file()).unwrap(), bad);
        let aside = s.set_aside_damaged().unwrap();
        assert_eq!(aside, d.0.join("patch.toml.damaged"));
        assert_eq!(fs::read(&aside).unwrap(), bad);
        assert!(!d.file().exists());
        s.save(&p).unwrap();
        match Store::at(d.file()).load() {
            Loaded::Patch(q) => assert_eq!(q, first),
            _ => panic!("the file is whole again"),
        }
        // The previous copy was not replaced by the save (there was no file to copy).
        match read_patch(&d.0.join("patch.toml.previous")) {
            Read::Patch(q, ..) => assert_eq!(q, first),
            _ => panic!("previous kept"),
        }
        // A second damage keeps the first one aside too.
        fs::write(d.file(), &bad).unwrap();
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Recovered(..)));
        assert_eq!(
            s.set_aside_damaged().unwrap(),
            d.0.join("patch.toml.damaged.1")
        );
        assert!(d.0.join("patch.toml.damaged").exists());
    }

    #[test]
    fn a_damaged_file_with_a_damaged_previous_copy_is_unreadable_with_both_reasons() {
        let d = Dir::new("bothbad");
        fs::write(d.file(), b"this is [not toml").unwrap();
        fs::write(d.0.join("patch.toml.previous"), b"nor [this").unwrap();
        let mut s = Store::at(d.file());
        let reason = unreadable_reason(s.load());
        assert!(reason.contains("patch.toml.previous"), "{reason}");
        assert!(s.save(&sample()).is_err());
        assert_eq!(fs::read(d.file()).unwrap(), b"this is [not toml");
    }

    #[test]
    fn a_newer_file_is_not_replaced_by_the_previous_copy() {
        let d = Dir::new("newerprev");
        let s = Store::at(d.file());
        s.save(&sample()).unwrap();
        s.save(&sample()).unwrap();
        let text = toml::to_string(&sample())
            .unwrap()
            .replace("version = 2", "version = 3");
        fs::write(d.file(), &text).unwrap();
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Unreadable(_)));
        assert!(s.save(&sample()).is_err());
        assert_eq!(fs::read_to_string(d.file()).unwrap(), text);
    }

    #[test]
    fn read_only_and_pinned_stores_write_nothing() {
        for mode in [Mode::ReadOnly, Mode::Pinned] {
            let d = Dir::new("ro");
            let s = Store::at(d.file()).with_mode(mode);
            s.save(&sample()).unwrap();
            assert!(!d.file().exists(), "{mode:?}");
            assert_eq!(fs::read_dir(&d.0).unwrap().count(), 0, "{mode:?}");
            // A damaged file is read from its previous copy but not moved.
            fs::write(d.file(), b"[damaged").unwrap();
            fs::write(
                d.0.join("patch.toml.previous"),
                toml::to_string(&sample()).unwrap(),
            )
            .unwrap();
            let mut s = Store::at(d.file()).with_mode(mode);
            assert!(matches!(s.load(), Loaded::Recovered(..)));
            assert!(s.set_aside_damaged().is_err());
            assert_eq!(fs::read(d.file()).unwrap(), b"[damaged");
        }
    }

    #[test]
    fn a_preloaded_patch_is_given_without_reading_the_file() {
        let d = Dir::new("preload");
        fs::write(d.file(), b"[damaged").unwrap();
        let mut s = Store::at(d.file()).with_patch(sample());
        match s.load() {
            Loaded::Patch(p) => assert_eq!(p, sample()),
            _ => panic!("not the preloaded patch"),
        }
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn a_store_that_writes_nothing_makes_no_lock_file_but_takes_one_there() {
        let d = Dir::new("lockro");
        match StoreLock::take_with(&d.file(), false) {
            Err(LockError::Failed(_, why)) => assert!(why.contains("no lock file"), "{why}"),
            _ => panic!("no lock file is made"),
        }
        assert!(!d.0.join("patch.toml.lock").exists());
        fs::write(d.0.join("patch.toml.lock"), b"").unwrap();
        let held = StoreLock::take_with(&d.file(), false).expect("taken");
        assert!(matches!(
            StoreLock::take_with(&d.file(), false),
            Err(LockError::Held(_))
        ));
        drop(held);
    }

    #[test]
    fn a_file_that_is_not_utf8_is_unreadable_and_left_alone() {
        let d = Dir::new("utf8");
        let bytes: &[u8] = b"version = 2\nname = \"\xff\xfe\"\noutputs = []\n";
        fs::write(d.file(), bytes).unwrap();
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Unreadable(_)));
        assert!(s.save(&sample()).is_err());
        assert_eq!(fs::read(d.file()).unwrap(), bytes);
    }

    #[test]
    fn an_absent_file_is_absent() {
        let d = Dir::new("absent");
        let mut s = Store::at(d.file());
        assert!(matches!(s.load(), Loaded::Absent));
        s.save(&sample()).unwrap();
    }
}
