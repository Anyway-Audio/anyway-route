// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! When nothing was watched. An alert that did not come means that all was well only if the app
//! was watching: it sleeps with the computer, it is closed, it is killed. The gap is found
//! here and said, never guessed at.
//!
//! - **Asleep, or stopped by the system:** two looks further apart than [`GAP_MS`], by a clock
//!   that goes on while the computer sleeps ([`steady_ms`]).
//! - **Closed or killed:** the app writes down that it watches, every [`MARK_MS`] and as it
//!   ends ([`Marker`]); the next start reads how long ago that was. After a crash the gap may
//!   be said up to [`MARK_MS`] too long, never too short.
//! - **The computer's clock set**, forward or back, is no gap, and is told apart from one: the
//!   times said before it are by another clock.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

/// Two looks further apart than this: nothing was watched between them.
pub const GAP_MS: u64 = 30_000;
/// How often it is written down that the app watches.
pub const MARK_MS: u64 = 60_000;
/// The clock and [`steady_ms`] apart by more than this between two looks: the clock was set.
const SET_MS: u64 = 5_000;
/// The file in the app's folder.
pub const FILE: &str = "watched-until.txt";

/// A time in which nothing was watched, in ms since 1970 by the clock as it is at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    pub from: u64,
    pub to: u64,
}

/// What a look tells ([`Looks::look`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// It follows the one before.
    Awake,
    /// Nothing was watched between the two.
    Slept(Gap),
    /// The computer's clock was set by this many ms.
    ClockSet(i64),
}

/// The looks, one after another.
#[derive(Debug, Default)]
pub struct Looks {
    last: Option<(u64, u64)>,
}

impl Looks {
    /// A look now: `steady` ([`steady_ms`]) and `wall` (ms since 1970).
    pub fn look(&mut self, steady: u64, wall: u64) -> Told {
        let Some((s, w)) = self.last.replace((steady, wall)) else {
            return Told::Awake;
        };
        let passed = steady.saturating_sub(s);
        if passed > GAP_MS {
            return Told::Slept(Gap {
                from: wall.saturating_sub(passed),
                to: wall,
            });
        }
        let set = wall as i64 - w as i64 - passed as i64;
        if set.unsigned_abs() > SET_MS {
            Told::ClockSet(set)
        } else {
            Told::Awake
        }
    }
}

/// Written while the app watches.
pub struct Marker {
    path: PathBuf,
}

impl Marker {
    pub fn new(dir: &std::path::Path) -> Marker {
        Marker {
            path: dir.join(FILE),
        }
    }

    /// The app watches at `wall` (ms since 1970). In place and of one length, so that no stop
    /// leaves half of it. Not synced: a loss of power may cost some of it, which makes the gap
    /// said longer, not shorter.
    pub fn mark(&self, wall: u64) {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(false);
        let file = crate::files::private(&mut options).open(&self.path);
        if let Ok(mut f) = file {
            let _ = f.write_all(format!("{wall:020}\n").as_bytes());
        }
    }

    /// The time between the last mark and `wall`; None for the first start, one shorter than
    /// [`GAP_MS`], and a mark that cannot be read or is later than now (the clock was set).
    pub fn gap(&self, wall: u64) -> Option<Gap> {
        let text = std::fs::read_to_string(&self.path).ok()?;
        let from: u64 = text.trim().parse().ok()?;
        (from > 0 && wall.checked_sub(from)? > GAP_MS).then_some(Gap { from, to: wall })
    }
}

/// Ms since 1970, by the computer's clock.
pub fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Ms from some start, never set, and going on while the computer sleeps (std's `Instant`
/// stands still then on Linux and macOS).
#[cfg(unix)]
pub fn steady_ms() -> u64 {
    // macOS and iOS: CLOCK_MONOTONIC goes on in sleep (clock_gettime(3)); Linux and Android have
    // CLOCK_BOOTTIME for that.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const CLOCK: libc::clockid_t = libc::CLOCK_BOOTTIME;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `t` is a timespec of this call's own, which it only writes.
    unsafe { libc::clock_gettime(CLOCK, &mut t) };
    #[allow(clippy::unnecessary_cast)]
    let (s, ns) = (t.tv_sec as u64, t.tv_nsec as u64);
    s * 1000 + ns / 1_000_000
}

/// Ms from some start, never set, and going on while the computer sleeps.
#[cfg(windows)]
pub fn steady_ms() -> u64 {
    #[link(name = "kernel32")]
    extern "system" {
        // Counts the time in sleep and hibernation too.
        fn GetTickCount64() -> u64;
    }
    // SAFETY: takes nothing and cannot fail.
    unsafe { GetTickCount64() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400_000;

    #[test]
    fn a_night_asleep_is_a_gap_and_the_seconds_between_looks_are_none() {
        let mut l = Looks::default();
        assert_eq!(l.look(1_000, DAY), Told::Awake);
        assert_eq!(l.look(2_000, DAY + 1_000), Told::Awake);
        assert_eq!(l.look(31_000, DAY + 30_000), Told::Awake);
        let to = DAY + 30_000 + 8 * 3_600_000;
        assert_eq!(
            l.look(31_000 + 8 * 3_600_000, to),
            Told::Slept(Gap {
                from: DAY + 30_000,
                to
            })
        );
        assert_eq!(l.look(32_000 + 8 * 3_600_000, to + 1_000), Told::Awake);
    }

    /// NTP sets the clock an hour on, or a person sets it back: nobody slept.
    #[test]
    fn the_clock_set_is_no_sleep() {
        let mut l = Looks::default();
        l.look(1_000, DAY);
        assert_eq!(l.look(2_000, DAY + 3_601_000), Told::ClockSet(3_600_000));
        assert_eq!(l.look(3_000, DAY + 2_000), Told::ClockSet(-3_600_000));
        assert_eq!(l.look(4_000, DAY + 3_000), Told::Awake);
    }

    /// Slept for an hour, and the clock was set back a day on waking: the gap is as long as it
    /// was, by the clock as it is now.
    #[test]
    fn a_gap_is_as_long_as_it_was_whatever_the_clock_says() {
        let mut l = Looks::default();
        l.look(0, 5 * DAY);
        let now = 4 * DAY;
        assert_eq!(
            l.look(3_600_000, now),
            Told::Slept(Gap {
                from: now - 3_600_000,
                to: now
            })
        );
    }

    #[test]
    fn what_was_closed_is_known_at_the_next_start() {
        let dir = std::env::temp_dir().join(format!("anyway-awake-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let m = Marker::new(&dir);
        assert_eq!(m.gap(DAY), None, "the first start");
        m.mark(DAY);
        assert_eq!(m.gap(DAY + 10_000), None, "started again at once");
        assert_eq!(
            m.gap(DAY + 60_000),
            Some(Gap {
                from: DAY,
                to: DAY + 60_000
            })
        );
        assert_eq!(m.gap(DAY - 60_000), None, "the clock was set back");
        std::fs::write(dir.join(FILE), "rubbish").unwrap();
        assert_eq!(m.gap(DAY), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_steady_clock_goes_on() {
        let a = steady_ms();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let b = steady_ms();
        assert!((20..5_000).contains(&(b - a)), "{a} {b}");
    }
}
