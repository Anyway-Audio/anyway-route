// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The devices the person added or paired with and the phone has reached, kept in its
//! state so that the next start mirrors them again with no address typed: one `address:port`
//! a line (IPv4 only, as the phone connects), the most recently reached last, at most
//! [`MOST`]. A device the phone has only because an engine lists it, Bonjour announced
//! it or a search found it is not kept: it is found again there, and judged again ([`crate::control`]).
//!
//! **Lists saved by an earlier version** kept every device reached and did not say which were
//! only found, or could be wrong about it. They have no [`HEAD`] line. None of theirs is lost:
//! each is kept, marked with a `?`, listed, and connected to only where a found device may be, until the person adds it
//! again. An earlier version reads a list written now as it read its own, without the marked
//! ones.

use std::net::SocketAddrV4;
use std::path::PathBuf;
use std::sync::Arc;

use crate::files::Kept;

/// The file in the core's state directory.
pub const FILE: &str = "known-devices.txt";

/// The first line of a list that says whose each device is. Not the line of the builds before
/// a search and a device let go stopped counting as the person's ("# the person's own; ..."),
/// which could save a stranger as theirs: a list of theirs does not say.
pub const HEAD: &str = "# chosen by the person; a line that begins with ? is not known to be";

/// What a line begins with whose device is not known to be the person's own.
const UNSURE: char = '?';

/// The most kept: past it the oldest is let go, those not known to be the person's first.
pub const MOST: usize = 64;

/// A device kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// `address:port`.
    pub id: String,
    /// The person added it or paired with it; false: from a list that did not say.
    pub own: bool,
}

/// The list, and where it is kept.
pub struct Known {
    file: Arc<Kept>,
    entries: Vec<Entry>,
}

/// The list as it is to be written: by [`Note::write`], after the lock it was made under.
pub struct Note {
    file: Arc<Kept>,
    number: u64,
    text: String,
}

impl Note {
    pub fn write(self) {
        self.file.write(self.number, &self.text);
    }
}

