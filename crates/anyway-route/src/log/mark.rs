// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! The mark: a small file that says which run this is and, once it ended, how. The next start
//! reads it. It says what is known and no more: a run without an end was ended from outside
//! (killed, out of memory, the power), and whether the computer was started since is told by its
//! boot ID, where the system has one.

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

use anyway_route_core::entry;
use anyway_route_core::ident::write_whole;
use anyway_route_core::line::{Level, Line};
use anyway_route_core::read;

use super::entry::{ranges, read_ranges};
use super::mark_file;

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

/// A mark is no longer than this.
const MOST: u64 = 64 << 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    pub run: u32,
    pub version: String,
    pub pid: u32,
    /// None: not known on this system.
    pub boot: Option<String>,
    pub ended: Option<(How, Line)>,
    /// When the last runs started that did not end in order, and this one last; unix
    /// milliseconds.
    pub starts: Vec<u64>,
    /// When this file was written.
    written_ms: u64,
    /// Written in a restart loop: runs after this one may have left nothing here.
    more_may_follow: bool,
    /// Whose it is: the state folder. Several engines may share a folder of logs.
    of: String,
}

impl Mark {
    fn text(&self) -> String {
        let starts: Vec<String> = self.starts.iter().map(u64::to_string).collect();
        let mut text = format!(
            "run {}\nversion {}\npid {}\nstarts {}\nwritten {}\nof {}\n",
            self.run,
            self.version,
            self.pid,
            starts.join(" "),
            self.written_ms,
            self.of,
        );
        if let Some(boot) = &self.boot {
            text.push_str(&format!("boot {boot}\n"));
        }
        if self.more_may_follow {
            text.push_str("more may follow\n");
        }
        if let Some((how, why)) = &self.ended {
            let how = HOWS.iter().find(|(h, _)| h == how).map_or("", |(_, w)| w);
            text.push_str(&format!("ended {how} {}\t{why}\n", ranges(why.marks())));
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
            let line = read_ranges(marks).and_then(|m| Line::read(why, m));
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
            more_may_follow: field("more").is_some(),
            of: field("of")?.to_string(),
        })
    }

    fn read(path: &Path) -> Option<Mark> {
        let text = read::whole(path, MOST).ok()?;
        Mark::parse(&String::from_utf8_lossy(&text))
    }

    /// The mark of the engine whose state folder this is: there, or beside its log. Of the same
    /// run the one that says more.
    pub fn newest(state: &Path, beside: Option<&Path>, stem: &str) -> Option<Mark> {
        let of = whose(state);
        let beside = beside.and_then(|f| Mark::read(&mark_file(f, stem)));
        let beside = beside.filter(|m| m.of == of);
        let all = Mark::read(&mark_file(state, stem))
            .into_iter()
            .chain(beside);
        all.max_by_key(|m| (m.run, !m.more_may_follow))
    }

    /// It was told to end.
    fn in_order(&self) -> bool {
        matches!(self.ended, Some((How::Stopped | How::AtOnce, _)))
    }
}

/// Writes a whole file and waits for no disk.
fn put(file: &Path, text: &str) -> std::io::Result<()> {
    let mut part = file.as_os_str().to_owned();
    part.push(".new");
    std::fs::write(&part, text)?;
    std::fs::rename(&part, file)
}

/// How a mark names its state folder: the same however the folder was given.
fn whose(state: &Path) -> String {
    let state = match state.as_os_str().is_empty() {
        true => Path::new("."),
        false => state,
    };
    let whole = std::fs::canonicalize(state).or_else(|_| std::path::absolute(state));
    let whole = whole.unwrap_or(state.to_path_buf());
    whole.to_string_lossy().replace(char::is_control, "?")
}

/// This run's mark, and its places: the state folder, which survives a restart of the computer,
/// and the log's, which may be in memory.
pub struct Marks {
    state: PathBuf,
    beside: Option<PathBuf>,
    now: Mark,
    /// The run before, as it left its mark.
    before: Option<Mark>,
    /// One of several starts in a row, and has not run for [`LOOP_MS`] yet.
    loops: bool,
    /// The last run the log itself tells of.
    at_least: u32,
    /// The files are being written.
    writing: Option<JoinHandle<()>>,
}

