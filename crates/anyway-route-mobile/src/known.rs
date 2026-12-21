// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The devices the phone has reached, kept in its state so that the next start mirrors them
//! again with no Bonjour and no address typed: one `address:port` a line (IPv4 only, as the
//! phone connects), the most recently reached last, at most [`MOST`].

use std::net::SocketAddrV4;
use std::path::PathBuf;

/// The file in the core's state directory.
pub const FILE: &str = "known-devices.txt";

/// The most kept: the oldest is let go past it.
pub const MOST: usize = 64;

/// The list, and where it is kept.
pub struct Known {
    path: PathBuf,
    ids: Vec<String>,
}

impl Known {
    /// What `path` holds: lines that are not an IPv4 address and port are passed over, and a
    /// repeat is kept once.
    pub fn load(path: PathBuf) -> Known {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut ids: Vec<String> = Vec::new();
        for line in text.lines().map(str::trim) {
            if let Ok(a) = line.parse::<SocketAddrV4>() {
                let id = a.to_string();
                ids.retain(|i| i != &id);
                ids.push(id);
            }
        }
        let over = ids.len().saturating_sub(MOST);
        ids.drain(..over);
        Known { path, ids }
    }

    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    /// Keeps `id` as the most recently reached and writes the list. False, and nothing
    /// written, when `id` is not an IPv4 address and port (a Dante device's key) or is already
    /// the last one.
    pub fn remember(&mut self, id: &str) -> bool {
        let Ok(a) = id.parse::<SocketAddrV4>() else {
            return false;
        };
        let id = a.to_string();
        if self.ids.last() == Some(&id) {
            return false;
        }
        self.ids.retain(|i| i != &id);
        self.ids.push(id);
        let over = self.ids.len().saturating_sub(MOST);
        self.ids.drain(..over);
        let mut text = self.ids.join("\n");
        text.push('\n');
        // Written whole, then put in place: a stop halfway leaves the old list.
        let part = self.path.with_extension("part");
        let _ = std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &self.path));
        true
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

    #[test]
    fn what_is_remembered_is_loaded_again() {
        let path = temp("again");
        let mut k = Known::load(path.clone());
        assert!(k.ids().is_empty());
        assert!(k.remember("192.0.2.10:65000"));
        assert!(k.remember("192.0.2.11:65000"));
        assert!(!k.remember("192.0.2.11:65000"), "already the last");
        assert!(k.remember("192.0.2.10:65000"), "moved to the end");
        assert_eq!(
            Known::load(path).ids(),
            ["192.0.2.11:65000", "192.0.2.10:65000"]
        );
    }

    #[test]
    fn only_ipv4_addresses_and_ports_are_kept() {
        let path = temp("only");
        std::fs::write(
            &path,
            "junk\ndante:192.0.2.40\n192.0.2.12:65000\n\n[2001:db8::1]:65000\n192.0.2.12:65000\n",
        )
        .unwrap();
        let mut k = Known::load(path);
        assert_eq!(k.ids(), ["192.0.2.12:65000"]);
        assert!(!k.remember("dante:192.0.2.40"));
        assert!(!k.remember("engine.invalid:65000"));
    }

    #[test]
    fn at_most_64_are_kept_the_oldest_let_go() {
        let path = temp("most");
        let mut k = Known::load(path.clone());
        for i in 0..70u16 {
            k.remember(&format!("192.0.2.1:{}", 1000 + i));
        }
        let ids = Known::load(path).ids().to_vec();
        assert_eq!(ids.len(), MOST);
        assert_eq!(ids[0], "192.0.2.1:1006");
        assert_eq!(ids[MOST - 1], "192.0.2.1:1069");
    }
}
