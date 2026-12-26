// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The mark: a small file that says which run this is and, once it ended, how. The next start
//! reads it. It says what is known and no more: a run without an end was ended from outside
//! (killed, out of memory, the power), and whether the computer was started since is told by its
//! boot ID, where the system has one.

use std::path::{Path, PathBuf};

use anyway_route_core::entry;
use anyway_route_core::ident::write_whole;
use anyway_route_core::line::{Kind, Level, Line, Mark as Private};

/// So many starts within [`LOOP_MS`] are a program that cannot run.
const LOOP_STARTS: usize = 5;
const LOOP_MS: u64 = 600_000;

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Stopped,
    /// By a second Ctrl-C, while it stopped.
    AtOnce,
    /// With an error, at its start or later.
    Error,
    Watchdog,
    /// A fault in the program, on its main thread.
    Panic,
}

const HOWS: [(How, &str); 5] = [
    (How::Stopped, "stopped"),
    (How::AtOnce, "at-once"),
    (How::Error, "error"),
    (How::Watchdog, "watchdog"),
    (How::Panic, "panic"),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    pub run: u32,
    pub version: String,
    pub pid: u32,
    /// None: not known on this system.
    pub boot: Option<String>,
    pub ended: Option<(How, Line)>,
    /// When the last runs started, this one last; unix milliseconds.
    pub starts: Vec<u64>,
    /// When this file was written.
    written_ms: u64,
}

impl Mark {
    fn text(&self) -> String {
        let starts: Vec<String> = self.starts.iter().map(u64::to_string).collect();
        let mut text = format!(
            "run {}\nversion {}\npid {}\nstarts {}\nwritten {}\n",
            self.run,
            self.version,
            self.pid,
            starts.join(" "),
            self.written_ms
        );
        if let Some(boot) = &self.boot {
            text.push_str(&format!("boot {boot}\n"));
        }
        if let Some((how, why)) = &self.ended {
            let how = HOWS.iter().find(|(h, _)| h == how).map_or("", |(_, w)| w);
            let marks = why.marks().iter();
            let marks: Vec<String> = marks
                .map(|m| format!("{}:{}-{}", m.kind.word(), m.start, m.end))
                .collect();
            text.push_str(&format!("ended {how} {}\t{}\n", marks.join(","), why));
        }
        text
    }

    /// None for a file that is not one, or was cut short.
    pub fn parse(text: &str) -> Option<Mark> {
        let field = |key: &str| {
            let line = text.lines().find_map(|l| l.strip_prefix(key));
            line.and_then(|l| l.strip_prefix(' '))
        };
        let ended = field("ended").and_then(|e| {
            let (how, why) = e.split_once('\t')?;
            let (how, marks) = how.split_once(' ')?;
            let how = HOWS.iter().find(|(_, w)| *w == how)?.0;
            let mark = |m: &str| {
                let (kind, range) = m.split_once(':')?;
                let (start, end) = range.split_once('-')?;
                Some(Private {
                    kind: Kind::ALL.into_iter().find(|k| k.word() == kind)?,
                    start: start.parse().ok()?,
                    end: end.parse().ok()?,
                })
            };
            let marks: Option<Vec<_>> = marks
                .split(',')
                .filter(|m| !m.is_empty())
                .map(mark)
                .collect();
            let line = marks.and_then(|m| Line::read(why, m));
            Some((how, line.unwrap_or_else(|| why.to_string().into())))
        });
        Some(Mark {
            run: field("run")?.parse().ok()?,
            version: field("version")?.to_string(),
            pid: field("pid")?.parse().ok()?,
            boot: field("boot").map(str::to_string),
            ended,
            starts: field("starts")?
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect(),
            written_ms: field("written")?.parse().ok()?,
        })
    }

    pub fn read(path: &Path) -> Option<Mark> {
        Mark::parse(&std::fs::read_to_string(path).ok()?)
    }
}

