// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Ending the program because the sound stands still (`--watchdog-sound`, off by default), and
//! not in a circle: how often it did is kept in a file, which outlives the restart.
//!
//! After [`MOST`] ends it gives up: it goes on without ending, and an alert says so, also after a
//! start by hand. The ends are forgotten, and that alert goes, once the sound has gone round for
//! [`WELL_MS`] without standing still, and by nothing else: not by time alone, or ends that lie far
//! apart (a long limit, a supervisor that waits before it starts) would go on for ever.
//!
//! With no place to keep the count (`--read-only` or `--pinned` without `--log-dir`), or when it
//! cannot be written, nothing is ever ended: a program that cannot count its ends could end for
//! ever.

use std::path::{Path, PathBuf};

use anyway_route::core::ident::write_whole;

/// The file is named as the history log, with this ending.
pub const ENDING: &str = "watchdog-sound";
/// So many ends are enough ...
pub const MOST: u32 = 3;
/// ... until the sound has gone round for this long.
pub const WELL_MS: u64 = 10 * 60_000;

/// What to do about a sound that stands still.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// End the program: it is the n-th time.
    End(u32),
    /// Enough ends, or it was said already that none can be counted: go on.
    LetBe,
    /// Nothing is ended, since the count cannot be kept: why. Once.
    CannotCount(String),
}

#[derive(Debug, Default)]
pub struct Ends {
    file: Option<PathBuf>,
    ends: u32,
    given_up: bool,
    cannot_count: bool,
    /// How long the sound has gone round since it last stood still.
    well_ms: u64,
}

impl Ends {
    /// As kept beside the history log `log` (None: there is no place).
    pub fn read(log: Option<&Path>) -> Ends {
        let mut ends = Ends {
            file: log.map(|l| l.with_extension(ENDING)),
            ..Ends::default()
        };
        ends.read_again();
        ends
    }

    /// A file that is not there, or cannot be read, is no ends.
    fn read_again(&mut self) {
        let text = self.file.as_ref().map(std::fs::read_to_string);
        let text = text.and_then(Result::ok).unwrap_or_default();
        let mut words = text.split_whitespace();
        self.given_up = words.next() == Some("given-up");
        self.ends = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
    }

    /// Whether it is ended no more, after [`MOST`] ends.
    pub fn given_up(&self) -> bool {
        self.given_up
    }

    /// The sound stands still, but not for long enough yet.
    pub fn not_well(&mut self) {
        self.well_ms = 0;
    }

    /// The sound stands still, for long enough to end the program for it.
    pub fn stands_still(&mut self) -> Verdict {
        self.well_ms = 0;
        if self.given_up || self.cannot_count {
            return Verdict::LetBe;
        }
        // As it is now: another engine may keep its log here.
        self.read_again();
        if !self.given_up {
            match self.ends >= MOST {
                true => self.given_up = true,
                false => self.ends += 1,
            }
        }
        let verdict = match self.given_up {
            true => Verdict::LetBe,
            false => Verdict::End(self.ends),
        };
        match self.keep() {
            Ok(()) => verdict,
            Err(why) => {
                (self.given_up, self.cannot_count) = (false, true);
                Verdict::CannotCount(why)
            }
        }
    }

    /// The sound has gone round for `ms` more.
    pub fn goes_round(&mut self, ms: u64) {
        self.well_ms = self.well_ms.saturating_add(ms);
        if self.well_ms < WELL_MS || (self.ends == 0 && !self.given_up) {
            return;
        }
        (self.ends, self.given_up) = (0, false);
        // Kept or not: at the worst it gives up sooner after the next start.
        let _ = self.keep();
    }

    fn keep(&self) -> Result<(), String> {
        let file = self.file.as_ref().ok_or(
            "there is no place to count them: the engine writes nothing here (--read-only or --pinned, with no --log-dir)",
        )?;
        let what = if self.given_up { "given-up" } else { "ends" };
        let text = format!("{what} {}\n", self.ends);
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
        fn log(&self) -> PathBuf {
            self.0.join("patch.log")
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn three_ends_and_then_it_goes_on_whatever_the_time_between() {
        let d = Dir::new("three");
        // Each end is a program of its own, which knows only the file; however long the limit,
        // or the wait before the next start.
        let ended = (0..500)
            .filter(|_| matches!(Ends::read(Some(&d.log())).stands_still(), Verdict::End(_)))
            .count();
        assert_eq!(ended, 3);
        let mut e = Ends::read(Some(&d.log()));
        assert!(e.given_up(), "also after a start by hand");
        assert_eq!(e.stands_still(), Verdict::LetBe);
        // Until it has gone round for ten minutes without standing still.
        e.goes_round(WELL_MS - 1);
        e.not_well();
        e.goes_round(WELL_MS - 1);
        assert!(e.given_up());
        e.goes_round(1);
        assert!(!e.given_up());
        let mut e = Ends::read(Some(&d.log()));
        assert!(!e.given_up());
        assert_eq!(e.stands_still(), Verdict::End(1));
    }

    #[test]
    fn a_sound_that_is_well_for_ten_minutes_forgets_the_ends_before() {
        let d = Dir::new("forgets");
        for _ in 0..20 {
            let mut e = Ends::read(Some(&d.log()));
            assert_eq!(e.stands_still(), Verdict::End(1));
            let mut e = Ends::read(Some(&d.log()));
            assert_eq!(e.stands_still(), Verdict::End(2));
            Ends::read(Some(&d.log())).goes_round(WELL_MS);
        }
    }

    #[test]
    fn two_engines_with_one_log_do_not_lose_each_others_ends() {
        let d = Dir::new("two");
        let (mut a, mut b) = (Ends::read(Some(&d.log())), Ends::read(Some(&d.log())));
        assert_eq!(a.stands_still(), Verdict::End(1));
        assert_eq!(b.stands_still(), Verdict::End(2));
        assert_eq!(a.stands_still(), Verdict::End(3));
        assert_eq!(b.stands_still(), Verdict::LetBe);
        // Logs of two names have a count each.
        let mut other = Ends::read(Some(&d.0.join("other.log")));
        assert_eq!(other.stands_still(), Verdict::End(1));
    }

    #[test]
    fn what_cannot_be_counted_ends_nothing() {
        let d = Dir::new("unwritable");
        let gone = d.0.join("no-such-folder").join("patch.log");
        for log in [None, Some(gone.as_path())] {
            let mut e = Ends::read(log);
            assert!(matches!(e.stands_still(), Verdict::CannotCount(_)));
            assert_eq!(e.stands_still(), Verdict::LetBe, "said once");
            assert!(!e.given_up(), "that is another matter");
        }
        // Damage reads as no ends.
        std::fs::write(d.0.join("patch.watchdog-sound"), b"\xff\xfe nonsense -3").unwrap();
        assert_eq!(Ends::read(Some(&d.log())).stands_still(), Verdict::End(1));
    }
}
