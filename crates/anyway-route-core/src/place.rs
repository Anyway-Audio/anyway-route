// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The place of this computer, in a file of its own beside the patch file: `place`. A place is a
//! device ID with a number that goes up each time a computer takes it. It is not in the patch file,
//! where a previous copy would bring another place back with it, and not in `device-id`, which an
//! older Anyway Route would replace if it held more than the ID. This is the file; who takes a place,
//! and when, is `core::place` and [`crate::replace`].
//!
//! No file: the place was never taken, its number is 0 and its ID is the one in `device-id`.

use std::io;
use std::path::Path;

use anyway_control_face::numbers::limits::PLACE_NUMBER;
use serde::{Deserialize, Serialize};

use crate::ident::{hex, read_hex};
use crate::sets::read_most;
use crate::store::{check_checksum, checksum_line, sync_folder, write_whole};

/// The file beside the patch file.
pub const PLACE_FILE: &str = "place";
/// The format this program writes, and the newest it reads.
pub const FORMAT: u32 = 1;
const MAX_FILE_BYTES: usize = 16 * 1024;

/// What a computer keeps of its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub device_id: [u8; 16],
    /// How often the place was taken: a plain counter, at most `limits::PLACE_NUMBER`.
    pub number: u64,
    /// The highest number another computer was seen with in this place; 0: none was seen.
    pub seen: u64,
    /// It plays and sends nothing, at later starts too, until a person says otherwise.
    pub silent: bool,
}

#[derive(Serialize, Deserialize)]
struct Text {
    format: u32,
    device_id: String,
    number: u64,
    #[serde(default, skip_serializing_if = "is_0")]
    seen: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    silent: bool,
}

fn is_0(n: &u64) -> bool {
    *n == 0
}

/// Why the file is no place to this program. Neither is "no file": a computer that cannot tell
/// whether its place was taken must say so, and not take itself for the one that has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaceError {
    /// A later program's: left alone.
    Newer(u32),
    Damaged(String),
    /// It could not be read from the disk now.
    Unread(String),
}

impl Place {
    /// The file's text.
    pub fn to_text(&self) -> String {
        let text = Text {
            format: FORMAT,
            device_id: hex(&self.device_id),
            number: self.number,
            seen: self.seen,
            silent: self.silent,
        };
        let mut text = toml::to_string(&text).unwrap_or_default();
        text.push_str(&checksum_line(&text));
        text
    }

    /// Reads the file's text. The checksum line must be there and match: a number changed by a
    /// damaged disk would decide who plays. (One who edits it by hand makes no line that matches.)
    pub fn parse(text: &str) -> Result<Place, PlaceError> {
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let damaged = |why: &str| PlaceError::Damaged(why.to_string());
        if text.len() > MAX_FILE_BYTES {
            return Err(damaged("it is larger than it can be"));
        }
        if !text
            .lines()
            .last()
            .is_some_and(|l| l.starts_with("# crc32 "))
        {
            return Err(damaged("it is cut short: its last line is no checksum"));
        }
        check_checksum(text).map_err(PlaceError::Damaged)?;
        let e = |e: toml::de::Error| PlaceError::Damaged(e.message().to_string());
        let Format { format } = toml::from_str(text).map_err(e)?;
        if format > FORMAT {
            return Err(PlaceError::Newer(format));
        }
        let t: Text = toml::from_str(text).map_err(e)?;
        let id = read_hex(&t.device_id).filter(|id| *id != [0; 16]);
        let device_id = id.ok_or_else(|| damaged("device_id is no device ID"))?;
        if format == 0 || t.number.max(t.seen) > PLACE_NUMBER {
            return Err(damaged("a number is out of range"));
        }
        Ok(Place {
            device_id,
            number: t.number,
            seen: t.seen,
            silent: t.silent,
        })
    }

    /// The place kept in `dir`, beside the patch file; None: no file.
    pub fn load(dir: &Path) -> Result<Option<Place>, PlaceError> {
        let bytes = match read_most(&dir.join(PLACE_FILE), MAX_FILE_BYTES) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(PlaceError::Unread(e.to_string())),
        };
        let text = String::from_utf8(bytes)
            .map_err(|_| PlaceError::Damaged("it is not UTF-8".to_string()))?;
        Place::parse(&text).map(Some)
    }

    /// Writes it whole, ID and number together. No previous copy: an older number is a wrong one.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        let text = self.to_text();
        if Place::parse(&text).as_ref() != Ok(self) {
            let why = "it would not be read again";
            return Err(io::Error::new(io::ErrorKind::InvalidData, why));
        }
        let file = dir.join(PLACE_FILE);
        write_whole(&file, text.as_bytes())?;
        sync_folder(&file);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
