// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Links on an engine's page that lead out of it, to the person's browser: which open, which are
//! asked about first, and which go nowhere. An engine's page is a stranger's: it may be made to
//! look like one of ours, or press its own links.
//!
//! - **The project's own places** open at once, when a person pressed for certain.
//! - **Any other** web address is shown whole and asked about, one at a time; what comes meanwhile
//!   is dropped. Where a press is not certain it is always asked, at most every
//!   [`UNSURE_EVERY`].
//! - **What cannot be shown for what it is** goes nowhere: a name or a password before the host,
//!   more than [`LONGEST`] bytes, no web address.
//!
//! An address is given as a URL parser writes it (WHATWG: `Url::as_str`, `URL.href`): lower case
//! scheme and host, no `..`, nothing but ASCII. One that is not so goes nowhere, or is asked
//! about. No clock here: the time is given, in ms.

use crate::words;

/// The longest address handed on, so that it can be shown in full.
pub const LONGEST: usize = 1_000;
/// What is under these opens unasked.
const OURS: [&str; 2] = ["https://anyway.audio/", "https://github.com/Anyway-Audio/"];
/// The least time between two addresses opened: a page cannot open a hundred.
pub const OPEN_EVERY: u64 = 1_000;
/// The least time between two questions nobody may have brought about by a press.
pub const UNSURE_EVERY: u64 = 60_000;
/// The characters of an address in one line of a question.
const LINE: usize = 64;

/// What becomes of a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// To the browser.
    Open,
    /// First this; then [`Links::answered`].
    Ask(Question),
    Nowhere,
}

/// A question with two answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub ask: String,
    /// Under it: the address, whole.
    pub about: String,
    pub yes: &'static str,
    pub no: &'static str,
}

/// The links of one window.
#[derive(Debug, Default)]
pub struct Links {
    asking: bool,
    /// When it was last asked without a press for certain.
    unsure: Option<u64>,
    opened: Option<u64>,
}

impl Links {
    /// A link leads to `address` at `now`; `pressed`: by the person, for certain.
    pub fn pressed(&mut self, now: u64, address: &str, pressed: bool) -> Link {
        let Some(host) = host(address) else {
            return Link::Nowhere;
        };
        if pressed && ours(address) {
            return if self.opens(now) {
                Link::Open
            } else {
                Link::Nowhere
            };
        }
        let soon = |last: Option<u64>| last.is_some_and(|t| now.saturating_sub(t) < UNSURE_EVERY);
        if self.asking || !pressed && soon(self.unsure) {
            return Link::Nowhere;
        }
        if !pressed {
            self.unsure = Some(now);
        }
        self.asking = true;
        Link::Ask(Question {
            ask: words::out(host),
            about: format!("{}\n\n{}", words::OUT_WHY, in_lines(address)),
            yes: words::OUT_YES,
            no: words::OUT_NO,
        })
    }

    /// The question was answered, or went away unanswered (`yes` false): whether the address asked
    /// about opens.
    pub fn answered(&mut self, now: u64, yes: bool) -> bool {
        self.asking = false;
        yes && self.opens(now)
    }

    /// Whether an address may open at `now`, which then counts as opened: for one the person chose
    /// in a menu too.
    pub fn opens(&mut self, now: u64) -> bool {
        let soon = |t: u64| now.saturating_sub(t) < OPEN_EVERY;
        if self.opened.is_some_and(soon) {
            return false;
        }
        self.opened = Some(now);
        true
    }
}

/// The parts of a web address: its host and port, and what follows. None for what is no web
/// address, or not written as a parser does.
fn parts(address: &str) -> Option<(&str, &str)> {
    let rest = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"))?;
    let plain = address.len() <= LONGEST && address.bytes().all(|b| b.is_ascii_graphic());
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    plain.then(|| rest.split_at(end))
}

/// The host of a web address that can be shown for what it is.
pub fn host(address: &str) -> Option<&str> {
    let (at, _) = parts(address)?;
    let (host, port) = match at.rsplit_once(':') {
        Some((host, port)) if !port.ends_with(']') => (host, Some(port)),
        _ => (at, None),
    };
    let letters = |c: char| c.is_ascii_alphanumeric() || "-._~".contains(c);
    let ok = match host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        Some(v6) => v6.parse::<std::net::Ipv6Addr>().is_ok(),
        None => !host.is_empty() && host.chars().all(letters),
    };
    let port = port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p != 0));
    (ok && port).then_some(host)
}

/// Whether `address` is one of the project's own places.
fn ours(address: &str) -> bool {
    let Some((_, rest)) = parts(address) else {
        return false;
    };
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    // A parser leaves none of these; if one is there, it is not known where it leads.
    let turns = |s: &str| {
        matches!(
            s.to_ascii_lowercase().replace("%2e", ".").as_str(),
            "." | ".."
        )
    };
    let straight = !path.contains('\\') && !path.split('/').any(turns);
    straight && OURS.iter().any(|o| address.starts_with(o))
}

