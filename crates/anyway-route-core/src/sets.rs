// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The sets of routes an engine keeps, beside the patch file: the folder `sets`, one file a set,
//! `<set ID>.set`. This is the file: read, written, its name. Which sets are kept, their limits
//! together are [`Kept`]'s; what a recall does is the core's (`core::takes`).
//!
//! A file is the bytes the set has over AES70 (`AnywaySet`, whose first byte is its format), then
//! their CRC-32 (the zlib one) in four bytes, the highest first, in every format. It is written whole
//! (a temporary, synced, renamed), and the one before it stays as `<set ID>.set.previous`.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use anyway_control_device::ocp1::to_bytes;
use anyway_control_face::numbers::limits::{self, SET_BYTES};
use anyway_control_face::numbers::set_flags;
use anyway_control_face::routes::check_set;
use anyway_control_face::wire::{from_kept, KeptError, SetEntry};

use crate::ident::{hex, read_hex};
use crate::store::{aside, crc32, second_name, sync_folder, with_suffix, write_whole};

/// The folder beside `patch.toml`.
pub const SETS_DIR: &str = "sets";

/// The folder of the sets beside a patch file: `sets`, or for a patch file of another name
/// `<name>-sets`, as two engines may have theirs in one folder.
pub fn folder(patch: &Path) -> Option<PathBuf> {
    let dir = patch.parent()?;
    Some(match patch.file_stem().and_then(|s| s.to_str()) {
        None | Some("patch") => dir.join(SETS_DIR),
        Some(name) => dir.join([name, "-", SETS_DIR].concat()),
    })
}
const CRC: usize = 4;

/// Why a file is no set to this program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetError {
    /// Written by a later program, whole: left alone.
    Newer(u8),
    /// Cut short, changed, or never a set.
    Damaged(&'static str),
}

/// The set in a file's bytes. It never panics, and what it takes [`to_file`] writes again.
pub fn from_file(bytes: &[u8]) -> Result<SetEntry, SetError> {
    if bytes.len() > SET_BYTES + CRC {
        return Err(SetError::Damaged("it is larger than a set can be"));
    }
    let Some((set, crc)) = bytes.split_last_chunk::<CRC>() else {
        return Err(SetError::Damaged("it is cut short"));
    };
    if crc32(set) != u32::from_be_bytes(*crc) {
        return Err(SetError::Damaged("it does not match its checksum"));
    }
    let set: SetEntry = from_kept(set).map_err(|e| match e {
        KeptError::Newer(f) => SetError::Newer(f),
        KeptError::Damaged => SetError::Damaged("it does not read as a set"),
    })?;
    check_set(&set).map_err(|_| SetError::Damaged("it contradicts itself"))?;
    Ok(set)
}

/// A set as its file holds it. Err: it is none that would be read again.
pub fn to_file(set: &SetEntry) -> Result<Vec<u8>, &'static str> {
    check_set(set).map_err(|_| "the set contradicts itself")?;
    let mut bytes = to_bytes(set).map_err(|_| "a text or a list of the set is too long")?;
    if bytes.len() > SET_BYTES {
        return Err("the set is too large");
    }
    bytes.extend(crc32(&bytes).to_be_bytes());
    Ok(bytes)
}

/// The file of the set `id`, in the folder `dir` of the sets.
pub fn path(dir: &Path, id: &[u8; 16]) -> PathBuf {
    dir.join(format!("{}.set", hex(id)))
}

