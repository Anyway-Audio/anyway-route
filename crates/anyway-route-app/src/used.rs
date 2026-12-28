// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The devices this phone has used: something was planned, changed or listened to there, or the
//! person chose it. A device that is found can be used at once. What is kept here is so that one
//! that was used **stays listed when it is not found**, and by the same key at the next start,
//! which what was planned on it names ([`crate::control`]).
//!
//! A device is told by its ID. One that states none is told by its name at one address, for want
//! of anything better.
//!
//! The file: a line `yes`, the ID (`-` for none) and the name, then a line ` at` for each
//! address it was used at, and a line ` key`. A line that cannot be read is passed over; so is
//! one with `no`: an earlier version asked about a device in the place of another, and kept
//! there who was not to be used. Such a one is a device like any other now.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyway_route_core::view::display_name;

use crate::files::Kept;
use crate::known::{kept_name, Note, Who};

/// The file in the core's state directory.
pub const FILE: &str = "used-devices.txt";

const HEAD: &str = "# the devices this phone has used";

/// The most kept, the ones used last.
const MOST: usize = 512;

/// The most addresses kept of one.
const PLACES: usize = 8;

/// The most of the file read: far more than a full list.
const READ_MOST: u64 = 1024 * 1024;

/// Which device one is, as it says itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Is {
    /// None: it states none.
    pub aid: Option<[u8; 16]>,
    /// "" when it gives none.
    pub name: String,
}

impl Is {
    pub fn new(aid: Option<[u8; 16]>, name: &str) -> Is {
        Is {
            aid,
            name: kept_name(name),
        }
    }

    /// Whether `now` is this device: the same ID; or neither has one, and it answers by the same
    /// name at the same address (`here`). One that gave no name either says its name now.
    pub fn is_now(&self, now: &Is, here: bool) -> bool {
        match (self.aid, now.aid) {
            (Some(a), Some(b)) => a == b,
            (None, None) => {
                let name = display_name(&self.name);
                here && (self.name.is_empty() || name == display_name(&now.name))
            }
            _ => false,
        }
    }
}

struct One {
    is: Is,
    /// Where it was used, the last one last.
    at: Vec<String>,
    /// Its key in the list ([`crate::control`]); "": the last address, as before there was one.
    key: String,
}

/// The list, and where it is kept.
#[derive(Default)]
pub struct Used {
    /// None: kept in memory only.
    file: Option<Arc<Kept>>,
    /// The one used last at the end.
    ones: Vec<One>,
}

impl Used {
    /// The list kept beside the file `path`.
    pub fn beside(path: &Path) -> Used {
        Used::load(path.with_file_name(FILE))
    }

    pub fn load(path: PathBuf) -> Used {
        let mut bytes = Vec::new();
        if let Ok(file) = std::fs::File::open(&path) {
            // What was read before an error is still read.
            let _ = file.take(READ_MOST).read_to_end(&mut bytes);
        }
        let text = String::from_utf8_lossy(&bytes);
        let mut used = Used {
            file: Some(Arc::new(Kept::new(path))),
            ones: Vec::new(),
        };
        // Whether the line before belongs to a device that could be read.
        let mut after_one = false;
        for line in text.lines() {
            if let Some(place) = line.strip_prefix(" at ") {
                if let Some(one) = used.ones.last_mut().filter(|_| after_one) {
                    one.at.push(place.trim().to_string());
                }
                continue;
            }
            if let Some(key) = line.strip_prefix(" key ") {
                if let Some(one) = used.ones.last_mut().filter(|_| after_one) {
                    one.key = key.trim().to_string();
                }
                continue;
            }
            let one = Used::read(line);
            after_one = one.is_some();
            used.ones.extend(one);
        }
        used
    }

    fn read(line: &str) -> Option<One> {
        let rest = line.strip_prefix("yes ")?;
        let (id, name) = rest.split_once(' ').unwrap_or((rest, ""));
        let aid = match id {
            "-" => None,
            hex if hex.len() == 32 => Some(u128::from_str_radix(hex, 16).ok()?.to_be_bytes()),
            _ => return None,
        };
        Some(One {
            is: Is::new(aid, name),
            at: Vec::new(),
            key: String::new(),
        })
    }

    fn note(&self) -> Option<Note> {
        let file = self.file.as_ref()?;
        let mut text = format!("{HEAD}\n");
        for one in &self.ones {
            let id = one.is.aid.map_or_else(|| "-".to_string(), |a| Who::hex(&a));
            text.push_str(&format!("yes {id} {}\n", one.is.name));
            for place in &one.at {
                text.push_str(&format!(" at {place}\n"));
            }
            if !one.key.is_empty() {
                text.push_str(&format!(" key {}\n", one.key));
            }
        }
        Some(Note::of(file, text))
    }

    /// Which of them `is`, at `place`, is.
    fn of(&self, place: &str, is: &Is) -> Option<usize> {
        let at = |o: &One| o.at.iter().any(|p| p == place);
        self.ones.iter().position(|o| o.is.is_now(is, at(o)))
    }

    /// Whether `is` was used: anywhere, or, with no ID, at `place`.
    pub fn has(&self, place: &str, is: &Is) -> bool {
        self.of(place, is).is_some()
    }

    /// Each device used, by its key. One whose address was given to another by an earlier version
    /// has none: it is known again once it is found.
    pub fn list(&self) -> Vec<(String, Is)> {
        let key = |o: &One| match o.key.is_empty() {
            true => o.at.last().cloned(),
            false => Some(o.key.clone()),
        };
        let all = self.ones.iter();
        all.filter_map(|o| Some((key(o)?, o.is.clone()))).collect()
    }

