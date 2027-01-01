// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The system file, `<name>.anyway`: every device's patch, labels and place, the Dante lines and the
//! sets in one JSON file. An engine makes it from its own state and the places it keeps
//! ([`crate::replace`]); the page and the apps save it and read it back. This is its type.
//!
//! It holds names and addresses, never sound, keys or passwords. Another person may have made it: a
//! reader takes nothing from it that does not pass here first, and each patch still goes through
//! [`Patch::parse_file`](crate::patch::Patch::parse_file) where it is used.

use anyway_control_face::numbers::limits::{PLACE_BYTES, PLACE_NUMBER, SETS, SETS_BYTES};
use anyway_control_face::wire::SetEntry;
use serde::{Deserialize, Serialize};

use crate::ident::{hex, read_hex};
use crate::sets;

/// The format this program writes, and the newest it reads.
pub const FORMAT: u32 = 1;
/// The most bytes of a file that is read.
pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
/// The most devices in one, those that are missing with them.
pub const MAX_DEVICES: usize = 1_024;
const MAX_NAME: usize = 1_024;

/// A whole system.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct System {
    /// When it was made (UTC, milliseconds since 1970), and on which screen.
    pub made_unix_ms: u64,
    pub by: String,
    pub devices: Vec<Device>,
    /// The Dante lines' document (GetDanteDocument), once for all.
    pub lines: Option<String>,
    pub sets: Vec<SetEntry>,
    /// The names of the devices known that could not be reached when it was made.
    pub missing: Vec<String>,
}

/// One device in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub device_id: [u8; 16],
    pub name: String,
    pub location: String,
    /// Its program's version, as text.
    pub version: String,
    /// The number of its place.
    pub number: u64,
    /// Its patch file and its labels file, as text.
    pub patch: String,
    pub labels: String,
    /// When an engine first read it so (UTC, milliseconds since 1970); 0: not said.
    pub read_unix_ms: u64,
}

/// Why a file is no system to this program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SystemError {
    /// A later program's.
    Newer(u32),
    Damaged(String),
}

#[derive(Serialize, Deserialize)]
struct Json {
    format: u32,
    made: u64,
    by: String,
    devices: Vec<JsonDevice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lines: Option<String>,
    /// Each set's file ([`sets::to_file`]) in base64.
    #[serde(default)]
    sets: Vec<String>,
    #[serde(default)]
    missing: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct JsonDevice {
    id: String,
    name: String,
    #[serde(default)]
    location: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    number: u64,
    patch: String,
    #[serde(default)]
    labels: String,
    #[serde(default, skip_serializing_if = "is_0")]
    read: u64,
}

fn is_0(n: &u64) -> bool {
    *n == 0
}

impl System {
    /// The file's text. Err: what of it cannot be kept.
    pub fn to_text(&self) -> Result<String, String> {
        self.check()?;
        let sets = self.sets.iter().map(sets::to_file);
        let sets = sets.collect::<Result<Vec<_>, _>>()?;
        let json = Json {
            format: FORMAT,
            made: self.made_unix_ms,
            by: self.by.clone(),
            devices: self
                .devices
                .iter()
                .map(|d| JsonDevice {
                    id: hex(&d.device_id),
                    name: d.name.clone(),
                    location: d.location.clone(),
                    version: d.version.clone(),
                    number: d.number,
                    patch: d.patch.clone(),
                    labels: d.labels.clone(),
                    read: d.read_unix_ms,
                })
                .collect(),
            lines: self.lines.clone(),
            sets: sets.iter().map(|s| to_base64(s)).collect(),
            missing: self.missing.clone(),
        };
        let text = serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?;
        match text.len() > MAX_FILE_BYTES {
            true => Err("the system is too large for one file".into()),
            false => Ok(text),
        }
    }

