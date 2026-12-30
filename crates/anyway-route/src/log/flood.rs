// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What keeps one fault that is said again and again from pushing its own beginning out of the
//! log: of a kind of line, the first few of a minute are kept, and the rest counted. A kind is the
//! words a line was made from, whatever device or stream they are about.
//!
//! What is said once of each stream or device as an engine starts, and what is one piece of work
//! ([`Line::of_work`]), is no fault: of that very many are kept.

use std::collections::HashMap;

use anyway_route_core::entry;
use anyway_route_core::line::{other, Level, Line};

/// Of one kind, a minute: as many as there may be streams, those of a patch (32 received, 16 sent) and
/// of its Dante output blocks (32 and 16).
const MOST: u32 = 96;
/// Of what is no fault. Only a program that went wrong says more.
const MOST_OF_WORK: u32 = 2_000;
/// The kinds counted apart; what comes after them is counted together.
const KINDS: usize = 512;
const MINUTE_MS: u64 = 60_000;
/// As long an engine is taken to be starting.
pub const STARTING_MS: u64 = 30_000;

type Kind = (&'static str, &'static str, String);

#[derive(Default)]
pub struct Floods {
    /// When this count ends.
    until_ms: u64,
    starting: bool,
    /// How many came of each kind, how many of them were not kept, and the most urgent level.
    kinds: HashMap<Kind, (u32, u32, Level)>,
}

impl Floods {
    /// An engine starts: a new count, for as long as that takes.
    pub fn starts(&mut self, now_ms: u64) -> Vec<Line> {
        let over = self.over(now_ms, true);
        (self.starting, self.until_ms) = (true, now_ms + STARTING_MS);
        over
    }

    /// Whether this line is kept. Call [`Floods::over`] first.
    pub fn keeps(&mut self, line: &Line) -> bool {
        // Of no words of ours, or of places alone: known by how it begins.
        let (before, words) = line.form();
        let begins = match words.contains(char::is_alphabetic) {
            true => String::new(),
            false => line.own_words().chars().take(16).collect(),
        };
        let mut kind = (before, words, begins);
        if self.kinds.len() >= KINDS && !self.kinds.contains_key(&kind) {
            kind = ("", "", String::new());
        }
        let most = match self.starting || line.is_of_work() {
            true => MOST_OF_WORK,
            false => MOST,
        };
        let (count, more, level) = self.kinds.entry(kind).or_insert((0, 0, line.level));
        *count = count.saturating_add(1);
        *level = line.level.min(*level);
        let kept = *count <= most;
        *more = more.saturating_add(u32::from(!kept));
        kept
    }

    /// Once this count is over, or the run `ends`: what of it was not kept, one line for each
    /// kind. The next begins at nothing.
    pub fn over(&mut self, now_ms: u64, ends: bool) -> Vec<Line> {
        if now_ms < self.until_ms && !ends {
            return Vec::new();
        }
        (self.starting, self.until_ms) = (false, now_ms + MINUTE_MS);
        let mut over: Vec<Line> = std::mem::take(&mut self.kinds)
            .into_iter()
            .filter(|(_, (_, more, _))| *more > 0)
            .map(|((before, words, begins), (_, more, level))| {
                let line = entry!(
                    Info,
                    Engine,
                    "{} more within a minute like: {}{}{}",
                    more,
                    before,
                    words,
                    other(begins)
                );
                line.at(level)
            })
            .collect();
        over.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        over
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_route_core::line::name;

    #[test]
    fn of_a_kind_the_first_of_a_minute_are_kept_and_the_rest_counted() {
        let mut f = Floods::default();
        let line = |n: u32| entry!(Error, Stream, "failed: {}", name(n));
        assert!(f.over(60_000, false).is_empty());
        let kept = (0..500).filter(|n| f.keeps(&line(*n))).count();
        assert_eq!(kept, MOST as usize);
        assert!(f.keeps(&"another".into()));
        assert!(f.over(119_999, false).is_empty());
        let over = f.over(120_000, false);
        assert_eq!(over.len(), 1);
        assert_eq!(over[0], "404 more within a minute like: failed: {}");
        assert_eq!(over[0].level, Level::Error);
        assert!(f.keeps(&line(1)));
    }

    #[test]
    fn a_thousand_streams_at_each_start_are_all_kept_and_kinds_are_bounded() {
        let mut f = Floods::default();
        let line = |n: u32| entry!(Info, Stream, "missing {}", n);
        for now_ms in [0, 40_000] {
            f.starts(now_ms);
            assert!((0..1_000).all(|n| f.keeps(&line(n))));
        }
        for n in 0..5_000 {
            f.keeps(&Line::from(format!("{n} is new")));
        }
        assert!(f.kinds.len() <= KINDS + 1);
        // What is work is kept at any time, and even that has an end.
        f.over(200_000, false);
        let kept = (0..5_000).filter(|n| f.keeps(&line(*n).of_work())).count();
        assert_eq!(kept, MOST_OF_WORK as usize);
        let over = f.over(200_001, true);
        assert_eq!(over[0], "3000 more within a minute like: missing {}");
    }
}
