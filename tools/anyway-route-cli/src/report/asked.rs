// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The report a controller asks the running engine for (AES70 GetReport): that of the command line,
//! with how things stand from the engine itself, and bounded. It is made on a thread of its own, one at
//! a time, and kept a short while for those who ask for it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use anyway_route::core::core::{lock, Core, Shared};
use anyway_route::core::history::rfc3339;
use anyway_route::core::report::{
    OcaLongBlob, Refused, ReportCodeEntry, ReportEntry, Reports, FORMAT,
};
use anyway_route::log::blank::Blank;

use super::{folder, parts, Place};
use crate::args::Storage;

/// The most bytes of the text: 64 engines' make a file of 16 MiB.
const MOST: usize = 256 << 10;
/// Of a small device's.
const MOST_SMALL: usize = 64 << 10;
/// The log has this part of it at least.
const LOG_PART: usize = 2;
/// The most bytes of the codes' values.
const MOST_CODES: usize = 64 << 10;
/// A report is given for so long; asked for later, a new one is made.
const KEPT: Duration = Duration::from_secs(20);

enum Desk {
    Empty,
    Making,
    Made(ReportEntry),
}

fn open(desk: &Mutex<Desk>) -> MutexGuard<'_, Desk> {
    desk.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whatever becomes of the thread, the next one who asks has a new report made.
struct Clears(Arc<Mutex<Desk>>);

impl Drop for Clears {
    fn drop(&mut self) {
        *open(&self.0) = Desk::Empty;
    }
}

/// What answers GetReport for the engine of `core`, whose files are at `storage`.
pub fn reports(core: &Shared, storage: &Storage, small: bool) -> Reports {
    let patch = storage.patch.clone();
    let log = storage.log.as_deref().unwrap_or(&patch);
    let place = Arc::new(Place {
        log: folder(log).to_path_buf(),
        patch,
    });
    let most = if small { MOST_SMALL } else { MOST };
    // Not the core itself: it holds this.
    let core = Arc::downgrade(core);
    given_by(KEPT, move || asked(&place, &core, most))
}

fn given_by(
    kept: Duration,
    make: impl Fn() -> Option<ReportEntry> + Clone + Send + Sync + 'static,
) -> Reports {
    let desk = Arc::new(Mutex::new(Desk::Empty));
    Arc::new(move || {
        let mut now = open(&desk);
        match &*now {
            Desk::Made(report) => return Ok(report.clone()),
            Desk::Making => return Err(Refused::NotYet),
            Desk::Empty => *now = Desk::Making,
        }
        drop(now);
        let clears = Clears(desk.clone());
        let make = make.clone();
        let thread = std::thread::Builder::new()
            .name("report".into())
            .stack_size(512 << 10)
            .spawn(move || {
                if let Some(report) = make() {
                    *open(&clears.0) = Desk::Made(report);
                    std::thread::sleep(kept);
                }
            });
        thread.map_err(|_| Refused::Failed)?;
        Err(Refused::NotYet)
    })
}

fn asked(place: &Place, core: &Weak<Mutex<Core>>, most: usize) -> Option<ReportEntry> {
    let shared = core.upgrade()?;
    let (standing, name) = {
        let core = lock(&shared);
        let lines = crate::summary::lines(&core);
        let lines: Vec<_> = lines.into_iter().map(|(_, l)| l).collect();
        (lines, core.patch().name.clone())
    };
    drop(shared);
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = rfc3339(unix.map_or(0, |d| d.as_millis() as u64));
    let computer = crate::names::host_name();
    Some(entry(
        place,
        &now,
        computer.as_deref(),
        &name,
        &standing,
        most,
    ))
}

/// The answer, its text of at most `most` bytes: of the log the newest entries, and of the rest the
/// beginning.
pub(super) fn entry(
    place: &Place,
    now: &str,
    computer: Option<&str>,
    name: &str,
    standing: &[anyway_route::core::line::Line],
    most: usize,
) -> ReportEntry {
    const LEFT_OUT: &str = "\n(the rest is left out)\n\n== Log, the newest entries\n";
    let mut blank = Blank::new(false, computer);
    let (mut text, log) = parts(place, now, &mut blank, most as u64, Some(standing));
    let mut cut = log.cut;
    let clean = |t: String| t.replace(|c: char| c.is_control() && c != '\n', "\u{FFFD}");
    text = clean(text);
    let entries = clean(log.text);
    let room = most - entries.len().min(most / LOG_PART);
    if text.len() > room {
        let to = text.floor_char_boundary(room - LEFT_OUT.len());
        text.truncate(text[..to].rfind('\n').unwrap_or(to));
        text.push_str(LEFT_OUT);
        cut = true;
    }
    let mut newest = entries.as_str();
    let over = newest.len().saturating_sub(most - text.len());
    if over > 0 {
        // From the next whole entry on.
        let from = entries.as_bytes()[over - 1..]
            .iter()
            .position(|b| *b == b'\n');
        newest = from.map_or("", |n| &entries[over + n..]);
        cut = true;
    }
    text.push_str(newest);
    ReportEntry {
        format: FORMAT,
        cut,
        text: OcaLongBlob(text.into_bytes()),
        codes: codes(&blank, name),
    }
}

/// What the codes stand for, of those kinds that AES70 shows anyway: names, addresses and device IDs.
/// The computer's name only where it is the device's name too, and then as that is written, so that
/// another engine's report has the same.
fn codes(blank: &Blank, name: &str) -> Vec<ReportCodeEntry> {
    let mut room = MOST_CODES;
    let shown = blank.given().iter().filter_map(|(code, value)| {
        let kind = code.rsplit('-').nth(1)?;
        let value = match blank.is_own(value) {
            true if blank.is_own(name) => name,
            true => return None,
            false => value,
        };
        matches!(kind, "name" | "addr" | "id").then(|| ReportCodeEntry {
            code: code.clone(),
            value: value.to_string(),
        })
    });
    let fits = shown.take_while(|c| {
        let size = c.code.len() + c.value.len() + 4;
        let fits = size <= room;
        room = room.saturating_sub(size);
        fits
    });
    fits.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_report_is_made_once_for_all_who_ask_and_anew_later() {
        let made = Arc::new(AtomicUsize::new(0));
        let count = made.clone();
        let asks = given_by(Duration::from_millis(300), move || {
            // The first fails: that is no reason to refuse the next.
            (count.fetch_add(1, Ordering::SeqCst) > 0).then(ReportEntry::default)
        });
        let until = |good: &dyn Fn() -> bool| {
            (0..500).any(|_| {
                std::thread::sleep(Duration::from_millis(5));
                good()
            })
        };
        assert_eq!(asks(), Err(Refused::NotYet));
        assert!(until(&|| asks().is_ok()));
        assert!(asks().is_ok());
        assert_eq!(made.load(Ordering::SeqCst), 2, "one thread for all");
        assert!(until(&|| asks().is_err()), "it is not kept for ever");
        assert!(until(&|| asks().is_ok()));
        assert_eq!(made.load(Ordering::SeqCst), 3);
    }
}