    /// Reads the file's text. A key it does not know is read past. It never panics, and what it takes
    /// is written again the same.
    pub fn parse(text: &str) -> Result<System, SystemError> {
        #[derive(Deserialize)]
        struct Format {
            format: u32,
        }
        let damaged = |why: &str| SystemError::Damaged(why.to_string());
        let json = |e: serde_json::Error| SystemError::Damaged(e.to_string());
        if text.len() > MAX_FILE_BYTES {
            return Err(damaged("it is larger than a system file can be"));
        }
        let Format { format } = serde_json::from_str(text).map_err(json)?;
        if format > FORMAT {
            return Err(SystemError::Newer(format));
        }
        if format == 0 {
            return Err(damaged("it has no format"));
        }
        let j: Json = serde_json::from_str(text).map_err(json)?;
        let device = |d: JsonDevice| {
            Some(Device {
                device_id: read_hex(&d.id)?,
                name: d.name,
                location: d.location,
                version: d.version,
                number: d.number,
                patch: d.patch,
                labels: d.labels,
                read_unix_ms: d.read,
            })
        };
        let devices: Option<Vec<Device>> = j.devices.into_iter().map(device).collect();
        let mut read = Vec::new();
        for set in &j.sets {
            let bytes = from_base64(set).ok_or_else(|| damaged("a set is not base64"))?;
            read.push(sets::from_file(&bytes).map_err(|e| match e {
                sets::SetError::Newer(f) => SystemError::Newer(f.into()),
                sets::SetError::Damaged(why) => damaged(&format!("a set: {why}")),
            })?);
        }
        let system = System {
            made_unix_ms: j.made,
            by: j.by,
            devices: devices.ok_or_else(|| damaged("a device has no device ID"))?,
            lines: j.lines,
            sets: read,
            missing: j.missing,
        };
        system.check().map_err(SystemError::Damaged)?;
        Ok(system)
    }

    fn check(&self) -> Result<(), String> {
        let all = self.devices.len() + self.missing.len();
        if all > MAX_DEVICES {
            return Err(format!("{all} devices, at most {MAX_DEVICES} are kept"));
        }
        let texts = self
            .devices
            .iter()
            .flat_map(|d| [&d.name, &d.location, &d.version]);
        let mut texts = texts.chain(&self.missing).chain([&self.by]);
        if texts.any(|t| t.len() > MAX_NAME || t.chars().any(char::is_control)) {
            return Err("a name is too long or holds a control character".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for d in &self.devices {
            if d.device_id == [0; 16] || !ids.insert(d.device_id) {
                return Err("a device ID is empty or there twice".into());
            }
            if d.number > PLACE_NUMBER {
                return Err("the number of a place is out of range".into());
            }
            if d.patch.len() + d.labels.len() > PLACE_BYTES {
                return Err("a device's patch is larger than one can be".into());
            }
        }
        let limit = crate::dante::store::MAX_FILE_BYTES;
        if self.lines.as_ref().is_some_and(|l| l.len() as u64 > limit) {
            return Err("the Dante lines are larger than they can be".into());
        }
        // As an engine keeps them: marks of deleted ones beside.
        if self.sets.len() > 2 * SETS {
            return Err("there are more sets than an engine keeps".into());
        }
        let mut sets = std::collections::BTreeSet::new();
        let mut bytes = 0;
        for s in &self.sets {
            bytes += sets::to_file(s)?.len();
            if !sets.insert(s.id) {
                return Err("a set is there twice".into());
            }
        }
        match bytes > SETS_BYTES + 2 * SETS * 4 {
            true => Err("the sets are larger than an engine keeps".into()),
            false => Ok(()),
        }
    }
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 (RFC 4648 section 4), with its padding.
fn to_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = u32::from_be_bytes([
            0,
            c[0],
            c.get(1).copied().unwrap_or(0),
            c.get(2).copied().unwrap_or(0),
        ]);
        for i in 0..4 {
            let digit = DIGITS[(n >> (18 - 6 * i) & 63) as usize];
            out.push(if i <= c.len() { digit.into() } else { '=' });
        }
    }
    out
}

/// Only what [`to_base64`] writes, so that one text stands for one set.
fn from_base64(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let digits = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(digits.len() * 3 / 4);
    let (mut held, mut bits) = (0u32, 0);
    for b in digits.bytes() {
        let digit = DIGITS.iter().position(|d| *d == b)? as u32;
        held = (held << 6 | digit) & 0xfff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    (to_base64(&out) == text).then_some(out)
}

#[cfg(test)]
mod tests;
