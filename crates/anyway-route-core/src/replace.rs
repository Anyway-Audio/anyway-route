// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Replace a broken computer (docs/design/replace-computer.md): the files of it.
//!
//! - The places kept: what an engine read last of each other one, in the folder `places`, one file
//!   a computer, `<device ID>.anyway`, a [`System`] of one device and the Dante output blocks.
//! - The whole system as this engine has it ([`own`], [`join`]), for the page to save.
//! - The place taken, `place-taken`: everything the new computer takes, in one file written whole.
//!   The next start carries it out ([`carry_out`]) and deletes it last, so that a power cut leaves
//!   the computer as it was or as it is to be.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use anyway_control_face::numbers::{caps, limits::PLACE_BYTES};
use serde::{Deserialize, Serialize};

use crate::core::Core;
use crate::entry;
use crate::ident::{hex, read_hex, DEVICE_ID_FILE};
use crate::labels::{self, Labels};
use crate::line::{self, Line};
use crate::patch::{Patch, ReadError};
use crate::place::{Place, PlaceError};
use crate::sets::read_most;
use crate::store::{check_checksum, checksum_line, sync_folder, text_of, with_suffix, write_whole};
use crate::system::{self, Device, System};

/// The file of a place taken, beside the patch file, until the start that carries it out.
pub const TAKEN_FILE: &str = "place-taken";
/// The folder of the places kept, beside `patch.toml`.
pub const PLACES_DIR: &str = "places";
/// The most computers whose place is kept: past it the one read longest ago goes.
pub const PLACES: usize = 128;
/// The format of `place-taken`. Only the program that wrote it reads it.
const FORMAT: u32 = 1;
/// The patch and the labels, every byte of them escaped, and the keys.
const MAX_TAKEN_BYTES: usize = 6 * PLACE_BYTES + 4096;

/// The folder of the places kept beside a patch file, named as that of the sets is.
pub fn folder(patch: &Path) -> Option<PathBuf> {
    let dir = patch.parent()?;
    Some(match patch.file_stem().and_then(|s| s.to_str()) {
        None | Some("patch") => dir.join(PLACES_DIR),
        Some(name) => dir.join([name, "-", PLACES_DIR].concat()),
    })
}

/// A device of the system file, from what it answered (GetPlace). Its name and location are its
/// patch's. None: its patch does not read here (a newer program's, say).
pub fn device(
    (device_id, number): ([u8; 16], u64),
    version: String,
    patch: String,
    labels: String,
    unix_ms: u64,
) -> Option<Device> {
    let (p, _) = Patch::parse_file(&patch).ok()?;
    Some(Device {
        device_id,
        name: p.name,
        location: p.location,
        version,
        number,
        patch,
        labels,
        read_unix_ms: unix_ms,
    })
}

