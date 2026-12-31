// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Where the Dante output blocks are kept: `dante.toml`, beside the patch file
//! (docs/dante-lines-file.md). Written as the patch file is: whole or not at all, with the copy
//! before it as
//! `dante.toml.previous` and a checksum line at its end. Unlike the patch file it is no file to
//! edit by hand: one that has no checksum line (it was cut short) or does not match it counts as
//! damaged, since a changed digit could be another group or another channel. So does one that has
//! another address or session for a line than the copy before it: those never change. There is none
//! until the first line is made.
//!
//! **Version 1**, beta.8's, is read as blocks and written as version 2, which beta.8 does not read.
//! So the first time a version 1 file is loaded it is kept as it is, byte for byte, beside it as
//! `dante-v1.toml`: going back to beta.8 is putting that back as `dante.toml`. Nothing writes it
//! again.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::document::{line_name, Document, Id, ReadError};
use crate::entry;
use crate::line::{self, Line};
use crate::store::{
    aside, check_checksum, checksum_line, second_name, sync_folder, with_suffix, Mode,
    CHECKSUM_PREFIX,
};

/// The file beside the patch file.
pub const DANTE_FILE: &str = "dante.toml";

/// The version 1 file as it was before this program first read it: the way back to beta.8.
pub const V1_FILE: &str = "dante-v1.toml";

/// The most bytes of it that are read: far past what its limits come to.
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

const HEAD: &str = "# Anyway Route's Dante output blocks. Written by the program, not to be edited: docs/dante-lines-file.md.\n";

pub struct DanteStore {
    path: PathBuf,
    mode: Mode,
    /// Not this program's to write: a newer one's, or one that could not be read.
    left_alone: bool,
    /// What the parser said of a damaged file: for the history, not for a person to act on.
    words: Vec<Line>,
}

/// What is said where the lines were lost, at each start until there are lines again.
const LOST: &str = "the lines are lost, and their receivers are to be subscribed to new ones";

/// What reading the file gave.
#[derive(Debug, PartialEq)]
pub enum Loaded {
    /// There are no lines.
    Absent,
    Document(Box<Document>),
    /// The file was missing or damaged (why): this is the copy before it.
    Recovered(Box<Document>, Line),
    /// The file and its copy are damaged, and were set aside (why): the lines are lost.
    Lost(Line),
    /// A newer program's (why), or it cannot be read now: left alone, and no line can be changed. The
    /// copy before one that cannot be read is what can be sent meanwhile.
    NotRead(Line, Option<Box<Document>>),
}

enum Read {
    Document(Box<Document>),
    Absent,
    /// Why; and what the parser says of it, where it does not read.
    Damaged(Line, Option<Line>),
    /// A newer program's.
    LeftAlone(Line),
    /// Nothing is known of its bytes.
    Unreadable(Line),
}

fn read(path: &Path) -> Read {
    let at = line::path(path);
    let len = std::fs::metadata(path).map(|m| m.len());
    if len.is_ok_and(|n| n > MAX_FILE_BYTES) {
        let why = entry!(
            Error,
            File,
            "{} is larger than {} bytes",
            at,
            MAX_FILE_BYTES
        );
        return Read::Damaged(why, None);
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Read::Absent,
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            let why = entry!(Error, File, "{} is damaged", at);
            return Read::Damaged(why, Some(entry!(Info, File, "{}", line::other(e))));
        }
        Err(e) => {
            let e = line::other(e);
            return Read::Unreadable(entry!(Error, File, "{} cannot be read: {}", at, e));
        }
    };
    if let Err(why) = check_checksum(&text) {
        // Words of ours and numbers.
        return Read::Damaged(entry!(Error, File, "{} {}", at, line::Built(why)), None);
    }
    let whole = text
        .lines()
        .last()
        .is_some_and(|l| l.starts_with(CHECKSUM_PREFIX));
    match Document::parse(&text) {
        Ok(_) if !whole => {
            let why = "has no checksum line: it was cut short";
            Read::Damaged(entry!(Error, File, "{} {}", at, why), None)
        }
        Ok(d) => Read::Document(Box::new(d)),
        Err(ReadError::Newer(v)) => Read::LeftAlone(entry!(
            Error,
            File,
            "{} is version {}, written by a newer Anyway Route",
            at,
            v
        )),
        Err(ReadError::Syntax(why) | ReadError::Contradicts(why)) => {
            let why = entry!(Info, File, "{}", line::other(why));
            Read::Damaged(entry!(Error, File, "{} is damaged", at), Some(why))
        }
    }
}

