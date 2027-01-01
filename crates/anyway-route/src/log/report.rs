// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The parts of a report that come from the log's own files: its newest entries, how the last run
//! ended and what broke, each through [`Blank`].

use std::path::Path;

use anyway_route_core::line::Kind;
use anyway_route_core::read::{self, tail};

use super::blank::Blank;
use super::{crash, crash_file, entry, names};

/// So much of the log goes into a report.
pub const MOST: u64 = 1 << 20;
/// What begins an entry that sums up how things stood (the program says them).
pub const SUMMARY: &str = "the state now: ";

/// The newest entries, and what is to be known of them.
pub struct Entries {
    pub text: String,
    /// Older ones are left out.
    pub cut: bool,
    /// Lines that are no entries: cut short, or damaged.
    pub skipped: usize,
    /// When the last summary was made, as its entry says it.
    pub summed_up: Option<String>,
}

/// Of the newest `most` bytes.
pub fn entries(folder: &Path, stem: &str, blank: &mut Blank, most: u64) -> Entries {
    let n = names(folder, stem);
    let now = tail(&n.log, most).unwrap_or_default();
    let before = most.saturating_sub(now.len() as u64);
    let before = Some(before)
        .filter(|b| *b > 0)
        .and_then(|b| tail(&n.old, b).ok());
    let all = format!("{}{now}", before.unwrap_or_default());
    // The first line of a tail is rarely whole: it is no fault of the log's.
    let len = |f: &Path| {
        let of = read::open(f).and_then(|f| f.metadata());
        of.map_or(0, |m| m.len())
    };
    let whole = len(&n.log) + len(&n.old);
    let cut = usize::from(whole > all.len() as u64);
    let mut e = Entries {
        text: String::new(),
        cut: cut > 0,
        skipped: 0,
        summed_up: None,
    };
    for line in all.lines().skip(cut) {
        match entry::read(line) {
            Some(read) => {
                if read.text.starts_with(SUMMARY) {
                    e.summed_up = read.head.split(' ').nth(1).map(str::to_string);
                }
                e.text.push_str(&blank.entry(&read));
                e.text.push('\n');
            }
            None => e.skipped += 1,
        }
    }
    e
}

/// The notes of what broke. Of a panic's own words nobody knows what they name: they are
/// withheld, its place is not; and so is what a note of ours does not hold.
pub fn crashes(folder: &Path, stem: &str, blank: &mut Blank) -> Option<String> {
    let text = read::whole(&crash_file(folder, stem), crash::MOST).ok()?;
    let text = String::from_utf8_lossy(&text).into_owned();
    let mut out = String::new();
    for note in text.split("\n\n").filter(|n| !n.trim().is_empty()) {
        let mut lines = note.trim_start_matches('\n').lines();
        let head = lines.next().unwrap_or("");
        let is_ours = crash::is_head(head);
        let mut shown = vec![match is_ours {
            true => blank.net(head),
            false => blank.part(Kind::Other, head),
        }];
        shown.extend(lines.next().map(|l| blank.part(Kind::Other, l)));
        shown.extend(lines.map(|l| match is_ours && crash::is_of_a_trace(l) {
            true => blank.net(l),
            false => blank.part(Kind::Other, l),
        }));
        for line in shown {
            out.push_str(&line);
            out.push('\n');
        }
        out.push('\n');
    }
    Some(out)
}
