// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The patch file on disk: written safely, never overwritten when it cannot be read.

use crate::patch::{Patch, ReadError, PATCH_VERSION};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

pub struct Store {
    path: PathBuf,
    unreadable: bool,
    /// The version of the file the last load() read, when that was older than PATCH_VERSION.
    migrated: Option<u32>,
    /// The bytes of the version 1 file the last load() migrated, until a save has kept them.
    v1_bytes: std::cell::RefCell<Option<Vec<u8>>>,
    v1_taken: bool,
}

pub enum Loaded {
    Patch(Patch),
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
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let mut name = patch.as_os_str().to_owned();
            name.push(".lock");
            let lock = PathBuf::from(name);
            let failed = |e: io::Error| LockError::Failed(patch.to_path_buf(), e.to_string());
            let file = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&lock)
                .map_err(failed)?;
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
                .create(true)
                .truncate(false)
                .write(true)
                .share_mode(0)
                .open(&lock)
                .map_err(|e| {
                    if e.raw_os_error() == Some(SHARING_VIOLATION) {
                        LockError::Held(patch.to_path_buf())
                    } else {
                        LockError::Failed(patch.to_path_buf(), e.to_string())
                    }
                })?;
            Ok(StoreLock { _file: file })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = patch;
            Ok(StoreLock {})
        }
    }
}

impl Store {
    pub fn at(path: PathBuf) -> Store {
        Store {
            path,
            unreadable: false,
            migrated: None,
            v1_bytes: Default::default(),
            v1_taken: false,
        }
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
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Loaded::Absent,
            Err(e) => {
                self.unreadable = true;
                return Loaded::Unreadable(format!("cannot read {}: {e}", self.path.display()));
            }
        };
        match Patch::parse_file(&text) {
            Ok((p, was)) => {
                self.migrated = was;
                if was == Some(1) {
                    *self.v1_bytes.get_mut() = Some(text.into_bytes());
                    self.v1_taken = with_suffix(&self.path, ".v1").symlink_metadata().is_ok();
                }
                Loaded::Patch(p)
            }
            Err(e) => {
                self.unreadable = true;
                let at = self.path.display();
                Loaded::Unreadable(match e {
                    ReadError::Newer(v) => format!(
                        "{at} is version {v}, newer than this program understands ({PATCH_VERSION})"
                    ),
                    ReadError::Contradicts(why) => format!("{at} contradicts itself: {why}"),
                    ReadError::Syntax(e) => format!("cannot parse {at}: {e}"),
                })
            }
        }
    }

    /// Writes `<file>.tmp`, syncs it, copies the current file to `<file>.previous`, renames the temporary over the file.
    /// After load() returned Unreadable, save() refuses with an error and writes nothing, for the life of this Store.
    pub fn save(&self, patch: &Patch) -> io::Result<()> {
        use std::io::Write;
        if self.unreadable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the patch file could not be read, so it is left alone",
            ));
        }
        let text = toml::to_string_pretty(patch).map_err(io::Error::other)?;
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = with_suffix(&self.path, ".tmp");
        {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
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
                    return Err(e);
                }
            }
        }
        // Copy, not rename: the patch file must exist at every moment once it has existed.
        // If the copy fails, the patch file is untouched (the temporary is left behind).
        if self.path.exists() {
            std::fs::copy(&self.path, with_suffix(&self.path, ".previous"))?;
        }
        std::fs::rename(&tmp, &self.path)?;
        // Kept now; a later save does not write it again, even if the copy was removed.
        *self.v1_bytes.borrow_mut() = None;
        Ok(())
    }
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