    /// `is`, listed by `key`, is used at `place` from now on. The list to write; None when it says
    /// so already.
    pub fn yes(&mut self, place: &str, key: &str, is: &Is) -> Option<Note> {
        let old = self.of(place, is).map(|i| self.ones.remove(i));
        let last = |o: &One| o.at.last().is_some_and(|p| p == place);
        let news = !old
            .as_ref()
            .is_some_and(|o| o.is == *is && last(o) && o.key == key);
        let mut at = old.map_or_else(Vec::new, |o| o.at);
        at.retain(|p| p != place);
        at.push(place.to_string());
        let over = at.len().saturating_sub(PLACES);
        at.drain(..over);
        self.ones.push(One {
            is: is.clone(),
            at,
            key: key.to_string(),
        });
        let over = self.ones.len().saturating_sub(MOST);
        self.ones.drain(..over);
        news.then(|| self.note()).flatten()
    }

    /// `is`, at `place`, is forgotten. The list to write.
    pub fn forget(&mut self, place: &str, is: &Is) -> Option<Note> {
        let at = self.of(place, is)?;
        self.ones.remove(at);
        self.note()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8, name: &str) -> Is {
        Is::new(Some([n; 16]), name)
    }
    fn bare(name: &str) -> Is {
        Is::new(None, name)
    }
    const NOBODY: fn(&Is) -> bool = |_| false;

    #[test]
    fn a_device_never_used_is_never_asked_about() {
        let mut used = Used::default();
        assert_eq!(used.taken_from("a", &id(1, "Pi"), NOBODY), None);
        used.yes("a", &id(1, "Pi"));
        assert_eq!(used.taken_from("b", &id(2, "Booth"), NOBODY), None);
        assert_eq!(used.taken_from("b", &bare("Booth"), NOBODY), None);
    }

    #[test]
    fn another_at_the_address_or_by_the_name_of_a_used_one_is_asked_about() {
        let mut used = Used::default();
        used.yes("a", &id(1, "Stage left"));
        let was = Some("Stage left".to_string());
        // At its address, by any name; and by its name, at any address.
        assert_eq!(used.taken_from("a", &id(2, "FOH"), NOBODY), was);
        assert_eq!(used.taken_from("a", &id(2, "Stage left"), NOBODY), was);
        assert_eq!(used.taken_from("b", &id(2, "Stage left"), NOBODY), was);
        // A used one that states an ID is not told by its name alone.
        assert_eq!(used.taken_from("a", &bare("Stage left"), NOBODY), was);
        // Itself: renamed, moved.
        assert_eq!(used.taken_from("a", &id(1, "Stage right"), NOBODY), None);
        assert_eq!(used.taken_from("b", &id(1, "Stage left"), NOBODY), None);
        // While the used one is there itself, a second of its name is no replacement of it.
        let there = |is: &Is| is.same(&id(1, ""));
        assert_eq!(used.taken_from("b", &id(2, "Stage left"), there), None);
    }

    #[test]
    fn one_with_no_id_is_told_by_its_name() {
        let mut used = Used::default();
        used.yes("a", &bare("Amp"));
        assert_eq!(used.taken_from("a", &bare("Amp"), NOBODY), None);
        assert_eq!(
            used.taken_from("a", &bare("Booth"), NOBODY),
            Some("Amp".into())
        );
        assert_eq!(
            used.taken_from("a", &id(1, "Amp"), NOBODY),
            Some("Amp".into())
        );
        // One that gave no name either: nothing tells it from another such.
        used.yes("b", &bare(""));
        assert_eq!(used.taken_from("b", &bare("Desk"), NOBODY), None);
        assert_eq!(
            used.taken_from("b", &id(1, "Desk"), NOBODY),
            Some(String::new())
        );
    }

    #[test]
    fn an_answer_stays_over_a_restart_until_the_id_changes() {
        let dir = std::env::temp_dir().join(format!("anyway-used-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(FILE);
        let _ = std::fs::remove_file(&path);
        let mut used = Used::load(path.clone());
        used.yes("a", &id(1, "Stage left")).unwrap().write();
        assert!(used.yes("a", &id(1, "Stage left")).is_none(), "no news");
        used.no(&id(2, "FOH")).unwrap().write();
        let mut used = Used::load(path.clone());
        assert!(used.refused(&id(2, "FOH")) && !used.refused(&id(1, "")));
        assert!(used.taken_from("a", &id(2, "FOH"), NOBODY).is_some());
        // Said yes after all: both are known from now on, whichever of them answers there.
        used.yes("a", &id(2, "FOH")).unwrap().write();
        let used = Used::load(path);
        for n in [1, 2] {
            assert_eq!(used.taken_from("a", &id(n, "FOH"), NOBODY), None);
        }
        assert_eq!(
            used.taken_from("a", &id(3, "FOH"), NOBODY),
            Some("FOH".into())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_line_costs_only_itself() {
        let dir = std::env::temp_dir().join(format!("anyway-used-bad-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(FILE);
        let hex = "01".repeat(16);
        std::fs::write(
            &path,
            format!("{HEAD}\nyes zz Bad\n at a\nyes {hex} Pi\n at b\n???\n at c\n"),
        )
        .unwrap();
        let used = Used::load(path);
        assert!(!used.at("a") && used.at("b") && !used.at("c"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
