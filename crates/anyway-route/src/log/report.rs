// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The parts of a report that come from the log's own files: its newest entries, how the last run
//! ended and what broke, each through [`Blank`].

use std::path::Path;

use anyway_route_core::line::Kind;

use super::blank::Blank;
use super::mark::Mark;
use super::{crash_file, entry, mark_file, names, tail};

/// So much of the log goes into a report.
const MOST: u64 = 1 << 20;
/// What begins an entry that sums up how things stood (the program says them).
pub const SUMMARY: &str = "the state now: ";

/// The newest entries, and what is to be known of them.
pub struct Entries {
    pub text: String,
    /// Lines that are no entries: cut short, or damaged.
    pub skipped: usize,
    /// When the last summary was made, as its entry says it.
    pub summed_up: Option<String>,
}

pub fn entries(folder: &Path, stem: &str, blank: &mut Blank) -> Entries {
    let n = names(folder, stem);
    let now = tail(&n.log, MOST).unwrap_or_default();
    let before = MOST.saturating_sub(now.len() as u64);
    let before = Some(before)
        .filter(|b| *b > 0)
        .and_then(|b| tail(&n.old, b));
    let all = format!("{}{now}", before.unwrap_or_default());
    // The first line of a tail is rarely whole: it is no fault of the log's.
    let whole = std::fs::metadata(&n.log).map_or(0, |m| m.len())
        + std::fs::metadata(&n.old).map_or(0, |m| m.len());
    let cut = usize::from(whole > all.len() as u64);
    let mut e = Entries {
        text: String::new(),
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

/// The mark: which run, and how it ended or that it runs. `folders`: where it may lie.
pub fn mark(folders: &[&Path], stem: &str) -> Option<Mark> {
    let marks = folders
        .iter()
        .filter_map(|f| Mark::read(&mark_file(f, stem)));
    marks.max_by_key(|m| m.run)
}

/// The notes of what broke. Of a panic's own words nobody knows what they name: they are
/// withheld, its place is not.
pub fn crashes(folder: &Path, stem: &str, blank: &mut Blank) -> Option<String> {
    let text = std::fs::read(crash_file(folder, stem)).ok()?;
    let text = String::from_utf8_lossy(&text).into_owned();
    let mut out = String::new();
    for note in text.split("\n\n").filter(|n| !n.trim().is_empty()) {
        let mut lines = note.trim_start_matches('\n').lines();
        let head = lines.next().unwrap_or("");
        out.push_str(&blank.net(head));
        out.push('\n');
        if let Some(message) = lines.next() {
            out.push_str(&blank.part(Kind::Other, message));
            out.push('\n');
        }
        for line in lines {
            out.push_str(&blank.net(line));
            out.push('\n');
        }
        out.push('\n');
    }
    Some(out)
}