/// The sets that have a file in `dir`, or only a previous one, by their IDs in order; none when there
/// is no such folder. Any other name is passed over.
pub fn kept(dir: &Path) -> io::Result<Vec<[u8; 16]>> {
    let files = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        files => files?,
    };
    let mut ids = Vec::new();
    for file in files {
        let name = file?.file_name();
        let name = name.to_string_lossy();
        let name = name.strip_suffix(".previous").unwrap_or(&name);
        ids.extend(name.strip_suffix(".set").and_then(read_hex));
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

/// What the file of a set gave.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)] // Made once a file, and taken apart at once.
pub enum Loaded {
    Set(SetEntry),
    /// The file is missing or damaged (why): this is the one before it.
    Previous(SetEntry, String),
    /// A later program's, or it could not be read from the disk now: left alone, and not written.
    LeftAlone(String),
    /// Damaged, and no previous one reads.
    Damaged(String),
    Absent,
}

/// Reads one set. Nothing is written or renamed: [`set_aside`] does that with a damaged file.
pub fn load(dir: &Path, id: &[u8; 16]) -> Loaded {
    let file = path(dir, id);
    let why = match read(&file, id) {
        Read::Set(set) => return Loaded::Set(set),
        Read::LeftAlone(why) => return Loaded::LeftAlone(why),
        Read::Absent => None,
        Read::Damaged(why) => Some(why),
    };
    match (read(&with_suffix(&file, ".previous"), id), why) {
        (Read::Set(set), why) => Loaded::Previous(
            set,
            why.unwrap_or_else(|| format!("{} is missing", file.display())),
        ),
        (Read::LeftAlone(why), _) => Loaded::LeftAlone(why),
        (_, Some(why)) | (Read::Damaged(why), None) => Loaded::Damaged(why),
        (Read::Absent, None) => Loaded::Absent,
    }
}

enum Read {
    Set(SetEntry),
    Absent,
    LeftAlone(String),
    Damaged(String),
}

fn read(file: &Path, id: &[u8; 16]) -> Read {
    let at = file.display();
    let bytes = match read_most(file, SET_BYTES + CRC) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Read::Absent,
        Err(e) => return Read::LeftAlone(format!("cannot read {at}: {e}")),
    };
    match from_file(&bytes) {
        Ok(set) if set.id == *id => Read::Set(set),
        Ok(_) => Read::Damaged(format!("{at} holds another set than its name says")),
        Err(SetError::Newer(f)) => Read::LeftAlone(format!(
            "{at} is of format {f}, newer than this program understands"
        )),
        Err(SetError::Damaged(why)) => Read::Damaged(format!("{at}: {why}")),
    }
}

/// At most one byte more than `most`, however large the file is.
pub(crate) fn read_most(file: &Path, most: usize) -> io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let file = std::fs::File::open(file)?;
    file.take(most as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Writes a set whole; the file there before becomes the previous one, if it reads (a damaged one
/// never takes the place of a good one). A file of a later program is not written over.
pub fn save(dir: &Path, set: &SetEntry) -> io::Result<()> {
    let bytes =
        to_file(set).map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why.to_string()))?;
    let file = path(dir, &set.id);
    std::fs::create_dir_all(dir)?;
    match read(&file, &set.id) {
        Read::LeftAlone(why) => return Err(io::Error::new(io::ErrorKind::PermissionDenied, why)),
        Read::Set(_) => {
            let previous = with_suffix(&file, ".previous");
            let tmp = with_suffix(&previous, ".tmp");
            second_name(&file, &tmp)?;
            std::fs::rename(&tmp, &previous)?;
        }
        Read::Absent | Read::Damaged(_) => {}
    }
    write_whole(&file, &bytes)?;
    sync_folder(&file);
    Ok(())
}

/// Renames the damaged file of a set to `<set ID>.set.damaged` (and on to `.damaged.8`), so that the
/// next save does not write over it.
pub fn set_aside(dir: &Path, id: &[u8; 16]) -> io::Result<Option<PathBuf>> {
    aside(&path(dir, id))
}

/// The most marks of deleted sets that are kept, beside the sets.
pub const MARKS: usize = limits::SETS;

/// Why a set is not kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PutError {
    /// Made from another edit than the one here: changed on another screen meanwhile.
    Changed,
    /// More sets, or more bytes of all of them, than an engine keeps.
    Full,
    /// Its file is a later program's, or cannot be read now: it is not written over.
    LeftAlone,
    /// The engine's files are fixed (`--pinned`).
    Pinned,
    /// It could not be written.
    NotSaved(String),
}

/// The sets an engine keeps, the marks of those deleted among them, in memory and in their folder.
#[derive(Debug, Default)]
pub struct Kept {
    /// None: kept in memory only (`--read-only`, or no folder).
    dir: Option<PathBuf>,
    pinned: bool,
    all: BTreeMap<[u8; 16], (SetEntry, usize)>,
    /// Those whose file is left alone.
    left_alone: BTreeSet<[u8; 16]>,
}