impl Marks {
    /// Reads what the run before left. `beside`: the log's folder, if it is another and this run
    /// alone writes there. `at_least`: the last run the log itself tells of. Nothing is written
    /// before [`Marks::write`].
    pub fn begin(
        state: &Path,
        beside: Option<&Path>,
        stem: &str,
        at_least: u32,
        version: &str,
        boot: Option<String>,
        now_ms: u64,
    ) -> Marks {
        let beside = beside.filter(|b| whose(b) != whose(state));
        let before = Mark::newest(state, beside, stem);
        // One that was told to end, or that the computer's start cut off, is no part of a loop.
        let looped = before.as_ref().filter(|m| {
            let again = m.boot.as_ref().zip(boot.as_ref());
            !m.in_order() && again.is_none_or(|(was, is)| was == is)
        });
        let mut starts = looped.map_or(Vec::new(), |m| m.starts.clone());
        starts.push(now_ms);
        // The clock may have been set back since: the newest are kept, whatever they say.
        let old = starts.len().saturating_sub(LOOP_STARTS + 1);
        starts.drain(..old);
        let run = before.as_ref().map_or(0, |m| m.run).max(at_least);
        let mut marks = Marks {
            state: mark_file(state, stem),
            beside: beside.map(|b| mark_file(b, stem)),
            now: Mark {
                run: run.wrapping_add(1).max(1),
                version: version.to_string(),
                pid: std::process::id(),
                boot,
                starts,
                of: whose(state),
                ..Mark::default()
            },
            before,
            loops: false,
            at_least,
            writing: None,
        };
        marks.loops = marks.starts_in_a_row().is_some();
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

    /// Writes the files, on a thread of its own: the disk is made to keep them, and the log's
    /// entries do not wait for that.
    pub fn write(&mut self, now_ms: u64) {
        self.finish();
        self.now.written_ms = now_ms;
        // A disk that wears is spared while the program starts every few seconds, as long as the
        // log's folder has each mark and the one there says that it may not be the last.
        self.now.more_may_follow = self.loops && self.beside.is_some() && !self.now.in_order();
        let spared = self.now.more_may_follow
            && Mark::read(&self.state)
                .is_some_and(|m| m.more_may_follow && now_ms.abs_diff(m.written_ms) < LOOP_MS);
        let mut files = Vec::new();
        if !spared {
            files.push((self.state.clone(), self.now.text()));
        }
        if let Some(beside) = &self.beside {
            self.now.more_may_follow = false;
            files.push((beside.clone(), self.now.text()));
        }
        let thread = std::thread::Builder::new().name("route-mark".into());
        let ends = self.now.ended.is_some();
        let writes = thread.spawn(move || {
            // The program may be gone before a slow disk keeps it: what the next start reads
            // comes first, what a power cut could take after.
            for (file, text) in files.iter().filter(|_| ends) {
                let _ = put(file, text);
            }
            for (file, text) in files {
                let _ = write_whole(&file, text.as_bytes());
            }
        });
        self.writing = writes.ok();
    }

    /// Waits until the files are written.
    fn finish(&mut self) {
        if let Some(writing) = self.writing.take() {
            let _ = writing.join();
        }
    }

    /// The run goes on, for `since_ms` now: once that is long enough it is no loop, and the state
    /// folder has its mark.
    pub fn goes_on(&mut self, since_ms: u64, now_ms: u64) {
        if self.loops && since_ms >= LOOP_MS {
            self.loops = false;
            self.write(now_ms);
        }
    }

    /// This run ends, and how: written as this returns.
    pub fn end(&mut self, how: How, why: Line, now_ms: u64) {
        self.now.ended = Some((how, why));
        self.write(now_ms);
        self.finish();
    }

    /// What is known of how the run before ended.
    pub fn before(&self) -> Option<Line> {
        let before = self.before.as_ref()?;
        let line = before.told_by(self.now.boot.as_deref());
        // One killed before its mark was written, or that may write none.
        Some(match self.at_least > before.run {
            true => line.followed_by(entry!(
                Info,
                Engine,
                "; the log tells of run {} since, and no mark here says how that one ended",
                self.at_least
            )),
            false => line,
        })
    }
}

impl Mark {
    /// How this run ended, as a later start on `boot` tells it.
    pub fn told_by(&self, boot: Option<&str>) -> Line {
        let (run, version) = (self.run, &self.version);
        let version = anyway_route_core::line::Built(version);
        if self.more_may_follow {
            return entry!(
                Warn,
                Engine,
                "the program was started again and again (run {}, version {}, and maybe more); how the last of these runs ended is not known",
                run,
                version
            );
        }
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
    use anyway_route_core::line::{name, Kind};

    /// Begins a run on boot `boot` with its state in `d` and its log in `d`/log, and leaves its
    /// mark.
    fn begin(d: &Path, boot: Option<&str>, now_ms: u64) -> Marks {
        let log = d.join("log");
        std::fs::create_dir_all(&log).unwrap();
        let boot = boot.map(str::to_string);
        let mut m = Marks::begin(d, Some(&log), "patch", 0, "9.9", boot, now_ms);
        m.write(now_ms);
        m.finish();
        m
    }

    fn folder(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("anyway-mark-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn each_end_is_told_by_the_next_start() {
        let d = folder("ends");
        let begin = |boot: Option<&str>, now| begin(&d, boot, now);
        let minutes = |n: u64| 1_000_000_000 + n * 3_600_000;
        let mut m = begin(Some("a"), minutes(0));
        assert_eq!((m.run(), m.before()), (1, None));
        m.end(How::Stopped, "".into(), minutes(0));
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
        let (state, log) = (mark_file(&d, "patch"), mark_file(&d.join("log"), "patch"));
        let mut writes = 0;
        let mut last = None;
        for n in 0..300u64 {
            let mut m = begin(&d, None, 5_000_000 + n * 2_000);
            assert_eq!(m.run(), n as u32 + 1, "each run has its number");
            assert_eq!(m.starts_in_a_row().is_some(), n >= 4);
            m.end(How::Error, "no address".into(), 5_001_000 + n * 2_000);
            let text = std::fs::read_to_string(&state).unwrap();
            writes += u32::from(last.as_ref() != Some(&text));
            last = Some(text);
        }
        assert!(writes <= 6, "{writes}");
        assert_eq!(Mark::read(&log).unwrap().run, 300);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Four runs that end with an error at once, and a fifth.
    fn after_a_loop(d: &Path) -> Marks {
        for n in 0..4u64 {
            let mut m = begin(d, Some("a"), 5_000_000 + n * 2_000);
            m.end(How::Error, "no address".into(), 5_001_000 + n * 2_000);
        }
        begin(d, Some("a"), 5_008_000)
    }

    #[test]
    fn a_loop_leaves_no_false_end_in_the_state_folder() {
        let d = folder("loop-end");
        // The computer starts anew, and the folder of the log was in its memory.
        let next = || {
            std::fs::remove_file(mark_file(&d.join("log"), "patch")).unwrap();
            begin(&d, Some("b"), 9_000_000).before().unwrap()
        };
        // The power goes soon after the fifth start.
        after_a_loop(&d);
        let told = next();
        assert!(
            !told.contains("(4, ") && !told.contains("no address"),
            "{told}"
        );
        assert!(told.contains("is not known"), "{told}");
        // Stopped by a person within the ten minutes.
        after_a_loop(&d).end(How::Stopped, "".into(), 5_120_000);
        assert!(next().ends_with(" was stopped"));
        // It ran on for 30 days.
        let mut m = after_a_loop(&d);
        m.goes_on(LOOP_MS - 1, 5_608_000 - 1);
        assert!(Mark::read(&mark_file(&d, "patch")).unwrap().more_may_follow);
        m.goes_on(LOOP_MS, 5_608_000);
        m.finish();
        let told = next();
        assert!(
            told.starts_with(&format!("the run before ({}, ", m.run())),
            "{told}"
        );
        assert!(
            told.ends_with("in order; the computer has been started since"),
            "{told}"
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_loop_is_of_starts_that_did_not_end_in_order() {
        let d = folder("in-order");
        for n in 0..8u64 {
            let mut m = begin(&d, None, 5_000_000 + n * 2_000);
            assert_eq!(m.starts_in_a_row(), None);
            m.end(How::Stopped, "".into(), 5_001_000 + n * 2_000);
        }
        // Nor of a computer that is switched on again and again.
        for n in 0..8u64 {
            let m = begin(&d, Some(&n.to_string()), 6_000_000);
            assert_eq!(m.starts_in_a_row(), None);
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn another_engines_mark_beside_the_log_is_not_read() {
        let d = folder("whose");
        let (a, b, log) = (d.join("a"), d.join("b"), d.join("log"));
        for f in [&a, &b, &log] {
            std::fs::create_dir_all(f).unwrap();
        }
        let begin = |state: &Path| {
            let mut m = Marks::begin(state, Some(&log), "patch", 0, "9.9", None, 1);
            m.write(1);
            m.finish();
            m
        };
        begin(&a);
        for _ in 0..3 {
            begin(&b).end(How::Stopped, "".into(), 2);
        }
        let told = begin(&a).before().unwrap();
        assert!(told.starts_with("the run before (1, "), "{told}");
        assert!(told.contains("did not end in order"), "{told}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_mark_cut_short_is_none() {
        let none = Path::new("/no such folder");
        let m = Marks::begin(none, None, "patch", 7, "9.9", None, 1);
        assert_eq!(m.run(), 8, "after the last run the log tells of");
        let before = Mark {
            run: 3,
            ended: Some((How::Stopped, "".into())),
            ..m.now.clone()
        };
        let later = Marks {
            before: Some(before),
            ..Marks::begin(none, None, "patch", 7, "9.9", None, 1)
        };
        let told = later.before().unwrap();
        assert!(
            told.contains("(3, ") && told.contains("tells of run 7 since"),
            "{told}"
        );
        let text = m.now.text();
        assert_eq!(Mark::parse(&text), Some(m.now.clone()));
        assert_eq!(Mark::parse(&text[..text.len() / 2]), None);
        assert_eq!(Mark::parse("\0\0\0"), None);
    }
}
