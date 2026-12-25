// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a window says while an engine's page is not in it although there is one to show, and when a
//! page that stopped is loaded again. The process that draws a page is the system's, and ends when
//! it likes; what is left is a picture that looks alive. No clock here: the time is given, in ms.

use crate::words;

/// A page that stopped is loaded again after this.
pub const AGAIN: u64 = 2_000;
/// And after this once it stopped more than [`ENDS`] times within it.
pub const AGAIN_OFTEN: u64 = 60_000;
pub const ENDS: usize = 3;

/// Why the window is not on the engine's page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Away {
    /// It is on its way there.
    Opening,
    /// The person asked for the list of engines, until they choose.
    Picking,
    /// The page does not open.
    Stuck,
    /// It stopped; `often`: again and again.
    Ended { often: bool },
}

impl Away {
    /// The heading and the lines under it; `who`: the name of the engine chosen.
    pub fn says(self, who: &str) -> (String, Vec<String>) {
        let (heading, line) = match self {
            Away::Opening => return (words::opening(who), Vec::new()),
            Away::Picking => (words::CHOOSE, None),
            Away::Stuck => (words::PAGE_STUCK, None),
            Away::Ended { often: false } => (words::ENDED, Some(words::ENDED_AGAIN)),
            Away::Ended { often: true } => (words::ENDED, Some(words::ENDED_OFTEN)),
        };
        let lines = line.into_iter().map(str::to_string).collect();
        (heading.to_string(), lines)
    }
}

/// How often what draws the window's page has stopped.
#[derive(Debug, Default)]
pub struct Ends(Vec<u64>);

impl Ends {
    /// It stopped at `now`: whether it does so often, and after how long the page is loaded again.
    pub fn ended(&mut self, now: u64) -> (bool, u64) {
        self.0.retain(|t| now.saturating_sub(*t) < AGAIN_OFTEN);
        self.0.push(now);
        match self.0.len() > ENDS {
            true => (true, AGAIN_OFTEN),
            false => (false, AGAIN),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_stops_again_and_again_is_left_for_a_minute() {
        let mut e = Ends::default();
        let all = [0, 3_000, 6_000].map(|t| e.ended(t));
        assert_eq!(all, [(false, AGAIN); 3]);
        assert_eq!(e.ended(9_000), (true, AGAIN_OFTEN));
        assert_eq!(
            e.ended(9_000 + AGAIN_OFTEN),
            (false, AGAIN),
            "a fresh start"
        );
    }

    #[test]
    fn what_is_said_in_place_of_a_page() {
        let said = |a: Away| a.says("Desk");
        assert_eq!(said(Away::Opening), ("Opening Desk".into(), vec![]));
        assert_eq!(said(Away::Picking).0, words::CHOOSE);
        assert_eq!(said(Away::Stuck).0, words::PAGE_STUCK);
        let often = said(Away::Ended { often: true });
        assert_eq!(often.0, said(Away::Ended { often: false }).0);
        assert_eq!(often.1, [words::ENDED_OFTEN]);
    }
}
