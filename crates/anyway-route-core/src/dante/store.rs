// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Where the Dante lines are kept: `dante.toml`, beside the patch file (docs/dante-lines-file.md).
//! Written as the patch file is: whole or not at all, with the copy before it as
//! `dante.toml.previous` and a checksum line at its end. Unlike the patch file it is no file to
//! edit by hand: one that does not match its checksum line counts as damaged, since a changed
//! digit could be another group or another channel. There is none until the first line is made.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::document::{Document, Id, ReadError};
use crate::store::{
    aside, check_checksum, checksum_line, second_name, sync_folder, with_suffix, Mode,
};

/// The file beside the patch file.
pub const DANTE_FILE: &str = "dante.toml";

/// The most bytes of it that are read: far past what its limits come to.
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

const HEAD: &str = "# Anyway Route's Dante lines. Written by the program, not to be edited: docs/dante-lines-file.md.\n";

pub struct DanteStore {
    path: PathBuf,
    mode: Mode,
    /// Not this program's to write: a newer one's, or one that could not be read.
    left_alone: bool,
}

/// What reading the file gave.
#[derive(Debug, PartialEq)]
pub enum Loaded {
    /// There are no lines.
    Absent,
    Document(Box<Document>),
    /// The file was missing or damaged (why): this is the copy before it.
    Recovered(Box<Document>, String),
    /// The file and its copy are damaged, and were set aside: the lines are lost.
    Lost(String),
    /// A newer program's, or it cannot be read now: left alone. No line is sent, and none changed.
    NotRead(String),
}

enum Read {
    Document(Box<Document>),
    Absent,
    Damaged(String),
    LeftAlone(String),
}

fn read(path: &Path) -> Read {
    let at = path.display();
    let len = std::fs::metadata(path).map(|m| m.len());
    if len.is_ok_and(|n| n > MAX_FILE_BYTES) {
        return Read::Damaged(format!("{at} is larger than {MAX_FILE_BYTES} bytes"));
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Read::Absent,
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            return Read::Damaged(format!("{at}: {e}"))
        }
        // Says nothing of the bytes.
        Err(e) => return Read::LeftAlone(format!("{at} cannot be read: {e}")),
    };
    if let Err(why) = check_checksum(&text) {
        return Read::Damaged(format!("{at} {why}"));
    }
    match Document::parse(&text) {
        Ok(d) => Read::Document(Box::new(d)),
        Err(ReadError::Newer(v)) => Read::LeftAlone(format!(
            "{at} is version {v}, written by a newer Anyway Route"
        )),
        Err(ReadError::Syntax(why) | ReadError::Contradicts(why)) => {
            Read::Damaged(format!("{at}: {why}"))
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
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&mut self) -> Loaded {
        self.left_alone = false;
        let previous = with_suffix(&self.path, ".previous");
        let (why, damaged) = match read(&self.path) {
            Read::Document(d) => return Loaded::Document(d),
            Read::LeftAlone(why) => return self.leave_alone(why),
            Read::Absent => (format!("{} is missing", self.path.display()), false),
            Read::Damaged(why) => (why, true),
        };
        match read(&previous) {
            Read::Document(d) => {
                // The damaged file must not become the copy at the next save.
                if damaged && !self.set_aside(&self.path) {
                    return self.leave_alone(why);
                }
                Loaded::Recovered(d, why)
            }
            Read::Absent if !damaged => Loaded::Absent,
            Read::LeftAlone(also) => self.leave_alone(format!("{why}; {also}")),
            Read::Absent => self.lost(why, &[&self.path.clone()]),
            Read::Damaged(also) => {
                let both = [self.path.clone(), previous];
                self.lost(format!("{why}; {also}"), &[&both[0], &both[1]])
            }
        }
    }

    fn leave_alone(&mut self, why: String) -> Loaded {
        self.left_alone = true;
        Loaded::NotRead(why)
    }

    fn lost(&mut self, why: String, files: &[&Path]) -> Loaded {
        if files.iter().all(|f| self.set_aside(f)) {
            Loaded::Lost(why)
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
                "the file of the Dante lines could not be read, so it is left alone",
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
