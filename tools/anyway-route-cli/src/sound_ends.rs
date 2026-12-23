// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Ending the program because the sound stands still (`--watchdog-sound`, off by default), and
//! not in a circle: how often it did is kept in a file, which outlives the restart.
//!
//! After [`MOST`] ends within [`WITHIN_MS`] it gives up: it goes on without ending, and an alert
//! says so, also after a start by hand. That stands until the sound has gone round for
//! [`WITHIN_MS`] without standing still. With no place to keep the count (`--read-only` or
//! `--pinned` without `--log-dir`), or when it cannot be written, nothing is ever ended: a
//! program that cannot count its ends could end for ever.

use std::path::{Path, PathBuf};

use anyway_route::core::ident::write_whole;

/// The file's name, beside the history log.
pub const FILE: &str = "watchdog-sound";
/// So many ends ...
pub const MOST: usize = 3;
/// ... within this long are enough.
pub const WITHIN_MS: u64 = 10 * 60_000;

/// What to do about a sound that stands still.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// End the program: it is the n-th time within ten minutes.
    End(usize),
    /// Enough ends: go on without.
    GiveUp,
    /// It gave up before, or never could.
    LetBe,
    /// Nothing is ended, since the count cannot be kept: why.
    CannotCount(String),
}

#[derive(Debug, Default)]
pub struct Ends {
    file: Option<PathBuf>,
    /// When the program was ended, by the wall clock in ms.
    ends: Vec<u64>,
    given_up: bool,
    /// How long the sound has gone round since it last stood still.
    well_ms: u64,
}

impl Ends {
    /// As kept in `folder` (None: there is no place). A file that cannot be read is none.
    pub fn read(folder: Option<&Path>) -> Ends {
        let file = folder.map(|f| f.join(FILE));
        let text = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok());
        let mut words = text.as_deref().unwrap_or("").split_whitespace();
        let given_up = words.next() == Some("given-up");
        let ends = words.filter_map(|w| w.parse().ok()).take(MOST).collect();
        Ends {
            file,
            ends,
            given_up,
            well_ms: 0,
        }
    }

    pub fn given_up(&self) -> bool {
        self.given_up
    }

    /// The sound stands still, for long enough to end the program for it, at `unix_ms`.
    pub fn stands_still(&mut self, unix_ms: u64) -> Verdict {
        self.well_ms = 0;
        if self.given_up {
            return Verdict::LetBe;
        }
        // One from the future is of a clock that was set back since.
        let lately = |at: &u64| *at <= unix_ms && unix_ms - at < WITHIN_MS;
        self.ends.retain(lately);
        let verdict = match self.ends.len() >= MOST {
            true => {
                self.given_up = true;
                Verdict::GiveUp
            }
            false => {
                self.ends.push(unix_ms);
                Verdict::End(self.ends.len())
            }
        };
        match self.keep() {
            Ok(()) => verdict,
            Err(why) => {
                let first = !std::mem::replace(&mut self.given_up, true);
                match first || verdict == Verdict::GiveUp {
                    true => Verdict::CannotCount(why),
                    false => Verdict::LetBe,
                }
            }
        }
    }

    /// The sound has gone round for `ms` more. Whether it is trusted again.
    pub fn goes_round(&mut self, ms: u64) -> bool {
        self.well_ms = self.well_ms.saturating_add(ms);
        if !self.given_up || self.well_ms < WITHIN_MS {
            return false;
        }
        self.given_up = false;
        self.ends.clear();
        // Kept or not: what is there at worst is given up again at the next start.
        let _ = self.keep();
        true
    }

    fn keep(&self) -> Result<(), String> {
        let file = self.file.as_ref().ok_or(
            "there is no place to count them: the engine writes nothing here (--read-only or --pinned, with no --log-dir)",
        )?;
        let mut text = String::from(if self.given_up { "given-up" } else { "ends" });
        for at in &self.ends {
            text.push_str(&format!(" {at}"));
        }
        text.push('\n');
        write_whole(file, text.as_bytes()).map_err(|e| format!("{}: {e}", file.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("anyway-ends-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const T: u64 = 1_800_000_000_000;

    #[test]
    fn three_ends_in_ten_minutes_and_then_it_goes_on_also_after_a_start() {
        let d = Dir::new("three");
        // Each end is a program of its own, which knows only the file.
        for n in 1..=3 {
            let mut e = Ends::read(Some(&d.0));
            assert!(!e.given_up());
            assert_eq!(e.stands_still(T + n * 60_000), Verdict::End(n as usize));
        }
        let mut e = Ends::read(Some(&d.0));
        assert_eq!(e.stands_still(T + 240_000), Verdict::GiveUp);
        assert_eq!(e.stands_still(T + 250_000), Verdict::LetBe);
        // A day later, started by hand: still so, until it has gone round for ten minutes.
        let mut e = Ends::read(Some(&d.0));
        assert!(e.given_up());
        assert_eq!(e.stands_still(T + 86_400_000), Verdict::LetBe);
        assert!(!e.goes_round(WITHIN_MS - 1));
        assert_eq!(
            e.stands_still(T + 87_000_000),
            Verdict::LetBe,
            "from the start again"
        );
        assert!(!e.goes_round(WITHIN_MS - 1));
        assert!(e.goes_round(1));
        assert!(!e.goes_round(1), "said once");
        let mut e = Ends::read(Some(&d.0));
        assert!(!e.given_up());
        assert_eq!(e.stands_still(T + 90_000_000), Verdict::End(1));
    }

    #[test]
    fn ends_far_apart_or_before_the_clock_was_set_back_do_not_add_up() {
        let d = Dir::new("apart");
        let mut at = T;
        for _ in 0..20 {
            let v = Ends::read(Some(&d.0)).stands_still(at);
            assert!(matches!(v, Verdict::End(1..=2)), "{v:?}");
            at += WITHIN_MS / 2 + 1;
        }
        assert_eq!(Ends::read(Some(&d.0)).stands_still(T - 1), Verdict::End(1));
    }

    #[test]
    fn what_cannot_be_counted_ends_nothing() {
        let mut none = Ends::read(None);
        assert!(matches!(none.stands_still(T), Verdict::CannotCount(_)));
        assert_eq!(none.stands_still(T + 1), Verdict::LetBe, "said once");
        let d = Dir::new("unwritable");
        let mut gone = Ends::read(Some(&d.0.join("no-such-folder")));
        assert!(matches!(gone.stands_still(T), Verdict::CannotCount(_)));
        // Damage reads as no ends.
        std::fs::write(d.0.join(FILE), b"\xff\xfe nonsense -3").unwrap();
        assert_eq!(Ends::read(Some(&d.0)).stands_still(T), Verdict::End(1));
    }
}