/// The device ID of the computer whose lines are kept in folder `dir`, from the file or the copy
/// before it: for when the file that holds the ID alone is gone or damaged
/// ([`crate::ident::device_id`]).
pub fn kept_id(dir: &Path) -> Option<[u8; 16]> {
    let file = dir.join(DANTE_FILE);
    [with_suffix(&file, ".previous"), file]
        .iter()
        .rev()
        .find_map(|path| match read(path) {
            Read::Document(d) => d.own_id.map(|Id(id)| id),
            _ => None,
        })
}

impl DanteStore {
    /// Beside the patch file `patch`.
    pub fn beside(patch: &Path, mode: Mode) -> DanteStore {
        let dir = patch.parent().unwrap_or_else(|| Path::new("."));
        DanteStore {
            path: dir.join(DANTE_FILE),
            mode,
            left_alone: false,
            words: Vec::new(),
        }
    }

    /// What the parser said of the files the last load found damaged.
    pub fn take_words(&mut self) -> Vec<Line> {
        std::mem::take(&mut self.words)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&mut self) -> Loaded {
        self.left_alone = false;
        let previous = with_suffix(&self.path, ".previous");
        let (copy, file) = (read(&previous), read(&self.path));
        self.words.clear();
        for (path, r) in [(&self.path, &file), (&previous, &copy)] {
            if let Read::Damaged(_, Some(word)) = r {
                let path = line::path(path);
                self.words.push(entry!(Warn, File, "{}: {}", path, word));
            }
        }
        let (why, damaged) = match (file, &copy) {
            (Read::Document(d), Read::Document(before)) => match d.agrees(before) {
                Ok(()) => return self.keeping_v1(&self.path.clone(), Loaded::Document(d)),
                Err(n) => {
                    let why = entry!(
                        Error,
                        File,
                        "{} has another address or session for {}",
                        line::path(&self.path),
                        line::name(line_name(n))
                    );
                    (why, true)
                }
            },
            (Read::Document(d), _) => {
                return self.keeping_v1(&self.path.clone(), Loaded::Document(d))
            }
            (Read::LeftAlone(why), _) => return self.leave_alone(why),
            (Read::Unreadable(why), _) => {
                self.left_alone = true;
                let copy = match copy {
                    Read::Document(d) => Some(d),
                    _ => None,
                };
                return Loaded::NotRead(why, copy);
            }
            (Read::Absent, _) => {
                let path = line::path(&self.path);
                (entry!(Error, File, "{} is missing", path), false)
            }
            (Read::Damaged(why, _), _) => (why, true),
        };
        match copy {
            Read::Document(d) => {
                // The damaged file must not become the copy at the next save.
                if damaged && !self.set_aside(&self.path) {
                    return self.leave_alone(why);
                }
                self.keeping_v1(&previous, Loaded::Recovered(d, why))
            }
            Read::Absent if !damaged => match self.lost_before() {
                Some(why) => Loaded::Lost(entry!(Error, File, "{}: {}", why, LOST)),
                None => Loaded::Absent,
            },
            Read::LeftAlone(also) | Read::Unreadable(also) => {
                self.leave_alone(entry!(Error, File, "{}; {}", why, also))
            }
            Read::Absent => self.lost(why, &[&self.path.clone()]),
            Read::Damaged(also, _) => {
                let both = [self.path.clone(), previous];
                let why = entry!(Error, File, "{}; {}", why, also);
                self.lost(why, &[&both[0], &both[1]])
            }
        }
    }

    /// What was loaded from file `from`, its version 1 text kept first ([`DanteStore::keep_v1`]).
    /// Where that cannot be kept nothing is written, so that no save takes the way back: what was
    /// read is sent, and no line can be changed.
    fn keeping_v1(&mut self, from: &Path, loaded: Loaded) -> Loaded {
        #[derive(serde::Deserialize)]
        struct VersionOnly {
            version: u32,
        }
        let text = std::fs::read_to_string(from).unwrap_or_default();
        let version = toml::from_str::<VersionOnly>(&text).map(|v| v.version);
        if self.mode != Mode::Normal || version != Ok(1) {
            return loaded;
        }
        match self.keep_v1(&text) {
            Ok(()) => loaded,
            Err(e) => {
                self.left_alone = true;
                let doc = match loaded {
                    Loaded::Document(d) | Loaded::Recovered(d, _) => Some(d),
                    _ => None,
                };
                let kept = self.v1_path();
                let at = line::path(&kept);
                let why = entry!(
                    Error,
                    File,
                    "{} could not be written: {}",
                    at,
                    line::other(e)
                );
                Loaded::NotRead(why, doc)
            }
        }
    }