/// Keeps what was read of a computer, unless it is what is kept already. True: written.
pub fn keep(dir: &Path, device: Device, lines: Option<String>) -> io::Result<bool> {
    let file = dir.join(format!("{}.anyway", hex(&device.device_id)));
    let was = read(&file);
    if let Some(w) = &was {
        let held = w.devices.first().map(|d| Device {
            read_unix_ms: device.read_unix_ms,
            ..d.clone()
        });
        if held.as_ref() == Some(&device) && w.lines == lines {
            return Ok(false);
        }
    }
    let system = System {
        made_unix_ms: device.read_unix_ms,
        devices: vec![device],
        lines,
        ..System::default()
    };
    let text = system.to_text().map_err(io::Error::other)?;
    std::fs::create_dir_all(dir)?;
    write_whole(&file, text.as_bytes())?;
    sync_folder(&file);
    if was.is_none() {
        let mut all: Vec<(u64, PathBuf)> = files(dir)
            .into_iter()
            .map(|f| (read(&f).map_or(0, |s| s.made_unix_ms), f))
            .collect();
        all.sort_unstable();
        for (_, old) in &all[..all.len().saturating_sub(PLACES)] {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(true)
}

/// The places kept in `dir`; a file that does not read is passed over (it is read from its computer again).
pub fn kept(dir: &Path) -> Vec<System> {
    files(dir).iter().filter_map(|f| read(f)).collect()
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    all.map(|f| f.path())
        .filter(|f| f.extension().is_some_and(|e| e == "anyway"))
        .collect()
}

fn read(file: &Path) -> Option<System> {
    let text = String::from_utf8(read_most(file, system::MAX_FILE_BYTES).ok()?).ok()?;
    System::parse(&text).ok().filter(|s| s.devices.len() == 1)
}

/// The system as the engine itself has it: its own place (none while it is silent), the blocks, the
/// sets. And the other engines it finds now, by ID and name.
pub fn own(core: &Core, unix_ms: u64) -> (System, BTreeMap<[u8; 16], String>) {
    let devices = core.own_place().into_iter().filter_map(|p| {
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap_or_default();
        let (patch, labels) = (text(p.patch.0), text(p.labels.0));
        device((p.device_id, p.number), p.version, patch, labels, unix_ms)
    });
    let document = core.lines().and_then(|l| l.document);
    let system = System {
        made_unix_ms: unix_ms,
        by: core.patch().name.clone(),
        devices: devices.collect(),
        lines: document.and_then(|d| d.to_shared_text().ok()),
        sets: core.kept_sets(),
        missing: Vec::new(),
    };
    let found = core.engines().iter();
    let found = found.filter(|e| e.caps & (1 << caps::ENGINE_FACTS) != 0 && e.aid != [0; 16]);
    (system, found.map(|e| (e.aid, e.name.clone())).collect())
}

/// The whole system: [`own`], with the places kept. Of an engine that is found and not kept, the
/// name alone.
pub fn join(
    (mut system, found): (System, BTreeMap<[u8; 16], String>),
    mut kept: Vec<System>,
) -> System {
    kept.sort_by_key(|k| std::cmp::Reverse(k.made_unix_ms));
    let mut ids: BTreeSet<[u8; 16]> = system.devices.iter().map(|d| d.device_id).collect();
    for k in kept {
        if system.lines.is_none() {
            system.lines = k.lines;
        }
        let new = k.devices.into_iter().filter(|d| ids.insert(d.device_id));
        system.devices.extend(new);
    }
    let missing = found.into_iter().filter(|(id, _)| !ids.contains(id));
    system.missing = missing.map(|(_, name)| name).collect();
    system
}

/// The patch a computer plays by in another's place: that one's, with the sound device and card
/// of this one (`here`). A channel keeps the other's name; one it did not have, this one's. A route
/// to an output that is not here stays in the patch, missing.
pub fn in_its_place(patch: &str, here: &Patch) -> Result<Patch, ReadError> {
    let (mut p, _) = Patch::parse_file(patch)?;
    let names = |theirs: &mut Vec<String>, ours: &[String]| {
        theirs.extend(ours.iter().skip(theirs.len()).cloned());
    };
    names(&mut p.outputs, &here.outputs);
    names(&mut p.inputs, &here.inputs);
    p.device = here.device.clone();
    p.input_device = here.input_device.clone();
    p.card = here.card;
    p.profile = here.profile;
    p.version = p.file_version();
    p.validate().map_err(ReadError::Contradicts)?;
    Ok(p)
}

/// A place taken, not carried out yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub place: Place,
    /// The patch file's text; empty: a new computer, with no patch.
    pub patch: String,
    pub labels: String,
}

#[derive(Serialize, Deserialize)]
struct Text {
    format: u32,
    device_id: String,
    number: u64,
    patch: String,
    labels: String,
}

impl Taken {
    /// Of what a person's controller gave, the patch already joined with this computer's own.
    pub fn new(place: Place, patch: Option<&Patch>, labels: &str) -> Result<Taken, String> {
        let labels = Labels::parse(labels)?;
        Ok(Taken {
            place,
            patch: patch
                .map(text_of)
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or_default(),
            labels: labels.to_text(),
        })
    }

    /// Writes it whole into the folder of the patch file.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        let text = Text {
            format: FORMAT,
            device_id: hex(&self.place.device_id),
            number: self.place.number,
            patch: self.patch.clone(),
            labels: self.labels.clone(),
        };
        let mut text = toml::to_string(&text).map_err(io::Error::other)?;
        text.push_str(&checksum_line(&text));
        if Taken::parse(&text).as_ref() != Ok(self) {
            return Err(io::Error::other("it would not be read again"));
        }
        let file = dir.join(TAKEN_FILE);
        write_whole(&file, text.as_bytes())?;
        sync_folder(&file);
        Ok(())
    }

    fn parse(text: &str) -> Result<Taken, String> {
        check_checksum(text)?;
        let t: Text = toml::from_str(text).map_err(|e| e.message().to_string())?;
        let id = read_hex(&t.device_id).filter(|_| t.format == FORMAT);
        if !t.patch.is_empty() {
            Patch::parse_file(&t.patch).map_err(|e| format!("its patch does not read: {e:?}"))?;
        }
        Ok(Taken {
            place: Place {
                device_id: id.ok_or("it is of another format")?,
                number: t.number,
                ..Place::default()
            },
            patch: t.patch,
            labels: t.labels,
        })
    }
}