/// `address` in lines a dialog has room for, nothing left out.
fn in_lines(address: &str) -> String {
    let all: Vec<char> = address.chars().collect();
    let lines: Vec<String> = all.chunks(LINE).map(|l| l.iter().collect()).collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const OURS_ONE: &str = "https://github.com/Anyway-Audio/anyway-route";
    const OTHER: &str = "https://example.com/";

    fn asked(link: Link) -> Question {
        match link {
            Link::Ask(q) => q,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn only_the_projects_own_places_open_unasked() {
        for s in [
            "https://anyway.audio/",
            "https://anyway.audio/route?x=1#y",
            "https://anyway.audio/?x=../y",
            OURS_ONE,
        ] {
            assert_eq!(Links::default().pressed(0, s, true), Link::Open, "{s}");
            // Not by itself.
            asked(Links::default().pressed(0, s, false));
        }
        for s in [
            "http://anyway.audio/",
            "https://anyway.audio",
            "https://anyway.audio.example.com/",
            "https://anyway.audio:8443/",
            "https://x.anyway.audio/",
            "https://github.com/",
            "https://github.com/Anyway-Audio",
            "https://github.com/Anyway-Audio-x/y",
            "https://github.com/Anyway-Audio/../else/x",
            "https://github.com/Anyway-Audio/%2e%2E/else/x",
            "https://github.com/Anyway-Audio/.%2e/else/x",
            "https://github.com/Anyway-Audio\\..\\else/x",
            "https://github.com/Anyway-Audio/x\\..\\..\\else",
            "http://192.0.2.10:8080/",
            "http://[2001:db8::1]:8080/x",
            OTHER,
        ] {
            asked(Links::default().pressed(0, s, true));
        }
    }

    #[test]
    fn what_cannot_be_shown_for_what_it_is_goes_nowhere() {
        let long = |n: usize| format!("{OTHER}{}", "a".repeat(n - OTHER.len()));
        asked(Links::default().pressed(0, &long(LONGEST), true));
        for s in [
            "",
            "http://192.0.2.10:8080@example.com/",
            "https://anyway.audio:x@example.com/",
            "https://anyway.audio@example.com/",
            "https://",
            "https:///x",
            "https://x:0/",
            "https://x:70000/",
            "https://[x]/",
            "https://a b/",
            "https://ex\u{430}mple.com/",
            "https://example.com/\u{202e}",
            "https://example.com/\nx",
            "HTTPS://anyway.audio/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,x",
            "blob:http://192.0.2.10:8080/1",
            "mailto:a@example.com",
            "ms-settings:x",
            "//example.com/",
            &long(LONGEST + 1),
        ] {
            assert_eq!(Links::default().pressed(0, s, true), Link::Nowhere, "{s:?}");
        }
    }

    #[test]
    fn the_question_says_the_host_and_the_whole_address() {
        let long = format!("{OTHER}{}", "x".repeat(200));
        let q = asked(Links::default().pressed(0, &long, true));
        assert_eq!(q.ask, "Open example.com in the browser?");
        let (why, address) = q.about.split_once("\n\n").unwrap();
        assert_eq!(why, words::OUT_WHY);
        assert_eq!(address.replace('\n', ""), long);
        assert!(address.lines().all(|l| l.len() <= LINE));
        assert_eq!(host("http://[2001:db8::1]:8080/"), Some("[2001:db8::1]"));
    }

    #[test]
    fn one_question_at_a_time_and_seldom_without_a_press() {
        let mut l = Links::default();
        asked(l.pressed(0, OTHER, true));
        assert_eq!(l.pressed(10, OTHER, true), Link::Nowhere, "one is open");
        assert!(!l.answered(20, false));
        asked(l.pressed(30, OTHER, false));
        assert!(l.answered(40, true));
        assert_eq!(l.pressed(50, OTHER, false), Link::Nowhere);
        // A press is heard all the same.
        asked(l.pressed(60, OTHER, true));
        assert!(!l.answered(70, false));
        asked(l.pressed(30 + UNSURE_EVERY, OTHER, false));
    }

    #[test]
    fn no_page_opens_a_hundred() {
        let mut l = Links::default();
        let open = |l: &mut Links, t| l.pressed(t, OURS_ONE, true) == Link::Open;
        let opened = (0..100).filter(|n| open(&mut l, n * 20)).count();
        assert_eq!(opened, 2);
        assert!(!l.opens(1_999));
        assert!(l.opens(2_000));
    }
}
