// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! What a window says while an engine's page is not in it although there is one to show, and when a
//! page that stopped is loaded again. The process that draws a page is the system's, and ends when
//! it likes; what is left is a picture that looks alive. No clock here: the time is given, in ms.

use crate::words;

/// A page that stopped is loaded again after this.
pub const AGAIN: u64 = 2_000;
/// The app's own page after this, once it stops often: without it the window says nothing.
pub const AGAIN_OWN: u64 = 60_000;
/// More than so many times within [`REMEMBERED`] is often. An engine's page then stands still until
/// the person opens it again: one that hangs each time would take a whole processor for good.
pub const ENDS: usize = 3;
pub const REMEMBERED: u64 = 600_000;

/// Why the window is not on the engine's page there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Away {
    /// It is on its way there.
    Opening,
    /// The person asked for the list of engines, until they choose.
    Picking,
    /// The page does not open.
    Stuck,
    /// It stopped; `often`: again and again, and it is not loaded again by itself.
    Ended { often: bool },
    /// The web engine did not take the rules that keep a page in its place: none is shown.
    Unruled,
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
            Away::Unruled => (words::UNRULED, Some(words::UNRULED_WHY)),
        };
        let lines = line.into_iter().map(str::to_string).collect();
        (heading.to_string(), lines)
    }

    /// The button that opens the page again, where nothing else does.
    pub fn offers(self) -> Option<&'static str> {
        let waits = matches!(self, Away::Ended { often: true } | Away::Unruled);
        waits.then_some(words::OPEN_AGAIN)
    }
}

/// The times what draws the window's page has stopped.
#[derive(Debug, Default)]
pub struct Ends {
    /// The engine's page they count for.
    page: String,
    times: Vec<u64>,
    /// The last one's number.
    last: u64,
}

/// One of them ([`Ends::ended`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct End {
    /// For [`Ends::is_last`].
    pub number: u64,
    pub often: bool,
    /// After how long the page is loaded again; None: not by itself.
    pub again: Option<u64>,
}

impl Ends {
    /// The window goes to the engine's page `url`: another than before starts with a clean count.
    pub fn goes_to(&mut self, url: &str) {
        if self.page != url {
            self.page = url.to_string();
            self.clear();
        }
    }

    /// The person opens a page: what was before does not count any more.
    pub fn clear(&mut self) {
        self.times.clear();
    }

    /// It stopped at `now`; `own`: with the app's own page in the window, not an engine's.
    pub fn ended(&mut self, now: u64, own: bool) -> End {
        self.times.retain(|t| now.saturating_sub(*t) < REMEMBERED);
        self.times.push(now);
        self.last += 1;
        let often = self.times.len() > ENDS;
        End {
            number: self.last,
            often,
            again: match (often, own) {
                (false, _) => Some(AGAIN),
                (true, true) => Some(AGAIN_OWN),
                (true, false) => None,
            },
        }
    }

    /// Whether none has come after the one with this number: only then is the page loaded again
    /// for it.
    pub fn is_last(&self, number: u64) -> bool {
        self.last == number
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn often(e: &mut Ends, now: u64, own: bool) -> End {
        for t in 0..ENDS as u64 {
            let end = e.ended(now + t, own);
            assert_eq!((end.often, end.again), (false, Some(AGAIN)));
        }
        e.ended(now + ENDS as u64, own)
    }

    #[test]
    fn an_engines_page_that_stops_again_and_again_stands_still() {
        let mut e = Ends::default();
        e.goes_to("http://192.0.2.10:8080/");
        let end = often(&mut e, 0, false);
        assert_eq!((end.often, end.again), (true, None));
        // Minutes apart too.
        assert_eq!(e.ended(REMEMBERED - 1, false).again, None);
        // What is ten minutes old is forgotten.
        let end = e.ended(2 * REMEMBERED, false);
        assert_eq!((end.often, end.again), (false, Some(AGAIN)));
    }

    #[test]
    fn the_apps_own_page_is_tried_every_minute() {
        let mut e = Ends::default();
        let end = often(&mut e, 0, true);
        assert_eq!((end.often, end.again), (true, Some(AGAIN_OWN)));
        assert_eq!(e.ended(AGAIN_OWN, true).again, Some(AGAIN_OWN));
    }

    #[test]
    fn the_person_or_another_engine_starts_with_a_clean_count() {
        let mut e = Ends::default();
        e.goes_to("http://192.0.2.10:8080/");
        assert!(often(&mut e, 0, false).often);
        e.clear();
        assert!(often(&mut e, 10, false).often);
        // The same page loaded again is no clean start.
        e.goes_to("http://192.0.2.10:8080/");
        assert!(e.ended(20, false).often);
        e.goes_to("http://192.0.2.11:8080/");
        assert!(!e.ended(30, false).often);
    }

    #[test]
    fn only_the_last_end_loads_the_page_again() {
        let mut e = Ends::default();
        let (a, b) = (e.ended(5, false), e.ended(5, false));
        assert!(!e.is_last(a.number) && e.is_last(b.number));
        e.clear();
        assert!(e.is_last(b.number));
    }

    #[test]
    fn what_is_said_in_place_of_a_page() {
        let said = |a: Away| a.says("Desk");
        assert_eq!(said(Away::Opening), ("Opening Desk".into(), vec![]));
        assert_eq!(said(Away::Picking).0, words::CHOOSE);
        assert_eq!(said(Away::Stuck).0, words::PAGE_STUCK);
        assert_eq!(said(Away::Unruled).1, [words::UNRULED_WHY]);
        let button = |a: Away| a.offers().is_some();
        assert!(button(Away::Unruled) && button(Away::Ended { often: true }));
        for by_itself in [
            Away::Opening,
            Away::Picking,
            Away::Stuck,
            Away::Ended { often: false },
        ] {
            assert!(!button(by_itself), "{by_itself:?}");
        }
        let often = said(Away::Ended { often: true });
        assert_eq!(often.0, said(Away::Ended { often: false }).0);
        assert_eq!(often.1, [words::ENDED_OFTEN]);
    }
}