    fn v1_path(&self) -> PathBuf {
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        dir.join(V1_FILE)
    }

    /// Writes `text`, a version 1 file as it was read, beside the file as [`V1_FILE`], whole or not
    /// at all; never where one is there already, and nothing in a mode that writes nothing.
    pub fn keep_v1(&self, text: &str) -> io::Result<()> {
        let kept = self.v1_path();
        if self.mode != Mode::Normal || kept.symlink_metadata().is_ok() {
            return Ok(());
        }
        let tmp = with_suffix(&kept, ".tmp");
        let written = (|| {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, &kept)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        sync_folder(&kept);
        written
    }

    /// A damaged file of an earlier start that nothing has taken the place of since.
    fn lost_before(&self) -> Option<Line> {
        let damaged =
            [&self.path, &with_suffix(&self.path, ".previous")].map(|p| with_suffix(p, ".damaged"));
        let there = damaged.iter().find(|p| p.symlink_metadata().is_ok())?;
        Some(entry!(Error, File, "{} did not read", line::path(there)))
    }

    fn before(&self) -> PathBuf {
        with_suffix(&self.path, ".before")
    }

    /// Keeps the file as it is now beside it (`dante.toml.before`): what another computer's document
    /// takes away can be had back from there. One that is there stays: it is from before the first
    /// document that took something away since a person last looked ([`DanteStore::before_seen`]). True
    /// when it was written now.
    pub fn keep_before(&self) -> io::Result<bool> {
        if self.mode != Mode::Normal || !self.path.exists() || self.before().exists() {
            return Ok(false);
        }
        let tmp = with_suffix(&self.path, ".before.tmp");
        second_name(&self.path, &tmp)?;
        std::fs::rename(&tmp, self.before())?;
        Ok(true)
    }

    /// The document that was taken did not come into force: what was kept for it goes again.
    pub fn drop_before(&self) {
        let _ = std::fs::remove_file(self.before());
    }

    /// The lines as they were, where something was taken away and no person has changed anything
    /// here since.
    pub fn load_before(&self) -> Option<Document> {
        match read(&self.before()) {
            Read::Document(d) => Some(*d),
            _ => None,
        }
    }

    /// A person has the lines before them: the file kept makes place for the next, under another
    /// name (`dante.toml.before.seen`).
    pub fn before_seen(&self) {
        let before = self.before();
        if self.mode == Mode::Normal && before.exists() {
            let _ = std::fs::rename(&before, with_suffix(&before, ".seen"));
        }
    }

    fn leave_alone(&mut self, why: Line) -> Loaded {
        self.left_alone = true;
        Loaded::NotRead(why, None)
    }

    fn lost(&mut self, why: Line, files: &[&Path]) -> Loaded {
        if files.iter().all(|f| self.set_aside(f)) {
            Loaded::Lost(entry!(Error, File, "{}: {}", why, LOST))
        } else {
            self.leave_alone(why)
        }
    }

    /// Renames a damaged file, so that it can be looked at. In a mode that writes nothing it stays,
    /// and nothing is written over it either.
    fn set_aside(&self, file: &Path) -> bool {
        self.mode != Mode::Normal || aside(file).is_ok()
    }

    /// Writes the document, or fails and leaves the file as it was. Writes nothing, and says so
    /// with Ok, in a mode that writes nothing.
    pub fn save(&self, doc: &Document) -> io::Result<()> {
        if self.mode != Mode::Normal {
            return Ok(());
        }
        if self.left_alone {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the file of the Dante output blocks could not be read, so it is left alone",
            ));
        }
        let body = doc.to_text().map_err(io::Error::other)?;
        let mut text = format!("{HEAD}{body}");
        // What was not read back would be found at the next start, too late.
        Document::parse(&text).map_err(|e| io::Error::other(format!("{e:?}")))?;
        text.push_str(&checksum_line(&text));
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = with_suffix(&self.path, ".tmp");
        let previous = with_suffix(&self.path, ".previous");
        let previous_tmp = with_suffix(&previous, ".tmp");
        let rotate = self.path.exists();
        let written = (|| {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            // A second name, not a rename: the file is there at every moment.
            if rotate {
                second_name(&self.path, &previous_tmp)?;
            }
            std::fs::rename(&tmp, &self.path)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::remove_file(&previous_tmp);
            return written;
        }
        // It is saved. If this fails the copy is one save older, and whole.
        if rotate && std::fs::rename(&previous_tmp, &previous).is_err() {
            let _ = std::fs::remove_file(&previous_tmp);
        }
        sync_folder(&self.path);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
