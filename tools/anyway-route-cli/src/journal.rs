// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The program's log ([`anyway_route::log`]) as `anyway-route run` keeps it: one, opened before
//! anything runs, which every engine started in it, the watchdog and the panic hook write to.

use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use anyway_route::core::entry;
use anyway_route::core::line::{Built, Line, Sink};
use anyway_route::log::mark::How;
use anyway_route::log::{Log, Options, Time};

use crate::output::{self, To};

static LOG: OnceLock<Log> = OnceLock::new();

/// How long the program waits for its last entries as it ends.
const LAST: Duration = Duration::from_secs(1);

/// The system's clocks.
struct Clocks(Instant);

impl Time for Clocks {
    fn now(&self) -> (u64, u64) {
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let unix_ms = unix.map_or(0, |d| d.as_millis() as u64);
        (self.0.elapsed().as_millis() as u64, unix_ms)
    }

    #[cfg(target_os = "linux")]
    fn slept_ms(&self) -> Option<u64> {
        let read = |clock| {
            let mut t = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            // SAFETY: clock_gettime writes the one structure given.
            let done = unsafe { libc::clock_gettime(clock, &mut t) } == 0;
            // 32 bits on some systems.
            #[allow(clippy::unnecessary_cast)]
            done.then(|| t.tv_sec as i64 * 1000 + t.tv_nsec as i64 / 1_000_000)
        };
        // One goes on while the computer sleeps, the other does not.
        let apart = read(libc::CLOCK_BOOTTIME)? - read(libc::CLOCK_MONOTONIC)?;
        u64::try_from(apart).ok()
    }

    #[cfg(target_os = "linux")]
    fn synced(&self) -> Option<bool> {
        // SAFETY: with `modes` 0 adjtimex only reads, into the one structure given.
        let status = unsafe {
            let mut t: libc::timex = std::mem::zeroed();
            (libc::adjtimex(&mut t) >= 0).then_some(t.status)
        };
        status.map(|s| s & libc::STA_UNSYNC == 0)
    }

    fn sleep_stops_it(&self) -> bool {
        !cfg!(windows)
    }
}

/// Opens it: `folder` where its files go, `state` where the mark goes, `stem` their name. Returns
/// what stands in the way of the file, if anything does.
pub fn open(folder: Option<&Path>, state: Option<&Path>, stem: &str, small: bool) -> Option<Line> {
    let (log, trouble) = Log::open(Options {
        folder: folder.map(Path::to_path_buf),
        state: state.map(Path::to_path_buf),
        stem: stem.to_string(),
        small,
        version: env!("CARGO_PKG_VERSION"),
        // Windows counts no start after "shut down" with fast startup on, so there it is not known.
        boot: anyway_route::boot::id().filter(|_| !cfg!(windows)),
        time: Arc::new(Clocks(Instant::now())),
        panics: |line| output::last(format!("anyway-route: {line}")),
    });
    log.start(options(std::env::args().skip(1)));
    let _ = LOG.set(log);
    trouble
}

/// Where the history of an engine that starts now goes too.
pub fn sink() -> Option<Arc<dyn Sink>> {
    let log = LOG.get()?;
    log.engine_starts();
    Some(Arc::new(log.clone()))
}

pub fn log() -> Option<&'static Log> {
    LOG.get()
}

/// Whether a file keeps what is said.
pub fn is_written() -> bool {
    LOG.get().is_some_and(Log::is_written)
}

/// A line of the program's own that is in no engine's history: printed, and kept.
pub fn tell(line: Line) {
    output::line(To::Out, line.to_string());
    note(line);
}

/// A line for the log alone.
pub fn note(line: Line) {
    if let Some(log) = LOG.get() {
        log.start(line);
    }
}

/// What the panic that ends the program said.
pub fn last_panic() -> Line {
    LOG.get().map_or("".into(), Log::last_panic)
}

/// The run ends; the mark says how.
pub fn end(how: How, why: Line, most: Duration) {
    if let Some(log) = LOG.get() {
        log.end(how, why, most);
    }
}

/// [`end`], with the time an orderly end has.
pub fn end_in_order(how: How, why: Line) {
    end(how, why, LAST);
}

/// The options given: a value only where it is a number or one of a few words, since the others
/// may name somebody.
fn options(given: impl Iterator<Item = String>) -> Line {
    const WORDS: [&str; 11] = [
        "auto", "never", "all", "sap", "device", "virtual", "null", "ordinary", "small", "true",
        "false",
    ];
    let safe = |v: &str| v.bytes().all(|b| b.is_ascii_digit()) || WORDS.contains(&v);
    let mut shown = Vec::new();
    for arg in given {
        let (name, value) = match arg.split_once('=') {
            Some((name, value)) if arg.starts_with("--") => (Some(name), Some(value)),
            _ if arg.starts_with("--") => (Some(arg.as_str()), None),
            _ => (None, Some(arg.as_str())),
        };
        shown.extend(name.map(str::to_string));
        if let Some(value) = value.filter(|_| !shown.is_empty()) {
            shown.push(if safe(value) { value } else { "(given)" }.to_string());
        }
    }
    let shown = if shown.is_empty() {
        "none".to_string()
    } else {
        shown.join(" ")
    };
    entry!(Info, Engine, "options: {}", Built(shown))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_the_options_only_what_names_nobody_is_kept() {
        let given = "run --profile small --port 65000 --name Anna's --patch=/home/anna/a.toml \
                     --nmos --allow-page http://desk.local";
        let line = options(given.split_whitespace().map(str::to_string));
        assert_eq!(
            line,
            "options: --profile small --port 65000 --name (given) --patch (given) --nmos --allow-page (given)"
        );
        assert_eq!(options(["run".to_string()].into_iter()), "options: none");
    }
}