impl Kept {
    /// The sets in `dir`; and for each file that does not read, what is said of it. One damaged with
    /// no previous that reads is set aside; one read from its previous is written again.
    pub fn open(dir: Option<PathBuf>, pinned: bool) -> (Kept, Vec<String>) {
        let mut k = Kept {
            dir,
            pinned,
            ..Kept::default()
        };
        let mut said = Vec::new();
        let Some(dir) = k.dir.clone() else {
            return (k, said);
        };
        let ids = match kept(&dir) {
            Ok(ids) => ids,
            Err(e) => {
                said.push(format!("the sets in {} cannot be read: {e}", dir.display()));
                return (k, said);
            }
        };
        for id in ids {
            match load(&dir, &id) {
                Loaded::Set(set) => k.hold(set),
                Loaded::Previous(set, why) => {
                    said.push(format!("{why}; the set is read from the copy before it"));
                    if !pinned {
                        let _ = set_aside(&dir, &id);
                        let _ = save(&dir, &set);
                    }
                    k.hold(set);
                }
                Loaded::LeftAlone(why) => {
                    said.push(why);
                    k.left_alone.insert(id);
                }
                Loaded::Damaged(why) => {
                    let aside = (!pinned).then(|| set_aside(&dir, &id).ok().flatten());
                    match aside.flatten() {
                        Some(to) => said.push(format!("{why}; it is kept as {}", to.display())),
                        None => said.push(why),
                    }
                }
                Loaded::Absent => {}
            }
        }
        (k, said)
    }

    /// Read already: from now on nothing is written.
    pub fn in_memory(&mut self) {
        self.dir = None;
    }

    fn hold(&mut self, set: SetEntry) {
        let bytes = to_bytes(&set).map_or(SET_BYTES, |b| b.len());
        self.all.insert(set.id, (set, bytes));
    }

    pub fn get(&self, id: &[u8; 16]) -> Option<&SetEntry> {
        self.all.get(id).map(|(s, _)| s)
    }

    /// Every set and mark, by ID.
    pub fn all(&self) -> impl Iterator<Item = &SetEntry> {
        self.all.values().map(|(s, _)| s)
    }

    /// Keeps `set` in the place of the one of its ID. The same edit again does nothing; one made
    /// from another edit than the one held is refused; a mark past [`MARKS`] lets the oldest go.
    pub fn put(&mut self, set: SetEntry) -> Result<bool, PutError> {
        let held = self.get(&set.id);
        if held.is_some_and(|h| h.edit == set.edit) {
            return Ok(false);
        }
        if held.is_some_and(|h| !set.earlier.contains(&h.edit)) {
            return Err(PutError::Changed);
        }
        if self.left_alone.contains(&set.id) {
            return Err(PutError::LeftAlone);
        }
        if self.pinned {
            return Err(PutError::Pinned);
        }
        let deleted = |s: &SetEntry| s.flags & set_flags::DELETED != 0;
        let bytes = to_bytes(&set).map_err(|_| PutError::Full)?.len();
        let others = || self.all.values().filter(|(s, _)| s.id != set.id);
        let sets = others().filter(|(s, _)| !deleted(s)).count();
        let total: usize = others().map(|(_, b)| b).sum();
        if !deleted(&set) && (sets >= limits::SETS || total + bytes > limits::SETS_BYTES) {
            return Err(PutError::Full);
        }
        // The oldest marks go, by when they were saved, past the most kept.
        let mut marks: Vec<(u64, [u8; 16])> = others()
            .filter(|(s, _)| deleted(s))
            .map(|(s, _)| (s.saved_at.seconds, s.id))
            .collect();
        marks.sort_unstable();
        let over = (marks.len() + usize::from(deleted(&set))).saturating_sub(MARKS);
        if let Some(dir) = &self.dir {
            save(dir, &set).map_err(|e| PutError::NotSaved(e.to_string()))?;
            for (_, id) in &marks[..over] {
                let file = path(dir, id);
                let _ = std::fs::remove_file(with_suffix(&file, ".previous"));
                let _ = std::fs::remove_file(&file);
            }
            if over > 0 {
                sync_folder(&path(dir, &set.id));
            }
        }
        for (_, id) in &marks[..over] {
            self.all.remove(id);
        }
        self.all.insert(set.id, (set, bytes));
        Ok(true)
    }
}

#[cfg(test)]
pub(crate) mod tests;
