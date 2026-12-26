// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What keeps one fault that is said again and again from pushing its own beginning out of the
//! log: of a kind of line, the first few of a minute are kept, and the rest counted. A kind is the
//! words a line was made from, whatever device or stream they are about.

use std::collections::HashMap;

use anyway_route_core::entry;
use anyway_route_core::line::{other, Built, Level, Line};

/// Of one kind, a minute.
const MOST: u32 = 20;
/// As the program starts, it says something of each stream and each device once.
const MOST_AT_START: u32 = 2_000;
/// The kinds counted apart; what comes after them is counted together.
const KINDS: usize = 512;
const MINUTE_MS: u64 = 60_000;

#[derive(Default)]
pub struct Floods {
    began_ms: u64,
    /// How many came of each kind, how many of them were not kept, and the most urgent level.
    kinds: HashMap<(&'static str, String), (u32, u32, Level)>,
}

impl Floods {
    /// Whether this line is kept. Call [`Floods::minute_over`] first.
    pub fn keeps(&mut self, line: &Line, starting: bool) -> bool {
        // One of no kind is known by how it begins.
        let begins = match line.form() {
            "" => line.chars().take(16).collect(),
            _ => String::new(),
        };
        let mut kind = (line.form(), begins);
        if self.kinds.len() >= KINDS && !self.kinds.contains_key(&kind) {
            kind = ("", String::new());
        }
        let (count, more, level) = self.kinds.entry(kind).or_insert((0, 0, line.level));
        *count = count.saturating_add(1);
        *level = line.level.min(*level);
        let kept = *count <= if starting { MOST_AT_START } else { MOST };
        *more = more.saturating_add(u32::from(!kept));
        kept
    }

    /// Once a minute: what of the last one was not kept, one line for each kind.
    pub fn minute_over(&mut self, now_ms: u64) -> Vec<Line> {
        if now_ms.saturating_sub(self.began_ms) < MINUTE_MS {
            return Vec::new();
        }
        self.began_ms = now_ms;
        let mut over: Vec<Line> = std::mem::take(&mut self.kinds)
            .into_iter()
            .filter(|(_, (_, more, _))| *more > 0)
            .map(|((form, begins), (_, more, level))| {
                let (form, begins) = (Built(form), other(begins));
                entry!(
                    Info,
                    Engine,
                    "{} more in a minute like: {}{}",
                    more,
                    form,
                    begins
                )
                .at(level)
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
    fn of_a_kind_twenty_a_minute_are_kept_and_the_rest_counted() {
        let mut f = Floods::default();
        let line = |n: u32| entry!(Error, Stream, "failed: {}", name(n));
        assert!(f.minute_over(60_000).is_empty());
        let kept = (0..500).filter(|n| f.keeps(&line(*n), false)).count();
        assert_eq!(kept, 20);
        assert!(f.keeps(&"another".into(), false));
        assert!(f.minute_over(119_999).is_empty());
        let over = f.minute_over(120_000);
        assert_eq!(over.len(), 1);
        assert_eq!(over[0], "480 more in a minute like: failed: {}");
        assert_eq!(over[0].level, Level::Error);
        assert!(f.keeps(&line(1), false));
    }

    #[test]
    fn a_thousand_streams_at_the_start_are_all_kept_and_kinds_are_bounded() {
        let mut f = Floods::default();
        let line = |n: u32| entry!(Info, Stream, "missing {}", n);
        assert!((0..1_000).all(|n| f.keeps(&line(n), true)));
        for n in 0..5_000 {
            f.keeps(&Line::from(format!("{n} is new")), true);
        }
        assert!(f.kinds.len() <= KINDS + 1);
    }
}