/// The mark's places: the state folder, which survives a restart of the computer, and the log's,
/// which may be in memory; often one.
pub struct Marks {
    places: Vec<PathBuf>,
    now: Mark,
    /// The run before, as it left its mark.
    before: Option<Mark>,
}

impl Marks {
    /// Reads what the run before left in `places` (the state folder's first), and writes this
    /// run's. `at_least`: the last run the log itself tells of.
    pub fn begin(
        places: Vec<PathBuf>,
        at_least: u32,
        version: &str,
        boot: Option<String>,
        now_ms: u64,
    ) -> Marks {
        let before = places.iter().filter_map(|p| Mark::read(p));
        let before = before.max_by_key(|m| m.run);
        let mut starts = before.as_ref().map_or(Vec::new(), |m| m.starts.clone());
        starts.push(now_ms);
        // The clock may have been set back since: the newest are kept, whatever they say.
        let old = starts.len().saturating_sub(LOOP_STARTS + 1);
        starts.drain(..old);
        let run = before.as_ref().map_or(0, |m| m.run).max(at_least);
        let mut marks = Marks {
            places,
            now: Mark {
                run: run.wrapping_add(1).max(1),
                version: version.to_string(),
                pid: std::process::id(),
                boot,
                ended: None,
                starts,
                written_ms: 0,
            },
            before,
        };
        marks.write(now_ms);
        marks
    }

    pub fn run(&self) -> u32 {
        self.now.run
    }

    /// The program was started again and again within minutes: how often.
    pub fn starts_in_a_row(&self) -> Option<usize> {
        let last = *self.now.starts.last()?;
        let near = |s: &&u64| last.abs_diff(**s) < LOOP_MS;
        let n = self.now.starts.iter().filter(near).count();
        (n >= LOOP_STARTS).then_some(n)
    }

    fn write(&mut self, now_ms: u64) {
        let looping = self.starts_in_a_row().is_some();
        for (n, place) in self.places.iter().enumerate() {
            // A disk that wears is spared while the program starts every few seconds.
            if looping && n + 1 < self.places.len() {
                let there = Mark::read(place).map(|m| m.written_ms);
                if there.is_some_and(|t| now_ms.abs_diff(t) < LOOP_MS) {
                    continue;
                }
            }
            self.now.written_ms = now_ms;
            let _ = write_whole(place, self.now.text().as_bytes());
        }
    }

    /// This run ends, and how; the first word stands.
    pub fn end(&mut self, how: How, why: Line, now_ms: u64) {
        if self.now.ended.is_none() {
            self.now.ended = Some((how, why));
            self.write(now_ms);
        }
    }

    /// What is known of how the run before ended.
    pub fn before(&self) -> Option<Line> {
        self.before
            .as_ref()
            .map(|b| b.told_by(self.now.boot.as_deref()))
    }
}