impl Known {
    /// What `path` holds: lines that are not an IPv4 address and port are passed over, and a
    /// repeat is kept once.
    pub fn load(path: PathBuf) -> Known {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let says = text.lines().next().map(str::trim) == Some(HEAD);
        let mut entries: Vec<Entry> = Vec::new();
        for line in text.lines().map(str::trim) {
            let (own, address) = match line.strip_prefix(UNSURE) {
                Some(rest) => (false, rest.trim()),
                None => (says, line),
            };
            if let Ok(a) = address.parse::<SocketAddrV4>() {
                let id = a.to_string();
                entries.retain(|e| e.id != id);
                entries.push(Entry { id, own });
            }
        }
        bound(&mut entries);
        Known {
            file: Arc::new(Kept::new(path)),
            entries,
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Keeps `id` as the person's own, the most recently reached. The list to write is given
    /// back, to be written once the lock `self` is held under is let go. None when `id` is not
    /// an IPv4 address and port (a Dante device's key) or is already the last one.
    pub fn note(&mut self, id: &str) -> Option<Note> {
        let id = id.parse::<SocketAddrV4>().ok()?.to_string();
        let entry = Entry { id, own: true };
        if self.entries.last() == Some(&entry) {
            return None;
        }
        self.entries.retain(|e| e.id != entry.id);
        self.entries.push(entry);
        bound(&mut self.entries);
        let mut text = format!("{HEAD}\n");
        for e in &self.entries {
            if !e.own {
                text.push(UNSURE);
                text.push(' ');
            }
            text.push_str(&e.id);
            text.push('\n');
        }
        Some(Note {
            file: self.file.clone(),
            number: self.file.number(),
            text,
        })
    }
}

/// Lets go of the oldest past [`MOST`], those not known to be the person's first.
fn bound(entries: &mut Vec<Entry>) {
    while entries.len() > MOST {
        let oldest = entries.iter().position(|e| !e.own).unwrap_or(0);
        entries.remove(oldest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("anyway-known-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join(FILE)
    }

    /// Notes `id` and writes the list; whether there was one to write.
    fn note(k: &mut Known, id: &str) -> bool {
        k.note(id).map(Note::write).is_some()
    }

    /// The entries as `address:port`, with a `?` before one not known to be the person's.
    fn shown(k: &Known) -> Vec<String> {
        let mark = |e: &Entry| if e.own { "" } else { "?" };
        let entries = k.entries().iter();
        entries.map(|e| format!("{}{}", mark(e), e.id)).collect()
    }

    #[test]
    fn what_is_noted_is_loaded_again() {
        let path = temp("again");
        let mut k = Known::load(path.clone());
        assert!(k.entries().is_empty());
        assert!(note(&mut k, "192.0.2.10:65000"));
        assert!(note(&mut k, "192.0.2.11:65000"));
        assert!(!note(&mut k, "192.0.2.11:65000"), "already the last");
        assert!(note(&mut k, "192.0.2.10:65000"), "moved to the end");
        let again = Known::load(path);
        assert_eq!(shown(&again), ["192.0.2.11:65000", "192.0.2.10:65000"]);
    }

    #[test]
    fn only_ipv4_addresses_and_ports_are_kept() {
        let path = temp("only");
        let lines =
            "junk\ndante:192.0.2.40\n192.0.2.12:65000\n\n[2001:db8::1]:65000\n192.0.2.12:65000\n";
        std::fs::write(&path, format!("{HEAD}\n{lines}")).unwrap();
        let mut k = Known::load(path);
        assert_eq!(shown(&k), ["192.0.2.12:65000"]);
        assert!(!note(&mut k, "dante:192.0.2.40"));
        assert!(!note(&mut k, "engine.invalid:65000"));
    }

    #[test]
    fn a_list_that_did_not_say_whose_loses_none_and_is_unsure_of_each_until_noted() {
        let path = temp("before");
        std::fs::write(&path, "192.0.2.1:65000\n192.0.2.2:65000\n192.0.2.3:65000\n").unwrap();
        let mut k = Known::load(path.clone());
        let unsure = ["?192.0.2.1:65000", "?192.0.2.2:65000", "?192.0.2.3:65000"];
        assert_eq!(shown(&k), unsure);
        // The last of them noted: it is written, though it was the last already.
        assert!(note(&mut k, "192.0.2.3:65000"));
        assert!(note(&mut k, "192.0.2.1:65000"));
        let want = ["?192.0.2.2:65000", "192.0.2.3:65000", "192.0.2.1:65000"];
        assert_eq!(shown(&k), want);
        assert_eq!(shown(&Known::load(path)), want, "and read back the same");
    }

    #[test]
    fn a_list_of_a_build_that_could_save_a_stranger_as_the_persons_is_unsure() {
        let path = temp("wrong");
        let head = "# the person's own; a line that begins with ? is not known to be";
        assert_ne!(head, HEAD);
        std::fs::write(
            &path,
            format!("{head}\n192.0.2.1:65000\n? 192.0.2.2:65000\n"),
        )
        .unwrap();
        let mut k = Known::load(path.clone());
        assert_eq!(shown(&k), ["?192.0.2.1:65000", "?192.0.2.2:65000"]);
        // Added again, one is theirs, and the list says so from then on.
        assert!(note(&mut k, "192.0.2.1:65000"));
        let want = ["?192.0.2.2:65000", "192.0.2.1:65000"];
        assert_eq!(shown(&Known::load(path)), want);
    }

    #[test]
    fn at_most_64_are_kept_the_unsure_let_go_first_then_the_oldest() {
        let path = temp("most");
        let before: String = (0..64)
            .map(|i| format!("192.0.2.2:{}\n", 1000 + i))
            .collect();
        std::fs::write(&path, before).unwrap();
        let mut k = Known::load(path.clone());
        for i in 0..70u16 {
            note(&mut k, &format!("192.0.2.1:{}", 1000 + i));
            assert_eq!(k.entries().len(), MOST);
            // None of the person's own goes while there is one that may not be.
            let own = k.entries().iter().filter(|e| e.own).count();
            assert_eq!(own, usize::from(i + 1).min(MOST));
        }
        let k = shown(&Known::load(path));
        assert_eq!(k.len(), MOST);
        assert_eq!(k[0], "192.0.2.1:1006");
        assert_eq!(k[MOST - 1], "192.0.2.1:1069");
    }
}