/// Carries a place taken out, before anything else of the store is read: the patch, its copy, the
/// labels, the device ID and the place, then `place-taken` is deleted. What was there is kept as
/// `<file>.before-place`. None: there is none. Err: what could not be done; nothing of it is lost, and
/// the next start tries again.
pub fn carry_out(patch: &Path) -> Result<Option<Line>, Line> {
    let dir = patch.parent().unwrap_or(Path::new("."));
    let file = dir.join(TAKEN_FILE);
    let bytes = match read_most(&file, MAX_TAKEN_BYTES) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(&file, &e.to_string())),
    };
    let text = String::from_utf8(bytes).map_err(|e| failed(&file, &e.to_string()))?;
    let taken = Taken::parse(&text).map_err(|why| failed(&file, &why))?;
    // In force already: only the deletion was missing. Carried out again it would bring old routes
    // back.
    let in_force = Place::load(dir).is_ok_and(|p| {
        p.is_some_and(|p| (p.device_id, p.number) == (taken.place.device_id, taken.place.number))
    });
    if !in_force {
        write(patch, dir, &taken).map_err(|e| failed(&file, &e.to_string()))?;
    }
    std::fs::remove_file(&file).map_err(|e| failed(&file, &e.to_string()))?;
    sync_folder(&file);
    let id = line::id(hex(&taken.place.device_id));
    Ok((!in_force).then(|| match taken.patch.is_empty() {
        true => entry!(
            Info,
            File,
            "this computer has a new identity, device ID {}; what it had is kept as *.before-place",
            id
        ),
        false => entry!(
            Info,
            File,
            "this computer has taken the place of device {}; what it had is kept as *.before-place",
            id
        ),
    }))
}

fn failed(file: &Path, why: &str) -> Line {
    entry!(
        Error,
        File,
        "the place taken in {} could not be carried out ({}); the next start tries again",
        line::path(file),
        line::other(why)
    )
}

fn write(patch: &Path, dir: &Path, taken: &Taken) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let id = format!("{}\n", hex(&taken.place.device_id));
    let previous = with_suffix(patch, ".previous");
    let all = [
        (patch.to_path_buf(), taken.patch.as_str()),
        // The copy before it too: the old one is this computer's own, with other routes.
        (previous, &taken.patch),
        (labels::path_beside(patch), &taken.labels),
        (dir.join(DEVICE_ID_FILE), &id),
    ];
    for (file, text) in &all {
        put(file, text.as_bytes())?;
    }
    taken.place.save(dir)
}

/// Writes one file, or removes it where there is to be none; what was there is kept.
fn put(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let was = match std::fs::read(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        was => Some(was?),
    };
    if was.as_deref().unwrap_or_default() == bytes {
        return Ok(());
    }
    if was.is_some() {
        let names = (0..9).map(|n| match n {
            0 => with_suffix(file, ".before-place"),
            n => with_suffix(file, &format!(".before-place.{n}")),
        });
        let free = names.into_iter().find(|f| f.symlink_metadata().is_err());
        // With nine kept, the oldest stay: they are the computer's own.
        if let Some(free) = free {
            write_whole(&free, was.as_deref().unwrap_or_default())?;
        }
    }
    match bytes.is_empty() {
        true => std::fs::remove_file(file)?,
        false => write_whole(file, bytes)?,
    }
    sync_folder(file);
    Ok(())
}

/// The place this computer has: the file's, with the device ID it runs with. A file that does not
/// read is said, and its number is 0.
pub fn place_of(dir: &Path, device_id: [u8; 16]) -> (Place, Option<Line>) {
    let none = Place {
        device_id,
        ..Place::default()
    };
    let why = match Place::load(dir) {
        // Another ID: the folder's `device-id` was deleted or changed, so the place is not its own.
        Ok(p) => return (p.filter(|p| p.device_id == device_id).unwrap_or(none), None),
        Err(PlaceError::Newer(f)) => {
            format!("it is of format {f}, written by a newer Anyway Route")
        }
        Err(PlaceError::Damaged(why) | PlaceError::Unread(why)) => why,
    };
    let said = entry!(
        Error,
        File,
        "the file of this computer's place, {}, does not read ({}): whether its place was taken is not known from it",
        line::path(&dir.join(crate::place::PLACE_FILE)),
        line::other(why)
    );
    (none, Some(said))
}

#[cfg(test)]
mod tests;