impl Mark {
    /// How this run ended, as a later start on `boot` tells it.
    pub fn told_by(&self, boot: Option<&str>) -> Line {
        let (run, version) = (self.run, &self.version);
        let version = anyway_route_core::line::Built(version);
        match &self.ended {
            Some((How::Stopped, _)) => {
                entry!(
                    Info,
                    Engine,
                    "the run before ({}, version {}) was stopped",
                    run,
                    version
                )
            }
            Some((How::AtOnce, _)) => entry!(
                Info,
                Engine,
                "the run before ({}, version {}) was stopped at once, by a second Ctrl-C",
                run,
                version
            ),
            Some((How::Error, why)) => entry!(
                Warn,
                Engine,
                "the run before ({}, version {}) ended with an error: {}",
                run,
                version,
                why
            ),
            Some((How::Watchdog, why)) => entry!(
                Error,
                Engine,
                "the run before ({}, version {}) was ended by its watchdog: {}",
                run,
                version,
                why
            ),
            Some((How::Panic, why)) => entry!(
                Error,
                Engine,
                "the run before ({}, version {}) ended with a fault in the program: {}",
                run,
                version,
                why
            ),
            None => {
                let again = self.boot.as_deref().zip(boot).map(|(was, is)| was != is);
                let (words, level) = match again {
                    Some(true) => ("the computer has been started since", Level::Info),
                    Some(false) => ("the computer has not been started since", Level::Warn),
                    None => (
                        "whether the computer was started since is not known",
                        Level::Warn,
                    ),
                };
                entry!(
                    Info,
                    Engine,
                    "the run before ({}, version {}) did not end in order; {}",
                    run,
                    version,
                    words
                )
                .at(level)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyway_route_core::line::name;

    fn folder(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("anyway-mark-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn each_end_is_told_by_the_next_start() {
        let d = folder("ends");
        let at = vec![d.join("patch.mark")];
        let begin = |boot: Option<&str>, now| {
            Marks::begin(at.clone(), 0, "9.9", boot.map(str::to_string), now)
        };
        let minutes = |n: u64| 1_000_000_000 + n * 3_600_000;
        let mut m = begin(Some("a"), minutes(0));
        assert_eq!((m.run(), m.before()), (1, None));
        m.end(How::Stopped, "".into(), minutes(0));
        // The first word stands.
        m.end(How::Panic, "x".into(), minutes(0));
        let tell = |m: &Marks| {
            let l = m.before().unwrap();
            (l.level, l.to_string())
        };
        let mut m = begin(Some("a"), minutes(1));
        assert_eq!(
            tell(&m),
            (
                Level::Info,
                "the run before (1, version 9.9) was stopped".into()
            )
        );
        let why = entry!(Error, Engine, "cannot listen on {}", name("Desk"));
        m.end(How::Error, why, minutes(1));
        let m = begin(Some("a"), minutes(2));
        let line = m.before().unwrap();
        assert!(line.ends_with("ended with an error: cannot listen on Desk"));
        assert_eq!(line.marks()[0].kind, Kind::Name);
        // Killed: run 3 has no end.
        let m = begin(Some("a"), minutes(3));
        assert_eq!(m.run(), 4);
        let (level, text) = tell(&m);
        assert_eq!(level, Level::Warn);
        assert!(text.ends_with("did not end in order; the computer has not been started since"));
        let (level, text) = tell(&begin(Some("b"), minutes(4)));
        assert_eq!(level, Level::Info);
        assert!(text.ends_with("the computer has been started since"));
        let (level, text) = tell(&begin(None, minutes(5)));
        assert_eq!(level, Level::Warn);
        assert!(text.ends_with("is not known"));
        for (how, words) in [
            (How::Watchdog, "watchdog: hung"),
            (How::Panic, "program: hung"),
        ] {
            begin(None, minutes(6)).end(how, "hung".into(), minutes(6));
            let (level, text) = tell(&begin(None, minutes(6)));
            assert!(level == Level::Error && text.ends_with(words), "{text}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn started_again_and_again_the_state_folder_is_written_seldom() {
        let d = folder("loop");
        let (state, log) = (d.join("state.mark"), d.join("log.mark"));
        let at = vec![state.clone(), log.clone()];
        let mut writes = 0;
        let mut last = None;
        for n in 0..300u64 {
            let m = Marks::begin(at.clone(), 0, "9.9", None, 5_000_000 + n * 2_000);
            assert_eq!(m.run(), n as u32 + 1, "each run has its number");
            assert_eq!(m.starts_in_a_row().is_some(), n >= 4);
            let text = std::fs::read_to_string(&state).unwrap();
            writes += u32::from(last.as_ref() != Some(&text));
            last = Some(text);
        }
        assert!(writes <= 6, "{writes}");
        assert_eq!(Mark::read(&log).unwrap().run, 300);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_mark_cut_short_is_none() {
        let m = Marks::begin(Vec::new(), 7, "9.9", None, 1);
        assert_eq!(m.run(), 8, "after the last run the log tells of");
        let text = m.now.text();
        assert_eq!(Mark::parse(&text), Some(m.now.clone()));
        assert_eq!(Mark::parse(&text[..text.len() / 2]), None);
        assert_eq!(Mark::parse("\0\0\0"), None);
    }
}
